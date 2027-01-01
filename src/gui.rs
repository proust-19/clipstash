use anyhow::Result;
use eframe::egui::{self, Align, Color32, Id, Layout, RichText, Stroke};
use std::collections::HashSet;
use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::classify::{classify, Kind};
use crate::clipboard::ClipboardMonitor;
use crate::config::Config;
use crate::sensitive;
use crate::storage::{self, ClipboardEntry, ClipboardHistory, DaemonLock};
use crate::util::truncate;

const BG_DARK: Color32 = Color32::from_rgb(37, 37, 39);
const BG_PANEL: Color32 = Color32::from_rgb(28, 28, 30);
const CARD: Color32 = Color32::from_rgb(42, 42, 45);
const CARD_HOVER: Color32 = Color32::from_rgb(50, 50, 54);
const CARD_PIN: Color32 = Color32::from_rgb(51, 46, 34);
const CARD_SELECTED: Color32 = Color32::from_rgb(40, 52, 70);
const BTN_BG: Color32 = Color32::from_rgb(30, 30, 32);
const BTN_HOVER: Color32 = Color32::from_rgb(52, 52, 57);
const STROKE: Color32 = Color32::from_rgb(60, 60, 64);
const CARD_STROKE: Color32 = Color32::from_rgb(54, 54, 58);
const GOLD: Color32 = Color32::from_rgb(234, 179, 8);
const ACCENT: Color32 = Color32::from_rgb(59, 158, 255);
const MUTED: Color32 = Color32::from_rgb(156, 163, 175);
const TEXT: Color32 = Color32::from_rgb(229, 231, 235);
const TEXT_BRIGHT: Color32 = Color32::from_rgb(243, 244, 246);
const DANGER: Color32 = Color32::from_rgb(242, 124, 108);
const BUBBLE: Color32 = Color32::from_rgb(37, 37, 39);
const TOAST: Color32 = Color32::from_rgb(29, 78, 216);
const TOAST_ERR: Color32 = Color32::from_rgb(127, 29, 29);

const SEARCH_ID: &str = "clipstash_search";
const MAX_PREVIEW_CHARS: usize = 20_000;
const DEFAULT_WINDOW_SIZE: [f32; 2] = [500.0, 680.0];
const BUBBLE_SIZE: [f32; 2] = [192.0, 60.0];

fn install_fallback_fonts(ctx: &egui::Context) {
    const FALLBACK_CANDIDATES: &[(&str, &str)] = &[
        ("system-freesans", "/usr/share/fonts/gnu-free/FreeSans.ttf"),
        (
            "system-dejavu",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ),
        (
            "system-dejavu-alt",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        ),
        (
            "system-devanagari-droid",
            "/usr/share/fonts/google-droid-sans-fonts/DroidSansDevanagari-Regular.ttf",
        ),
        (
            "system-devanagari-noto",
            "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
        ),
        (
            "system-symbols2",
            "/usr/share/fonts/google-noto/NotoSansSymbols2-Regular.ttf",
        ),
    ];

    let mut fonts = egui::FontDefinitions::default();
    let mut loaded_any = false;
    for (name, path) in FALLBACK_CANDIDATES {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert((*name).to_string(), egui::FontData::from_owned(bytes));
            if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                prop.push((*name).to_string());
            }
            if let Some(mono) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                mono.push((*name).to_string());
            }
            loaded_any = true;
        }
    }
    if loaded_any {
        ctx.set_fonts(fonts);
    }
}

fn apply_theme(ctx: &egui::Context) {
    install_fallback_fonts(ctx);
    let mut style = (*ctx.style()).clone();
    style.animation_time = 0.03;
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size = egui::vec2(32.0, 28.0);
    style.spacing.scroll = egui::style::ScrollStyle {
        floating: false,
        bar_width: 8.0,
        ..Default::default()
    };

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BG_PANEL;
    visuals.window_fill = BG_DARK;
    visuals.extreme_bg_color = BG_PANEL;
    visuals.faint_bg_color = CARD;
    visuals.hyperlink_color = ACCENT;
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(59, 158, 255, 75);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.window_rounding = egui::Rounding::same(10.0);
    visuals.window_stroke = Stroke::new(1.0_f32, STROKE);

    let rounding = egui::Rounding::same(6.0);
    visuals.widgets.noninteractive.bg_fill = BG_DARK;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, STROKE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.noninteractive.rounding = rounding;

    visuals.widgets.inactive.bg_fill = BTN_BG;
    visuals.widgets.inactive.weak_bg_fill = BTN_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, STROKE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.rounding = rounding;

    visuals.widgets.hovered.bg_fill = BTN_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BTN_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_BRIGHT);
    visuals.widgets.hovered.rounding = rounding;

    visuals.widgets.active.bg_fill = CARD_SELECTED;
    visuals.widgets.active.weak_bg_fill = CARD_SELECTED;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, TEXT_BRIGHT);
    visuals.widgets.active.rounding = rounding;

    style.visuals = visuals;
    ctx.set_style(style);
}

fn panel(margin: f32, fill: Color32) -> egui::Frame {
    egui::Frame::none().inner_margin(margin).fill(fill)
}

fn divider_panel(margin: egui::Margin, fill: Color32) -> egui::Frame {
    egui::Frame::none()
        .inner_margin(margin)
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, STROKE))
}

fn card_frame(bg: Color32, stroke: Color32, selected: bool) -> egui::Frame {
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(
            if selected { 1.75_f32 } else { 1.0_f32 },
            stroke,
        ))
        .rounding(egui::Rounding::same(9.0))
        .inner_margin(12.0)
}

fn parse_hex_color(s: &str) -> Option<Color32> {
    let hex = s.trim().strip_prefix('#')?;
    let nibble = |b: u8| -> Option<u8> {
        let v = (b as char).to_digit(16)? as u8;
        Some(v * 17)
    };
    let byte = |pair: &str| u8::from_str_radix(pair, 16).ok();
    match hex.len() {
        3 => {
            let b = hex.as_bytes();
            Some(Color32::from_rgb(
                nibble(b[0])?,
                nibble(b[1])?,
                nibble(b[2])?,
            ))
        }
        4 => {
            let b = hex.as_bytes();
            Some(Color32::from_rgba_unmultiplied(
                nibble(b[0])?,
                nibble(b[1])?,
                nibble(b[2])?,
                nibble(b[3])?,
            ))
        }
        6 => Some(Color32::from_rgb(
            byte(&hex[0..2])?,
            byte(&hex[2..4])?,
            byte(&hex[4..6])?,
        )),
        8 => Some(Color32::from_rgba_unmultiplied(
            byte(&hex[0..2])?,
            byte(&hex[2..4])?,
            byte(&hex[4..6])?,
            byte(&hex[6..8])?,
        )),
        _ => None,
    }
}

