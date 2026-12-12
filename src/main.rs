#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! ChatDesk — a native webview for Google Chat.
//!
//! Loads chat.google.com directly in a wry webview, keeps a tray icon with an
//! unread badge, surfaces page notifications as tray balloons, and enforces a
//! single-instance lock. Everything that can live in Rust does.

mod appearance;
mod automation;
mod memory;
mod update;

use serde_json::{json, Value};
use tao::platform::run_return::EventLoopExtRunReturn;

use std::{
    cell::RefCell,
    fs,
    net::{TcpListener, TcpStream},
    path::PathBuf,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

include!(concat!(env!("OUT_DIR"), "/icon_data.rs"));

use anyhow::{Context, Result};
#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use tao::platform::windows::WindowExtWindows;
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Icon, Window, WindowBuilder},
};
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
#[cfg(windows)]
use windows::Win32::Foundation::HWND;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::HICON;
#[cfg(windows)]
use wry::{MemoryUsageLevel, Theme, WebViewBuilderExtWindows, WebViewExtWindows};
use wry::{
    NewWindowResponse, PageLoadEvent, PermissionKind, PermissionResponse, WebContext, WebView,
    WebViewBuilder,
};

const APP_NAME: &str = "ChatDesk Web";
const START_URL: &str = "https://chat.google.com";
const WINDOW_TITLE: &str = "Google Chat";
const PROFILE_DIR: &str = "ChatDeskWeb";
const SETTINGS_FILE: &str = "settings.txt";
#[cfg(windows)]
const RUN_VALUE_NAME: &str = "ChatDesk";
const SINGLE_INSTANCE_ADDR: &str = "127.0.0.1:39147";
const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;

/// Everything ChatDesk remembers between launches: the autoboot and
/// start-hidden switches, the zoom level and the window geometry. Stored as
/// plain `key=value` lines so it stays human-readable and dependency-free.
#[derive(Clone)]
struct Settings {
    launch_at_login: bool,
    start_hidden: bool,
    zoom: f64,
    win_x: i32,
    win_y: i32,
    win_w: u32,
    win_h: u32,
    maximized: bool,
    preferences: Value,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            start_hidden: false,
            zoom: 1.0,
            win_x: i32::MIN,
            win_y: i32::MIN,
            win_w: 0,
            win_h: 0,
            maximized: false,
            preferences: json!({"theme":"google","memory":"balanced","compact":true,"cli":false,"custom":appearance::defaults()}),
        }
    }
}

impl Settings {
    fn load() -> Self {
        let mut settings = Self::default();
        let Ok(text) = fs::read_to_string(settings_path()) else {
            return settings;
        };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "launch_at_login" => settings.launch_at_login = value == "1",
                "start_hidden" => settings.start_hidden = value == "1",
                "zoom" => {
                    if let Ok(zoom) = value.parse::<f64>() {
                        if zoom.is_finite() {
                            settings.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
                        }
                    }
                }
                "win_x" => settings.win_x = value.parse().unwrap_or(i32::MIN),
                "win_y" => settings.win_y = value.parse().unwrap_or(i32::MIN),
                "win_w" => settings.win_w = value.parse().unwrap_or(0),
                "win_h" => settings.win_h = value.parse().unwrap_or(0),
                "maximized" => settings.maximized = value == "1",
                "preferences" => {
                    if let Ok(data) = serde_json::from_str(value) {
                        settings.update_preferences(data);
                    }
                }
                _ => {}
            }
        }
        settings
    }

    fn update_preferences(&mut self, data: Value) -> bool {
        let theme = data["theme"].as_str();
        let memory = data["memory"].as_str();
        if !matches!(theme, Some("google" | "ascii" | "sunset" | "custom"))
            || !matches!(memory, Some("balanced" | "sleep"))
            || !data["cli"].is_boolean()
            || !data["compact"].is_boolean()
            || (theme == Some("custom") && !appearance::valid(&data["custom"]))
        {
            return false;
        }
        let mut custom = self.preferences["custom"].clone();
        if appearance::valid(&data["custom"]) {
            custom = json!({
                "background": data["custom"]["background"], "surface": data["custom"]["surface"],
                "text": data["custom"]["text"], "accent": data["custom"]["accent"],
                "art": data["custom"]["art"].as_str().unwrap_or("")
            });
        }
        self.preferences = json!({
            "theme": theme, "memory": memory, "cli": data["cli"], "compact": data["compact"], "custom": custom
        });
        true
    }

    fn apply_appearance(&self, webview: &WebView) {
        let _ = webview.evaluate_script(&appearance::script(
            self.preferences["theme"].as_str().unwrap_or("google"),
            &self.preferences["custom"],
            self.preferences["compact"].as_bool().unwrap_or(true),
        ));
    }

    fn save(&self) -> std::io::Result<()> {
        let text = format!(
            "launch_at_login={}\nstart_hidden={}\nzoom={}\nwin_x={}\nwin_y={}\nwin_w={}\nwin_h={}\nmaximized={}\npreferences={}\n",
            self.launch_at_login as u8,
            self.start_hidden as u8,
            self.zoom,
            self.win_x,
            self.win_y,
            self.win_w,
            self.win_h,
            self.maximized as u8,
            self.preferences,
        );
        if let Some(dir) = settings_path().parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(settings_path(), text)
    }
}

/// Per-OS application data directory (without the trailing `profile` part).
fn app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(PROFILE_DIR)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
            dir.join(PROFILE_DIR)
        } else {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join(".config")
                .join(PROFILE_DIR)
        }
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("Library")
            .join("Application Support")
            .join(PROFILE_DIR)
    }
}

fn settings_path() -> PathBuf {
    app_data_dir().join(SETTINGS_FILE)
}

/// Writes (or removes) the OS login-item entry that makes ChatDesk autoboot.
/// The settings file is the source of truth and is synced to it on every
/// launch and whenever the tray switch is flipped.
#[cfg(not(windows))]
fn set_launch_at_login(on: bool) {
    #[cfg(all(unix, not(target_os = "macos")))]
    let (path, content) = {
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir)
                    .join(".config")
            })
            .join("autostart");
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        (
            dir.join("chatdesk.desktop"),
            format!("[Desktop Entry]\nType=Application\nName=ChatDesk\nExec={exe}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"),
        )
    };
    #[cfg(target_os = "macos")]
    let (path, content) = {
        let dir = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("Library")
            .join("LaunchAgents");
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        (
            dir.join("com.chatdesk.web.plist"),
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>com.chatdesk.web</string><key>ProgramArguments</key><array><string>{exe}</string></array><key>RunAtLoad</key><true/></dict></plist>\n"),
        )
    };
    if on {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&path, content);
    } else {
        let _ = fs::remove_file(&path);
    }
}

/// The `HKCU\...\Run` entry that makes Windows start ChatDesk at login.
#[cfg(windows)]
fn set_launch_at_login(on: bool) {
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ,
    };

    let wide =
        |value: &str| -> Vec<u16> { value.encode_utf16().chain(std::iter::once(0)).collect() };

    unsafe {
        let mut key = HKEY::default();
        if on {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let command = format!("\"{}\"", exe.display());
            if RegCreateKeyW(
                HKEY_CURRENT_USER,
                w!("Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Run"),
                &mut key,
            )
            .is_ok()
            {
                let bytes = wide(&command);
                let bytes =
                    std::slice::from_raw_parts(bytes.as_ptr() as *const u8, bytes.len() * 2);
                let _ = RegSetValueExW(
                    key,
                    &HSTRING::from(RUN_VALUE_NAME),
                    None,
                    REG_SZ,
                    Some(bytes),
                );
                let _ = RegCloseKey(key);
            }
        } else if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Run"),
            None,
            KEY_SET_VALUE,
            &mut key,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(key, &HSTRING::from(RUN_VALUE_NAME));
            let _ = RegCloseKey(key);
        }
    }
}

/// True once the chat page has finished loading.
static CLI_ENABLED: AtomicBool = AtomicBool::new(false);
static CHAT_LOADED: AtomicBool = AtomicBool::new(false);
/// True when the app is exiting only in order to restart itself (Reset App
/// Data), so main() joins the single-instance thread and respawns afterwards.
static UPDATE_RESTART: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static RESTARTING: AtomicBool = AtomicBool::new(false);

