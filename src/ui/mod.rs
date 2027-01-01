//! Tray icon, hotkey, overlay and alert popup.

mod autostart;
mod hotkey;
mod place;
mod render;
mod theme;
mod tray;

use crate::{
    config::{self, Config},
    model::{Alert, Device, Kind, Link, Severity, ToUi, ToWorker},
};
use render::{Row, Surface, Tone, Value};
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::mpsc::{channel, Receiver, Sender},
    time::Instant,
};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            LibraryLoader::GetModuleHandleW, SystemInformation::GetSystemDirectoryW,
            Threading::CreateMutexW,
        },
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const WM_UI: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const TIMER_HIDE: usize = 1;
const TIMER_POPUP: usize = 2;
const TIMER_FADE: usize = 3;
const HOTKEY_ID: i32 = 1;
const MENU_SHOW: usize = 1;
const MENU_REFRESH: usize = 2;
const MENU_AUTOSTART: usize = 3;
const MENU_CONFIG: usize = 4;
const MENU_QUIT: usize = 5;
const MAX_QUEUE: usize = 8;

/// One layered window that shows one card.
struct Card {
    hwnd: HWND,
    visible: bool,
    surface: Option<Surface>,
    fade_start: Option<Instant>,
    pos: (i32, i32),
    size: (i32, i32),
    monitor: isize,
    dpi: u32,
    area: place::Area,
}

impl Card {
    fn new(hwnd: HWND) -> Self {
        let area = place::Area { left: 0, top: 0, right: 0, bottom: 0 };
        Self {
            hwnd,
            visible: false,
            surface: None,
            fade_start: None,
            pos: (0, 0),
            size: (0, 0),
            monitor: 0,
            dpi: 96,
            area,
        }
    }

    fn paint(&self, alpha: u8) {
        let Some(surface) = &self.surface else { return };
        let blend =
            BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 1 };
        let size = SIZE { cx: surface.width, cy: surface.height };
        let pos = POINT { x: self.pos.0, y: self.pos.1 };
        unsafe {
            let _ = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pos),
                Some(&size),
                Some(surface.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }

    /// Shows `surface` at `pos`. A card that is new on screen fades in.
    fn present(&mut self, surface: Surface, pos: (i32, i32)) {
        self.size = (surface.width, surface.height);
        self.pos = pos;
        self.surface = Some(surface);
        if self.visible {
            self.paint(255);
            self.surface = None;
            return;
        }
        self.fade_start = Some(Instant::now());
        self.paint(0);
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            // Games can take the top spot. Ask again at each show.
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.visible = true;
    }

    /// Returns true while the fade runs.
    fn tick_fade(&mut self) -> bool {
        let Some(start) = self.fade_start else { return false };
        let elapsed = start.elapsed().as_millis() as u64;
        if elapsed >= theme::FADE_MS {
            self.paint(255);
            self.fade_start = None;
            self.surface = None;
            return false;
        }
        self.paint((255 * elapsed / theme::FADE_MS) as u8);
        true
    }

