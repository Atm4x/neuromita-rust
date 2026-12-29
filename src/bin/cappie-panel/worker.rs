//! Bounded, one-shot requests. The UI thread never waits for Unity or a model.
//! Model credentials stay in the backend. Only the instance ticket is read here.
use neuromita::panel::model::{Options, Query, Reply};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::Sender,
    thread,
    time::Duration,
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Fresh,
    Normal,
    Check,
    Game,
    Start,
    Stop,
}

pub enum Job {
    Speech,
    Recall(neuromita::character::CharacterId, bool),
    Poll,
    Sync(bool),
    Target(Option<neuromita::character::CharacterId>),
    Send(Option<(neuromita::character::CharacterId, bool, String)>),
    Apply(Options),
    History(neuromita::character::CharacterId, u64),
    ReloadPresets(Uuid),
    Identify(u64),
    Lens(u64),
    Leave,
    Launch(Launch),
}

pub struct Event {
    pub job: Job,
    pub instance: Option<Uuid>,
    pub result: Result<Reply, String>,
}

#[derive(Deserialize)]
struct Ticket {
    id: Uuid,
    panel_key: Uuid,
    vision: String,
}

fn session(root: &Path) -> Result<Ticket, String> {
    let path = root.join("Runtime/backend-43831.json");
    let raw = fs::read(path).map_err(|_| "本目录的后端尚未启动。")?;
    let ticket: Ticket = serde_json::from_slice(&raw)
        .map_err(|_| "当前后端未提供面板连接信息。请先停止旧版后端。")?;
    if ticket.id.is_nil() || ticket.panel_key.is_nil() {
        return Err("启动信息不完整。".into());
    }
    Ok(ticket)
}

fn request(ticket: &Ticket, query: Query) -> Result<Reply, String> {
    let secs = match &query {
        Query::Recall { .. } => 150,
        Query::Speech { .. } => 175,
        Query::Sandbox { .. } => 95,
        Query::Identify { .. } => 90,
        Query::Target { .. } | Query::Submit { .. } | Query::Sync => 8,
        _ => 5,
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], 43831));
    let mut link = TcpStream::connect_timeout(&addr, Duration::from_millis(850))
        .map_err(|_| "本机后端未连接，请在首页启动。")?;
    if link
        .set_write_timeout(Some(Duration::from_secs(5)))
        .is_err()
        || link
            .set_read_timeout(Some(Duration::from_secs(secs)))
            .is_err()
    {
        return Err("面板连接无法初始化。".into());
    }
    let data = json!({"action":"desktop","key":ticket.panel_key,"query":query});
    writeln!(link, "{data}").map_err(|_| "本次发送中断，请查看游戏状态。")?;
    let mut bytes = Vec::new();
    let mut reader = BufReader::new(link.take(16 * 1024 * 1024));
    reader
        .read_until(b'\n', &mut bytes)
        .map_err(|_| "未及时收到响应。请先检查结果，本次不会自动重发。")?;
    if bytes.last() != Some(&b'\n') {
        return Err("后端返回的内容不完整。".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "面板与后端版本不匹配。".into())
}

fn launch(root: &Path, action: Launch, expected: Option<Uuid>) -> Result<Reply, String> {
    let mut cmd = Command::new(root.join("启动米塔.exe"));
    match action {
        Launch::Fresh | Launch::Normal => {
            cmd.arg("--backend-only");
            if action == Launch::Fresh {
                cmd.arg("--fresh");
            }
            if let Some(id) = expected {
                cmd.arg("--switch-from").arg(id.to_string());
            } else if action == Launch::Normal {
                return Err("未找到当前测试档，请先同步。".into());
            }
        }
        Launch::Check => {
            cmd.arg("--check");
        }
        Launch::Stop => {
            let current = session(root)?;
            if Some(current.id) != expected
                || !matches!(request(&current,Query::Status{since:0})?.snapshot, Some(s) if !s.connected)
            {
                return Err("游戏已连接或实例已更换，已保留后端。".into());
            }
            cmd.arg("--stop-if-idle");
        }
        Launch::Start => {
            cmd.arg("--backend-only");
        }
        Launch::Game => {
            if let Some(expected) = expected {
                let current = session(root)?;
                if current.id != expected
                    || !matches!(current.vision.as_str(), "deepseek" | "gemini" | "off")
                {
                    return Err("当前实例已改变，请同步后启动。".into());
                }
                cmd.arg("--vision")
                    .arg(current.vision)
                    .arg("--current")
                    .arg(current.id.to_string());
            }
        }
    }
    let out = cmd
        .current_dir(root)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "未找到同目录的「启动米塔.exe」，请完整解压后再试。")?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        let line = msg
            .lines()
            .find_map(|s| s.strip_prefix("启动器提示"))
            .unwrap_or("启动器未完成操作，请检查本机设置。");
        return Err(line.trim().chars().take(160).collect());
    }
    Ok(Reply::ok(match action {
        Launch::Fresh => "已启用独立测试档，后续对话单独保存。API 预设共用，发送可能计费。",
        Launch::Normal => "已切回正式档，测试记录未合并。",
        Launch::Check => "本地检查通过，已找到客户端、角色设定和所需模型预设。未调用模型。",
        Launch::Game => "已启动游戏。进入「米塔选择」后将自动同步。",
        Launch::Start => "后端已启动，语音可在设置中调整。",
        Launch::Stop => "后端已正常停止。",
    }))
}

pub fn spawn(tx: Sender<Event>, job: Job, query: Option<Query>, expected: Option<Uuid>) {
    let _worker = thread::spawn(move || {
        let mut instance = expected;
        let result = (|| {
            let exe = std::env::current_exe().map_err(|_| "无法确定面板路径。")?;
            let root = exe.parent().ok_or("面板目录无效。")?;
            if let Job::Launch(cmd) = job {
                return launch(root, cmd, expected);
            }
            let current = session(root)?;
            let mut q = query.ok_or("面板操作无效。")?;
            if Some(current.id) != expected {
                if matches!(job, Job::Poll) {
                    q = Query::Status { since: 0 };
                } else {
                    return Err("后端实例已更换，请重新同步。".into());
                }
            }
            instance = Some(current.id);
            request(&current, q)
        })();
        let _ = tx.send(Event {
            job,
            instance,
            result,
        });
    });
}

pub fn check(root: &Path) -> Result<(), String> {
    let response = request(&session(root)?, Query::Status { since: 0 })?;
    if response.ok && response.snapshot.is_some() {
        Ok(())
    } else {
        Err("连接检查未通过。".into())
    }
}
