//! Double-click launcher for the supplied Native Windows build. The client
//! never inherits service credentials. Start the listener first, check its
//! instance ID and live settings, and only then allow the client to connect.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

const PORT: u16 = 43831;
use neuromita::panel::presets::{Book, Config};
#[derive(Serialize, Deserialize)]
struct Instance {
    id: Uuid,
    #[serde(default)]
    trial: bool,
    #[serde(default)]
    panel_key: Option<Uuid>,
    pid: u32,
    vision: String,
    data_dir: PathBuf,
}
fn read_json(path: &Path) -> Result<Value, String> {
    let input = fs::read_to_string(path).map_err(|_| format!("无法读取 {}", path.display()))?;
    serde_json::from_str(input.trim_start_matches('\u{feff}'))
        .map_err(|_| format!("JSON 格式不正确，请检查 {}", path.display()))
}

fn connect(port: u16) -> io::Result<TcpStream> {
    let address: SocketAddr = ([127, 0, 0, 1], port).into();
    TcpStream::connect_timeout(&address, Duration::from_millis(300))
}

fn check_listener(
    mut stream: TcpStream,
    expected: &Instance,
    stopping: bool,
    require_idle: bool,
) -> Result<(), String> {
    fn hello(stream: &mut TcpStream) -> io::Result<(Value, Value)> {
        let limit = Some(Duration::from_secs(3));
        stream.set_read_timeout(limit)?;
        stream.set_write_timeout(limit)?;
        for msg in [
            json!({"action":"hello","client_role":"launcher"}),
            json!({"action":"get_settings"}),
        ] {
            writeln!(stream, "{msg}")?;
        }
        let mut frames = BufReader::new(stream.take(65536)).lines();
        let mut read = || -> io::Result<Value> {
            let line = frames.next().ok_or(io::ErrorKind::UnexpectedEof)??;
            Ok(serde_json::from_str(&line)?)
        };
        Ok((read()?, read()?))
    }
    let (ack, state) = hello(&mut stream).map_err(|_| "监听端口没有返回正确的 Native 握手。")?;
    if ack["type"] != "hello_ack" || ack["launch_id"] != json!(expected.id) {
        return Err("此端口的后端不属于这个启动器，已保留现有进程。".into());
    }
    if !stopping && ack["console_invites"] != true {
        return Err("当前后端未启用控制台邀请，请先用「停止后端.cmd」停止上一个版本。".into());
    }
    if !stopping && ack["pocket_chat"] != true {
        return Err("当前服务不支持游戏内电脑和手机聊天，请先停止旧版后端。".into());
    }
    if !stopping && ack["city_districts"] != true {
        return Err("旧后端无法识别零点环城的街区。请退出游戏并停止旧后端，再重新启动。".into());
    }
    if require_idle && ack["panel_idle"] != true {
        return Err("游戏正在连接或模型请求尚未结束，已保留后端。".into());
    }
    if !stopping && ack["native_interactions"] != true {
        return Err("当前后端缺少互动许可功能，请先用「停止后端」退出旧后端。".into());
    }
    if !stopping
        && (ack["desktop_panel"] != true
            || ack["roster_version"] != 1
            || ack["preset_editor"] != true
            || expected.panel_key.is_none())
    {
        return Err("当前服务不支持 API 预设面板，请停止旧版后再启动。".into());
    }
    let settings = &state["body"]["settings"];
    if state["type"] != "loaded_settings"
        || !settings["VOICE_ON"].is_boolean()
        || (settings["VOICE_ON"] == true && ack["desktop_speech"] != true)
        || settings["MIC_ACTIVE"] != false
        || !settings["MITA_CAMERA_CONTINUOUS"].is_boolean()
        || !settings["MITA_CAMERA_ENABLED"].is_boolean()
        || !settings["MITA_CAMERA_ON_DEMAND"].is_boolean()
        || (expected.vision == "off" && settings["MITA_CAMERA_ENABLED"] != false)
        || (settings["MITA_CAMERA_ENABLED"] == false
            && (settings["MITA_CAMERA_CONTINUOUS"] != false
                || settings["MITA_CAMERA_ON_DEMAND"] != false))
    {
        return Err("语音或镜头设置检查未通过，已阻止启动游戏。".into());
    }
    Ok(())
}

// Native derives its handshake, HeadPat, HomeChat and HandHold directories
// from the game installation. The command line flag alone cannot move them.
fn transfer(root: &Path) -> PathBuf {
    root.join("GameTransfer")
}

