//! Windows glue (SPEC.md 7.4): the tray icon (`Shell_NotifyIcon`), the global
//! hotkey (`RegisterHotKey`), idle time (`GetLastInputInfo`), sleep and
//! shutdown messages, single instance and IPC (named pipes), and the
//! background process's message loop, which blocks until the OS has an event
//! or `Background::next_wake` comes.

use std::{
    cell::RefCell,
    io::Write,
    os::windows::io::AsRawHandle,
    path::PathBuf,
    process::Child,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

use ::windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_SUCCESS,
            GENERIC_READ, GENERIC_WRITE, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0,
            WAIT_TIMEOUT, WPARAM,
        },
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection,
                DIB_RGB_COLORS, DeleteObject, GetDC, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST,
                MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint, MonitorFromRect, ReleaseDC,
            },
        },
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_FIRST_PIPE_INSTANCE,
            FILE_FLAG_OVERLAPPED, FILE_SHARE_MODE, FILE_SHARE_READ, GetFileSizeEx, OPEN_EXISTING,
            PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
        },
        System::{
            Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE},
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            LibraryLoader::GetModuleHandleW,
            Memory::{CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY},
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
            },
            ProcessStatus::{
                K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
            },
            Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
                RegSetKeyValueW,
            },
            RemoteDesktop::ProcessIdToSessionId,
            SystemInformation::GetTickCount,
            Threading::{
                CreateEventW, GetCurrentProcess, GetCurrentProcessId, INFINITE, ResetEvent,
                SetEvent, WaitForSingleObject,
            },
        },
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
                SetProcessDpiAwarenessContext,
            },
            Input::{
                KeyboardAndMouse::{
                    GetLastInputInfo, HOT_KEY_MODIFIERS, LASTINPUTINFO, MOD_ALT, MOD_CONTROL,
                    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey,
                },
                RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices,
            },
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
                NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                ASFW_ANY, AllowSetForegroundWindow, AppendMenuW, CreateIconIndirect,
                CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
                DispatchMessageW, GetCursorPos, GetSystemMetrics, HICON, ICONINFO, MB_ICONERROR,
                MB_OK, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, MWMO_INPUTAVAILABLE, MessageBoxW,
                MsgWaitForMultipleObjectsEx, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PM_REMOVE,
                PeekMessageW, PostMessageW, QS_ALLINPUT, RegisterClassW, RegisterWindowMessageW,
                SM_CXICON, SM_CXSMICON, SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD,
                TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WINDOW_EX_STYLE, WM_APP,
                WM_COMMAND, WM_ENDSESSION, WM_HOTKEY, WM_INPUT, WM_LBUTTONUP, WM_MOUSEMOVE,
                WM_NULL, WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_QUIT, WM_RBUTTONUP, WNDCLASSW,
                WS_OVERLAPPED,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, w},
};

use crate::{
    background::{Background, Event},
    demo,
    hotkey::Hotkey,
    ipc::{Command, Relay, Reply},
    paths, trace,
    tray::{MenuAction, MenuItem},
};

// ---------------------------------------------------------------------------
// The background process

const WM_TRAY: u32 = WM_APP + 1;
const HOTKEY_SWITCHER: i32 = 1;
/// Commands the measurement script posts to the hidden window (`WM_COMMAND`).
/// They take the same paths as a tray click and the menu's Quit.
const ID_OPEN: usize = 1;
const ID_QUIT: usize = 2;

/// What the window procedure saw, drained by the loop in `run_background`.
enum Queued {
    App(Event),
    /// Explorer restarted: the tray icon must be added again.
    TaskbarCreated,
}

thread_local! {
    /// Keeps the window procedure free of app state, so re-entrant calls (the
    /// tray menu runs its own message loop) can't trip over a borrow.
    static EVENTS: RefCell<Vec<Queued>> = const { RefCell::new(Vec::new()) };
}

/// The message Explorer broadcasts after it restarts.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// `cook.db`, for saving the heartbeat from the window procedure.
static DB_FILE: OnceLock<PathBuf> = OnceLock::new();

fn push(event: Event) {
    EVENTS.with_borrow_mut(|events| events.push(Queued::App(event)));
}

