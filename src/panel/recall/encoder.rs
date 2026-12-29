use std::{
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex as StdMutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::Mutex,
    task::JoinHandle,
};
pub(super) const DIM: usize = 1024;
pub(super) const MODEL: &str = "Qwen/Qwen3-Embedding-0.6B";
const OFFLINE: &str = "本地 Qwen3 不可用，请检查安装的模型和 Torch 环境";
/// A background load owns the very same slot as normal inference. A second
/// connection or turn cannot start another copy while the first is loading.
/// Never detach a query, user input or database write into this task.
#[derive(Default)]
struct Slot {
    worker: Arc<Mutex<Option<Worker>>>,
    load: StdMutex<Option<JoinHandle<()>>>,
}
impl Slot {
    fn start(&self, root: &Path, mode: &'static str) {
        let mut load = self.load.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut slot) = self.worker.clone().try_lock_owned() else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let root = root.to_path_buf();
        *load = Some(tokio::spawn(async move {
            let started = Instant::now();
            let run = async {
                let mut worker = Worker::new(&root, mode)?;
                if mode == "rank" {
                    worker.rank("检索", &["本机预热"]).await?;
                } else {
                    worker.batch(&["本机预热".to_owned()]).await?;
                }
                Ok::<_, String>(worker)
            };
            let seconds = if mode == "rank" { 90 } else { 75 };
            if let Ok(Ok(worker)) = tokio::time::timeout(Duration::from_secs(seconds), run).await {
                *slot = Some(worker);
            }
            tracing::info!(
                mode,
                ready = slot.is_some(),
                elapsed_ms = started.elapsed().as_millis() as u64,
                "Native recall preload"
            );
        }));
    }
    async fn ready(&self) -> bool {
        // If a warm-up or another character holds the worker, only wait
        // briefly. Timing out here does not cancel that owner's inference.
        tokio::time::timeout(Duration::from_millis(120), self.worker.lock())
            .await
            .is_ok_and(|slot| slot.is_some())
    }
    fn cancel_load(&self) {
        if let Some(job) = self.load.lock().unwrap_or_else(|e| e.into_inner()).take() {
            job.abort();
        }
    }
    async fn unload(&self) {
        self.cancel_load();
        self.worker.lock().await.take();
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        self.cancel_load();
    }
}
#[derive(Default)]
pub(super) struct Encoder(Slot);
struct Worker {
    _child: Child,
    writer: ChildStdin,
    reader: BufReader<ChildStdout>,
}
impl Worker {
    fn new(root: &Path, mode: &str) -> Result<Self, String> {
        let exe = crate::panel::model_python().ok_or("未找到 Rust 独立模型运行环境")?;
        let mut command = Command::new(&exe);
        command.env_clear();
        for key in [
            "SystemRoot",
            "WINDIR",
            "PATH",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "PROGRAMDATA",
            "CUDA_VISIBLE_DEVICES",
            "NUMBER_OF_PROCESSORS",
            "PROCESSOR_ARCHITECTURE",
            "SystemDrive",
            "COMSPEC",
        ] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        #[cfg(windows)]
        command.creation_flags(0x08000000);
        let mut child = command
            .current_dir(exe.parent().ok_or(OFFLINE)?)
            .args(["-I", "-B", "-S", "-u", "-c", include_str!("encoder.py")])
            .arg(root)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| OFFLINE)?;
        Ok(Self {
            writer: child.stdin.take().ok_or(OFFLINE)?,
            reader: BufReader::new(child.stdout.take().ok_or(OFFLINE)?),
            _child: child,
        })
    }
    async fn batch(&mut self, texts: &[String]) -> Result<(String, Vec<Vec<f32>>), String> {
        let (device, rows) = self.infer(&texts).await?;
        if rows.len() != texts.len() || rows.iter().any(|r| !valid(r)) {
            return Err("本机向量数量、维度或归一化异常".into());
        }
        Ok((device, rows))
    }
    async fn rank(&mut self, query: &str, docs: &[&str]) -> Result<(String, Vec<f32>), String> {
        let (device, mut rows) = self.infer(&(query, docs)).await?;
        if rows.len() != 1
            || rows[0].len() != docs.len()
            || !rows[0].iter().all(|p| (0.0..=1.0).contains(p))
        {
            return Err("重排结果数量或分值异常".to_owned());
        }
        Ok((device, rows.remove(0)))
    }
    async fn infer(
        &mut self,
        input: &impl serde::Serialize,
    ) -> Result<(String, Vec<Vec<f32>>), String> {
        let mut line = serde_json::to_vec(input).map_err(|_| OFFLINE)?;
        line.push(b'\n');
        self.writer.write_all(&line).await.map_err(|_| OFFLINE)?;
        let mut result = Vec::new();
        self.reader
            .read_until(b'\n', &mut result)
            .await
            .map_err(|_| OFFLINE)?;
        let (device, rows): (String, Vec<Vec<f32>>) =
            serde_json::from_slice(&result).map_err(|_| OFFLINE)?;
        if !matches!(device.as_str(), "cpu" | "cuda") {
            return Err("本机向量数量、维度或归一化异常".into());
        }
        Ok((device, rows))
    }
}
#[derive(Default)]
pub(super) struct Reranker(Slot);
impl Reranker {
    pub fn preload(&self, root: &Path) {
        self.0.start(root, "rank");
    }
    pub async fn ready(&self) -> bool {
        self.0.ready().await
    }
    pub async fn score(
        &self,
        root: &Path,
        query: &str,
        docs: &[&str],
        seconds: u64,
    ) -> Result<(String, Vec<f32>), String> {
        let task = async {
            let mut slot = self.0.worker.lock().await;
            let mut worker = match slot.take() {
                Some(w) => w,
                None => Worker::new(root, "rank")?,
            };
            let result = worker.rank(query, docs).await?;
            *slot = Some(worker);
            Ok(result)
        };
        tokio::time::timeout(Duration::from_secs(seconds), task)
            .await
            .map_err(|_| "重排超时，请先预热")?
    }
    pub async fn unload(&self) {
        self.0.unload().await;
    }
}
pub(super) fn valid(v: &[f32]) -> bool {
    v.len() == DIM && (0.98..=1.02).contains(&v.iter().map(|x| x * x).sum::<f32>())
}
impl Encoder {
    pub fn preload(&self, root: &Path) {
        self.0.start(root, "embed");
    }
    pub async fn ready(&self) -> bool {
        self.0.ready().await
    }
    pub async fn run(
        &self,
        root: &Path,
        texts: &[String],
    ) -> Result<(String, Vec<Vec<f32>>), String> {
        // The worker is checked out during I/O. Dropping a cancelled request kills
        // its subprocess instead of letting the next caller read the wrong reply.
        let mut slot = self.0.worker.lock().await;
        let mut worker = match slot.take() {
            Some(w) => w,
            None => Worker::new(root, "embed")?,
        };
        let result = tokio::time::timeout(Duration::from_secs(75), worker.batch(texts))
            .await
            .map_err(|_| "本地向量模型加载或推理超时")??;
        *slot = Some(worker);
        Ok(result)
    }
    pub async fn unload(&self) {
        self.0.unload().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn preload_does_not_queue_behind_a_busy_worker_or_cancel_it() {
        let slot = Slot::default();
        let active = slot.worker.lock().await;
        slot.start(Path::new("."), "embed");
        assert!(slot.load.lock().unwrap().is_none());
        assert!(!slot.ready().await);
        assert!(slot.worker.try_lock().is_err());
        drop(active);
        slot.unload().await;
        assert!(slot.worker.try_lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn unload_cancels_only_the_background_owner() {
        let slot = Slot::default();
        let guard = slot.worker.clone().lock_owned().await;
        *slot.load.lock().unwrap() = Some(tokio::spawn(async move {
            std::future::pending::<()>().await;
            drop(guard);
        }));
        tokio::time::timeout(Duration::from_secs(2), slot.unload())
            .await
            .unwrap();
        assert!(slot.load.lock().unwrap().is_none());
        assert!(slot.worker.try_lock().is_ok());
    }
}
