use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::exit;

use crate::clipboard::ClipboardMonitor;
use crate::gui;
use crate::sensitive;
use crate::storage::{ClipboardEntry, ClipboardHistory, DaemonLock};
use crate::util::truncate;

const DEFAULT_HISTORY: &str = "~/.local/share/clipstash/history.json";

#[derive(Parser)]
#[command(name = "clipstash")]
#[command(about = "A fast, keyboard-first clipboard history manager for Wayland/Linux")]
#[command(version)]
pub struct Cli {
    /// Path to the clipboard history file
    #[arg(long, default_value = DEFAULT_HISTORY)]
    pub history_file: String,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Launch the floating GUI clipboard manager
    Gui,
    /// Start the clipboard monitoring daemon
    Daemon {
        /// Maximum number of clipboard entries to keep
        #[arg(short, long, default_value = "100")]
        max_entries: usize,
    },
    /// List clipboard history
    List {
        /// Search query to filter entries
        #[arg(short, long)]
        search: Option<String>,
        /// Number of entries to show
        #[arg(short, long, default_value = "20")]
        limit: usize,
    },
    /// Copy a clipboard entry to clipboard
    Select {
        /// ID of the entry to copy
        id: u64,
    },
    /// Clear clipboard history
    Clear {
        /// Keep pinned entries
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        keep_pinned: bool,
    },
    /// Show the most recent clipboard entry
    Latest,
    /// Show clipboard status and statistics
    Status,
    #[command(name = "__clipboard-owner", hide = true)]
    ClipboardOwner,
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    let history_path = expand_path(&cli.history_file)?;

    match cli.command.unwrap_or(Commands::Gui) {
        Commands::Gui => gui::run_gui(history_path),
        Commands::Daemon { max_entries } => run_daemon(&history_path, max_entries),
        Commands::List { search, limit } => run_list(&history_path, search.as_deref(), limit),
        Commands::Select { id } => run_select(&history_path, id),
        Commands::Clear { keep_pinned } => run_clear(&history_path, keep_pinned),
        Commands::Latest => run_latest(&history_path),
        Commands::Status => run_status(&history_path),
        Commands::ClipboardOwner => run_clipboard_owner(),
    }
}

fn run_daemon(history_path: &Path, max_entries: usize) -> Result<()> {
    let _daemon_lock = DaemonLock::acquire(history_path)?;

    println!("Starting ClipStash daemon...");
    let mut monitor = ClipboardMonitor::new()?;
    println!("Monitoring clipboard for changes...");
    println!("Press Ctrl+C to stop.");

    // Capture whatever is already on the clipboard at startup.
    if !crate::storage::is_paused(history_path) {
        if let Some(content) = monitor.get_current_content()? {
            if let Some(matched) = sensitive::detect_sensitive(&content) {
                eprintln!(
                    "Skipped sensitive initial clipboard content: {}",
                    matched.label()
                );
            } else {
                let (added, _) = ClipboardHistory::transact(history_path, |history| {
                    history.set_max_entries(max_entries);
                    Ok(history.add_entry(content))
                })?;
                if added {
                    println!("Captured initial clipboard content.");
                }
            }
        }
    }

    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if !monitor.has_changed() || crate::storage::is_paused(history_path) {
            continue;
        }
        let Some(content) = monitor.last_content().map(str::to_string) else {
            continue;
        };
        if let Some(matched) = sensitive::detect_sensitive(&content) {
            eprintln!(
                "[{}] Skipped sensitive clipboard content: {}",
                chrono::Local::now().format("%H:%M:%S"),
                matched.label()
            );
            continue;
        }
        match ClipboardHistory::transact(history_path, |history| {
            history.set_max_entries(max_entries);
            Ok(history.add_entry(content.clone()))
        }) {
            Ok((true, _)) => println!(
                "[{}] Captured: {}",
                chrono::Local::now().format("%H:%M:%S"),
                truncate(&content, 50)
            ),
            Ok((false, _)) => {}
            Err(err) => eprintln!(
                "[{}] History update failed: {err:#}",
                chrono::Local::now().format("%H:%M:%S")
            ),
        }
    }
}