/// Runs the background process until Quit, starting with `first` (the
/// command line's request: the main window, the switcher, a toggle, or
/// nothing for `--tray`). If it already runs, hands `first` over instead.
/// The demo instance (`cook --demo`, `paths::is_demo`) makes its data
/// first and deletes it after Quit. Returns the exit code.
pub fn run_background(first: Option<Command>) -> i32 {
    trace::mark("bg_start");
    let Some(mut server) = PipeServer::first_instance(Endpoint::Background) else {
        // Already running: `cook` again just shows the window (SPEC.md 4.1).
        return first.map_or(0, forward_to_background);
    };
    let Some(dir) = paths::data_dir() else {
        error_box("Windows doesn't say where the AppData folder is (APPDATA isn't set).");
        return 1;
    };
    let demo = paths::is_demo();
    if demo {
        // Only now, with the demo's pipe owned: a running demo is never wiped.
        if let Err(e) = demo::prepare(&dir, cook_core::jiff::Timestamp::now()) {
            error_box(&e);
            return 1;
        }
        trace::mark("bg_demo_ready");
    }
    let mut app = match Background::new(dir.clone()) {
        Ok(app) => app,
        Err(e) => {
            error_box(&e);
            return 1;
        }
    };
    let _ = DB_FILE.set(paths::db_file(&dir));
    unsafe {
        // Crisp tray menu on high-DPI screens.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let Some(hwnd) = create_hidden_window() else {
        return 1;
    };
    TASKBAR_CREATED.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::Relaxed,
    );
    let mut shell = Shell::new(hwnd);
    shell.add_tray();
    app.start(&mut shell, first);
    trace::mark("bg_ready");

    loop {
        // Sleep until a pipe client connects, the window process exits, a
        // window message arrives, or the app's next check is due. With no
        // timer running there's no timeout: zero wake-ups while idle.
        let mut handles = vec![server.event()];
        if let Some(child) = app.ui_process() {
            handles.push(HANDLE(child.as_raw_handle()));
        }
        let timeout = app.next_wake().map_or(INFINITE, |at| {
            let ms = at.as_millisecond() - cook_core::jiff::Timestamp::now().as_millisecond();
            ms.clamp(0, i64::from(INFINITE - 1)) as u32
        });
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&handles), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        let index = woke.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if woke == WAIT_TIMEOUT {
            push(Event::Wake);
        } else if index == 0 {
            server.serve(|command| {
                push(match command {
                    Command::Quit => Event::Quit,
                    other => Event::Command(other),
                });
                Reply::Done
            });
        } else if index < handles.len() {
            push(Event::UiExited);
        } else if !pump_messages() {
            push(Event::Quit);
        }

        for queued in EVENTS.take() {
            match queued {
                Queued::TaskbarCreated => {
                    let (tip, color) = app.tray_state();
                    shell.add_tray();
                    shell.set_tray(&tip, color);
                }
                Queued::App(event) => {
                    if !app.handle(event, &mut shell) {
                        shell.remove_tray();
                        // Closes the database, so the demo's folder can go.
                        drop(app);
                        if demo {
                            demo::remove(&dir);
                            trace::mark("bg_demo_removed");
                        }
                        trace::mark("bg_exit");
                        return 0;
                    }
                }
            }
        }
    }
}

/// The second-instance path: hand `command` to the running background process.
pub fn forward_to_background(command: Command) -> i32 {
    // This process was probably started from Explorer or a terminal, so it
    // may set the foreground window. Pass that right on.
    allow_foreground(None);
    match send(Endpoint::Background, command, 2000) {
        Ok(_) => 0,
        Err(_) => 1,
    }
}

/// Seconds since the last keyboard or mouse input in this session. The tick
/// count runs on during sleep and hibernation, so this includes them.
pub fn idle_secs() -> i64 {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return 0;
    }
    // Both are 32-bit tick counts; the wrapping difference is right for
    // spans under 49 days.
    i64::from(unsafe { GetTickCount() }.wrapping_sub(info.dwTime) / 1000)
}

