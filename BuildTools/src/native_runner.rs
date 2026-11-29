//! Rust 原生任务的后台运行器：线程执行 + mpsc 回传日志行。
//!
//! 与 runner.rs 的区别：runner 管的是「一个子进程」，这里管的是
//! 「一段 Rust 代码」（可能内部再启动多个子进程，如龙芯构建的 docker exec）。
//! 界面侧每帧 poll() 取新增日志，任务结束自动收尾，与 Runner 的调用方式一致。

use crate::runner::{Line, Stream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

/// 任务结果：Ok(说明) 或 Err(错误)。
pub type TaskResult = Result<String, String>;

/// 传给原生任务的上下文：用它发日志、查停止标志。
#[derive(Clone)]
pub struct TaskCtx {
    tx: std::sync::mpsc::Sender<Line>,
    cancel: Arc<AtomicBool>,
}

impl TaskCtx {
    /// 发一行普通日志到界面。
    pub fn log(&self, text: impl Into<String>) {
        let _ = self.tx.send(Line::new(Stream::Out, text));
    }
    /// 发一行错误日志到界面。
    pub fn error(&self, text: impl Into<String>) {
        let _ = self.tx.send(Line::new(Stream::Err, text));
    }
    /// 任务是否被要求停止。协作式取消：任务在合适位置检查。
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// 正在运行的原生任务。
pub struct NativeTask {
    rx: Receiver<Line>,
    #[allow(dead_code)] // 由 cancel() 写入，由 TaskCtx::cancelled() 读取
    cancel: Arc<AtomicBool>,
    done: Arc<Mutex<Option<TaskResult>>>,
    /// 界面是否已显示过结束行
    finalized: bool,
    /// 任务线程句柄（只用于在 drop 时不阻塞；不 join）
    _handle: Option<std::thread::JoinHandle<()>>,
}

impl NativeTask {
    /// 启动一个原生任务。`f` 在后台线程执行，通过 ctx 发日志。
    pub fn spawn<F>(f: F) -> Self
    where
        F: FnOnce(TaskCtx) -> TaskResult + Send + 'static,
    {
        let (tx, rx) = channel::<Line>();
        let cancel = Arc::new(AtomicBool::new(false));
        let done = Arc::new(Mutex::new(None));

        let tx_thread = tx.clone();
        let cancel_thread = Arc::clone(&cancel);
        let done_thread = Arc::clone(&done);
        let handle = std::thread::spawn(move || {
            let ctx = TaskCtx {
                tx: tx_thread,
                cancel: cancel_thread,
            };
            let result = f(ctx);
            if let Ok(mut g) = done_thread.lock() {
                *g = Some(result);
            }
        });
        // 原始 tx 立刻 drop：任务线程结束且它持有的 tx 也 drop 后，
        // channel 断开，poll() 据此收尾。
        drop(tx);

        NativeTask {
            rx,
            cancel,
            done,
            finalized: false,
            _handle: Some(handle),
        }
    }

    /// 请求停止（协作式：任务需在合适位置检查 ctx.cancelled()）。
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn is_running(&self) -> bool {
        self.done.lock().map(|g| g.is_none()).unwrap_or(false)
    }

    /// 取新增日志行；任务结束后追加结束行。
    pub fn poll(&mut self) -> Vec<Line> {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(l) => out.push(l),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        if self.finalized || self.is_running() {
            return out;
        }
        self.finalized = true;
        let result = self
            .done
            .lock()
            .ok()
            .and_then(|g| match g.as_ref() {
                Some(Ok(msg)) => Some(Ok(msg.clone())),
                Some(Err(e)) => Some(Err(e.clone())),
                None => None,
            })
            .unwrap_or(Err("任务状态丢失".to_string()));
        let cancelled = self.cancel.load(Ordering::SeqCst);
        match result {
            Ok(msg) => out.push(Line::new(
                Stream::Out,
                format!("[原生任务完成] {msg}"),
            )),
            Err(e) => out.push(Line::new(Stream::Err, format!("[原生任务失败] {e}"))),
        }
        if cancelled {
            out.push(Line::new(Stream::Err, "[已请求停止]"));
        }
        out
    }
}
