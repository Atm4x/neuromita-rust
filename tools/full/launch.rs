#![windows_subsystem = "windows"]
// Build with rustc --edition 2024. This bootstrapper owns no game settings.
use std::{
    env,
    fs::{self, File},
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 43832;
const CREATE_NO_WINDOW: u32 = 0x08000000;
const PYTHON: &str = "libs/python/python.exe";
const GAME_DIR: &str = "NeuroMita-Unity-Native";
const PLAYER: &str = "NeuroMita-Unity.exe";

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        table: *mut u32,
        size: *mut u32,
        order: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(rights: u32, inherit: i32, pid: u32) -> isize;
    fn QueryFullProcessImageNameW(h: isize, flags: u32, path: *mut u16, len: *mut u32) -> i32;
    fn CloseHandle(h: isize) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(h: isize, msg: *const u16, title: *const u16, flags: u32) -> i32;
}
fn alert(s: &str) {
    let msg: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let title: Vec<u16> = "米塔全功能版 · F 盘\0".encode_utf16().collect();
    unsafe {
        MessageBoxW(0, msg.as_ptr(), title.as_ptr(), 0x40);
    }
}
fn owner(python: &Path) -> Result<Option<u32>, String> {
    // IPv4 TCP_TABLE_OWNER_PID_LISTENER. The first DWORD is the count,
    // followed by six DWORDs per MIB_TCPROW_OWNER_PID.
    let mut buf = vec![0u32; 32768];
    let mut bytes = (buf.len() * 4) as u32;
    if unsafe { GetExtendedTcpTable(buf.as_mut_ptr(), &mut bytes, 0, 2, 3, 0) } != 0 {
        return Err("无法检查本机端口，未启动。".into());
    }
    let mut result = None;
    for row in buf[1..].chunks_exact(6).take(buf[0] as usize) {
        if u16::from_be(row[2] as u16) != PORT {
            continue;
        }
        let pid = row[5];
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        let ok = unsafe {
            let h = OpenProcess(0x1000, 0, pid);
            if h == 0 {
                false
            } else {
                let found = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len);
                CloseHandle(h);
                found != 0
            }
        };
        if !ok
            || row[1].to_ne_bytes() != [127, 0, 0, 1]
            || result.is_some()
            || fs::canonicalize(std::ffi::OsString::from_wide(&path[..len as usize]))
                .ok()
                .as_deref()
                != Some(python)
        {
            return Err("43832 已被其他程序使用。没有连接或停止该程序。".into());
        }
        result = Some(pid);
    }
    Ok(result)
}