    fn move_to(&mut self, pos: (i32, i32)) {
        self.pos = pos;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                pos.0,
                pos.1,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn hide(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.visible = false;
        self.surface = None;
        self.fade_start = None;
    }
}

struct App {
    config: Config,
    main: HWND,
    tx: Sender<ToWorker>,
    inbox: Receiver<ToUi>,
    devices: Vec<Device>,
    overlay: Card,
    popup: Card,
    queue: VecDeque<Row>,
    icon: HICON,
    tip: String,
    taskbar_created: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the app state. It skips if the state is in use.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

struct Screen {
    monitor: isize,
    area: place::Area,
    dpi: u32,
}

/// The monitor of the foreground window, or the main monitor.
fn foreground_screen() -> Screen {
    unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info =
            MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let r = info.rcWork;
        let (mut dpi_x, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        Screen {
            monitor: monitor.0 as isize,
            area: place::Area { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
            dpi: test_dpi().unwrap_or(dpi_x.max(96)),
        }
    }
}

/// Debug builds can fake a scale, to check the look at 150%.
fn test_dpi() -> Option<u32> {
    if cfg!(debug_assertions) {
        return std::env::var("WBO_TEST_DPI").ok()?.parse().ok();
    }
    None
}

fn device_row(device: &Device, config: &Config) -> Row {
    let charging = device.charging == Some(true);
    let status = if charging {
        Some("Charging")
    } else if device.stale {
        Some("Last known")
    } else if device.link == Link::Wired && device.level.is_some() {
        Some("Wired")
    } else {
        None
    };
    let (value, tone) = match device.level {
        Some(level) => {
            let tone = if charging {
                Tone::Charging
            } else if level < config.critical_percent {
                Tone::Critical
            } else if level < config.low_percent {
                Tone::Low
            } else {
                Tone::Normal
            };
            (Value::Percent(level.min(100)), tone)
        }
        None if device.link == Link::Wired => (Value::Text("Wired".into()), Tone::Normal),
        None => (Value::Text("Unknown".into()), Tone::Normal),
    };
    Row {
        kind: device.kind,
        name: device.name.clone(),
        status: status.map(String::from),
        value,
        tone,
    }
}

fn alert_row(alert: &Alert) -> Row {
    let (text, tone) = match alert.severity {
        Severity::Low => ("Low battery", Tone::Low),
        Severity::Critical => ("Critical: charge now", Tone::Critical),
    };
    let value = alert.device.level.map_or(Value::None, |level| Value::Percent(level.min(100)));
    Row {
        kind: alert.device.kind,
        name: alert.device.name.clone(),
        status: Some(text.into()),
        value,
        tone,
    }
}

fn notice_row(title: &str, text: String) -> Row {
    Row {
        kind: Kind::Other,
        name: title.into(),
        status: Some(text),
        value: Value::None,
        tone: Tone::Low,
    }
}

impl App {
    fn overlay_rows(&self) -> Vec<Row> {
        if self.devices.is_empty() {
            return vec![Row {
                kind: Kind::Other,
                name: "No devices".into(),
                status: None,
                value: Value::None,
                tone: Tone::Normal,
            }];
        }
        self.devices.iter().map(|d| device_row(d, &self.config)).collect()
    }

    fn toggle_overlay(&mut self) {
        if self.overlay.visible {
            self.hide_overlay();
        } else {
            self.show_overlay();
        }
    }

    fn show_overlay(&mut self) {
        let _ = self.tx.send(ToWorker::Refresh);
        let screen = foreground_screen();
        self.overlay.monitor = screen.monitor;
        self.overlay.area = screen.area;
        self.overlay.dpi = screen.dpi;
        self.draw_overlay();
        unsafe {
            let _ = KillTimer(Some(self.main), TIMER_HIDE);
            if self.config.hide_after_secs > 0 {
                SetTimer(Some(self.main), TIMER_HIDE, self.config.hide_after_secs * 1000, None);
            }
        }
        self.place_popup();
        self.start_fade_timer();
    }

    fn draw_overlay(&mut self) {
        let dpi = self.overlay.dpi;
        let Ok(surface) = render::draw(&self.overlay_rows(), dpi) else { return };
        let size = (surface.width, surface.height);
        let margin = place::scale(theme::SCREEN_MARGIN, dpi);
        let pos = place::corner_position(self.overlay.area, size, self.config.corner, margin, 0);
        self.overlay.present(surface, pos);
    }

    fn hide_overlay(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.main), TIMER_HIDE);
        }
        self.overlay.hide();
        self.place_popup();
    }

    /// The popup sits beside the overlay when both are on one monitor.
    fn popup_pos(&self) -> (i32, i32) {
        let dpi = self.popup.dpi;
        let stack = if self.overlay.visible && self.overlay.monitor == self.popup.monitor {
            self.overlay.size.1 + place::scale(theme::STACK_GAP, dpi)
        } else {
            0
        };
        let margin = place::scale(theme::SCREEN_MARGIN, dpi);
        place::corner_position(self.popup.area, self.popup.size, self.config.corner, margin, stack)
    }

    fn place_popup(&mut self) {
        if self.popup.visible {
            let pos = self.popup_pos();
            if pos != self.popup.pos {
                self.popup.move_to(pos);
            }
        }
    }

