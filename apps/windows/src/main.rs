#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use posthutch_capi::SafeCoreBridge;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon, WindowBuilder};
use wry::http::{Response, StatusCode};
use wry::{WebContext, WebViewBuilder};

const APP_HTML: &str = include_str!("../ui/app.html");
const VMENU_HTML: &str = include_str!("../ui/vmenu.html");
const SUBMENU_HTML: &str = include_str!("../ui/submenu.html");
const DRAWER_HTML: &str = include_str!("../ui/drawer.html");
const ICON_PNG: &[u8] = include_bytes!("../../../icon/Posthutch.png");
const ICON_64_PNG: &[u8] = include_bytes!("../../../build/icons/hicolor/64x64/apps/posthutch.png");

const VMENU_DEFAULT_X: f64 = 20.0;
const VMENU_DEFAULT_Y: f64 = 20.0;
const VMENU_BASE_WIDTH: f64 = 166.0;
const VMENU_BASE_HEIGHT: f64 = 294.0;
const SUBMENU_WIDTH: f64 = 248.0;
const DRAWER_DEFAULT_WIDTH: f64 = 224.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AppSettings {
    theme: String,
    classic_scheme: String,
    mode: String,
    drawer_side: String,
    drawer_width: u32,
    icon_style: String,
    folder_style: String,
    scroll_style: String,
    scroll_arrows: String,
    unread_style: String,
    text_size: String,
    header_label_size: String,
    header_label_weight: String,
    toolbar_icon_size: u32,
    sidebar_text_size: u32,
    sidebar_icon_size: u32,
    vmenu_icon_size: u32,
    vmenu_text_size: u32,
    message_layout: String,
    show_smart_mailboxes: bool,
    message_zoom: u32,
    compose_zoom: u32,
    prepend_sig_sep: bool,
    spell_check: bool,
    undo_delay: u32,
    signature: String,
    attachments_dir: String,
    pine_purist: bool,
    notify_new_mail: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "classic".to_owned(),
            classic_scheme: "aluminium".to_owned(),
            mode: "light".to_owned(),
            drawer_side: "right".to_owned(),
            drawer_width: 224,
            icon_style: "soft_duotone".to_owned(),
            folder_style: "flat".to_owned(),
            scroll_style: "blue_gel".to_owned(),
            scroll_arrows: "together".to_owned(),
            unread_style: "pills".to_owned(),
            text_size: "medium".to_owned(),
            header_label_size: "medium".to_owned(),
            header_label_weight: "semibold".to_owned(),
            toolbar_icon_size: 22,
            sidebar_text_size: 12,
            sidebar_icon_size: 15,
            vmenu_icon_size: 17,
            vmenu_text_size: 12,
            message_layout: "horizontal".to_owned(),
            show_smart_mailboxes: true,
            message_zoom: 100,
            compose_zoom: 100,
            prepend_sig_sep: false,
            spell_check: true,
            undo_delay: 5,
            signature: String::new(),
            attachments_dir: default_downloads_dir().to_string_lossy().into_owned(),
            pine_purist: false,
            notify_new_mail: true,
        }
    }
}

fn compute_vmenu_dimensions(icon_px: u32, text_pt: u32) -> (f64, f64) {
    let icon = icon_px.clamp(12, 28) as f64;
    let text = text_pt.clamp(10, 16) as f64;
    let title_h = (icon + 13.0).max(30.0);
    let item_h = (text * 2.25).round().max(24.0);
    let status_h = (text + 16.0).max(28.0);
    // 8 menu items + 1 separator (7 px) + 6 px list padding + 2 px border
    let total_h = title_h + 8.0 * item_h + 7.0 + 6.0 + status_h + 4.0;
    let total_w = (VMENU_BASE_WIDTH + (text - 12.0).max(0.0) * 8.0 + (icon - 17.0).max(0.0) * 1.5)
        .clamp(156.0, 236.0);
    (total_w.round(), total_h.round().max(VMENU_BASE_HEIGHT))
}

fn load_window_icon() -> Option<Icon> {
    let mut decoder = png::Decoder::new(ICON_64_PNG);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = buf.get(..info.buffer_size())?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in bytes.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        _ => return None,
    };
    Icon::from_rgba(rgba, info.width, info.height).ok()
}

enum UserEvent {
    MainIpc(String),
    VmenuIpc(String),
    SubmenuIpc(String),
    DrawerIpc(String),
    CoreEvent(String),
    RpcReply {
        id: u64,
        ok: bool,
        data: Value,
        err: Option<String>,
    },
}

/// Resolves per-user `%APPDATA%\Posthutch` (never writes beside the portable `.exe`).
fn per_user_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("Posthutch");
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if !profile.trim().is_empty() {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("Posthutch");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".posthutch");
    }
    std::env::temp_dir().join("Posthutch")
}

