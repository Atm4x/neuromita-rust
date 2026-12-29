//! Windows user-scoped store for explicit local edits. No service sees this file.
use super::Local;
use std::{fs, io::Write, path::Path};
use uuid::Uuid;

#[cfg(windows)]
fn code(bytes: &mut [u8], protect: bool) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| "本机预设过大。")?,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: the non-empty input and output are live for the duration of the
    // call. DPAPI allocates the output with LocalAlloc. Do not use machine scope.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 || output.pbData.is_null() {
        return Err("无法读写本机预设。请使用保存时的 Windows 账户。".into());
    }
    // SAFETY: this is the unique returned allocation. Copy first, wipe the
    // returned plaintext buffer, then release the allocation exactly once.
    let result = unsafe {
        let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let data = slice.to_vec();
        if !protect {
            slice.fill(0)
        }
        LocalFree(output.pbData.cast());
        data
    };
    Ok(result)
}
#[cfg(not(windows))]
fn code(_: &mut [u8], _: bool) -> Result<Vec<u8>, String> {
    Err("加密预设需要 Windows 用户账户。".into())
}

const LIMIT: u64 = 2 * 1024 * 1024;
pub(super) fn read(path: &Path) -> Result<Local, String> {
    let err = "本机 API 配置无法读取，已保留原文件。";
    match fs::metadata(path) {
        Ok(m) if !m.is_file() || m.len() == 0 || m.len() > LIMIT => return Err(err.into()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Local::default()),
        Err(_) => return Err(err.into()),
    }
    let mut bytes = fs::read(path).map_err(|_| err)?;
    let mut raw = code(&mut bytes, false)?;
    let data = serde_json::from_slice::<Local>(&raw);
    raw.fill(0);
    let local = data.map_err(|_| err)?;
    if local.schema != 1 || local.revision.is_nil() || local.edits.len() > 128 {
        return Err(err.into());
    }
    Ok(local)
}

pub(super) fn write(path: &Path, old: Uuid, next: &Local) -> Result<(), String> {
    let err = "无法保存 API 预设。请确认当前目录可写。";
    let runtime = path.parent().ok_or(err)?;
    fs::create_dir_all(runtime).map_err(|_| err)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(runtime.join("api-presets.lock"))
        .map_err(|_| err)?;
    lock.try_lock()
        .map_err(|_| "另一项预设编辑正在写入，请稍后重试。")?;
    if read(path)?.revision != old {
        return Err("预设在别处已更改，请重新打开设置。".into());
    }
    let mut raw = serde_json::to_vec(next).map_err(|_| err)?;
    let data = code(&mut raw, true);
    raw.fill(0);
    let encrypted = data?;
    if encrypted.len() > LIMIT as usize || next.edits.len() > 128 {
        return Err("本机预设过多。".into());
    }
    let temp = runtime.join(format!("{}.api.tmp", Uuid::new_v4()));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)
        .map_err(|_| err)?;
    let result = (|| -> std::io::Result<()> {
        f.write_all(&encrypted)?;
        f.sync_all()?;
        drop(f);
        if read(&temp).map(|a| a.revision).ok() != Some(next.revision) {
            return Err(std::io::Error::other(
                "credential store verification failed",
            ));
        }
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|_| err.to_string())
}