    fn queue_popup(&mut self, row: Row) {
        if self.queue.len() < MAX_QUEUE {
            self.queue.push_back(row);
        }
        self.show_next_popup();
    }

    fn show_next_popup(&mut self) {
        if self.popup.visible {
            return;
        }
        let Some(row) = self.queue.pop_front() else { return };
        let screen = foreground_screen();
        let Ok(surface) = render::draw(&[row], screen.dpi) else { return };
        self.popup.monitor = screen.monitor;
        self.popup.area = screen.area;
        self.popup.dpi = screen.dpi;
        self.popup.size = (surface.width, surface.height);
        let pos = self.popup_pos();
        self.popup.present(surface, pos);
        unsafe {
            SetTimer(Some(self.main), TIMER_POPUP, theme::POPUP_MS, None);
        }
        self.start_fade_timer();
    }

    fn hide_popup(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.main), TIMER_POPUP);
        }
        self.popup.hide();
        self.show_next_popup();
    }

    fn start_fade_timer(&self) {
        unsafe {
            SetTimer(Some(self.main), TIMER_FADE, theme::FADE_TICK_MS, None);
        }
    }

    fn on_fade_tick(&mut self) {
        let a = self.overlay.tick_fade();
        let b = self.popup.tick_fade();
        if !a && !b {
            unsafe {
                let _ = KillTimer(Some(self.main), TIMER_FADE);
            }
        }
    }

    fn read_inbox(&mut self) {
        while let Ok(message) = self.inbox.try_recv() {
            self.on_ui(message);
        }
    }

    fn on_ui(&mut self, message: ToUi) {
        match message {
            ToUi::Devices(list) => {
                if list == self.devices {
                    return;
                }
                self.devices = list;
                let tip = tray::tooltip(&self.devices);
                if tip != self.tip {
                    tray::set_tip(self.main, &tip);
                    self.tip = tip;
                }
                if self.overlay.visible {
                    self.draw_overlay();
                    self.place_popup();
                }
            }
            ToUi::Alert(alert) => self.queue_popup(alert_row(&alert)),
        }
    }

    fn on_command(&mut self, id: usize) {
        match id {
            MENU_SHOW => self.show_overlay(),
            MENU_REFRESH => {
                let _ = self.tx.send(ToWorker::Refresh);
            }
            MENU_AUTOSTART => autostart::set_enabled(!autostart::is_enabled()),
            MENU_CONFIG => open_config(),
            MENU_QUIT => {
                let _ = self.tx.send(ToWorker::Quit);
                unsafe {
                    let _ = DestroyWindow(self.main);
                }
            }
            _ => {}
        }
    }

    fn register_hotkey(&mut self) {
        let wanted = &self.config.hotkey;
        let default = Config::default().hotkey;
        let (parsed, valid) = match hotkey::parse(wanted) {
            Some(p) => (p, true),
            None => {
                (hotkey::parse(&default).unwrap_or((MOD_CONTROL | MOD_ALT, u32::from(b'B'))), false)
            }
        };
        let used = if valid { wanted.clone() } else { default };
        let done = unsafe {
            RegisterHotKey(Some(self.main), HOTKEY_ID, parsed.0 | MOD_NOREPEAT, parsed.1)
        };
        if done.is_err() {
            self.queue_popup(notice_row(
                "Hotkey not available",
                format!("{used} is in use. Edit config.toml"),
            ));
        } else if !valid {
            self.queue_popup(notice_row(
                "Hotkey not valid",
                format!("Using {used}. Edit config.toml"),
            ));
        }
    }
}

fn open_config() {
    let Some(path) = config::path() else { return };
    let mut dir = [0u16; 260];
    let len = unsafe { GetSystemDirectoryW(Some(&mut dir)) } as usize;
    // A full path, so no other notepad.exe can start.
    let Some(dir) = dir.get(..len).filter(|d| !d.is_empty()) else { return };
    let notepad = std::path::Path::new(&String::from_utf16_lossy(dir)).join("notepad.exe");
    let _ = std::process::Command::new(notepad).arg(path).spawn();
}

