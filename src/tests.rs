use crate::{models::*, nas, store};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::json;

#[test]
fn masked_preview_never_changes_exported_content() {
    use crate::transfer::{Batch, Export, Format};
    let mut a = fixture("private-team");
    a.auth_json["tokens"]["access_token"] = json!("private".repeat(5000));
    let mut e = Export::new(vec![a.clone()]);
    let hidden = e.preview();
    assert!(
        !hidden.contains("private")
            && !hidden.contains("demo@example")
            && !hidden.contains("fixture")
    );
    let full = e.full.clone();
    e.reveal = true;
    assert!(e.preview().len() < full.len());
    assert_eq!(full, e.full);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("accounts.json");
    e.save(&file, "").unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), full);
    let mut b = Batch::default();
    b.parse(full.as_bytes());
    b.parse(full.as_bytes());
    assert_eq!(b.duplicates, 1);
    assert_eq!(b.rows[&a.id].revision(), a.revision());
    e.change(Format::Auth);
    assert!(!e.reveal);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&e.full).unwrap(),
        a.auth_json
    );
}
#[test]
fn multiple_accounts_and_bad_input() {
    use crate::transfer::{Batch, Export, Format};
    let mut e = Export::new(vec![fixture("a"), fixture("b")]);
    e.change(Format::Auth);
    assert!(e.format == Format::Cockpit);
    let mut b = Batch::default();
    b.parse(e.full.as_bytes());
    b.parse(b"broken");
    assert_eq!((b.rows.len(), b.invalid), (2, 1));
    e.change(Format::Backup);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("a.enc");
    e.save(&path, "sample").unwrap();
    assert_eq!(Batch::files(&[path], "sample").rows.len(), 2);
}

