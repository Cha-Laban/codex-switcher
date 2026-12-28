//! Explicitly approved, full-package updates from this project's public GitHub Releases.
//! No account data, WebDAV credentials, or private GitHub tokens are read by this module.
use fs2::FileExt;
use reqwest::blocking::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES: &str = "https://github.com/Cha-Laban/codex-switcher/releases";
const API: &str = "https://api.github.com/repos/Cha-Laban/codex-switcher/releases?per_page=100";
const PREFIX: &str = ".codex-switcher-update-";
const MAX_PACKAGE: u64 = 128 * 1024 * 1024;
const MAX_META: u64 = 4 * 1024 * 1024;
#[cfg(target_os = "macos")]
const BUNDLE_ID: &str = "com.cha-laban.codex-switcher";

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}
#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Clone, Debug)]
pub struct Available {
    pub version: String,
    pub preview: bool,
    pub notes: String,
    package: Asset,
    manifest: Asset,
}
#[derive(Clone)]
pub enum State {
    Idle,
    Checking,
    Current { checked: Instant, cached: bool },
    Available(Available),
    Downloading { received: u64, total: u64 },
    Verifying,
    Ready(Arc<Prepared>),
    Failed(String),
    Installed(String),
    Installing,
}
impl State {
    pub fn busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Verifying | Self::Installing
        )
    }
}

pub struct Prepared {
    pub version: String,
    dir: PathBuf,
    target: PathBuf,
    digest: String,
    handed_off: AtomicBool,
}
impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.handed_off.load(Ordering::Acquire) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

#[derive(Clone)]
pub struct Manager {
    state: Arc<Mutex<State>>,
    revision: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}
