use crate::{codex, dialogs::*, models::*, nas, process, store};
#[derive(Clone)]
pub enum Action {
    Login,
    Capture,
    Import(Records, bool, usize, usize),
    Move(String, Movement),
    Recycle(String, bool),
    Note(String, String),
    Remove(String),
    Refresh(Option<String>),
    Quota(String),
    Switch(String),
    Subscription(String),
    Restore,
    SaveSettings(Settings),
    Sync,
    Tick(bool, bool),
    Init,
}
pub(crate) fn merge_import(
    s: &mut Store,
    staged: Records,
    overwrite: bool,
    duplicates: usize,
    invalid: usize,
) -> (String, Vec<String>) {
    let mut changed = Vec::new();
    let existing = staged
        .keys()
        .filter(|id| s.records.contains_key(*id))
        .count();
    let add = staged.len() - existing;
    for (id, item) in staged {
        if !overwrite && s.records.contains_key(&id) {
            continue;
        }
        s.put_account(item);
        s.usage.remove(&id);
        changed.push(id);
    }
    (
        format!(
            "已新增 {add}，替换 {}，跳过 {}，异常 {invalid}",
            if overwrite { existing } else { 0 },
            duplicates + if overwrite { 0 } else { existing }
        ),
        changed,
    )
}
fn sync(s: &mut Store, manual: bool) -> Result<()> {
    if s.settings.endpoint.is_empty() {
        return Err("请先在设置中配置 WebDAV".into());
    }
    match nas::sync(s, manual) {
        Ok(message) => {
            s.sync_info = message;
            store::save(s)
        }
        Err(e) => {
            s.sync_info = e.clone();
            Err(e)
        }
    }
}
fn auto(s: &Store) -> bool {
    s.settings.auto && !s.settings.endpoint.is_empty()
}
fn scan(s: &mut Store) -> Result<bool> {
    let active = codex::current()?
        .as_ref()
        .and_then(|v| Account::parse(v).ok());
    Ok(s.observe(active.as_ref()))
}
// A batch yields after each account. UI actions run between rows, so the next
// query always uses the latest store, including edits and credential rotations.
#[derive(Default)]
pub struct RefreshBatch {
    remaining: std::collections::VecDeque<String>,
    pub done: usize,
    failed: usize,
    subscriptions: usize,
    pub manual: bool,
}
impl RefreshBatch {
    pub fn new(s: &Store, manual: bool) -> Self {
        Self {
            remaining: s.ordered(false).into_iter().map(|a| a.id.clone()).collect(),
            manual,
            ..Default::default()
        }
    }
    pub fn next(&mut self, s: &Store) -> Option<String> {
        while let Some(id) = self.remaining.pop_front() {
            if s.records.get(&id).is_some_and(|a| !a.trashed) {
                return Some(id);
            }
        }
        None
    }
    pub fn prioritize(&mut self, id: &str) -> bool {
        if let Some(index) = self.remaining.iter().position(|k| k == id) {
            self.remaining.remove(index);
            self.remaining.push_front(id.into());
            return true;
        }
        false
    }
    pub fn finish_row(&mut self, failed: bool, subscription_failed: bool) {
        self.done += 1;
        self.failed += usize::from(failed);
        self.subscriptions += usize::from(!failed && subscription_failed);
    }
    pub fn summary(&self) -> String {
        let mut message = format!("已查询主页 {} 个账号，额度失败 {}", self.done, self.failed);
        if self.subscriptions > 0 {
            message.push_str(&format!("，订阅查询失败 {}", self.subscriptions))
        }
        message
    }
}
fn refresh(s: &mut Store, id: &str) -> Result<String> {
    codex::refresh(s, id)?;
    let _ = crate::profile::update(s, id, false);
    Ok(if s.usage[id].subscription_error {
        "额度已刷新，订阅有效期查询失败"
    } else {
        "额度已刷新"
    }
    .into())
}
// An access token's expiry is a scheduling hint, not proof of server-side validity.
pub(crate) fn switch_needs_refresh(s: &Store, id: &str, at: i64) -> Result<bool> {
    let target = s.records.get(id).ok_or("目标账号不存在")?;
    if target.trashed {
        return Err("请先从回收站恢复账号".into());
    }
    let parsed = Account::parse(&target.auth_json)?;
    if parsed.id != id {
        return Err("登录凭据与目标账号不一致，请重新导入".into());
    }
    let expiry = parsed.profile().access;
    Ok(s.usage.get(id).is_some_and(|u| u.expired)
        || expiry.is_none_or(|expires| expires <= at + 120))
}