fn action_button(ui: &mut egui::Ui, label: &str, color: Color32) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5).color(color))
            .fill(BTN_BG)
            .stroke(Stroke::new(1.0_f32, STROKE))
            .rounding(egui::Rounding::same(6.0))
            .min_size(egui::vec2(0.0, 29.0)),
    )
}

fn icon_button(ui: &mut egui::Ui, icon: &str, color: Color32) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(icon).size(13.5).color(color))
            .fill(BTN_BG)
            .stroke(Stroke::new(1.0_f32, STROKE))
            .rounding(egui::Rounding::same(6.0))
            .min_size(egui::vec2(34.0, 29.0)),
    )
}

/// True when `key` was pressed without Shift/Alt/Ctrl/Cmd and was consumed.
/// Prevents list navigation from stealing text-editing shortcuts.
fn plain_key(ctx: &egui::Context, key: egui::Key) -> bool {
    let plain = ctx.input(|i| {
        let m = i.modifiers;
        !m.shift && !m.alt && !m.command && !m.ctrl
    });
    plain && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
}

fn kind_color(kind: Kind) -> Color32 {
    match kind {
        Kind::Url => Color32::from_rgb(96, 165, 250),
        Kind::Email => Color32::from_rgb(167, 139, 250),
        Kind::Path => Color32::from_rgb(52, 211, 153),
        Kind::Color => Color32::from_rgb(244, 114, 182),
        Kind::Number => Color32::from_rgb(251, 191, 36),
        Kind::Code => Color32::from_rgb(45, 212, 191),
        Kind::Text => MUTED,
    }
}

fn warning_banner(ui: &mut egui::Ui, title: &str, detail: &str) {
    egui::Frame::none()
        .fill(TOAST_ERR)
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("⚠️ {title}"))
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.label(
                RichText::new(detail)
                    .small()
                    .color(Color32::from_rgb(254, 226, 226)),
            );
        });
}

struct EntryMeta {
    kind: Kind,
    swatch: Option<Color32>,
    char_count: usize,
    line_count: usize,
    truncated: bool,
    collapsed_preview: String,
    expanded_preview: Option<String>,
    content_lower: String,
}

impl EntryMeta {
    fn from_content(content: &str) -> Self {
        let kind = classify(content);
        let swatch = if kind == Kind::Color {
            parse_hex_color(content)
        } else {
            None
        };
        let char_count = content.chars().count();
        let line_count = content.lines().count();
        let truncated = char_count > MAX_PREVIEW_CHARS;
        let preview_source = if truncated {
            truncate(content, MAX_PREVIEW_CHARS)
        } else {
            String::new()
        };
        let source = if truncated {
            preview_source.as_str()
        } else {
            content
        };
        let mut collapsed_preview = source.lines().take(2).collect::<Vec<_>>().join("\n");
        if line_count > 2 {
            collapsed_preview.push_str("\n...");
        }
        Self {
            kind,
            swatch,
            char_count,
            line_count,
            truncated,
            collapsed_preview,
            expanded_preview: truncated.then_some(preview_source),
            content_lower: content.to_lowercase(),
        }
    }
}

#[derive(Default)]
struct ViewCache {
    meta_version: Option<u64>,
    meta: Vec<EntryMeta>,
    query_valid: bool,
    query: String,
    pinned_on_top: bool,
    visible_indices: Vec<usize>,
}

impl ViewCache {
    fn refresh(
        &mut self,
        entries: &[ClipboardEntry],
        history_version: u64,
        raw_query: &str,
        pinned_on_top: bool,
    ) {
        if self.meta_version != Some(history_version) || self.meta.len() != entries.len() {
            self.meta = entries
                .iter()
                .map(|entry| EntryMeta::from_content(&entry.content))
                .collect();
            self.meta_version = Some(history_version);
            self.query_valid = false;
        }

        let query = raw_query.trim();
        if !self.query_valid || self.query != query || self.pinned_on_top != pinned_on_top {
            let query_lower = query.to_lowercase();
            self.visible_indices = entries
                .iter()
                .enumerate()
                .filter(|(idx, _)| {
                    query_lower.is_empty() || self.meta[*idx].content_lower.contains(&query_lower)
                })
                .map(|(idx, _)| idx)
                .collect();
            // Always sort newest-first by timestamp (reverse index breaks ties);
            // when On Top is enabled, float pinned entries to the top in timestamp order.
            self.visible_indices.sort_by_key(|&idx| {
                (
                    pinned_on_top && !entries[idx].pinned,
                    std::cmp::Reverse(entries[idx].timestamp),
                    std::cmp::Reverse(idx),
                )
            });
            self.query.clear();
            self.query.push_str(query);
            self.pinned_on_top = pinned_on_top;
            self.query_valid = true;
        }
    }
}

enum CardAction {
    TogglePin(u64),
    ToggleExpand(u64),
    Delete(u64),
    Copy { id: u64, content: String },
}

fn render_badge(ui: &mut egui::Ui, meta: &EntryMeta) {
    let badge = if meta.line_count > 1 {
        format!("{} lines", meta.line_count)
    } else {
        format!("{} chars", meta.char_count)
    };
    if let Some(color) = meta.swatch {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, egui::Rounding::same(3.0), color);
        ui.painter().rect_stroke(
            rect,
            egui::Rounding::same(3.0),
            Stroke::new(1.0_f32, STROKE),
        );
        resp.on_hover_text("Color swatch");
    } else if meta.kind != Kind::Text {
        ui.label(
            RichText::new(meta.kind.emoji())
                .size(13.5)
                .color(kind_color(meta.kind)),
        )
        .on_hover_text(meta.kind.label());
    }
    ui.label(RichText::new(badge).size(12.5).color(MUTED));
}