fn run_list(history_path: &Path, search: Option<&str>, limit: usize) -> Result<()> {
    let history = ClipboardHistory::load(history_path)?;

    let mut entries: Vec<&ClipboardEntry> = match search {
        Some(q) => history.search(q).into_iter().rev().collect(),
        None => history.list().iter().rev().collect(),
    };
    entries.truncate(limit);

    if entries.is_empty() {
        println!("No clipboard entries found.");
        return Ok(());
    }

    println!("Clipboard History ({} entries):", entries.len());
    println!("{:-<60}", "");
    for entry in entries {
        let pinned = if entry.pinned { " [PINNED]" } else { "" };
        println!(
            "{:>4}. [{}] {}{}",
            entry.id,
            entry
                .timestamp
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S"),
            truncate(&entry.content, 50),
            pinned
        );
    }
    Ok(())
}

fn run_select(history_path: &Path, id: u64) -> Result<()> {
    let history = ClipboardHistory::load(history_path)?;
    let Some(entry) = history.get_entry(id) else {
        anyhow::bail!("Entry with ID {} not found.", id);
    };
    let content = entry.content.clone();
    spawn_clipboard_owner(&content)?;
    ClipboardHistory::transact(history_path, |history| {
        history.bump(id);
        Ok(())
    })?;

    println!("Copied entry {} to clipboard.", id);
    println!("Content: {}", truncate(&content, 50));
    Ok(())
}

fn spawn_clipboard_owner(content: &str) -> Result<()> {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let exe = std::env::current_exe().context("Failed to locate clipstash executable")?;
    let mut child = Command::new(exe)
        .arg("__clipboard-owner")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("Failed to start clipboard helper")?;
    let mut stdin = child
        .stdin
        .take()
        .context("Failed to open clipboard helper stdin")?;
    stdin
        .write_all(content.as_bytes())
        .context("Failed to send content to clipboard helper")?;
    drop(stdin);
    let stdout = child
        .stdout
        .take()
        .context("Failed to read clipboard helper status")?;
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .context("Failed to read clipboard helper status")?;
    if line.trim() != "READY" {
        let _ = child.wait();
        anyhow::bail!("Clipboard helper failed to start; see error output above.");
    }
    // Deliberately leave the helper running to serve clipboard requests.
    Ok(())
}

fn run_clipboard_owner() -> Result<()> {
    use arboard::{Clipboard, SetExtLinux};
    use std::io::{Read, Write};

    let mut content = String::new();
    std::io::stdin()
        .read_to_string(&mut content)
        .context("Failed to read clipboard content")?;
    let mut clipboard =
        Clipboard::new().map_err(|err| anyhow::anyhow!("Failed to open clipboard: {err}"))?;
    println!("READY");
    std::io::stdout()
        .flush()
        .context("Failed to signal clipboard readiness")?;
    clipboard
        .set()
        .wait()
        .text(content)
        .map_err(|err| anyhow::anyhow!("Failed to set clipboard: {err}"))?;
    Ok(())
}

fn run_clear(history_path: &Path, keep_pinned: bool) -> Result<()> {
    let ((cleared, remaining), _) = ClipboardHistory::transact(history_path, |history| {
        let before = history.list().len();
        if keep_pinned {
            history.clear();
        } else {
            history.entries.clear();
        }
        let after = history.list().len();
        Ok((before - after, after))
    })?;
    println!("Cleared {} entries ({} remaining).", cleared, remaining);
    Ok(())
}

fn run_latest(history_path: &Path) -> Result<()> {
    match ClipboardHistory::load(history_path)?.list().last() {
        Some(entry) => {
            println!("{}", entry.content);
            Ok(())
        }
        None => {
            eprintln!("No clipboard entries found.");
            exit(1);
        }
    }
}

fn run_status(history_path: &Path) -> Result<()> {
    let history = ClipboardHistory::load(history_path)?;
    let entries = history.list();

    println!("ClipStash Status");
    println!("{:-<40}", "");
    println!("History file: {}", history_path.display());
    println!("Total entries: {}", entries.len());
    println!(
        "Pinned entries: {}",
        entries.iter().filter(|e| e.pinned).count()
    );
    if let Some(entry) = entries.last() {
        println!(
            "Last copied: {}",
            entry
                .timestamp
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
        );
        println!("Last content: {}", truncate(&entry.content, 50));
    }
    Ok(())
}

fn expand_path(path: &str) -> Result<PathBuf> {
    if let Some(stripped) = path.strip_prefix("~/") {
        let home = dirs::home_dir().context("Failed to get home directory")?;
        Ok(home.join(stripped))
    } else {
        Ok(PathBuf::from(path))
    }
}