/// A fatal error, for a process without any other UI.
pub fn error_box(text: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("Just Let Me Cook!"),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Prints `text` for whoever started `cook`: to standard output when it's
/// redirected (`cook --help | more`), else to the terminal it was started
/// from. `cook.exe` is a GUI program, so it has no console of its own. Shows
/// a message box when there's neither (started from Explorer).
pub fn print(text: &str) {
    let redirected =
        unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.is_ok_and(|h| !h.is_invalid() && !h.0.is_null());
    let printed = if redirected {
        writeln!(std::io::stdout(), "{text}").is_ok()
    } else {
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok()
            && std::fs::OpenOptions::new()
                .write(true)
                .open("CONOUT$")
                .and_then(|mut out| write!(out, "\n{text}\n"))
                .is_ok()
    };
    if !printed {
        unsafe {
            MessageBoxW(None, &HSTRING::from(text), w!("Just Let Me Cook!"), MB_OK);
        }
    }
}

fn pump_messages() -> bool {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

fn create_hidden_window() -> Option<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = w!("JustLetMeCookBackground");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return None;
        }
        // A hidden top-level window rather than a message-only one: only
        // top-level windows receive the "TaskbarCreated" broadcast, and the
        // power and session messages.
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            w!("Just Let Me Cook!"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY if wparam.0 == HOTKEY_SWITCHER as usize => {
            trace::mark("bg_hotkey");
            push(Event::Hotkey);
        }
        // Without NOTIFYICON_VERSION_4, lparam is the mouse message itself.
        WM_TRAY => match lparam.0 as u32 {
            WM_LBUTTONUP => {
                trace::mark("bg_tray_click");
                push(Event::TrayClick);
            }
            WM_RBUTTONUP => push(Event::TrayMenu),
            WM_MOUSEMOVE => push(Event::TrayHover),
            _ => {}
        },
        WM_COMMAND => match wparam.0 & 0xffff {
            ID_OPEN => push(Event::TrayClick),
            ID_QUIT => push(Event::Quit),
            _ => {}
        },
        // Input while listening for the user's return. Windows needs
        // DefWindowProc to clean up after WM_INPUT.
        WM_INPUT => {
            push(Event::Input);
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_POWERBROADCAST => {
            match wparam.0 as u32 {
                PBT_APMSUSPEND => save_heartbeat_now(),
                PBT_APMRESUMEAUTOMATIC => push(Event::Resumed),
                _ => {}
            }
            return LRESULT(1);
        }
        WM_QUERYENDSESSION => return LRESULT(1),
        WM_ENDSESSION if wparam.0 != 0 => save_heartbeat_now(),
        _ if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            EVENTS.with_borrow_mut(|events| events.push(Queued::TaskbarCreated));
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

/// Saves the "last seen" heartbeat right now, so "Cook wasn't running from
/// 18:02" is exact after a shutdown or a sleep the PC never wakes from.
/// Runs inside the window procedure, on a connection of its own, because
/// Windows may stop the process as soon as the message returns.
fn save_heartbeat_now() {
    if let Some(file) = DB_FILE.get()
        && let Ok(mut db) = cook_core::Db::open(file)
    {
        let _ = db.set_last_seen(db.now());
    }
}

/// The tray icon, the hotkey and input listening: what the background
/// process shows of itself.
pub struct Shell {
    hwnd: HWND,
    tray: NOTIFYICONDATAW,
    icon: Option<(HICON, [u8; 3])>,
    hotkey_registered: bool,
    listening: bool,
}

impl Shell {
    fn new(hwnd: HWND) -> Self {
        let mut shell = Self {
            hwnd,
            tray: NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAY,
                ..Default::default()
            },
            icon: None,
            hotkey_registered: false,
            listening: false,
        };
        shell.set_icon(crate::palette::NO_TIMER);
        copy_wide(&mut shell.tray.szTip, "No timer running");
        shell
    }

    fn add_tray(&self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &self.tray);
        }
    }

    fn remove_tray(&self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.tray);
        }
    }

    /// Updates the tooltip, and the icon if its color changed.
    pub fn set_tray(&mut self, tip: &str, color: [u8; 3]) {
        let mut wide = [0u16; 128];
        copy_wide(&mut wide, tip);
        let recolor = self.icon.is_none_or(|(_, c)| c != color);
        if wide == self.tray.szTip && !recolor {
            return;
        }
        self.tray.szTip = wide;
        let old = if recolor { self.set_icon(color) } else { None };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.tray);
            if let Some(old) = old {
                let _ = DestroyIcon(old);
            }
        }
    }

    /// Makes the icon for `color` the current one. Returns the old icon,
    /// which the caller destroys once the tray no longer shows it.
    fn set_icon(&mut self, color: [u8; 3]) -> Option<HICON> {
        let icon = make_icon(color)?;
        self.tray.hIcon = icon;
        self.icon.replace((icon, color)).map(|(old, _)| old)
    }

    /// A notification from the tray icon, for things the user should know
    /// but that have no window to show in.
    pub fn balloon(&mut self, text: &str) {
        copy_wide(&mut self.tray.szInfoTitle, "Just Let Me Cook!");
        copy_wide(&mut self.tray.szInfo, text);
        self.tray.dwInfoFlags = NIIF_WARNING;
        self.tray.uFlags = NIF_INFO;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &self.tray);
        }
        self.tray.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    }

    /// (Re-)registers the switcher hotkey. The error is a sentence for the user.
    pub fn register_hotkey(&mut self, spec: &str) -> Result<(), String> {
        unsafe {
            if self.hotkey_registered {
                let _ = UnregisterHotKey(Some(self.hwnd), HOTKEY_SWITCHER);
                self.hotkey_registered = false;
            }
            let (modifiers, key) = parse_hotkey(spec).map_err(|why| {
                format!("\"{spec}\" can't be the hotkey, so the quick switcher has none. {why}")
            })?;
            RegisterHotKey(
                Some(self.hwnd),
                HOTKEY_SWITCHER,
                modifiers | MOD_NOREPEAT,
                key,
            )
            .map_err(|_| {
                format!(
                    "{spec} is already used by another program, so it can't open the \
                     quick switcher. You can still run \"cook switch\"."
                )
            })?;
        }
        self.hotkey_registered = true;
        Ok(())
    }

    /// Turns on (or off) delivery of keyboard and mouse input to the hidden
    /// window, whatever window has focus: how the background process learns
    /// the moment the user is back (SPEC.md 4.3). Only on while the user is
    /// away, and the first input turns it off again, so it costs nothing the
    /// rest of the time. The input itself is never read.
    pub fn listen_for_input(&mut self, on: bool) {
        if self.listening == on {
            return;
        }
        let (flags, target) = if on {
            (RIDEV_INPUTSINK, self.hwnd)
        } else {
            (RIDEV_REMOVE, HWND::default())
        };
        let device = |usage| RAWINPUTDEVICE {
            usUsagePage: 0x01, // generic desktop controls
            usUsage: usage,
            dwFlags: flags,
            hwndTarget: target,
        };
        // Mouse and keyboard.
        let devices = [device(0x02), device(0x06)];
        if unsafe { RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
        {
            self.listening = on;
            trace::mark(if on { "bg_listen_on" } else { "bg_listen_off" });
        }
    }

    /// Shows the right-click menu at the mouse and returns the choice.
    pub fn show_menu(&mut self, items: &[MenuItem]) -> Option<MenuAction> {
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let mut actions = Vec::new();
            for item in items {
                let _ = match item {
                    MenuItem::Label(text) => {
                        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &menu_text(text))
                    }
                    MenuItem::Action(text, action) => {
                        actions.push(*action);
                        AppendMenuW(menu, MF_STRING, actions.len(), &menu_text(text))
                    }
                    MenuItem::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
                };
            }
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            // Without this the menu doesn't close when you click elsewhere.
            let _ = SetForegroundWindow(self.hwnd);
            let chosen = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                cursor.x,
                cursor.y,
                None,
                self.hwnd,
                None,
            );
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            (chosen.0 as usize)
                .checked_sub(1)
                .and_then(|i| actions.get(i).copied())
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        if let Some((icon, _)) = self.icon.take() {
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

/// `&` marks a keyboard shortcut in menu text; `&&` is a plain `&`.
fn menu_text(text: &str) -> HSTRING {
    HSTRING::from(text.replace('&', "&&"))
}

/// Copies `text` into a fixed, NUL-terminated UTF-16 buffer, cutting it to fit.
fn copy_wide(buffer: &mut [u16], text: &str) {
    buffer.fill(0);
    let room = buffer.len() - 1;
    for (dst, src) in buffer[..room].iter_mut().zip(text.encode_utf16()) {
        *dst = src;
    }
}

/// The tray icon in `color` at the small-icon size for the current DPI.
fn make_icon(color: [u8; 3]) -> Option<HICON> {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64);
    let pixels = crate::icon::pixels(size as usize, color);
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let screen = GetDC(None);
        let color_bitmap =
            CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        ReleaseDC(None, screen);
        let color_bitmap = color_bitmap.ok()?;
        // 32-bit DIB pixels are 0xAARRGGBB in memory order B, G, R, A.
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
        // The alpha channel decides transparency; the mask must exist and be
        // all zero. Monochrome rows are padded to 16 bits.
        let mask_bits = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
        let mask = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast()));
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color_bitmap,
        });
        let _ = DeleteObject(color_bitmap.into());
        let _ = DeleteObject(mask.into());
        icon.ok()
    }
}

