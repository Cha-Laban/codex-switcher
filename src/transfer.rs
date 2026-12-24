use crate::{models::*, store};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Cockpit,
    CcSwitch,
    Auth,
    Backup,
}
impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Self::CcSwitch => "CC Switch",
            Self::Cockpit => "Cockpit Tools",
            Self::Auth => "auth.json",
            Self::Backup => "加密备份",
        }
    }
}
fn cc_store(items: &[Account]) -> Result<Value> {
    let mut accounts = serde_json::Map::new();
    let mut default = None;
    for a in items {
        let t = &a.auth_json["tokens"];
        if ["refresh_token", "id_token"]
            .iter()
            .any(|k| t[*k].as_str().is_none_or(|s| s.trim().is_empty()))
        {
            return Err(format!("{} 缺少可刷新凭据，请重新登录后导出", a.email));
        }
        let key = a.cc_id.clone().unwrap_or_else(|| a.id.clone());
        if key.trim().is_empty() || accounts.contains_key(&key) {
            return Err("CC Switch 账号索引重复或为空，请分开导出".into());
        }
        default.get_or_insert_with(|| key.clone());
        let time = a.auth_json["last_refresh"]
            .as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
        accounts.insert(
            key.clone(),
            json!({
                "account_id":key,"chatgpt_account_id":a.account_id,"email":a.email,
                "refresh_token":t["refresh_token"],"id_token":t["id_token"],
                "authenticated_at":time.map(|t|t.timestamp()).unwrap_or(a.updated_at),
                "token_updated_at_ms":time.map(|t|t.timestamp_millis()).unwrap_or(0)
            }),
        );
    }
    Ok(json!({"version":2,"accounts":accounts,"default_account_id":default}))
}
pub struct Export {
    pub error: String,
    pub items: Vec<Account>,
    pub format: Format,
    pub full: String,
    pub hidden: String,
    pub reveal: bool,
    pub saved: Option<PathBuf>,
}
fn mask(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for val in map.values_mut() {
                mask(val)
            }
        }
        Value::Array(rows) => {
            for val in rows {
                mask(val)
            }
        }
        Value::String(value) if !value.is_empty() => *value = "••••••••".into(),
        _ => {}
    }
}
impl Export {
    pub fn new(items: Vec<Account>) -> Self {
        let mut e = Self {
            error: String::new(),
            items,
            format: Format::Cockpit,
            full: String::new(),
            hidden: String::new(),
            reveal: false,
            saved: None,
        };
        e.change(Format::Cockpit);
        e
    }
    pub fn change(&mut self, format: Format) {
        if format == Format::Auth && self.items.len() != 1 {
            return;
        }
        self.format = format;
        self.reveal = false;
        self.saved = None;
        self.error.clear();
        let mut value = if format == Format::CcSwitch {
            match cc_store(&self.items) {
                Ok(data) => data,
                Err(err) => {
                    self.error = err;
                    self.full.clear();
                    self.hidden.clear();
                    return;
                }
            }
        } else if format == Format::Auth {
            self.items[0].auth_json.clone()
        } else {
            Value::Array(self.items.iter().map(Account::cockpit).collect())
        };
        self.full = serde_json::to_string_pretty(&value).unwrap();
        if format == Format::CcSwitch {
            if let Some(map) = value["accounts"].as_object_mut() {
                *map = std::mem::take(map)
                    .into_values()
                    .enumerate()
                    .map(|(i, v)| (format!("账号 {}", i + 1), v))
                    .collect();
            }
        }
        mask(&mut value);
        self.hidden = serde_json::to_string_pretty(&value).unwrap();
    }
    pub fn preview(&self) -> String {
        if self.format == Format::Backup {
            return "加密备份仅支持保存文件。请妥善保管密码。".into();
        }
        let data = if self.reveal {
            &self.full
        } else {
            &self.hidden
        };
        let mut preview: String = data.chars().take(24000).collect();
        if preview.len() != data.len() {
            preview.push_str("\n… 仅截断预览，复制和导出均为完整内容")
        }
        preview
    }
    pub fn save(&self, path: &Path, pass: &str) -> Result<()> {
        if !self.error.is_empty() {
            return Err(self.error.clone());
        }
        let home = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|p| p.join(".codex")));
        if let Some(home) = home {
            let auth = home.join("auth.json");
            if path
                .to_string_lossy()
                .eq_ignore_ascii_case(&auth.to_string_lossy())
                || (auth.exists() && auth.canonicalize().ok() == path.canonicalize().ok())
            {
                return Err("请另存到其他目录，不能覆盖正在使用的登录文件".into());
            }
        }
        if self.format == Format::Backup {
            store::atomic(path, &store::encrypt(self.full.as_bytes(), pass)?)
        } else {
            store::atomic(path, self.full.as_bytes())
        }
    }
}

#[derive(Default)]
pub struct Batch {
    pub rows: Records,
    pub invalid: usize,
    pub duplicates: usize,
    pub error: String,
}
impl Batch {
    pub fn parse(&mut self, data: &[u8]) {
        let Ok(value) =
            serde_json::from_slice::<Value>(data.strip_prefix(&[239, 187, 191]).unwrap_or(data))
        else {
            self.invalid += 1;
            self.error = "JSON 格式错误，请检查括号、引号和逗号".into();
            return;
        };
        match value.get("accounts") {
            Some(Value::Array(list)) if value["version"] == 2 => {
                for row in list {
                    self.add(Account::parse(row))
                }
            }
            Some(Value::Object(map)) if matches!(value["version"].as_u64(), Some(1 | 2)) => {
                for (key, row) in map {
                    self.add(Account::from_cc(key, row))
                }
            }
            Some(_) => self.add(Err("无法识别账号库版本或 accounts 结构".into())),
            None => {
                for row in rows(&value) {
                    self.add(Account::parse(row))
                }
            }
        }
    }
    fn add(&mut self, parsed: Result<Account>) {
        match parsed {
            Ok(a) if self.rows.contains_key(&a.id) => self.duplicates += 1,
            Ok(a) => {
                self.rows.insert(a.id.clone(), a);
            }
            Err(e) => {
                self.invalid += 1;
                self.error = e;
            }
        }
    }
    pub fn files(paths: &[PathBuf], pass: &str) -> Self {
        let mut batch = Self::default();
        for path in paths {
            let data = fs::read(path)
                .map_err(|_| "读取文件失败".to_string())
                .and_then(|bytes| {
                    if bytes.starts_with(b"CS01") {
                        store::decrypt(&bytes, pass)
                    } else {
                        Ok(bytes)
                    }
                });
            match data {
                Ok(bytes) => batch.parse(&bytes),
                Err(e) => {
                    batch.invalid += 1;
                    batch.error = e;
                }
            }
        }
        batch
    }
}
