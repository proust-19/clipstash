# 📋 ClipStash

A fast, lightweight, keyboard-first clipboard history manager for Linux (X11 and Wayland desktops with data-control support).

Built with **Rust** and **egui**, ClipStash offers both a CLI tool and a floating GUI clipboard manager.

---

## ✨ Features

- 🪟 **Floating Desktop Window & Compact Bubble Mode**:
  - **Full Window**: Resizable, floating desktop window with dark theme aesthetics.
  - **Compact Bubble Mode**: Collapse to a minimal draggable widget (`192x60px`) and expand on click (or `Ctrl+F`).
  - **Timestamp & Pin Sorting (`📍 Normal` / `📌 On Top`)**: Entries default to newest-first timestamp order; toggle **`📌 On Top`** to place pinned entries at the top in timestamp order. Pinned items (`📌`) are always protected from clears.
- 📐 **Long-text Preview & Expandable Cards**: Long text entries wrap in previews; multi-line entries expand and collapse in place.
- ↕️ **Multi-line Expand & Collapse**: Multi-line clipboard entries (> 2 lines) include collapsible cards (`▼ Expand` / `▲ Collapse`).
- 📌 **Pin & Protect Entries**: Pin important text snippets so they are preserved across history clear operations.
- 🔍 **Real-time Instant Search**: Search through your entire clipboard history instantaneously.
- 📋 **Single-Click Copying & Toasts**: Click an entry's text or its `📋` button to copy the full content back to your clipboard, with notification toasts.
- 🗑️ **One-Click Deletion**: Delete individual items (`🗑`) or clear all unpinned entries in one tap.
- ⚙️ **Dual Interface (CLI & GUI)**: Use command-line workflows or the floating GUI interface seamlessly.
- 🔄 **Automatic Clipboard Monitoring**: Background clipboard monitor with a persistent clipboard owner. Wayland uses the data-control protocol when the compositor supports it (for example Hyprland and Sway); otherwise ClipStash falls back to X11/XWayland. Pure Wayland sessions without data-control cannot be monitored.
- 🛡️ **Best-effort Sensitive-content Skipping**: Common API keys, tokens, private keys, JWTs, credit cards, and password-like strings are skipped during capture. This is a heuristic, not a guarantee.

---

## 🚀 Installation & Setup

### Download Prebuilt Binary (Linux x86_64)