/// Preserve WebView2's default isolation and renderer limits.
#[cfg(windows)]
fn browser_args() -> String {
    let mut args = "--no-first-run --disable-features=msWebOOUI,msPdfOOUI".to_owned();
    if std::env::var_os("CHATDESK_WEB_SOFTWARE_RENDERING").is_some_and(|v| v != "0") {
        args.push_str(" --disable-gpu");
    }
    args
}

/// Google Chat re-raises notifications for already-pending messages right
/// after it loads. Anything arriving this soon after a load is not ballooned.
const NOTIFY_GRACE_SECS: u64 = 20;

/// How long the window may sit unfocused before the engine is asked to drop
/// caches (MemoryUsageLevel::Low).
const IDLE_TRIM_SECS: u64 = 15;

const EDGE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/157.0.0.0 Safari/537.36 Edg/157.0.0.0";

const PAGE_BRIDGE: &str = include_str!("page_bridge.js");

#[derive(Debug)]
enum UnreadUpdate {
    Title(u32),
    AppBadge(u32),
    Notification,
    AcknowledgeNotification,
}

#[derive(Default)]
struct UnreadBadge {
    title: u32,
    app_badge: u32,
    notification_pending: bool,
}

impl UnreadBadge {
    fn update(&mut self, update: UnreadUpdate) {
        match update {
            UnreadUpdate::Title(count) => {
                if self.title > 0 && count == 0 {
                    self.notification_pending = false;
                }
                self.title = count;
            }
            UnreadUpdate::AppBadge(count) => {
                self.app_badge = count;
                if count == 0 {
                    self.notification_pending = false;
                }
            }
            UnreadUpdate::Notification => self.notification_pending = true,
            UnreadUpdate::AcknowledgeNotification => self.notification_pending = false,
        }
    }

    fn count(&self) -> u32 {
        self.title
            .max(self.app_badge)
            .max(u32::from(self.notification_pending))
            .min(99)
    }
}

#[cfg(test)]
mod unread_badge_tests {
    use super::{UnreadBadge, UnreadUpdate::*};

    #[test]
    fn focusing_keeps_reported_unread_until_chat_clears_it() {
        let mut badge = UnreadBadge::default();
        badge.update(Title(3));
        badge.update(AppBadge(2));
        badge.update(Notification);
        badge.update(AcknowledgeNotification);
        assert_eq!(badge.count(), 3);
        badge.update(Title(0));
        assert_eq!(badge.count(), 2);
        badge.update(AppBadge(0));
        assert_eq!(badge.count(), 0);
    }

    #[test]
    fn notification_without_a_count_stays_visible_until_acknowledged() {
        let mut badge = UnreadBadge::default();
        badge.update(Notification);
        badge.update(Title(0));
        assert_eq!(badge.count(), 1);
        badge.update(AcknowledgeNotification);
        assert_eq!(badge.count(), 0);
        badge.update(Notification);
        badge.update(AppBadge(0));
        assert_eq!(badge.count(), 0);
    }
}

#[derive(Debug)]
enum UserEvent {
    Show,
    SleepNow,
    Settings,
    SettingsReady,
    SavePreferences(Value),
    Cli(Value, Instant, std::sync::mpsc::SyncSender<Value>),
    OpenChat,
    OpenInChat(String),
    Badge(UnreadUpdate),
    Notify {
        title: String,
        body: String,
    },
    ChatLoaded,
    SelfTest,
    Quit,
    Nav(&'static str),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleLaunchAtLogin,
    ToggleStartHidden,
    OpenUpdates,
    CheckUpdates,
    UpdateChecked(Result<Option<update::Release>>),
    InstallUpdate,
    UpdateStaged(Result<tempfile::NamedTempFile>),
    ResetAppData,
}

fn main() -> Result<()> {
    let started = Instant::now();

    set_app_user_model_id();

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // Claim the single-instance port before doing any expensive work. If it is
    // taken, this launch just pokes the running instance and exits.
    let Some(listener) = claim_single_instance() else {
        return Ok(());
    };

    update::cleanup_previous();
    let settings = Settings::load();
    let cli_token = match automation::new_token() {
        Ok(token) => token,
        Err(err) => {
            eprintln!("Could not initialize ChatDesk CLI: {err}");
            String::new()
        }
    };
    CLI_ENABLED.store(settings.preferences["cli"] == true, Ordering::Release);
    set_launch_at_login(settings.launch_at_login);

    let profile = profile_dir()?;
    fs::create_dir_all(&profile)?;

    let icon = app_icon();
    let window = WindowBuilder::new()
        .with_title(WINDOW_TITLE)
        .with_visible(!settings.start_hidden)
        .with_inner_size(LogicalSize::new(1180.0, 820.0))
        .with_min_inner_size(LogicalSize::new(760.0, 520.0))
        .with_window_icon(Some(icon))
        .with_decorations(true)
        .build(&event_loop)
        .context("cannot create the application window")?;

    if settings.win_w > 0 && settings.win_h > 0 {
        window.set_inner_size(tao::dpi::PhysicalSize::new(settings.win_w, settings.win_h));
    }
    if settings.win_x != i32::MIN
        && settings.win_y != i32::MIN
        && position_on_screen(&window, settings.win_x, settings.win_y)
    {
        window.set_outer_position(tao::dpi::PhysicalPosition::new(
            settings.win_x,
            settings.win_y,
        ));
    }
    if settings.maximized {
        window.set_maximized(true);
    }

    let normal_tray_icon = tray_icon_image()?;
    let badge_tray_icon = tray_icon::Icon::from_rgba(ICON_BADGE_32.to_vec(), ICON_SIZE, ICON_SIZE)
        .context("invalid badge icon buffer")?;
    #[cfg(windows)]
    let taskbar = Taskbar {
        hwnd: HWND(window.hwnd() as *mut std::ffi::c_void),
        overlay_on: rgba_to_hicon(ICON_OVERLAY_16, OVERLAY_SIZE),
    };
    #[cfg(not(windows))]
    let taskbar = Taskbar {};

    #[cfg(windows)]
    register_app_identity();
    install_tray_handlers(&proxy);

    let tray = Rc::new(RefCell::new(None));
    let (menu, menu_handles) = build_menu(&settings)?;
    let tray_result = TrayIconBuilder::new()
        .with_icon(normal_tray_icon.clone())
        .with_tooltip(format!("{APP_NAME} — Google Chat"))
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build();
    match tray_result {
        Ok(icon) => *tray.borrow_mut() = Some(icon),
        Err(err) => {
            eprintln!("ChatDesk tray unavailable: {err}");
            window.set_visible(true);
        }
    }

    let mut engine = Engine {
        context: WebContext::new(Some(profile)),
        proxy: proxy.clone(),
        downloads: downloads_dir(),
        loaded_marker: marker_path("CHATDESK_WEB_LOADED_MARKER"),
        started,
        zoom: settings.zoom,
    };

    let start_hidden = settings.start_hidden && tray.borrow().is_some();
    let memory = memory::MemoryPolicy::from_environment();
    let webview = if memory.defer_startup(start_hidden, settings.preferences["memory"] == "sleep") {
        // In sleeping tray mode, do not start the renderer just to close it.
        // The same disk profile is used when the user (or allowed CLI) wakes it.
        None
    } else {
        match engine.build(&window, !start_hidden) {
            Ok(webview) => Some(webview),
            Err(err) => {
                fatal(&format!("ChatDesk could not start its system webview. See the README for platform dependencies.\n\n{err}"));
                return Ok(());
            }
        }
    };

    let listener_proxy = proxy.clone();
    let stop_listener = Arc::new(AtomicBool::new(false));
    let stop_flag = stop_listener.clone();
    let listener_thread = {
        let stop = stop_listener.clone();
        thread::spawn(move || {
            // Accept loop; a shutdown flag plus one self-connect lets the
            // main thread wake and join us before respawning (Reset App Data).
            while !stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        automation::serve(stream, &listener_proxy, &cli_token);
                    }
                    Err(_) => break,
                }
            }
        })
    };

    let _ = proxy.send_event(UserEvent::CheckUpdates);
    run(
        event_loop,
        window,
        engine,
        webview,
        tray,
        taskbar,
        normal_tray_icon,
        badge_tray_icon,
        started,
        Rc::new(RefCell::new(settings)),
        menu_handles,
        start_hidden,
        memory,
        stop_flag,
        Timings {
            window: marker_path("CHATDESK_WEB_WINDOW_MARKER"),
            badge: marker_path("CHATDESK_WEB_BADGE_MARKER"),
            notify: marker_path("CHATDESK_WEB_NOTIFY_MARKER"),
        },
    );

    stop_listener.store(true, Ordering::Release);
    let _ = TcpStream::connect(SINGLE_INSTANCE_ADDR);
    let _ = listener_thread.join();
    if RESTARTING.load(Ordering::Acquire) {
        let executable = UPDATE_RESTART.get().cloned().map_or_else(std::env::current_exe, Ok)?;
        std::process::Command::new(executable).spawn().context("Could not restart ChatDesk. Open it again manually.")?;
    }

    Ok(())
}