fn default_downloads_dir() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if !profile.trim().is_empty() {
            return PathBuf::from(profile).join("Downloads");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join("Downloads");
    }
    std::env::temp_dir()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct WindowState {
    main_x: f64,
    main_y: f64,
    main_width: f64,
    main_height: f64,
    main_maximized: bool,
    vmenu_x: f64,
    vmenu_y: f64,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            main_x: 204.0,
            main_y: 20.0,
            main_width: 1180.0,
            main_height: 760.0,
            main_maximized: false,
            vmenu_x: VMENU_DEFAULT_X,
            vmenu_y: VMENU_DEFAULT_Y,
        }
    }
}

fn window_state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("window_state.json")
}

fn load_window_state(data_dir: &Path) -> WindowState {
    let mut st = fs::read_to_string(window_state_path(data_dir))
        .ok()
        .and_then(|raw| serde_json::from_str::<WindowState>(&raw).ok())
        .unwrap_or_default();
    st.main_width = st.main_width.clamp(640.0, 7680.0);
    st.main_height = st.main_height.clamp(440.0, 4320.0);
    if !st.main_x.is_finite() || !st.main_y.is_finite() || st.main_x < -10000.0 || st.main_y < -10000.0 {
        st.main_x = 204.0;
        st.main_y = 20.0;
    }
    if !st.vmenu_x.is_finite() || !st.vmenu_y.is_finite() || st.vmenu_x < -10000.0 || st.vmenu_y < -10000.0 {
        st.vmenu_x = VMENU_DEFAULT_X;
        st.vmenu_y = VMENU_DEFAULT_Y;
    }
    st
}

fn save_window_state(data_dir: &Path, st: &WindowState) {
    if let Ok(pretty) = serde_json::to_string_pretty(st) {
        let _ = fs::write(window_state_path(data_dir), pretty);
    }
}

fn point_on_any_monitor(event_loop: &tao::event_loop::EventLoop<UserEvent>, lx: f64, ly: f64) -> bool {
    let mut any = false;
    for m in event_loop.available_monitors() {
        any = true;
        let scale = m.scale_factor();
        let pos = m.position();
        let sz = m.size();
        let mx = pos.x as f64 / scale;
        let my = pos.y as f64 / scale;
        let mw = sz.width as f64 / scale;
        let mh = sz.height as f64 / scale;
        if lx >= mx - 60.0 && lx <= mx + mw - 80.0 && ly >= my - 20.0 && ly <= my + mh - 60.0 {
            return true;
        }
    }
    !any
}

fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.json")
}

fn load_settings(data_dir: &Path) -> Value {
    if let Ok(raw) = fs::read_to_string(settings_path(data_dir)) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            return v;
        }
    }
    serde_json::to_value(AppSettings::default()).unwrap_or_else(|_| json!({}))
}

fn save_settings(data_dir: &Path, val: &Value) -> Result<(), String> {
    let pretty = serde_json::to_string_pretty(val).map_err(|e| e.to_string())?;
    fs::write(settings_path(data_dir), pretty).map_err(|e| e.to_string())
}

fn submenu_items_for(key: &str) -> (Vec<Value>, f64) {
    let items: Vec<Value> = match key {
        "posthutch" => vec![
            json!({"label": "About Posthutch+", "action": "about"}),
            json!({"sep": true}),
            json!({"label": "Preferences…", "shortcut": "Ctrl+,", "action": "preferences"}),
            json!({"label": "Sync All Accounts", "shortcut": "F5", "action": "sync_all"}),
            json!({"sep": true}),
            json!({"label": "Quit Posthutch+", "shortcut": "Ctrl+Q", "action": "quit"}),
        ],
        "file" => vec![
            json!({"label": "New Message", "shortcut": "Ctrl+N", "action": "compose"}),
            json!({"sep": true}),
            json!({"label": "Close Window", "shortcut": "Ctrl+W", "action": "win_close"}),
        ],
        "edit" => vec![
            json!({"label": "Preferences…", "shortcut": "Ctrl+,", "action": "preferences"}),
        ],
        "mailbox" => vec![
            json!({"label": "Get All New Mail", "shortcut": "F5", "action": "sync_all"}),
            json!({"label": "Toggle Mailboxes Drawer", "shortcut": "Ctrl+Shift+M", "action": "toggle_drawer"}),
        ],
        "message" => vec![
            json!({"label": "New Message", "shortcut": "Ctrl+N", "action": "compose"}),
            json!({"label": "Reply", "shortcut": "Ctrl+R", "action": "reply"}),
            json!({"label": "Reply All", "shortcut": "Ctrl+Shift+R", "action": "reply_all"}),
            json!({"label": "Forward", "shortcut": "Ctrl+Shift+F", "action": "forward"}),
            json!({"sep": true}),
            json!({"label": "Archive", "shortcut": "A", "action": "archive"}),
            json!({"label": "Flag / Unflag", "shortcut": "F", "action": "flag"}),
            json!({"label": "Delete", "shortcut": "Del", "action": "delete"}),
        ],
        "view" => vec![
            json!({"label": "Classic App Theme", "action": "theme_classic"}),
            json!({"label": "Modern Flat Theme", "action": "theme_modern"}),
            json!({"label": "Ultra Modern Theme", "action": "theme_ultra"}),
            json!({"sep": true}),
            json!({"label": "Toggle Light / Dark Mode", "action": "mode_toggle"}),
            json!({"label": "Toggle Mailboxes Drawer", "shortcut": "Ctrl+Shift+M", "action": "toggle_drawer"}),
        ],
        "window" => vec![
            json!({"label": "Reset Menu to Top-Left", "action": "reset_vmenu"}),
            json!({"label": "Bring Main Window to Front", "action": "focus_main"}),
        ],
        "help" => vec![
            json!({"label": "About Posthutch+", "action": "about"}),
        ],
        _ => vec![],
    };
    let mut height = 10.0;
    for it in &items {
        if it.get("sep").and_then(Value::as_bool).unwrap_or(false) {
            height += 7.0;
        } else {
            height += 26.0;
        }
    }
    (items, height)
}

