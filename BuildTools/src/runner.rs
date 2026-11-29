//! 子进程执行 + 按行流式收集输出。
//!
//! 用「UI 帧轮询」而不是「等待线程」：`Child::wait()` 需要 &mut Child，
//! 若在等待线程里长期持锁，界面上的「停止」就永远拿不到锁去 kill。

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub stream: Stream,
    pub text: String,
    /// 行产生时刻（本地时间 HH:MM:SS），日志面板按设计稿显示在第一列
    pub time: String,
}

impl Line {
    pub fn new(stream: Stream, text: impl Into<String>) -> Self {
        Line {
            stream,
            text: text.into(),
            time: local_hms(),
        }
    }
}

/// 本地时钟 HH:MM:SS。不引 chrono：本机为东八区，用 epoch 秒 + 固定偏移即可。
/// 若以后要跨时区使用，改这里换成系统时区 API。
fn local_hms() -> String {
    const TZ_OFFSET_SECS: u64 = 8 * 3600;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        + TZ_OFFSET_SECS;
    let day = secs % 86_400;
    format!("{:02}:{:02}:{:02}", day / 3600, (day / 60) % 60, day % 60)
}

enum Event {
    Line(Line),
}

/// 一次子进程调用的完整描述
pub struct SpawnSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub envs: Vec<(String, String)>,
    /// 打印到输出面板的首行（命令行回显）
    pub banner: String,
}

pub struct Runner {
    child: Arc<Mutex<Child>>,
    rx: Receiver<Event>,
    killed: Arc<AtomicBool>,
    /// 进程本身已退出（try_wait 确认）。与「输出读完」解耦：管道可能还被孙进程握着。
    exited: bool,
    /// exited 后等待残余输出的截止时刻
    deadline: Option<Instant>,
    exit_code: Option<i32>,
    banner_sent: bool,
    banner: String,
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 进程退出后等待残余管道输出的宽限期。
/// powershell 退出后，它派生的孙进程（wsl、gradle/java 守护进程等）可能仍握着
/// stdout/stderr 句柄，读取线程永远等不到 EOF —— 宽限期一过就收尾，
/// 否则界面上的「执行」按钮会永久停留在禁用态。
const DRAIN_GRACE: Duration = Duration::from_millis(500);

impl Runner {
    /// 启动子进程；`repaint` 用来在收到新输出时唤醒界面重绘。
    pub fn spawn<F>(spec: SpawnSpec, repaint: F) -> Result<Self, String>
    where
        F: Fn() + Send + Sync + 'static,
    {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
        if let Some(dir) = &spec.cwd {
            cmd.current_dir(dir);
        }
        for (k, v) in &spec.envs {
            cmd.env(k, v);
        }
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动失败 {}: {e}", spec.program))?;

        let (tx, rx) = channel::<Event>();
        let repaint = Arc::new(repaint);

        for (pipe, stream) in [
            (
                child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
                Stream::Out,
            ),
            (
                child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
                Stream::Err,
            ),
        ] {
            let Some(pipe) = pipe else { continue };
            let tx = tx.clone();
            let repaint = Arc::clone(&repaint);
            std::thread::spawn(move || {
                pump(pipe, stream, &tx, repaint.as_ref());
                repaint();
            });
        }
        // 原始 tx 到这里析构；两个读取线程退出后 channel 变为 Disconnected，
        // 界面上就是靠这个信号判定"输出已读完"。
        drop(tx);

        Ok(Runner {
            child: Arc::new(Mutex::new(child)),
            rx,
            killed: Arc::new(AtomicBool::new(false)),
            exited: false,
            deadline: None,
            exit_code: None,
            banner_sent: false,
            banner: spec.banner,
        })
    }

    pub fn is_running(&self) -> bool {
        self.exit_code.is_none()
    }

    /// 进程本身是否已退出（`try_wait` 确认过）。
    /// 与 `is_running` 的区别：`is_running` 还要等残余输出排空/宽限期收尾，
    /// 而界面只需要知道「进程还活不活着」来决定按钮禁用态。
    pub fn process_exited(&self) -> bool {
        self.exited
    }

    pub fn kill(&self) -> Result<(), String> {
        self.killed.store(true, Ordering::SeqCst);
        let mut child = self.child.lock().map_err(|_| "进程句柄已失效".to_string())?;
        child.kill().map_err(|e| format!("停止失败: {e}"))
    }