/// Everything needed to (re)create the webview. The engine is shut down while
/// the app sits in the tray and rebuilt from this on demand; the profile on
/// disk keeps the session, so no new sign-in is needed.
struct Engine {
    context: WebContext,
    proxy: EventLoopProxy<UserEvent>,
    downloads: PathBuf,
    loaded_marker: Option<PathBuf>,
    started: Instant,
    zoom: f64,
}

impl Engine {
    fn build(&mut self, window: &Window, visible: bool) -> anyhow::Result<WebView> {
        CHAT_LOADED.store(false, Ordering::Release);
        let proxy_for_ipc = self.proxy.clone();
        let popup_proxy = self.proxy.clone();
        let proxy_for_title = self.proxy.clone();
        let proxy_for_load = self.proxy.clone();
        let downloads = self.downloads.clone();
        let loaded_marker = self.loaded_marker.clone();
        let started = self.started;

        let builder = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_url(start_url())
            .with_user_agent(EDGE_UA)
            .with_visible(visible)
            .with_focused(visible)
            .with_background_color((32, 33, 36, 255))
            .with_devtools(false)
            .with_hotkeys_zoom(false)
            .with_permission_handler(|kind| match kind {
                PermissionKind::Notifications
                | PermissionKind::ClipboardRead
                | PermissionKind::Microphone
                | PermissionKind::Camera => PermissionResponse::Allow,
                _ => PermissionResponse::Default,
            })
            .with_navigation_handler(|url| {
                if nav_allowed(&url) {
                    true
                } else {
                    // Any hop off chat.google.com (Docs, Drive, Meet, news,
                    // anything shared in chat) goes to the default browser;
                    // a plain click is enough, no modifier key involved.
                    open_external(&url);
                    false
                }
            })
            .with_new_window_req_handler(move |url, _| {
                if nav_allowed(&url) && host_of(&url) == "accounts.google.com" {
                    return NewWindowResponse::Allow;
                }
                if url.starts_with("https://chat.google.com/") {
                    let _ = popup_proxy.send_event(UserEvent::OpenInChat(url));
                } else {
                    open_external(&url);
                }
                NewWindowResponse::Deny
            })
            .with_download_started_handler(move |url, path| {
                if let Some(name) = download_name(&url) {
                    *path = downloads.join(name);
                }
                true
            })
            // Unread count straight from the document title, parsed in Rust.
            .with_document_title_changed_handler(move |title| {
                let _ = proxy_for_title.send_event(UserEvent::Badge(UnreadUpdate::Title(
                    parse_unread(&title),
                )));
            })
            .with_ipc_handler(move |request| {
                let body = request.body();
                if !request
                    .uri()
                    .to_string()
                    .starts_with("https://chat.google.com/")
                    || body.len() > 1024
                {
                    return;
                }
                if body == "settings" {
                    let _ = proxy_for_ipc.send_event(UserEvent::Settings);
                } else if let Some(rest) = body.strip_prefix("notify\t") {
                    let mut parts = rest.splitn(2, '\t');
                    let title = parts.next().unwrap_or_default().to_string();
                    let text = parts.next().unwrap_or_default().to_string();
                    let _ = proxy_for_ipc.send_event(UserEvent::Notify { title, body: text });
                } else if let Some(count) =
                    body.strip_prefix("unread:").and_then(|s| s.parse().ok())
                {
                    let _ = proxy_for_ipc.send_event(UserEvent::Badge(UnreadUpdate::AppBadge(count)));
                }
            })
            .with_on_page_load_handler(move |event, url| {
                if !matches!(event, PageLoadEvent::Finished) {
                    CHAT_LOADED.store(false, Ordering::Release);
                    return;
                }
                if host_of(&url) == "chat.google.com" {
                    CHAT_LOADED.store(true, Ordering::Release);
                    let _ = proxy_for_load.send_event(UserEvent::ChatLoaded);
                }
                if !url.starts_with("http") {
                    return;
                }
                write_marker(&loaded_marker, started.elapsed());

                // Optional end-to-end self test: raise one notification inside the
                // page so the whole JS -> IPC -> tray path is exercised.
                if std::env::var_os("CHATDESK_WEB_TEST_NOTIFY").is_some() {
                    let _ = proxy_for_load.send_event(UserEvent::SelfTest);
                }
            })
            .with_initialization_script(PAGE_BRIDGE);

        // WebView2-only tuning: dark theme, no browser hotkeys, memory flags.
        #[cfg(windows)]
        let builder = builder
            .with_theme(Theme::Dark)
            .with_browser_accelerator_keys(false)
            .with_additional_browser_args(browser_args());

        let webview = build_webview(builder, window)?;
        let _ = webview.zoom(self.zoom);
        #[cfg(windows)]
        install_native_notification_hook(&webview, self.proxy.clone());
        Ok(webview)
    }
}

struct Timings {
    window: Option<PathBuf>,
    badge: Option<PathBuf>,
    notify: Option<PathBuf>,
}

/// Applies a zoom step to the live webview, remembers it for engine rebuilds,
/// and persists it so the next launch starts at the same size.
fn apply_zoom(
    webview: &Option<WebView>,
    engine: &mut Engine,
    settings: &Rc<RefCell<Settings>>,
    zoom: f64,
) {
    let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    settings.borrow_mut().zoom = zoom;
    let _ = settings.borrow().save();
    engine.zoom = zoom;
    if let Some(webview) = webview {
        let _ = webview.zoom(zoom);
    }
}

/// Writes the current window geometry to the settings file so ChatDesk opens
/// exactly where and how large you left it.
fn persist_window_state(window: &Window, settings: &Rc<RefCell<Settings>>) {
    let mut current = settings.borrow_mut();
    current.maximized = window.is_maximized();
    if let Ok(position) = window.outer_position() {
        current.win_x = position.x;
        current.win_y = position.y;
    }
    let size = window.inner_size();
    current.win_w = size.width;
    current.win_h = size.height;
    let _ = current.save();
}

fn build_webview(builder: WebViewBuilder<'_>, window: &Window) -> Result<WebView> {
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        Ok(builder.build_gtk(
            window
                .default_vbox()
                .context("missing GTK window container")?,
        )?)
    }
    #[cfg(not(target_os = "linux"))]
    Ok(builder.build(window)?)
}

