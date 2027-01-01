//! The Windows key. A keyboard hook on its own small thread (nothing drawn there, so typing never
//! waits). Over programs with administrator rights the hook hears nothing. There a hot key tells
//! that the Windows key went down, and Windows' own Start menu is closed when it takes the focus, just
//! before it is drawn. The last net is Windows' message that its Start menu opened.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::*};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::implement;

use crate::util;

/// Marks our own keystrokes, so the hook lets them pass.
pub const MAGIC: usize = 0x4742_5354;

static MAIN: AtomicIsize = AtomicIsize::new(0);
/// our menu
pub static OWN: AtomicIsize = AtomicIsize::new(0);
/// the window in front last that is neither our menu nor Windows'
static UNDER: AtomicIsize = AtomicIsize::new(0);
static MSG_TOGGLE: AtomicIsize = AtomicIsize::new(0);
static MSG_NATIVE: AtomicIsize = AtomicIsize::new(0);
pub static WIN_KEY: AtomicBool = AtomicBool::new(false);
pub static CTRL_ESC: AtomicBool = AtomicBool::new(false);
pub static SHIFT_NATIVE: AtomicBool = AtomicBool::new(true);
/// until then (ticks) Windows' own Start menu may open
static NATIVE_OK: AtomicU64 = AtomicU64::new(0);
/// when a hot key told of the Windows key (ticks), as long as nothing came of it
static HEARD: AtomicU64 = AtomicU64::new(0);

/// What the hook remembers between two keys.
#[derive(Default)]
pub struct Keys {
    win: bool,
    clean: bool,
    esc: bool,
}
#[derive(PartialEq, Debug, Clone, Copy)]
pub enum Do {
    Pass,
    /// keep the key from everyone else
    Eat,
    EatOpen,
    /// Windows' own menu is meant
    Native,
    /// with a harmless key in between: Windows then does not see the Windows key as pressed alone
    Open,
}
pub struct Now {
    pub held: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub win_key: bool,
    pub ctrl_esc: bool,
    pub shift_native: bool,
}

impl Keys {
    /// Decides without touching anything, so it can be tested. `held`: the Windows key was
    /// really down before this event (after locking the PC its release is never seen).
    pub fn step(&mut self, vk: VIRTUAL_KEY, down: bool, n: &Now) -> Do {
        if vk == VK_LWIN || vk == VK_RWIN {
            if down {
                if self.win && n.held {
                    return Do::Pass; // repeated
                }
                self.win = true;
                // with another key held already it is a combination, or meant for Windows
                self.clean = n.win_key && !n.ctrl && !n.alt && !(n.shift && n.shift_native);
                return Do::Pass;
            }
            let open = self.win && self.clean;
            self.win = false;
            self.clean = false;
            return if open { Do::Open } else { Do::Pass };
        }
        if down {
            self.clean = false;
        }
        if vk == VK_ESCAPE {
            if down && !n.ctrl_esc && n.ctrl && !n.shift && !n.alt {
                return Do::Native;
            }
            if down && n.ctrl_esc && n.ctrl && !n.shift && !n.alt && !self.win {
                let first = !self.esc;
                self.esc = true;
                return if first { Do::EatOpen } else { Do::Eat };
            }
            if !down && self.esc {
                self.esc = false;
                return Do::Eat;
            }
        }
        Do::Pass
    }
}

thread_local!(static KEYS: std::cell::RefCell<Keys> = Default::default());

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: MAGIC } } }
}
pub fn send(keys: &[(VIRTUAL_KEY, bool)]) -> bool {
    let v: Vec<INPUT> = keys.iter().map(|(k, up)| key(*k, *up)).collect();
    unsafe { SendInput(&v, size_of::<INPUT>() as i32) as usize == v.len() }
}
/// No program uses this key.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