fn draw_triangle(painter: &egui::Painter, center: egui::Pos2, up: bool, color: Color32) {
    let half_w = 4.2_f32;
    let half_h = 3.2_f32;
    let points = if up {
        vec![
            egui::pos2(center.x, center.y - half_h),
            egui::pos2(center.x + half_w, center.y + half_h),
            egui::pos2(center.x - half_w, center.y + half_h),
        ]
    } else {
        vec![
            egui::pos2(center.x - half_w, center.y - half_h),
            egui::pos2(center.x + half_w, center.y - half_h),
            egui::pos2(center.x, center.y + half_h),
        ]
    };
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

fn render_expand_button(
    ui: &mut egui::Ui,
    id: u64,
    is_expanded: bool,
    compact: bool,
    action: &mut Option<CardAction>,
) {
    let text = if compact {
        ""
    } else if is_expanded {
        "Collapse"
    } else {
        "Expand"
    };
    let hover = if is_expanded { "Collapse" } else { "Expand" };
    let desired_size = if compact {
        egui::vec2(34.0, 29.0)
    } else {
        let approx_text_w = if is_expanded { 52.0 } else { 44.0 };
        egui::vec2(approx_text_w + 34.0, 29.0)
    };
    let (rect, resp) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    let hovered = resp.hovered();
    let fill = if resp.is_pointer_button_down_on() {
        CARD_SELECTED
    } else if hovered {
        BTN_HOVER
    } else {
        BTN_BG
    };
    let stroke_color = if hovered { ACCENT } else { STROKE };
    ui.painter()
        .rect_filled(rect, egui::Rounding::same(6.0), fill);
    ui.painter().rect_stroke(
        rect,
        egui::Rounding::same(6.0),
        Stroke::new(1.0_f32, stroke_color),
    );
    let tri_center = if compact {
        rect.center()
    } else {
        egui::pos2(rect.left() + 14.0, rect.center().y)
    };
    draw_triangle(ui.painter(), tri_center, is_expanded, ACCENT);
    if !compact {
        ui.painter().text(
            egui::pos2(rect.left() + 24.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            egui::FontId::proportional(12.5),
            ACCENT,
        );
    }
    if resp.clicked() {
        *action = Some(CardAction::ToggleExpand(id));
    }
    if compact && hovered {
        resp.on_hover_text(hover);
    }
}

fn render_card_actions(
    ui: &mut egui::Ui,
    entry: &ClipboardEntry,
    meta: &EntryMeta,
    is_expanded: bool,
    action: &mut Option<CardAction>,
) {
    let card_width = ui.available_width();
    let compact = card_width < 360.0;
    let stacked = card_width < 290.0;

    let render_pin = |ui: &mut egui::Ui, action: &mut Option<CardAction>| {
        let pin_btn = icon_button(
            ui,
            if entry.pinned { "📌" } else { "📍" },
            if entry.pinned { GOLD } else { DANGER },
        );
        if pin_btn.clicked() {
            *action = Some(CardAction::TogglePin(entry.id));
        }
        if pin_btn.hovered() {
            pin_btn.on_hover_text(if entry.pinned {
                "Unpin item"
            } else {
                "Pin item"
            });
        }
    };

    let render_copy_delete = |ui: &mut egui::Ui, action: &mut Option<CardAction>| {
        let del = icon_button(ui, "🗑", DANGER);
        if del.clicked() {
            *action = Some(CardAction::Delete(entry.id));
        }
        if del.hovered() {
            del.on_hover_text("Delete entry");
        }

        let copy = icon_button(ui, "📋", TEXT);
        if copy.clicked() {
            *action = Some(CardAction::Copy {
                id: entry.id,
                content: entry.content.clone(),
            });
        }
        if copy.hovered() {
            copy.on_hover_text("Copy full content");
        }
    };

    if stacked {
        if card_width < 150.0 {
            ui.horizontal_wrapped(|ui| {
                render_pin(ui, action);
                render_copy_delete(ui, action);
            });
        } else {
            ui.horizontal(|ui| {
                render_pin(ui, action);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    render_copy_delete(ui, action);
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            render_badge(ui, meta);
            if meta.line_count > 2 {
                render_expand_button(ui, entry.id, is_expanded, true, action);
            }
        });
    } else {
        ui.horizontal(|ui| {
            render_pin(ui, action);
            render_badge(ui, meta);

            if meta.line_count > 2 {
                render_expand_button(ui, entry.id, is_expanded, compact, action);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                render_copy_delete(ui, action);
            });
        });
    }
}

fn file_stamp(path: &Path) -> Option<(Option<SystemTime>, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok(), meta.len()))
}

/// Path for the single-instance socket, per-user so other users cannot squat it.
fn socket_path() -> PathBuf {
    use std::os::unix::fs::MetadataExt;

    let base = dirs::runtime_dir().unwrap_or_else(|| {
        let uid = dirs::home_dir()
            .and_then(|home| std::fs::metadata(home).ok())
            .map(|meta| meta.uid())
            .unwrap_or_else(std::process::id);
        std::env::temp_dir().join(format!("clipstash-{uid}"))
    });
    base.join("clipstash.sock")
}

