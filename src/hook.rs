//! The Windows key. A keyboard hook on its own small thread (nothing drawn there, so typing never
//! waits), and as a second net Windows' own message that its Start menu opened: over programs with
//! administrator rights the hook hears nothing.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::*};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::implement;

use crate::util;

/// Marks our own keystrokes, so the hook lets them pass.
pub const MAGIC: usize = 0x4742_5354;

static MAIN: AtomicIsize = AtomicIsize::new(0);
static MSG_TOGGLE: AtomicIsize = AtomicIsize::new(0);
pub static WIN_KEY: AtomicBool = AtomicBool::new(false);
pub static CTRL_ESC: AtomicBool = AtomicBool::new(false);
pub static SHIFT_NATIVE: AtomicBool = AtomicBool::new(true);
/// until then (ticks) Windows' own Start menu may open
static NATIVE_OK: AtomicU64 = AtomicU64::new(0);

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

static THREAD: AtomicU64 = AtomicU64::new(0);

/// Starts the hook thread. It renews the hook every few minutes: Windows drops one silently
/// when the PC was too busy to answer in time.
pub fn start(main: HWND, toggle: u32) {
    MAIN.store(main.0 as isize, Relaxed);
    MSG_TOGGLE.store(toggle as isize, Relaxed);
    let r = std::thread::Builder::new().name("keys".into()).stack_size(256 * 1024).spawn(|| unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        THREAD.store(GetCurrentThreadId() as u64, Relaxed);
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let set = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(inst.into()), 0).map_err(|e| util::log(&format!("keyboard hook: {e}"))).ok();
        let mut h = set();
        SetTimer(None, 0, 240_000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_TIMER || m.message == WM_APP {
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
                }
            }
        }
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
struct Watch {
    msg: u32,
}
impl IAppVisibilityEvents_Impl for Watch_Impl {
    fn AppVisibilityOnMonitorChanged(&self, _: windows::Win32::Graphics::Gdi::HMONITOR, _: MONITOR_APP_VISIBILITY, _: MONITOR_APP_VISIBILITY) -> windows::core::Result<()> {
        Ok(())
    }
    fn LauncherVisibilityChange(&self, on: windows::core::BOOL) -> windows::core::Result<()> {
        if on.as_bool() && WIN_KEY.load(Relaxed) && unsafe { GetTickCount64() } > NATIVE_OK.load(Relaxed) {
            unsafe {
                let _ = PostMessageW(Some(HWND(MAIN.load(Relaxed) as *mut _)), self.msg, WPARAM(0), LPARAM(0));
            }
        }
        Ok(())
    }
}

/// Keep the result alive as long as the messages are wanted.
pub fn watch_native(msg: u32) -> Option<IAppVisibility> {
    unsafe {
        let v: IAppVisibility = CoCreateInstance(&AppVisibility, None, CLSCTX_ALL).map_err(|e| util::log(&format!("app visibility: {e}"))).ok()?;
        let w: IAppVisibilityEvents = Watch { msg }.into();
        v.Advise(&w).map_err(|e| util::log(&format!("app visibility: {e}"))).ok()?;
        Some(v)
    }
}

/// Program file of the window in front, lower case.
pub fn front_program() -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        program(pid)
    }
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
        assert_eq!(k.step(VK_ESCAPE, true, &Now { ctrl: true, ..off }), Do::Pass);
    }
}