/// The modifiers and virtual-key code for a hotkey such as `Ctrl+Alt+Space`
/// (`crate::hotkey`), or why it can't be one.
fn parse_hotkey(spec: &str) -> Result<(HOT_KEY_MODIFIERS, u32), &'static str> {
    let hotkey = Hotkey::parse(spec).ok_or(crate::hotkey::UNKNOWN_KEY)?;
    hotkey.check()?;
    let mut modifiers = HOT_KEY_MODIFIERS(0);
    for (on, m) in [
        (hotkey.ctrl, MOD_CONTROL),
        (hotkey.alt, MOD_ALT),
        (hotkey.shift, MOD_SHIFT),
        (hotkey.win, MOD_WIN),
    ] {
        if on {
            modifiers |= m;
        }
    }
    Ok((modifiers, hotkey.key.vk()))
}

// ---------------------------------------------------------------------------
// Processes and windows

/// Lets process `pid` (or any process, for `None`) bring a window to the
/// foreground. Only works while this process itself may do so, which is the
/// case right after it received the hotkey or a click.
pub fn allow_foreground(pid: Option<u32>) {
    unsafe {
        let _ = AllowSetForegroundWindow(pid.unwrap_or(ASFW_ANY));
    }
}

/// Waits up to `timeout_ms` for `child` to exit. `true` if it has exited.
pub fn wait_for_exit(child: &Child, timeout_ms: u32) -> bool {
    unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), timeout_ms) == WAIT_OBJECT_0 }
}

