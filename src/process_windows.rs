use crate::models::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    io::Write,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

pub fn ps(script: &str, input: &[u8]) -> Result<Vec<u8>> {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows 路径缺失")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child = Command::new(exe)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-EncodedCommand",
            &STANDARD.encode(bytes),
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法运行 Windows PowerShell")?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input)
        .map_err(|_| "Windows 通信失败")?;
    let out = child.wait_with_output().map_err(|_| "Windows 组件异常")?;
    if !out.status.success() {
        return Err("Windows 操作失败".into());
    }
    Ok(out.stdout)
}
const DESKTOP: &str = include_str!("desktop.ps1");
pub fn close() -> Result<()> {
    let result = ps(&format!("$mode='close'\n{DESKTOP}"), &[])
        .map_err(|_| "无法确认默认桌面实例，请先从 Codex 托盘退出。未修改登录文件")?;
    if result.is_empty() {
        return Ok(());
    }
    let info = String::from_utf8_lossy(&result);
    let (pid, start) = info
        .split_once(',')
        .and_then(|(pid, t)| Some((pid.parse::<u32>().ok()?, t.parse::<u64>().ok()?)))
        .ok_or("无法核对桌面进程")?;
    let output = ps(
        &format!("$mode='force'\n$expectedPid={pid}\n$expectedStart={start}\n{DESKTOP}"),
        &[],
    )
    .map_err(|_| "桌面端已变化或无法退出，未修改登录文件")?;
    if !output.is_empty() {
        return Err("桌面端仍在运行，已停止切换".into());
    }
    Ok(())
}
pub fn launch() -> Result<()> {
    ps(&format!("$mode='launch'\n{DESKTOP}"), &[])
        .map(|_| ())
        .map_err(|_| "未能确认 Codex 窗口和服务已就绪，请检查桌面端或使用「恢复登录」".into())
}
pub fn startup(enabled: bool) -> Result<()> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .create_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
        .map_err(|_| "无法访问开机启动项")?
        .0;
    if enabled {
        let exe = std::env::current_exe().map_err(|_| "应用路径无效")?;
        key.set_value("CodexSwitcher", &format!("\"{}\"", exe.display()))
            .map_err(|_| "启动项写入失败")?;
    } else if let Err(e) = key.delete_value("CodexSwitcher") {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err("启动项删除失败".into());
        }
    }
    Ok(())
}