impl Manager {
    pub fn new() -> Self {
        let state = fs::read_to_string(result_path())
            .ok()
            .and_then(|s| {
                if let Some(m) = s.strip_prefix("ok:") {
                    Some(State::Installed(m.to_owned()))
                } else {
                    s.strip_prefix("error:")
                        .map(|m| State::Failed(m.to_owned()))
                }
            })
            .unwrap_or(State::Idle);
        let _ = fs::remove_file(result_path());
        Self {
            state: Arc::new(Mutex::new(state)),
            revision: Arc::new(AtomicU64::new(1)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn snapshot(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    fn set(&self, state: State) {
        *self.state.lock().unwrap() = state;
        self.revision.fetch_add(1, Ordering::Release);
    }
    pub fn check(&self) {
        let mut state = self.state.lock().unwrap();
        if state.busy() || matches!(&*state, State::Ready(_) | State::Available(_)) {
            return;
        }
        if let State::Current { checked, cached } = &mut *state {
            if checked.elapsed() < Duration::from_secs(60) {
                *cached = true;
                self.revision.fetch_add(1, Ordering::Release);
                return;
            }
        }
        *state = State::Checking;
        drop(state);
        self.revision.fetch_add(1, Ordering::Release);
        let this = self.clone();
        thread::spawn(move || {
            this.set(match check() {
                Ok(Some(v)) => State::Available(v),
                Ok(None) => State::Current {
                    checked: Instant::now(),
                    cached: false,
                },
                Err(e) => State::Failed(e),
            });
        });
    }
    pub fn download(&self) {
        let State::Available(update) = self.snapshot() else {
            return;
        };
        self.cancel.store(false, Ordering::Release);
        self.set(State::Downloading {
            received: 0,
            total: update.package.size,
        });
        let this = self.clone();
        thread::spawn(move || match prepare(&update, &this) {
            Ok(p) if !this.cancel.load(Ordering::Acquire) => this.set(State::Ready(Arc::new(p))),
            _ if this.cancel.load(Ordering::Acquire) => this.set(State::Available(update)),
            Ok(_) => this.set(State::Available(update)),
            Err(e) => this.set(State::Failed(e)),
        });
    }
    pub fn cancel(&self) {
        match self.snapshot() {
            State::Downloading { .. } | State::Verifying => {
                self.cancel.store(true, Ordering::Release)
            }
            State::Ready(_) => self.set(State::Idle),
            _ => {}
        }
    }
    pub fn install(&self) -> Result<()> {
        let State::Ready(p) = self.snapshot() else {
            return Err("请先下载并校验更新".into());
        };
        match start_helper(&p) {
            Ok(()) => {
                self.set(State::Installing);
                Ok(())
            }
            Err(e) => {
                self.set(State::Failed(e.clone()));
                Err(e)
            }
        }
    }
}

fn result_path() -> PathBuf {
    crate::store::root().join("update-result.txt")
}
fn preference_path() -> PathBuf {
    crate::store::root().join("update-auto-check")
}
pub fn auto_check() -> bool {
    fs::read_to_string(preference_path())
        .ok()
        .map(|v| v.trim() == "on")
        .unwrap_or(false)
}
pub fn save_auto_check(enabled: bool) -> Result<()> {
    crate::store::atomic(&preference_path(), if enabled { b"on" } else { b"off" })
}

fn version(s: &str) -> Option<[u32; 3]> {
    let parts: Vec<_> = s.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut n = [0; 3];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty()
            || !p.bytes().all(|c| c.is_ascii_digit())
            || (p.len() > 1 && p.starts_with('0'))
        {
            return None;
        }
        n[i] = p.parse().ok()?;
    }
    Some(n)
}
fn tag_version(tag: &str) -> Option<[u32; 3]> {
    version(tag.strip_prefix('v')?)
}
fn digest(asset: &Asset) -> Result<&str> {
    let h = asset
        .digest
        .as_deref()
        .and_then(|h| h.strip_prefix("sha256:"))
        .ok_or("GitHub 缺少 SHA256 摘要，已停止更新")?;
    if h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("GitHub 摘要格式无效".into());
    }
    Ok(h)
}
fn asset(release: &Release, name: &str, max: u64) -> Result<Asset> {
    let mut matches = release.assets.iter().filter(|a| a.name == name);
    let a = matches.next().ok_or("新版本尚未发布适用的安装包")?;
    if matches.next().is_some()
        || a.size == 0
        || a.size > max
        || a.browser_download_url != format!("{RELEASES}/download/{}/{name}", release.tag_name)
    {
        return Err("发行包元数据无效，已停止更新".into());
    }
    digest(a)?;
    Ok(a.clone())
}
fn platform_suffix() -> Result<&'static str> {
    #[cfg(target_os = "macos")]
    {
        // Preserve Universal installations instead of silently making them single-architecture.
        let exe = std::env::current_exe().map_err(|_| "无法定位当前应用")?;
        let mut magic = [0; 4];
        if File::open(exe)
            .and_then(|mut f| f.read_exact(&mut magic))
            .is_ok()
            && matches!(
                magic,
                [0xca, 0xfe, 0xba, 0xbe]
                    | [0xca, 0xfe, 0xba, 0xbf]
                    | [0xbe, 0xba, 0xfe, 0xca]
                    | [0xbf, 0xba, 0xfe, 0xca]
            )
        {
            return Ok("macos-universal.zip");
        }
    }
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("windows-x86_64.zip"),
        ("macos", "aarch64") => Ok("macos-arm64.zip"),
        ("macos", "x86_64") => Ok("macos-x86_64.zip"),
        _ => Err("当前系统不支持应用内更新，请手动下载安装包".into()),
    }
}
fn select(releases: Vec<Release>, current: &str, suffix: &str) -> Result<Option<Available>> {
    let current = version(current).ok_or("本机版本号无效")?;
    let Some(r) = releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| Some((tag_version(&r.tag_name)?, r)))
        .filter(|(v, _)| *v > current)
        .max_by_key(|(v, _)| *v)
        .map(|(_, r)| r)
    else {
        return Ok(None);
    };
    // Accept both stable and numeric preview releases, never drafts or downgrades.
    let package = asset(
        r,
        &format!("Codex-Switcher-{}-{suffix}", r.tag_name),
        MAX_PACKAGE,
    )?;
    let manifest = asset(r, "SHA256SUMS.txt", 64 * 1024)?;
    Ok(Some(Available {
        version: r.tag_name[1..].to_owned(),
        preview: r.prerelease,
        notes: r.body.as_deref().unwrap_or("").chars().take(1200).collect(),
        package,
        manifest,
    }))
}
fn permitted(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
fn client() -> Result<Client> {
    Client::builder()
        .user_agent("Codex-Switcher-Updater")
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || !permitted(attempt.url()) {
                attempt.error("untrusted update redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| "无法建立更新连接".into())
}
fn rate_limit(headers: &reqwest::header::HeaderMap, status: u16) -> Option<String> {
    let value = |key: &str| headers.get(key).and_then(|v| v.to_str().ok());
    if status != 429
        && !(status == 403
            && (value("x-ratelimit-remaining") == Some("0") || value("retry-after").is_some()))
    {
        return None;
    }
    let now = chrono::Local::now().timestamp();
    let reset = value("retry-after")
        .and_then(|s| s.parse::<i64>().ok())
        .and_then(|s| now.checked_add(s))
        .or_else(|| value("x-ratelimit-reset")?.parse().ok())
        .filter(|t| *t > now)
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0));
    Some(match reset {
        Some(t) => format!(
            "GitHub 已限流，请于本机时间 {} 后重试",
            t.with_timezone(&chrono::Local).format("%m-%d %H:%M:%S")
        ),
        None => "GitHub 已限流，请稍后重试".into(),
    })
}
fn get(c: &Client, url: &str) -> Result<reqwest::blocking::Response> {
    let parsed = reqwest::Url::parse(url).map_err(|_| "更新地址无效")?;
    if !permitted(&parsed) {
        return Err("拒绝不受信任的下载地址".into());
    }
    let mut request = c.get(parsed);
    if url == API || url.ends_with(".atom") || url.ends_with("/update.json") {
        request = request.timeout(Duration::from_secs(12));
    }
    let r = request
        .send()
        .map_err(|_| "连接 GitHub 失败，请检查网络后重试")?;
    if !r.status().is_success() {
        if let Some(message) = rate_limit(r.headers(), r.status().as_u16()) {
            return Err(message);
        }
        return Err(format!(
            "GitHub 请求失败 (HTTP {})，请稍后重试",
            r.status().as_u16()
        ));
    }
    Ok(r)
}
fn read_limited(r: impl Read, max: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    r.take(max + 1)
        .read_to_end(&mut data)
        .map_err(|_| "读取更新信息失败")?;
    if data.len() as u64 > max {
        return Err("更新信息超出大小限制".into());
    }
    Ok(data)
}
fn newest_tag(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let feed = doc.root_element();
    if !feed.has_tag_name(("http://www.w3.org/2005/Atom", "feed")) {
        return None;
    }
    let prefix = format!("{RELEASES}/tag/");
    feed.children()
        .filter(|n| n.has_tag_name("entry"))
        .flat_map(|entry| entry.children())
        .filter(|n| n.has_tag_name("link") && n.attribute("rel") == Some("alternate"))
        .filter_map(|n| n.attribute("href")?.strip_prefix(&prefix))
        .filter_map(|tag| Some((tag_version(tag)?, tag)))
        .max_by_key(|(v, _)| *v)
        .map(|(_, tag)| tag.to_owned())
}

fn check_with(suffix: &str, fetch: impl Fn(&str) -> Result<Vec<u8>>) -> Result<Option<Available>> {
    let feed = fetch(&format!("{RELEASES}.atom")).ok();
    let tag = feed
        .as_deref()
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(newest_tag);
    if let Some(tag) = tag.as_deref() {
        if tag_version(tag) <= version(CURRENT) {
            return Ok(None);
        }
        let url = format!("{RELEASES}/download/{tag}/update.json");
        if let Ok(bytes) = fetch(&url) {
            let release: Release =
                serde_json::from_slice(&bytes).map_err(|_| "发布清单格式无效")?;
            if release.tag_name != tag || release.draft {
                return Err("发布清单与版本不符，已停止更新".into());
            }
            return select(vec![release], CURRENT, suffix);
        }
    }
    // Older releases have no update.json. Never treat a broken feed as "up to date".
    let releases: Vec<Release> =
        serde_json::from_slice(&fetch(API)?).map_err(|_| "GitHub 返回的版本信息无效")?;
    if !releases.iter().any(|r| {
        !r.draft
            && tag_version(&r.tag_name).is_some()
            && tag
                .as_deref()
                .is_none_or(|t| tag_version(&r.tag_name) >= tag_version(t))
    }) {
        return Err("GitHub 发布信息尚未同步，请稍后重试".into());
    }
    select(releases, CURRENT, suffix)
}
fn check() -> Result<Option<Available>> {
    let c = client()?;
    check_with(platform_suffix()?, |url| {
        read_limited(get(&c, url)?, MAX_META)
    })
}
fn sha256(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn hash_file(path: &Path) -> Result<String> {
    let mut f = File::open(path).map_err(|_| "无法读取更新文件")?;
    let mut hash = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|_| "无法读取更新文件")?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn manifest_hash(text: &str, name: &str) -> Result<String> {
    let mut found = None;
    for line in text.lines() {
        let Some((hash, file)) = line.split_once("  ") else {
            continue;
        };
        if file != name {
            continue;
        }
        if found.is_some() || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("校验清单格式无效".into());
        }
        found = Some(hash.to_ascii_lowercase());
    }
    found.ok_or("校验清单缺少当前安装包".into())
}
fn manifest(c: &Client, a: &Available) -> Result<String> {
    let bytes = read_limited(get(c, &a.manifest.browser_download_url)?, 64 * 1024)?;
    if bytes.len() as u64 != a.manifest.size
        || !sha256(&bytes).eq_ignore_ascii_case(digest(&a.manifest)?)
    {
        return Err("校验清单未通过 GitHub SHA256 验证".into());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "校验清单不是有效文本")?;
    let h = manifest_hash(text, &a.package.name)?;
    if !h.eq_ignore_ascii_case(digest(&a.package)?) {
        return Err("GitHub 摘要与校验清单不一致".into());
    }
    Ok(h)
}
fn target_from_exe(exe: &Path) -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        if exe.file_name().and_then(|s| s.to_str()) != Some("codex-switcher")
            || exe
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                != Some("MacOS")
            || exe
                .parent()
                .and_then(Path::parent)
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                != Some("Contents")
        {
            return Err("请从 Applications 中的 Codex Switcher.app 运行后重试".into());
        }
        let target = exe.ancestors().nth(3).ok_or("应用目录无效")?.to_path_buf();
        validate_bundle(&target, None)?;
        Ok(target)
    }
    #[cfg(target_os = "windows")]
    {
        if exe.file_name().and_then(|s| s.to_str()) != Some("codex-switcher.exe") {
            return Err("请使用原始文件名 codex-switcher.exe 后重试".into());
        }
        Ok(exe.to_path_buf())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = exe;
        Err("当前系统不支持应用内安装".into())
    }
}
fn executable(target: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        target.join("Contents/MacOS/codex-switcher")
    }
    #[cfg(not(target_os = "macos"))]
    {
        target.to_path_buf()
    }
}
fn new_item(dir: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        dir.join("new/Codex Switcher.app")
    }
    #[cfg(not(target_os = "macos"))]
    {
        dir.join("new/codex-switcher.exe")
    }
}
fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    c
}
#[cfg(target_os = "macos")]
fn validate_bundle(app: &Path, expected: Option<&str>) -> Result<()> {
    if app.extension().and_then(|s| s.to_str()) != Some("app")
        || fs::symlink_metadata(app)
            .map_err(|_| "未找到应用包")?
            .file_type()
            .is_symlink()
    {
        return Err("应用包路径无效".into());
    }
    let plist = app.join("Contents/Info.plist");
    let read = |key: &str| -> Result<String> {
        let output = Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", key])
            .arg(&plist)
            .output()
            .map_err(|_| "无法验证应用信息")?;
        if !output.status.success() {
            return Err("应用信息无效".into());
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    if read("Print :CFBundleIdentifier")? != BUNDLE_ID
        || read("Print :CFBundleExecutable")? != "codex-switcher"
        || expected
            .is_some_and(|v| read("Print :CFBundleShortVersionString").ok().as_deref() != Some(v))
    {
        return Err("应用标识或版本不匹配".into());
    }
    if !executable(app).is_file() {
        return Err("应用缺少可执行文件".into());
    }
    Ok(())
}
fn safe_archive_entry(name: &str) -> bool {
    let name = name.strip_prefix("./").unwrap_or(name);
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains(':')
        && !name.split('/').any(|part| part == ".." || part == ".")
}
fn list_archive(mut command: Command, archive: &Path, mac: bool) -> Result<()> {
    let listing = command
        .arg(archive)
        .output()
        .map_err(|_| "无法读取安装包目录")?;
    if !listing.status.success() || listing.stdout.len() > 1024 * 1024 {
        return Err("安装包目录无效".into());
    }
    let text = std::str::from_utf8(&listing.stdout).map_err(|_| "安装包目录格式无效")?;
    let entries: Vec<_> = text.lines().map(|p| p.trim_end_matches('\r')).collect();
    if entries.is_empty() || entries.len() > 10000 {
        return Err("安装包文件列表无效".into());
    }
    if mac {
        if !entries.iter().all(|name| {
            safe_archive_entry(name)
                && (name == &"Codex Switcher.app"
                    || name.starts_with("Codex Switcher.app/")
                    || name.starts_with("__MACOSX/"))
        }) {
            return Err("安装包包含异常路径，已拒绝解压".into());
        }
    } else if entries.len() != 1
        || !safe_archive_entry(entries[0])
        || entries[0].strip_prefix("./").unwrap_or(entries[0]) != "codex-switcher.exe"
    {
        return Err("Windows 安装包文件列表与预期不符".into());
    }
    Ok(())
}
fn extract(dir: &Path, version: &str) -> Result<()> {
    let dest = dir.join("new");
    fs::create_dir(&dest).map_err(|_| "无法创建安装暂存目录")?;
    let archive = dir.join("package.zip");
    #[cfg(target_os = "macos")]
    {
        let mut list = Command::new("/usr/bin/unzip");
        list.arg("-Z1");
        list_archive(list, &archive, true)?;
        if !command("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(&archive)
            .arg(&dest)
            .status()
            .is_ok_and(|s| s.success())
        {
            return Err("安装包解压失败".into());
        }
        let app = new_item(dir);
        validate_bundle(&app, Some(version))?;
        if !command("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&app)
            .status()
            .is_ok_and(|s| s.success())
        {
            return Err("macOS 应用签名完整性检查失败".into());
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = version;
        let system = std::env::var_os("SystemRoot").ok_or("无法定位 Windows 系统工具")?;
        let tar = PathBuf::from(system).join("System32/tar.exe");
        let mut list = command(&tar);
        list.stdout(Stdio::piped()).arg("-tf");
        list_archive(list, &archive, false)?;
        if !command(tar)
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&dest)
            .status()
            .is_ok_and(|s| s.success())
        {
            return Err("安装包解压失败，请使用最新版 Windows 或手动下载".into());
        }
        let mut f = File::open(new_item(dir)).map_err(|_| "安装包缺少程序")?;
        let mut magic = [0u8; 2];
        f.read_exact(&mut magic).map_err(|_| "程序文件损坏")?;
        if &magic != b"MZ" {
            return Err("安装包不是 Windows 可执行文件".into());
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (archive, version);
        return Err("当前系统不支持应用内安装".into());
    }
    #[allow(unreachable_code)]
    Ok(())
}
fn stream_verified(
    input: &mut impl Read,
    out: &mut impl Write,
    size: u64,
    expected: &str,
    mut progress: impl FnMut(u64) -> Result<()>,
) -> Result<()> {
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    progress(0)?;
    loop {
        let n = input.read(&mut buffer).map_err(|_| "下载中断，请重试")?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > size {
            return Err("下载文件大小不匹配".into());
        }
        out.write_all(&buffer[..n])
            .map_err(|_| "写入失败，请检查磁盘空间")?;
        hasher.update(&buffer[..n]);
        progress(received)?;
    }
    if received != size || format!("{:x}", hasher.finalize()) != expected {
        return Err("安装包 SHA256 校验失败，未安装，请重新下载".into());
    }
    Ok(())
}
fn prepare(update: &Available, manager: &Manager) -> Result<Prepared> {
    let target = target_from_exe(&std::env::current_exe().map_err(|_| "无法定位当前应用")?)?;
    let parent = target.parent().ok_or("应用目录无效")?;
    // Same filesystem as the installed app: swap uses atomic renames, not copying over it.
    let dir = tempfile::Builder::new()
        .prefix(PREFIX)
        .tempdir_in(parent)
        .map_err(|_| "没有应用目录的写入权限；请移动到可写目录或手动安装")?;
    let c = client()?;
    let expected = manifest(&c, update)?;
    let mut r = get(&c, &update.package.browser_download_url)?;
    let mut f = File::create(dir.path().join("package.zip")).map_err(|_| "无法保存更新包")?;
    stream_verified(&mut r, &mut f, update.package.size, &expected, |received| {
        if manager.cancel.load(Ordering::Acquire) {
            return Err("已取消下载".into());
        }
        manager.set(State::Downloading {
            received,
            total: update.package.size,
        });
        Ok(())
    })?;
    f.sync_all().map_err(|_| "无法保存更新文件")?;
    drop(f);
    manager.set(State::Verifying);
    extract(dir.path(), &update.version)?;
    if manager.cancel.load(Ordering::Acquire) {
        return Err("已取消下载".into());
    }
    Ok(Prepared {
        version: update.version.clone(),
        dir: dir.keep(),
        target,
        digest: expected,
        handed_off: AtomicBool::new(false),
    })
}
fn helper_path(dir: &Path) -> PathBuf {
    dir.join(if cfg!(target_os = "windows") {
        "update-helper.exe"
    } else {
        "update-helper"
    })
}
fn start_helper(p: &Prepared) -> Result<()> {
    let helper = helper_path(&p.dir);
    fs::copy(
        std::env::current_exe().map_err(|_| "无法定位当前应用")?,
        &helper,
    )
    .map_err(|_| "无法准备更新程序")?;
    p.handed_off.store(true, Ordering::Release);
    let child = command(helper)
        .arg("--apply-verified-update")
        .arg(&p.dir)
        .arg(&p.target)
        .arg(&p.version)
        .arg(&p.digest)
        .spawn();
    if child.is_err() {
        p.handed_off.store(false, Ordering::Release);
        return Err("无法启动更新程序，请重试".into());
    }
    Ok(())
}
fn lock_app() -> Result<File> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(crate::store::root().join("app.lock"))
        .map_err(|_| "无法打开应用锁")?;
    let start = Instant::now();
    loop {
        if lock.try_lock_exclusive().is_ok() {
            return Ok(lock);
        }
        if start.elapsed() >= Duration::from_secs(45) {
            return Err("应用未退出，更新未安装".into());
        }
        thread::sleep(Duration::from_millis(250));
    }
}
fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    for i in 0..20 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(_) if i < 19 => thread::sleep(Duration::from_millis(250)),
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}
fn report(s: &str) {
    let _ = crate::store::atomic(&result_path(), s.as_bytes());
}
fn fail_dialog(s: &str) {
    rfd::MessageDialog::new()
        .set_title("Codex Switcher 更新失败")
        .set_description(s)
        .show();
}
fn restart(target: &Path) -> Result<std::process::Child> {
    command(executable(target))
        .spawn()
        .map_err(|_| "无法重新启动应用".into())
}

#[cfg(target_os = "windows")]
fn update_registry(target: &Path, version: &str) {
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
        RegKey,
    };
    if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\CodexSwitcher",
        KEY_READ | KEY_WRITE,
    ) {
        if let Ok(location) = k.get_value::<String, _>("InstallLocation") {
            if fs::canonicalize(target).ok().is_some_and(|t| {
                fs::canonicalize(Path::new(&location).join("codex-switcher.exe"))
                    .ok()
                    .as_ref()
                    == Some(&t)
            }) {
                let _ = k.set_value("DisplayVersion", &version);
            }
        }
    }
}
#[cfg(not(target_os = "windows"))]
fn update_registry(_: &Path, _: &str) {}

fn validate_request(dir: &Path, target: &Path, new_version: &str, digest: &str) -> Result<()> {
    // Never use a shell; the helper will not operate outside the original app's own directory.
    if version(new_version)
        .filter(|v| *v > version(CURRENT).unwrap_or([u32::MAX; 3]))
        .is_none()
        || !dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(PREFIX))
        || dir.parent() != target.parent()
        || std::env::current_exe()
            .ok()
            .and_then(|p| fs::canonicalize(p).ok())
            != fs::canonicalize(helper_path(dir)).ok()
        || target_from_exe(&executable(target))? != target
        || hash_file(&dir.join("package.zip"))? != digest
    {
        return Err("安装请求或校验信息无效，未替换当前应用".into());
    }
    if fs::symlink_metadata(dir)
        .map_err(|_| "暂存目录不存在")?
        .file_type()
        .is_symlink()
    {
        return Err("暂存目录无效".into());
    }
    if !target.exists()
        || !fs::symlink_metadata(target).is_ok_and(|m| !m.file_type().is_symlink())
        || !dir.join("package.zip").is_file()
    {
        return Err("原应用或更新包路径无效".into());
    }
    Ok(())
}
fn backup_path(dir: &Path) -> PathBuf {
    dir.join(if cfg!(target_os = "macos") {
        "Previous Codex Switcher.app"
    } else {
        "previous-codex-switcher.exe"
    })
}
fn swap_files(target: &Path, staged: &Path, backup: &Path) -> Result<()> {
    if backup.exists() {
        return Err("旧程序备份已存在，停止覆盖".into());
    }
    rename_retry(target, backup).map_err(|_| "无法备份旧程序，未替换当前应用")?;
    if rename_retry(staged, target).is_err() {
        if rename_retry(backup, target).is_err() {
            return Err(format!(
                "安装失败且无法恢复原路径，旧程序备份位于：{}",
                backup.display()
            ));
        }
        return Err("安装失败，已恢复旧程序".into());
    }
    Ok(())
}
fn apply(dir: &Path, target: &Path, new_version: &str) -> Result<()> {
    // Re-extract verified bytes before replacing the app; no stale mutable extracted file is used.
    fs::remove_dir_all(dir.join("new")).map_err(|_| "无法清理暂存目录")?;
    extract(dir, new_version)?;
    let lock = lock_app()?;
    let backup = backup_path(dir);
    let staged = new_item(dir);
    swap_files(target, &staged, &backup)?;
    report(&format!("ok:已安装 v{new_version}，已请求重新启动。"));
    drop(lock);
    let launched = restart(target);
    let mut child = match launched {
        Ok(c) => c,
        Err(e) => {
            let _lock = lock_app()?;
            let bad = dir.join("failed-new");
            if rename_retry(target, &bad).is_ok() && rename_retry(&backup, target).is_ok() {
                return Err(format!("{e}，已恢复旧程序"));
            }
            return Err(format!("{e}，旧程序备份位于：{}", backup.display()));
        }
    };
    thread::sleep(Duration::from_secs(3));
    if child.try_wait().ok().flatten().is_some() {
        // Roll back when the restarted process exits and no other instance owns the lock.
        if let Ok(lock) = lock_app() {
            let bad = dir.join("failed-new");
            if rename_retry(target, &bad).is_ok() && rename_retry(&backup, target).is_ok() {
                drop(lock);
                return Err("新版本启动失败，已恢复旧程序".into());
            }
        }
        return Err(format!(
            "新版本启动失败，旧程序备份位于：{}",
            backup.display()
        ));
    }
    update_registry(target, new_version);
    if backup.is_dir() {
        let _ = fs::remove_dir_all(&backup);
    } else {
        let _ = fs::remove_file(&backup);
    }
    let _ = fs::remove_file(dir.join("package.zip"));
    let _ = fs::write(dir.join("completed"), b"ok");
    let _ = fs::remove_dir_all(dir); // Windows may retain the running helper; next launch cleans it.
    Ok(())
}
/// Called before the GUI/single-instance lock. Returns true for the standalone helper invocation.
pub fn maybe_apply() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--apply-verified-update")) {
        return false;
    }
    let (Some(dir), Some(target), Some(v), Some(h)) =
        (args.next(), args.next(), args.next(), args.next())
    else {
        return true;
    };
    let (Some(v), Some(h)) = (v.to_str(), h.to_str()) else {
        return true;
    };
    let (dir, target) = (PathBuf::from(dir), PathBuf::from(target));
    if let Err(e) = validate_request(&dir, &target, v, h) {
        fail_dialog(&e);
        return true;
    }
    if let Err(e) = apply(&dir, &target, v) {
        report(&format!("error:{e}"));
        // Only restart the original application if no GUI instance currently owns its lock.
        if target.exists() && !backup_path(&dir).exists() {
            if let Ok(lock) = lock_app() {
                drop(lock);
                let _ = restart(&target);
            }
        }
        fail_dialog(&format!(
            "{e}\n可以在设置中重试，或从 GitHub Releases 手动下载安装。"
        ));
    }
    true
}

