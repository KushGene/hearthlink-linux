pub mod dialog;
pub mod i18n;
pub mod lua;
pub mod oauth;
pub mod store;
pub mod wine;
pub mod wow;

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const APP_NAME: &str = "Hearthlink";
/// Folder names (~/.config/hearthlink, …) and the single-instance socket.
pub const APP_ID: &str = "hearthlink";
/// The desktop/AppStream ID: window app id, .desktop file and icon name.
pub const DESKTOP_ID: &str = "io.github.kushgene.Hearthlink";
pub const REPO: &str = "KushGene/hearthlink-linux";

/// How this copy was installed, for the autostart entry and update hints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    Flatpak,
    AppImage,
    Package,
    Local,
}

pub fn install_kind() -> Install {
    if std::path::Path::new("/.flatpak-info").exists() {
        Install::Flatpak
    } else if std::env::var_os("APPIMAGE").is_some() {
        Install::AppImage
    } else if std::env::current_exe().is_ok_and(|e| e.starts_with("/usr")) {
        Install::Package
    } else {
        Install::Local
    }
}

/// The session's WAYLAND_DISPLAY, which Hearthlink drops for itself (it runs through XWayland
/// to hide to the tray). Apps it starts need it back: Electron on a Wayland session gives up
/// without it.
pub static SESSION_WAYLAND_DISPLAY: std::sync::OnceLock<std::ffi::OsString> = std::sync::OnceLock::new();

/// The command that starts this copy of Hearthlink, for desktop entries.
pub fn self_exec() -> String {
    match install_kind() {
        Install::Flatpak => format!("flatpak run {DESKTOP_ID}"),
        // The AppImage's own path, not the temporary mount it runs from.
        Install::AppImage => format!("\"{}\"", std::env::var("APPIMAGE").unwrap_or_default()),
        _ => {
            let exe = std::env::current_exe().map(|e| e.display().to_string()).unwrap_or_else(|_| "hearthlink".into());
            format!("\"{exe}\"")
        }
    }
}

/// A command that runs on the host: in the Flatpak through `flatpak-spawn --host` (in `dir`,
/// when given), elsewhere as it is.
pub fn host_command(program: &std::path::Path, dir: Option<&std::path::Path>) -> std::process::Command {
    host_app_command(program, dir, &[], false)
}

/// Like [`host_command`], with environment variables for the program itself: in the Flatpak,
/// `Command::env` would only reach flatpak-spawn, so they are passed as `--env=`. `tied` adds
/// `--watch-bus` there, so the host program ends when flatpak-spawn does (even on SIGKILL,
/// which it can't forward).
pub fn host_app_command(
    program: &std::path::Path,
    dir: Option<&std::path::Path>,
    envs: &[(&str, &std::ffi::OsStr)],
    tied: bool,
) -> std::process::Command {
    if install_kind() == Install::Flatpak {
        let mut c = std::process::Command::new("flatpak-spawn");
        c.arg("--host");
        if tied {
            c.arg("--watch-bus");
        }
        for (k, v) in envs {
            c.arg(format!("--env={k}={}", v.to_string_lossy()));
        }
        if let Some(d) = dir {
            c.arg(format!("--directory={}", d.display()));
        }
        c.arg(program);
        c
    } else {
        let mut c = std::process::Command::new(program);
        if let Some(d) = dir {
            c.current_dir(d);
        }
        c.envs(envs.iter().map(|(k, v)| (*k, *v)));
        c
    }
}

/// True while a process with this name runs (`comm`: at most 15 characters, as the kernel
/// keeps it). In the Flatpak the host is asked, since the sandbox has its own /proc.
pub fn process_running(comm: &str) -> bool {
    if install_kind() == Install::Flatpak {
        return host_command(std::path::Path::new("pgrep"), None)
            .args(["-x", comm])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    }
    let Ok(rd) = std::fs::read_dir("/proc") else { return false };
    rd.flatten().any(|e| {
        e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            && std::fs::read_to_string(e.path().join("comm")).is_ok_and(|c| c.trim_end() == comm)
    })
}

