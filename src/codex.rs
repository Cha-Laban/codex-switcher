use crate::{
    models::*,
    process,
    progress::{Login, LoginPhase},
    store,
};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

pub const EXPIRED: &str = "登录已失效，请重新授权";
fn home() -> Result<PathBuf> {
    env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|d| d.join(".codex")))
        .ok_or_else(|| "无法定位 Codex 目录".into())
}
pub fn current() -> Result<Option<Value>> {
    match fs::read(home()?.join("auth.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "本机 auth.json 损坏，请检查".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("无法读取 auth.json".into()),
    }
}
#[cfg(target_os = "windows")]
fn cli() -> Result<PathBuf> {
    let dir = dirs::data_local_dir()
        .ok_or("无法定位应用目录")?
        .join("OpenAI/Codex/bin");
    fs::read_dir(dir)
        .map_err(|_| "请先安装并启动官方 Codex 桌面端")?
        .flatten()
        .map(|e| e.path().join("codex.exe"))
        .filter(|p| p.is_file())
        .max_by_key(|p| p.metadata().ok()?.modified().ok())
        .ok_or_else(|| "未找到 Codex app-server".into())
}
#[cfg(target_os = "macos")]
fn cli() -> Result<PathBuf> {
    process::cli()
}
fn quotas(response: &Value, plan: String) -> Usage {
    let mut usage = Usage {
        time: now(),
        plan,
        ..Default::default()
    };
    let mut add = |name: &str, bucket: &Value| {
        for key in ["primary", "secondary"] {
            let w = &bucket[key];
            let Some(used) = w["usedPercent"].as_f64() else {
                continue;
            };
            let label = match w["windowDurationMins"].as_i64() {
                Some(10080) => "周额度".to_owned(),
                Some(1440) => "日额度".to_owned(),
                Some(n) if n % 60 == 0 => format!("{}h 额度", n / 60),
                Some(n) => format!("{n} 分钟"),
                None => key.into(),
            };
            let prefix = if name == "codex" {
                String::new()
            } else {
                format!("{name} · ")
            };
            usage.windows.push((
                prefix + &label,
                (100. - used).clamp(0., 100.),
                w["resetsAt"].as_i64(),
            ));
        }
    };
    if let Some(map) = response["rateLimitsByLimitId"]
        .as_object()
        .filter(|m| !m.is_empty())
    {
        for (name, b) in map {
            add(name, b);
        }
    } else {
        add("codex", &response["rateLimits"]);
    }
    usage
}
// Return only known descriptions. RPC responses can contain sensitive request data.
pub(crate) fn rpc_failure(error: &Value) -> &'static str {
    let text = error.to_string().to_ascii_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|term| text.contains(term));
    let status = |code: &str| {
        text.split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|t| t == code)
    };
    if has(&["refresh_token_reused", "already been used"]) {
        return "授权凭据已被其他会话更新，请重新授权后再试";
    }
    if has(&["account_deactivated", "account has been deactivated"]) {
        return "账号已停用，请检查账号状态";
    }
    if has(&["workspace_deactivated", "workspace_disabled"]) {
        return "工作区已停用，请检查成员权限";
    }
    if status("429") || has(&["too many requests", "rate limit exceeded"]) {
        return "请求过于频繁，请稍后再试（429）";
    }
    if status("403") || has(&["forbidden", "access denied"]) {
        return "访问受限，请检查权限或网络环境（403）";
    }
    if status("401")
        || has(&[
            "unauthorized",
            "invalid_grant",
            "refresh_token_expired",
            "refresh_token_revoked",
            "invalid_token",
            "not authenticated",
            "sign in again",
        ])
    {
        return EXPIRED;
    }
    if has(&["timeout", "timed out"]) || status("504") {
        return "请求超时，请稍后重试";
    }
    if ["500", "502", "503"].into_iter().any(status) {
        return "服务暂时不可用，请稍后重试";
    }
    if has(&[
        "dns",
        "connect",
        "network",
        "sending request",
        "tls",
        "certificate",
    ]) {
        return "网络连接失败，请检查网络或代理";
    }
    if has(&["method not found", "-32601"]) {
        return "当前 Codex 版本不支持该请求，请更新客户端";
    }
    "Codex 请求失败，请重试或检查客户端版本"
}
fn rpc(dir: &std::path::Path, attempt: Option<&Login>) -> Result<Usage> {
    rpc_with_browser(dir, attempt, false, open::that_in_background)
}
fn rpc_with_browser(
    dir: &std::path::Path,
    attempt: Option<&Login>,
    renew: bool,
    open_browser: impl Fn(String) -> thread::JoinHandle<std::io::Result<()>>,
) -> Result<Usage> {
    let login = attempt.is_some();
    let mut cmd = Command::new(cli()?);
    cmd.arg("app-server")
        .current_dir(dir)
        .env("CODEX_HOME", dir);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x08000000);
    for name in [
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "OPENAI_BASE_URL",
        "CODEX_ACCESS_TOKEN",
    ] {
        cmd.env_remove(name);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动 Codex 服务")?;
    let (tx, rx) = mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    thread::spawn(move || {
        for line in BufReader::new(stdout)
            .lines()
            .map_while(std::result::Result::ok)
        {
            if let Ok(msg) = serde_json::from_str::<Value>(&line) {
                if tx.send(msg).is_err() {
                    break;
                }
            }
        }
    });
    let mut stdin = child.stdin.take().unwrap();
    let mut send = |v: Value| writeln!(stdin, "{v}").map_err(|_| "服务通信失败".to_string());
    let result = (|| -> Result<Usage> {
        send(
            json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"codex_switcher","title":"Codex Switcher","version":env!("CARGO_PKG_VERSION")}}}),
        )?;
        let end = attempt.map_or_else(|| Instant::now() + Duration::from_secs(35), |a| a.deadline);
        let mut browser_url = String::new();
        let mut browser = None::<thread::JoinHandle<std::io::Result<()>>>;
        let mut profile = String::new();
        let mut login_id = Value::Null;
        let read = json!({"id":3,"method":"account/read","params":{"refreshToken":renew}});
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if let Some(a) = attempt {
                let cancelled = a.phase() == LoginPhase::Cancelled;
                if cancelled || left.is_zero() {
                    if !login_id.is_null() {
                        let _ = send(
                            json!({"id":5,"method":"account/login/cancel","params":{"loginId":login_id}}),
                        );
                        let _ = rx.recv_timeout(Duration::from_millis(350));
                    }
                    return Err(if cancelled {
                        "已取消授权，未添加账号"
                    } else {
                        "授权超时，请重新添加账号"
                    }
                    .into());
                }
                if browser.as_ref().is_some_and(|h| h.is_finished()) {
                    if !matches!(browser.take().unwrap().join(), Ok(Ok(()))) {
                        a.set(LoginPhase::BrowserFailed);
                    }
                }
                if a.phase() == LoginPhase::Reopen && a.set(LoginPhase::Waiting) {
                    browser = Some(open_browser(browser_url.clone()));
                }
            }
            let msg = match rx.recv_timeout(if login {
                left.min(Duration::from_millis(150))
            } else {
                left
            }) {
                Ok(m) => m,
                Err(mpsc::RecvTimeoutError::Timeout) if login => continue,
                Err(mpsc::RecvTimeoutError::Timeout) => return Err("额度查询超时".into()),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Codex 服务已退出，请重试".into())
                }
            };
            if let Some(error) = msg.get("error").filter(|e| !e.is_null()) {
                return Err(rpc_failure(error).into());
            }
            let r = &msg["result"];
            match msg["id"].as_u64() {
                Some(1) => {
                    send(json!({"method":"initialized","params":{}}))?;
                    if login {
                        send(
                            json!({"id":2,"method":"account/login/start","params":{"type":"chatgpt"}}),
                        )?;
                    } else {
                        send(read.clone())?;
                    }
                }
                Some(2) if login => {
                    let url = r["authUrl"].as_str().ok_or("登录地址缺失")?;
                    if !url.starts_with("https://auth.openai.com/")
                        && !url.starts_with("https://chatgpt.com/")
                    {
                        return Err("登录域名异常".into());
                    }
                    login_id = r["loginId"].clone();
                    if !login_id.is_string() {
                        return Err("缺少授权任务编号".into());
                    }
                    browser_url = url.to_owned();
                    if attempt.unwrap().set(LoginPhase::Waiting) {
                        browser = Some(open_browser(browser_url.clone()));
                    }
                }
                Some(3) => {
                    if r["account"]["type"] != "chatgpt" {
                        return Err(EXPIRED.into());
                    }
                    if login || renew {
                        return Ok(Usage::default());
                    }
                    profile = r["account"]["planType"].as_str().unwrap_or("").into();
                    send(json!({"id":4,"method":"account/rateLimits/read","params":{}}))?;
                }
                Some(4) => return Ok(quotas(r, profile)),
                _ if login
                    && msg["method"] == "account/login/completed"
                    && msg["params"]["loginId"] == login_id =>
                {
                    if msg["params"]["success"] != true {
                        return Err("登录已取消或失败".into());
                    }
                    send(read.clone())?;
                }
                _ => {}
            }
        }
    })();
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn session() -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix("session-")
        .tempdir_in(store::root())
        .map_err(|_| "无法创建独立登录目录")?;
    fs::write(
        dir.path().join("config.toml"),
        "cli_auth_credentials_store = \"file\"\n",
    )
    .map_err(|_| "无法写入临时配置")?;
    Ok(dir)
}
fn read_session(dir: &std::path::Path) -> Result<Account> {
    let data = fs::read(dir.join("auth.json")).map_err(|_| "未生成官方登录文件")?;
    Account::parse(&serde_json::from_slice(&data).map_err(|_| "登录返回格式异常")?)
}
// Only called after confirmation. CC Switch stores no access token on disk.
pub fn complete_cc_import(item: &mut Account) -> Result<()> {
    let dir = session()?;
    store::atomic(
        &dir.path().join("auth.json"),
        item.auth_json.to_string().as_bytes(),
    )?;
    let result = rpc_with_browser(dir.path(), None, true, open::that_in_background);
    let refreshed = read_session(dir.path()).map_err(|_| {
        result
            .err()
            .unwrap_or_else(|| "Codex 未补全访问凭据，请重新授权".into())
    })?;
    if refreshed.id != item.id {
        return Err("授权后的账号或工作区不匹配".into());
    }
    item.auth_json = refreshed.auth_json;
    item.updated_at = now();
    Ok(())
}
pub fn login(attempt: &Login) -> Result<Account> {
    let dir = session()?;
    rpc(dir.path(), Some(attempt))?;
    let account = read_session(dir.path())?;
    if !attempt.set(LoginPhase::Saving) {
        return Err("已取消授权，未添加账号".into());
    }
    Ok(account)
}
pub fn refresh(s: &mut Store, id: &str) -> Result<()> {
    let result = refresh_inner(s, id);
    if let Err(e) = &result {
        if s.records.contains_key(id) {
            let usage = s.usage.entry(id.into()).or_default();
            usage.expired |= e == EXPIRED;
            usage.error = e.clone();
        }
    }
    result
}
fn refresh_inner(s: &mut Store, id: &str) -> Result<()> {
    let item = s.records.get(id).ok_or("账号已移除")?.clone();
    let dir = session()?;
    store::atomic(
        &dir.path().join("auth.json"),
        item.auth_json.to_string().as_bytes(),
    )?;
    let result = rpc(dir.path(), None);
    let updated = match read_session(dir.path()) {
        Ok(account) => account,
        Err(_) if result.is_err() => item.clone(),
        Err(e) => return Err(e),
    };
    if updated.id != item.id {
        return Err("查询返回的账号身份不一致".into());
    }
    if updated.auth_json != item.auth_json {
        let row = s.records.get_mut(id).unwrap();
        row.auth_json = updated.auth_json.clone();
        row.updated_at = now();
        store::save(s)?;
        if s.active.as_deref() == Some(id) {
            if let Some(raw) = current()? {
                if Account::parse(&raw)?.auth_json == item.auth_json
                    && current()?.as_ref() == Some(&raw)
                {
                    store::atomic(
                        &home()?.join("auth.json"),
                        updated.auth_json.to_string().as_bytes(),
                    )?;
                    s.observe(Some(&updated));
                }
            }
        }
    }
    let usage = s.usage.entry(id.into()).or_default();
    match result {
        Ok(data) if data.windows.is_empty() => Err("未返回可用的额度数据，请稍后刷新".into()),
        Ok(data) => {
            if data.low() && !usage.low() {
                let _ = notify_rust::Notification::new()
                    .summary("Codex 额度不足")
                    .body(&format!("{} 剩余额度低于 30%", item.email))
                    .show();
            }
            *usage = Usage {
                until: usage.until,
                checked: usage.checked,
                subscription_error: usage.subscription_error,
                ..data
            };
            Ok(())
        }
        Err(e) => Err(e),
    }
}
pub fn switch(
    s: &mut Store,
    target: Option<&str>,
    progress: &crate::progress::Progress,
) -> Result<()> {
    let config = fs::read_to_string(home()?.join("config.toml")).unwrap_or_default();
    if config.lines().any(|l| {
        l.trim_start().starts_with("cli_auth_credentials_store")
            && !l.contains("\"file\"")
            && !l.contains("'file'")
    }) {
        return Err("请先确认 Codex 使用 file 登录存储".into());
    }
    let next = match target {
        Some(id) => s.records.get(id).ok_or("目标账号不存在")?.auth_json.clone(),
        None => s.rollback.clone().ok_or("暂无可恢复的登录备份")?,
    };
    let expected = Account::parse(&next)?;
    if target.is_some_and(|id| id != expected.id) {
        return Err("目标凭据身份已变化，已停止切换".into());
    }
    let before = current()?;
    let before_id = before.as_ref().map(Account::parse).transpose()?.map(|a| a.id);
    restart(
        progress,
        process::close,
        || {
            progress.step(4)?;
            let previous = current()?;
            if let Some(raw) = &previous {
                let captured = Account::parse(raw)?;
                if before_id.as_ref() != Some(&captured.id) {
                    return Err("退出期间登录账号发生变化，已停止写入".into());
                }
                if captured.id == expected.id && previous != before {
                    return Err("退出时登录信息发生变化，请重新操作".into());
                }
                s.observe(Some(&captured));
                s.rollback = Some(raw.clone());
            } else if before.is_some() {
                return Err("原登录文件已消失，已停止写入".into());
            }
            store::save(s)?;
            if current()? != previous {
                return Err("其他程序正在修改登录文件".into());
            }
            progress.step(5)?;
            store::atomic(&home()?.join("auth.json"), next.to_string().as_bytes())?;
            s.active = None;
            store::save(s)
        },
        process::launch,
    )?;
    // Windows launch already confirmed both the window and its app-server.
    #[cfg(not(target_os = "windows"))]
    thread::sleep(Duration::from_millis(900));
    let actual = Account::parse(&current()?.ok_or("未找到登录文件，可恢复登录")?)?;
    if actual.id != expected.id {
        return Err("重启后登录文件身份不符，可恢复登录".into());
    }
    s.observe(Some(&actual));
    Ok(())
}