/// Returns the chosen menu id. The app state stays free meanwhile.
fn show_menu(hwnd: HWND) -> usize {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return 0 };
        let checked = if autostart::is_enabled() { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW, w!("Show battery"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_REFRESH, w!("Refresh"));
        let _ = AppendMenuW(menu, MF_STRING | checked, MENU_AUTOSTART, w!("Start with Windows"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_CONFIG, w!("Open config"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        // The menu needs our window in front to close.
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        id.0 as usize
    }
}

extern "system" fn main_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_UI => {
            with_app(App::read_inbox);
            LRESULT(0)
        }
        WM_HOTKEY => {
            with_app(App::toggle_overlay);
            LRESULT(0)
        }
        WM_TRAY => {
            match (lparam.0 as u32) & 0xFFFF {
                WM_LBUTTONUP => {
                    with_app(App::toggle_overlay);
                }
                WM_RBUTTONUP => {
                    let id = show_menu(hwnd);
                    with_app(|app| app.on_command(id));
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            with_app(|app| match wparam.0 {
                TIMER_HIDE => app.hide_overlay(),
                TIMER_POPUP => app.hide_popup(),
                TIMER_FADE => app.on_fade_tick(),
                _ => {}
            });
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                let _ = UnregisterHotKey(Some(hwnd), HOTKEY_ID);
            }
            tray::remove(hwnd);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            let created = with_app(|app| app.taskbar_created).unwrap_or(0);
            if created != 0 && msg == created {
                with_app(|app| tray::add(hwnd, app.icon, &app.tip, WM_TRAY));
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

extern "system" fn card_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Runs the message loop until the user quits.
/// `start` gets a callback that is safe to call from any thread.
pub fn run(
    config: Config,
    start: impl FnOnce(Box<dyn Fn(ToUi) + Send>) -> Sender<ToWorker>,
) -> Result<()> {
    unsafe {
        let demo = std::env::args().any(|a| a == "--demo");
        // The handle is never closed, so the name stays held until exit.
        if !demo {
            CreateMutexW(None, false, w!("Local\\win-battery-overlay-single"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return Ok(());
            }
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let instance = GetModuleHandleW(None)?;
        let main_class = WNDCLASSW {
            lpfnWndProc: Some(main_proc),
            hInstance: instance.into(),
            lpszClassName: w!("WinBatteryOverlayMain"),
            ..Default::default()
        };
        let card_class = WNDCLASSW {
            lpfnWndProc: Some(card_proc),
            hInstance: instance.into(),
            lpszClassName: w!("WinBatteryOverlayCard"),
            ..Default::default()
        };
        RegisterClassW(&main_class);
        RegisterClassW(&card_class);

        // Not message-only, or TaskbarCreated would not arrive.
        let main = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("WinBatteryOverlayMain"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let card_style =
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW;
        let make_card = || {
            CreateWindowExW(
                card_style,
                w!("WinBatteryOverlayCard"),
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
        };
        let overlay = Card::new(make_card()?);
        let popup = Card::new(make_card()?);

        let raw = main.0 as isize;
        let (to_ui, inbox) = channel();
        let notify = Box::new(move |message: ToUi| {
            // Other processes can post WM_UI too, so it carries no pointer.
            if to_ui.send(message).is_ok() {
                let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_UI, WPARAM(0), LPARAM(0));
            }
        });
        let tx = start(notify);

        let icon = tray::make_icon()?;
        let tip = tray::tooltip(&[]);
        tray::add(main, icon, &tip, WM_TRAY);
        let app = App {
            config,
            main,
            tx,
            inbox,
            devices: Vec::new(),
            overlay,
            popup,
            queue: VecDeque::new(),
            icon,
            tip,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        with_app(App::register_hotkey);
        // The worker can post before the state exists.
        with_app(App::read_inbox);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(app) = APP.with(|cell| cell.borrow_mut().take()) {
            let _ = DestroyWindow(app.overlay.hwnd);
            let _ = DestroyWindow(app.popup.hwnd);
            let _ = DestroyIcon(app.icon);
        }
        Ok(())
    }
}