/// The host's ~/.local/share (in the Flatpak, XDG_DATA_HOME points into the sandbox's own).
pub fn host_data_dir() -> PathBuf {
    if install_kind() == Install::Flatpak {
        dirs::home_dir().unwrap_or_default().join(".local/share")
    } else {
        dirs::data_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".local/share"))
    }
}

/// The host's ~/.config (in the Flatpak, XDG_CONFIG_HOME points into the sandbox's own).
pub fn host_config_dir() -> PathBuf {
    if install_kind() == Install::Flatpak {
        dirs::home_dir().unwrap_or_default().join(".config")
    } else {
        dirs::config_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".config"))
    }
}

pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Which desktop notifications to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Notify {
    Off,
    /// Problems, things to do (log in again, restart the game) and Hearthlink updates.
    #[default]
    Important,
    /// Also successful uploads and syncs and new versions of the Windows apps.
    All,
}

impl Notify {
    pub const ALL: [Notify; 3] = [Notify::Off, Notify::Important, Notify::All];
    pub fn label(self) -> &'static str {
        match self {
            Notify::Off => i18n::tr("Off", "Aus"),
            Notify::Important => i18n::tr("Important only", "Nur Wichtiges"),
            Notify::All => i18n::tr("All", "Alle"),
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Notify::Off => i18n::tr("No desktop notifications.", "Keine Desktop-Benachrichtigungen."),
            Notify::Important => i18n::tr(
                "Problems, things you need to do, and Hearthlink updates.",
                "Probleme, nötige Aktionen und Hearthlink-Updates.",
            ),
            Notify::All => i18n::tr("Also every finished upload and sync.", "Außerdem jeder abgeschlossene Upload und Sync."),
        }
    }
}

/// Settings shared by every service.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GlobalConfig {
    pub wow_root: Option<PathBuf>,
    /// Old setting, only kept for configs from before 1.4: the app now starts hidden only
    /// from the autostart entry (`--minimized`).
    #[serde(skip_serializing)]
    pub start_minimized: bool,
    pub close_to_tray: bool,
    /// Old on/off switch, read once to fill `notify`.
    #[serde(skip_serializing)]
    pub notifications: Option<bool>,
    pub notify: Option<Notify>,
    /// Upstream versions the user has already seen a notice for, per service.
    pub dismissed_upstream: std::collections::BTreeMap<String, String>,
    pub first_run_done: bool,
    /// Newest Hearthlink release the user was already told about.
    pub notified_app_version: Option<String>,
    /// UI language preference (defaults to following the system locale).
    pub language: i18n::LangPref,
    /// Latest Hearthlink version whose "What's new" highlights the user has opened.
    pub last_seen_changelog: Option<String>,
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            wow_root: None,
            start_minimized: false,
            close_to_tray: true,
            notifications: None,
            notify: None,
            dismissed_upstream: Default::default(),
            first_run_done: false,
            notified_app_version: None,
            language: i18n::LangPref::Auto,
            last_seen_changelog: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Good,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub at: i64,
    pub level: Level,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Health {
    #[default]
    Idle,
    Ok,
    Busy,
    Attention,
    Error,
    Off,
}

/// What the upstream (Windows) app looks like right now, compared to the version this
/// port was built from.
#[derive(Debug, Clone, Default)]
pub struct Upstream {
    pub latest: Option<String>,
    pub checked_at: i64,
    pub notes: Option<String>,
    pub error: Option<String>,
}

/// State every service shares with the UI.
#[derive(Default)]
pub struct Common {
    pub log: Mutex<VecDeque<LogLine>>,
    pub health: Mutex<(Health, String)>,
    pub last_error: Mutex<Option<String>>,
    pub reload_hint: Mutex<Option<String>>,
    pub upstream: Mutex<Upstream>,
    pub busy: AtomicBool,
    wake: (Mutex<bool>, Condvar),
    pub repaint: Mutex<Option<eframe::egui::Context>>,
}