unsafe extern "system" fn hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if k.dwExtraInfo != MAGIC {
                let down = w.0 as u32 == WM_KEYDOWN || w.0 as u32 == WM_SYSKEYDOWN;
                // (a test is not to depend on what somebody types meanwhile)
                let is = |v: VIRTUAL_KEY| !cfg!(test) && GetAsyncKeyState(v.0 as i32) < 0;
                let n = Now {
                    held: is(VIRTUAL_KEY(k.vkCode as u16)),
                    shift: is(VK_SHIFT),
                    ctrl: is(VK_CONTROL),
                    alt: is(VK_MENU),
                    win_key: WIN_KEY.load(Relaxed),
                    ctrl_esc: CTRL_ESC.load(Relaxed),
                    shift_native: SHIFT_NATIVE.load(Relaxed),
                };
                let vk = VIRTUAL_KEY(k.vkCode as u16);
                if down && n.shift_native && n.shift && (vk == VK_LWIN || vk == VK_RWIN) {
                    allow_native();
                }
                let open = || {
                    let _ = PostMessageW(Some(HWND(MAIN.load(Relaxed) as *mut _)), MSG_TOGGLE.load(Relaxed) as u32, WPARAM(0), LPARAM(0));
                };
                match KEYS.with(|s| s.borrow_mut().step(vk, down, &n)) {
                    Do::Pass => {}
                    Do::Native => allow_native(),
                    Do::Eat => return LRESULT(1),
                    Do::EatOpen => {
                        open();
                        return LRESULT(1);
                    }
                    Do::Open => {
                        // Sent from in here a key arrives before the one being reported. So only at the
                        // release it lies between press and release of the Windows key.
                        send(&[(NOTHING, false), (NOTHING, true)]);
                        open();
                    }
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

// ---------------------------------------------------------------- over programs with more rights

/// The Windows key went down where the hook hears nothing. Which keys follow is not to be seen
/// there; what comes to the front tells.
#[derive(Default)]
struct Blind(Option<Press>);
#[derive(Clone, Copy, PartialEq, Debug)]
struct Press {
    /// when (ticks)
    at: u64,
    /// the screen that was in use
    screen: isize,
    /// a game had the whole screen
    game: bool,
}
impl Blind {
    /// Longer ago it may have been anything.
    const LONG: u64 = 1500;
    /// Something came to the front.
    /// `host`: it is the program of Windows' Start menu, which shows its search too. `held`: a key is
    /// still down. The search comes at once (Win+S: 4 ms), the Start menu when the key is let go.
    /// `sure`: a Windows key would have been told. `ctrl_esc`: Ctrl+Esc is ours as well.
    fn front(&mut self, now: u64, host: bool, held: bool, sure: bool, ctrl_esc: bool) -> Came {
        match self.0.take() {
            Some(p) if host && !held && now.saturating_sub(p.at) <= Self::LONG => Came::Key(p),
            None if host && sure && !ctrl_esc => Came::Left,
            _ => Came::Other,
        }
    }
}
#[derive(PartialEq, Debug)]
enum Came {
    /// Windows' Start menu, by the Windows key alone
    Key(Press),
    /// it as well, but by Ctrl+Esc, which is left to Windows (or its search)
    Left,
    Other,
}
thread_local! {
    static BLIND: std::cell::RefCell<Blind> = Default::default();
    /// are the hot keys on, and did Windows take those for the Windows key alone?
    static HOT: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
    /// had the last program in front more rights?
    static HIGH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// timer and round of closing Windows' menu
    static CLOSING: std::cell::Cell<(usize, u32)> = const { std::cell::Cell::new((0, 0)) };
}

/// Is this one of the programs that show Windows' Start menu?
pub fn is_start(program: &str) -> bool {
    matches!(program, "startmenuexperiencehost.exe" | "searchhost.exe" | "searchapp.exe")
}
/// How much a program may do; None if it does not even tell.
fn rights(pid: u32) -> Option<u32> {
    use windows::Win32::Security::*;
    use windows::Win32::System::Threading::*;
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut t = HANDLE::default();
        let ok = OpenProcessToken(p, TOKEN_QUERY, &mut t).is_ok();
        let _ = CloseHandle(p);
        if !ok {
            return None;
        }
        // (as u64, so it lies right for the structure)
        let mut b = [0u64; 16];
        let mut n = 0;
        let r = GetTokenInformation(t, TokenIntegrityLevel, Some(b.as_mut_ptr() as *mut _), size_of_val(&b) as u32, &mut n);
        let _ = CloseHandle(t);
        r.ok()?;
        let sid = (*(b.as_ptr() as *const TOKEN_MANDATORY_LABEL)).Label.Sid;
        Some(*GetSidSubAuthority(sid, (*GetSidSubAuthorityCount(sid)).saturating_sub(1) as u32))
    }
}
/// Does Windows keep the keys for this window from us?
fn above(w: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
    pid != 0 && rights(pid).is_none_or(|r| Some(r) > rights(std::process::id()))
}
/// The hot keys only while they are needed: a hot key keeps the Windows key from the program in front.
fn hot(front: HWND) {
    let was = HOT.get().0;
    let what = if front.is_invalid() || front.0 as isize == OWN.load(Relaxed) || is_start(&front_of(front)) {
        What::Menu
    } else if matches!(crate::taskbar::class(front).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
        What::Bar
    } else {
        What::Program(above(front))
    };
    let (need, high) = needed(what, HIGH.get());
    HIGH.set(high);
    let on = WIN_KEY.load(Relaxed) && need;
    if was == on {
        return;
    }
    let mut all = on;
    for (i, (m, k)) in [(MOD_WIN, VK_LWIN), (MOD_WIN, VK_RWIN), (MOD_WIN | MOD_SHIFT, VK_LWIN), (MOD_WIN | MOD_SHIFT, VK_RWIN)].into_iter().enumerate() {
        unsafe {
            // taken by another program: the last net is left
            // (held, it tells again and again: then it is not long ago when let go)
            let ok = if on { RegisterHotKey(None, i as i32 + 1, m, k.0 as u32) } else { UnregisterHotKey(None, i as i32 + 1) }.is_ok();
            all &= ok || i > 1;
        }
    }
    HOT.set((on, all));
}
#[derive(Clone, Copy)]
enum What {
    /// ours or Windows', or nobody
    Menu,
    Bar,
    /// has it more rights?
    Program(bool),
}
/// Are the hot keys needed, and had the last program more rights? At the taskbar that one counts: coming
/// from it the hook still hears nothing there.
fn needed(what: What, high: bool) -> (bool, bool) {
    match what {
        What::Menu => (false, high),
        What::Bar => (high, high),
        What::Program(h) => (h, h),
    }
}
/// The Windows key went down and the hook did not hear it.
fn pressed(id: usize) {
    if id > 2 && SHIFT_NATIVE.load(Relaxed) {
        return allow_native();
    }
    unsafe {
        // asked while the program is still in front
        let screen = windows::Win32::Graphics::Gdi::MonitorFromWindow(GetForegroundWindow(), windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY).0 as isize;
        let at = GetTickCount64();
        BLIND.with(|b| b.borrow_mut().0 = Some(Press { at, screen, game: full_screen_game() }));
        HEARD.store(at, Relaxed);
    }
}
/// A game has the whole screen for itself.
pub fn full_screen_game() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}
unsafe extern "system" fn came(_: windows::Win32::UI::Accessibility::HWINEVENTHOOK, _: u32, w: HWND, _: i32, _: i32, _: u32, _: u32) {
    unsafe {
        let now = GetTickCount64();
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        let host = is_start(&program(pid));
        // after Alt+Tab these messages come in the wrong order: what is in front now counts
        let f = GetForegroundWindow();
        let f = if f.is_invalid() { w } else { f };
        let other = |x: HWND| x.0 as isize != OWN.load(Relaxed);
        if !host && other(w) {
            UNDER.store(w.0 as isize, Relaxed);
        }
        if f != w && other(f) && !is_start(&front_program()) {
            UNDER.store(f.0 as isize, Relaxed);
        }
        let held = [VK_LWIN, VK_RWIN, VK_S, VK_Q, VK_LBUTTON].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0);
        match BLIND.with(|b| b.borrow_mut().front(now, host, held, HOT.get().1, CTRL_ESC.load(Relaxed))) {
            Came::Key(p) if ours() => {
                close();
                let _ = PostMessageW(Some(HWND(MAIN.load(Relaxed) as *mut _)), MSG_NATIVE.load(Relaxed) as u32, WPARAM(if p.game { 2 } else { 1 }), LPARAM(p.screen));
            }
            // it says that it is open in a moment; a press of the Windows key after that counts again
            Came::Left => {
                NATIVE_OK.fetch_max(now + 300, Relaxed);
            }
            _ => {}
        }
        // (after the message, so whoever waits for it finds it)
        HEARD.store(0, Relaxed);
        hot(f);
    }
}
/// Closes Windows' Start menu, and looks a few times whether it is gone. (A key that arrives before it is
/// ready gets lost: the sooner the next one, the less is seen of it.)
fn close() {
    unsafe {
        // not our own menu, should that be in front by now
        if is_start(&front_program()) {
            send(&[(VK_ESCAPE, false), (VK_ESCAPE, true)]);
        }
        let t = CLOSING.get().0;
        CLOSING.set((SetTimer(None, t, 20, None), 0));
    }
}
fn closing(id: usize) {
    let n = CLOSING.get().1 + 1;
    if is_start(&front_program()) {
        send(&[(VK_ESCAPE, false), (VK_ESCAPE, true)]);
    }
    if n < 18 {
        CLOSING.set((id, n));
    } else {
        let _ = unsafe { KillTimer(None, id) };
        CLOSING.set((0, 0));
    }
}
const WM_CLOSE_IT: u32 = WM_APP + 1;
/// Closes Windows' Start menu, from any thread.
pub fn close_native() {
    unsafe {
        let _ = PostThreadMessageW(THREAD.load(Relaxed) as u32, WM_CLOSE_IT, WPARAM(0), LPARAM(0));
    }
}