/// Work area of the monitor under the mouse, in physical pixels:
/// `[left, top, right, bottom]`. Needs a per-monitor DPI-aware process,
/// which winit makes the window process.
pub fn work_area_under_cursor() -> Option<[i32; 4]> {
    unsafe {
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor).ok()?;
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let r = info.rcWork;
        Some([r.left, r.top, r.right, r.bottom])
    }
}

/// Whether a window whose top-left corner is at `(x, y)` points, `width`
/// points wide, would have its title bar on some monitor: a saved position
/// on a monitor that's gone since isn't used. Points are converted with the
/// system DPI, which is right for one monitor and close enough for more.
pub fn title_bar_visible(x: f32, y: f32, width: f32) -> bool {
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let px = |v: f32| (v * scale).round() as i32;
    let bar = RECT {
        left: px(x + 40.0),
        top: px(y),
        right: px(x + (width - 40.0).max(80.0)),
        bottom: px(y + 30.0),
    };
    !unsafe { MonitorFromRect(&bar, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// Gives a window Cook's icon from the exe's icon resource (`build.rs`):
/// the small size for the title bar, the large one for the taskbar and
/// Alt+Tab, each drawn for its size. Without the resource (a build that
/// skipped it) the window keeps Windows' default icon.
pub fn set_window_icons(window: &winit::window::Window) {
    use winit::platform::windows::{IconExtWindows, WindowExtWindows};
    let size = |metric| {
        let side = unsafe { GetSystemMetrics(metric) }.clamp(16, 256) as u32;
        Some(winit::dpi::PhysicalSize::new(side, side))
    };
    if let Ok(icon) = winit::window::Icon::from_resource(1, size(SM_CXSMICON)) {
        window.set_window_icon(Some(icon));
    }
    if let Ok(icon) = winit::window::Icon::from_resource(1, size(SM_CXICON)) {
        window.set_taskbar_icon(Some(icon));
    }
}

/// The small icon's size in pixels, for a window icon drawn in code.
pub fn small_icon_size() -> usize {
    unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as usize
}

/// Opens `dir` in Explorer (Settings' "Open data folder").
pub fn open_folder(dir: &std::path::Path) -> Result<(), String> {
    // explorer.exe hands the folder to the running Explorer and exits.
    std::process::Command::new("explorer.exe")
        .arg(dir)
        .spawn()
        .map(drop)
        .map_err(|e| format!("Can't open {}: {e}", dir.display()))
}

// ---------------------------------------------------------------------------
// Start with Windows (SPEC.md 7.4): values under the `Run` key

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

/// The text of the `Run` value `name`, if there is one.
pub fn run_value(name: &str) -> Option<String> {
    let name = HSTRING::from(name);
    let mut size = 0u32;
    unsafe {
        let asked = RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            &name,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        );
        if asked != ERROR_SUCCESS {
            return None;
        }
        let mut text = vec![0u16; (size as usize).div_ceil(2)];
        let read = RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            &name,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        );
        if read != ERROR_SUCCESS {
            return None;
        }
        let len = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..len]))
    }
}