pub fn run_gui(history_path: PathBuf) -> Result<()> {
    let socket_path = socket_path();

    // If another instance is alive, ask it to focus and exit quietly.
    if let Ok(mut stream) = UnixStream::connect(&socket_path) {
        let _ = stream.write_all(b"show\n");
        println!("ClipStash is already running. Focusing existing window.");
        return Ok(());
    }

    let _ = std::fs::remove_file(&socket_path);
    let listener = UnixListener::bind(&socket_path)
        .map_err(|e| anyhow::anyhow!("Failed to bind single instance socket: {e}"))?;

    let config = Config::load();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ClipStash - Floating Clipboard Manager")
        .with_app_id("clipstash")
        .with_min_inner_size([120.0, 48.0])
        .with_decorations(true)
        .with_transparent(false)
        .with_resizable(true);
    if let Some(size) = config.window_size {
        viewport = viewport.with_inner_size(size);
    }
    if let Some(pos) = config.window_pos {
        viewport = viewport.with_position(pos);
    }
    if config.always_on_top {
        viewport = viewport.with_always_on_top();
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let show_requested = Arc::new(AtomicBool::new(false));
    let res = eframe::run_native(
        "ClipStash",
        native_options,
        Box::new(move |cc| {
            apply_theme(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            let listener_show = Arc::clone(&show_requested);
            std::thread::spawn(move || {
                for _ in listener.incoming().flatten() {
                    listener_show.store(true, Ordering::Release);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                }
            });
            Ok(Box::new(ClipStashApp::new(
                history_path,
                config,
                show_requested,
            )))
        }),
    );

    let _ = std::fs::remove_file(&socket_path);
    res.map_err(|e| anyhow::anyhow!("Failed to start GUI: {e}"))
}

struct ClipStashApp {
    history_path: PathBuf,
    history: ClipboardHistory,
    history_version: u64,
    last_file_stamp: Option<(Option<SystemTime>, u64)>,
    cache: ViewCache,
    monitor: Option<ClipboardMonitor>,
    daemon_running: bool,
    last_daemon_check: Instant,
    config: Config,
    search_query: String,
    toast: Option<(String, Instant)>,
    history_error: Option<String>,
    is_expanded: bool,
    always_on_top: bool,
    pinned_on_top: bool,
    is_paused: bool,
    expanded_items: HashSet<u64>,
    selected: Option<u64>,
    focus_search: bool,
    blur_search: bool,
    search_has_focus: bool,
    scroll_to_selected: bool,
    show_requested: Arc<AtomicBool>,
    last_geom: Option<([f32; 2], [f32; 2])>,
}

impl ClipStashApp {
    fn new(history_path: PathBuf, config: Config, show_requested: Arc<AtomicBool>) -> Self {
        let (mut history, history_error) = match ClipboardHistory::load(&history_path) {
            Ok(history) => (history, None),
            Err(err) => {
                eprintln!("Warning: could not load history: {err:#}");
                (
                    ClipboardHistory::new(config.max_entries.unwrap_or(100)),
                    Some(format!("{err:#}")),
                )
            }
        };
        if let Some(max) = config.max_entries {
            history.set_max_entries(max);
        }
        let (mut monitor, clipboard_error) = match ClipboardMonitor::new() {
            Ok(monitor) => (Some(monitor), None),
            Err(err) => (None, Some(format!("{err:#}"))),
        };
        let mut toast =
            clipboard_error.map(|err| (format!("Clipboard unavailable: {err}"), Instant::now()));
        let daemon_running = DaemonLock::is_running(&history_path);
        let is_paused = storage::is_paused(&history_path);

        // Only capture/save when the existing file loaded cleanly, not paused, and no daemon owns capture.
        if history_error.is_none() && !daemon_running && !is_paused {
            if let Some(monitor) = monitor.as_mut() {
                if let Some(content) = monitor.get_current_content().ok().flatten() {
                    if let Some(matched) = sensitive::detect_sensitive(&content) {
                        toast = Some((
                            format!("Skipped sensitive content: {}", matched.label()),
                            Instant::now(),
                        ));
                    } else {
                        match ClipboardHistory::transact(&history_path, |history| {
                            if let Some(max) = config.max_entries {
                                history.set_max_entries(max);
                            }
                            Ok(history.add_entry(content))
                        }) {
                            Ok((_, updated)) => history = updated,
                            Err(err) => eprintln!("Warning: could not update history: {err:#}"),
                        }
                    }
                }
            }
        }

        let last_file_stamp = file_stamp(&history_path);
        Self {
            history_path,
            history,
            history_version: 0,
            last_file_stamp,
            cache: ViewCache::default(),
            monitor,
            daemon_running,
            last_daemon_check: Instant::now(),
            always_on_top: config.always_on_top,
            pinned_on_top: false,
            config,
            search_query: String::new(),
            toast,
            history_error,
            is_expanded: true,
            is_paused,
            expanded_items: HashSet::new(),
            selected: None,
            focus_search: true,
            blur_search: false,
            search_has_focus: false,
            scroll_to_selected: false,
            show_requested,
            last_geom: None,
        }
    }

    fn transact_history<T>(&mut self, f: impl FnOnce(&mut ClipboardHistory) -> T) -> Option<T> {
        if self.history_error.is_some() {
            return None;
        }
        let max_entries = self.config.max_entries;
        match ClipboardHistory::transact(&self.history_path, |history| {
            if let Some(max) = max_entries {
                history.set_max_entries(max);
            }
            Ok(f(history))
        }) {
            Ok((value, history)) => {
                self.history = history;
                self.history_version = self.history_version.wrapping_add(1);
                self.last_file_stamp = file_stamp(&self.history_path);
                Some(value)
            }
            Err(err) => {
                self.toast = Some((format!("Save failed: {err:#}"), Instant::now()));
                None
            }
        }
    }

    fn reload_history_if_changed(&mut self) {
        if self.history_error.is_some() {
            return;
        }
        let stamp = file_stamp(&self.history_path);
        if stamp == self.last_file_stamp {
            return;
        }
        match ClipboardHistory::load(&self.history_path) {
            Ok(mut history) => {
                if let Some(max) = self.config.max_entries {
                    history.set_max_entries(max);
                }
                self.history = history;
                self.history_version = self.history_version.wrapping_add(1);
                self.last_file_stamp = stamp;
            }
            Err(err) => {
                eprintln!("Warning: could not reload history: {err:#}");
            }
        }
    }

    fn copy_to_clipboard(&mut self, content: &str) {
        let Some(monitor) = self.monitor.as_mut() else {
            self.toast = Some((
                "Copy failed: clipboard unavailable".to_string(),
                Instant::now(),
            ));
            return;
        };
        match monitor.set_content(content) {
            Ok(()) => {
                let preview = truncate(content, 25);
                self.toast = Some((format!("Copied: \"{preview}\""), Instant::now()));
            }
            Err(err) => {
                self.toast = Some((format!("Copy failed: {err}"), Instant::now()));
            }
        }
    }

    fn delete_entry(&mut self, id: u64) {
        if self.transact_history(|history| history.delete_entry(id)) == Some(true) {
            if self.selected == Some(id) {
                self.selected = None;
            }
            self.toast = Some(("Entry deleted".to_string(), Instant::now()));
        }
    }

    fn toggle_pin(&mut self, id: u64) {
        self.transact_history(|history| history.toggle_pin(id));
    }

    fn clear_unpinned(&mut self) {
        if self.transact_history(|history| history.clear()).is_some() {
            if let Some(id) = self.selected {
                if self.history.get_entry(id).is_none() {
                    self.selected = None;
                }
            }
            self.toast = Some(("Cleared unpinned entries".to_string(), Instant::now()));
        }
    }

    fn save_config(&self) {
        let mut config = self.config.clone();
        config.always_on_top = self.always_on_top;
        if let Some((pos, size)) = self.last_geom {
            config.window_pos = Some(pos);
            config.window_size = Some(size);
        }
        if cfg!(test) {
            return;
        }
        if let Err(err) = config.save() {
            eprintln!("Warning: failed to save config: {err:#}");
        }
    }

    fn request_search_focus(&mut self) {
        self.focus_search = true;
        self.blur_search = false;
    }

    fn request_search_blur(&mut self) {
        self.blur_search = true;
        self.focus_search = false;
    }

    fn expand(&mut self, ctx: &egui::Context) {
        self.is_expanded = true;
        self.request_search_focus();
        let size = self.config.window_size.unwrap_or(DEFAULT_WINDOW_SIZE);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
            size[0], size[1],
        )));
        if self.always_on_top {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::AlwaysOnTop,
            ));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
        self.save_config();
    }

    fn collapse_to_bubble(&mut self, ctx: &egui::Context) {
        self.is_expanded = false;
        self.focus_search = false;
        self.blur_search = false;
        self.search_has_focus = false;
        self.save_config();
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
            BUBBLE_SIZE[0],
            BUBBLE_SIZE[1],
        )));
        if self.always_on_top {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::AlwaysOnTop,
            ));
        }
        ctx.request_repaint();
    }

    fn refresh_cache(&mut self) {
        self.cache.refresh(
            self.history.list(),
            self.history_version,
            &self.search_query,
            self.pinned_on_top,
        );
    }

    fn clamp_selection(&mut self) {
        if let Some(id) = self.selected {
            let entries = self.history.list();
            if !self
                .cache
                .visible_indices
                .iter()
                .any(|&idx| entries[idx].id == id)
            {
                self.selected = self
                    .cache
                    .visible_indices
                    .first()
                    .map(|&idx| entries[idx].id);
            }
        }
    }

    fn handle_show_request(&mut self, ctx: &egui::Context) {
        if self.show_requested.swap(false, Ordering::AcqRel) {
            if !self.is_expanded {
                self.expand(ctx);
            } else {
                self.request_search_focus();
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }
        }
    }

    fn handle_find_shortcut(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            if !self.is_expanded {
                self.expand(ctx);
            } else {
                self.request_search_focus();
            }
        }
    }

    /// Handles keyboard shortcuts in the expanded view. Returns true when collapsed.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) -> bool {
        let up = plain_key(ctx, egui::Key::ArrowUp);
        let down = plain_key(ctx, egui::Key::ArrowDown);
        if up || down {
            let entries = self.history.list();
            let visible = &self.cache.visible_indices;
            if visible.is_empty() {
                self.selected = None;
            } else {
                let current = self
                    .selected
                    .and_then(|id| visible.iter().position(|&idx| entries[idx].id == id));
                let next = match current {
                    Some(index) if down => (index + 1).min(visible.len() - 1),
                    Some(index) => index.saturating_sub(1),
                    None if down => 0,
                    None => visible.len() - 1,
                };
                self.selected = Some(entries[visible[next]].id);
                self.scroll_to_selected = true;
                ctx.request_repaint();
            }
        }

        if plain_key(ctx, egui::Key::Enter) {
            let content = {
                let entries = self.history.list();
                let visible = &self.cache.visible_indices;
                self.selected
                    .and_then(|id| {
                        visible
                            .iter()
                            .map(|&idx| &entries[idx])
                            .find(|e| e.id == id)
                    })
                    .or_else(|| visible.first().map(|&idx| &entries[idx]))
                    .map(|e| e.content.clone())
            };
            if let Some(content) = content {
                self.copy_to_clipboard(&content);
            }
        }

        if !ctx.wants_keyboard_input() && plain_key(ctx, egui::Key::Delete) {
            if let Some(id) = self.selected {
                self.delete_entry(id);
            }
        }

        if plain_key(ctx, egui::Key::Escape) {
            if !self.search_query.is_empty() || self.search_has_focus || ctx.wants_keyboard_input()
            {
                self.search_query.clear();
                self.request_search_blur();
            } else {
                self.collapse_to_bubble(ctx);
                return true;
            }
        }

        false
    }

    fn bubble(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(panel(6.0, BG_PANEL))
            .show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    let text = format!("📋 ClipStash ({})", self.history.list().len());
                    let resp = egui::Frame::none()
                        .fill(BUBBLE)
                        .stroke(Stroke::new(1.5_f32, ACCENT))
                        .rounding(egui::Rounding::same(22.0))
                        .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&text).size(14.0).strong().color(ACCENT));
                        })
                        .response;

                    let response = ui.interact(resp.rect, ui.id(), egui::Sense::click_and_drag());
                    if response.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if response.clicked() {
                        self.expand(ctx);
                    }
                    response.on_hover_text("Click to expand, Ctrl+F to search, or drag to move");
                });
            });
    }

    fn header_controls(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, compact: bool) {
        let bubble_label = if compact { "➖" } else { "➖ Bubble" };
        if action_button(ui, bubble_label, TEXT)
            .on_hover_text("Collapse to bubble (Esc)")
            .clicked()
        {
            self.collapse_to_bubble(ctx);
        }

        let (label, color) = if self.is_paused {
            (if compact { "🔓" } else { "🔓 Resume" }, DANGER)
        } else {
            (if compact { "🔒" } else { "🔒 Pause" }, TEXT)
        };
        if action_button(ui, label, color)
            .on_hover_text("Pause or resume clipboard recording")
            .clicked()
        {
            let next = !self.is_paused;
            match storage::set_paused(&self.history_path, next) {
                Ok(()) => self.is_paused = next,
                Err(err) => {
                    self.toast = Some((format!("Save failed: {err:#}"), Instant::now()));
                }
            }
        }

        let sort_label = if compact {
            if self.pinned_on_top {
                "📌"
            } else {
                "📍"
            }
        } else if self.pinned_on_top {
            "📌 On Top"
        } else {
            "📍 Normal"
        };
        if action_button(ui, sort_label, if self.pinned_on_top { GOLD } else { TEXT })
            .on_hover_text("Sort pinned items first (On Top) or strictly by timestamp (Normal)")
            .clicked()
        {
            self.pinned_on_top = !self.pinned_on_top;
        }

        if !compact {
            ui.label(
                RichText::new(format!("{} items", self.history.list().len()))
                    .size(12.5)
                    .color(MUTED),
            );
        }
    }

    fn header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("header_panel")
            .frame(divider_panel(egui::Margin::same(14.0), BG_DARK))
            .show(ctx, |ui| {
                let width = ui.available_width();
                let compact = width < 440.0;
                let very_compact = width < 290.0;
                if very_compact {
                    ui.label(
                        RichText::new("📋 ClipStash")
                            .size(17.5)
                            .strong()
                            .color(ACCENT),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        self.header_controls(ctx, ui, true);
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("📋 ClipStash")
                                .size(17.5)
                                .strong()
                                .color(ACCENT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            self.header_controls(ctx, ui, compact);
                        });
                    });
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("🔍").size(15.0).color(MUTED));
                    let search_stroke = if self.search_has_focus {
                        Stroke::new(1.5_f32, ACCENT)
                    } else {
                        Stroke::new(1.0_f32, STROKE)
                    };
                    let reserve_clear = if self.search_query.is_empty() {
                        0.0
                    } else {
                        36.0
                    };
                    let box_width = (ui.available_width() - reserve_clear).max(48.0);
                    egui::Frame::none()
                        .fill(BG_PANEL)
                        .stroke(search_stroke)
                        .rounding(egui::Rounding::same(7.0))
                        .inner_margin(egui::Margin::symmetric(10.0, 7.0))
                        .show(ui, |ui| {
                            ui.set_min_width((box_width - 20.0).max(28.0));
                            let search = ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .id(Id::new(SEARCH_ID))
                                    .frame(false)
                                    .font(egui::FontId::proportional(13.5))
                                    .hint_text("Search history (Ctrl+F)")
                                    .desired_width((box_width - 20.0).max(28.0)),
                            );
                            if self.focus_search {
                                search.request_focus();
                                self.focus_search = false;
                            }
                            if self.blur_search {
                                search.surrender_focus();
                                self.blur_search = false;
                            }
                            self.search_has_focus = search.has_focus();
                        });
                    if !self.search_query.is_empty()
                        && icon_button(ui, "❌", MUTED)
                            .on_hover_text("Clear search")
                            .clicked()
                    {
                        self.search_query.clear();
                        self.request_search_focus();
                    }
                });

                if let Some(error) = &self.history_error {
                    ui.add_space(6.0);
                    warning_banner(
                        ui,
                        "History file could not be read. Changes won't be saved.",
                        error,
                    );
                }

                if let Some((msg, created_at)) = &self.toast {
                    if created_at.elapsed() < Duration::from_secs(3) {
                        ui.add_space(6.0);
                        let fill = if msg.starts_with("Copy failed")
                            || msg.starts_with("Save failed")
                            || msg.starts_with("Skipped sensitive")
                        {
                            TOAST_ERR
                        } else {
                            TOAST
                        };
                        egui::Frame::none()
                            .fill(fill)
                            .rounding(egui::Rounding::same(6.0))
                            .inner_margin(6.0)
                            .show(ui, |ui| {
                                ui.centered_and_justified(|ui| {
                                    ui.label(RichText::new(msg).strong().color(Color32::WHITE));
                                });
                            });
                    } else {
                        self.toast = None;
                    }
                }
            });
    }

    fn footer(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("footer_panel")
            .frame(divider_panel(egui::Margin::symmetric(12.0, 9.0), BG_DARK))
            .show(ctx, |ui| {
                let width = ui.available_width();
                if width < 280.0 {
                    ui.horizontal_wrapped(|ui| {
                        if action_button(ui, "Clear", DANGER)
                            .on_hover_text("Clear unpinned entries")
                            .clicked()
                        {
                            self.clear_unpinned();
                        }
                        ui.label(
                            RichText::new("↑↓ · Enter · Del · Esc")
                                .size(12.0)
                                .color(MUTED),
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        let (hint, clear_label) = if width < 410.0 {
                            ("↑↓ · Enter · Del · Esc", "Clear")
                        } else {
                            (
                                "↑↓ Navigate · Enter Copy · Del Delete · Esc Minimize",
                                "Clear History",
                            )
                        };
                        ui.label(RichText::new(hint).size(12.0).color(MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action_button(ui, clear_label, DANGER)
                                .on_hover_text("Clear unpinned entries")
                                .clicked()
                            {
                                self.clear_unpinned();
                            }
                        });
                    });
                }
            });
    }

    fn apply_card_action(&mut self, action: CardAction) {
        match action {
            CardAction::TogglePin(id) => {
                self.selected = Some(id);
                self.toggle_pin(id);
            }
            CardAction::ToggleExpand(id) => {
                self.selected = Some(id);
                if !self.expanded_items.remove(&id) {
                    self.expanded_items.insert(id);
                }
            }
            CardAction::Delete(id) => {
                self.selected = Some(id);
                self.delete_entry(id);
            }
            CardAction::Copy { id, content } => {
                self.selected = Some(id);
                self.copy_to_clipboard(&content);
            }
        }
    }

    fn history_list(&mut self, ctx: &egui::Context) {
        let mut action: Option<CardAction> = None;
        egui::CentralPanel::default()
            .frame(panel(10.0, BG_PANEL))
            .show(ctx, |ui| {
                if self.cache.visible_indices.is_empty() {
                    let has_query = !self.search_query.trim().is_empty();
                    ui.add_space((ui.available_height() * 0.22).max(24.0));
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(if has_query { "🔎" } else { "📋" }).size(42.0));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(if has_query {
                                "No matching entries"
                            } else {
                                "No clipboard entries yet"
                            })
                            .size(16.0)
                            .strong()
                            .color(TEXT),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(if has_query {
                                "Try a different search term."
                            } else {
                                "Copy some text and it will appear here."
                            })
                            .color(MUTED),
                        );
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new("Ctrl+F  Search     ↑↓  Navigate     Enter  Copy")
                                .small()
                                .color(MUTED),
                        );
                    });
                    return;
                }

                let width = ui.available_width();
                let entries = self.history.list();
                let meta_list = &self.cache.meta;
                let selected_id = self.selected;
                let scroll_to_selected = self.scroll_to_selected;
                let expanded_items = &self.expanded_items;

                let extra_scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if extra_scroll_y.abs() > 0.0 {
                            ui.scroll_with_delta(egui::vec2(0.0, extra_scroll_y * 3.0));
                            ctx.request_repaint();
                        }
                        ui.set_max_width(width);
                        for &idx in &self.cache.visible_indices {
                            let entry = &entries[idx];
                            let meta = &meta_list[idx];
                            let selected = selected_id == Some(entry.id);
                            let is_expanded = expanded_items.contains(&entry.id);

                            let pointer_over = ui.rect_contains_pointer(egui::Rect::from_min_size(
                                ui.cursor().min,
                                egui::vec2(width, 64.0),
                            ));
                            let bg = if entry.pinned {
                                CARD_PIN
                            } else if selected {
                                CARD_SELECTED
                            } else if pointer_over {
                                CARD_HOVER
                            } else {
                                CARD
                            };
                            let stroke = if entry.pinned {
                                GOLD
                            } else if selected {
                                ACCENT
                            } else {
                                CARD_STROKE
                            };

                            let response = card_frame(bg, stroke, selected)
                                .show(ui, |ui| {
                                    ui.set_max_width(ui.available_width());
                                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);

                                    render_card_actions(ui, entry, meta, is_expanded, &mut action);
                                    ui.add_space(6.0);

                                    let display: &str = if is_expanded {
                                        meta.expanded_preview.as_deref().unwrap_or(&entry.content)
                                    } else {
                                        &meta.collapsed_preview
                                    };

                                    let label = ui.add(
                                        egui::Label::new(
                                            RichText::new(display).size(13.5).color(TEXT_BRIGHT),
                                        )
                                        .wrap()
                                        .sense(egui::Sense::click()),
                                    );
                                    if label.clicked() {
                                        action = Some(CardAction::Copy {
                                            id: entry.id,
                                            content: entry.content.clone(),
                                        });
                                    }
                                    if label.hovered() {
                                        label
                                            .on_hover_text("Click to copy full text")
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    }

                                    if meta.truncated {
                                        ui.add_space(2.0);
                                        ui.label(
                                            RichText::new(
                                                "Preview truncated — copying keeps the full text",
                                            )
                                            .small()
                                            .color(MUTED),
                                        );
                                    }
                                })
                                .response;

                            if selected && scroll_to_selected {
                                response.scroll_to_me(None);
                            }
                            ui.add_space(8.0);
                        }
                    });
                self.scroll_to_selected = false;
            });

        if let Some(action) = action {
            self.apply_card_action(action);
        }
    }
}