static THREAD: AtomicU64 = AtomicU64::new(0);

/// Starts the hook thread. It renews the hook every minute: Windows drops one silently
/// when the PC was too busy to answer in time.
/// `native`: message with 1 when Windows' own menu was closed for ours, with 0 when it opened.
pub fn start(main: HWND, toggle: u32, native: u32) {
    MAIN.store(main.0 as isize, Relaxed);
    MSG_TOGGLE.store(toggle as isize, Relaxed);
    MSG_NATIVE.store(native as isize, Relaxed);
    let r = std::thread::Builder::new().name("keys".into()).stack_size(256 * 1024).spawn(|| unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        THREAD.store(GetCurrentThreadId() as u64, Relaxed);
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let set = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(inst.into()), 0).map_err(|e| util::log(&format!("keyboard hook: {e}"))).ok();
        let mut h = set();
        SetTimer(None, 0, 60_000, None);
        let front = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(came), 0, 0, WINEVENT_OUTOFCONTEXT);
        UNDER.store(GetForegroundWindow().0 as isize, Relaxed);
        hot(GetForegroundWindow());
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_HOTKEY {
                pressed(m.wParam.0);
            } else if m.message == WM_CLOSE_IT {
                close();
            } else if m.message == WM_TIMER && m.wParam.0 == CLOSING.get().0 {
                closing(m.wParam.0);
            } else if m.message == WM_TIMER || m.message == WM_APP {
                // the new one first, so no key falls in between
                let n = set();
                if n.is_some() {
                    if let Some(o) = h.take() {
                        let _ = UnhookWindowsHookEx(o);
                    }
                    h = n;
                }
                if m.message == WM_APP {
                    KEYS.with(|k| *k.borrow_mut() = Keys::default());
                    BLIND.with(|b| *b.borrow_mut() = Blind::default());
                    HEARD.store(0, Relaxed);
                    hot(GetForegroundWindow());
                }
            }
        }
        // (the hot keys end with this thread)
        let _ = UnhookWinEvent(front);
        if let Some(o) = h {
            let _ = UnhookWindowsHookEx(o);
        }
    });
    if let Err(e) = r {
        util::log(&format!("keys: {e}"));
    }
}
/// After unlocking, waking up: fresh hook, nothing held.
pub fn renew() {
    unsafe {
        let _ = PostThreadMessageW(THREAD.load(Relaxed) as u32, WM_APP, WPARAM(0), LPARAM(0));
    }
}
pub fn stop() {
    unsafe {
        let _ = PostThreadMessageW(THREAD.load(Relaxed) as u32, WM_QUIT, WPARAM(0), LPARAM(0));
    }
}

