use anyhow::{Context, Result};
use arboard::Clipboard;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const POLL_INTERVAL: Duration = Duration::from_millis(200);

fn read_clipboard(
    clipboard: &mut Clipboard,
) -> std::result::Result<Option<String>, arboard::Error> {
    match clipboard.get_text() {
        Ok(text) if text.is_empty() => Ok(None),
        Ok(text) => Ok(Some(text)),
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(err) => Err(err),
    }
}

enum Command {
    Read(SyncSender<std::result::Result<Option<String>, String>>),
    Set(String, SyncSender<std::result::Result<(), String>>),
}

#[derive(Default)]
struct MonitorState {
    current: Option<String>,
    version: u64,
}

impl MonitorState {
    fn record(&mut self, current: Option<String>) -> bool {
        if self.current == current {
            return false;
        }
        self.current = current;
        self.version = self.version.wrapping_add(1);
        true
    }
}

pub struct ClipboardMonitor {
    state: Arc<Mutex<MonitorState>>,
    cmd_tx: Sender<Command>,
    last: Option<String>,
    last_version: u64,
}

impl ClipboardMonitor {
    pub fn new() -> Result<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(MonitorState::default()));
        let worker_state = Arc::clone(&state);
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);

        thread::Builder::new()
            .name("clipboard-monitor".into())
            .spawn(move || match Clipboard::new() {
                Ok(clipboard) => {
                    let _ = ready_tx.send(Ok(()));
                    run_worker(clipboard, cmd_rx, worker_state);
                }
                Err(err) => {
                    let _ = ready_tx.send(Err(err.to_string()));
                }
            })
            .context("Failed to start clipboard monitor thread")?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                state,
                cmd_tx,
                last: None,
                last_version: 0,
            }),
            Ok(Err(err)) => anyhow::bail!("Failed to initialize clipboard: {err}"),
            Err(_) => anyhow::bail!("Clipboard monitor stopped during startup"),
        }
    }

    pub fn get_current_content(&mut self) -> Result<Option<String>> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.cmd_tx
            .send(Command::Read(reply_tx))
            .map_err(|_| anyhow::anyhow!("Clipboard monitor is not running"))?;
        let result = reply_rx
            .recv()
            .map_err(|_| anyhow::anyhow!("Clipboard monitor stopped"))?;
        match result {
            Ok(content) => {
                self.last = content.clone();
                Ok(content)
            }
            Err(err) => Err(anyhow::anyhow!("Failed to read clipboard: {err}")),
        }
    }

    pub fn set_content(&self, text: &str) -> Result<()> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.cmd_tx
            .send(Command::Set(text.to_owned(), reply_tx))
            .map_err(|_| anyhow::anyhow!("Clipboard monitor is not running"))?;
        let result = reply_rx
            .recv()
            .map_err(|_| anyhow::anyhow!("Clipboard monitor stopped"))?;
        result.map_err(|err| anyhow::anyhow!("Failed to write clipboard: {err}"))
    }

    /// Returns true when the clipboard differs from the last observed value.
    pub fn has_changed(&mut self) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.version == self.last_version {
            return false;
        }
        self.last = state.current.clone();
        self.last_version = state.version;
        true
    }

    pub fn last_content(&self) -> Option<&str> {
        self.last.as_deref()
    }
}

fn run_worker(
    mut clipboard: Clipboard,
    cmd_rx: Receiver<Command>,
    state: Arc<Mutex<MonitorState>>,
) {
    let mut last_sampled: Option<String> = None;
    loop {
        match cmd_rx.recv_timeout(POLL_INTERVAL) {
            Ok(Command::Read(reply)) => {
                let result = read_clipboard(&mut clipboard);
                if let Ok(ref current) = result {
                    last_sampled = current.clone();
                }
                let _ = reply.send(result.map_err(|err| err.to_string()));
            }
            Ok(Command::Set(text, reply)) => {
                let result = clipboard.set_text(text).map_err(|err| err.to_string());
                let _ = reply.send(result);
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Ok(current) = read_clipboard(&mut clipboard) {
                    if current != last_sampled {
                        last_sampled = current.clone();
                        let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
                        state.record(current);
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_only_real_changes() {
        let mut state = MonitorState::default();
        assert!(state.record(Some("a".into())));
        assert_eq!(state.version, 1);
        assert!(!state.record(Some("a".into())));
        assert_eq!(state.version, 1);
        assert!(state.record(None));
        assert_eq!(state.version, 2);
    }
}