impl Common {
    pub fn log(&self, level: Level, text: impl Into<String>) {
        let text = text.into();
        eprintln!("[{level:?}] {text}");
        if level == Level::Error {
            *self.last_error.lock().unwrap() = Some(text.clone());
        } else if level == Level::Good {
            *self.last_error.lock().unwrap() = None;
        }
        let mut l = self.log.lock().unwrap();
        l.push_front(LogLine { at: now_unix(), level, text });
        l.truncate(400);
        drop(l);
        self.repaint();
    }
    pub fn info(&self, t: impl Into<String>) {
        self.log(Level::Info, t)
    }
    pub fn good(&self, t: impl Into<String>) {
        self.log(Level::Good, t)
    }
    pub fn warn(&self, t: impl Into<String>) {
        self.log(Level::Warn, t)
    }
    pub fn error(&self, t: impl Into<String>) {
        self.log(Level::Error, t)
    }

    pub fn set_health(&self, h: Health, text: impl Into<String>) {
        let text = text.into();
        match h {
            Health::Error => {
                let mut err = self.last_error.lock().unwrap();
                if err.is_none() {
                    *err = Some(text.clone());
                }
            }
            Health::Ok | Health::Idle | Health::Off => {
                *self.last_error.lock().unwrap() = None;
            }
            _ => {}
        }
        *self.health.lock().unwrap() = (h, text);
        self.repaint();
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().unwrap().clone()
    }

    pub fn set_reload_hint(&self, text: impl Into<String>) {
        *self.reload_hint.lock().unwrap() = Some(text.into());
        self.repaint();
    }

    pub fn clear_reload_hint(&self) {
        *self.reload_hint.lock().unwrap() = None;
        self.repaint();
    }

    pub fn reload_hint(&self) -> Option<String> {
        self.reload_hint.lock().unwrap().clone()
    }

    pub fn health(&self) -> (Health, String) {
        self.health.lock().unwrap().clone()
    }

    pub fn repaint(&self) {
        if let Some(ctx) = self.repaint.lock().unwrap().as_ref() {
            ctx.request_repaint();
        }
    }

    /// Wakes the service's worker loop early (after a button press).
    pub fn wake(&self) {
        let (m, c) = &self.wake;
        *m.lock().unwrap() = true;
        c.notify_all();
    }

    /// Sleeps up to `d`, returning early when woken.
    pub fn sleep(&self, d: Duration) {
        let (m, c) = &self.wake;
        let g = m.lock().unwrap();
        let (mut g, _) = c.wait_timeout_while(g, d, |woken| !*woken).unwrap();
        *g = false;
    }

    /// Runs `f` unless another job of this service is already running.
    pub fn exclusive<R>(&self, f: impl FnOnce() -> R) -> Option<R> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return None;
        }
        let r = f();
        self.busy.store(false, Ordering::SeqCst);
        self.repaint();
        Some(r)
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }
}

/// Things every service can reach: the shared settings and an HTTP client.
pub struct Env {
    pub config: RwLock<GlobalConfig>,
    pub ctx: Mutex<Option<eframe::egui::Context>>,
    pub goto: Mutex<Option<String>>,
}

impl Env {
    pub fn load() -> Arc<Self> {
        let mut cfg: GlobalConfig = store::load("config");
        if cfg.notify.is_none() {
            cfg.notify = Some(if cfg.notifications == Some(false) { Notify::Off } else { Notify::Important });
        }
        if cfg.wow_root.as_ref().is_none_or(|p| !wow::is_install_root(p)) {
            cfg.wow_root = wow::detect_installs().into_iter().next().or(cfg.wow_root);
        }
        i18n::set_pref(cfg.language);
        Arc::new(Self { config: RwLock::new(cfg), ctx: Mutex::new(None), goto: Mutex::new(None) })
    }

    pub fn navigate(&self, page: &str) {
        *self.goto.lock().unwrap() = Some(page.to_string());
        if let Some(c) = self.ctx.lock().unwrap().as_ref() {
            c.request_repaint();
        }
    }

    pub fn save(&self) {
        store::save("config", &*self.config.read().unwrap());
    }

    pub fn wow_root(&self) -> Option<PathBuf> {
        self.config.read().unwrap().wow_root.clone()
    }