fn fixture(team: &str) -> Account {
    let payload = json!({"email":"demo@example.test","sub":"synthetic",
        "https://api.openai.com/auth":{"chatgpt_plan_type":"plus","chatgpt_account_id":team}});
    let fake = format!("fake.{}.fake", URL_SAFE_NO_PAD.encode(payload.to_string()));
    Account::parse(
        &json!({"tokens":{"access_token":"dummy","id_token":fake,"account_id":team,
        "refresh_token":"fixture"},"last_refresh":"2026-01-01T00:00:00Z"}),
    )
    .unwrap()
}
#[test]
fn imports_and_workspaces() {
    let mut a = fixture("work");
    a.pinned = true;
    a.note = "工作".into();
    assert_ne!(a.id, fixture("home").id);
    let cockpit = a.cockpit();
    assert_eq!(cockpit["account_id"], "work");
    assert_eq!(cockpit["account_note"], "工作");
    assert_eq!(Account::parse(&cockpit).unwrap().revision(), a.revision());
    let ai = json!({"codex_accounts":[{"auth_json":a.auth_json}]});
    assert_eq!(Account::parse(&rows(&ai)[0]).unwrap().id, a.id);
    assert!(Account::parse(&json!({"OPENAI_API_KEY":"not-a-key"})).is_err());
}
#[test]
fn deletion_and_offline_addition() {
    let a = fixture("home");
    let b = fixture("work");
    let mut local = Records::from([(a.id.clone(), a)]);
    let base = nas::versions(&local);
    local.insert(b.id.clone(), b.clone());
    let merged = nas::merge(&base, &local, &Records::new(), |_, _| {
        panic!("unnecessary conflict")
    })
    .unwrap();
    assert_eq!(merged.len(), 1);
    assert!(merged.contains_key(&b.id));
}
#[test]
fn concurrent_edits_require_choice() {
    let a = fixture("home");
    let mut local = Records::from([(a.id.clone(), a.clone())]);
    let base = nas::versions(&local);
    let mut remote = local.clone();
    local.get_mut(&a.id).unwrap().note = "one".into();
    remote.get_mut(&a.id).unwrap().auth_json["tokens"]["refresh_token"] = json!("rotated");
    assert!(nas::merge(&base, &local, &remote, |_, _| Err("conflict".into())).is_err());
    assert_eq!(
        nas::versions(&nas::merge(&base, &local, &remote, |_, _| Ok(false)).unwrap()),
        nas::versions(&remote)
    );
}
#[test]
fn stale_desktop_does_not_overwrite_remote() {
    let mut s = Store::default();
    let a = fixture("home");
    s.observe(Some(&a));
    let mut b = a.clone();
    b.auth_json["tokens"]["access_token"] = json!("new");
    s.records.insert(a.id.clone(), b.clone());
    assert!(!s.observe(Some(&a)));
    assert_eq!(s.records[&a.id].revision(), b.revision());
}
#[test]
fn backup_integrity() {
    let mut data = store::encrypt(b"[]", "fixture").unwrap();
    assert_eq!(store::decrypt(&data, "fixture").unwrap(), b"[]");
    assert!(store::decrypt(&data, "wrong").is_err());
    data[34] ^= 1;
    assert!(store::decrypt(&data, "fixture").is_err());
}
#[test]
fn simulate_switch() {
    use crate::{codex::restart, progress::Progress};
    for stop in ["cancel", "close", "write", "launch", "success"] {
        let progress = Progress::default();
        progress.step(2).unwrap();
        if stop == "cancel" {
            progress.cancel();
        }
        let calls = std::cell::RefCell::new(Vec::new());
        let stage = |name: &'static str| {
            calls.borrow_mut().push(name);
            progress.cancel();
            if name == stop {
                Err(name.to_string())
            } else {
                Ok(())
            }
        };
        let result = restart(
            &progress,
            || stage("close"),
            || {
                progress.step(4)?;
                progress.step(5)?;
                stage("write")
            },
            || stage("launch"),
        );
        let expected = match stop {
            "cancel" => vec![],
            "close" => vec!["close"],
            _ => vec!["close", "write", "launch"],
        };
        assert_eq!(calls.into_inner(), expected);
        assert_eq!(result.is_ok(), stop == "success");
        if stop == "success" {
            assert_eq!(progress.current(), 7);
        }
    }
}
#[test]
fn subscription_matches_account_and_not_token_expiry() {
    use crate::profile::{entitlement, timestamp};
    let v = json!({"accounts":{"a":{"account":{"account_id":"a"},"entitlement":{"expires_at":1700000000000_i64}}}});
    assert_eq!(entitlement(&v, "a"), Some(1700000000));
    assert_eq!(entitlement(&v, "b"), None);
    assert_eq!(timestamp(&json!("2023-11-14T22:13:20Z")), Some(1700000000));
    let mut account = fixture("test");
    account.auth_json["tokens"]["access_token"] = json!(format!(
        "x.{}.x",
        URL_SAFE_NO_PAD.encode(r#"{"exp":1700000000}"#)
    ));
    assert_eq!(account.profile().access, Some(1700000000));
    assert_eq!(account.profile().subscription, None);
    assert_eq!(crate::ui::details::duration(90120), "1天 1小时 2分");
}
#[test]
fn import_replaces_only_matching_identity_and_keeps_local_preferences() {
    let mut s = Store::default();
    let mut old = fixture("one");
    old.note = "personal".into();
    old.pinned = true;
    s.records.insert(old.id.clone(), old.clone());
    let mut new = fixture("one");
    new.note = "imported".into();
    new.auth_json["tokens"]["access_token"] = json!("new");
    let other = fixture("two");
    let rows = Records::from([(old.id.clone(), new.clone()), (other.id.clone(), other)]);
    let (_, changed) = crate::actions::merge_import(&mut s, rows.clone(), false, 0, 0);
    assert_eq!(changed.len(), 1);
    assert_eq!(s.records[&old.id].auth_json, old.auth_json);
    let (_, changed) = crate::actions::merge_import(&mut s, rows, true, 0, 0);
    assert_eq!(changed.len(), 2);
    let actual = &s.records[&old.id];
    assert_eq!(actual.auth_json, new.auth_json);
    assert_eq!(actual.note, "personal");
    assert!(actual.pinned);
    assert_eq!(s.records.len(), 2);
}
#[test]
fn cancel_login_rejects_late_callback_and_reopen() {
    use crate::progress::{Login, LoginPhase::*};
    let a = Login::new();
    let worker = a.clone();
    assert!(a.remaining() <= 600);
    assert!(!a.set(Reopen));
    assert!(worker.set(Waiting));
    assert!(a.set(Reopen));
    assert!(a.set(Cancelled));
    assert!(!worker.set(Saving));
    assert!(!worker.set(Waiting));
    assert_eq!(worker.phase(), Cancelled);
    let other = Login::new();
    assert!(other.set(Waiting));
    assert!(other.set(Saving));
    assert!(!other.set(Cancelled));
}

#[test]
fn recycle_preserves_details_and_purge_requires_trash() {
    let mut s = Store::default();
    let mut a = fixture("bin");
    a.note = "保留备注".into();
    let id = a.id.clone();
    s.put_account(a);
    s.usage.insert(
        id.clone(),
        Usage {
            time: 123,
            ..Default::default()
        },
    );
    s.switched.insert(id.clone(), 789);
    assert!(s.purge(&id).is_err());
    s.recycle(&id, true).unwrap();
    assert!(s.ordered(false).is_empty());
    assert_eq!(s.ordered(true)[0].note, "保留备注");
    assert!(s.move_account(&id, Movement::First).is_err());
    s.recycle(&id, false).unwrap();
    assert_eq!(s.ordered(false)[0].id, id);
    assert_eq!(s.usage[&id].time, 123);
    s.recycle(&id, true).unwrap();
    s.put_account(fixture("bin"));
    assert!(s.records[&id].trashed);
    s.purge(&id).unwrap();
    assert!(s.records.is_empty() && s.usage.is_empty() && s.switched.is_empty());
}

#[test]
fn manual_order_survives_active_change_and_sync() {
    let mut s = Store::default();
    let ids = ["a", "b", "c", "d"].map(|key| fixture(key).id);
    for key in ["a", "b", "c"] {
        s.put_account(fixture(key));
    }
    let before = s.records.clone();
    let base = nas::versions(&before);
    let order = |s: &Store| {
        s.ordered(false)
            .iter()
            .map(|a| a.id.clone())
            .collect::<Vec<_>>()
    };
    s.move_account(&ids[2], Movement::First).unwrap();
    s.active = Some(ids[1].clone());
    assert_eq!(order(&s), [2, 0, 1].map(|i| ids[i].clone()));
    s.move_account(&ids[2], Movement::Down).unwrap();
    s.move_account(&ids[0], Movement::Last).unwrap();
    s.move_account(&ids[1], Movement::Up).unwrap();
    s.recycle(&ids[0], true).unwrap();
    s.put_account(fixture("d"));
    assert_eq!(order(&s), [1, 2, 3].map(|i| ids[i].clone()));
    let remote = s
        .records
        .iter()
        .map(|(id, a)| (id.clone(), Account::parse(&a.cockpit()).unwrap()))
        .collect();
    let other = Store {
        records: nas::merge(&base, &before, &remote, |_, _| panic!()).unwrap(),
        ..Default::default()
    };
    assert_eq!(order(&other), order(&s));
    assert_eq!(other.ordered(true)[0].id, ids[0]);
}

#[test]
fn old_account_json_keeps_baseline() {
    let a = fixture("legacy");
    let mut row = serde_json::to_value(&a).unwrap();
    for field in ["position", "trashed"] {
        row.as_object_mut().unwrap().remove(field);
    }
    let restored: Account = serde_json::from_value(row).unwrap();
    assert!(!restored.trashed && restored.position.is_none());
    assert_eq!(
        restored.revision(),
        hash(json!([a.auth_json, a.note, a.pinned]).to_string())
    );
}

#[test]
fn distinguish_auth_network_and_rpc_errors_without_leaking_tokens() {
    use crate::codex::{rpc_failure, EXPIRED};
    assert_eq!(rpc_failure(&json!({"message":"401 unauthorized"})), EXPIRED);
    for text in [
        "401 refresh_token_reused",
        "403 Forbidden",
        "429",
        "503",
        "connection refused",
        "timeout",
        "refresh_token timeout",
        "unknown",
    ] {
        let reason = rpc_failure(&json!({"message":text,"data":"sensitive-marker"}));
        assert_ne!(reason, EXPIRED);
        assert!(!reason.contains("sensitive-marker"));
    }
}
#[test]
fn refresh_all_skips_recycled_accounts() {
    let mut s = Store::default();
    let a = fixture("trash");
    let id = a.id.clone();
    s.put_account(a);
    s.recycle(&id, true).unwrap();
    s.usage.insert(
        id.clone(),
        Usage {
            time: 42,
            error: "上次查询失败".into(),
            ..Default::default()
        },
    );
    let mut work = crate::actions::RefreshBatch::new(&s, true);
    assert!(work.next(&s).is_none());
    assert!(work.summary().contains("主页 0 个账号"));
    assert_eq!(s.usage[&id].time, 42);
    assert_eq!(s.usage[&id].error, "上次查询失败");
}
#[test]
fn cc_switch_store_round_trip_and_preview() {
    use crate::transfer::{Batch, Export, Format};
    let mut a = fixture("one");
    a.cc_id = Some("original-key".into());
    let b = fixture("two");
    let mut out = Export::new(vec![a.clone(), b.clone()]);
    out.change(Format::CcSwitch);
    assert!(out.error.is_empty());
    assert!(!out.preview().contains("original-key") && !out.preview().contains("fixture"));
    let value: serde_json::Value = serde_json::from_str(&out.full).unwrap();
    assert_eq!(value["version"], 2);
    assert_eq!(value["default_account_id"], "original-key");
    let row = &value["accounts"]["original-key"];
    assert_eq!(row["account_id"], "original-key");
    assert_eq!(row["chatgpt_account_id"], "one");
    assert_eq!(row["token_updated_at_ms"], 1767225600000_i64);
    assert!(row.get("access_token").is_none());
    let mut batch = Batch::default();
    batch.parse(out.full.as_bytes());
    assert_eq!((batch.rows.len(), batch.invalid), (2, 0));
    assert_eq!(batch.rows[&a.id].cc_id.as_deref(), Some("original-key"));
    assert!(batch.rows[&b.id].needs_access());
    batch.parse(out.full.as_bytes());
    assert_eq!(batch.duplicates, 2);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("codex_oauth_auth.json");
    out.save(&file, "").unwrap();
    assert_eq!(Batch::files(&[file], "").rows.len(), 2);
}
#[test]
fn cc_switch_bad_input_and_export_are_blocked() {
    use crate::transfer::{Batch, Export, Format};
    let mut a = fixture("workspace");
    let mut batch = Batch::default();
    for (key, w) in [("wrong", "workspace"), ("index", "other")] {
        batch.parse(json!({"version":2,"accounts":{"index":{"account_id":key,"chatgpt_account_id":w,"refresh_token":"fixture","id_token":a.auth_json["tokens"]["id_token"]}}}).to_string().as_bytes());
    }
    batch.parse(br#"{"version":1,"accounts":{"x":{"account_id":"x","refresh_token":"r"}}}"#);
    assert_eq!((batch.invalid, batch.rows.len()), (3, 0));
    a.auth_json["tokens"]["refresh_token"] = json!("");
    let mut out = Export::new(vec![a]);
    out.change(Format::CcSwitch);
    assert!(out.full.is_empty() && !out.error.is_empty());
    out.change(Format::Auth);
    assert!(!out.full.is_empty() && out.error.is_empty());
}
#[test]
fn v2_array_with_auth_json_and_ignored_settings() {
    let a = fixture("workspace");
    let data = json!({"version":2,"accounts":[{"label":"demo","authJson":a.auth_json,"updatedAt":1767225600000_i64}],"settings":{"secret":"ignored"}});
    let mut batch = crate::transfer::Batch::default();
    batch.parse(data.to_string().as_bytes());
    assert_eq!(batch.rows[&a.id].note, "demo");
    assert_eq!(batch.rows[&a.id].updated_at, 1767225600);
    assert!(!batch.rows[&a.id].needs_access());
    assert!(!batch.rows[&a.id].auth_json.to_string().contains("ignored"));
}

#[test]
fn refresh_yields_to_edits_and_skips_removed_rows() {
    let mut s = Store::default();
    let [a, b, c, d] = ["a", "b", "c", "d"].map(|k| fixture(k).id);
    for name in ["a", "b", "c", "d"] {
        s.put_account(fixture(name));
    }
    let mut batch = crate::actions::RefreshBatch::new(&s, true);
    assert_eq!(batch.next(&s), Some(a.clone()));
    s.records.get_mut(&a).unwrap().note = "后台刷新时编辑".into();
    batch.finish_row(false, false);
    assert!(batch.prioritize(&d));
    s.recycle(&b, true).unwrap();
    s.recycle(&c, true).unwrap();
    s.purge(&c).unwrap();
    assert_eq!(batch.next(&s), Some(d.clone()));
    batch.finish_row(true, false);
    assert_eq!(batch.next(&s), None);
    assert_eq!(s.records[&a].note, "后台刷新时编辑");
    assert!(batch.summary().contains("主页 2 个账号，额度失败 1"));
}

#[test]
fn webdav_is_unconfigured_and_opt_in_by_default() {
    let settings = Settings::default();
    assert!(settings.endpoint.is_empty());
    assert!(settings.username.is_empty());
    assert!(settings.password.is_empty());
    assert!(!settings.auto);
    let serialized = serde_json::to_value(&settings).unwrap();
    assert_eq!(serialized["endpoint"], "");
    assert_eq!(serialized["username"], "");
    assert_eq!(serialized["password"], "");
    assert_eq!(serialized["auto"], false);
}

#[test]
fn switch_checks_identity_and_only_renews_when_needed() {
    use crate::actions::switch_needs_refresh;
    let mut s = Store::default();
    let mut a = fixture("local");
    let id = a.id.clone();
    let at = 1_800_000_000;
    s.put_account(a.clone());
    assert!(switch_needs_refresh(&s, &id, at).unwrap());
    let payload = URL_SAFE_NO_PAD.encode(json!({"exp": at + 121}).to_string());
    a.auth_json["tokens"]["access_token"] = json!(format!("fake.{payload}.test"));
    s.put_account(a);
    assert!(!switch_needs_refresh(&s, &id, at).unwrap());
    assert!(switch_needs_refresh(&s, &id, at + 1).unwrap());
    assert!(switch_needs_refresh(&s, &id, at + 122).unwrap());
    s.usage.entry(id.clone()).or_default().expired = true;
    assert!(switch_needs_refresh(&s, &id, at).unwrap());
    s.recycle(&id, true).unwrap();
    assert!(switch_needs_refresh(&s, &id, at).is_err());
    s.records.insert(id.clone(), fixture("other"));
    assert!(switch_needs_refresh(&s, &id, at).is_err());
    assert!(switch_needs_refresh(&s, "missing", at).is_err());
}

#[test]
fn background_checks_respect_intervals_and_dirty_records() {
    use crate::actions::{sync_due, verification_due};
    let mut s = Store::default();
    let a = fixture("demo");
    let id = a.id.clone();
    s.put_account(a);
    s.settings.endpoint = "https://example.invalid/".into();
    s.settings.auto = true;
    s.settings.sync_minutes = 5;
    s.settings.refresh_minutes = 15;
    s.last_sync = now();
    s.base = nas::versions(&s.records);
    assert!(!sync_due(&s));
    assert!(verification_due(&s, &id));
    s.usage.entry(id.clone()).or_default().time = now();
    assert!(!verification_due(&s, &id));
    s.last_sync -= 301;
    assert!(sync_due(&s));
    s.last_sync = now();
    s.records.get_mut(&id).unwrap().note = "changed".into();
    assert!(sync_due(&s));
    s.settings.auto = false;
    s.settings.refresh_minutes = 0;
    s.usage.clear();
    assert!(!sync_due(&s));
    assert!(!verification_due(&s, &id));
}