/// Sets the `Run` value `name` to `command`.
pub fn set_run_value(name: &str, command: &str) -> Result<(), String> {
    let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            &HSTRING::from(name),
            REG_SZ.0,
            Some(wide.as_ptr().cast()),
            (wide.len() * 2) as u32,
        )
    };
    if result == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!(
            "Windows didn't let Just Let Me Cook! add itself to the programs that start \
             when you sign in (error {}).",
            result.0
        ))
    }
}

/// Deletes the `Run` value `name`; one that isn't there is fine.
pub fn delete_run_value(name: &str) -> Result<(), String> {
    let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, &HSTRING::from(name)) };
    if result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!(
            "Windows didn't let Just Let Me Cook! take itself off the programs that start \
             when you sign in (error {}).",
            result.0
        ))
    }
}

/// Maps a file read-only for the rest of the process's life, for the UI
/// font. Mapped pages belong to the file, so unlike a copy they don't count
/// as the process's private memory (SPEC.md 6), and they're shared with
/// every other program that has the font open.
pub fn map_file(path: &std::path::Path) -> Option<&'static [u8]> {
    unsafe {
        let file = Owned(
            CreateFileW(
                &HSTRING::from(path),
                GENERIC_READ.0,
                FILE_SHARE_READ,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .ok()?,
        );
        let mut size = 0i64;
        GetFileSizeEx(file.0, &mut size).ok()?;
        let len = usize::try_from(size).ok().filter(|&n| n > 0)?;
        let mapping =
            Owned(CreateFileMappingW(file.0, None, PAGE_READONLY, 0, 0, PCWSTR::null()).ok()?);
        let view = MapViewOfFile(mapping.0, FILE_MAP_READ, 0, 0, 0);
        if view.Value.is_null() {
            return None;
        }
        // The view stays valid after both handles are closed, until
        // `UnmapViewOfFile`, which is never called.
        Some(std::slice::from_raw_parts(view.Value.cast::<u8>(), len))
    }
}

/// Blocks until the desktop compositor has composed its next frame.
pub fn wait_for_compositor() {
    unsafe {
        let _ = DwmFlush();
    }
}

pub fn qpc_ticks() -> i64 {
    let mut ticks = 0;
    unsafe {
        let _ = QueryPerformanceCounter(&mut ticks);
    }
    ticks
}

/// This process's private working set in bytes: Task Manager's
/// "Memory (private working set)".
pub fn private_working_set() -> usize {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    };
    if ok.as_bool() {
        counters.PrivateWorkingSetSize
    } else {
        0
    }
}

pub fn qpc_frequency() -> i64 {
    let mut frequency = 0;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut frequency);
    }
    frequency
}

// ---------------------------------------------------------------------------
// IPC over named pipes

#[derive(Clone, Copy, Debug)]
pub enum Endpoint {
    /// Served by the background process. Owning it is the single-instance lock.
    Background,
    /// Served by the window process, while one runs.
    Window,
}

fn pipe_name(endpoint: Endpoint) -> HSTRING {
    let mut session = 0;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
    }
    let role = match endpoint {
        Endpoint::Background => "",
        Endpoint::Window => "-ui",
    };
    let tag = paths::instance_tag();
    // Per login session, so two people signed in to one PC each get their own instance.
    HSTRING::from(format!(r"\\.\pipe\just-let-me-cook{tag}{role}-{session}"))
}

/// A kernel handle that is closed on drop.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Starts one overlapped read or write with `start` and waits up to
/// `timeout_ms` for it to finish, cancelling it after that. Returns the number
/// of bytes transferred.
fn overlapped_io(
    handle: HANDLE,
    timeout_ms: u32,
    start: impl FnOnce(*mut OVERLAPPED) -> ::windows::core::Result<()>,
) -> Option<u32> {
    unsafe {
        let event = Owned(CreateEventW(None, true, false, PCWSTR::null()).ok()?);
        let mut overlapped = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };
        match start(&mut overlapped) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                if WaitForSingleObject(event.0, timeout_ms) != WAIT_OBJECT_0 {
                    let _ = CancelIoEx(handle, Some(&raw const overlapped));
                }
            }
            Err(_) => return None,
        }
        // Waits for the cancellation too, so the buffer is free again on return.
        let mut transferred = 0;
        GetOverlappedResult(handle, &overlapped, &mut transferred, true).ok()?;
        Some(transferred)
    }
}