    pub fn flavors(&self) -> Vec<wow::Flavor> {
        self.wow_root().map(|r| wow::flavors(&r)).unwrap_or_default()
    }

    pub fn notify_level(&self) -> Notify {
        self.config.read().unwrap().notify.unwrap_or_default()
    }

    /// A problem or something the user has to do: shown unless notifications are off.
    pub fn notify(&self, title: &str, body: &str) {
        self.send_notification(Notify::Important, title, body);
    }

    /// Good news (an upload went through): shown only with "All".
    pub fn notify_info(&self, title: &str, body: &str) {
        self.send_notification(Notify::All, title, body);
    }

    fn send_notification(&self, needs: Notify, title: &str, body: &str) {
        let level = self.notify_level();
        if level == Notify::Off || (needs == Notify::All && level != Notify::All) {
            return;
        }
        let _ = notify_rust::Notification::new()
            .appname(APP_NAME)
            .summary(title)
            .body(body)
            .icon(DESKTOP_ID)
            .timeout(notify_rust::Timeout::Milliseconds(6000))
            .show();
    }
}

/// A user agent for a service, saying honestly that this is the Linux app.
pub fn http_client(user_agent: &str, timeout_secs: u64) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent(user_agent)
        .timeout(Duration::from_secs(timeout_secs))
        .gzip(true)
        .build()
        .expect("http client")
}

/// Compares dotted version strings numerically (`2.10.0` > `2.9.1`).
pub fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| -> Vec<u64> {
        s.trim_start_matches(['v', 'V'])
            .split(['.', '-', '+'])
            .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0))
            .collect()
    };
    let (mut x, mut y) = (parse(a), parse(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x.cmp(&y)
}

pub fn friendly_error(e: &dyn std::fmt::Display) -> String {
    let s = e.to_string();
    if s.contains("dns error") || s.contains("Connection refused") || s.contains("error sending request") {
        i18n::tr("couldn't reach the site (no internet connection?)", "Seite nicht erreichbar (keine Internetverbindung?)").into()
    } else if s.contains("timed out") || s.contains("operation timed out") {
        i18n::tr("the connection timed out", "Zeitüberschreitung der Verbindung").into()
    } else {
        s
    }
}

pub fn fmt_time(t: i64) -> String {
    use chrono::{Local, TimeZone};
    match Local.timestamp_opt(t, 0).single() {
        Some(dt) => {
            let today = Local::now().date_naive();
            if dt.date_naive() == today {
                dt.format("%H:%M").to_string()
            } else {
                dt.format("%d %b %H:%M").to_string()
            }
        }
        None => "–".into(),
    }
}

pub fn ago(t: i64) -> String {
    if t <= 0 {
        return i18n::tr("never", "nie").into();
    }
    let d = now_unix() - t;
    if i18n::is_de() {
        match d {
            d if d < 60 => "gerade eben".into(),
            d if d < 3600 => format!("vor {} Min.", d / 60),
            d if d < 86400 => format!("vor {} Std.", d / 3600),
            d if d < 2 * 86400 => "vor 1 Tag".into(),
            d => format!("vor {} Tagen", d / 86400),
        }
    } else {
        match d {
            d if d < 60 => "just now".into(),
            d if d < 3600 => format!("{} min ago", d / 60),
            d if d < 86400 => format!("{} h ago", d / 3600),
            d if d < 2 * 86400 => "1 day ago".into(),
            d => format!("{} days ago", d / 86400),
        }
    }
}

pub fn md5_hex(data: &[u8]) -> String {
    use md5::Digest;
    hex::encode(md5::Md5::digest(data))
}

pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(data))
}

pub fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).expect("gzip");
    e.finish().expect("gzip")
}

/// Writes a file atomically (temp file + rename), creating its folder.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()
    ));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

