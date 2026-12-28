use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Result<T> = std::result::Result<T, String>;
pub type Records = BTreeMap<String, Account>;
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
pub fn hash(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Account {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cc_id: Option<String>,
    pub email: String,
    pub account_id: String,
    pub plan_type: Option<String>,
    pub auth_json: Value,
    pub note: String,
    pub pinned: bool,
    #[serde(default)]
    pub trashed: bool,
    #[serde(default)]
    pub position: Option<u64>,
    pub updated_at: i64,
    #[serde(default)]
    pub subscription_until: Option<i64>,
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}
impl Account {
    pub fn parse(row: &Value) -> Result<Self> {
        Self::parse_inner(row, false)
    }
    pub fn from_cc(key: &str, row: &Value) -> Result<Self> {
        if key.trim().is_empty() || row["account_id"].as_str() != Some(key) {
            return Err("CC Switch 账号索引不匹配".into());
        }
        if text(&row["refresh_token"]).is_none()
            || text(&row["id_token"]).is_none()
            || text(&row["chatgpt_account_id"]).is_none()
        {
            return Err("CC Switch 账号缺少凭据或工作区，请在原应用重新授权后导入".into());
        }
        let mut a = Self::parse_inner(
            &json!({"tokens":{"account_id":row["chatgpt_account_id"],"id_token":row["id_token"],"refresh_token":row["refresh_token"]}}),
            true,
        )?;
        a.cc_id = Some(key.into());
        Ok(a)
    }
    pub fn needs_access(&self) -> bool {
        text(&self.auth_json["tokens"]["access_token"]).is_none()
    }
    fn parse_inner(row: &Value, cc: bool) -> Result<Self> {
        let auth = row
            .get("auth_json")
            .or_else(|| row.get("authJson"))
            .unwrap_or(row);
        let t = auth.get("tokens").unwrap_or(auth);
        let access = if cc {
            ""
        } else {
            text(&t["access_token"]).ok_or("缺少访问凭据")?
        };
        let token = text(&t["id_token"]).ok_or("缺少身份凭据")?;
        let jwt: Value = token
            .split('.')
            .nth(1)
            .and_then(|s| URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or("无效的身份凭据")?;
        let info = &jwt["https://api.openai.com/auth"];
        let email = text(&jwt["email"])
            .or_else(|| text(&jwt["https://api.openai.com/profile"]["email"]))
            .ok_or("身份凭据缺少邮箱")?;
        let workspace = text(&t["account_id"])
            .or_else(|| text(&row["account_id"]))
            .or_else(|| text(&row["accountId"]))
            .or_else(|| text(&info["chatgpt_account_id"]))
            .ok_or("缺少工作区")?;
        if cc && text(&info["chatgpt_account_id"]).is_some_and(|w| w != workspace) {
            return Err("CC Switch 工作区与身份凭据不匹配".into());
        }
        let user = text(&info["chatgpt_user_id"])
            .or_else(|| text(&jwt["sub"]))
            .unwrap_or(email);
        let mut auth_json = json!({"auth_mode":"chatgpt","OPENAI_API_KEY":null,"tokens":{
            "access_token":access, "id_token":token, "account_id":workspace,
            "refresh_token":t["refresh_token"].as_str().unwrap_or_default()
        }});
        if let Some(time) = text(&auth["last_refresh"]) {
            auth_json["last_refresh"] = json!(time);
        }
        Ok(Self {
            cc_id: text(&row["switcher_cc_id"]).map(str::to_owned),
            id: hash(json!([user, workspace]).to_string()),
            email: email.into(),
            account_id: workspace.into(),
            plan_type: text(&info["chatgpt_plan_type"])
                .or_else(|| text(&row["plan_type"]))
                .or_else(|| text(&row["planType"]))
                .map(str::to_owned),
            auth_json,
            note: text(&row["account_note"])
                .or_else(|| text(&row["note"]))
                .or_else(|| text(&row["label"]).filter(|v| *v != email))
                .unwrap_or("")
                .into(),
            trashed: row["switcher_trashed"].as_bool().unwrap_or(false),
            position: row["switcher_position"].as_u64(),
            pinned: row["pinned"].as_bool().unwrap_or(false),
            subscription_until: crate::profile::timestamp(&row["subscription_active_until"]),
            updated_at: row["last_used"]
                .as_i64()
                .or_else(|| crate::profile::timestamp(&row["updatedAt"]))
                .unwrap_or_else(now),
        })
    }
    pub fn revision(&self) -> String {
        if let Some(key) = &self.cc_id {
            return hash(
                json!([
                    self.auth_json,
                    self.note,
                    self.pinned,
                    self.trashed,
                    self.position,
                    key
                ])
                .to_string(),
            );
        }
        // Preserve stable revision identifiers unless the record changes.
        if !self.trashed && self.position.is_none() {
            return hash(json!([self.auth_json, self.note, self.pinned]).to_string());
        }
        hash(
            json!([
                self.auth_json,
                self.note,
                self.pinned,
                self.trashed,
                self.position
            ])
            .to_string(),
        )
    }
    pub fn cockpit(&self) -> Value {
        let mut tokens = self.auth_json["tokens"].clone();
        if let Some(t) = tokens.as_object_mut() {
            t.remove("account_id");
        }
        json!({"id":self.id,"email":self.email,"account_id":self.account_id,
            "plan_type":self.plan_type,"subscription_active_until":self.subscription_until.map(|t|t.to_string()),"tokens":tokens,"account_note":self.note,
            "created_at":self.updated_at,"last_used":self.updated_at,
            "switcher_cc_id":self.cc_id,"switcher_position":self.position,"switcher_trashed":self.trashed,"pinned":self.pinned,"last_refresh":self.auth_json["last_refresh"]})
    }
    pub fn label(&self) -> String {
        format!(
            "{} · {}",
            self.email,
            self.account_id.chars().take(8).collect::<String>()
        )
    }
}
pub fn rows(value: &Value) -> &[Value] {
    let v = value.get("codex_accounts").unwrap_or(value);
    v.as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(v))
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Usage {
    pub plan: String,
    pub windows: Vec<(String, f64, Option<i64>)>,
    pub time: i64,
    pub error: String,
    pub expired: bool,
    #[serde(default)]
    pub until: Option<i64>,
    #[serde(default)]
    pub checked: i64,
    #[serde(default)]
    pub subscription_error: bool,
}
impl Usage {
    pub fn remaining(&self) -> Option<f64> {
        self.windows.iter().map(|w| w.1).reduce(f64::min)
    }
    pub fn low(&self) -> bool {
        self.remaining().is_some_and(|v| v < 30.)
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub endpoint: String,
    pub folder: String,
    pub username: String,
    pub password: String,
    pub auto: bool,
    pub sync_minutes: u64,
    pub refresh_minutes: u64,
    pub dark: bool,
    pub startup: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            folder: "/CodexSwitcher/".into(),
            username: String::new(),
            password: String::new(),
            auto: false,
            sync_minutes: 5,
            refresh_minutes: 15,
            dark: false,
            startup: false,
        }
    }
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Store {
    pub records: Records,
    pub usage: BTreeMap<String, Usage>,
    #[serde(default)]
    pub base: BTreeMap<String, String>,
    pub settings: Settings,
    #[serde(default)]
    pub last_sync: i64,
    #[serde(default)]
    pub switched: BTreeMap<String, i64>,
    #[serde(default)]
    pub switch_timings: BTreeMap<String, [u64; crate::progress::STEPS.len()]>,
    pub rollback: Option<Value>,
    pub last_seen: Option<String>,
    #[serde(skip)]
    pub active: Option<String>,
    #[serde(skip)]
    pub sync_info: String,
}
#[derive(Clone, Copy)]
pub enum Movement {
    First,
    Up,
    Down,
    Last,
}

impl Store {
    pub fn ordered(&self, trash: bool) -> Vec<&Account> {
        let mut items = self
            .records
            .values()
            .filter(|a| a.trashed == trash)
            .collect::<Vec<_>>();
        items.sort_by_key(|a| (a.position, !a.pinned, &a.email));
        items
    }
    pub fn put_account(&mut self, mut a: Account) {
        if let Some(old) = self.records.get(&a.id) {
            a.cc_id = a.cc_id.or_else(|| old.cc_id.clone());
            a.note = old.note.clone();
            a.pinned = old.pinned;
            a.trashed = old.trashed;
            a.position = old.position;
        } else {
            a.trashed = false;
            a.position = Some(
                self.records
                    .values()
                    .filter_map(|a| a.position)
                    .max()
                    .unwrap_or(0)
                    .saturating_add(1),
            );
        }
        self.records.insert(a.id.clone(), a);
    }
    pub fn move_account(&mut self, id: &str, direction: Movement) -> Result<()> {
        let mut ids = self
            .ordered(false)
            .into_iter()
            .map(|a| a.id.clone())
            .collect::<Vec<_>>();
        let i = ids
            .iter()
            .position(|x| x == id)
            .ok_or("主页中未找到该账号")?;
        let last = ids.len() - 1;
        let to = match direction {
            Movement::First => 0,
            Movement::Up => i.saturating_sub(1),
            Movement::Down => (i + 1).min(last),
            Movement::Last => last,
        };
        if i == to {
            return Ok(());
        }
        let moved = ids.remove(i);
        ids.insert(to, moved);
        for (index, key) in ids.iter().enumerate() {
            let a = self.records.get_mut(key).unwrap();
            let pos = Some(index as u64 + 1);
            if a.position != pos {
                a.position = pos;
                a.updated_at = now();
            }
        }
        Ok(())
    }
    pub fn recycle(&mut self, id: &str, trash: bool) -> Result<()> {
        let end = self
            .records
            .values()
            .filter_map(|a| a.position)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let a = self.records.get_mut(id).ok_or("账号已移除")?;
        if a.trashed != trash {
            a.trashed = trash;
            a.updated_at = now();
            a.position = Some(end);
        }
        Ok(())
    }
    pub fn purge(&mut self, id: &str) -> Result<()> {
        if !self.records.get(id).is_some_and(|a| a.trashed) {
            return Err("仅可彻底删除回收站中的账号".into());
        }
        self.records.remove(id);
        self.usage.remove(id);
        self.switched.remove(id);
        self.switch_timings.remove(id);
        Ok(())
    }

    pub fn observe(&mut self, current: Option<&Account>) -> bool {
        self.active = current.map(|a| a.id.clone());
        let stamp = current.map(|a| hash(a.auth_json.to_string()));
        if stamp == self.last_seen {
            return false;
        }
        self.last_seen = stamp;
        if let Some(a) = current {
            if let Some(old) = self.records.get_mut(&a.id) {
                if old.auth_json != a.auth_json {
                    old.auth_json = a.auth_json.clone();
                    old.updated_at = now();
                    return true;
                }
            }
        }
        false
    }
}
