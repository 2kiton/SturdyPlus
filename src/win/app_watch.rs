//! Everything to do with other apps: which one is in front, where its window
//! is, and closing it. The Windows twin of `mac/app_watch.rs`.
//!
//! `app.rs` decides whether the app in front deserves to be chased, and
//! `pet_controller.rs` runs the chase and calls `quit` when the pet gets there.
//! `app_picker.rs` asks `programs_with_windows` which apps to offer in
//! Settings.
//!
//! Apps are known by their program's file name, such as "Discord.exe" (see
//! `HostileApp` in `logic/settings.rs`). None of this needs the user to
//! grant a permission or the app to run as administrator: Windows lets any
//! app watch which window is in front, see where windows are, and close
//! programs the same user started.
//!
//! A few programs only draw another program's windows, such as Steam's web
//! helper (see `HELPERS` in `logic/settings.rs`). When one is in front, the
//! app is the program it belongs to: the pet runs to the helper's window but
//! closes that program.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_SYSTEM_FOREGROUND, EnumWindows, GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetWindow,
    GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    KillTimer, PostMessageW, SetTimer, WINEVENT_OUTOFCONTEXT, WM_CLOSE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

use crate::logic::settings::helped_program;
use crate::win::screens::Screen;

/// How long an app gets to close politely before it is forced to, in
/// milliseconds. As on the Mac. Apps that ask "Save changes?" are forced
/// after this too, which is why the README warns that unsaved work can be
/// lost. Discord and Steam only hide in the tray when their window is
/// closed, so it is usually the forcing that quits them.
const FORCE_QUIT_DELAY: u32 = 1500;

/// Where the close button's middle is, measured in points from the window's
/// top-right corner. This is where Windows puts it on standard windows (46
/// by 32 points); Discord and Steam draw theirs about here too.
const CLOSE_BUTTON_OFFSET: (f64, f64) = (23.0, 16.0);

/// Windows smaller than this, in points, are skipped: they are usually
/// menus, tooltips or invisible helpers rather than the app's real window.
const SMALLEST_WINDOW: (f64, f64) = (100.0, 50.0);

/// An app that is running, with the name the settings list it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtherApp {
    /// Its process number. Windows may give the same number to another
    /// program once this one ends, so it is checked again before closing.
    pub pid: u32,
    /// Such as "Discord.exe".
    pub program: String,
    /// The process whose windows the app shows, and its program. The same
    /// as above, unless the app draws them with a helper.
    window_pid: u32,
    window_program: String,
}

/// Calls `action` whenever a different window comes to the front, in any
/// app, including this one: switching to Sturdy+ calls off a chase, as
/// `front_app` is then `None`.
///
/// Windows delivers the news through the app's message loop, like any other
/// message, so `action` may run whenever the app calls into Windows.
pub fn on_front_app_changed(action: fn()) {
    FRONT_APP_ACTION.with(|slot| *slot.borrow_mut() = Some(action));
    // SAFETY: `front_window_changed` matches what Windows expects. "Out of
    // context" means Windows calls it here, rather than loading this program
    // into other apps. The hook lasts until the app quits.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(front_window_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.is_invalid() {
        eprintln!("Can't watch which app is in front, so the pet won't chase apps.");
    }
}

thread_local! {
    /// What `on_front_app_changed` was given.
    static FRONT_APP_ACTION: RefCell<Option<fn()>> = const { RefCell::new(None) };
    /// Apps asked to close, waiting to be forced: the timer's number and the
    /// program. See `quit`.
    static CLOSING: RefCell<Vec<(usize, Process)>> = const { RefCell::new(Vec::new()) };
}

extern "system" fn front_window_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    // Copied out first, so nothing is borrowed while it runs.
    let action = FRONT_APP_ACTION.with(|slot| *slot.borrow());
    if let Some(action) = action {
        action();
    }
}

/// The app the user is using now, unless it is this one or can't be looked
/// at, such as one run as administrator on some systems.
pub fn front_app() -> Option<OtherApp> {
    // SAFETY: plain calls.
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    app_of(window_pid(window))
}

/// The app that the program with process number `pid` counts as: itself,
/// or the program it is a helper for. `None` for this app, or one that
/// can't be looked at.
fn app_of(pid: u32) -> Option<OtherApp> {
    // SAFETY: a plain call.
    if pid == 0 || pid == unsafe { GetCurrentProcessId() } {
        return None;
    }
    let process = Process::open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let program = process.program()?;
    let app = OtherApp {
        pid,
        program: program.clone(),
        window_pid: pid,
        window_program: program.clone(),
    };
    // A helper's window counts as the program it belongs to, if that
    // program really is the one that started it.
    let Some(owner) = helped_program(&program) else {
        return Some(app);
    };
    let Some(parent) = parent_of(pid) else {
        return Some(app);
    };
    let Some(parent_process) = Process::open(parent, PROCESS_QUERY_LIMITED_INFORMATION) else {
        return Some(app);
    };
    // Windows keeps a process's parent number after the parent ends, and may
    // give it to a new program. A real parent started before its child.
    let is_owner = parent_process
        .program()
        .is_some_and(|name| name.eq_ignore_ascii_case(owner))
        && matches!(
            (parent_process.started(), process.started()),
            (Some(parent), Some(child)) if parent < child
        );
    if !is_owner {
        return Some(app);
    }
    Some(OtherApp {
        pid: parent,
        program: owner.to_owned(),
        ..app
    })
}