/// The listening end of a named pipe. Owning the pipe's first instance is
/// what makes a process the single instance of its kind.
pub struct PipeServer {
    pipe: Owned,
    /// Signaled when a client connects.
    connected: Owned,
    connect: Box<OVERLAPPED>,
}

// The handles may be used from any thread; the server moves to the window
// process's IPC thread.
unsafe impl Send for PipeServer {}

impl PipeServer {
    /// `None` when another process already serves this endpoint.
    pub fn first_instance(endpoint: Endpoint) -> Option<Self> {
        let name = pipe_name(endpoint);
        unsafe {
            let pipe = CreateNamedPipeW(
                &name,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64,
                64,
                0,
                None,
            );
            if pipe.is_invalid() {
                return None;
            }
            let pipe = Owned(pipe);
            let connected = Owned(CreateEventW(None, true, false, PCWSTR::null()).ok()?);
            let mut server = Self {
                pipe,
                connected,
                connect: Box::default(),
            };
            server.listen();
            Some(server)
        }
    }

    /// Wait on this; then call [`Self::serve`].
    pub fn event(&self) -> HANDLE {
        self.connected.0
    }

    fn listen(&mut self) {
        unsafe {
            let _ = ResetEvent(self.connected.0);
            *self.connect = OVERLAPPED {
                hEvent: self.connected.0,
                ..Default::default()
            };
            match ConnectNamedPipe(self.pipe.0, Some(&raw mut *self.connect)) {
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {}
                // Connected already (ERROR_PIPE_CONNECTED) or failed: `serve` sorts it out.
                _ => {
                    let _ = SetEvent(self.connected.0);
                }
            }
        }
    }

    /// Serves the client that just connected, then listens for the next one.
    pub fn serve(&mut self, handler: impl FnOnce(Command) -> Reply) {
        let pipe = self.pipe.0;
        let mut message = [0u8; 64];
        let read = overlapped_io(pipe, 500, |o| unsafe {
            ReadFile(pipe, Some(&mut message), None, Some(o))
        });
        if let Some(command) = read.and_then(|n| Command::parse(&message[..n as usize])) {
            let reply = [handler(command).byte()];
            let _ = overlapped_io(pipe, 500, |o| unsafe {
                WriteFile(pipe, Some(&reply), None, Some(o))
            });
            // Wait for the client to hang up: disconnecting first would
            // discard the reply before it's read.
            let mut rest = [0u8; 1];
            let _ = overlapped_io(pipe, 500, |o| unsafe {
                ReadFile(pipe, Some(&mut rest), None, Some(o))
            });
        }
        unsafe {
            let _ = DisconnectNamedPipe(pipe);
        }
        self.listen();
    }
}

#[derive(Debug)]
pub enum SendError {
    /// Nobody serves the endpoint.
    NotRunning,
    Failed,
}