fn sanitize_save_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{200E}'
                        | '\u{200F}'
                )
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "attachment".to_owned()
    } else {
        trimmed.chars().take(180).collect()
    }
}

fn safe_part_mime(mime: &str) -> &str {
    let base = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match base.as_str() {
        "text/html" | "application/xhtml+xml" | "image/svg+xml" | "text/javascript"
        | "application/javascript" => "application/octet-stream",
        _ => mime,
    }
}

fn escape_js_json(raw: &str) -> String {
    raw.replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn serve_protocol(core: &Arc<SafeCoreBridge>, uri: &str) -> Response<Cow<'static, [u8]>> {
    const EMPTY: &[u8] = &[];
    const PART_CSP: &str = "default-src 'none'; img-src 'self' data:; style-src 'none'; script-src 'none'; sandbox";
    let path = uri
        .strip_prefix("posthutch://localhost")
        .or_else(|| uri.strip_prefix("http://posthutch.localhost"))
        .unwrap_or("/");

    if let Some(rest) = path.strip_prefix("/cid/") {
        if let Some((id_str, cid)) = rest.split_once('/') {
            if let Ok(msg_id) = id_str.parse::<i64>() {
                if let Ok(Some((mime, bytes))) = core.inline_part(msg_id, cid) {
                    return Response::builder()
                        .status(StatusCode::OK)
                        .header("Content-Type", safe_part_mime(&mime))
                        .header("X-Content-Type-Options", "nosniff")
                        .header("Content-Security-Policy", PART_CSP)
                        .body(Cow::Owned(bytes))
                        .unwrap_or_else(|_| Response::new(Cow::Borrowed(EMPTY)));
                }
            }
        }
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Cow::Borrowed(EMPTY))
            .unwrap_or_else(|_| Response::new(Cow::Borrowed(EMPTY)));
    }

    if let Some(rest) = path.strip_prefix("/att/") {
        if let Some((id_str, idx_str)) = rest.split_once('/') {
            if let (Ok(msg_id), Ok(idx)) = (id_str.parse::<i64>(), idx_str.parse::<u32>()) {
                if let Ok((_fname, mime, bytes)) = core.attachment_data(msg_id, idx) {
                    return Response::builder()
                        .status(StatusCode::OK)
                        .header("Content-Type", safe_part_mime(&mime))
                        .header("X-Content-Type-Options", "nosniff")
                        .header("Content-Security-Policy", PART_CSP)
                        .body(Cow::Owned(bytes))
                        .unwrap_or_else(|_| Response::new(Cow::Borrowed(EMPTY)));
                }
            }
        }
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Cow::Borrowed(EMPTY))
            .unwrap_or_else(|_| Response::new(Cow::Borrowed(EMPTY)));
    }

    let (mime, body): (&str, &'static [u8]) = match path {
        "/app.html" | "/" => ("text/html; charset=utf-8", APP_HTML.as_bytes()),
        "/vmenu.html" => ("text/html; charset=utf-8", VMENU_HTML.as_bytes()),
        "/submenu.html" => ("text/html; charset=utf-8", SUBMENU_HTML.as_bytes()),
        "/drawer.html" => ("text/html; charset=utf-8", DRAWER_HTML.as_bytes()),
        "/icon.png" => ("image/png", ICON_PNG),
        _ => {
            return Response::builder()
                .status(StatusCode::NOT_FOUND)
                .body(Cow::Borrowed(EMPTY))
                .unwrap_or_else(|_| Response::new(Cow::Borrowed(EMPTY)));
        }
    };

    Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", mime)
        .body(Cow::Borrowed(body))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(EMPTY)))
}

