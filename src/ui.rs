use crate::core::i18n::{is_de, tr};
use crate::core::{self, Env, Health, Level};
use crate::services::{CardAction, Meta, Service};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const ACCENT: Color32 = Color32::from_rgb(0xF2, 0xB8, 0x3B);
const ACCENT_TEXT: Color32 = Color32::from_rgb(0x1A, 0x14, 0x06);
const BG: Color32 = Color32::from_rgb(0x12, 0x13, 0x16);
const SIDEBAR: Color32 = Color32::from_rgb(0x0E, 0x0F, 0x11);
const CARD: Color32 = Color32::from_rgb(0x1A, 0x1C, 0x20);
const CARD_STROKE: Color32 = Color32::from_rgb(0x2A, 0x2D, 0x33);
const MUTED: Color32 = Color32::from_rgb(0x8B, 0x90, 0x99);

/// Icons from the bundled Phosphor font (assets/fonts, MIT).
pub mod icon {
    pub const HOUSE: &str = "\u{E2C2}";
    pub const GEAR: &str = "\u{E272}";
    pub const SYNC: &str = "\u{E094}";
    pub const UPLOAD: &str = "\u{E4C0}";
    pub const DOWNLOAD: &str = "\u{E20C}";
    pub const COPY: &str = "\u{E1CA}";
    pub const TRASH: &str = "\u{E4A6}";
    pub const SIGN_IN: &str = "\u{E428}";
    pub const SIGN_OUT: &str = "\u{E42A}";
    pub const EXTERNAL: &str = "\u{E5DE}";
    pub const LINK: &str = "\u{E2E2}";
    pub const UNLINK: &str = "\u{E2E4}";
    pub const FOLDER: &str = "\u{E256}";
    pub const FILE: &str = "\u{E23A}";
    pub const POWER: &str = "\u{E3DA}";
    pub const WARNING: &str = "\u{E4E2}";
    pub const CHECK: &str = "\u{E184}";
    pub const X: &str = "\u{E4F6}";
    pub const INFO: &str = "\u{E2CE}";
    pub const ARROW_RIGHT: &str = "\u{E06C}";
    pub const SPARKLE: &str = "\u{E6A2}";
}

/// Button text with a leading icon.
pub fn ib(icon: &str, text: &str) -> String {
    format!("{icon}  {text}")
}

/// The main action of a card, filled with the accent colour.
pub fn primary(ui: &mut egui::Ui, enabled: bool, icon: &str, text: &str) -> egui::Response {
    let fill = if enabled { ACCENT } else { ACCENT.gamma_multiply(0.35) };
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(ib(icon, text)).color(ACCENT_TEXT).strong()).fill(fill).stroke(Stroke::NONE),
    )
}

pub fn health_color(h: Health) -> Color32 {
    match h {
        Health::Ok => Color32::from_rgb(0x4C, 0xC3, 0x6B),
        Health::Busy => Color32::from_rgb(0x4A, 0x9E, 0xF5),
        Health::Attention => Color32::from_rgb(0xF2, 0xB8, 0x3B),
        Health::Error => Color32::from_rgb(0xE5, 0x4B, 0x4B),
        Health::Idle | Health::Off => Color32::from_gray(110),
    }
}

fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, CARD_STROKE))
        .corner_radius(12.0)
        .inner_margin(Margin::same(16))
}

/// A titled card.
pub fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    section_with(ui, title, |_| {}, add);
}

/// A titled card with small actions at the right of the title.
pub fn section_with(ui: &mut egui::Ui, title: &str, actions: impl FnOnce(&mut egui::Ui), add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(10.0);
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).strong().size(15.0).color(Color32::from_gray(235)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
        });
        ui.add_space(6.0);
        add(ui);
    });
}

/// A short muted note under a control.
pub fn hint(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).small().color(MUTED)).wrap());
}

/// Replaces a leading `$HOME` prefix with `~` (only on a path boundary).
pub fn shorten_home(path: &str) -> String {
    if let Some(home) = dirs::home_dir() {
        let h = home.to_string_lossy();
        let h = h.trim_end_matches('/');
        if !h.is_empty() && h != "/" {
            if path == h {
                return "~".to_string();
            }
            if let Some(rest) = path.strip_prefix(h).filter(|r| r.starts_with('/')) {
                return format!("~{rest}");
            }
        }
    }
    path.to_string()
}

/// A clickable filesystem path that shortens `$HOME` to `~` and opens in the file manager.
pub fn open_folder_link(ui: &mut egui::Ui, path: &Path) {
    let full = path.display().to_string();
    let short = shorten_home(&full);
    let r = ui.add(
        egui::Label::new(RichText::new(short).color(Color32::from_gray(225)).underline())
            .truncate()
            .sense(egui::Sense::click()),
    );
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if r.on_hover_text(format!(
        "{full}\n{}",
        tr("Click to open folder", "Klicken, um den Ordner zu öffnen")
    ))
    .clicked()
    {
        let _ = open::that(path);
    }
}

/// Value of a row in [`facts_rich`].
pub enum FactValue {
    Text(String, Option<String>),
    Path(PathBuf),
}

/// Name/value rows with optional clickable folder paths.
pub fn facts_rich(ui: &mut egui::Ui, id: &str, rows: &[(&str, FactValue)]) {
    egui::Grid::new(id).num_columns(2).spacing(egui::vec2(18.0, 6.0)).show(ui, |ui| {
        for (key, value) in rows {
            ui.label(RichText::new(*key).color(MUTED));
            match value {
                FactValue::Text(v, tip) => {
                    let label = egui::Label::new(v.as_str());
                    let r = ui.add(if v.contains('\n') { label.wrap() } else { label.truncate() });
                    match tip {
                        Some(t) if t != v => r.on_hover_text(t),
                        _ => r.on_hover_text(v.as_str()),
                    };
                }
                FactValue::Path(p) => open_folder_link(ui, p),
            }
            ui.end_row();
        }
    });
}

/// Unified callout banner for warnings, errors, and info notices.
pub fn callout(ui: &mut egui::Ui, h: Health, title: &str, body: &str, actions: impl FnOnce(&mut egui::Ui)) {
    let (fill, stroke, title_color, glyph) = match h {
        Health::Attention => (
            Color32::from_rgb(0x2A, 0x22, 0x0E),
            ACCENT.gamma_multiply(0.5),
            ACCENT,
            icon::WARNING,
        ),
        Health::Error => {
            let c = health_color(Health::Error);
            (Color32::from_rgb(0x2B, 0x15, 0x17), c.gamma_multiply(0.55), c, icon::X)
        }
        _ => {
            let c = health_color(Health::Busy);
            (
                Color32::from_rgb(0x16, 0x20, 0x2C),
                c.gamma_multiply(0.45),
                Color32::from_rgb(0x8C, 0xC4, 0xFF),
                icon::INFO,
            )
        }
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(10.0)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(ib(glyph, title)).strong().color(title_color));
            if !body.is_empty() {
                ui.add_space(2.0);
                ui.add(egui::Label::new(RichText::new(body).color(Color32::from_gray(225))).wrap());
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(actions);
        });
}

/// Compact per-flavor addon status chips (`(label, ok, detail)`).
pub fn flavor_badges(ui: &mut egui::Ui, items: &[(&str, bool, &str)]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
        for (label, ok, detail) in items {
            let c = if *ok { health_color(Health::Ok) } else { ACCENT };
            let glyph = if *ok { icon::CHECK } else { icon::WARNING };
            let text = if detail.is_empty() {
                format!("{glyph} {label}")
            } else {
                format!("{glyph} {label}: {detail}")
            };
            egui::Frame::new()
                .fill(c.gamma_multiply(0.14))
                .stroke(Stroke::new(1.0, c.gamma_multiply(0.45)))
                .corner_radius(6.0)
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).small().color(if *ok { Color32::from_gray(230) } else { ACCENT }));
                });
        }
    });
}

/// Link to a CurseForge addon: opens directly in the CurseForge desktop app when installed,
/// otherwise opens the CurseForge web page in the browser.
pub fn curseforge_link(ui: &mut egui::Ui, label: &str, addon_id: u64, web_url: &str) {
    let hover = if crate::core::has_curseforge_app() {
        crate::core::i18n::tr("Open in CurseForge app", "In der CurseForge-App öffnen")
    } else {
        web_url
    };
    if ui.link(ib(icon::EXTERNAL, label)).on_hover_text(hover).clicked() {
        crate::core::open_curseforge_addon(addon_id, web_url);
    }
}