fn settings_window(
    target: &tao::event_loop::EventLoopWindowTarget<UserEvent>,
    proxy: EventLoopProxy<UserEvent>,
) -> Result<(WebView, Window)> {
    let window = WindowBuilder::new()
        .with_title("ChatDesk Settings")
        .with_inner_size(LogicalSize::new(560.0, 650.0))
        .build(target)?;
    let loaded = proxy.clone();
    let builder = WebViewBuilder::new()
        .with_html(include_str!("settings.html"))
        .with_navigation_handler(|url| url == "about:blank" || url.starts_with("data:text/html"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_ipc_handler(move |request| {
            let event = match request.body().as_str() {
                "check-update" => UserEvent::CheckUpdates,
                "install-update" => UserEvent::InstallUpdate,
                body if body.len() <= 8192 => {
                    let Ok(data) = serde_json::from_str(body) else { return; };
                    UserEvent::SavePreferences(data)
                }
                _ => return,
            };
            let _ = proxy.send_event(event);
        })
        .with_on_page_load_handler(move |event, _| {
            if matches!(event, PageLoadEvent::Finished) {
                let _ = loaded.send_event(UserEvent::SettingsReady);
            }
        });
    let view = build_webview(builder, &window)?;
    Ok((view, window))
}

#[derive(Default)]
struct UpdatePanel {
    status: String,
    release: Option<update::Release>,
    busy: bool,
}

impl UpdatePanel {
    fn render(&self, settings: &Option<(WebView, Window)>) {
        if let Some((view, _)) = settings {
            let _ = view.evaluate_script(&format!(
                "showUpdate({}, {}, {}, {})",
                json!(env!("CARGO_PKG_VERSION")),
                json!(self.status),
                self.release.is_some(),
                self.busy
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    mut event_loop: tao::event_loop::EventLoop<UserEvent>,
    window: Window,
    mut engine: Engine,
    mut webview: Option<WebView>,
    tray: Rc<RefCell<Option<TrayIcon>>>,
    taskbar: Taskbar,
    normal_tray_icon: tray_icon::Icon,
    badge_tray_icon: tray_icon::Icon,
    started: Instant,
    settings: Rc<RefCell<Settings>>,
    menu: MenuHandles,
    start_hidden: bool,
    memory: memory::MemoryPolicy,
    stop_flag: Arc<AtomicBool>,
    markers: Timings,
) {
    let mut window_painted = false;
    let mut focused = false;
    let mut unread_badge = UnreadBadge::default();
    let mut displayed_badge = 0;
    let mut last_notification: Option<(String, Instant)> = None;
    let mut preferences_window: Option<(WebView, Window)> = None;
    let mut updater = UpdatePanel::default();
    let idle_trim_after = Duration::from_secs(IDLE_TRIM_SECS);
    // When the window was closed to the tray (engine shutdown pending).
    let mut hidden_since: Option<Instant> = None;
    // A tray-only sleep never changes the user's saved memory setting.
    let mut manual_sleep = false;
    let mut cli_awake_until: Option<Instant> = None;
    // When the visible window lost focus (cache trim pending).
    let mut unfocused_since: Option<Instant> = None;
    // Whether the engine is currently at MemoryUsageLevel::Low.
    let mut trimmed = false;
    // When chat.google.com last finished loading (for the notification grace).
    let mut chat_loaded_at: Option<Instant> = None;

    if start_hidden {
        window.set_visible(false);
        if let Some(webview) = &webview {
            let _ = webview.set_visible(false);
            set_engine_memory_level(webview, true);
        }
        trimmed = webview.is_some();
        hidden_since = webview.as_ref().map(|_| Instant::now());
    }

    event_loop.run_return(move |event, target, control_flow| {
        if !window_painted {
            window_painted = true;
            write_marker(&markers.window, started.elapsed());
        }

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                window_id,
                ..
            } if window_id == window.id() => {
                if tray.borrow().is_none() {
                    persist_window_state(&window, &settings);
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                focused = false;
                persist_window_state(&window, &settings);
                window.set_visible(false);
                if let Some(webview) = &webview {
                    // Hidden controller: no painting, GPU tiles released.
                    let _ = webview.set_visible(false);
                    set_engine_memory_level(webview, true);
                }
                trimmed = true;
                unfocused_since = None;
                hidden_since = Some(Instant::now());
                cli_awake_until = None;
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(true),
                window_id,
                ..
            } if window_id == window.id() => {
                focused = true;
                unfocused_since = None;
                if trimmed {
                    trimmed = false;
                    if let Some(webview) = &webview {
                        set_engine_memory_level(webview, false);
                    }
                }
                unread_badge.update(UnreadUpdate::AcknowledgeNotification);
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(false),
                window_id,
                ..
            } if window_id == window.id() => {
                focused = false;
                if hidden_since.is_none() && webview.is_some() && !trimmed {
                    unfocused_since = Some(Instant::now());
                }
            }
            Event::UserEvent(UserEvent::SleepNow)
                if tray.borrow().is_some() && preferences_window.is_none() =>
            {
                if window.is_visible() {
                    persist_window_state(&window, &settings);
                    window.set_visible(false);
                }
                focused = false;
                manual_sleep = true;
                hidden_since = None;
                cli_awake_until = None;
                unfocused_since = None;
                unload_engine(&mut webview);
                trimmed = false;
            }
            Event::UserEvent(UserEvent::Show) => {
                manual_sleep = false;
                cli_awake_until = None;
                hidden_since = None;
                unfocused_since = None;
                if webview.is_none() {
                    match engine.build(&window, true) {
                        Ok(rebuilt) => webview = Some(rebuilt),
                        Err(err) => {
                            fatal(&format!("Could not restart the web engine: {err}"));
                            return;
                        }
                    }
                }
                if let Some(webview) = &webview {
                    set_engine_memory_level(webview, false);
                    let _ = webview.set_visible(true);
                }
                trimmed = false;
                window.set_minimized(false);
                window.set_visible(true);
                window.set_focus();
            }
            Event::UserEvent(UserEvent::Badge(update)) => {
                unread_badge.update(update);
            }
            Event::UserEvent(UserEvent::Notify { title, body }) => {
                // Collapse duplicates raised by the page and the service worker.
                let key = format!("{title}\u{1}{body}");
                let duplicate = last_notification
                    .as_ref()
                    .is_some_and(|(last, at)| *last == key && at.elapsed() < Duration::from_secs(3));
                last_notification = Some((key, Instant::now()));

                let hidden = !focused;
                // The self-test hook raises a balloon even while focused so the
                // tray path can be verified without touching the UI.
                let self_test = std::env::var_os("CHATDESK_WEB_TEST_NOTIFY").is_some();
                // Replays of already-pending messages right after (re)load are
                // not news; the unread badge still covers them.
                let replay = chat_loaded_at.is_none_or(|at| {
                    at.elapsed() < Duration::from_secs(NOTIFY_GRACE_SECS)
                });
                let mut shown = false;
                if self_test || (hidden && !duplicate && !replay) {
                    shown = show_tray_balloon(&title, &body);
                }
                if hidden && !duplicate {
                    unread_badge.update(UnreadUpdate::Notification);
                }
                if let Some(path) = &markers.notify {
                    let badge_count = unread_badge.count();
                    let _ = fs::write(
                        path,
                        format!("balloon={shown} hidden={hidden} badge={badge_count} title={title}\n"),
                    );
                }
            }
            Event::UserEvent(UserEvent::ChatLoaded) => {
                chat_loaded_at = Some(Instant::now());
                if let Some(webview) = &webview {
                    settings.borrow().apply_appearance(webview);
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                preferences_window.take();
                menu.sleep.set_enabled(true);
            }
            Event::UserEvent(UserEvent::Settings | UserEvent::OpenUpdates) => {
                if matches!(event, Event::UserEvent(UserEvent::OpenUpdates)) && !updater.busy && updater.release.is_none() {
                    let _ = engine.proxy.send_event(UserEvent::CheckUpdates);
                }
                if let Some((_, window)) = &preferences_window {
                    window.set_focus();
                } else {
                    match settings_window(target, engine.proxy.clone()) {
                        Ok(view) => {
                            preferences_window = Some(view);
                            menu.sleep.set_enabled(false);
                        }
                        Err(err) => eprintln!("Cannot open ChatDesk Settings: {err}"),
                    }
                }
            }
            Event::UserEvent(UserEvent::SettingsReady) => {
                if let Some((view, _)) = &preferences_window {
                    let _ = view.evaluate_script(&format!("loadSettings({})", settings.borrow().preferences));
                    updater.render(&preferences_window);
                }
            }
            Event::UserEvent(UserEvent::SavePreferences(data)) => {
                if let Some((view, _)) = &preferences_window {
                    let mut next = settings.borrow().clone();
                    let status = if !next.update_preferences(data) {
                        "Check the selected theme and its colors."
                    } else if next.save().is_err() {
                        "Could not save settings."
                    } else {
                        CLI_ENABLED.store(next.preferences["cli"] == true, Ordering::Release);
                        if let Some(webview) = &webview {
                            next.apply_appearance(webview);
                        }
                        let start_hidden_engine = webview.is_none()
                            && !manual_sleep
                            && !window.is_visible()
                            && !memory.defer_startup(true, next.preferences["memory"] == "sleep");
                        *settings.borrow_mut() = next;
                        if start_hidden_engine {
                            match engine.build(&window, false) {
                                Ok(rebuilt) => {
                                    set_engine_memory_level(&rebuilt, true);
                                    webview = Some(rebuilt);
                                    hidden_since = Some(Instant::now());
                                    trimmed = true;
                                    "Settings applied."
                                }
                                Err(err) => {
                                    eprintln!("Cannot wake ChatDesk for notifications: {err}");
                                    "Settings saved, but Chat could not start. Try Show Google Chat."
                                }
                            }
                        } else {
                            "Settings applied."
                        }
                    };
                    let _ = view.evaluate_script(&format!("el('status').textContent = {}", json!(status)));
                }
            }
            Event::UserEvent(UserEvent::Cli(data, deadline, reply)) => {
                if Instant::now() >= deadline || !CLI_ENABLED.load(Ordering::Acquire) {
                    let _ = reply.send(json!({"error":"CLI request expired or is disabled."}));
                } else if let Some(script) = automation::script(&data) {
                    let was_hidden = !window.is_visible();
                    if was_hidden {
                        let now = Instant::now();
                        hidden_since = Some(now);
                        // Leave enough time to load and to answer an opted-in CLI
                        // request, even with an aggressive teardown override.
                        cli_awake_until = Some(now + memory::CLI_WAKE_GRACE);
                    }
                    if webview.is_none() {
                        webview = engine.build(&window, !was_hidden).ok();
                        if was_hidden {
                            if let Some(view) = &webview {
                                set_engine_memory_level(view, true);
                                trimmed = true;
                            } else {
                                hidden_since = None;
                            }
                        }
                    }
                    if !CHAT_LOADED.load(Ordering::Acquire) {
                        let _ = reply.send(json!({"error":"Chat is loading or needs sign-in. Run status again after Chat loads."}));
                    } else if let Some(webview) = &webview {
                        let callback = reply.clone();
                        if webview.evaluate_script_with_callback(&script, move |value| {
                            let result = serde_json::from_str::<Value>(&value).ok().filter(Value::is_object)
                                .unwrap_or_else(|| json!({"error":"Chat returned no usable result. Check Chat before retrying a send."}));
                            let _ = callback.send(result);
                        }).is_err() {
                            let _ = reply.send(json!({"error":"Could not access the Google Chat window."}));
                        }
                    }
                } else {
                    let _ = reply.send(json!({"error":"Invalid command, conversation ID, or message."}));
                }
            }
            Event::UserEvent(UserEvent::OpenInChat(url)) => {
                if let Some(webview) = &webview {
                    let _ = webview.load_url(&url);
                }
            }
            Event::UserEvent(UserEvent::SelfTest) => {
                // Fires a page notification; the injected bridge turns it into an
                // IPC message, exactly like a real incoming chat message.
                if let Some(webview) = &webview {
                    let _ = webview.evaluate_script(
                        "try { new Notification('ChatDesk self-test', \
                         { body: 'Tray notifications are working.' }); } catch (e) {}",
                    );
                }
            }
            Event::UserEvent(UserEvent::OpenChat) => {
                let _ = open::that(start_url());
            }
            Event::UserEvent(UserEvent::Nav(script)) => {
                if let Some(webview) = &webview {
                    let _ = webview.evaluate_script(script);
                }
            }
            Event::UserEvent(UserEvent::ZoomIn) => {
                let next = (settings.borrow().zoom * 1.1).min(MAX_ZOOM);
                apply_zoom(&webview, &mut engine, &settings, next);
            }
            Event::UserEvent(UserEvent::ZoomOut) => {
                let next = (settings.borrow().zoom / 1.1).max(MIN_ZOOM);
                apply_zoom(&webview, &mut engine, &settings, next);
            }
            Event::UserEvent(UserEvent::ZoomReset) => {
                apply_zoom(&webview, &mut engine, &settings, 1.0);
            }
            Event::UserEvent(UserEvent::ToggleLaunchAtLogin) => {
                let mut current = settings.borrow_mut();
                current.launch_at_login = !current.launch_at_login;
                set_launch_at_login(current.launch_at_login);
                menu.launch.set_checked(current.launch_at_login);
                let _ = current.save();
            }
            Event::UserEvent(UserEvent::ToggleStartHidden) => {
                let mut current = settings.borrow_mut();
                current.start_hidden = !current.start_hidden;
                menu.hidden.set_checked(current.start_hidden);
                let _ = current.save();
            }
            Event::UserEvent(UserEvent::CheckUpdates) if !updater.busy => {
                updater.busy = true;
                updater.release = None;
                updater.status = "Checking GitHub Releases…".into();
                updater.render(&preferences_window);
                let proxy = engine.proxy.clone();
                thread::spawn(move || {
                    let _ = proxy.send_event(UserEvent::UpdateChecked(update::check()));
                });
            }
            Event::UserEvent(UserEvent::UpdateChecked(result)) => {
                updater.busy = false;
                updater.status = match result {
                    Ok(Some(release)) => {
                        let status = format!("ChatDesk v{} is available.", release.version);
                        updater.release = Some(release);
                        menu.updates.set_text("Install update…");
                        status
                    }
                    Ok(None) => {
                        menu.updates.set_text("Check for updates…");
                        "ChatDesk is up to date.".into()
                    }
                    Err(err) => {
                        menu.updates.set_text("Check for updates…");
                        format!("{err:#}")
                    }
                };
                updater.render(&preferences_window);
            }
            Event::UserEvent(UserEvent::InstallUpdate) if !updater.busy => {
                if let Some(release) = updater.release.clone() {
                    updater.busy = true;
                    updater.status = format!("Downloading and verifying v{}…", release.version);
                    updater.render(&preferences_window);
                    let proxy = engine.proxy.clone();
                    thread::spawn(move || {
                        let _ = proxy.send_event(UserEvent::UpdateStaged(update::stage(&release)));
                    });
                }
            }
            Event::UserEvent(UserEvent::UpdateStaged(result)) => {
                match result.and_then(update::install) {
                    Ok(exe) => {
                        let _ = UPDATE_RESTART.set(exe);
                        RESTARTING.store(true, Ordering::Release);
                        persist_window_state(&window, &settings);
                        *control_flow = ControlFlow::Exit;
                        return;
                    }
                    Err(err) => {
                        updater.busy = false;
                        updater.status = format!("{err:#}");
                        updater.render(&preferences_window);
                    }
                }
            }
            Event::UserEvent(UserEvent::ResetAppData) => {
                // Drop the engine, wait for its browser process to release the
                // profile files, wipe the profile, then restart ourselves.
                #[cfg(windows)]
                let browser = webview.as_ref().and_then(browser_process_handle);
                webview.take();
                #[cfg(windows)]
                if let Some(handle) = browser {
                    wait_for_handle(handle, Duration::from_secs(5));
                }
                set_launch_at_login(false);
                if let Ok(profile) = profile_dir() {
                    if let Err(err) = fs::remove_dir_all(profile) {
                        if err.kind() != std::io::ErrorKind::NotFound {
                            eprintln!("Could not remove ChatDesk profile: {err}");
                        }
                    }
                }
                let _ = Settings::default().save();
                // Wake and stop the single-instance listener so the restarted
                // process can claim the port instead of poking our corpse.
                RESTARTING.store(true, Ordering::Release);
                stop_flag.store(true, Ordering::Release);
                let _ = TcpStream::connect(SINGLE_INSTANCE_ADDR);
                *control_flow = ControlFlow::Exit;
                return;
            }
            Event::UserEvent(UserEvent::Quit) => {
                persist_window_state(&window, &settings);
                *control_flow = ControlFlow::Exit;
                return;
            }
            _ => {}
        }

        let badge_count = unread_badge.count();
        if badge_count != displayed_badge {
            displayed_badge = badge_count;
            apply_badge(
                badge_count,
                &tray,
                &window,
                &taskbar,
                &normal_tray_icon,
                &badge_tray_icon,
            );
            if badge_count > 0 {
                write_marker(&markers.badge, started.elapsed());
            }
        }

        // Timers: drop caches after a stretch of being unfocused, and shut the
        // whole engine down once it has sat in the tray long enough.
        let now = Instant::now();
        let mut wake: Option<Instant> = None;

        if let Some(since) = unfocused_since {
            let due = since + idle_trim_after;
            if now >= due {
                unfocused_since = None;
                if !trimmed {
                    trimmed = true;
                    if let Some(webview) = &webview {
                        set_engine_memory_level(webview, true);
                    }
                }
            } else {
                wake = Some(due);
            }
        }

        let sleep_selected = settings.borrow().preferences["memory"] == "sleep";
        if let Some(due) = memory.deadline(hidden_since, sleep_selected, manual_sleep, cli_awake_until) {
            if now >= due {
                hidden_since = None;
                cli_awake_until = None;
                unload_engine(&mut webview);
                trimmed = false;
            } else {
                wake = Some(wake.map_or(due, |w| w.min(due)));
            }
        }

        *control_flow = match wake {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        };
    });
}

fn unload_engine(webview: &mut Option<WebView>) {
    CHAT_LOADED.store(false, Ordering::Release);
    if let Some(view) = webview.take() {
        // Closing the last controller lets its WebView2 processes exit.
        drop(view);
        #[cfg(windows)]
        trim_own_working_set();
    }
}

/// Opens a waitable handle to the WebView2 browser process behind this
/// webview, so a reset can wait for the profile files to be released.
#[cfg(windows)]
fn browser_process_handle(webview: &WebView) -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};

    let mut pid = 0u32;
    unsafe {
        if webview.webview().BrowserProcessId(&mut pid).is_err() || pid == 0 {
            return None;
        }
        OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok()
    }
}

/// Waits up to `timeout` for a process handle to signal (exit).
#[cfg(windows)]
fn wait_for_handle(handle: windows::Win32::Foundation::HANDLE, timeout: Duration) {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::WaitForSingleObject;

    unsafe {
        if WaitForSingleObject(handle, timeout.as_millis() as u32) == WAIT_OBJECT_0 {
            let _ = CloseHandle(handle);
        }
    }
}

/// Hands this process's idle pages back to Windows.
#[cfg(windows)]
fn trim_own_working_set() {
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Registers a display name and icon for our AppUserModelID. Without this,
/// Windows has no identity to show on ChatDesk's tray notifications and can
/// present them under the wrong app.
#[cfg(windows)]
fn register_app_identity() {
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, REG_SZ,
    };

    let Some(root) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return;
    };
    let icon_path = root.join(PROFILE_DIR).join("chatdesk.ico");
    if !icon_path.exists() {
        let _ = fs::write(&icon_path, ico_bytes(ICON_RGBA_32, ICON_SIZE));
    }

    let set = |key: HKEY, name: &HSTRING, value: &str| {
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes =
            unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
        unsafe {
            let _ = RegSetValueExW(key, name, None, REG_SZ, Some(bytes));
        }
    };

    unsafe {
        let mut key = HKEY::default();
        if RegCreateKeyW(
            HKEY_CURRENT_USER,
            w!("Software\\Classes\\AppUserModelId\\ChatDesk.ChatDeskWeb"),
            &mut key,
        )
        .is_ok()
        {
            set(key, &HSTRING::from("DisplayName"), "ChatDesk (Google Chat)");
            set(key, &HSTRING::from("IconUri"), &icon_path.to_string_lossy());
            let _ = RegCloseKey(key);
        }
    }
}

/// A single-image 32bpp .ico built from straight RGBA bytes.
#[cfg(windows)]
fn ico_bytes(rgba: &[u8], size: u32) -> Vec<u8> {
    let pixels = (size * size * 4) as usize;
    let mask_row = (size.div_ceil(32) * 4) as usize;
    let image_len = 40 + pixels + mask_row * size as usize;
    let mut out = Vec::with_capacity(22 + image_len);
    // ICONDIR + one ICONDIRENTRY.
    out.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    out.extend_from_slice(&[size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
    out.extend_from_slice(&(image_len as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    // BITMAPINFOHEADER (height doubled for the AND mask).
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    // BGRA rows, bottom-up.
    for y in (0..size as usize).rev() {
        for x in 0..size as usize {
            let i = (y * size as usize + x) * 4;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    out.resize(22 + image_len, 0);
    out
}

/// Tray menu items whose checked state is toggled at runtime.
struct MenuHandles {
    sleep: MenuItem,
    launch: Rc<CheckMenuItem>,
    hidden: Rc<CheckMenuItem>,
    updates: MenuItem,
}

fn build_menu(settings: &Settings) -> Result<(Menu, MenuHandles)> {
    let accel = || None::<tray_icon::menu::accelerator::Accelerator>;
    let show = MenuItem::with_id("show", "Show Google Chat", true, accel());
    let settings_item = MenuItem::with_id("settings", "Settings", true, accel());
    let sleep = MenuItem::with_id("sleep", "Sleep now (pause notifications)", true, accel());
    let back = MenuItem::with_id("back", "Back", true, accel());
    let forward = MenuItem::with_id("fwd", "Forward", true, accel());
    let reload = MenuItem::with_id("reload", "Reload", true, accel());
    let home = MenuItem::with_id("home", "Back to Chat", true, accel());
    let zoom_in = MenuItem::with_id("zoomin", "Zoom in", true, accel());
    let zoom_out = MenuItem::with_id("zoomout", "Zoom out", true, accel());
    let zoom_reset = MenuItem::with_id("zoomreset", "Actual size", true, accel());
    let launch = Rc::new(CheckMenuItem::with_id(
        "autolaunch",
        "Start at login",
        true,
        settings.launch_at_login,
        accel(),
    ));
    let hidden = Rc::new(CheckMenuItem::with_id(
        "starthidden",
        "Start hidden in tray",
        true,
        settings.start_hidden,
        accel(),
    ));
    let updates = MenuItem::with_id("updates", "Check for updates", true, accel());
    let reset = MenuItem::with_id("reset", "Reset app data", true, accel());
    let browser = MenuItem::with_id("browser", "Open in default browser", true, accel());
    let quit = MenuItem::with_id("quit", "Quit ChatDesk", true, accel());
    let menu = Menu::with_items(&[
        &show,
        &settings_item,
        &sleep,
        &PredefinedMenuItem::separator(),
        &back,
        &forward,
        &reload,
        &home,
        &PredefinedMenuItem::separator(),
        &zoom_in,
        &zoom_out,
        &zoom_reset,
        &PredefinedMenuItem::separator(),
        &*launch,
        &*hidden,
        &PredefinedMenuItem::separator(),
        &updates,
        &reset,
        &browser,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?;
    Ok((menu, MenuHandles { sleep, launch, hidden, updates }))
}

/// Wires the tray menu and click handlers to the event loop.
fn install_tray_handlers(proxy: &EventLoopProxy<UserEvent>) {
    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let message = match event.id().as_ref() {
            "show" => UserEvent::Show,
            "settings" => UserEvent::Settings,
            "sleep" => UserEvent::SleepNow,
            "back" => UserEvent::Nav("history.back()"),
            "fwd" => UserEvent::Nav("history.forward()"),
            "reload" => UserEvent::Nav("location.reload()"),
            "home" => UserEvent::Nav("location.assign('https://chat.google.com/')"),
            "zoomin" => UserEvent::ZoomIn,
            "zoomout" => UserEvent::ZoomOut,
            "zoomreset" => UserEvent::ZoomReset,
            "autolaunch" => UserEvent::ToggleLaunchAtLogin,
            "starthidden" => UserEvent::ToggleStartHidden,
            "updates" => UserEvent::OpenUpdates,
            "reset" => UserEvent::ResetAppData,
            "browser" => UserEvent::OpenChat,
            "quit" => UserEvent::Quit,
            _ => return,
        };
        let _ = menu_proxy.send_event(message);
    }));

    let click_proxy = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let _ = click_proxy.send_event(UserEvent::Show);
        }
    }));
}

/// Hooks WebView2's own notification event. This sees page *and* service-worker
/// notifications, so the tray stays correct even when the page does not route
/// them through `window.Notification`. Returns silently on older runtimes or
/// when the runtime does not expose the event.
#[cfg(windows)]
fn install_native_notification_hook(webview: &WebView, proxy: EventLoopProxy<UserEvent>) {
    use windows::core::{Interface, PWSTR};

    let Ok(core) = webview
        .webview()
        .cast::<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_24>()
    else {
        return;
    };

    let handler = webview2_com::NotificationReceivedEventHandler::create(Box::new(
        move |_sender: Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2>,
              args: Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2NotificationReceivedEventArgs>| {
            let Some(args) = args else {
                return Ok(());
            };
            let Ok(notification) = (unsafe { args.Notification() }) else {
                return Ok(());
            };

            let mut title = PWSTR::null();
            let mut body = PWSTR::null();
            unsafe {
                let _ = notification.Title(&mut title);
                let _ = notification.Body(&mut body);
                // ChatDesk renders this in the tray, so drop WebView2's own toast.
                let _ = args.SetHandled(true);
            }
            let title = take_wide(title);
            let body = take_wide(body);
            let _ = proxy.send_event(UserEvent::Notify { title, body });
            Ok(())
        },
    ));

    let mut token = 0i64;
    unsafe {
        let _ = core.add_NotificationReceived(&handler, &mut token);
    }
}

/// Copies and frees a COM-allocated wide string.
#[cfg(windows)]
fn take_wide(value: windows::core::PWSTR) -> String {
    if value.is_null() {
        return String::new();
    }
    let text = unsafe { value.to_string() }.unwrap_or_default();
    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(value.0 as *const c_void)) };
    text
}

/// Asks the engine to drop caches (Windows WebView2 memory-usage level).
#[cfg(windows)]
fn set_engine_memory_level(webview: &WebView, low: bool) {
    let _ = webview.set_memory_usage_level(if low {
        MemoryUsageLevel::Low
    } else {
        MemoryUsageLevel::Normal
    });
}

#[cfg(not(windows))]
fn set_engine_memory_level(_webview: &WebView, _low: bool) {}

/// The Windows taskbar handle + overlay icon; empty on other platforms.
struct Taskbar {
    #[cfg(windows)]
    hwnd: HWND,
    #[cfg(windows)]
    overlay_on: Option<HICON>,
}

/// Composes the normal app icon with a red badge circle and the unread count
/// in white digits — the messenger-style tray counter on Windows. Counts
/// above 99 are shown as 99.
#[cfg(windows)]
fn unread_tray_icon(unread: u32) -> Option<tray_icon::Icon> {
    let size = ICON_SIZE as i32;
    let mut rgba = ICON_RGBA_32.to_vec();
    let s = ICON_SIZE as f32;
    let (cx, cy, r) = (s * 0.70, s * 0.70, s * 0.27);

    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            if d > r {
                continue;
            }
            let px = if d > r - s * 0.05 {
                (255, 255, 255, 255)
            } else {
                (234, 67, 53, 255)
            };
            let i = (y * size + x) as usize * 4;
            rgba[i] = px.0;
            rgba[i + 1] = px.1;
            rgba[i + 2] = px.2;
            rgba[i + 3] = px.3;
        }
    }

    let text = unread.min(99).to_string();
    let scale = 2i32;
    let width = text.len() as i32 * 4 - 1;
    let ox = cx as i32 - width * scale / 2 + 1;
    let oy = cy as i32 - 5;
    for (gi, digit) in text.bytes().enumerate() {
        let glyph = DIGIT_GLYPHS[(digit - b'0') as usize];
        for gy in 0..5usize {
            for gx in 0..3usize {
                if glyph[gy * 3 + gx] == 0 {
                    continue;
                }
                for sy in 0..scale {
                    for sx in 0..scale {
                        let px = ox + gi as i32 * 4 + gx as i32 * scale + sx;
                        let py = oy + gy as i32 * scale + sy;
                        if !(0..size).contains(&px) || !(0..size).contains(&py) {
                            continue;
                        }
                        let i = (py * size + px) as usize * 4;
                        rgba[i] = 255;
                        rgba[i + 1] = 255;
                        rgba[i + 2] = 255;
                        rgba[i + 3] = 255;
                    }
                }
            }
        }
    }

    tray_icon::Icon::from_rgba(rgba, ICON_SIZE, ICON_SIZE).ok()
}