// ---------------------------------------------------------------- Windows' own menu

fn allow_native() {
    NATIVE_OK.store(unsafe { GetTickCount64() } + 1500, Relaxed);
}
/// Is Windows' own Start menu to give way to ours now?
pub fn ours() -> bool {
    WIN_KEY.load(Relaxed) && unsafe { GetTickCount64() } > NATIVE_OK.load(Relaxed)
}
/// A hot key told of the Windows key, and Windows' menu has not taken the focus yet: that message
/// knows more, it is worth waiting for.
pub fn more_to_come() -> bool {
    unsafe { GetTickCount64() }.saturating_sub(HEARD.load(Relaxed)) <= Blind::LONG
}
/// What to do with the message that Windows' menu is open. `start`: it is in front. `more`: see
/// `more_to_come`. `round`: how often it was put off already. None: once more in a moment.
pub fn follow(start: bool, more: bool, round: isize) -> Option<bool> {
    // the first time always: the message that knows more may be waiting behind this one
    if round == 0 || round < 10 && (more || !start) { None } else { Some(start) }
}
/// One press of the key can be told twice: when Windows' menu took the focus (`early`) and when it
/// was open, in any order. `last`: how long ago ours was opened or closed for such a message, and for
/// which. True: this one is new.
pub fn new_press(last: Option<(bool, u128)>, early: bool) -> bool {
    // told early it is a press of its own, unless the other message was faster
    last.is_none_or(|(was, ms)| ms > 400 || was && early)
}
/// Windows' menu, when it opened and closed last (ticks).
static OPENED: AtomicU64 = AtomicU64::new(0);
static CLOSED: AtomicU64 = AtomicU64::new(0);
/// Did Windows' menu close and open again in the last `ms`? That takes another press of the key.
pub fn reopened(ms: u128) -> bool {
    anew(unsafe { GetTickCount64() }.saturating_sub(ms as u64), CLOSED.load(Relaxed), OPENED.load(Relaxed))
}
fn anew(since: u64, closed: u64, opened: u64) -> bool {
    closed > since && opened > closed
}
/// Our menu lost the focus. `ms`: how long ago it was opened in place of Windows' own. That one, closing,
/// gives the focus back to the program that had it, and does so twice: nobody meant to leave our menu.
/// `meant`: a mouse button or the key of Windows' search is down, so somebody did. `to`: who has it now.
pub fn given_back(ms: Option<u128>, meant: bool, to: Front) -> bool {
    !meant && to != Front::Other && ms.is_some_and(|ms| ms < 700)
}
#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Front {
    /// Windows' menu, the program our menu opened over, or nobody
    Before,
    Other,
}
/// A program with administrator rights in front keeps the mouse buttons to itself: there it is a click
/// when the mouse was moved onto it. (It was over it before: no telling. Windows gives the focus back much
/// sooner.) `before`, `now`: is the mouse over that program?
pub fn clicked_unseen(ms: u128, before: bool, now: bool) -> bool {
    ms > 300 && !before && now
}
/// The window our menu is opened over.
pub fn under() -> isize {
    UNDER.load(Relaxed)
}
pub fn front(under: isize) -> Front {
    let f = unsafe { GetForegroundWindow() };
    if f.is_invalid() || f.0 as isize == under || is_start(&front_program()) { Front::Before } else { Front::Other }
}
/// Opens Windows' own Start menu.
pub fn open_native() {
    allow_native();
    send(&[(VK_LWIN, false), (VK_LWIN, true)]);
}
/// The menu of the right mouse button on Start (Win+X).
pub fn open_quick() {
    send(&[(VK_LWIN, false), (VK_X, false), (VK_X, true), (VK_LWIN, true)]);
}