    /// 取本次新增的输出行；进程结束且收尾后 `exit_code` 变为 Some。
    ///
    /// 结束判定 = 「进程已退出（try_wait）」且「输出读完（channel Disconnected）
    /// 或宽限期已过」。早期版本只看 Disconnected：powershell 的孙进程
    /// （wsl、gradle daemon 等）继承并握着管道句柄时永远等不到 EOF，
    /// 进程早退了界面却永远显示运行中。
    pub fn poll(&mut self) -> Vec<Line> {
        let mut out = Vec::new();

        if !self.banner_sent {
            self.banner_sent = true;
            out.push(Line::new(Stream::Out, format!("> {}", self.banner)));
        }

        // 1) 进程级退出检测：不等管道 EOF（孙进程可能一直握着句柄）
        if !self.exited {
            if let Ok(mut child) = self.child.lock() {
                match child.try_wait() {
                    Ok(Some(_)) => {
                        self.exited = true;
                        self.deadline = Some(Instant::now() + DRAIN_GRACE);
                    }
                    Ok(None) => {}
                    Err(_) => {
                        self.exited = true;
                        self.deadline = Some(Instant::now());
                    }
                }
            }
        }

        // 2) 排空本轮新增输出（Disconnected = 两个读取线程都退出且缓冲已排空）
        let mut closed = false;
        loop {
            match self.rx.try_recv() {
                Ok(Event::Line(l)) => out.push(l),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }

        // 3) 收尾：输出读完立即收；管道被孙进程握住时按宽限期超时收
        if self.exited && self.exit_code.is_none() {
            let timed_out = self.deadline.map_or(true, |d| Instant::now() >= d);
            if closed || timed_out {
                let code = self
                    .child
                    .lock()
                    .ok()
                    .and_then(|mut c| c.try_wait().ok().flatten())
                    .and_then(|s| s.code())
                    .unwrap_or(-1);
                if !closed {
                    out.push(Line::new(
                        Stream::Out,
                        "[注意] 进程已退出，但其派生的后台进程仍占用输出管道，残余输出不再等待",
                    ));
                }
                let killed = self.killed.load(Ordering::SeqCst);
                out.push(Line::new(
                    if code == 0 { Stream::Out } else { Stream::Err },
                    if killed {
                        format!("[已停止] 退出码 {code}")
                    } else {
                        format!("[进程结束] 退出码 {code}")
                    },
                ));
                self.exit_code = Some(code);
            }
        }

        out
    }
}

/// 逐块读取并切行：以 \n 与 \r 都作为分隔（兼容进度式回车刷新），
/// 残余留在 pending 里等下一块，避免把多字节字符切成两半。
fn pump<F>(mut reader: Box<dyn Read + Send>, stream: Stream, tx: &Sender<Event>, repaint: &F)
where
    F: Fn(),
{
    let mut chunk = [0u8; 8192];
    let mut pending: Vec<u8> = Vec::new();

    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        pending.extend_from_slice(&chunk[..n]);

        let mut start = 0usize;
        for i in 0..pending.len() {
            if pending[i] == b'\n' || pending[i] == b'\r' {
                if i > start {
                    let _ = tx.send(Event::Line(Line::new(
                        stream,
                        decode(&pending[start..i]),
                    )));
                }
                start = i + 1;
            }
        }
        if start > 0 {
            pending.drain(..start);
        }
        repaint();
    }

    if !pending.is_empty() {
        let _ = tx.send(Event::Line(Line::new(stream, decode(&pending))));
    }
}

/// 优先按 UTF-8 解码；失败（例如 Python 在管道下按 GBK 输出）再退回 GBK。
fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::GBK.decode(bytes).0.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 回归：短命进程退出后，`poll()` 必须把状态收尾（exit_code 置上），
    /// 且 `process_exited()` 为真 —— 界面就是靠后者解除「执行」的禁用态。
    #[test]
    fn quick_process_exits_and_finalizes() {
        let spec = if cfg!(windows) {
            SpawnSpec {
                program: "cmd".to_string(),
                args: vec!["/C".to_string(), "echo ok".to_string()],
                cwd: None,
                envs: Vec::new(),
                banner: "cmd /C echo ok".to_string(),
            }
        } else {
            SpawnSpec {
                program: "sh".to_string(),
                args: vec!["-c".to_string(), "echo ok".to_string()],
                cwd: None,
                envs: Vec::new(),
                banner: "sh -c 'echo ok'".to_string(),
            }
        };

        let mut runner = Runner::spawn(spec, || {}).expect("启动子进程失败");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let _ = runner.poll();
            if !runner.is_running() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "进程退出后 Runner 未收尾（「执行」会一直禁用）"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(runner.process_exited());
    }
}