/// Two-step inline confirmation button for destructive actions.
/// Returns `true` only when the user clicks the confirmation button.
pub fn confirm_button(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    enabled: bool,
    icon_glyph: &str,
    label: &str,
    confirm_label: &str,
    hover: Option<&str>,
) -> bool {
    let pid = ui.make_persistent_id(("confirm", id));
    let pending = ui.data(|d| d.get_temp::<bool>(pid).unwrap_or(false));
    if !enabled {
        if pending {
            ui.data_mut(|d| d.remove::<bool>(pid));
        }
        let mut r = ui.add_enabled(false, egui::Button::new(ib(icon_glyph, label)).small());
        if let Some(h) = hover {
            r = r.on_hover_text(h);
        }
        let _ = r;
        return false;
    }
    if pending {
        let mut confirmed = false;
        let err = health_color(Health::Error);
        if ui
            .add(
                egui::Button::new(RichText::new(ib(icon::WARNING, confirm_label)).color(Color32::WHITE).strong())
                    .fill(err.gamma_multiply(0.75))
                    .stroke(Stroke::new(1.0, err))
                    .small(),
            )
            .clicked()
        {
            ui.data_mut(|d| d.remove::<bool>(pid));
            confirmed = true;
        }
        if ui.small_button(tr("Cancel", "Abbrechen")).clicked() {
            ui.data_mut(|d| d.remove::<bool>(pid));
        }
        confirmed
    } else {
        let mut r = ui.add(egui::Button::new(ib(icon_glyph, label)).small());
        if let Some(h) = hover {
            r = r.on_hover_text(h);
        }
        if r.clicked() {
            ui.data_mut(|d| d.insert_temp(pid, true));
        }
        false
    }
}

/// Column definition for [`full_width_table`].
pub struct TableCol {
    pub label: &'static str,
    /// Relative width weight (converted to fraction of available row width).
    pub weight: f32,
    pub right_align: bool,
}

/// Renders a header row and full-width zebra-striped rows across `ui.available_width()`.
pub fn full_width_table<T>(
    ui: &mut egui::Ui,
    cols: &[TableCol],
    rows: &[T],
    mut draw_cell: impl FnMut(&mut egui::Ui, usize, &T),
) {
    let total_w: f32 = cols.iter().map(|c| c.weight).sum();
    let pad_x = 8.0;
    let gap = 10.0;
    let row_layout = |ui: &mut egui::Ui, cell: &mut dyn FnMut(&mut egui::Ui, usize)| {
        let inner_w = (ui.available_width() - gap * (cols.len().saturating_sub(1) as f32)).max(120.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (ci, col) in cols.iter().enumerate() {
                let cw = inner_w * (col.weight / total_w);
                let align = if col.right_align { egui::Align::Max } else { egui::Align::Min };
                ui.allocate_ui_with_layout(egui::vec2(cw, 20.0), egui::Layout::left_to_right(align), |ui| {
                    ui.set_width(cw);
                    if col.right_align {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            cell(ui, ci);
                        });
                    } else {
                        cell(ui, ci);
                    }
                });
            }
        });
    };

    // Header
    egui::Frame::new().inner_margin(Margin::symmetric(pad_x as i8, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        row_layout(ui, &mut |ui, ci| {
            ui.label(RichText::new(cols[ci].label).small().strong().color(MUTED));
        });
    });
    let sep = ui.available_rect_before_wrap();
    ui.painter().line_segment(
        [egui::pos2(sep.left(), sep.top()), egui::pos2(sep.right(), sep.top())],
        Stroke::new(1.0, CARD_STROKE),
    );
    ui.add_space(2.0);

    // Rows
    for (ri, item) in rows.iter().enumerate() {
        let fill = if ri % 2 == 1 { Color32::from_rgb(0x20, 0x23, 0x29) } else { Color32::TRANSPARENT };
        egui::Frame::new().fill(fill).corner_radius(6.0).inner_margin(Margin::symmetric(pad_x as i8, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            row_layout(ui, &mut |ui, ci| draw_cell(ui, ci, item));
        });
    }
}

/// Versions, paths, logs and links: a closed "Details" card, so the page stays calm.
pub fn details(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(10.0);
    card_frame().inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::CollapsingHeader::new(RichText::new(tr("Details", "Details")).strong().color(Color32::from_gray(200)))
            .id_salt(id)
            .default_open(false)
            .show(ui, add);
    });
}

/// A row of connected buttons; returns true when the selection changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    egui::Frame::new()
        .fill(Color32::from_rgb(0x14, 0x15, 0x18))
        .stroke(Stroke::new(1.0, CARD_STROKE))
        .corner_radius(9.0)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (v, label) in options {
                    let on = *value == *v;
                    let text = RichText::new(*label).color(if on { ACCENT_TEXT } else { Color32::from_gray(210) });
                    let b = egui::Button::new(if on { text.strong() } else { text })
                        .fill(if on { ACCENT } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE)
                        .corner_radius(7.0);
                    if ui.add(b).clicked() && !on {
                        *value = *v;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Low-CPU spinner (~12.5 FPS instead of egui::Spinner's 60 FPS continuous redraws).
fn busy_spinner(ui: &mut egui::Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let t = ui.input(|i| i.time);
    let angle = (t * std::f64::consts::TAU * 1.25) as f32;
    let r = (size * 0.42).max(2.0);
    let c = rect.center();
    let segs = 16usize;
    let arc = std::f32::consts::TAU * 0.72;
    let mut prev = egui::pos2(c.x + angle.cos() * r, c.y + angle.sin() * r);
    for i in 1..=segs {
        let a = angle + arc * (i as f32 / segs as f32);
        let next = egui::pos2(c.x + a.cos() * r, c.y + a.sin() * r);
        ui.painter().line_segment([prev, next], Stroke::new((size * 0.14).max(1.5), color));
        prev = next;
    }
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
}

/// A rounded status label with a coloured dot.
fn pill(ui: &mut egui::Ui, h: Health, text: &str, busy: bool) {
    let c = health_color(h);
    egui::Frame::new()
        .fill(c.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0, c.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if busy {
                    busy_spinner(ui, 12.0, c);
                } else {
                    dot(ui, c);
                }
                ui.add(egui::Label::new(RichText::new(text).color(Color32::from_gray(225))).truncate()).on_hover_text(text);
            });
        });
}

fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Overview,
    Service(usize),
    WhatsNew,
    Settings,
}

/// What the Settings page shows about the disk; looked up in the background because
/// it reads game executables.
#[derive(Default)]
struct DiskInfo {
    at: i64,
    root: Option<PathBuf>,
    found: Vec<PathBuf>,
    games: Vec<(String, String, String)>, // (name, version, path)
}