/// Applies the tray icon, tooltip, window title and taskbar overlay at once.
fn apply_badge(
    unread: u32,
    tray: &Rc<RefCell<Option<TrayIcon>>>,
    window: &Window,
    taskbar: &Taskbar,
    normal_icon: &tray_icon::Icon,
    badge_icon: &tray_icon::Icon,
) {
    #[cfg(not(windows))]
    let _ = taskbar;
    let on = unread > 0;
    let icon = if unread == 0 {
        normal_icon.clone()
    } else {
        #[cfg(windows)]
        {
            unread_tray_icon(unread).unwrap_or_else(|| badge_icon.clone())
        }
        #[cfg(not(windows))]
        {
            badge_icon.clone()
        }
    };
    if let Some(tray_icon) = tray.borrow().as_ref() {
        let _ = tray_icon.set_icon(Some(icon));
        let _ = tray_icon.set_tooltip(Some(if unread > 0 {
            format!(
                "{APP_NAME} — {unread} new message{}",
                if unread == 1 { "" } else { "s" }
            )
        } else {
            format!("{APP_NAME} — Google Chat")
        }));
    }
    let title = if on {
        format!("• {WINDOW_TITLE}")
    } else {
        WINDOW_TITLE.to_string()
    };
    window.set_title(&title);
    #[cfg(target_os = "linux")]
    window.set_window_icon(Some(if on {
        Icon::from_rgba(ICON_BADGE_32.to_vec(), ICON_SIZE, ICON_SIZE).expect("valid badge icon buffer")
    } else {
        app_icon()
    }));
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::WindowExtMacOS;
        window.set_badge_label(on.then(|| unread.to_string()));
    }
    #[cfg(windows)]
    {
        let overlay = if on {
            taskbar.overlay_on.unwrap_or(HICON(std::ptr::null_mut()))
        } else {
            HICON(std::ptr::null_mut())
        };
        set_taskbar_overlay(taskbar.hwnd, overlay);
    }
}