pub(crate) fn restart(
    progress: &crate::progress::Progress,
    close: impl FnOnce() -> Result<()>,
    write: impl FnOnce() -> Result<()>,
    launch: impl FnOnce() -> Result<()>,
) -> Result<()> {
    progress.step(3)?;
    close()?;
    let written = write();
    if written.is_ok() {
        progress.step(6)?;
    }
    let launched = launch();
    written?;
    launched?;
    progress.step(7)
}

#[test]
#[ignore = "requires the installed Codex app-server and a free callback port"]
fn cancel_local_login_without_opening_browser() {
    let dir = tempfile::tempdir().unwrap();
    let attempt = Login::new();
    let control = attempt.clone();
    let count = std::cell::Cell::new(0);
    let result = rpc_with_browser(dir.path(), Some(&attempt), false, |_| {
        count.set(count.get() + 1);
        let a = control.clone();
        let next = if count.get() == 1 {
            LoginPhase::Reopen
        } else {
            LoginPhase::Cancelled
        };
        thread::spawn(move || {
            a.set(next);
            Ok(())
        })
    });
    assert_eq!(count.get(), 2);
    assert_eq!(result.err().as_deref(), Some("已取消授权，未添加账号"));
    assert!(!dir.path().join("auth.json").exists());
}

#[test]
#[ignore = "requires the installed Codex app-server"]
fn timeout_local_login_without_opening_browser() {
    let dir = tempfile::tempdir().unwrap();
    let mut attempt = Login::new();
    attempt.deadline = Instant::now();
    let result = rpc_with_browser(dir.path(), Some(&attempt), false, |_| {
        panic!("expired login launched browser")
    });
    assert_eq!(result.err().as_deref(), Some("授权超时，请重新添加账号"));
    assert!(!dir.path().join("auth.json").exists());
}