pub struct App {
    env: Arc<Env>,
    services: Vec<Arc<dyn Service>>,
    updates: Arc<crate::update::Updates>,
    page: Page,
    icons: HashMap<&'static str, egui::TextureHandle>,
    pub show_window: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    root_text: String,
    root_error: Option<String>,
    picking_folder: Arc<AtomicBool>,
    picked_folder: Arc<Mutex<Option<PathBuf>>>,
    wayland: bool,
    disk: Arc<Mutex<DiskInfo>>,
    disk_loading: Arc<AtomicBool>,
    /// Narrow window: the sidebar shows icons only.
    compact: bool,
    /// A tray host answered: closing can hide the window into it.
    tray: bool,
    /// True while hidden/minimized into the tray so idle timers pause.
    window_hidden: bool,
    /// Activity log filter per service: true = warnings & errors only.
    log_issues_only: HashMap<&'static str, bool>,
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "phosphor".into(),
        Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/Phosphor.ttf")).tweak(egui::FontTweak {
            y_offset_factor: 0.08,
            ..Default::default()
        })),
    );
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        fonts.families.entry(fam).or_default().push("phosphor".into());
    }
    ctx.set_fonts(fonts);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.extreme_bg_color = Color32::from_rgb(0x0C, 0x0D, 0x0F);
    v.faint_bg_color = Color32::from_rgb(0x20, 0x22, 0x27);
    v.hyperlink_color = ACCENT;
    v.selection.bg_fill = Color32::from_rgb(0x6E, 0x50, 0x12);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.window_corner_radius = CornerRadius::same(12);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, CARD_STROKE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_gray(200));
    for (state, fill, stroke) in [
        (&mut w.inactive, Color32::from_rgb(0x26, 0x29, 0x2F), Color32::from_rgb(0x33, 0x37, 0x3E)),
        (&mut w.hovered, Color32::from_rgb(0x30, 0x34, 0x3C), Color32::from_rgb(0x4A, 0x4F, 0x58)),
        (&mut w.active, Color32::from_rgb(0x3A, 0x3F, 0x48), ACCENT.gamma_multiply(0.7)),
        (&mut w.open, Color32::from_rgb(0x30, 0x34, 0x3C), Color32::from_rgb(0x4A, 0x4F, 0x58)),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, stroke);
        state.corner_radius = CornerRadius::same(8);
        state.expansion = 0.0;
    }
    w.inactive.fg_stroke = Stroke::new(1.0, Color32::from_gray(220));
    w.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    w.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        use egui::{FontFamily::*, FontId, TextStyle};
        s.text_styles = [
            (TextStyle::Heading, FontId::new(24.0, Proportional)),
            (TextStyle::Body, FontId::new(14.0, Proportional)),
            (TextStyle::Button, FontId::new(14.0, Proportional)),
            (TextStyle::Small, FontId::new(11.5, Proportional)),
            (TextStyle::Monospace, FontId::new(12.5, Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 7.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.interact_size.y = 28.0;
        s.spacing.scroll.bar_width = 8.0;
        s.visuals.weak_text_color = Some(MUTED);
    });
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        env: Arc<Env>,
        services: Vec<Arc<dyn Service>>,
        updates: Arc<crate::update::Updates>,
        show_window: Arc<AtomicBool>,
        quit: Arc<AtomicBool>,
        wayland: bool,
        tray: bool,
    ) -> Self {
        *env.ctx.lock().unwrap() = Some(cc.egui_ctx.clone());
        for s in &services {
            *s.common().repaint.lock().unwrap() = Some(cc.egui_ctx.clone());
        }
        setup_style(&cc.egui_ctx);
        let mut icons = HashMap::new();
        for s in &services {
            let m = s.meta();
            if let Some(t) = load_texture(&cc.egui_ctx, m.id, m.icon) {
                icons.insert(m.id, t);
            }
        }
        if let Some(t) = load_texture(&cc.egui_ctx, "app", crate::APP_ICON) {
            icons.insert("app", t);
        }
        let root_text = env.wow_root().map(|p| p.display().to_string()).unwrap_or_default();
        let first = !env.config.read().unwrap().first_run_done;
        Self {
            env,
            services,
            updates,
            page: if first { Page::Settings } else { Page::Overview },
            icons,
            show_window,
            quit,
            root_text,
            root_error: None,
            picking_folder: Arc::new(AtomicBool::new(false)),
            picked_folder: Arc::new(Mutex::new(None)),
            wayland,
            disk: Default::default(),
            disk_loading: Default::default(),
            compact: false,
            tray,
            window_hidden: false,
            log_issues_only: HashMap::new(),
        }
    }

    fn upstream_newer(&self, s: &dyn Service) -> Option<String> {
        if s.meta().runs_official {
            return None; // the official app is kept current, nothing can drift
        }
        let up = s.common().upstream.lock().unwrap();
        let latest = up.latest.clone()?;
        core::version_cmp(&latest, s.meta().ported_version).is_gt().then_some(latest)
    }

    fn mark_whats_new_seen(&self) {
        self.env.config.write().unwrap().last_seen_changelog = Some(env!("CARGO_PKG_VERSION").to_string());
        self.env.save();
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let compact = self.compact;
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space(if compact { 4.0 } else { 6.0 });
            if let Some(t) = self.icons.get("app") {
                ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(32.0, 32.0)).corner_radius(8.0))
                    .on_hover_text(core::APP_NAME);
            }
            if !compact {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(core::APP_NAME).strong().size(17.0).color(Color32::WHITE));
                    ui.label(RichText::new(tr("WoW uploaders for Linux", "WoW-Uploader für Linux")).small().color(MUTED));
                });
            }
        });
        ui.add_space(18.0);
        let nav = |ui: &mut egui::Ui, selected: bool, tip: &str, add: &mut dyn FnMut(&mut egui::Ui)| -> bool {
            // Own id: the frame below takes the next auto id itself.
            let id = ui.scope_id().with(("nav", tip));
            let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
            let fill = if selected {
                Color32::from_rgb(0x22, 0x24, 0x29)
            } else if hovered {
                Color32::from_rgb(0x1A, 0x1B, 0x1F)
            } else {
                Color32::TRANSPARENT
            };
            let r = egui::Frame::new().fill(fill).corner_radius(8.0).inner_margin(Margin::symmetric(10, 7)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| add(ui));
            });
            if selected {
                let rect = r.response.rect;
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(egui::pos2(rect.left(), rect.top() + 7.0), egui::vec2(3.0, rect.height() - 14.0)),
                    2.0,
                    ACCENT,
                );
            }
            let mut resp = ui.interact(r.response.rect, id, egui::Sense::click());
            if compact {
                resp = resp.on_hover_text(tip);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            resp.clicked()
        };
        let nav_icon = |ui: &mut egui::Ui, icon: &str, selected: bool| {
            ui.add_sized(
                egui::vec2(22.0, 22.0),
                egui::Label::new(RichText::new(icon).size(17.0).color(if selected { ACCENT } else { MUTED })),
            );
        };
        let overview = self.page == Page::Overview;
        let overview_label = tr("Overview", "Übersicht");
        if nav(ui, overview, overview_label, &mut |ui| {
            nav_icon(ui, icon::HOUSE, overview);
            if !compact {
                ui.label(overview_label);
            }
        }) {
            self.page = Page::Overview;
        }
        ui.add_space(10.0);
        if compact {
            ui.separator();
        } else {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(tr("SERVICES", "DIENSTE")).small().strong().color(MUTED));
            });
        }
        ui.add_space(2.0);
        for (i, s) in self.services.clone().iter().enumerate() {
            let m = s.meta();
            let (h, _) = s.common().health();
            let newer = self.upstream_newer(s.as_ref());
            let icon = self.icons.get(m.id).cloned();
            let enabled = s.enabled();
            if nav(ui, self.page == Page::Service(i), m.name, &mut |ui| {
                if let Some(t) = &icon {
                    let img = egui::Image::new(t).fit_to_exact_size(egui::vec2(22.0, 22.0)).corner_radius(5.0);
                    ui.add(if enabled { img } else { img.tint(Color32::from_gray(120)) });
                }
                if compact {
                    // The health dot sits on the icon's corner.
                    let r = ui.min_rect();
                    let c = egui::pos2(r.left() + 22.0, r.top() + 2.0);
                    ui.painter().circle_filled(c, 4.5, SIDEBAR);
                    ui.painter().circle_filled(c, 3.5, health_color(if enabled { h } else { Health::Off }));
                    return;
                }
                ui.label(if enabled { RichText::new(m.name) } else { RichText::new(m.name).color(MUTED) });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    dot(ui, health_color(if enabled { h } else { Health::Off }));
                    if newer.is_some() {
                        ui.label(RichText::new(icon::WARNING).color(ACCENT)).on_hover_text(tr(
                            "The Windows app has a newer version",
                            "Die Windows-App hat eine neuere Version",
                        ));
                    }
                });
            }) {
                self.page = Page::Service(i);
            }
        }
        let has_unread = {
            let cfg = self.env.config.read().unwrap();
            crate::whats_new::has_unread(cfg.first_run_done, cfg.last_seen_changelog.as_deref())
        };
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(if compact { 4.0 } else { 10.0 });
                ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).small().color(MUTED));
                if let Some(r) = self.updates.newer() {
                    let tip = if is_de() {
                        format!("Hearthlink {} ist verfügbar", r.version)
                    } else {
                        format!("Hearthlink {} is available", r.version)
                    };
                    if ui
                        .add(egui::Label::new(RichText::new(icon::DOWNLOAD).color(ACCENT)).sense(egui::Sense::click()))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        self.page = Page::Overview;
                    }
                }
            });
            let settings = self.page == Page::Settings;
            let settings_label = tr("Settings", "Einstellungen");
            if nav(ui, settings, settings_label, &mut |ui| {
                nav_icon(ui, icon::GEAR, settings);
                if !compact {
                    ui.label(settings_label);
                }
            }) {
                self.page = Page::Settings;
            }
            let whats_new = self.page == Page::WhatsNew;
            let wn_label = tr("What's new", "Was ist neu");
            if nav(ui, whats_new, wn_label, &mut |ui| {
                nav_icon(ui, icon::SPARKLE, whats_new || has_unread);
                if compact {
                    if has_unread {
                        let r = ui.min_rect();
                        let c = egui::pos2(r.left() + 21.0, r.top() + 2.0);
                        ui.painter().circle_filled(c, 4.5, SIDEBAR);
                        ui.painter().circle_filled(c, 3.5, ACCENT);
                    }
                    return;
                }
                ui.label(wn_label);
                if has_unread {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        egui::Frame::new()
                            .fill(ACCENT)
                            .corner_radius(CornerRadius::same(255))
                            .inner_margin(Margin::symmetric(6, 1))
                            .show(ui, |ui| {
                                ui.label(RichText::new(tr("NEW", "NEU")).size(10.0).strong().color(ACCENT_TEXT));
                            });
                    });
                }
            }) {
                self.page = Page::WhatsNew;
                self.mark_whats_new_seen();
            }
        });
    }

    fn page_header(&self, ui: &mut egui::Ui, title: &str, subtitle: &str) {
        ui.label(RichText::new(title).heading().strong().color(Color32::WHITE));
        if !subtitle.is_empty() {
            ui.label(RichText::new(subtitle).color(MUTED));
        }
    }

    fn overview_grid(&mut self, ui: &mut egui::Ui, items: &[(usize, Arc<dyn Service>)]) {
        let width = ui.available_width();
        let cols = if width > 680.0 { 2 } else { 1 };
        let gap = 12.0;
        let card_w = (width - gap * (cols as f32 - 1.0)) / cols as f32;
        for row in items.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (i, s) in row {
                    let i = *i;
                    let m = s.meta();
                    let (h, text) = s.common().health();
                    let enabled = s.enabled();
                    let busy = s.common().is_busy();
                    let top_id = ui.scope_id().with(("card-top", m.id));
                    let tail_id = ui.scope_id().with(("card-tail", m.id));
                    let card_hovered = ui.ctx().read_response(top_id).is_some_and(|r| r.hovered())
                        || ui.ctx().read_response(tail_id).is_some_and(|r| r.hovered());
                    let frame = egui::Frame::new()
                        .fill(if card_hovered { Color32::from_rgb(0x20, 0x23, 0x28) } else { CARD })
                        .stroke(Stroke::new(1.0, if card_hovered { Color32::from_rgb(0x3B, 0x40, 0x49) } else { CARD_STROKE }))
                        .corner_radius(12.0)
                        .inner_margin(Margin::same(16));
                    ui.allocate_ui_with_layout(egui::vec2(card_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        frame.show(ui, |ui| {
                            ui.set_width(card_w - 34.0);
                            let top_inner = ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    if let Some(t) = self.icons.get(m.id) {
                                        let img = egui::Image::new(t).fit_to_exact_size(egui::vec2(36.0, 36.0)).corner_radius(9.0);
                                        ui.add(if enabled { img } else { img.tint(Color32::from_gray(110)) });
                                    }
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        let name = RichText::new(m.name).strong().size(15.5);
                                        ui.label(if enabled { name.color(Color32::WHITE) } else { name.color(MUTED) });
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            if busy && enabled {
                                                busy_spinner(ui, 11.0, health_color(Health::Busy));
                                            } else {
                                                dot(ui, health_color(if enabled { h } else { Health::Off }));
                                            }
                                            let status = if enabled { text.clone() } else { tr("Turned off", "Ausgeschaltet").into() };
                                            ui.add(egui::Label::new(RichText::new(&status).color(Color32::from_gray(200))).truncate()).on_hover_text(&status);
                                        });
                                    });
                                });
                                if enabled && self.upstream_newer(s.as_ref()).is_some() {
                                    ui.add_space(2.0);
                                    let msg = if is_de() {
                                        format!("Eine neuere Version von {} ist verfügbar", m.upstream_app)
                                    } else {
                                        format!("A newer {} is out", m.upstream_app)
                                    };
                                    hint(ui, &ib(icon::WARNING, &msg));
                                }
                            });
                            let top_resp = ui.interact(top_inner.response.rect, top_id, egui::Sense::click());
                            if top_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if top_resp.clicked() {
                                self.page = Page::Service(i);
                            }
                            ui.add_space(10.0);
                            let mut action_end_x = ui.min_rect().left();
                            let bottom = ui.horizontal(|ui| {
                                if enabled {
                                    match s.card_action() {
                                        CardAction::Run(ic, label) => {
                                            let mut btn = egui::Button::new(ib(ic, label));
                                            if s.has_pending() && !busy {
                                                btn = btn.stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.65)));
                                            }
                                            let r = ui.add_enabled(!busy, btn);
                                            action_end_x = r.rect.right();
                                            if r.clicked() {
                                                s.upload_now();
                                            }
                                        }
                                        CardAction::Open(ic, label) => {
                                            let r = ui.add(
                                                egui::Button::new(RichText::new(ib(ic, label)).color(ACCENT))
                                                    .stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.55))),
                                            );
                                            action_end_x = r.rect.right();
                                            if r.clicked() {
                                                self.page = Page::Service(i);
                                            }
                                        }
                                    }
                                } else {
                                    let r = ui.button(ib(icon::POWER, tr("Turn on", "Einschalten")));
                                    action_end_x = r.rect.right();
                                    if r.clicked() {
                                        s.set_enabled(true);
                                    }
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(RichText::new(icon::ARROW_RIGHT).size(15.0).color(if card_hovered { Color32::WHITE } else { MUTED }));
                                });
                            });
                            let tail_rect = egui::Rect::from_min_max(
                                egui::pos2(action_end_x + 4.0, bottom.response.rect.top()),
                                bottom.response.rect.max,
                            );
                            if tail_rect.width() > 4.0 {
                                let tail_resp = ui.interact(tail_rect, tail_id, egui::Sense::click()).on_hover_text(tr("Open", "Öffnen"));
                                if tail_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if tail_resp.clicked() {
                                    self.page = Page::Service(i);
                                }
                            }
                        });
                    });
                }
            });
            ui.add_space(gap - 7.0);
        }
    }

    fn overview(&mut self, ui: &mut egui::Ui) {
        let on: Vec<_> = self.services.iter().filter(|s| s.enabled()).cloned().collect();
        let trouble = on.iter().filter(|s| matches!(s.common().health().0, Health::Error | Health::Attention)).count();
        let total = self.services.len();
        let subtitle = if is_de() {
            match (on.len(), trouble) {
                (0, _) => "Noch kein Dienst aktiviert. Schalte die Dienste ein, die du nutzt.".to_string(),
                (n, 0) => format!("{n} von {total} Diensten aktiv · alles gut"),
                (n, 1) => format!("{n} von {total} Diensten aktiv · 1 braucht Beachtung"),
                (n, t) => format!("{n} von {total} Diensten aktiv · {t} brauchen Beachtung"),
            }
        } else {
            match (on.len(), trouble) {
                (0, _) => "No service is on yet. Turn on the ones you use.".to_string(),
                (n, 0) => format!("{n} of {total} services on · all good"),
                (n, 1) => format!("{n} of {total} services on · 1 needs a look"),
                (n, t) => format!("{n} of {total} services on · {t} need a look"),
            }
        };
        let can_upload_all = self.services.iter().any(|s| s.enabled() && s.in_upload_all() && !s.common().is_busy());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                self.page_header(ui, tr("Overview", "Übersicht"), &subtitle);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !on.is_empty()
                    && ui
                        .add_enabled(can_upload_all, egui::Button::new(ib(icon::SYNC, tr("Sync all", "Alle synchronisieren"))))
                        .on_hover_text(tr(
                            "Run upload/sync for all enabled services",
                            "Upload/Sync für alle aktiven Dienste starten",
                        ))
                        .clicked()
                {
                    for s in self.services.iter().filter(|s| s.enabled() && s.in_upload_all() && !s.common().is_busy()) {
                        s.upload_now();
                    }
                }
            });
        });
        self.update_banner(ui);
        if wow_running_cached() {
            ui.add_space(6.0);
            hint(
                ui,
                &ib(
                    icon::INFO,
                    tr(
                        "WoW is running. Uploads that need the game closed wait until you quit.",
                        "WoW läuft gerade. Uploads, die das geschlossene Spiel brauchen, warten bis du beendest.",
                    ),
                ),
            );
        }
        ui.add_space(10.0);
        let active: Vec<(usize, Arc<dyn Service>)> = self
            .services
            .iter()
            .enumerate()
            .filter(|(_, s)| s.enabled())
            .map(|(i, s)| (i, s.clone()))
            .collect();
        let off: Vec<(usize, Arc<dyn Service>)> = self
            .services
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.enabled())
            .map(|(i, s)| (i, s.clone()))
            .collect();
        if !active.is_empty() {
            self.overview_grid(ui, &active);
        }
        if !off.is_empty() {
            if !active.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new(tr("TURNED OFF", "AUSGESCHALTET")).small().strong().color(MUTED));
                ui.add_space(6.0);
            }
            self.overview_grid(ui, &off);
        }
    }

    fn whats_new(&mut self, ui: &mut egui::Ui) {
        self.page_header(
            ui,
            tr("What's new", "Was ist neu"),
            tr(
                "Highlights of what changed for you in Hearthlink.",
                "Die wichtigsten Neuerungen und Verbesserungen in Hearthlink.",
            ),
        );
        if let Some((latest, earlier)) = crate::whats_new::RELEASES.split_first() {
            section_with(
                ui,
                &format!("v{}", latest.version),
                |ui| {
                    egui::Frame::new()
                        .fill(ACCENT.gamma_multiply(0.16))
                        .stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.45)))
                        .corner_radius(CornerRadius::same(255))
                        .inner_margin(Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ui.label(RichText::new(latest.date).small().color(ACCENT));
                        });
                },
                |ui| {
                    ui.label(RichText::new(latest.summary()).color(Color32::from_gray(230)));
                    ui.add_space(6.0);
                    for item in latest.items() {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(RichText::new("•").strong().color(ACCENT));
                            ui.add(egui::Label::new(RichText::new(*item).color(Color32::from_gray(215))).wrap());
                        });
                        ui.add_space(2.0);
                    }
                },
            );
            if !earlier.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new(tr("EARLIER VERSIONS", "FRÜHERE VERSIONEN")).small().strong().color(MUTED));
                for entry in earlier {
                    ui.add_space(8.0);
                    card_frame().inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let header = format!("v{}  ·  {}  ·  {}", entry.version, entry.date, entry.summary());
                        egui::CollapsingHeader::new(RichText::new(header).strong().color(Color32::from_gray(210)))
                            .id_salt(("wn", entry.version))
                            .default_open(false)
                            .show(ui, |ui| {
                                ui.add_space(4.0);
                                for item in entry.items() {
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.label(RichText::new("•").color(MUTED));
                                        ui.add(egui::Label::new(RichText::new(*item).color(Color32::from_gray(205))).wrap());
                                    });
                                }
                            });
                    });
                }
            }
        }
        ui.add_space(14.0);
        ui.horizontal_wrapped(|ui| {
            ui.hyperlink_to(
                ib(icon::EXTERNAL, tr("Full changelog on GitHub", "Vollständiges Changelog auf GitHub")),
                format!("https://github.com/{}/blob/main/CHANGELOG.md", core::REPO),
            );
            ui.hyperlink_to(
                ib(icon::EXTERNAL, tr("All releases", "Alle Releases")),
                format!("https://github.com/{}/releases", core::REPO),
            );
        });
    }

    fn service_page(&mut self, ui: &mut egui::Ui, i: usize) {
        let s = self.services[i].clone();
        let m: &Meta = s.meta();
        ui.horizontal(|ui| {
            if let Some(t) = self.icons.get(m.id) {
                ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(48.0, 48.0)).corner_radius(12.0));
            }
            ui.add_space(4.0);
            ui.label(RichText::new(m.name).heading().strong().color(Color32::WHITE));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut on = s.enabled();
                if toggle(ui, &mut on).changed() {
                    s.set_enabled(on);
                }
                ui.label(RichText::new(if on { tr("On", "An") } else { tr("Off", "Aus") }).color(MUTED));
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(m.tagline()).color(MUTED));
            ui.hyperlink_to(ib(icon::EXTERNAL, tr("Website", "Website")), m.website);
        });
        let (h, text) = s.common().health();
        let busy = s.common().is_busy();
        ui.add_space(8.0);
        pill(ui, if s.enabled() { h } else { Health::Off }, &text, busy);
        if !s.enabled() {
            ui.add_space(10.0);
            ui.label(RichText::new(tr(
                "Turned off. Use the switch at the top right to turn it on.",
                "Ausgeschaltet. Schalte den Dienst oben rechts wieder ein.",
            )).color(MUTED));
            return;
        }
        if h == Health::Error && !busy {
            let err_msg = s
                .common()
                .last_error()
                .unwrap_or_else(|| text.replace(" (see Activity)", ""));
            ui.add_space(8.0);
            callout(ui, Health::Error, tr("Something went wrong", "Etwas ist schiefgelaufen"), &err_msg, |ui| {
                if ui.small_button(ib(icon::SYNC, tr("Retry", "Erneut versuchen"))).clicked() {
                    if s.in_upload_all() {
                        s.upload_now();
                    } else {
                        s.common().wake();
                    }
                }
            });
        }
        if let Some(reload_msg) = s.common().reload_hint() {
            ui.add_space(8.0);
            callout(ui, Health::Idle, tr("In-game reload needed", "Reload im Spiel nötig"), &reload_msg, |ui| {
                if ui.small_button(ib(icon::CHECK, tr("Got it", "Verstanden"))).clicked() {
                    s.common().clear_reload_hint();
                }
            });
        }
        self.upstream_notice(ui, s.as_ref());
        s.ui(ui);
        let common = s.common().clone();
        let log_snapshot = common.log.lock().unwrap().clone();
        let issue_count = log_snapshot.iter().filter(|l| matches!(l.level, Level::Warn | Level::Error)).count();
        let issues_only = *self.log_issues_only.get(m.id).unwrap_or(&false);
        let mut next_issues_only = issues_only;
        section_with(
            ui,
            tr("Activity", "Aktivität"),
            |ui| {
                if ui.small_button(icon::TRASH).on_hover_text(tr("Clear the list", "Liste leeren")).clicked() {
                    common.log.lock().unwrap().clear();
                }
                if ui.small_button(icon::COPY).on_hover_text(tr("Copy the activity log", "Aktivitätsverlauf kopieren")).clicked() {
                    let text = common
                        .log
                        .lock()
                        .unwrap()
                        .iter()
                        .rev()
                        .map(|l| format!("{} [{:?}] {}", log_time(l.at), l.level, l.text))
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui.ctx().copy_text(format!("{} {}\n{text}\n", m.name, env!("CARGO_PKG_VERSION")));
                    common.info(tr("Activity log copied to the clipboard.", "Aktivitätsverlauf in die Zwischenablage kopiert."));
                }
                let filter_word = tr("Issues", "Probleme");
                let filter_label = if issue_count > 0 {
                    format!("{}  {filter_word} ({issue_count})", icon::WARNING)
                } else {
                    filter_word.to_string()
                };
                let mut fb = egui::Button::new(if issues_only {
                    RichText::new(filter_label).color(ACCENT_TEXT).strong()
                } else if issue_count > 0 {
                    RichText::new(filter_label).color(ACCENT)
                } else {
                    RichText::new(filter_label).color(MUTED)
                })
                .small();
                if issues_only {
                    fb = fb.fill(ACCENT).stroke(Stroke::NONE);
                }
                if ui.add(fb).on_hover_text(tr("Show warnings and errors only", "Nur Warnungen und Fehler anzeigen")).clicked() {
                    next_issues_only = !issues_only;
                }
            },
            |ui| {
                let shown: Vec<_> = log_snapshot
                    .iter()
                    .filter(|l| !issues_only || matches!(l.level, Level::Warn | Level::Error))
                    .take(200)
                    .collect();
                if shown.is_empty() {
                    let empty_msg = if issues_only {
                        tr("No warnings or errors.", "Keine Warnungen oder Fehler.")
                    } else {
                        tr("Nothing yet.", "Noch nichts passiert.")
                    };
                    ui.label(RichText::new(empty_msg).color(MUTED));
                }
                egui::ScrollArea::vertical().max_height(220.0).id_salt(m.id).auto_shrink([false, true]).show(ui, |ui| {
                    use egui::text::{LayoutJob, TextFormat};
                    for l in shown {
                        let (glyph, color) = match l.level {
                            Level::Info => (icon::INFO, MUTED),
                            Level::Good => (icon::CHECK, health_color(Health::Ok)),
                            Level::Warn => (icon::WARNING, health_color(Health::Attention)),
                            Level::Error => (icon::X, health_color(Health::Error)),
                        };
                        let text_color = if l.level == Level::Info { Color32::from_gray(215) } else { color };
                        // One wrapped text per line, so narrow windows wrap instead of cutting off.
                        let mut job = LayoutJob::default();
                        job.wrap.max_width = ui.available_width();
                        let fmt = |font: egui::FontId, color| TextFormat { font_id: font, color, ..Default::default() };
                        job.append(&core::fmt_time(l.at), 0.0, fmt(egui::FontId::monospace(12.5), MUTED));
                        job.append(glyph, 8.0, fmt(egui::FontId::proportional(14.0), color));
                        job.append(&l.text, 8.0, fmt(egui::FontId::proportional(14.0), text_color));
                        ui.add(egui::Label::new(job).wrap().selectable(true));
                    }
                });
            },
        );
        if next_issues_only != issues_only {
            self.log_issues_only.insert(m.id, next_issues_only);
        }
    }

    /// On the overview: only when there is something to do about Hearthlink itself.
    fn update_banner(&self, ui: &mut egui::Ui) {
        use crate::update::Status;
        let status = self.updates.status.lock().unwrap().clone();
        let newer = self.updates.newer();
        if newer.is_none() && matches!(status, Status::Idle | Status::Checking) {
            return;
        }
        self.updates_ui(ui);
    }

    fn updates_ui(&self, ui: &mut egui::Ui) {
        use crate::update::Status;
        let status = self.updates.status.lock().unwrap().clone();
        let busy = self.updates.is_busy();
        let pending = matches!(status, Status::Ready(_) | Status::InstallerOpened(_));
        let newer = self.updates.newer();
        section(ui, tr("Hearthlink updates", "Hearthlink-Updates"), |ui| {
            if let Some(release) = &newer {
                let title = if is_de() {
                    format!("Hearthlink {} ist verfügbar", release.version)
                } else {
                    format!("Hearthlink {} is available", release.version)
                };
                ui.label(RichText::new(title).strong().color(ACCENT));
                hint(ui, crate::update::how_to_update());
                if !release.notes.trim().is_empty() {
                    ui.collapsing(tr("What's new", "Was ist neu"), |ui| { ui.label(release.notes.trim()); });
                }
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, !busy && !pending, icon::DOWNLOAD, tr("Install update", "Update installieren")).clicked() {
                        self.updates.install_now(self.env.clone());
                    }
                    ui.hyperlink_to(ib(icon::EXTERNAL, tr("Release page", "Release-Seite")), release.url());
                });
            }
            match &status {
                Status::Checking => { ui.horizontal(|ui| { busy_spinner(ui, 14.0, health_color(Health::Busy)); ui.label(tr("Checking for updates…", "Suche nach Updates…")); }); }
                Status::Working(message) => { ui.horizontal_wrapped(|ui| { busy_spinner(ui, 14.0, health_color(Health::Busy)); ui.label(message); }); }
                Status::Error(message) => { ui.colored_label(health_color(Health::Error), message); }
                Status::InstallerOpened(message) => { ui.label(message); }
                Status::Ready(restart) => {
                    ui.colored_label(
                        health_color(Health::Ok),
                        tr("Update installed. Restart Hearthlink to use it.", "Update installiert. Starte Hearthlink neu, um es zu nutzen."),
                    );
                    if let Some(backup) = &restart.backup {
                        hint(
                            ui,
                            &if is_de() {
                                format!("Vorherige Version gesichert unter {}", backup.display())
                            } else {
                                format!("Previous version kept at {}", backup.display())
                            },
                        );
                    }
                    let uploading = self.services.iter().any(|s| s.common().is_busy());
                    if primary(ui, !uploading, icon::SYNC, tr("Restart Hearthlink", "Hearthlink neu starten"))
                        .on_hover_text(tr("Waits until running uploads finish", "Wartet, bis laufende Uploads abgeschlossen sind"))
                        .clicked()
                    {
                        match self.updates.restart() {
                            Ok(()) => { self.quit.store(true, Ordering::SeqCst); ui.ctx().request_repaint(); }
                            Err(e) => { *self.updates.status.lock().unwrap() = Status::Error(e.to_string()); }
                        }
                    }
                }
                Status::Idle => {}
            }
            if newer.is_none() {
                ui.horizontal_wrapped(|ui| {
                    let checked = *self.updates.checked_at.lock().unwrap();
                    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                    if checked > 0 {
                        let status_text = if is_de() {
                            format!("· aktuell, geprüft {}", core::ago(checked))
                        } else {
                            format!("· up to date, checked {}", core::ago(checked))
                        };
                        ui.label(RichText::new(status_text).color(MUTED));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(!busy && !pending, egui::Button::new(ib(icon::SYNC, tr("Check now", "Jetzt prüfen")))).clicked() {
                            self.updates.check_now(self.env.clone());
                        }
                    });
                });
            }
            hint(
                ui,
                tr(
                    "Hearthlink checks on its own and installs only when you click. Settings and logins are kept.",
                    "Hearthlink prüft selbstständig und installiert nur auf Klick. Einstellungen und Anmeldungen bleiben erhalten.",
                ),
            );
        });
    }

    /// Only when the Windows app this module follows has moved on: a banner until "Got it",
    /// then one quiet line.
    fn upstream_notice(&mut self, ui: &mut egui::Ui, s: &dyn Service) {
        let m = s.meta();
        if m.runs_official {
            return;
        }
        let up = s.common().upstream.lock().unwrap().clone();
        let Some(latest) = up.latest.clone() else { return };
        if !core::version_cmp(&latest, m.ported_version).is_gt() {
            return;
        }
        let dismissed = self.env.config.read().unwrap().dismissed_upstream.get(m.id).cloned();
        ui.add_space(8.0);
        if dismissed.as_deref() == Some(latest.as_str()) {
            let line = if is_de() {
                format!("Folgt {} {} · {latest} ist verfügbar", m.upstream_app, m.ported_version)
            } else {
                format!("Follows {} {} · {latest} is out", m.upstream_app, m.ported_version)
            };
            ui.horizontal_wrapped(|ui| {
                hint(ui, &ib(icon::INFO, &line));
                ui.hyperlink_to(RichText::new(tr("What changed", "Änderungen")).small(), m.upstream_url);
            });
            return;
        }
        let title = if is_de() {
            format!("{} {latest} ist verfügbar", m.upstream_app)
        } else {
            format!("{} {latest} is out", m.upstream_app)
        };
        let body = if is_de() {
            format!("Hearthlink folgt {}. Falls sich etwas geändert hat, ist es hier evtl. noch nicht enthalten.", m.ported_version)
        } else {
            format!("Hearthlink follows {}. If something changed, it may not be in here yet.", m.ported_version)
        };
        callout(
            ui,
            Health::Attention,
            &title,
            &body,
            |ui| {
                if ui.small_button(ib(icon::CHECK, tr("Got it", "Verstanden"))).clicked() {
                    self.env.config.write().unwrap().dismissed_upstream.insert(m.id.to_string(), latest.clone());
                    self.env.save();
                }
                ui.hyperlink_to(ib(icon::EXTERNAL, tr("Official app", "Offizielle App")), m.upstream_url);
                ui.hyperlink_to(ib(icon::EXTERNAL, tr("Hearthlink releases", "Hearthlink-Releases")), "https://github.com/KushGene/hearthlink-linux/releases");
            },
        );
        if let Some(n) = &up.notes {
            ui.collapsing(tr("What's new upstream", "Änderungen im Original"), |ui| {
                ui.label(n);
            });
        }
    }

    /// Refreshes the Settings page's disk facts in the background (at most every 15 s).
    fn disk_info(&self, ctx: &egui::Context) {
        let root = self.env.wow_root();
        let stale = {
            let d = self.disk.lock().unwrap();
            d.at == 0 || d.root != root || core::now_unix() - d.at > 15
        };
        if stale && !self.disk_loading.swap(true, Ordering::SeqCst) {
            let (env, disk, loading, ctx) = (self.env.clone(), self.disk.clone(), self.disk_loading.clone(), ctx.clone());
            std::thread::spawn(move || {
                let found = crate::core::wow::detect_installs();
                let games = env
                    .flavors()
                    .iter()
                    .map(|f| {
                        let v = f.executable().and_then(|e| crate::core::wow::exe_file_version(&e)).unwrap_or_default();
                        (f.display_name(), v, f.path.display().to_string())
                    })
                    .collect();
                *disk.lock().unwrap() = DiskInfo { at: core::now_unix(), root: env.wow_root(), found, games };
                loading.store(false, Ordering::SeqCst);
                ctx.request_repaint();
            });
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        self.disk_info(ui.ctx());
        self.page_header(ui, tr("Settings", "Einstellungen"), "");
        let first = !self.env.config.read().unwrap().first_run_done;
        if first {
            ui.add_space(8.0);
            callout(
                ui,
                Health::Attention,
                tr("Welcome to Hearthlink", "Willkommen bei Hearthlink"),
                tr(
                    "Check your World of Warcraft folder below, then turn on the services you use.",
                    "Prüfe unten deinen World-of-Warcraft-Ordner und schalte die Dienste ein, die du nutzt.",
                ),
                |ui| {
                    if primary(ui, true, icon::CHECK, tr("Done, go to the overview", "Fertig, zur Übersicht")).clicked() {
                        let mut cfg = self.env.config.write().unwrap();
                        cfg.first_run_done = true;
                        cfg.last_seen_changelog = Some(env!("CARGO_PKG_VERSION").to_string());
                        drop(cfg);
                        self.env.save();
                        self.page = Page::Overview;
                    }
                },
            );
        }
        let mut use_root: Option<PathBuf> = None;
        if let Some(picked) = self.picked_folder.lock().unwrap().take() {
            self.root_text = picked.display().to_string();
            match crate::core::wow::normalize_root(&picked) {
                Some(root) => {
                    self.root_error = None;
                    use_root = Some(root);
                }
                None => {
                    let short = shorten_home(&picked.display().to_string());
                    self.root_error = Some(if is_de() {
                        format!("Keine World-of-Warcraft-Spielordner in {short} gefunden.")
                    } else {
                        format!("No World of Warcraft game folders found in {short}.")
                    });
                }
            }
        }
        let current_root = self.env.wow_root();
        let picking = self.picking_folder.load(Ordering::SeqCst);
        section(ui, tr("World of Warcraft folder", "World-of-Warcraft-Ordner"), |ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.root_text)
                    .desired_width(ui.available_width())
                    .hint_text("/home/you/Games/World of Warcraft")
                    .margin(Margin::symmetric(8, 6)),
            );
            if edit.changed() {
                self.root_error = None;
            }
            let submitted = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let trimmed = self.root_text.trim().to_string();
            let dirty = !trimmed.is_empty()
                && current_root.as_ref().map(|p| p.display().to_string()).as_deref() != Some(trimmed.as_str());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let apply_clicked = if dirty {
                    primary(ui, true, icon::CHECK, tr("Use this folder", "Ordner verwenden")).clicked()
                } else {
                    ui.add_enabled(false, egui::Button::new(ib(icon::CHECK, tr("Saved", "Gespeichert")))).clicked()
                };
                if (apply_clicked || submitted) && !trimmed.is_empty() {
                    match crate::core::wow::normalize_root(Path::new(&trimmed)) {
                        Some(root) => {
                            self.root_error = None;
                            use_root = Some(root);
                        }
                        None => {
                            self.root_error = Some(
                                tr(
                                    "No World of Warcraft game folders found in that path.",
                                    "Keine World-of-Warcraft-Spielordner in diesem Pfad gefunden.",
                                )
                                .to_string(),
                            );
                        }
                    }
                }
                let browse_label = if picking {
                    tr("Picking…", "Wähle…")
                } else {
                    tr("Browse…", "Durchsuchen…")
                };
                if ui.add_enabled(!picking, egui::Button::new(ib(icon::FOLDER, browse_label))).clicked() {
                    self.picking_folder.store(true, Ordering::SeqCst);
                    let initial = current_root.clone();
                    let out = self.picked_folder.clone();
                    let flag = self.picking_folder.clone();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let title = tr("Select World of Warcraft folder", "World-of-Warcraft-Ordner wählen");
                        if let Some(p) = core::dialog::pick_folder(title, initial.as_deref()) {
                            *out.lock().unwrap() = Some(p);
                        }
                        flag.store(false, Ordering::SeqCst);
                        ctx.request_repaint();
                    });
                }
            });
            if let Some(err) = &self.root_error {
                ui.add_space(2.0);
                ui.colored_label(health_color(Health::Error), ib(icon::WARNING, err));
            }
            let d = self.disk.lock().unwrap();
            if !d.found.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new(tr("Found on this PC", "Auf diesem PC gefunden")).small().strong().color(MUTED));
                for f in &d.found {
                    let is_active = current_root.as_ref() == Some(f);
                    ui.horizontal(|ui| {
                        if is_active {
                            let c = health_color(Health::Ok);
                            egui::Frame::new()
                                .fill(c.gamma_multiply(0.14))
                                .stroke(Stroke::new(1.0, c.gamma_multiply(0.45)))
                                .corner_radius(6.0)
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(ib(icon::CHECK, tr("Active", "Aktiv"))).small().color(c));
                                });
                        } else if ui.small_button(tr("Use", "Wählen")).clicked() {
                            self.root_error = None;
                            use_root = Some(f.clone());
                        }
                        let full = f.display().to_string();
                        ui.label(shorten_home(&full)).on_hover_text(full);
                    });
                }
            }
            ui.add_space(6.0);
            if d.at == 0 {
                ui.horizontal(|ui| {
                    busy_spinner(ui, 14.0, MUTED);
                    ui.label(RichText::new(tr("Looking at the game folders…", "Prüfe Spielordner…")).color(MUTED));
                });
            } else if d.games.is_empty() {
                ui.colored_label(
                    health_color(Health::Error),
                    ib(icon::WARNING, tr("No game folders found here yet.", "Hier wurden noch keine Spielordner gefunden.")),
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr("Games", "Spiele")).small().strong().color(MUTED));
                    for (name, v, path) in &d.games {
                        egui::Frame::new()
                            .fill(Color32::from_rgb(0x24, 0x27, 0x2D))
                            .corner_radius(6.0)
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(format!("{name}  {v}"));
                            })
                            .response
                            .on_hover_text(path);
                    }
                });
            }
        });
        if let Some(root) = use_root {
            self.root_text = root.display().to_string();
            self.root_error = None;
            self.env.config.write().unwrap().wow_root = Some(root);
            self.env.save();
            self.disk.lock().unwrap().at = 0;
            for s in &self.services {
                s.common().wake();
            }
        }
        section(ui, tr("Services", "Dienste"), |ui| {
            let count = self.services.len();
            for (idx, s) in self.services.iter().enumerate() {
                let mut on = s.enabled();
                ui.horizontal(|ui| {
                    if let Some(t) = self.icons.get(s.meta().id) {
                        ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(28.0, 28.0)).corner_radius(6.0));
                    }
                    ui.add_space(4.0);
                    let text_w = (ui.available_width() - 60.0).max(120.0);
                    ui.allocate_ui_with_layout(egui::vec2(text_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(s.meta().name).strong().color(Color32::WHITE));
                        ui.add(egui::Label::new(RichText::new(s.meta().tagline()).small().color(MUTED)).wrap());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toggle(ui, &mut on).changed() {
                            s.set_enabled(on);
                        }
                    });
                });
                if idx + 1 < count {
                    ui.add_space(6.0);
                    let r = ui.available_rect_before_wrap();
                    ui.painter().line_segment(
                        [egui::pos2(r.left(), r.top()), egui::pos2(r.right(), r.top())],
                        Stroke::new(1.0, Color32::from_rgb(0x23, 0x26, 0x2C)),
                    );
                    ui.add_space(6.0);
                }
            }
        });
        section(ui, tr("Language", "Sprache"), |ui| {
            let mut lang_pref = self.env.config.read().unwrap().language;
            let options: Vec<_> = core::i18n::LangPref::ALL.iter().map(|l| (*l, l.label())).collect();
            if segmented(ui, &mut lang_pref, &options) {
                self.env.config.write().unwrap().language = lang_pref;
                self.env.save();
                core::i18n::set_pref(lang_pref);
                for s in &self.services {
                    s.common().wake();
                }
            }
            hint(ui, lang_pref.hint());
        });
        section(ui, tr("Tray and startup", "Tray und Autostart"), |ui| {
            let mut cfg = self.env.config.read().unwrap().clone();
            let mut autostart = crate::autostart::enabled();
            if ui
                .checkbox(&mut autostart, tr("Start with my desktop", "Beim Systemstart öffnen"))
                .on_hover_text(tr("Starts hidden in the tray when you log in.", "Startet beim Anmelden versteckt im Tray."))
                .changed()
            {
                crate::autostart::set(autostart);
            }
            if ui
                .checkbox(&mut cfg.close_to_tray, tr("Keep running in the tray when I close the window", "Beim Schließen im Tray weiterlaufen"))
                .changed()
            {
                self.env.config.write().unwrap().close_to_tray = cfg.close_to_tray;
                self.env.save();
            }
            if cfg.close_to_tray && !self.tray {
                hint(
                    ui,
                    tr(
                        "No tray found on this desktop, so closing only minimizes the window. GNOME needs the AppIndicator extension.",
                        "Kein Tray gefunden, daher wird das Fenster nur minimiert. GNOME benötigt die AppIndicator-Erweiterung.",
                    ),
                );
            } else if cfg.close_to_tray && self.wayland {
                hint(ui, tr("On Wayland the window is minimized instead of hidden.", "Unter Wayland wird das Fenster minimiert statt versteckt."));
            } else if !cfg.close_to_tray {
                hint(
                    ui,
                    tr(
                        "Closing the window quits Hearthlink and stops all uploads.",
                        "Schließen des Fensters beendet Hearthlink und stoppt alle Uploads.",
                    ),
                );
            }
        });
        section(ui, tr("Notifications", "Benachrichtigungen"), |ui| {
            let mut level = self.env.notify_level();
            let options: Vec<_> = core::Notify::ALL.iter().map(|n| (*n, n.label())).collect();
            if segmented(ui, &mut level, &options) {
                self.env.config.write().unwrap().notify = Some(level);
                self.env.save();
            }
            hint(ui, level.hint());
        });
        self.updates_ui(ui);
        section(ui, tr("About", "Über"), |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(ib(icon::FOLDER, tr("Settings folder", "Einstellungsordner"))).clicked() {
                    let _ = open::that(crate::core::store::config_dir());
                }
                ui.hyperlink_to(ib(icon::EXTERNAL, tr("Source and help", "Quellcode & Hilfe")), format!("https://github.com/{}", core::REPO));
                if ui.button(ib(icon::POWER, tr("Quit Hearthlink", "Hearthlink beenden"))).clicked() {
                    self.quit.store(true, Ordering::SeqCst);
                }
            });
            hint(
                ui,
                &if is_de() {
                    format!(
                        "Hearthlink {} · nicht erstellt von oder verbunden mit ForeverDB, ForeverWowCraft, TradeSkillMaster, Wowhead, WowUtils oder wowaudit.",
                        env!("CARGO_PKG_VERSION")
                    )
                } else {
                    format!(
                        "Hearthlink {} · not made by or affiliated with ForeverDB, ForeverWowCraft, TradeSkillMaster, Wowhead, WowUtils or wowaudit.",
                        env!("CARGO_PKG_VERSION")
                    )
                },
            );
        });
        if first {
            ui.add_space(10.0);
            if primary(ui, true, icon::CHECK, tr("Done, go to the overview", "Fertig, zur Übersicht")).clicked() {
                let mut cfg = self.env.config.write().unwrap();
                cfg.first_run_done = true;
                cfg.last_seen_changelog = Some(env!("CARGO_PKG_VERSION").to_string());
                drop(cfg);
                self.env.save();
                self.page = Page::Overview;
            }
        }
    }
}