/// The programs with a window in the taskbar, as the file each one was
/// started from, for the "Add App…" menu in Settings. A helper's windows
/// count as the program it belongs to, as in `front_app`. Not this app, and
/// each program only once, in the order of their windows from front to back.
pub fn programs_with_windows() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for window in top_level_windows(None) {
        if !is_taskbar_window(window) {
            continue;
        }
        let path = app_of(window_pid(window))
            .and_then(|app| Process::open(app.pid, PROCESS_QUERY_LIMITED_INFORMATION))
            .and_then(|process| process.path());
        // Apps are known by their program's file name alone, so two copies
        // of one program in different folders count once. File names
        // aren't case-sensitive on Windows.
        let same_name = |a: &PathBuf, b: &PathBuf| match (a.file_name(), b.file_name()) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        };
        if let Some(path) = path
            && !found.iter().any(|known| same_name(known, &path))
        {
            found.push(path);
        }
    }
    found
}

/// The process number of the program that started this one.
fn parent_of(pid: u32) -> Option<u32> {
    // SAFETY: plain calls. The snapshot is closed below, and `entry` says its
    // own size as Windows requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut parent = None;
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            if entry.th32ProcessID == pid {
                parent = Some(entry.th32ParentProcessID);
                break;
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        parent
    }
}

/// Where the close button of the app's front window is, in pixels. `None` if
/// it has no window on screen, such as Discord after its window is closed.
pub fn close_button(app: &OtherApp) -> Option<POINT> {
    let window = front_window(app.window_pid)?;
    let frame = frame(window)?;
    // The button's size depends on the scale of the display it is on.
    let screen = Screen::at(frame.right - 1, frame.top);
    Some(POINT {
        x: frame.right - screen.pixels(CLOSE_BUTTON_OFFSET.0),
        y: frame.top + screen.pixels(CLOSE_BUTTON_OFFSET.1),
    })
}

/// Asks the app to close, the same way its close button does. If it is
/// still running after `FORCE_QUIT_DELAY`, it is ended.
pub fn quit(app: &OtherApp) {
    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
    let Some(process) = Process::open(app.pid, access) else {
        return; // It has gone already, or isn't ours to close.
    };
    // Its number may have been given to another program since it was seen.
    // Holding `process` open from here on means the number can't be reused
    // until it is let go.
    let same_program = process
        .program()
        .is_some_and(|program| program.eq_ignore_ascii_case(&app.program));
    if !same_program {
        return;
    }
    // Its windows, which may be a helper's. The helper is checked the same
    // way, and held open while its windows are closed, so another program's
    // windows are never closed.
    let helper = (app.window_pid != app.pid)
        .then(|| Process::open(app.window_pid, PROCESS_QUERY_LIMITED_INFORMATION))
        .flatten()
        .filter(|helper| {
            helper
                .program()
                .is_some_and(|program| program.eq_ignore_ascii_case(&app.window_program))
        });
    if app.window_pid == app.pid || helper.is_some() {
        for window in top_level_windows(Some(app.window_pid)) {
            // SAFETY: a plain call. If the window has gone, it fails
            // harmlessly.
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
    drop(helper);
    // SAFETY: `force_quit` matches what Windows expects. With no window
    // given, Windows picks the timer's number and returns it.
    let id = unsafe { SetTimer(None, 0, FORCE_QUIT_DELAY, Some(force_quit)) };
    if id != 0 {
        CLOSING.with(|closing| closing.borrow_mut().push((id, process)));
    }
}

/// Called by Windows `FORCE_QUIT_DELAY` after `quit`: ends the program if it
/// is still running.
extern "system" fn force_quit(_window: HWND, _message: u32, id: usize, _time: u32) {
    // SAFETY: `id` came from `SetTimer`. It only needs to run once.
    let _ = unsafe { KillTimer(None, id) };
    let process = CLOSING.with(|closing| {
        let mut closing = closing.borrow_mut();
        let index = closing.iter().position(|(timer, _)| *timer == id)?;
        Some(closing.remove(index).1)
    });
    if let Some(process) = process
        && process.is_running()
    {
        // SAFETY: the handle was opened with permission to end it.
        let _ = unsafe { TerminateProcess(process.0, 1) };
    }
}

/// A program that is open for looking at or closing. Let go when dropped.
struct Process(HANDLE);

impl Process {
    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Self> {
        // SAFETY: a plain call. It fails for programs we may not touch.
        unsafe { OpenProcess(access, false, pid) }.ok().map(Self)
    }

    /// The program's file name, such as "Discord.exe".
    fn program(&self) -> Option<String> {
        let path = self.path()?;
        Some(path.file_name()?.to_string_lossy().into_owned())
    }

    /// Where the program's file is, such as "C:\...\Discord.exe".
    fn path(&self) -> Option<PathBuf> {
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        // SAFETY: `path` has room for `length` characters, and Windows sets
        // `length` to how many it wrote.
        unsafe {
            QueryFullProcessImageNameW(
                self.0,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )
        }
        .ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&path[..length as usize])))
    }

    /// When it started, in Windows' units, for comparing. `None` if Windows
    /// won't say.
    fn started(&self) -> Option<u64> {
        let mut created = FILETIME::default();
        let (mut ended, mut kernel, mut user) = Default::default();
        // SAFETY: valid places for Windows to write the answers.
        unsafe { GetProcessTimes(self.0, &mut created, &mut ended, &mut kernel, &mut user) }
            .ok()?;
        Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
    }

    fn is_running(&self) -> bool {
        // SAFETY: a plain call. Waiting no time at all just checks.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle came from `OpenProcess` and is only closed here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn window_pid(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` is a valid place for the answer.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// The app's window the user is looking at: the one in front if it is the
/// app's, or else its highest one on screen.
fn front_window(pid: u32) -> Option<HWND> {
    // SAFETY: a plain call.
    let front = unsafe { GetForegroundWindow() };
    if window_pid(front) == pid && is_real_window(front) {
        return Some(front);
    }
    // Windows lists them from the front to the back.
    top_level_windows(Some(pid))
        .into_iter()
        .find(|window| is_real_window(*window))
}

/// Every window on screen that isn't inside another one: the program's, or
/// every program's if `pid` is `None`.
fn top_level_windows(pid: Option<u32>) -> Vec<HWND> {
    let mut found = (pid, Vec::new());
    // SAFETY: `collect` only uses `found` during this call.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut found as isize));
    }
    found.1
}