fn send_reply(proxy: &EventLoopProxy<UserEvent>, id: u64, res: Result<Value, String>) {
    let ev = match res {
        Ok(data) => UserEvent::RpcReply {
            id,
            ok: true,
            data,
            err: None,
        },
        Err(e) => UserEvent::RpcReply {
            id,
            ok: false,
            data: Value::Null,
            err: Some(e),
        },
    };
    let _ = proxy.send_event(ev);
}

fn main() {
    let data_dir = per_user_data_dir();
    let _ = fs::create_dir_all(&data_dir);
    let webview_data_dir = data_dir.join("WebView2");
    let _ = fs::create_dir_all(&webview_data_dir);

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let ev_proxy = proxy.clone();
    let core = match SafeCoreBridge::open(&data_dir.to_string_lossy(), false, move |json_ev| {
        let _ = ev_proxy.send_event(UserEvent::CoreEvent(json_ev));
    }) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("Failed to open Posthutch+ core: {e}");
            return;
        }
    };

    let mut web_ctx = WebContext::new(Some(webview_data_dir));

    let win_icon = load_window_icon();

    let mut win_state = load_window_state(&data_dir);
    if !point_on_any_monitor(&event_loop, win_state.main_x, win_state.main_y) {
        win_state.main_x = 204.0;
        win_state.main_y = 20.0;
    }
    if !point_on_any_monitor(&event_loop, win_state.vmenu_x, win_state.vmenu_y) {
        win_state.vmenu_x = VMENU_DEFAULT_X;
        win_state.vmenu_y = VMENU_DEFAULT_Y;
    }

    // 1. Main application window (restores previous position, size and maximized state)
    let main_window = WindowBuilder::new()
        .with_title("Posthutch+")
        .with_window_icon(win_icon.clone())
        .with_decorations(false)
        .with_resizable(true)
        .with_inner_size(LogicalSize::new(win_state.main_width, win_state.main_height))
        .with_position(LogicalPosition::new(win_state.main_x, win_state.main_y))
        .with_maximized(win_state.main_maximized)
        .build(&event_loop)
        .expect("create main window");

    let core_main = Arc::clone(&core);
    let main_proxy = proxy.clone();
    let main_webview = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_custom_protocol("posthutch".into(), move |_id, req| {
            serve_protocol(&core_main, &req.uri().to_string())
        })
        .with_ipc_handler(move |req| {
            let _ = main_proxy.send_event(UserEvent::MainIpc(req.into_body()));
        })
        .with_url("posthutch://localhost/app.html")
        .build(&main_window)
        .expect("create main webview");

    // 2. Floating Vertical Menu Bar (always-on-top frameless tool window)
    let vmenu_window = WindowBuilder::new()
        .with_title("Posthutch+ Menu")
        .with_window_icon(win_icon.clone())
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top(true)
        .with_inner_size(LogicalSize::new(VMENU_BASE_WIDTH, VMENU_BASE_HEIGHT))
        .with_position(LogicalPosition::new(win_state.vmenu_x, win_state.vmenu_y))
        .build(&event_loop)
        .expect("create vmenu window");

    let core_vmenu = Arc::clone(&core);
    let vmenu_proxy = proxy.clone();
    let vmenu_webview = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_custom_protocol("posthutch".into(), move |_id, req| {
            serve_protocol(&core_vmenu, &req.uri().to_string())
        })
        .with_ipc_handler(move |req| {
            let _ = vmenu_proxy.send_event(UserEvent::VmenuIpc(req.into_body()));
        })
        .with_url("posthutch://localhost/vmenu.html")
        .build(&vmenu_window)
        .expect("create vmenu webview");

    // 3. Cascading Submenu Popup (hidden until a top-level menu is clicked)
    let submenu_window = WindowBuilder::new()
        .with_title("Posthutch+ Submenu")
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top(true)
        .with_visible(false)
        .with_inner_size(LogicalSize::new(SUBMENU_WIDTH, 180.0))
        .with_position(LogicalPosition::new(VMENU_DEFAULT_X + VMENU_BASE_WIDTH + 4.0, 52.0))
        .build(&event_loop)
        .expect("create submenu window");

    let core_sub = Arc::clone(&core);
    let sub_proxy = proxy.clone();
    let submenu_webview = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_custom_protocol("posthutch".into(), move |_id, req| {
            serve_protocol(&core_sub, &req.uri().to_string())
        })
        .with_ipc_handler(move |req| {
            let _ = sub_proxy.send_event(UserEvent::SubmenuIpc(req.into_body()));
        })
        .with_url("posthutch://localhost/submenu.html")
        .build(&submenu_window)
        .expect("create submenu webview");

    // 4. Classic Mode Flyout Mailboxes Drawer (docked beside main window)
    let drawer_window = WindowBuilder::new()
        .with_title("Mailboxes")
        .with_window_icon(win_icon.clone())
        .with_decorations(false)
        .with_resizable(false)
        .with_visible(false)
        .with_inner_size(LogicalSize::new(DRAWER_DEFAULT_WIDTH, 716.0))
        .with_position(LogicalPosition::new(204.0 + 1180.0, 48.0))
        .build(&event_loop)
        .expect("create drawer window");

    let core_drawer = Arc::clone(&core);
    let drawer_proxy = proxy.clone();
    let drawer_webview = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_custom_protocol("posthutch".into(), move |_id, req| {
            serve_protocol(&core_drawer, &req.uri().to_string())
        })
        .with_ipc_handler(move |req| {
            let _ = drawer_proxy.send_event(UserEvent::DrawerIpc(req.into_body()));
        })
        .with_url("posthutch://localhost/drawer.html")
        .build(&drawer_window)
        .expect("create drawer webview");

    let main_id = main_window.id();
    let vmenu_id = vmenu_window.id();
    let mut is_classic_mode = true;
    let mut drawer_open = true;
    let mut drawer_side = "right".to_owned();
    let mut drawer_width = DRAWER_DEFAULT_WIDTH;
    let mut vmenu_width = VMENU_BASE_WIDTH;
    let mut last_state_save = Instant::now();
    let mut state_dirty = false;

    let reposition_drawer = |main_w: &tao::window::Window,
                             drawer_w: &tao::window::Window,
                             classic: bool,
                             open: bool,
                             side: &str,
                             width: f64| {
        if !classic || !open || main_w.is_minimized() {
            drawer_w.set_visible(false);
            return;
        }
        let scale = main_w.scale_factor();
        if let Ok(pos) = main_w.outer_position() {
            let sz = main_w.inner_size();
            let mx = pos.x as f64 / scale;
            let my = pos.y as f64 / scale;
            let mw = sz.width as f64 / scale;
            let mh = sz.height as f64 / scale;
            let dh = (mh - 42.0).max(240.0);
            let dx = if side == "left" {
                (mx - width).max(0.0)
            } else {
                mx + mw
            };
            let dy = my + 28.0;
            drawer_w.set_inner_size(LogicalSize::new(width, dh));
            drawer_w.set_outer_position(LogicalPosition::new(dx, dy));
            drawer_w.set_visible(true);
        }
    };

    reposition_drawer(&main_window, &drawer_window, is_classic_mode, drawer_open, &drawer_side, drawer_width);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Moved(_) | WindowEvent::Resized(_),
                ..
            } if window_id == main_id => {
                reposition_drawer(&main_window, &drawer_window, is_classic_mode, drawer_open, &drawer_side, drawer_width);
                if !main_window.is_minimized() {
                    let is_max = main_window.is_maximized();
                    win_state.main_maximized = is_max;
                    if !is_max {
                        let scale = main_window.scale_factor();
                        if let Ok(pos) = main_window.outer_position() {
                            let lx = pos.x as f64 / scale;
                            let ly = pos.y as f64 / scale;
                            if lx > -10000.0 && ly > -10000.0 {
                                win_state.main_x = lx.round();
                                win_state.main_y = ly.round();
                            }
                        }
                        let sz = main_window.inner_size();
                        let lw = sz.width as f64 / scale;
                        let lh = sz.height as f64 / scale;
                        if lw >= 400.0 && lh >= 300.0 {
                            win_state.main_width = lw.round();
                            win_state.main_height = lh.round();
                        }
                    }
                    state_dirty = true;
                    if last_state_save.elapsed() >= Duration::from_millis(300) {
                        save_window_state(&data_dir, &win_state);
                        last_state_save = Instant::now();
                        state_dirty = false;
                    }
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Moved(_),
                ..
            } if window_id == vmenu_id => {
                let scale = vmenu_window.scale_factor();
                if let Ok(pos) = vmenu_window.outer_position() {
                    let lx = pos.x as f64 / scale;
                    let ly = pos.y as f64 / scale;
                    if lx > -10000.0 && ly > -10000.0 {
                        win_state.vmenu_x = lx.round();
                        win_state.vmenu_y = ly.round();
                        state_dirty = true;
                        if last_state_save.elapsed() >= Duration::from_millis(300) {
                            save_window_state(&data_dir, &win_state);
                            last_state_save = Instant::now();
                            state_dirty = false;
                        }
                    }
                }
            }
            Event::LoopDestroyed => {
                if state_dirty {
                    save_window_state(&data_dir, &win_state);
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == main_id {
                    main_window.set_visible(false);
                    drawer_window.set_visible(false);
                } else if window_id == vmenu_id {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Focused(true),
                ..
            } => {
                if window_id == main_id {
                    submenu_window.set_visible(false);
                    let _ = vmenu_webview.evaluate_script("window.__phClearActive && window.__phClearActive();");
                }
            }
            Event::UserEvent(UserEvent::CoreEvent(json_ev)) => {
                let safe_ev = escape_js_json(&json_ev);
                let script = format!("window.__phCoreEvent && window.__phCoreEvent({safe_ev});");
                let _ = main_webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::RpcReply { id, ok, data, err }) => {
                let data_json = escape_js_json(
                    &serde_json::to_string(&data).unwrap_or_else(|_| "null".to_owned()),
                );
                let err_json = escape_js_json(
                    &serde_json::to_string(&err).unwrap_or_else(|_| "null".to_owned()),
                );
                let script = format!("window.__phReply && window.__phReply({id}, {ok}, {data_json}, {err_json});");
                let _ = main_webview.evaluate_script(&script);
            }
            Event::UserEvent(UserEvent::VmenuIpc(body)) => {
                let Ok(msg) = serde_json::from_str::<Value>(&body) else {
                    return;
                };
                match msg.get("type").and_then(Value::as_str).unwrap_or("") {
                    "drag_vmenu" => {
                        submenu_window.set_visible(false);
                        let _ = vmenu_window.drag_window();
                    }
                    "close_submenu" => {
                        submenu_window.set_visible(false);
                    }
                    "app_quit" => {
                        *control_flow = ControlFlow::Exit;
                    }
                    "open_submenu" => {
                        let key = msg.get("menu").and_then(Value::as_str).unwrap_or("posthutch");
                        let offset_y = msg.get("offsetY").and_then(Value::as_f64).unwrap_or(30.0);
                        let (items, h) = submenu_items_for(key);
                        if let Ok(items_json) = serde_json::to_string(&items) {
                            let _ = submenu_webview.evaluate_script(&format!(
                                "window.__phSetItems && window.__phSetItems({items_json});"
                            ));
                        }
                        let scale = vmenu_window.scale_factor();
                        if let Ok(pos) = vmenu_window.outer_position() {
                            let lx = (pos.x as f64 / scale) + vmenu_width + 4.0;
                            let ly = (pos.y as f64 / scale) + offset_y;
                            submenu_window.set_inner_size(LogicalSize::new(SUBMENU_WIDTH, h));
                            submenu_window.set_outer_position(LogicalPosition::new(lx, ly));
                        }
                        submenu_window.set_visible(true);
                        submenu_window.set_focus();
                    }
                    _ => {}
                }
            }
            Event::UserEvent(UserEvent::SubmenuIpc(body)) => {
                let Ok(msg) = serde_json::from_str::<Value>(&body) else {
                    return;
                };
                match msg.get("type").and_then(Value::as_str).unwrap_or("") {
                    "close_submenu" => {
                        submenu_window.set_visible(false);
                        let _ = vmenu_webview.evaluate_script("window.__phClearActive && window.__phClearActive();");
                    }
                    "menu_action" => {
                        submenu_window.set_visible(false);
                        let _ = vmenu_webview.evaluate_script("window.__phClearActive && window.__phClearActive();");
                        let action = msg.get("action").and_then(Value::as_str).unwrap_or("");
                        match action {
                            "quit" => *control_flow = ControlFlow::Exit,
                            "win_close" => {
                                main_window.set_visible(false);
                                drawer_window.set_visible(false);
                            }
                            "reset_vmenu" => {
                                vmenu_window.set_outer_position(LogicalPosition::new(VMENU_DEFAULT_X, VMENU_DEFAULT_Y));
                                vmenu_window.set_visible(true);
                                vmenu_window.set_focus();
                                win_state.vmenu_x = VMENU_DEFAULT_X;
                                win_state.vmenu_y = VMENU_DEFAULT_Y;
                                save_window_state(&data_dir, &win_state);
                                state_dirty = false;
                            }
                            "focus_main" => {
                                main_window.set_visible(true);
                                main_window.set_minimized(false);
                                main_window.set_focus();
                                reposition_drawer(&main_window, &drawer_window, is_classic_mode, drawer_open, &drawer_side, drawer_width);
                            }
                            other => {
                                main_window.set_visible(true);
                                main_window.set_minimized(false);
                                reposition_drawer(&main_window, &drawer_window, is_classic_mode, drawer_open, &drawer_side, drawer_width);
                                let act_json = serde_json::to_string(other).unwrap_or_else(|_| "\"\"".to_owned());
                                let _ = main_webview.evaluate_script(&format!(
                                    "window.__phMenuCommand && window.__phMenuCommand({act_json});"
                                ));
                                main_window.set_focus();
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::UserEvent(UserEvent::DrawerIpc(body)) => {
                let Ok(msg) = serde_json::from_str::<Value>(&body) else {
                    return;
                };
                match msg.get("type").and_then(Value::as_str).unwrap_or("") {
                    "drawer_select" => {
                        let acct_id = msg.get("accountId").and_then(Value::as_i64).unwrap_or(0);
                        let mb_id = msg.get("mailboxId").and_then(Value::as_i64).unwrap_or(0);
                        let name = msg.get("name").and_then(Value::as_str).unwrap_or("INBOX");
                        let name_js = serde_json::to_string(name).unwrap_or_else(|_| "\"INBOX\"".to_owned());
                        let _ = main_webview.evaluate_script(&format!(
                            "window.__phSelectMailbox && window.__phSelectMailbox({acct_id}, {mb_id}, {name_js});"
                        ));
                        main_window.set_focus();
                    }
                    "drawer_action" => {
                        let act = msg.get("action").and_then(Value::as_str).unwrap_or("");
                        let act_js = serde_json::to_string(act).unwrap_or_else(|_| "\"\"".to_owned());
                        let _ = main_webview.evaluate_script(&format!(
                            "window.__phMenuCommand && window.__phMenuCommand({act_js});"
                        ));
                        main_window.set_focus();
                    }
                    "app_quit" => {
                        *control_flow = ControlFlow::Exit;
                    }
                    _ => {}
                }
            }
            Event::UserEvent(UserEvent::MainIpc(body)) => {
                let Ok(msg) = serde_json::from_str::<Value>(&body) else {
                    return;
                };
                let id = msg.get("id").and_then(Value::as_u64).unwrap_or(0);
                let kind = msg.get("type").and_then(Value::as_str).unwrap_or("");
                match kind {
                    "drag_main" => {
                        let _ = main_window.drag_window();
                        send_reply(&proxy, id, Ok(Value::Null));
                    }
                    "win_minimize" => {
                        main_window.set_minimized(true);
                        send_reply(&proxy, id, Ok(Value::Null));
                    }
                    "win_maximize" => {
                        main_window.set_maximized(!main_window.is_maximized());
                        send_reply(&proxy, id, Ok(Value::Null));
                    }
                    "win_close" => {
                        main_window.set_visible(false);
                        drawer_window.set_visible(false);
                        send_reply(&proxy, id, Ok(Value::Null));
                    }
                    "app_quit" => {
                        *control_flow = ControlFlow::Exit;
                    }
                    "reset_vmenu" => {
                        submenu_window.set_visible(false);
                        vmenu_window.set_outer_position(LogicalPosition::new(VMENU_DEFAULT_X, VMENU_DEFAULT_Y));
                        vmenu_window.set_visible(true);
                        vmenu_window.set_focus();
                        win_state.vmenu_x = VMENU_DEFAULT_X;
                        win_state.vmenu_y = VMENU_DEFAULT_Y;
                        save_window_state(&data_dir, &win_state);
                        state_dirty = false;
                        send_reply(&proxy, id, Ok(Value::Null));
                    }
                    "sync_theme" => {
                        let theme = msg.get("theme").and_then(Value::as_str).unwrap_or("classic");
                        let dark = msg.get("dark").and_then(Value::as_bool).unwrap_or(false);
                        is_classic_mode = theme == "classic";
                        if let Some(side) = msg.get("drawerSide").and_then(Value::as_str) {
                            drawer_side = side.to_owned();
                        }
                        if let Some(dw) = msg.get("drawerWidth").and_then(Value::as_f64) {
                            drawer_width = dw.clamp(160.0, 380.0);
                        }
                        if let Some(open) = msg.get("drawerOpen").and_then(Value::as_bool) {
                            drawer_open = open;
                        }
                        let v_icon = msg.get("vmenuIconSize").and_then(Value::as_u64).unwrap_or(17) as u32;
                        let v_text = msg.get("vmenuTextSize").and_then(Value::as_u64).unwrap_or(12) as u32;
                        let (vw, vh) = compute_vmenu_dimensions(v_icon, v_text);
                        vmenu_width = vw;
                        vmenu_window.set_inner_size(LogicalSize::new(vw, vh));

                        let theme_js = serde_json::to_string(theme).unwrap_or_else(|_| "\"classic\"".to_owned());
                        let js = format!("window.__phApplyTheme && window.__phApplyTheme({theme_js}, {dark}, {v_icon}, {v_text});");
                        let _ = vmenu_webview.evaluate_script(&js);
                        let _ = submenu_webview.evaluate_script(&js);
                        let drawer_style_js = serde_json::to_string(&msg).unwrap_or_else(|_| "{}".to_owned());
                        let _ = drawer_webview.evaluate_script(&format!(
                            "window.__phApplyDrawerStyle && window.__phApplyDrawerStyle({drawer_style_js});"
                        ));
                        reposition_drawer(&main_window, &drawer_window, is_classic_mode, drawer_open, &drawer_side, drawer_width);
                        send_reply(&proxy, id, Ok(Value::Null));
                    }
                    "toggle_classic_drawer" => {
                        drawer_open = !drawer_open;
                        reposition_drawer(&main_window, &drawer_window, is_classic_mode, drawer_open, &drawer_side, drawer_width);
                        send_reply(&proxy, id, Ok(Value::Bool(drawer_open)));
                    }
                    "drawer_mailboxes" => {
                        let payload_js = serde_json::to_string(&msg).unwrap_or_else(|_| "{}".to_owned());
                        let _ = drawer_webview.evaluate_script(&format!(
                            "window.__phSetMailboxes && window.__phSetMailboxes({payload_js});"
                        ));
                        send_reply(&proxy, id, Ok(Value::Null));
                    }
                    "vmenu_status" => {
                        let sync_txt = msg.get("syncText").and_then(Value::as_str).unwrap_or("Ready");
                        let unread = msg.get("unread").and_then(Value::as_u64).unwrap_or(0);
                        let txt_js = serde_json::to_string(sync_txt).unwrap_or_else(|_| "\"Ready\"".to_owned());
                        let _ = vmenu_webview.evaluate_script(&format!(
                            "window.__phSetStatus && window.__phSetStatus({txt_js}, {unread});"
                        ));
                        send_reply(&proxy, id, Ok(Value::Null));
                    }
                    "load_settings" => {
                        send_reply(&proxy, id, Ok(load_settings(&data_dir)));
                    }
                    "save_settings" => {
                        let val = msg.get("settings").cloned().unwrap_or(Value::Null);
                        send_reply(&proxy, id, save_settings(&data_dir, &val).map(|()| Value::Null));
                    }
                    "choose_folder" => {
                        let p = proxy.clone();
                        std::thread::spawn(move || {
                            let picked = rfd::FileDialog::new()
                                .set_directory(default_downloads_dir())
                                .pick_folder()
                                .map(|d| Value::String(d.to_string_lossy().into_owned()))
                                .unwrap_or(Value::Null);
                            send_reply(&p, id, Ok(picked));
                        });
                    }
                    "pick_attachments" => {
                        let p = proxy.clone();
                        std::thread::spawn(move || {
                            let files = rfd::FileDialog::new()
                                .set_directory(default_downloads_dir())
                                .pick_files()
                                .unwrap_or_default();
                            let mut out = Vec::new();
                            for f in files {
                                if let Ok(meta) = fs::metadata(&f) {
                                    let name = f
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| "attachment".to_owned());
                                    out.push(json!({
                                        "path": f.to_string_lossy(),
                                        "filename": name,
                                        "size": meta.len()
                                    }));
                                }
                            }
                            send_reply(&p, id, Ok(Value::Array(out)));
                        });
                    }
                    "save_attachment" => {
                        let msg_id = msg.get("message_id").and_then(Value::as_i64).unwrap_or(0);
                        let idx = msg.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                        let fname = sanitize_save_filename(
                            msg.get("filename")
                                .and_then(Value::as_str)
                                .unwrap_or("attachment"),
                        );
                        let core_c = Arc::clone(&core);
                        let dir_c = data_dir.clone();
                        let p = proxy.clone();
                        std::thread::spawn(move || {
                            let saved_dir = load_settings(&dir_c)
                                .get("attachmentsDir")
                                .and_then(Value::as_str)
                                .map(PathBuf::from)
                                .filter(|d| d.is_dir())
                                .unwrap_or_else(default_downloads_dir);
                            let res = match core_c.attachment_data(msg_id, idx) {
                                Ok((_, _, bytes)) => {
                                    if let Some(dest) = rfd::FileDialog::new()
                                        .set_directory(&saved_dir)
                                        .set_file_name(&fname)
                                        .save_file()
                                    {
                                        fs::write(dest, bytes)
                                            .map(|()| Value::Bool(true))
                                            .map_err(|e| e.to_string())
                                    } else {
                                        Ok(Value::Bool(false))
                                    }
                                }
                                Err(e) => Err(e),
                            };
                            send_reply(&p, id, res);
                        });
                    }
                    "core_call" => {
                        let method = msg
                            .get("method")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
                        let core_c = Arc::clone(&core);
                        let p = proxy.clone();
                        std::thread::spawn(move || {
                            let res = core_c.call(&method, &params);
                            send_reply(&p, id, res);
                        });
                    }
                    _ => send_reply(&proxy, id, Err(format!("unknown IPC type: {kind}"))),
                }
            }
            _ => {}
        }
    });
}
