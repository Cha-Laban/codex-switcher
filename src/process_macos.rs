// Platform-specific desktop discovery and lifecycle. No shell interpolation, no broad process kills.
use crate::{models::Result, store};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

static SELECTED: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
fn selected() -> &'static Mutex<Option<PathBuf>> {
    SELECTED.get_or_init(|| Mutex::new(None))
}

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn bundled_cli(bundle: &Path) -> Option<PathBuf> {
    let resources = bundle.join("Contents/Resources");
    [
        resources.join("codex"),
        resources.join("codex-cli/bin/codex"),
        resources.join("codex-cli/CodexCLI.app/Contents/MacOS/codex"),
    ]
    .into_iter()
    .find(|p| executable(p))
}

fn bundles() -> Vec<PathBuf> {
    let mut bases = vec![PathBuf::from("/Applications")];
    if let Some(home) = dirs::home_dir() {
        bases.push(home.join("Applications"));
    }
    let mut found = vec![];
    for base in bases {
        for name in ["ChatGPT.app", "Codex.app", "Codex Desktop.app"] {
            let path = base.join(name);
            if bundled_cli(&path).is_some() && main_executable(&path).is_some() {
                found.push(path);
            }
        }
    }
    found
}

fn main_executable(bundle: &Path) -> Option<PathBuf> {
    let out = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :CFBundleExecutable"])
        .arg(bundle.join("Contents/Info.plist"))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let name = std::str::from_utf8(&out.stdout).ok()?.trim();
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return None;
    }
    let path = bundle.join("Contents/MacOS").join(name);
    executable(&path).then_some(path)
}

fn processes() -> Result<Vec<PathBuf>> {
    let out = Command::new("/bin/ps")
        .args(["-ax", "-o", "comm="])
        .output()
        .map_err(|_| "无法查看桌面端进程")?;
    if !out.status.success() {
        return Err("无法检查桌面端进程".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| PathBuf::from(line.trim()))
        .collect())
}

fn inside(bundle: &Path, processes: &[PathBuf]) -> bool {
    processes
        .iter()
        .any(|path| path.starts_with(bundle.join("Contents")))
}

fn select() -> Result<PathBuf> {
    let apps = bundles();
    let ps = processes()?;
    let running: Vec<_> = apps.iter().filter(|a| inside(a, &ps)).collect();
    if running.len() > 1 {
        return Err("检测到多个 ChatGPT/Codex 实例，请先退出不需要的客户端".into());
    }
    running
        .first()
        .map(|p| (*p).clone())
        .or_else(|| apps.into_iter().next())
        .ok_or_else(|| {
            "未检测到包含 Codex 的官方 ChatGPT/Codex.app，请先安装到 Applications".into()
        })
}

pub fn cli() -> Result<PathBuf> {
    bundled_cli(&select()?).ok_or_else(|| "未找到官方 Codex app-server".into())
}

pub fn close() -> Result<()> {
    let bundle = select()?;
    *selected().lock().map_err(|_| "无法锁定桌面端")? = Some(bundle.clone());
    if !inside(&bundle, &processes()?) {
        return Ok(());
    }
    let main = main_executable(&bundle).ok_or("无法核实桌面端程序")?;
    // Only ask the verified bundle to quit normally. Never terminate other CLI/IDE sessions.
    if processes()?.contains(&main) {
        let out = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "on run argv\n tell application (item 1 of argv) to quit\nend run",
                "--",
            ])
            .arg(&bundle)
            .output()
            .map_err(|_| "无法请求桌面端退出，请手动退出后重试")?;
        if !out.status.success() {
            return Err("未能正常退出桌面端，请保存工作并手动退出后重试".into());
        }
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if !inside(&bundle, &processes()?) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    Err("桌面端仍在运行，未修改登录文件。请手动退出后重试".into())
}

pub fn launch() -> Result<()> {
    let bundle = selected()
        .lock()
        .map_err(|_| "无法锁定桌面端")?
        .take()
        .map(Ok)
        .unwrap_or_else(select)?;
    let main = main_executable(&bundle).ok_or("无法核实桌面端程序")?;
    let status = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(&bundle)
        .status()
        .map_err(|_| "无法打开桌面端")?;
    if !status.success() {
        return Err("无法打开桌面端，请手动启动后核对登录".into());
    }
    let deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < deadline {
        if processes()?.contains(&main) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    Err("未能确认桌面端已启动，请手动启动后核对账号或恢复登录".into())
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn startup(enabled: bool) -> Result<()> {
    let dir = dirs::home_dir()
        .ok_or("找不到用户目录")?
        .join("Library/LaunchAgents");
    let path = dir.join("com.cha-laban.codex-switcher.plist");
    if !enabled {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("无法删除开机启动项".into()),
        };
    }
    let current = std::env::current_exe().map_err(|_| "无法定位应用")?;
    let app = current
        .ancestors()
        .find(|p| p.extension().is_some_and(|x| x == "app"))
        .ok_or("请先将应用移入 Applications，再启用开机启动")?;
    let path_text = app.to_str().ok_or("应用路径无效")?;
    if !(app.starts_with("/Applications")
        || dirs::home_dir().is_some_and(|h| app.starts_with(h.join("Applications"))))
    {
        return Err("请先将应用移入 Applications，再启用开机启动".into());
    }
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>Label</key><string>com.cha-laban.codex-switcher</string><key>ProgramArguments</key><array><string>/usr/bin/open</string><string>-a</string><string>{}</string></array><key>RunAtLoad</key><true/></dict></plist>",
        xml(path_text)
    );
    store::atomic(&path, plist.as_bytes())
}