extern "system" fn collect(window: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `top_level_windows` passes a pointer to its `found`, which
    // lives until `EnumWindows` returns.
    let (pid, windows) = unsafe { &mut *(found.0 as *mut (Option<u32>, Vec<HWND>)) };
    let theirs = pid.is_none_or(|pid| window_pid(window) == pid);
    // SAFETY: a plain call.
    if theirs && unsafe { IsWindowVisible(window) }.as_bool() {
        windows.push(window);
    }
    true.into() // Keep going.
}

/// Whether it is an ordinary window the user can see: not minimised, hidden
/// on another virtual desktop, a floating tool palette or too small.
fn is_real_window(window: HWND) -> bool {
    // SAFETY: plain calls.
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return false;
        }
    }
    if is_tool_window(window) || is_cloaked(window) {
        return false;
    }
    let Some(frame) = frame(window) else {
        return false;
    };
    let screen = Screen::at(frame.left, frame.top);
    frame.right - frame.left >= screen.pixels(SMALLEST_WINDOW.0)
        && frame.bottom - frame.top >= screen.pixels(SMALLEST_WINDOW.1)
}

/// Whether a window is one of an app's main windows, with a button in the
/// taskbar. Windows gives one to a shown window unless it is a floating
/// tool palette or belongs to another window (as dialog boxes do), and to
/// any shown window that asks for one (`WS_EX_APPWINDOW`), as some apps'
/// main windows belong to a hidden one. Untitled windows are left out too,
/// as there'd be nothing to tell them apart by. Minimised ones count.
fn is_taskbar_window(window: HWND) -> bool {
    // SAFETY: plain calls. `GetWindow` fails if there is no owner.
    let (shown, owned, titled, asks) = unsafe {
        (
            IsWindowVisible(window).as_bool(),
            GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()),
            GetWindowTextLengthW(window) > 0,
            GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_APPWINDOW.0 != 0,
        )
    };
    let gets_button = asks || (!owned && !is_tool_window(window));
    shown && titled && gets_button && !is_cloaked(window)
}

fn is_tool_window(window: HWND) -> bool {
    // SAFETY: a plain call.
    unsafe { GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 }
}

/// Whether Windows is hiding the window, for example because it is on
/// another virtual desktop.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked: u32 = 0;
    // SAFETY: `cloaked` is the kind of value this setting writes.
    let _ = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    cloaked != 0
}

/// The window's edges as they look, in pixels. (Its plain size includes an
/// invisible border for resizing, which would put the close button wrong.)
fn frame(window: HWND) -> Option<RECT> {
    let mut frame = RECT::default();
    // SAFETY: `frame` is the kind of value this setting writes.
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .ok()?;
    Some(frame)
}