#[implement(IAppVisibilityEvents)]
struct Watch;
impl IAppVisibilityEvents_Impl for Watch_Impl {
    fn AppVisibilityOnMonitorChanged(&self, _: windows::Win32::Graphics::Gdi::HMONITOR, _: MONITOR_APP_VISIBILITY, _: MONITOR_APP_VISIBILITY) -> windows::core::Result<()> {
        Ok(())
    }
    fn LauncherVisibilityChange(&self, on: windows::core::BOOL) -> windows::core::Result<()> {
        if on.as_bool() { &OPENED } else { &CLOSED }.store(unsafe { GetTickCount64() }, Relaxed);
        if on.as_bool() && ours() {
            unsafe {
                let _ = PostMessageW(Some(HWND(MAIN.load(Relaxed) as *mut _)), MSG_NATIVE.load(Relaxed) as u32, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }
}

/// Keep the result alive as long as the messages are wanted.
/// `old`: the one to be replaced.
pub fn watch_native(old: Option<(IAppVisibility, u32)>) -> Option<(IAppVisibility, u32)> {
    unsafe {
        if let Some((v, n)) = old {
            let _ = v.Unadvise(n);
        }
        let v: IAppVisibility = CoCreateInstance(&AppVisibility, None, CLSCTX_ALL).map_err(|e| util::log(&format!("app visibility: {e}"))).ok()?;
        let w: IAppVisibilityEvents = Watch.into();
        let n = v.Advise(&w).map_err(|e| util::log(&format!("app visibility: {e}"))).ok()?;
        Some((v, n))
    }
}

/// Program file of the window in front, lower case.
pub fn front_program() -> String {
    front_of(unsafe { GetForegroundWindow() })
}
fn front_of(w: HWND) -> String {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
    program(pid)
}
pub fn program(pid: u32) -> String {
    use windows::Win32::System::Threading::*;
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        if r.is_err() {
            return String::new();
        }
        util::from_wide(&b).rsplit('\\').next().unwrap_or("").to_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn now() -> Now {
        Now { held: false, shift: false, ctrl: false, alt: false, win_key: true, ctrl_esc: true, shift_native: true }
    }
    #[test]
    fn alone_opens_combinations_do_not() {
        let mut k = Keys::default();
        assert_eq!(k.step(VK_LWIN, true, &now()), Do::Pass);
        assert_eq!(k.step(VK_LWIN, true, &Now { held: true, ..now() }), Do::Pass);
        assert_eq!(k.step(VK_LWIN, false, &now()), Do::Open);
        // Win+E
        k.step(VK_LWIN, true, &now());
        assert_eq!(k.step(VK_E, true, &now()), Do::Pass);
        k.step(VK_E, false, &now());
        assert_eq!(k.step(VK_LWIN, false, &now()), Do::Pass);
        // Shift+Win is Windows' own
        assert_eq!(k.step(VK_LWIN, true, &Now { shift: true, ..now() }), Do::Pass);
        assert_eq!(k.step(VK_LWIN, false, &now()), Do::Pass);
    }
    /// The real hook function, with key events as Windows hands them over.
    #[test]
    fn hook_reports_the_windows_key() {
        unsafe {
            let w = CreateWindowExW(Default::default(), windows::core::w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            MAIN.store(w.0 as isize, Relaxed);
            MSG_TOGGLE.store(WM_APP as isize + 77, Relaxed);
            WIN_KEY.store(true, Relaxed);
            let press = |vk: VIRTUAL_KEY, m: u32, extra: usize| {
                let k = KBDLLHOOKSTRUCT { vkCode: vk.0 as u32, dwExtraInfo: extra, ..Default::default() };
                hook(HC_ACTION as i32, WPARAM(m as usize), LPARAM(&k as *const _ as isize)).0
            };
            let opened = || {
                let mut m = MSG::default();
                PeekMessageW(&mut m, Some(w), WM_APP + 77, WM_APP + 77, PM_REMOVE).as_bool()
            };
            press(VK_LWIN, WM_KEYDOWN, 0);
            assert!(!opened());
            press(VK_LWIN, WM_KEYUP, 0);
            assert!(opened() && !opened());
            press(VK_LWIN, WM_KEYDOWN, 0);
            press(VK_E, WM_KEYDOWN, 0);
            press(VK_LWIN, WM_KEYUP, 0);
            assert!(!opened());
            // our own keystrokes do nothing
            press(VK_LWIN, WM_KEYDOWN, MAGIC);
            press(VK_LWIN, WM_KEYUP, MAGIC);
            assert!(!opened());
            WIN_KEY.store(false, Relaxed);
            let _ = DestroyWindow(w);
        }
    }
    #[test]
    fn unheard_key_opens_ours_only_alone() {
        let p = Press { at: 1000, screen: 7, game: false };
        let press = || Blind(Some(p));
        let front = |b: &mut Blind, now, host, held| b.front(now, host, held, true, true);
        assert_eq!(front(&mut press(), 1080, true, false), Came::Key(p));
        // another program came first (Win+E), the search was meant (Win+S), too long ago, not pressed
        let mut b = press();
        assert!(front(&mut b, 1080, false, false) == Came::Other && front(&mut b, 1200, true, false) == Came::Other);
        assert_eq!(front(&mut press(), 1080, true, true), Came::Other);
        assert_eq!(front(&mut press(), 1000 + Blind::LONG + 1, true, false), Came::Other);
        assert_eq!(front(&mut Blind::default(), 1080, true, false), Came::Other);
        // once per press
        let mut b = press();
        assert!(front(&mut b, 1080, true, false) == Came::Key(p) && front(&mut b, 1090, true, false) == Came::Other);
        // Ctrl+Esc is left to Windows: only its menu, only when a Windows key would have been told
        assert_eq!(Blind::default().front(1080, true, false, true, false), Came::Left);
        assert_eq!(Blind::default().front(1080, false, false, true, false), Came::Other);
        assert_eq!(Blind::default().front(1080, true, false, false, false), Came::Other);
        assert_eq!(press().front(1080, true, false, true, false), Came::Key(p));
        assert_eq!(press().front(1080, true, true, true, false), Came::Other);
    }
    #[test]
    fn one_press_told_twice_counts_once() {
        // (early, ms since the one before)
        let run = |v: &[(bool, u128)]| {
            let mut last: Option<bool> = None;
            v.iter()
                .filter(|(early, ms)| {
                    let new = new_press(last.map(|w| (w, *ms)), *early);
                    if new {
                        last = Some(*early);
                    }
                    new
                })
                .count()
        };
        assert_eq!(run(&[(true, 0), (false, 15)]), 1);
        assert_eq!(run(&[(false, 0), (true, 15)]), 1);
        assert_eq!(run(&[(true, 0), (false, 15), (false, 40)]), 1);
        // two quick presses, and one much later
        assert_eq!(run(&[(true, 0), (true, 250)]), 2);
        assert_eq!(run(&[(false, 0), (false, 900)]), 2);
    }
    #[test]
    fn late_message_waits_for_the_one_that_knows_more() {
        assert_eq!(follow(true, false, 0), None);
        assert_eq!(follow(true, true, 3), None);
        assert_eq!(follow(false, false, 3), None);
        assert_eq!(follow(true, false, 1), Some(true));
        // not for ever
        assert_eq!(follow(true, true, 10), Some(true));
        assert_eq!(follow(false, true, 10), Some(false));
    }
    #[test]
    fn focus_given_back_is_no_click_elsewhere() {
        use Front::*;
        assert!(given_back(Some(0), false, Before) && given_back(Some(120), false, Before));
        assert!(!given_back(Some(120), true, Before) && !given_back(Some(900), false, Before) && !given_back(None, false, Before));
        // another window: switched to
        assert!(!given_back(Some(120), false, Other));
        assert!(clicked_unseen(400, false, true));
        assert!(!clicked_unseen(400, true, true) && !clicked_unseen(100, false, true) && !clicked_unseen(400, false, false));
    }
    /// As recorded: three presses within a second, the taskbar in front.
    #[test]
    fn a_quick_second_press_is_one() {
        // (ours opened at 18703 for the first)
        assert!(!anew(18703, 0, 18672) && !anew(18703, 18750, 18672));
        assert!(anew(18703, 18750, 19125));
        // ours closed for it at 19160
        assert!(!anew(19160, 19156, 19125));
        assert!(anew(19160, 19170, 19437));
        // the message of the same press comes after the hot key told of it
        assert!(!anew(24797, 24000, 24812));
    }
    #[test]
    fn the_taskbar_keeps_the_hot_keys() {
        use What::*;
        let run = |v: &[What]| {
            let mut high = false;
            v.iter().map(|w| { let (on, h) = needed(*w, high); high = h; on }).collect::<Vec<_>>()
        };
        // as recorded: cmd, taskbar, the key opens Windows' menu, taskbar again, the key once more
        assert_eq!(run(&[Program(true), Bar, Menu, Bar, Menu, Bar]), [true, true, false, true, false, true]);
        assert_eq!(run(&[Program(true), Program(false), Bar, Menu, Bar]), [true, false, false, false, false]);
    }
    #[test]
    fn our_own_rights_are_not_above_us() {
        assert!(rights(std::process::id()).is_some_and(|r| r >= 0x1000));
        assert!(!above(HWND::default()));
        unsafe {
            let w = CreateWindowExW(Default::default(), windows::core::w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            assert!(!above(w));
            let _ = DestroyWindow(w);
        }
    }
    #[test]
    fn after_locking_the_next_press_counts() {
        let mut k = Keys::default();
        k.step(VK_LWIN, true, &now());
        k.step(VK_L, true, &now());
        // the release went to the lock screen; the key is up in truth
        assert_eq!(k.step(VK_LWIN, true, &now()), Do::Pass);
        assert_eq!(k.step(VK_LWIN, false, &now()), Do::Open);
    }
    #[test]
    fn ctrl_esc_once_per_press() {
        let mut k = Keys::default();
        let c = Now { ctrl: true, ..now() };
        assert_eq!(k.step(VK_ESCAPE, true, &c), Do::EatOpen);
        assert_eq!(k.step(VK_ESCAPE, true, &c), Do::Eat);
        assert_eq!(k.step(VK_ESCAPE, false, &now()), Do::Eat);
        assert_eq!(k.step(VK_ESCAPE, true, &now()), Do::Pass);
        // Shift+Win opens ours when Windows' own is not wanted, the task manager stays
        let own = Now { shift: true, shift_native: false, ..now() };
        k.step(VK_LWIN, true, &own);
        assert_eq!(k.step(VK_LWIN, false, &own), Do::Open);
        assert_eq!(k.step(VK_ESCAPE, true, &Now { ctrl: true, ..own }), Do::Pass);
        assert_eq!(k.step(VK_ESCAPE, true, &Now { shift: true, ..c }), Do::Pass);
    }
    #[test]
    fn switched_off() {
        let mut k = Keys::default();
        let off = Now { win_key: false, ctrl_esc: false, ..now() };
        assert_eq!(k.step(VK_LWIN, true, &off), Do::Pass);
        assert_eq!(k.step(VK_LWIN, false, &off), Do::Pass);
        // Ctrl+Esc is left to Windows, and its menu then not taken for an unheard Windows key
        assert_eq!(k.step(VK_ESCAPE, true, &Now { ctrl: true, ..off }), Do::Native);
        assert_eq!(k.step(VK_ESCAPE, true, &Now { ctrl: true, shift: true, ..off }), Do::Pass);
    }
}
