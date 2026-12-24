use crate::models::*;
use aes_gcm::{
    aead::{rand_core::RngCore, Aead, OsRng},
    Aes256Gcm, KeyInit, Nonce,
};
#[cfg(target_os = "windows")]
use std::ptr;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
#[cfg(target_os = "windows")]
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};

pub fn root() -> PathBuf {
    dirs::data_local_dir()
        .expect("local application data directory")
        .join("CodexSwitcher")
}
pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or("文件路径无效")?;
    fs::create_dir_all(dir).map_err(|_| "无法创建目录")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|_| "无法创建临时文件")?;
    tmp.write_all(data)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| "文件写入失败")?;
    tmp.persist(path).map_err(|_| "文件被占用，未替换")?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut _,
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    // DPAPI allocates the result for the logged-in Windows user. Copy it before LocalFree.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 || out.pbData.is_null() {
            return Err("Windows 无法保护或解锁本地缓存".into());
        }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}
// Separate from portable exports: the per-device key never leaves the login Keychain.
#[cfg(target_os = "macos")]
fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use security_framework::passwords::{get_generic_password, set_generic_password};
    const SERVICE: &str = "com.cha-laban.codex-switcher.local";
    const ACCOUNT: &str = "local-v1";
    let key = match get_generic_password(SERVICE, ACCOUNT) {
        Ok(key) => key,
        Err(e) if e.code() == -25300 && encrypt && !root().join("local.dat").exists() => {
            let mut key = vec![0u8; 32];
            OsRng.fill_bytes(&mut key);
            set_generic_password(SERVICE, ACCOUNT, &key).map_err(|_| "无法保存钥匙串密钥")?;
            key
        }
        Err(_) => return Err("无法从钥匙串解锁本地账号库".into()),
    };
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| "本地密钥无效")?;
    if encrypt {
        let mut out = b"CSM1".to_vec();
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        out.extend_from_slice(&nonce);
        out.extend(
            cipher
                .encrypt(Nonce::from_slice(&nonce), data)
                .map_err(|_| "本地加密失败")?,
        );
        Ok(out)
    } else {
        if data.len() < 32 || !data.starts_with(b"CSM1") {
            return Err("本地账号库格式无效".into());
        }
        cipher
            .decrypt(Nonce::from_slice(&data[4..16]), &data[16..])
            .map_err(|_| "本地账号库解密失败".into())
    }
}
pub fn load() -> Result<Store> {
    let path = root().join("local.dat");
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&protect(&data, false)?)
            .map_err(|_| "缓存损坏，请先备份 local.dat".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
        Err(_) => Err("无法读取缓存".into()),
    }
}
pub fn save(store: &Store) -> Result<()> {
    let bytes = serde_json::to_vec(store).map_err(|_| "账号库序列化失败")?;
    atomic(&root().join("local.dat"), &protect(&bytes, true)?)
}

// Optional portable password-protected export.
fn cipher(password: &str, salt: &[u8]) -> Result<Aes256Gcm> {
    if password.is_empty() {
        return Err("备份密码不能为空".into());
    }
    let mut key = [0; 32];
    argon2::Argon2::default()
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|_| "密码派生失败")?;
    Ok(Aes256Gcm::new((&key).into()))
}
pub fn encrypt(data: &[u8], password: &str) -> Result<Vec<u8>> {
    let mut buf = vec![0; 32];
    buf[..4].copy_from_slice(b"CS01");
    OsRng.fill_bytes(&mut buf[4..]);
    let encrypted = cipher(password, &buf[4..20])?
        .encrypt(Nonce::from_slice(&buf[20..32]), data)
        .map_err(|_| "加密失败")?;
    buf.extend(encrypted);
    Ok(buf)
}
pub fn decrypt(data: &[u8], password: &str) -> Result<Vec<u8>> {
    if data.len() < 48 || !data.starts_with(b"CS01") {
        return Err("备份格式不正确".into());
    }
    cipher(password, &data[4..20])?
        .decrypt(Nonce::from_slice(&data[20..32]), &data[32..])
        .map_err(|_| "密码错误或备份损坏".into())
}