/// True when the saved window position lands on a currently attached monitor,
/// so a restored window can never appear off-screen after a display change.
fn position_on_screen(window: &Window, x: i32, y: i32) -> bool {
    window.available_monitors().any(|monitor| {
        let origin = monitor.position();
        let size = monitor.size();
        x >= origin.x
            && y >= origin.y
            && x < origin.x + size.width as i32
            && y < origin.y + size.height as i32
    })
}

/// Pulls a leading "(N)" unread count out of the document title.
fn parse_unread(title: &str) -> u32 {
    let bytes = title.as_bytes();
    for (i, byte) in bytes.iter().enumerate() {
        if *byte != b'(' {
            continue;
        }
        let digits: String = bytes[i + 1..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .map(|b| *b as char)
            .collect();
        if !digits.is_empty() && bytes.get(i + 1 + digits.len()) == Some(&b')') {
            return digits.parse().unwrap_or(0);
        }
    }
    0
}

/// Builds a 32bpp HICON from straight RGBA bytes.
#[cfg(windows)]
#[cfg(windows)]
fn rgba_to_hicon(rgba: &[u8], size: u32) -> Option<HICON> {
    use std::mem::zeroed;
    use std::slice;
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, BITMAPINFO,
        BITMAPV5HEADER, BI_BITFIELDS, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.0.is_null() {
            return None;
        }

        let mut bmi: BITMAPV5HEADER = zeroed();
        bmi.bV5Size = std::mem::size_of::<BITMAPV5HEADER>() as u32;
        bmi.bV5Width = size as i32;
        bmi.bV5Height = -(size as i32);
        bmi.bV5Planes = 1;
        bmi.bV5BitCount = 32;
        bmi.bV5Compression = BI_BITFIELDS;
        bmi.bV5RedMask = 0x00FF_0000;
        bmi.bV5GreenMask = 0x0000_FF00;
        bmi.bV5BlueMask = 0x0000_00FF;
        bmi.bV5AlphaMask = 0xFF00_0000;

        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbm_color = match CreateDIBSection(
            Some(hdc),
            &bmi as *const _ as *const BITMAPINFO,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        ) {
            Ok(bitmap) => bitmap,
            Err(_) => {
                let _ = DeleteDC(hdc);
                return None;
            }
        };

        let dst = slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for i in 0..(size * size) as usize {
            let source = i * 4;
            dst[source] = rgba[source + 2];
            dst[source + 1] = rgba[source + 1];
            dst[source + 2] = rgba[source];
            dst[source + 3] = rgba[source + 3];
        }

        let mask_stride = (size.div_ceil(32) * 4) as usize;
        let mask_bytes = vec![0u8; mask_stride * size as usize];
        let hbm_mask = CreateBitmap(
            size as i32,
            size as i32,
            1,
            1,
            Some(mask_bytes.as_ptr() as *const c_void),
        );

        let info = ICONINFO {
            fIcon: windows::core::BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };

        let hicon = CreateIconIndirect(&info).ok();

        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
        let _ = DeleteDC(hdc);

        hicon
    }
}