impl eframe::App for ClipStashApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(self.config.poll_interval_ms.max(100)));

        // Remember the expanded window geometry for the config file.
        if self.is_expanded {
            let geometry = ctx.input(|i| {
                let info = i.viewport();
                info.inner_rect.zip(info.outer_rect).map(|(inner, outer)| {
                    ([outer.min.x, outer.min.y], [inner.width(), inner.height()])
                })
            });
            if let Some(geometry) = geometry {
                self.last_geom = Some(geometry);
            }
        }

        if self.last_daemon_check.elapsed() >= Duration::from_secs(2) {
            self.daemon_running = DaemonLock::is_running(&self.history_path);
            self.is_paused = storage::is_paused(&self.history_path);
            self.last_daemon_check = Instant::now();
        }
        self.reload_history_if_changed();
        let clipboard_changed = self
            .monitor
            .as_mut()
            .map(|monitor| monitor.has_changed())
            .unwrap_or(false);
        if clipboard_changed {
            if let Some(content) = self
                .monitor
                .as_ref()
                .and_then(|monitor| monitor.last_content())
                .map(str::to_string)
            {
                if !self.is_paused && !self.daemon_running {
                    if let Some(matched) = sensitive::detect_sensitive(&content) {
                        self.toast = Some((
                            format!("Skipped sensitive content: {}", matched.label()),
                            Instant::now(),
                        ));
                    } else {
                        self.transact_history(|history| history.add_entry(content));
                    }
                }
            }
        }

        self.handle_show_request(ctx);
        self.handle_find_shortcut(ctx);

        if !self.is_expanded {
            self.bubble(ctx);
            return;
        }

        self.refresh_cache();
        if self.handle_shortcuts(ctx) {
            self.bubble(ctx);
            return;
        }

        self.header(ctx);
        if !self.is_expanded {
            egui::CentralPanel::default()
                .frame(panel(0.0, BG_DARK))
                .show(ctx, |_| {});
            return;
        }
        self.refresh_cache();
        self.clamp_selection();
        self.footer(ctx);
        self.history_list(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_config();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app(contents: &[&str]) -> ClipStashApp {
        let mut history = ClipboardHistory::new(50);
        for content in contents {
            history.add_entry((*content).to_string());
        }
        ClipStashApp {
            history_path: PathBuf::from("/tmp/clipstash-unused-test-history.json"),
            history,
            history_version: 0,
            last_file_stamp: None,
            cache: ViewCache::default(),
            monitor: None,
            daemon_running: false,
            last_daemon_check: Instant::now(),
            config: Config::default(),
            search_query: String::new(),
            toast: None,
            history_error: None,
            is_expanded: true,
            always_on_top: true,
            pinned_on_top: false,
            is_paused: false,
            expanded_items: HashSet::new(),
            selected: None,
            focus_search: true,
            blur_search: false,
            search_has_focus: false,
            scroll_to_selected: false,
            show_requested: Arc::new(AtomicBool::new(false)),
            last_geom: None,
        }
    }

    fn key_input(key: egui::Key, modifiers: egui::Modifiers) -> egui::RawInput {
        egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn view_cache_tracks_metadata_and_refreshes_on_query_or_version() {
        let mut history = ClipboardHistory::new(10);
        history.add_entry("https://example.com".into());
        history.add_entry("line1\nline2\nline3\nline4".into());
        let mut cache = ViewCache::default();

        cache.refresh(history.list(), 0, "  EXAMPLE ", false);
        assert_eq!(cache.visible_indices, vec![0]);
        assert_eq!(cache.meta[0].kind, Kind::Url);
        assert_eq!(cache.meta[1].line_count, 4);
        assert!(cache.meta[1].collapsed_preview.ends_with("\n..."));
        assert!(!cache.meta[1].truncated);
        assert!(cache.meta[1].expanded_preview.is_none());

        // Same query & version reuses cached vector cleanly.
        let before_ptr = cache.meta.as_ptr();
        cache.refresh(history.list(), 0, "EXAMPLE", false);
        assert_eq!(cache.meta.as_ptr(), before_ptr);
        assert_eq!(cache.visible_indices, vec![0]);

        // Clearing query returns newest-first order.
        cache.refresh(history.list(), 0, "", false);
        assert_eq!(cache.visible_indices, vec![1, 0]);

        // Bumping version refreshes metadata and visible indices.
        history.add_entry("hello example".into());
        cache.refresh(history.list(), 1, "example", false);
        assert_eq!(cache.visible_indices, vec![2, 0]);
    }

    #[test]
    fn ctrl_f_expands_bubble_and_requests_search_focus() {
        let mut app = test_app(&["alpha"]);
        app.is_expanded = false;
        app.focus_search = false;
        app.blur_search = true;
        let ctx = egui::Context::default();

        let _ = ctx.run(key_input(egui::Key::F, egui::Modifiers::COMMAND), |ctx| {
            app.handle_find_shortcut(ctx);
        });

        assert!(app.is_expanded);
        assert!(app.focus_search);
        assert!(!app.blur_search);
    }

    #[test]
    fn show_request_expands_bubble_and_focuses_search() {
        let mut app = test_app(&["alpha"]);
        app.is_expanded = false;
        app.focus_search = false;
        app.show_requested.store(true, Ordering::Release);
        let ctx = egui::Context::default();

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            app.handle_show_request(ctx);
        });

        assert!(app.is_expanded);
        assert!(app.focus_search);
        assert!(!app.show_requested.load(Ordering::Acquire));
    }

    #[test]
    fn escape_blurs_search_then_collapses_to_bubble() {
        let mut app = test_app(&["alpha"]);
        app.refresh_cache();
        app.search_query = "alp".into();
        app.search_has_focus = true;
        let ctx = egui::Context::default();

        let mut collapsed = false;
        let _ = ctx.run(key_input(egui::Key::Escape, egui::Modifiers::NONE), |ctx| {
            collapsed = app.handle_shortcuts(ctx);
        });
        assert!(!collapsed);
        assert!(app.search_query.is_empty());
        assert!(app.blur_search);
        assert!(!app.focus_search);

        app.blur_search = false;
        app.search_has_focus = false;
        let _ = ctx.run(key_input(egui::Key::Escape, egui::Modifiers::NONE), |ctx| {
            collapsed = app.handle_shortcuts(ctx);
        });
        assert!(collapsed);
        assert!(!app.is_expanded);
        assert!(!app.focus_search);
        assert!(!app.blur_search);
    }

    #[test]
    fn clamp_selection_falls_back_to_first_visible_entry() {
        let mut app = test_app(&["first", "second"]);
        let first_id = app.history.list()[0].id;
        let second_id = app.history.list()[1].id;
        app.selected = Some(first_id);
        app.search_query = "second".into();
        app.refresh_cache();
        app.clamp_selection();
        assert_eq!(app.selected, Some(second_id));
    }

    #[test]
    fn responsive_layouts_render_without_panicking_across_widths() {
        let long = "line1\nline2\nline3\nline4";
        let mut app = test_app(&["https://example.com", long]);
        app.refresh_cache();
        let ctx = egui::Context::default();

        for width in [120.0_f32, 200.0, 280.0, 340.0, 420.0, 500.0] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 600.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                app.header(ctx);
                app.footer(ctx);
                app.history_list(ctx);
            });
        }
    }

    #[test]
    fn entry_meta_caches_truncated_preview_once() {
        let big = "a".repeat(MAX_PREVIEW_CHARS + 25);
        let meta = EntryMeta::from_content(&big);
        assert!(meta.truncated);
        assert_eq!(meta.char_count, MAX_PREVIEW_CHARS + 25);
        assert_eq!(
            meta.expanded_preview.as_deref().unwrap().chars().count(),
            MAX_PREVIEW_CHARS
        );
    }

    #[test]
    fn parses_hex_color_swatches_and_applies_theme() {
        assert_eq!(
            parse_hex_color("#1e293b"),
            Some(Color32::from_rgb(0x1e, 0x29, 0x3b))
        );
        assert_eq!(
            parse_hex_color("#f0a"),
            Some(Color32::from_rgb(0xff, 0x00, 0xaa))
        );
        assert_eq!(parse_hex_color("not-a-color"), None);

        let ctx = egui::Context::default();
        apply_theme(&ctx);
        assert!(ctx.style().visuals.dark_mode);
    }

    #[test]
    fn reloads_history_when_external_writer_updates_file() {
        let dir = std::env::temp_dir().join(format!(
            "clipstash-gui-reload-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("history.json");
        ClipboardHistory::transact(&path, |history| {
            history.add_entry("initial".into());
            Ok(())
        })
        .unwrap();

        let mut app = test_app(&[]);
        app.history_path = path.clone();
        app.reload_history_if_changed();
        assert_eq!(app.history.list().len(), 1);
        assert_eq!(app.history.list()[0].content, "initial");
        let version_after_first = app.history_version;

        // Unchanged file is a no-op.
        app.reload_history_if_changed();
        assert_eq!(app.history_version, version_after_first);

        // External daemon/CLI write changes file size/mtime and triggers reload.
        ClipboardHistory::transact(&path, |history| {
            history.add_entry("from-daemon".into());
            Ok(())
        })
        .unwrap();
        app.reload_history_if_changed();
        assert_eq!(app.history.list().len(), 2);
        assert_eq!(app.history.list()[1].content, "from-daemon");
        assert!(app.history_version > version_after_first);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinned_entries_float_to_top_only_when_enabled() {
        let mut history = ClipboardHistory::new(10);
        history.add_entry("unpinned-old".into());
        history.add_entry("pinned-old".into());
        history.add_entry("unpinned-new".into());
        history.add_entry("pinned-new".into());
        let p_old = history.list()[1].id;
        let p_new = history.list()[3].id;
        history.toggle_pin(p_old);
        history.toggle_pin(p_new);

        let mut cache = ViewCache::default();

        // Normal mode: strictly sorted by timestamp (newest first).
        cache.refresh(history.list(), 0, "", false);
        let normal: Vec<&str> = cache
            .visible_indices
            .iter()
            .map(|&idx| history.list()[idx].content.as_str())
            .collect();
        assert_eq!(
            normal,
            vec!["pinned-new", "unpinned-new", "pinned-old", "unpinned-old"]
        );

        // On Top mode: pinned entries move to top in timestamp order.
        cache.refresh(history.list(), 0, "", true);
        let on_top: Vec<&str> = cache
            .visible_indices
            .iter()
            .map(|&idx| history.list()[idx].content.as_str())
            .collect();
        assert_eq!(
            on_top,
            vec!["pinned-new", "pinned-old", "unpinned-new", "unpinned-old"]
        );
    }
}