fn trial_id(runtime: &Path, instance: &Instance) -> Result<Uuid, String> {
    let invalid = "测试存档信息不匹配，未切换。";
    let id = instance
        .data_dir
        .file_name()
        .and_then(|v| v.to_str())
        .and_then(|v| Uuid::parse_str(v).ok())
        .filter(|v| !v.is_nil())
        .ok_or(invalid)?;
    let expected = runtime.join("Trials").join(id.to_string());
    if !instance.trial
        || instance.data_dir != expected
        || expected.canonicalize().map_err(|_| invalid)?
            != runtime
                .canonicalize()
                .map_err(|_| invalid)?
                .join("Trials")
                .join(id.to_string())
    {
        return Err(invalid.into());
    }
    Ok(id)
}

fn game(root: &Path) -> Result<(), String> {
    let dir = root.join("Game");
    let mut cmd = Command::new(dir.join("NeuroMita.exe"));
    cmd.current_dir(&dir)
        .arg(format!("-nm-transfer-root={}", transfer(root).display()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for name in [
        "NEUROMITA_PANEL_KEY",
        "NEUROMITA_NATIVE_API",
        "OPENAI_API_KEY",
        "GEMINI_API_KEY",
        "NEUROMITA_VISION_KEY",
        "NEUROMITA_TRANSFER_ROOT",
        "NEUROMITA_FISH_PRESET_FILE",
    ] {
        cmd.env_remove(name);
    }
    cmd.spawn()
        .map_err(|error| format!("客户端启动失败。{error}"))?;
    Ok(())
}

fn show(instance: &Instance, port: u16) {
    if instance.trial {
        println!("Rust 独立测试档 · 未连接旧记忆库");
    }
    println!("米塔后端已就绪    127.0.0.1:{port}    PID {}", instance.pid);
    println!(
        "对话与密钥见 API 预设    视觉模式  {}    TTS 见语音设置，麦克风关闭",
        instance.vision
    );
    println!("存档  {}", instance.data_dir.display());
}

fn run() -> Result<(), String> {
    let root = env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .ok_or("无法定位目录")?
        .to_owned();
    let mut args = env::args().skip(1);
    let mut mode = "start";
    let mut vision = None;
    let mut data = None;
    let mut port = PORT;
    let mut fresh = false;
    let mut resume = false;
    let mut saved_trial = None;
    let mut switch_from = None;
    let mut current = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fresh" => fresh = true,
            "--resume-trial" => resume = true,
            "--switch-from" | "--current" => {
                let id = Uuid::parse_str(&args.next().ok_or("缺少实例编号")?)
                    .map_err(|_| "实例编号无效")?;
                if arg == "--current" {
                    current = Some(id)
                } else {
                    switch_from = Some(id)
                }
            }
            "--backend-only" => mode = "backend",
            "--check" => mode = "check",
            "--status" => mode = "status",
            "--stop" => mode = "stop",
            "--stop-if-idle" => mode = "idle",
            "--data" => data = Some(PathBuf::from(args.next().ok_or("缺少存档路径")?)),
            "--port" => {
                port = args
                    .next()
                    .ok_or("缺少端口")?
                    .parse()
                    .map_err(|_| "端口无效")?
            }
            "--vision" => vision = Some(args.next().ok_or("缺少视觉模式")?),
            _ => return Err(
                "支持 --backend-only、--check、--status、--stop 和 --vision gemini|deepseek|off。"
                    .into(),
            ),
        }
    }
    if (resume && (switch_from.is_none() || fresh || port != PORT || vision.is_some()))
        || (switch_from.is_some() && mode != "backend")
        || (fresh && !matches!(mode, "start" | "backend"))
        || (current.is_some() && (mode != "start" || fresh || switch_from.is_some()))
        || ((fresh || switch_from.is_some() || current.is_some()) && data.is_some())
    {
        return Err("测试档和自定义存档或管理操作不能混用。".into());
    }
    if port == 0
        || (port != PORT && (mode == "start" || (mode == "backend" && data.is_none() && !fresh)))
    {
        return Err("临时端口仅支持独立存档的后台模式。".into());
    }
    let runtime = root.join("Runtime");
    fs::create_dir_all(&runtime).map_err(|_| "请解压到可写的本地目录再运行。")?;
    let lock =
        File::create(runtime.join(format!("start-{port}.lock"))).map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "已有启动器正在执行，请等它完成。")?;
    let state = runtime.join(format!("backend-{port}.json"));
    let mut running = match connect(port) {
        Ok(stream) => {
            let instance: Instance = read_json(&state)
                .ok()
                .and_then(|v| serde_json::from_value(v).ok())
                .ok_or_else(|| format!("端口 {port} 已有其他进程在使用。请先关闭旧后端。"))?;
            check_listener(
                stream,
                &instance,
                mode == "stop",
                mode == "idle" || switch_from.is_some(),
            )?;
            Some(instance)
        }
        Err(_) => None,
    };
    if let Some(expected) = switch_from.or(current)
        && running.as_ref().map(|x| x.id) != Some(expected)
    {
        return Err("当前后端已更换，未切换存档。".into());
    }
    if mode == "stop" || mode == "idle" || mode == "status" || switch_from.is_some() {
        let Some(instance) = running.take() else {
            println!("后端未运行。");
            return Ok(());
        };
        if mode == "status" {
            show(&instance, port);
            return Ok(());
        }
        if switch_from.is_some() {
            if resume {
                saved_trial = Some(trial_id(&runtime, &instance)?);
                vision = Some(instance.vision.clone());
                fresh = true;
            }
            if !fresh && !instance.trial {
                return Err("当前已经是正式档。".into());
            }
            let config = Config::open(&root)?;
            Book::open(&root)?.runtime(&config.vision)?;
        }
        let stop = runtime.join(format!("{}.stop", instance.id));
        File::create_new(&stop).map_err(|e| e.to_string())?;
        let started = Instant::now();
        while connect(port).is_ok() || stop.exists() {
            if started.elapsed() > Duration::from_secs(15) {
                return Err("后端正在退出，请稍后查看状态。".into());
            }
            thread::sleep(Duration::from_millis(150));
        }
        let _ = fs::remove_file(&state);
        println!("已发送正常关闭请求，监听端口已释放。");
        if switch_from.is_none() {
            return Ok(());
        }
    }
    let mut config = Config::open(&root)?;
    if let Some(selected) = vision {
        config.vision = selected;
    }
    if let Some(temporary) = data {
        config.data_dir = temporary;
    }
    config.data_dir = root.join(config.data_dir);
    config.settings_dir = root.join(config.settings_dir);
    // The original launcher checks all processes named NeuroMita before
    // opening its player. Give the Rust service its own process name so a
    // background listener cannot be mistaken for a running Unity client.
    let core = root.join("Core/CappieBackend.exe");
    let prompts = root.join("Prompts");
    for path in [
        &core,
        &root.join("Game/NeuroMita.exe"),
        &root.join("Game/UnityPlayer.dll"),
        &root.join("Game/NeuroMita_Data/Managed/Assembly-CSharp.dll"),
        &root.join("Game/NeuroMita_Data/StreamingAssets/Native20/Truth/zero-city.bundle"),
        &root.join("Game/NeuroMita_Data/StreamingAssets/Native20/Truth/zero-hour.bundle"),
        &root.join("Game/NeuroMita_Data/StreamingAssets/Native20/Truth/factory.bundle"),
        &root.join("Game/NeuroMita_Data/StreamingAssets/Native20/Truth/shattered.bundle"),
        &root.join("Game/NeuroMita_Data/StreamingAssets/Native20/HeadPat/pair172.bundle"),
        &root.join("Game/NeuroMita_Data/StreamingAssets/Native20/HeadPat/kiss15s.bundle"),
        &root.join("Game/NeuroMita_Data/StreamingAssets/Native20/HeadPat/hug-gaze.frames"),
        &root.join("米塔面板.exe"),
        &root.join("Game/NeuroMita_Data/StreamingAssets/Native20/GyaruMita/gyaru.bundle"),
    ] {
        if !path.is_file() {
            return Err(format!("安装文件缺失。{}", path.display()));
        }
    }
    for who in neuromita::character::CharacterId::ALL {
        let dir = prompts.join(who.as_str()).join("Default");
        for part in ["identity.txt", "main_template.txt", "react_template.txt"] {
            let path = dir.join(part);
            if !path.is_file() || fs::read_to_string(&path).map_or(true, |s| s.trim().is_empty()) {
                return Err(format!("角色设定缺失或无法读取。{}", path.display()));
            }
        }
    }
    if mode == "check" {
        let selection = Book::open(&root)?.runtime(&config.vision)?;
        println!(
            "本地文件和预设匹配。对话 {}，视觉 {}，TTS 见语音设置。未发送模型请求。",
            selection.chat.model(),
            config.vision
        );
        return Ok(());
    }
    if let Some(instance) = running {
        if fresh {
            return Err("请从 Rust 面板首页新建测试档。现有后端未关闭。".into());
        }
        if current.is_some() && instance.trial {
            trial_id(&runtime, &instance)?;
            config.data_dir.clone_from(&instance.data_dir);
        }
        if instance.data_dir != config.data_dir || instance.vision != config.vision {
            return Err("运行中的存档或视觉模式不同，请先停止已有后端再切换。".into());
        }
        show(&instance, port);
        return if mode == "start" { game(&root) } else { Ok(()) };
    }
    let selection = Book::open(&root)?.runtime(&config.vision)?;
    let id = Uuid::new_v4();
    let profile = saved_trial.unwrap_or(id);
    if fresh {
        let trials = runtime.join("Trials");
        fs::create_dir_all(&trials).map_err(|_| "无法访问测试目录")?;
        if !trials
            .canonicalize()
            .map_err(|_| "无法定位测试目录")?
            .starts_with(runtime.canonicalize().map_err(|_| "无法定位运行目录")?)
        {
            return Err("测试目录指向外部位置，已停止。".into());
        }
        config.data_dir = trials.join(profile.to_string());
        if saved_trial.is_none() {
            fs::create_dir(&config.data_dir).map_err(|_| "无法新建空白测试档")?;
        }
    }
    let panel_key = Uuid::new_v4();
    let log = runtime.join(format!("{id}.log"));
    let stderr = File::create_new(&log).map_err(|e| e.to_string())?;
    let stdout = stderr.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(core);
    cmd.env_remove("NEUROMITA_TRIAL_ID");
    if fresh {
        cmd.env("NEUROMITA_TRIAL_ID", profile.to_string());
    }
    cmd.current_dir(&runtime)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .args([
            "--serve",
            "--model",
            selection.chat.model(),
            "--character",
            neuromita::panel::roles::ConversationOptions::default()
                .home
                .as_str(),
            "--listen",
            "127.0.0.1:0",
            "--unity-port",
            &port.to_string(),
            "--openai-endpoint",
            &selection.endpoint,
            "--openai-output",
            "text",
            "--data-dir",
        ])
        .arg(&config.data_dir)
        .env("RUST_LOG", "warn,neuromita=info")
        .env("NO_COLOR", "1")
        .env("NEUROMITA_PROMPTS_DIR", &prompts)
        .env("NEUROMITA_REFERENCE_SETTINGS", &config.settings_dir)
        .env_remove("NEUROMITA_DISABLE_TTS")
        .env("NEUROMITA_DESKTOP_SPEECH", "1")
        .env(
            "NEUROMITA_TRANSFER_ROOT",
            if port == PORT {
                transfer(&root)
            } else if fresh {
                config.data_dir.join("GameTransfer")
            } else {
                runtime.join(format!("probe-{port}")).join("GameTransfer")
            },
        )
        .env("NEUROMITA_LAUNCH_ID", id.to_string())
        .env("NEUROMITA_PANEL_KEY", panel_key.to_string())
        .env("NEUROMITA_VISION_MODE", &config.vision)
        .env("NEUROMITA_MAX_OUTPUT_TOKENS", "512")
        .env_remove("OPENAI_API_KEY")
        .env("NEUROMITA_NATIVE_API", selection.revision.to_string())
        .env_remove("NEUROMITA_FISH_PRESET_FILE")
        .env_remove("NEUROMITA_MEMORY_EMBEDDING_MODEL")
        .env_remove("GEMINI_API_KEY")
        .env_remove("NEUROMITA_VISION_KEY")
        .env_remove("NEUROMITA_VISION_MODEL")
        .env_remove("NEUROMITA_VISION_ENDPOINT");
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn().map_err(|e| format!("Rust 后端无法启动。{e}"))?;
    drop(cmd);
    let instance = Instance {
        id,
        trial: fresh,
        panel_key: Some(panel_key),
        pid: child.id(),
        vision: config.vision,
        data_dir: config.data_dir,
    };
    let mut saved = File::create(&state)
        .and_then(|mut f| {
            serde_json::to_writer(&mut f, &instance)?;
            f.sync_all()
        })
        .map_err(|_| "无法记录后端实例。".to_owned());
    let started = Instant::now();
    while saved.is_ok() {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err(format!("后端启动失败，请查看 {}", log.display()));
        }
        if let Ok(stream) = connect(port) {
            saved = check_listener(stream, &instance, false, false);
            break;
        }
        if started.elapsed() > Duration::from_secs(40) {
            saved = Err(format!("等待后端超时，请查看 {}", log.display()));
            break;
        }
        thread::sleep(Duration::from_millis(160));
    }
    if let Err(reason) = saved {
        let _ = File::create_new(runtime.join(format!("{id}.stop")));
        return Err(reason);
    }
    show(&instance, port);
    println!("日志  {}", log.display());
    if mode == "start" {
        game(&root)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        // On Windows CreateProcess may inherit a parent's redirected stdout
        // pipe even when the child's own streams have been redirected to files.
        for handle in [
            io::stdin().as_raw_handle(),
            io::stdout().as_raw_handle(),
            io::stderr().as_raw_handle(),
        ] {
            if !handle.is_null() {
                // SAFETY: these are borrowed process standard handles, never
                // closed or dereferenced here. Only the inherit flag is cleared.
                unsafe {
                    SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
    }
    if let Err(reason) = run() {
        eprintln!("启动器提示    {reason}");
        if env::args_os().len() == 1 {
            eprintln!("按回车键关闭。");
            let _ = io::stdin().read_line(&mut String::new());
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