/// Sends `command` to `endpoint` and waits for the reply.
pub fn send(endpoint: Endpoint, command: Command, timeout_ms: u32) -> Result<Reply, SendError> {
    let name = pipe_name(endpoint);
    let mut busy_waits = 0;
    let pipe = loop {
        let opened = unsafe {
            CreateFileW(
                &name,
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        };
        match opened {
            Ok(handle) => break Owned(handle),
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() && busy_waits < 3 => {
                busy_waits += 1;
                unsafe {
                    let _ = WaitNamedPipeW(&name, timeout_ms);
                }
            }
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {
                return Err(SendError::NotRunning);
            }
            Err(_) => return Err(SendError::Failed),
        }
    };
    let handle = pipe.0;
    let message = command.as_str().as_bytes();
    overlapped_io(handle, timeout_ms, |o| unsafe {
        WriteFile(handle, Some(message), None, Some(o))
    })
    .ok_or(SendError::Failed)?;
    let mut reply = [0u8; 1];
    match overlapped_io(handle, timeout_ms, |o| unsafe {
        ReadFile(handle, Some(&mut reply), None, Some(o))
    }) {
        Some(1) => Ok(Reply::from_byte(reply[0])),
        _ => Err(SendError::Failed),
    }
}

/// Serves the window process's end of the IPC on a small thread of its own.
/// Each command goes through `relay` to the UI thread, and `wake` makes the
/// UI thread look at it; its answer, or `Busy` while it's busy, goes back to
/// the sender (`ipc::Relay`).
pub fn serve_window_requests(
    mut server: PipeServer,
    mut relay: Relay,
    wake: impl Fn() + Send + 'static,
) {
    let spawned = std::thread::Builder::new()
        .name("ipc".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            loop {
                unsafe {
                    WaitForSingleObject(server.event(), INFINITE);
                }
                server.serve(|command| {
                    let reply = relay.relay(command, &wake);
                    match reply {
                        Reply::Busy => trace::mark("ui_ipc_busy"),
                        Reply::Hung => trace::mark("ui_ipc_hung"),
                        _ => {}
                    }
                    reply
                });
            }
        });
    if spawned.is_err() {
        trace::mark("ui_ipc_thread_failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_parse() {
        assert_eq!(
            parse_hotkey("Ctrl+Alt+Space"),
            Ok((MOD_CONTROL | MOD_ALT, 0x20))
        );
        assert_eq!(
            parse_hotkey("ctrl + alt + shift + f9"),
            Ok((MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x78))
        );
        assert_eq!(
            parse_hotkey("Win+Alt+K"),
            Ok((MOD_ALT | MOD_WIN, u32::from(b'K')))
        );
        assert_eq!(parse_hotkey("F12"), Ok((HOT_KEY_MODIFIERS(0), 0x7b)));
        // Too few modifiers for a letter (step 7, Decision 3), or no key.
        assert_eq!(parse_hotkey("Ctrl+K"), Err(crate::hotkey::NEEDS_MODIFIERS));
        for bad in [
            "",
            "Ctrl+Alt",
            "Ctrl+A+B",
            "Ctrl+F25",
            "Ctrl+Hyper+Space",
            "Ctrl+é",
        ] {
            assert_eq!(
                parse_hotkey(bad),
                Err(crate::hotkey::UNKNOWN_KEY),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn the_tray_icon_is_a_32_bit_icon_of_the_small_icon_size() {
        use ::windows::Win32::{
            Graphics::Gdi::{BITMAP, GetObjectW},
            UI::WindowsAndMessaging::GetIconInfo,
        };
        let icon = make_icon([0x4e, 0x79, 0xa7]).expect("CreateIconIndirect");
        unsafe {
            let mut info = ICONINFO::default();
            GetIconInfo(icon, &mut info).unwrap();
            let mut bitmap = BITMAP::default();
            let size = size_of::<BITMAP>() as i32;
            assert_eq!(
                GetObjectW(info.hbmColor.into(), size, Some((&raw mut bitmap).cast())),
                size
            );
            let expected = GetSystemMetrics(SM_CXSMICON).clamp(16, 64);
            assert_eq!(
                (bitmap.bmWidth, bitmap.bmHeight, bitmap.bmBitsPixel),
                (expected, expected, 32)
            );
            let _ = DeleteObject(info.hbmColor.into());
            let _ = DeleteObject(info.hbmMask.into());
            DestroyIcon(icon).unwrap();
        }
    }

    #[test]
    fn wide_text_is_cut_and_terminated() {
        let mut buffer = [0xffffu16; 8];
        copy_wide(&mut buffer, "Webapp · Fix login");
        assert_eq!(String::from_utf16_lossy(&buffer[..7]), "Webapp ");
        assert_eq!(buffer[7], 0);
        assert_eq!(menu_text("R&D").to_string(), "R&&D");
    }

    #[test]
    fn files_map_read_only_and_saved_positions_are_checked() {
        let exe = std::env::current_exe().unwrap();
        let bytes = map_file(&exe).expect("maps the test executable");
        assert_eq!(bytes.len() as u64, std::fs::metadata(&exe).unwrap().len());
        assert_eq!(&bytes[..2], b"MZ");
        assert!(map_file(std::path::Path::new("no such file.ttf")).is_none());
        // Far off every monitor; the primary monitor's corner is always on one.
        assert!(!title_bar_visible(-40_000.0, -40_000.0, 800.0));
        assert!(title_bar_visible(0.0, 0.0, 800.0));
    }
}