/// Puts a small badge on the window's taskbar button, or clears it for a null icon.
#[cfg(windows)]
fn set_taskbar_overlay(hwnd: HWND, icon: HICON) {
    use windows::core::PCWSTR;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList};

    unsafe {
        let Ok(taskbar) =
            CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };
        let _ = taskbar.HrInit();
        let description: Vec<u16> = "New messages\0".encode_utf16().collect();
        let _ = taskbar.SetOverlayIcon(hwnd, icon, PCWSTR(description.as_ptr()));
    }
}

/// Finds the hidden window the tray-icon crate created for us (class `tray_icon_app`).
#[cfg(windows)]
fn own_tray_hwnd() -> Option<HWND> {
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetClassNameW};

    unsafe extern "system" fn callback(
        hwnd: HWND,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::core::BOOL {
        let found = &mut *(lparam.0 as *mut Option<HWND>);
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        if len > 0 && String::from_utf16_lossy(&buf[..len as usize]) == "tray_icon_app" {
            *found = Some(hwnd);
            return windows::core::BOOL(0);
        }
        windows::core::BOOL(1)
    }

    let mut found: Option<HWND> = None;
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(callback),
            windows::Win32::Foundation::LPARAM(&mut found as *mut _ as isize),
        );
    }
    found
}