/// Splits a Freedesktop `.desktop` `Exec=` value into argv tokens, respecting quotes and escapes.
fn parse_desktop_exec(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                ' ' | '\t' => {
                    if in_token {
                        out.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                }
                '"' | '\'' => {
                    in_token = true;
                    quote = Some(c);
                }
                '\\' => {
                    in_token = true;
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                }
                _ => {
                    in_token = true;
                    cur.push(c);
                }
            },
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

/// Checks whether a parsed `.desktop` file represents the CurseForge desktop app (and not
/// a third-party launcher such as Prism Launcher that also claims `x-scheme-handler/curseforge`).
fn curseforge_exec_from_desktop(filename: &str, text: &str, exists: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let mut in_entry = false;
    let mut name = String::new();
    let mut wm_class = String::new();
    let mut mime_types = String::new();
    let mut try_exec = String::new();
    let mut exec = String::new();
    let mut hidden = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else { continue };
        match key.trim() {
            "Hidden" => hidden = val.trim().eq_ignore_ascii_case("true"),
            "Name" => name = val.trim().to_string(),
            "StartupWMClass" => wm_class = val.trim().to_string(),
            "MimeType" => mime_types = val.trim().to_string(),
            "TryExec" => try_exec = val.trim().to_string(),
            "Exec" => exec = val.trim().to_string(),
            _ => {}
        }
    }

    if hidden {
        return None;
    }
    if !mime_types.split(';').any(|m| m.trim().eq_ignore_ascii_case("x-scheme-handler/curseforge")) {
        return None;
    }
    let hay = [filename.to_ascii_lowercase(), name.to_ascii_lowercase(), wm_class.to_ascii_lowercase()];
    if !hay.iter().any(|s| s.contains("curseforge")) {
        return None;
    }
    if hay.iter().any(|s| s.contains("prism") || s.contains("multimc") || s.contains("polymc")) {
        return None;
    }
    if !try_exec.is_empty() && !exists(&try_exec) {
        return None;
    }
    let tokens = parse_desktop_exec(&exec);
    let mut idx = 0;
    if tokens.get(idx).is_some_and(|t| t == "env" || t == "/usr/bin/env") {
        idx += 1;
        while tokens.get(idx).is_some_and(|t| t.contains('=')) {
            idx += 1;
        }
    }
    let exe = tokens.get(idx)?;
    if exe.contains('/') && !exists(exe) {
        return None;
    }
    Some(tokens)
}

/// Splits `Exec=` tokens into `(envs, program, args)` with Freedesktop field codes substituted.
fn build_curseforge_command_parts(tokens: &[String], uri: &str) -> Option<(Vec<(String, String)>, String, Vec<String>)> {
    let mut idx = 0;
    let mut envs = Vec::new();
    if tokens.get(idx).is_some_and(|t| t == "env" || t == "/usr/bin/env") {
        idx += 1;
        while let Some(t) = tokens.get(idx) {
            if let Some((k, v)) = t.split_once('=') {
                envs.push((k.to_string(), v.to_string()));
                idx += 1;
            } else {
                break;
            }
        }
    }
    let program = tokens.get(idx)?.clone();
    let mut args = Vec::new();
    let mut used_uri = false;
    for t in &tokens[idx + 1..] {
        match t.as_str() {
            "%u" | "%U" => {
                args.push(uri.to_string());
                used_uri = true;
            }
            "%f" | "%F" | "%i" | "%c" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            _ => args.push(t.clone()),
        }
    }
    if !used_uri {
        args.push(uri.to_string());
    }
    Some((envs, program, args))
}

fn find_curseforge_exec() -> Option<Vec<String>> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, Option<Vec<String>>)>> = Mutex::new(None);
    if let Some((at, ref cached)) = *CACHE.lock().unwrap() {
        if at.elapsed() < Duration::from_secs(30) {
            return cached.clone();
        }
    }
    let dirs = [
        host_data_dir().join("applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
        host_data_dir().join("flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
    ];
    let mut found = None;
    'outer: for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else { continue };
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            if let Some(tokens) = curseforge_exec_from_desktop(fname, &text, |p| {
                if p.contains('/') { std::path::Path::new(p).is_file() } else { true }
            }) {
                found = Some(tokens);
                break 'outer;
            }
        }
    }
    *CACHE.lock().unwrap() = Some((Instant::now(), found.clone()));
    found
}