pub(crate) fn verification_due(s: &Store, id: &str) -> bool {
    let minutes = s.settings.refresh_minutes;
    minutes > 0 && s.records.get(id).is_some_and(|a| !a.trashed)
        && s.usage.get(id).is_none_or(|u| now() - u.time >= (minutes * 60) as i64)
}

pub(crate) fn sync_due(s: &Store) -> bool {
    auto(s) && (now() - s.last_sync >= (s.settings.sync_minutes * 60) as i64
        || nas::versions(&s.records) != s.base)
}

fn apply(s: &mut Store, action: Action, progress: &crate::progress::Progress) -> Result<String> {
    match action {
        Action::Init | Action::Tick(..) => {
            let (pull, query) = match action {
                Action::Init => (true, true),
                Action::Tick(p, q) => (p, q),
                _ => unreachable!(),
            };
            let changed = scan(s)?;
            if auto(s) && (pull || changed || query) {
                store::save(s)?;
                if let Err(e) = sync(s, false) {
                    if e != nas::OFFLINE {
                        return Err(e);
                    }
                }
            }
            return Ok(String::new());
        }
        Action::Login | Action::Capture => {
            let a = if matches!(action, Action::Login) {
                codex::login(progress.login.as_ref().ok_or("授权任务未初始化")?)?
            } else {
                Account::parse(&codex::current()?.ok_or("未找到本机登录")?)?
            };
            let id = a.id.clone();
            s.put_account(a);
            s.usage.remove(&id);
            if s.records[&id].trashed {
                return Ok("凭据已更新，账号仍在回收站".into());
            }
            store::save(s)?;
            if let Err(e) = codex::refresh(s, &id) {
                return Ok(format!("已保存账号，{e}"));
            }
            return Ok("账号已保存".into());
        }
        Action::Import(mut rows, overwrite, duplicates, invalid) => {
            let mut failures = Vec::new();
            rows.retain(|id, a| {
                if !a.needs_access() || (!overwrite && s.records.contains_key(id)) {
                    return true;
                }
                if let Some(old) = s.records.get(id).filter(|old| {
                    old.auth_json["tokens"]["refresh_token"]
                        == a.auth_json["tokens"]["refresh_token"]
                }) {
                    a.auth_json = old.auth_json.clone();
                    return true;
                }
                if let Err(e) = codex::complete_cc_import(a) {
                    failures.push(format!("{} · {e}", a.email));
                    return false;
                }
                true
            });
            if rows.is_empty() && !failures.is_empty() {
                return Err(format!(
                    "CC Switch 导入失败 {} 个，原账号未修改。{}",
                    failures.len(),
                    failures[0]
                ));
            }

            let (mut message, ids) = merge_import(s, rows, overwrite, duplicates, invalid);
            if !failures.is_empty() {
                message.push_str(&format!(
                    "，授权失败 {} 个。{}",
                    failures.len(),
                    failures[0]
                ))
            }
            if !ids.is_empty() {
                store::save(s)?;
                let mut failures = 0;
                let mut in_trash = 0;
                for id in ids {
                    if s.records[&id].trashed {
                        in_trash += 1;
                        continue;
                    }
                    if refresh(s, &id).is_err() {
                        failures += 1;
                    }
                }
                if in_trash > 0 {
                    message.push_str(&format!("，{in_trash} 个仍在回收站"))
                }
                if failures > 0 {
                    message.push_str(&format!("，额度查询失败 {failures}"));
                }
            }
            return Ok(message);
        }
        Action::Move(id, direction) => {
            s.move_account(&id, direction)?;
            return Ok("排序已更新".into());
        }
        Action::Recycle(id, trash) => {
            s.recycle(&id, trash)?;
            return Ok(if trash {
                "已移入回收站"
            } else {
                "已恢复到主页"
            }
            .into());
        }
        Action::Note(id, note) => {
            let a = s.records.get_mut(&id).ok_or("账号已移除")?;
            a.note = note.chars().take(120).collect();
            a.updated_at = now();
        }
        Action::Remove(id) => {
            let a = s.records.get(&id).ok_or("账号已移除")?;
            confirm(&format!("彻底删除 {}？若已配置同步，后续同步将从远程账号库删除，无法从回收站恢复。不会退出桌面端或清除历史备份。",a.label()))?;
            s.purge(&id)?;
            return Ok("已彻底删除".into());
        }
        Action::Refresh(id) => {
            scan(s)?;
            if auto(s) {
                store::save(s)?;
                if let Err(e) = sync(s, false) {
                    if e != nas::OFFLINE {
                        return Err(e);
                    }
                }
            }
            return match id {
                Some(id) => refresh(s, &id),
                None => Ok(String::new()),
            };
        }
        Action::Quota(id) => {
            if s.records.get(&id).is_none_or(|a| a.trashed) {
                return Ok(String::new());
            }
            return refresh(s, &id);
        }
        Action::Subscription(id) => {
            crate::profile::update(s, &id, true)?;
            return Ok("订阅信息已刷新".into());
        }
        Action::Switch(id) => {
            progress.step(0)?;
            scan(s)?;
            progress.step(1)?;
            let renew = switch_needs_refresh(s, &id, now())?;
            progress.step(2)?;
            if renew {
                codex::refresh(s, &id)?;
            }
            codex::switch(s, Some(&id), progress)?;
            s.switch_timings.insert(id.clone(), progress.elapsed_ms());
            s.switched.insert(id, now());
            return Ok("已重启桌面端并核对登录文件".into());
        }
        Action::Restore => {
            confirm("将关闭桌面端并恢复上一次登录文件，继续吗？")?;
            codex::switch(s, None, progress)?;
            return Ok("已恢复登录".into());
        }
        Action::SaveSettings(next) => {
            if next.startup != s.settings.startup {
                process::startup(next.startup)?;
            }
            if next.endpoint != s.settings.endpoint
                || next.folder != s.settings.folder
                || next.username != s.settings.username
            {
                s.base.clear();
                s.last_sync = 0;
                s.sync_info.clear();
            }
            s.settings = next;
            return Ok("设置已保存".into());
        }
        Action::Sync => {
            scan(s)?;
            store::save(s)?;
            sync(s, true)?;
            return Ok(s.sync_info.clone());
        }
    }
    Ok("账号已更新".into())
}
pub fn run(s: &mut Store, action: Action, progress: &crate::progress::Progress) -> Result<String> {
    // Finish the local transaction before letting the UI schedule background sync.
    if matches!(action, Action::Switch(_) | Action::Restore) {
        let result = apply(s, action, progress);
        store::save(s)?;
        return result;
    }
    let old = nas::versions(&s.records);
    let configured = matches!(&action,Action::SaveSettings(next) if next.endpoint!=s.settings.endpoint || next.folder!=s.settings.folder || next.username!=s.settings.username || next.password!=s.settings.password || next.auto!=s.settings.auto);
    let force = matches!(action, Action::Import(..));
    let result = apply(s, action, progress);
    store::save(s)?;
    let pending = nas::versions(&s.records);
    if auto(s) && result.is_ok() && (configured || ((force || old != pending) && pending != s.base))
    {
        if let Err(err) = sync(s, false) {
            return result.map(|message| format!("{message} · 本机已保存，{err}"));
        }
    }
    result
}
