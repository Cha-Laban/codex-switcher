use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
pub const STEPS: [(&str, &str); 8] = [
    ("检查本机登录", "读取当前账号及配置"),
    ("同步账号库", "核对本机和 WebDAV 版本"),
    ("验证目标账号", "通过 Codex 服务检查授权"),
    ("退出原客户端", "正在退出桌面端，请先保存正在运行的任务"),
    ("保存当前登录", "回收最新登录信息并创建恢复备份"),
    ("写入目标账号", "原子替换登录文件"),
    ("启动 Codex", "等待新桌面窗口和应用服务就绪"),
    ("核对登录身份", "核对重启后的本机登录文件"),
];
const CANCELLED: usize = usize::MAX;
#[derive(Default, Clone)]
pub struct Progress {
    step: Arc<AtomicUsize>,
    pub login: Option<Login>,
}
impl Progress {
    pub fn current(&self) -> usize {
        self.step.load(Ordering::SeqCst)
    }
    pub fn cancelled(&self) -> bool {
        self.current() == CANCELLED
    }
    pub fn cancel(&self) {
        let _ = self
            .step
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < 3).then_some(CANCELLED)
            });
    }
    pub fn step(&self, n: usize) -> crate::models::Result<()> {
        self.step
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |s| {
                (s != CANCELLED).then_some(n)
            })
            .map(|_| ())
            .map_err(|_| "已取消，未关闭客户端".into())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LoginPhase {
    Starting,
    Waiting,
    BrowserFailed,
    Reopen,
    Cancelled,
    Saving,
}
// Match the official Codex App Server browser-login limit (10 minutes).
const LOGIN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10 * 60);

#[derive(Clone)]
pub struct Login {
    phase: Arc<std::sync::Mutex<LoginPhase>>,
    pub deadline: std::time::Instant,
}
impl Login {
    pub fn new() -> Self {
        Self {
            phase: Arc::new(std::sync::Mutex::new(LoginPhase::Starting)),
            deadline: std::time::Instant::now() + LOGIN_TIMEOUT,
        }
    }
    pub fn phase(&self) -> LoginPhase {
        *self.phase.lock().unwrap()
    }
    pub fn remaining(&self) -> u64 {
        self.deadline
            .saturating_duration_since(std::time::Instant::now())
            .as_secs_f64()
            .ceil() as u64
    }
    // Once cancelled, a late browser callback must not commit a login.
    pub fn set(&self, next: LoginPhase) -> bool {
        use LoginPhase::*;
        let mut phase = self.phase.lock().unwrap();
        if matches!(*phase, Cancelled | Saving)
            || (next == Reopen && !matches!(*phase, Waiting | BrowserFailed))
        {
            return false;
        }
        *phase = next;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn browser_login_has_ten_minute_deadline() {
        let before = Instant::now();
        let login = Login::new();
        let after = Instant::now();
        assert!(login.deadline >= before + Duration::from_secs(600));
        assert!(login.deadline <= after + Duration::from_secs(600));
        assert!(login.remaining() <= 600);
    }

    #[test]
    fn expired_login_countdown_saturates_at_zero() {
        let mut login = Login::new();
        login.deadline = Instant::now() - Duration::from_secs(1);
        assert_eq!(login.remaining(), 0);
    }

    #[test]
    fn reopening_keeps_deadline_and_cancel_blocks_late_success() {
        let login = Login::new();
        let deadline = login.deadline;
        assert!(login.set(LoginPhase::Waiting));
        assert!(login.set(LoginPhase::Reopen));
        assert!(login.set(LoginPhase::Waiting));
        assert_eq!(login.deadline, deadline);
        let callback = login.clone();
        assert!(login.set(LoginPhase::Cancelled));
        assert!(!callback.set(LoginPhase::Saving));
        assert_eq!(login.phase(), LoginPhase::Cancelled);
    }
}