fn log_time(t: i64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_opt(t, 0).single().map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default()
}

fn wow_running_cached() -> bool {
    crate::core::wow::game_running()
}

fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = egui::vec2(42.0, 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let off = Color32::from_rgb(0x3A, 0x3E, 0x46);
    let bg = off.lerp_to_gamma(ACCENT, t);
    ui.painter().rect_filled(rect, 12.0, bg);
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    let knob = Color32::from_gray(235).lerp_to_gamma(ACCENT_TEXT, t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 9.0, knob);
    resp
}

fn load_texture(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(png).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    // Mipmaps keep large icons smooth when drawn small.
    let opts = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    Some(ctx.load_texture(name, ci, opts))
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.quit.load(Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            std::process::exit(0);
        }
        if let Some(id) = self.env.goto.lock().unwrap().take() {
            match id.as_str() {
                "overview" => self.page = Page::Overview,
                "whats-new" => {
                    self.page = Page::WhatsNew;
                    self.mark_whats_new_seen();
                }
                "settings" => self.page = Page::Settings,
                id => {
                    if let Some(i) = self.services.iter().position(|s| s.meta().id == id) {
                        self.page = Page::Service(i);
                    }
                }
            }
        }
        if self.show_window.swap(false, Ordering::SeqCst) {
            self.window_hidden = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if ctx.input(|i| i.focused) {
            self.window_hidden = false;
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.env.config.read().unwrap().close_to_tray {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.window_hidden = true;
            // Without a tray there'd be no way back to a hidden window.
            if self.wayland || !self.tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
        self.compact = ui.max_rect().width() < 860.0;
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(if self.compact { 64.0 } else { 220.0 })
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::symmetric(10, 0)).stroke(Stroke::new(1.0, Color32::from_rgb(0x1E, 0x20, 0x24))))
            .show(ui, |ui| self.sidebar(ui));
        let pad = if self.compact { 14 } else { 24 };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(Margin::symmetric(pad, 0))).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let content_w = ui.available_width().min(920.0);
                let side_pad = ((ui.available_width() - content_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(side_pad);
                    ui.allocate_ui_with_layout(egui::vec2(content_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(content_w);
                        ui.add_space(20.0);
                        match self.page {
                            Page::Overview => self.overview(ui),
                            Page::Service(i) => self.service_page(ui, i),
                            Page::WhatsNew => self.whats_new(ui),
                            Page::Settings => self.settings(ui),
                        }
                        ui.add_space(20.0);
                    });
                });
            });
        });
        // Status changes come from worker threads and wake immediately; refresh relative
        // timestamps periodically only while the window is visible.
        if !self.window_hidden && ctx.input(|i| i.viewport().minimized != Some(true)) {
            ctx.request_repaint_after(std::time::Duration::from_secs(30));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shorten_home;

    #[test]
    fn shortens_home_prefix_on_boundary() {
        let Some(home) = dirs::home_dir() else { return };
        let h = home.to_string_lossy();
        let h = h.trim_end_matches('/');
        if h.is_empty() || h == "/" {
            return;
        }
        assert_eq!(shorten_home(h), "~");
        assert_eq!(shorten_home(&format!("{h}/Games/World of Warcraft")), "~/Games/World of Warcraft");
        assert_eq!(shorten_home(&format!("{h}2/Games")), format!("{h}2/Games"));
        assert_eq!(shorten_home("/opt/games/wow"), "/opt/games/wow");
    }
}
