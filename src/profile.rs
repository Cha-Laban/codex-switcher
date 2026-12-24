use crate::models::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::Value;
use std::time::Duration;

fn payload(v: &Value) -> Value {
    v.as_str()
        .and_then(|s| s.split('.').nth(1))
        .and_then(|s| URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null)
}
pub fn timestamp(v: &Value) -> Option<i64> {
    let t = v
        .as_i64()
        .or_else(|| v.as_str()?.parse().ok())
        .map(|n| if n >= 1_000_000_000_000 { n / 1000 } else { n })
        .or_else(|| {
            chrono::DateTime::parse_from_rfc3339(v.as_str()?)
                .ok()
                .map(|d| d.timestamp())
        })?;
    chrono::DateTime::from_timestamp(t, 0)
        .filter(|_| t > 0)
        .map(|d| d.timestamp())
}
pub struct Profile {
    pub provider: String,
    pub user: String,
    pub access: Option<i64>,
    pub identity: Option<i64>,
    pub subscription: Option<i64>,
}
impl Account {
    pub fn profile(&self) -> Profile {
        let tokens = &self.auth_json["tokens"];
        let id = payload(&tokens["id_token"]);
        let access = payload(&tokens["access_token"]);
        let auth = &id["https://api.openai.com/auth"];
        let provider = match id["auth_provider"].as_str().unwrap_or("--") {
            "google" => "Google",
            "password" => "Password",
            "apple" => "Apple",
            "microsoft" => "Microsoft",
            s => s,
        };
        Profile {
            provider: provider.into(),
            user: auth["chatgpt_user_id"]
                .as_str()
                .or_else(|| id["sub"].as_str())
                .unwrap_or("--")
                .into(),
            access: timestamp(&access["exp"]),
            identity: timestamp(&id["exp"]),
            subscription: timestamp(&auth["chatgpt_subscription_active_until"])
                .or(self.subscription_until),
        }
    }
}
pub fn entitlement(value: &Value, account_id: &str) -> Option<i64> {
    let accounts = &value["accounts"];
    let matching = |r: &Value| r["account"]["account_id"].as_str() == Some(account_id);
    let row = accounts.get(account_id).or_else(|| match accounts {
        Value::Array(a) => a.iter().find(|r| matching(r)),
        Value::Object(m) => m.values().find(|r| matching(r)),
        _ => None,
    })?;
    if row["account"]["account_id"]
        .as_str()
        .is_some_and(|id| id != account_id)
    {
        return None;
    }
    timestamp(&row["entitlement"]["expires_at"])
        .or_else(|| timestamp(&row["account"]["expires_at"]))
}
// Queries stay separate from quota and switching. A missing date never invalidates a login.
fn query(a: &Account) -> Option<i64> {
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .build()
        .ok()?;
    let token = a.auth_json["tokens"]["access_token"].as_str()?;
    let get = |request: reqwest::blocking::RequestBuilder| -> Option<Value> {
        let response = request
            .bearer_auth(token)
            .send()
            .ok()?
            .error_for_status()
            .ok()?;
        serde_json::from_slice(&response.bytes().ok()?).ok()
    };
    let id = &a.account_id;
    let direct = get(client
        .get("https://chatgpt.com/backend-api/subscriptions")
        .query(&[("account_id", id)])
        .header("ChatGPT-Account-Id", id.as_str()));
    if let Some(v) = direct.filter(|v| v["account_id"].as_str().is_none_or(|s| s == id)) {
        if let Some(end) = timestamp(&v["active_until"]).or_else(|| timestamp(&v["expires_at"])) {
            return Some(end);
        }
    }
    let offset = -chrono::Local::now().offset().local_minus_utc() / 60;
    let response = get(client
        .get("https://chatgpt.com/backend-api/accounts/check/v4-2023-04-27")
        .query(&[("timezone_offset_min", offset)]))?;
    entitlement(&response, id)
}
pub fn update(s: &mut Store, id: &str, force: bool) -> Result<()> {
    let a = s.records.get(id).ok_or("账号已移除")?;
    let usage = s.usage.entry(id.to_owned()).or_default();
    if !force && now() - usage.checked < 6 * 3600 {
        return Ok(());
    }
    usage.checked = now();
    let plan = if usage.plan.is_empty() {
        a.plan_type.as_deref().unwrap_or("")
    } else {
        &usage.plan
    };
    if plan.eq_ignore_ascii_case("free") {
        usage.until = None;
        usage.subscription_error = false;
        return Ok(());
    }
    if let Some(end) = query(a) {
        usage.until = Some(end);
        usage.subscription_error = false;
        Ok(())
    } else {
        usage.subscription_error = true;
        Err("暂未获取最新订阅有效期，保留已有信息".into())
    }
}