#[cfg(windows)]
fn copy_wide(dst: &mut [u16], text: &str) {
    let mut i = 0;
    for unit in text.encode_utf16() {
        if i + 1 >= dst.len() {
            break;
        }
        dst[i] = unit;
        i += 1;
    }
    dst[i] = 0;
}

/// Raises a genuine notification-area balloon on our tray icon.
#[cfg(windows)]
fn show_tray_balloon(title: &str, body: &str) -> bool {
    use std::mem::size_of;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIM_MODIFY, NOTIFYICONDATAW,
    };

    let hwnd = find_tray_hwnd();
    let Some(hwnd) = hwnd else {
        return false;
    };

    let title = if title.trim().is_empty() {
        "Google Chat"
    } else {
        title
    };
    let body = if body.trim().is_empty() {
        "New message"
    } else {
        body
    };

    unsafe {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: tray_icon_id(hwnd),
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        copy_wide(&mut data.szInfoTitle, title);
        copy_wide(&mut data.szInfo, body);
        data.Anonymous.uTimeout = 6000;
        Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
    }
}

/// The id tray-icon registered our icon under. It is not documented, so ask the
/// shell which (hwnd, id) pair it actually knows about, once.
#[cfg(windows)]
fn tray_icon_id(hwnd: HWND) -> u32 {
    static TRAY_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    let known = TRAY_ID.load(Ordering::Relaxed);
    if known != 0 {
        return known;
    }

    use std::mem::size_of;
    use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, NOTIFYICONIDENTIFIER};

    unsafe {
        for id in 0u32..=8 {
            let identifier = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: hwnd,
                uID: id,
                guidItem: Default::default(),
            };
            if Shell_NotifyIconGetRect(&identifier).is_ok() {
                TRAY_ID.store(id, Ordering::Relaxed);
                return id;
            }
        }
    }
    1
}

/// Locates the tray icon's hidden window, preferring our own thread.
#[cfg(windows)]
fn find_tray_hwnd() -> Option<HWND> {
    if let Some(hwnd) = own_tray_hwnd() {
        return Some(hwnd);
    }
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

    unsafe {
        FindWindowW(w!("tray_icon_app"), None)
            .ok()
            .filter(|hwnd| !hwnd.0.is_null())
    }
}

/// The page to load. Overridable for testing via `CHATDESK_WEB_URL`.
fn start_url() -> String {
    std::env::var("CHATDESK_WEB_URL").unwrap_or_else(|_| START_URL.to_string())
}

#[cfg(windows)]
fn set_app_user_model_id() {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    const AUMID: &str = "ChatDesk.ChatDeskWeb";
    let mut wide: Vec<u16> = AUMID.encode_utf16().collect();
    wide.push(0);
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(wide.as_ptr()));
    }
}

fn marker_path(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(PathBuf::from)
}

fn write_marker(path: &Option<PathBuf>, elapsed: Duration) {
    let Some(path) = path else {
        return;
    };
    static START_UNIX_MS: std::sync::OnceLock<u128> = std::sync::OnceLock::new();
    let unix_ms = START_UNIX_MS.get_or_init(|| {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    });
    let _ = fs::write(
        path,
        format!(
            "{} ms after process start, unix-ms {}\n",
            elapsed.as_millis(),
            unix_ms + elapsed.as_millis()
        ),
    );
}

fn profile_dir() -> Result<PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .context("LOCALAPPDATA is not set")?;
    Ok(root.join(PROFILE_DIR).join("profile"))
}

fn downloads_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|home| home.join("Downloads"))
        .unwrap_or_else(std::env::temp_dir)
}

fn download_name(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next()?;
    let raw = path.rsplit('/').next()?;
    if raw.is_empty() {
        return None;
    }
    let mut name: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || ".-_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    if !name.contains('.') {
        name.push_str(".bin");
    }
    Some(name)
}

fn nav_allowed(url: &str) -> bool {
    url == "about:blank"
        || (url.starts_with("https://")
            && matches!(
                host_of(url).as_str(),
                "chat.google.com" | "accounts.google.com"
            ))
}

fn open_external(url: &str) {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = open::that_detached(url);
    }
}

fn host_of(url: &str) -> String {
    let Some(rest) = url.split("://").nth(1) else {
        return String::new();
    };
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Tries to take the single-instance port. Returns `None` when another instance
/// already owns it, after asking that instance to show itself.
fn claim_single_instance() -> Option<TcpListener> {
    match TcpListener::bind(SINGLE_INSTANCE_ADDR) {
        Ok(listener) => Some(listener),
        Err(_) => {
            let _ = TcpStream::connect_timeout(
                &SINGLE_INSTANCE_ADDR.parse().expect("valid socket address"),
                Duration::from_millis(250),
            );
            None
        }
    }
}

fn app_icon() -> Icon {
    Icon::from_rgba(ICON_RGBA_32.to_vec(), ICON_SIZE, ICON_SIZE).expect("valid icon buffer")
}

fn tray_icon_image() -> Result<tray_icon::Icon> {
    tray_icon::Icon::from_rgba(ICON_RGBA_32.to_vec(), ICON_SIZE, ICON_SIZE)
        .context("invalid tray icon buffer")
}

#[cfg(windows)]
fn fatal(message: &str) {
    use windows::{
        core::HSTRING,
        Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
    };
    let _ = fs::write(std::env::temp_dir().join("chatdesk-web-error.txt"), message);
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            &HSTRING::from(APP_NAME),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Balloons are a Windows shell feature; other platforms rely on the page's
/// own desktop notifications.
#[cfg(not(windows))]
fn show_tray_balloon(_title: &str, _body: &str) -> bool {
    false
}

#[cfg(not(windows))]
fn set_app_user_model_id() {}

#[cfg(not(windows))]
fn fatal(message: &str) {
    eprintln!("{message}");
    let _ = fs::write(std::env::temp_dir().join("chatdesk-web-error.txt"), message);
    std::process::exit(1);
}