pub fn cleanup() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Ok(target) = target_from_exe(&exe) else {
        return;
    };
    let Some(parent) = target.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for e in entries.flatten() {
        if e.file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(PREFIX))
            && e.file_type().is_ok_and(|t| t.is_dir())
            && e.path().join("completed").is_file()
        {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feed(tag: &str) -> Vec<u8> {
        format!(
            r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry>
            <link rel="alternate" href="{RELEASES}/tag/{tag}"/>
            </entry></feed>"#
        )
        .into_bytes()
    }
    #[test]
    fn current_feed_avoids_api() {
        let result = check_with("windows-x86_64.zip", |url| {
            assert_eq!(url, format!("{RELEASES}.atom"));
            Ok(feed(&format!("v{CURRENT}")))
        });
        assert!(result.unwrap().is_none());
    }
    #[test]
    fn new_release_uses_public_metadata_without_api() {
        let suffix = "windows-x86_64.zip";
        let tag = "v999.0.0";
        let update = check_with(suffix, |url| {
            if url.ends_with(".atom") {
                return Ok(feed(tag));
            }
            assert_eq!(url, format!("{RELEASES}/download/{tag}/update.json"));
            let assets: Vec<_> = sample(tag, false, suffix)
                .assets
                .into_iter()
                .map(|a| {
                    serde_json::json!({
                        "name": a.name, "browser_download_url": a.browser_download_url,
                        "size": a.size, "digest": a.digest
                    })
                })
                .collect();
            Ok(serde_json::to_vec(&serde_json::json!({
                "tag_name": tag, "draft": false, "prerelease": true, "assets": assets
            }))
            .unwrap())
        })
        .unwrap()
        .unwrap();
        assert_eq!(update.version, "999.0.0");
    }
    #[test]
    fn missing_metadata_falls_back_but_does_not_hide_errors() {
        let result = check_with("macos-arm64.zip", |url| {
            if url == API {
                Err("限流".into())
            } else if url.ends_with(".atom") {
                Ok(feed("v999.0.0"))
            } else {
                assert_eq!(url, format!("{RELEASES}/download/v999.0.0/update.json"));
                Err("404".into())
            }
        });
        assert_eq!(result.unwrap_err(), "限流");
    }
    #[test]
    fn distinguishes_access_denied_from_rate_limit() {
        let mut headers = reqwest::header::HeaderMap::new();
        assert!(rate_limit(&headers, 403).is_none());
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert("x-ratelimit-reset", "4102444800".parse().unwrap());
        assert!(rate_limit(&headers, 403).unwrap().contains("本机时间"));
    }
    fn sample(tag: &str, draft: bool, suffix: &str) -> Release {
        let h = "a".repeat(64);
        let a = |name: &str| Asset {
            name: name.into(),
            browser_download_url: format!("{RELEASES}/download/{tag}/{name}"),
            size: 9,
            digest: Some(format!("sha256:{h}")),
        };
        Release {
            tag_name: tag.into(),
            draft,
            prerelease: true,
            body: None,
            assets: vec![
                a(&format!("Codex-Switcher-{tag}-{suffix}")),
                a("SHA256SUMS.txt"),
            ],
        }
    }
    #[test]
    fn selects_numeric_newest_including_preview_not_drafts() {
        let s = "windows-x86_64.zip";
        let r = select(
            vec![
                sample("v1.0.2", false, s),
                sample("v1.0.10", false, s),
                sample("v9.0.0", true, s),
                sample("v1.0.99-beta", false, s),
            ],
            "1.0.1",
            s,
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.version, "1.0.10");
        assert!(r.preview);
        assert!(select(vec![sample("v1.0.0", false, s)], "1.0.1", s)
            .unwrap()
            .is_none());
        assert!(version("1.00.1").is_none());
        assert!(version("1.0").is_none());
    }
    #[test]
    fn rejects_replaced_asset_url_missing_hash_and_wrong_platform() {
        let s = "macos-arm64.zip";
        let mut r = sample("v1.0.2", false, s);
        r.assets[0].browser_download_url = "https://example.org/payload".into();
        assert!(select(vec![r], "1.0.1", s).is_err());
        let mut r = sample("v1.0.2", false, s);
        r.assets[0].digest = None;
        assert!(select(vec![r], "1.0.1", s).is_err());
        assert!(select(
            vec![sample("v1.0.2", false, s)],
            "1.0.1",
            "macos-x86_64.zip"
        )
        .is_err());
    }
    #[test]
    fn manifest_matches_exact_asset_and_rejects_duplicates() {
        let h = "b".repeat(64);
        let line = format!("{h}  target.zip");
        assert_eq!(manifest_hash(&line, "target.zip").unwrap(), h);
        assert!(manifest_hash(&format!("{line}\n{line}"), "target.zip").is_err());
        assert!(manifest_hash(&line, "other.zip").is_err());
    }
    #[test]
    fn transfer_reports_progress_and_rejects_truncated_corrupted_cancelled() {
        let input = vec![17u8; 130000];
        let h = sha256(&input);
        let mut buf = Vec::new();
        let mut progress = Vec::new();
        stream_verified(
            &mut input.as_slice(),
            &mut buf,
            input.len() as u64,
            &h,
            |n| {
                progress.push(n);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(buf, input);
        assert_eq!(progress.first(), Some(&0));
        assert_eq!(progress.last(), Some(&(input.len() as u64)));
        assert!(progress.windows(2).all(|w| w[0] < w[1]));
        assert!(stream_verified(
            &mut &input[..100],
            &mut Vec::new(),
            input.len() as u64,
            &h,
            |_| Ok(())
        )
        .is_err());
        assert!(stream_verified(
            &mut input.as_slice(),
            &mut Vec::new(),
            input.len() as u64,
            &"0".repeat(64),
            |_| Ok(())
        )
        .is_err());
        assert!(
            stream_verified(&mut input.as_slice(), &mut Vec::new(), 0, &h, |_| Ok(())).is_err()
        );
        assert!(stream_verified(
            &mut input.as_slice(),
            &mut Vec::new(),
            input.len() as u64,
            &h,
            |n| if n > 0 { Err("cancel".into()) } else { Ok(()) }
        )
        .is_err());
    }
    #[test]
    fn archive_paths_are_checked() {
        assert!(safe_archive_entry(
            "Codex Switcher.app/Contents/MacOS/codex-switcher"
        ));
        assert!(safe_archive_entry("codex-switcher.exe"));
        for e in [
            "../escape",
            "/etc/passwd",
            "C:/Windows/x",
            "a/../b",
            "a\\..\\b",
        ] {
            assert!(!safe_archive_entry(e));
        }
    }
    #[test]
    fn successful_swap_preserves_previous_and_failed_swap_restores_it() {
        let d = tempfile::tempdir().unwrap();
        let current = d.path().join("installed");
        let staged = d.path().join("staged");
        let backup = d.path().join("backup");
        fs::write(&current, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        swap_files(&current, &staged, &backup).unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"new");
        assert_eq!(fs::read(&backup).unwrap(), b"old");
        fs::remove_file(&backup).unwrap();
        assert!(swap_files(&current, &staged, &backup).is_err());
        assert_eq!(fs::read(&current).unwrap(), b"new");
        assert!(!backup.exists());
    }
    #[test]
    fn redirects_only_to_https_github_assets() {
        for url in [
            "https://github.com/Cha-Laban/codex-switcher",
            "https://release-assets.githubusercontent.com/x",
        ] {
            assert!(permitted(&reqwest::Url::parse(url).unwrap()));
        }
        for url in [
            "http://github.com/x",
            "https://github.com.evil.example/x",
            "https://github.com:123/x",
            "https://name@github.com/x",
        ] {
            assert!(!permitted(&reqwest::Url::parse(url).unwrap()));
        }
    }
}