fn game_active() -> Result<bool, String> {
    let tasklist = PathBuf::from(env::var_os("SystemRoot").ok_or("找不到 Windows 目录")?)
        .join("System32/tasklist.exe");
    let out = Command::new(tasklist)
        .args(["/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|_| "无法检查游戏状态")?;
    if !out.status.success() {
        return Err("无法确认游戏状态".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().any(|s| {
        matches!(
            s.split(',')
                .next()
                .unwrap_or("")
                .trim_matches('"')
                .to_ascii_lowercase()
                .as_str(),
            "neuromita.exe" | "neuromita-unity.exe"
        )
    }))
}
fn command(exe: &Path, cwd: &Path, root: &Path) -> Command {
    let mut c = Command::new(exe);
    c.current_dir(cwd);
    for (k, _) in env::vars_os() {
        let name = k.to_string_lossy().to_uppercase();
        if name.starts_with("NEUROMITA_") || name.starts_with("PYTHON") || name.starts_with("QT_") {
            c.env_remove(k);
        }
    }
    for flag in [
        "AUTO_UPDATE",
        "AUTO_UPDATE_CHECK",
        "AUTO_UPDATE_UNITY",
        "AUTO_UPDATE_UNITY_CHECK",
    ] {
        c.env(flag, "0");
    }
    c.env("NEUROMITA_BASE_DIR", root)
        .env("NEUROMITA_SHARED_TRANSFER_DIR", root.join("GameTransfer"))
        .env("NEUROMITA_STARTUP_MODE", "full")
        .env("NEUROMITA_SERVER_PORT", PORT.to_string())
        .env("NEUROMITA_SERVER_HOST", "127.0.0.1")
        .env("PYTHONUTF8", "1")
        .env("HF_HOME", root.join("cache/hf"))
        .env("TORCH_HOME", root.join("cache/torch"))
        .env("TEMP", root.join("temp"))
        .env("TMP", root.join("temp"));
    c
}
fn run(action: &str) -> Result<(), String> {
    let exe = env::current_exe().map_err(|_| "找不到启动器")?;
    let root = exe.parent().ok_or("找不到安装目录")?;
    let base = root.canonicalize().map_err(|_| "无法确认安装目录")?;
    if !base
        .to_string_lossy()
        .eq_ignore_ascii_case(r"\\?\F:\new language\NeuroMita-Full")
    {
        return Err("仅支持独立安装目录 F 盘 NeuroMita-Full。".into());
    }
    let native = root.join(GAME_DIR);
    let python = root.join(PYTHON);
    let identity = python.canonicalize().map_err(|_| "缺少 F 盘 Python")?;
    if action == "--probe" {
        return owner(&identity)?.ok_or_else(|| "未监听".into()).map(|_| ());
    }
    for file in [
        root.join("Full.pyz"),
        python.clone(),
        native.join(PLAYER),
        native.join("NeuroMita-Unity_Data/Managed/Assembly-CSharp.dll"),
        root.join("Settings/settings.json"),
        root.join("Histories/world.db"),
        root.join("Lib/core/PyQt6"),
        root.join("Prompts"),
    ] {
        if !file.canonicalize().is_ok_and(|p| p.starts_with(&base)) {
            return Err(format!("文件缺失或指向外部目录\n{}", file.display()));
        }
    }
    for dir in [
        "temp",
        "cache",
        "GameTransfer",
        "Settings",
        "Histories",
        "Lib",
        "Models",
        "checkpoints",
    ] {
        let p = root.join(dir);
        fs::create_dir_all(&p).map_err(|_| "不能访问本机资源目录")?;
        if !p.canonicalize().is_ok_and(|p| p.starts_with(&base)) {
            return Err("发现外部目录链接，已停止启动。".into());
        }
    }
    if action == "--check" {
        owner(&identity)?;
        return Ok(());
    }
    let play = match action {
        "--game" => true,
        "--panel" => false,
        _ => return Err("未知启动方式".into()),
    };
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("temp/starting.lock"))
        .map_err(|_| "无法打开启动锁")?;
    lock.try_lock().map_err(|_| "面板正在启动，请稍候。")?;
    if play && game_active()? {
        return Err(
            "有游戏正在运行。请先正常退出当前游戏再切换。也可以单独打开全功能面板。".into(),
        );
    }
    let state = root.join("temp/panel.pid");
    let pid = if let Some(pid) = owner(&identity)? {
        if fs::read_to_string(&state)
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            != Some(pid)
        {
            return Err("43832 的后端不是由该启动器启动的，请检查。".into());
        }
        if !play {
            alert("F 盘全功能面板已运行，请从任务栏切换。");
        }
        pid
    } else {
        let mut child = command(&python, root, root)
            .args(["-S", "-B", "Full.pyz"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("面板启动失败 {e}"))?;
        fs::write(&state, child.id().to_string()).map_err(|_| "不能保存面板进程编号")?;
        let started = Instant::now();
        loop {
            if child.try_wait().map_err(|_| "读取启动状态失败")?.is_some() {
                return Err("面板已退出，请查看 F 盘 Logs 目录。".into());
            }
            if let Some(found) = owner(&identity)? {
                if found != child.id() {
                    return Err("发现非预期的监听进程，未启动游戏。".into());
                }
                break found;
            }
            if started.elapsed() > Duration::from_secs(120) {
                return Err("面板尚未监听 43832。待面板就绪后可再点启动游戏。".into());
            }
            thread::sleep(Duration::from_millis(500));
        }
    };
    if play {
        if game_active()? || owner(&identity)? != Some(pid) {
            return Err("游戏或端口状态已改变，请确认面板已就绪。".into());
        }
        command(&native.join(PLAYER), &native, root)
            .arg(format!(
                "-nm-transfer-root={}",
                root.join("GameTransfer").display()
            ))
            .spawn()
            .map_err(|e| format!("游戏启动失败 {e}"))?;
    }
    Ok(())
}
fn main() {
    let action = env::args().nth(1).unwrap_or_else(|| "--panel".into());
    if let Err(err) = run(&action) {
        if !matches!(action.as_str(), "--check" | "--probe") {
            alert(&err);
        }
        eprintln!("{err}");
        std::process::exit(1)
    }
}