Download `clipstash-v*-x86_64-unknown-linux-gnu.tar.gz` (and verify with the `.sha256` file) from the [GitHub Releases](https://github.com/proust-19/clipstash/releases) page:
```bash
tar -xzf clipstash-v*-x86_64-unknown-linux-gnu.tar.gz
mkdir -p ~/.local/bin
cp clipstash-v*-x86_64-unknown-linux-gnu/clipstash ~/.local/bin/clipstash
```

### Prerequisites (Build from Source)

Ensure Rust and Cargo are installed on your system. If not, install via [rustup.rs](https://rustup.rs/):
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

### Install from Source

```bash
# 1. Clone repository
git clone https://github.com/proust-19/clipstash.git
cd ClipStash

# 2. Build and install binary to ~/.cargo/bin
cargo install --path . --locked

# 3. (Optional) Copy binary to ~/.local/bin for global environment access
mkdir -p ~/.local/bin
cp ~/.cargo/bin/clipstash ~/.local/bin/clipstash
```

### Create Desktop Application Shortcut

To launch ClipStash from your application launcher (Rofi, dmenu, GNOME App Grid, etc.) or pin it to your desktop panel, copy [`packaging/clipstash.desktop`](packaging/clipstash.desktop) (or create `~/.local/share/applications/clipstash.desktop`):
```ini
[Desktop Entry]
Name=ClipStash
Comment=Clipboard History Manager
Exec=/home/YOUR_USERNAME/.local/bin/clipstash gui
Icon=edit-paste
Terminal=false
Type=Application
Categories=Utility;
Keywords=clipboard;copy;paste;history;
StartupNotify=true
```
*(Replace `YOUR_USERNAME` with your actual username or use `$HOME/.local/bin/clipstash gui` if supported).*

2. Update desktop database:
```bash
update-desktop-database ~/.local/share/applications/
```

> ⚠️ **Note on Updating**: When updating ClipStash source code, run `cargo install --path . --locked` and sync the updated binary to `~/.local/bin/clipstash`:
> ```bash
> cargo install --path . --locked && cp ~/.cargo/bin/clipstash ~/.local/bin/clipstash
> ```

---

## 💻 Usage

### 1. Floating GUI Interface

Launch the interactive clipboard window (default mode):
```bash
clipstash
# or explicitly:
clipstash gui
```

GUI keyboard shortcuts: `Ctrl+F` focus search, `↑`/`↓` navigate, `Enter` copy selected entry, `Delete` delete selected entry (when search is not focused), and `Esc` clear search or collapse to bubble. Click `📌`/`📍` to pin/unpin, `🗑` to delete an entry, and `Clear History` to remove all unpinned entries.

### 2. Clipboard Daemon

Run the background daemon to monitor and record clipboard changes automatically:
```bash
clipstash daemon --max-entries 100
```

Only one daemon can run per history file. If a daemon is running, the GUI leaves clipboard capture to it and automatically reloads new entries written by the daemon or CLI; `Pause`/`Resume` in the GUI controls recording for both. If no daemon is running, the GUI captures clipboard changes itself.

> On Wayland, clipboard monitoring requires a compositor that exposes the data-control protocol (tested on X11/XWayland; Hyprland/Sway native Wayland sessions are unverified). GNOME Wayland does not provide this protocol; use X11/XWayland or a compositor such as Hyprland/Sway.

#### Systemd User Service (Recommended)
To run ClipStash daemon automatically at login, copy [`packaging/clipstash.service`](packaging/clipstash.service) to `~/.config/systemd/user/clipstash.service` (or create it with the contents below):
```ini
[Unit]
Description=ClipStash Clipboard Monitoring Daemon
After=graphical-session.target

[Service]
ExecStart=%h/.local/bin/clipstash daemon
Restart=on-failure

[Install]
WantedBy=graphical-session.target
```

Enable and start the service:
```bash
systemctl --user daemon-reload
systemctl --user enable --now clipstash.service
```

### 3. CLI Commands

```bash
# List recent clipboard entries (default limit: 20)
clipstash list

# Search clipboard history
clipstash list --search "query" --limit 50

# Copy an entry back to clipboard by ID
clipstash select <ID>

# Show the most recent copied item
clipstash latest

# Show storage status and statistics
clipstash status

# Clear unpinned entries (keeps pinned entries by default)
clipstash clear

# Clear everything, including pinned entries
clipstash clear --keep-pinned=false
```

---

## ⚙️ Configuration

### Storage Path
ClipStash stores history as JSON.
- **Default path**: `~/.local/share/clipstash/history.json`
- Custom history path:
  ```bash
  clipstash --history-file /custom/path/history.json list
  ```
- New data directories are created with mode `0700`; history, config, and lock files are written with mode `0600`, using atomic temp-file writes and file locking. If you are upgrading an existing installation whose directory was created by an older version, tighten it manually: `chmod 700 ~/.local/share/clipstash`.

### GUI Preferences
Preferences are stored at `~/.config/clipstash/config.json` (mode `0600`). Supported fields include `always_on_top`, `window_pos`, `window_size`, `max_entries`, and `poll_interval_ms`.

### Max Entries limit
- Default limit: `100` entries.
- Change limit during daemon startup:
  ```bash
  clipstash daemon --max-entries 200
  ```
- Alternatively set `max_entries` in `config.json`.

---

## 🔐 Security & Privacy

- Clipboard history is sensitive: it may contain passwords, API keys, private text, and tokens.
- History and config files are private (`0600`) in private directories (`0700`), and updates use locking plus atomic rename.
- Capture is skipped when content matches common sensitive-data patterns. Skips are reported in the GUI or daemon stderr. This detection is best-effort and can have false positives and false negatives; do not rely on it as your only secret protection.
- Clipboard content is stored in plaintext JSON on disk (not encrypted). Protect your user account and backups accordingly.
- On Wayland, data-control support depends on the compositor; on unsupported compositors clipboard access will fail with an error instead of silently monitoring.

---

## ⌨️ Compositor Keybindings

Bind a global hotkey to pop up ClipStash instantly:

### Hyprland (`~/.config/hypr/hyprland.conf`)
```ini
bind = $mainMod, V, exec, clipstash gui
```

### Sway (`~/.config/sway/config`)
```bash
bindsym $mod+v exec clipstash gui
```

### GNOME / KDE / X11
Add a Custom Shortcut in System Settings:
- **Name**: ClipStash
- **Command**: `clipstash gui` (or `/home/username/.local/bin/clipstash gui`)
- **Shortcut**: `Super + V`

---

## 🛠 Integration with Launchers

`clipstash list` currently prints human-readable output with headers and truncated previews, so piping it directly into Rofi/FZF/Wofi is not reliable yet. Machine-readable output for launcher integrations is planned for a future release.

---

## 🛠️ Development & Building

```bash
# Debug build
cargo build --locked

# Release build
cargo build --release --locked

# Format check, lints, and tests
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

---

## 📄 License

Distributed under the [MIT License](LICENSE).

