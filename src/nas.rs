use crate::models::*;
use reqwest::{
    blocking::{Client, Response},
    header::{ETAG, IF_MATCH, IF_NONE_MATCH},
    Method, Url,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    time::Duration,
};
use uuid::Uuid;

const LIMIT: u64 = 32 * 1024 * 1024;
const FILE: &str = "accounts.json";
struct Snapshot {
    tag: Option<String>,
    bytes: Vec<u8>,
}
fn check_content(snapshot: Option<&Snapshot>, expected: Option<&[u8]>) -> Result<()> {
    if snapshot.map(|v| v.bytes.as_slice()) != expected {
        return Err("WebDAV 数据已变化或写入校验失败，未确认同步，请重新同步".into());
    }
    Ok(())
}
pub const OFFLINE: &str = "WebDAV 暂时不可用，使用本机缓存，待同步";
struct Dav<'a> {
    config: &'a Settings,
    client: Client,
    root: Url,
}
impl<'a> Dav<'a> {
    fn new(config: &'a Settings) -> Result<Self> {
        let mut root = Url::parse(&config.endpoint).map_err(|_| "请填写 WebDAV 服务地址")?;
        if !root.username().is_empty()
            || root.password().is_some()
            || root.query().is_some()
            || root.fragment().is_some()
            || !matches!(root.scheme(), "http" | "https")
        {
            return Err("WebDAV 地址无效，请单独填写登录信息".into());
        }
        if config.username.is_empty() || config.password.is_empty() {
            return Err("请输入 WebDAV 用户名和密码".into());
        }
        let mut parts = root.path_segments_mut().map_err(|_| "WebDAV 地址无效")?;
        parts.pop_if_empty();
        let folder = config.folder.trim_matches('/');
        for part in folder.split('/') {
            if matches!(part, "" | "." | "..") || part.contains('\\') {
                return Err("请选择独立的远程文件夹".into());
            }
            parts.push(part);
        }
        parts.push("");
        drop(parts);
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| "无法初始化 WebDAV")?;
        Ok(Self {
            config,
            client,
            root,
        })
    }
    fn request(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        condition: Option<&str>,
        codes: &[u16],
    ) -> Result<Response> {
        let url = self.root.join(path).map_err(|_| "地址格式错误")?;
        if url.origin() != self.root.origin() || !url.path().starts_with(self.root.path()) {
            return Err("远程路径超出配置目录".into());
        }
        let mut req = self
            .client
            .request(Method::from_bytes(method.as_bytes()).unwrap(), url)
            .basic_auth(&self.config.username, Some(&self.config.password));
        if method == "PUT" {
            req = req
                .body(body.to_vec())
                .header("Content-Type", "application/json");
        }
        if method == "GET" {
            req = req.header("Cache-Control", "no-cache");
        }
        if method == "PROPFIND" {
            req = req.header("Depth", "1");
        }
        if let Some(tag) = condition {
            req = req.header(if tag == "*" { IF_NONE_MATCH } else { IF_MATCH }, tag);
        }
        let res = req.send().map_err(|_| OFFLINE)?;
        let code = res.status().as_u16();
        if codes.contains(&code) {
            return Ok(res);
        }
        match code {
            412 => Err("WebDAV 数据已变化，已取消覆盖，请重新同步".into()),
            500..=504 => Err(OFFLINE.into()),
            _ => Err(format!("WebDAV HTTP {code}，请检查地址、密码与目录权限")),
        }
    }
    fn get(&self, path: &str) -> Result<Option<Snapshot>> {
        let res = self.request("GET", path, &[], None, &[200, 404])?;
        if res.status().as_u16() == 404 {
            return Ok(None);
        }
        let tag = res
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .filter(|t| t.starts_with('"') && t.ends_with('"'))
            .map(str::to_owned);
        let mut data = vec![];
        res.take(LIMIT + 1)
            .read_to_end(&mut data)
            .map_err(|_| OFFLINE)?;
        if data.len() as u64 > LIMIT {
            return Err("WebDAV 账号库超过 32 MB".into());
        }
        Ok(Some(Snapshot { tag, bytes: data }))
    }
    fn probe(&self) -> Result<()> {
        for path in ["./", "backups/"] {
            self.request("MKCOL", path, &[], None, &[201, 405])?;
        }
        let path = format!("probe-{}.txt", Uuid::new_v4());
        self.request("PUT", &path, b"test", None, &[200, 201, 204])?;
        let check = (|| -> Result<()> {
            check_content(self.get(&path)?.as_ref(), Some(b"test"))?;
            self.request("PUT", &path, b"ok", None, &[200, 201, 204])?;
            check_content(self.get(&path)?.as_ref(), Some(b"ok"))
        })();
        self.request("DELETE", &path, &[], None, &[200, 204])?;
        check
    }
    fn upload(&self, old: Option<&Snapshot>, data: &[u8]) -> Result<()> {
        if let Some(snapshot) = old {
            let backup = format!(
                "backups/codex-{}-{}.json",
                chrono::Utc::now().timestamp_millis(),
                Uuid::new_v4()
            );
            self.request("MKCOL", "backups/", &[], None, &[201, 405])?;
            self.request("PUT", &backup, &snapshot.bytes, None, &[200, 201, 204])?;
            check_content(self.get(&backup)?.as_ref(), Some(&snapshot.bytes))?;
        }
        // Some DAV gateways silently ignore preconditions. Always compare the actual bytes.
        let latest = self.get(FILE)?;
        check_content(latest.as_ref(), old.map(|s| s.bytes.as_slice()))?;
        let condition = match &latest {
            Some(v) => v.tag.as_deref(),
            None => Some("*"),
        };
        self.request("PUT", FILE, data, condition, &[200, 201, 204])?;
        check_content(self.get(FILE)?.as_ref(), Some(data))
    }
    fn prune(&self) -> Result<()> {
        let xml = self
            .request("PROPFIND", "backups/", &[], None, &[207])?
            .text()
            .map_err(|_| OFFLINE)?;
        let mut files = BTreeSet::new();
        for field in xml.split(['<', '>']) {
            let name = field.trim().rsplit('/').next().unwrap_or("");
            if let Some(key) = name
                .strip_prefix("codex-")
                .and_then(|s| s.strip_suffix(".json"))
            {
                if let Some((time, id)) = key.split_once('-') {
                    if time.len() == 13
                        && time.parse::<u64>().is_ok()
                        && Uuid::parse_str(id).is_ok()
                    {
                        files.insert(name);
                    }
                }
            }
        }
        for old in files.into_iter().rev().skip(10) {
            self.request(
                "DELETE",
                &format!("backups/{old}"),
                &[],
                None,
                &[200, 204, 404],
            )?;
        }
        Ok(())
    }
}
pub fn test(s: &Settings) -> Result<()> {
    Dav::new(s)?.probe()
}
pub fn versions(records: &Records) -> BTreeMap<String, String> {
    records
        .iter()
        .map(|(k, v)| (k.clone(), v.revision()))
        .collect()
}
pub fn merge(
    base: &BTreeMap<String, String>,
    local: &Records,
    remote: &Records,
    mut choose: impl FnMut(Option<&Account>, Option<&Account>) -> Result<bool>,
) -> Result<Records> {
    let mut out = Records::new();
    for id in local.keys().chain(remote.keys()).collect::<BTreeSet<_>>() {
        let (a, b) = (local.get(id), remote.get(id));
        let (x, y) = (a.map(Account::revision), b.map(Account::revision));
        let use_local = if x == y || y.as_ref() == base.get(id) {
            true
        } else if x.as_ref() == base.get(id) {
            false
        } else {
            choose(a, b)?
        };
        if let Some(value) = if use_local { a } else { b } {
            out.insert(id.clone(), value.clone());
        }
    }
    Ok(out)
}
pub fn sync(s: &mut Store, interactive: bool) -> Result<String> {
    let dav = Dav::new(&s.settings)?;
    let old = dav.get(FILE)?;
    let mut remote = Records::new();
    if let Some(Snapshot { bytes: data, .. }) = &old {
        let rows: Vec<Value> =
            serde_json::from_slice(data.strip_prefix(&[239, 187, 191]).unwrap_or(data))
                .map_err(|_| "WebDAV JSON 格式错误，未覆盖")?;
        for row in rows {
            let account = Account::parse(&row)?;
            if remote.insert(account.id.clone(), account).is_some() {
                return Err("WebDAV 账号身份重复，请检查".into());
            }
        }
    } else if s.last_sync > 0 {
        return Err("远程 accounts.json 消失，已停止同步，请检查备份".into());
    } else {
        dav.request("MKCOL", "./", &[], None, &[201, 405])?;
    }
    let records = merge(&s.base, &s.records, &remote, |a, b| {
        if !interactive {
            return Err("账号版本冲突，请点击同步选择保留版本".into());
        }
        let describe = |v: Option<&Account>| {
            v.map(|r| {
                format!(
                    "{} · {} · {}",
                    if r.trashed { "回收站" } else { "主页" },
                    r.note,
                    crate::clock(r.updated_at)
                )
            })
            .unwrap_or("已删除".into())
        };
        crate::dialogs::choice(
            &format!(
                "{}\n本机 {}\n远程 {}\n请选择保留的版本",
                a.or(b).unwrap().label(),
                describe(a),
                describe(b)
            ),
            "保留本机",
            "保留远程",
        )
    })?;
    let mut status = "已同步".to_string();
    if old.is_none() || versions(&remote) != versions(&records) {
        let data =
            serde_json::to_vec_pretty(&records.values().map(Account::cockpit).collect::<Vec<_>>())
                .map_err(|_| "导出失败")?;
        if data.len() as u64 > LIMIT {
            return Err("账号库过大".into());
        }
        dav.upload(old.as_ref(), &data)?;
        if old.is_some() && dav.prune().is_err() {
            status = "已同步，旧备份清理失败".into();
        }
    }
    s.usage.retain(|id, _| records.contains_key(id));
    s.switch_timings.retain(|id, _| records.contains_key(id));
    s.switched.retain(|id, _| records.contains_key(id));
    s.base = versions(&records);
    s.records = records;
    s.last_sync = now();
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    // This endpoint ignores conditional headers and never returns ETags.
    fn mock(
        steps: Vec<(&'static str, u16, &'static str)>,
    ) -> (Settings, std::thread::JoinHandle<()>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let settings = Settings {
            endpoint: format!("http://{}", server.local_addr().unwrap()),
            username: "fixture".into(),
            password: "fixture".into(),
            ..Default::default()
        };
        let task = std::thread::spawn(move || {
            for (method, status, body) in steps {
                let (mut stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line.split_whitespace().next(), Some(method));
                let mut len = 0;
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        len = n.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; len]).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 {status} OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (settings, task)
    }

    #[test]
    fn compatible_dav_probe_and_create() {
        let (settings, task) = mock(vec![
            ("MKCOL", 201, ""),
            ("MKCOL", 201, ""),
            ("PUT", 201, ""),
            ("GET", 200, "test"),
            ("PUT", 204, ""),
            ("GET", 200, "ok"),
            ("DELETE", 204, ""),
            ("GET", 404, ""),
            ("PUT", 201, ""),
            ("GET", 200, "[]"),
        ]);
        let dav = Dav::new(&settings).unwrap();
        dav.probe().unwrap();
        dav.upload(None, b"[]").unwrap();
        task.join().unwrap();
    }

    #[test]
    fn backup_then_compare_and_verify() {
        for (current, after, success) in [
            ("old", "new", true),
            ("other", "", false),
            ("old", "truncated", false),
        ] {
            let mut steps = vec![
                ("MKCOL", 405, ""),
                ("PUT", 201, ""),
                ("GET", 200, "old"),
                ("GET", 200, current),
            ];
            if current == "old" {
                steps.extend([("PUT", 204, ""), ("GET", 200, after)]);
            }
            let (settings, task) = mock(steps);
            let old = Snapshot {
                tag: None,
                bytes: b"old".to_vec(),
            };
            let result = Dav::new(&settings).unwrap().upload(Some(&old), b"new");
            assert_eq!(result.is_ok(), success);
            task.join().unwrap();
        }
    }
}