/// True when the official CurseForge desktop app appears to be installed.
pub fn has_curseforge_app() -> bool {
    find_curseforge_exec().is_some()
}

/// Opens a CurseForge addon in the installed CurseForge desktop app (`curseforge://install?addonId=<ID>`),
/// falling back to `web_url` in the browser when CurseForge isn't installed or fails to launch.
pub fn open_curseforge_addon(addon_id: u64, web_url: &str) {
    if let Some(tokens) = find_curseforge_exec() {
        let uri = format!("curseforge://install?addonId={addon_id}");
        if let Some((mut envs, program, args)) = build_curseforge_command_parts(&tokens, &uri) {
            if !envs.iter().any(|(k, _)| k == "WAYLAND_DISPLAY") {
                if let Some(w) = SESSION_WAYLAND_DISPLAY.get() {
                    envs.push(("WAYLAND_DISPLAY".to_string(), w.to_string_lossy().into_owned()));
                }
            }
            let env_refs: Vec<(&str, &std::ffi::OsStr)> =
                envs.iter().map(|(k, v)| (k.as_str(), std::ffi::OsStr::new(v.as_str()))).collect();
            let spawned = host_app_command(std::path::Path::new(&program), None, &env_refs, false)
                .args(&args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            if spawned.is_ok() {
                return;
            }
        }
    }
    let _ = open::that(web_url);
}

#[cfg(test)]
mod curseforge_tests {
    use super::*;

    #[test]
    fn detects_official_curseforge_desktop_entry() {
        let desktop = "\
[Desktop Entry]
Type=Application
Name=CurseForge
TryExec=/home/user/Applications/curseforge.appimage
Exec=env DESKTOPINTEGRATION=1 /home/user/Applications/curseforge.appimage --no-sandbox %U
MimeType=x-scheme-handler/curseforge;x-scheme-handler/cfauth;
StartupWMClass=CurseForge
";
        let tokens = curseforge_exec_from_desktop("curseforge.desktop", desktop, |_| true).unwrap();
        let (envs, prog, args) = build_curseforge_command_parts(&tokens, "curseforge://install?addonId=1620704").unwrap();
        assert_eq!(envs, vec![("DESKTOPINTEGRATION".into(), "1".into())]);
        assert_eq!(prog, "/home/user/Applications/curseforge.appimage");
        assert_eq!(args, vec!["--no-sandbox", "curseforge://install?addonId=1620704"]);
    }

    #[test]
    fn rejects_prism_cfauth_and_missing_tryexec() {
        let prism = "\
[Desktop Entry]
Name=Prism Launcher
Exec=prismlauncher %U
MimeType=x-scheme-handler/curseforge;
StartupWMClass=PrismLauncher
";
        assert!(curseforge_exec_from_desktop("org.prismlauncher.PrismLauncher.desktop", prism, |_| true).is_none());

        let cfauth = "\
[Desktop Entry]
Name=CurseForge Auth Handler
Exec=/usr/bin/cfauth %u
MimeType=x-scheme-handler/cfauth;
";
        assert!(curseforge_exec_from_desktop("cfauth-handler.desktop", cfauth, |_| true).is_none());

        let missing = "\
[Desktop Entry]
Name=CurseForge
TryExec=/no/such/curseforge.appimage
Exec=/no/such/curseforge.appimage %U
MimeType=x-scheme-handler/curseforge;
";
        assert!(curseforge_exec_from_desktop("curseforge.desktop", missing, |_| false).is_none());
    }

    #[test]
    fn appends_uri_when_exec_has_no_placeholder() {
        let tokens = parse_desktop_exec("\"/opt/CurseForge/curseforge\" --no-sandbox");
        let (envs, prog, args) = build_curseforge_command_parts(&tokens, "curseforge://install?addonId=26886").unwrap();
        assert!(envs.is_empty());
        assert_eq!(prog, "/opt/CurseForge/curseforge");
        assert_eq!(args, vec!["--no-sandbox", "curseforge://install?addonId=26886"]);
    }
}
