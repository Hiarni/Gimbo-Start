//! "Pin to Gimbo Start" in the context menu of the Explorer: entries of the user below
//! HKCU\Software\Classes, no code inside the Explorer. Windows starts us with `--pin <path>`,
//! and that copy hands the path to the one running.

use std::sync::Mutex;

use windows::Win32::Foundation::*;
use windows::core::{PCWSTR, w};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::cfg::Config;
use crate::util::{self, tr};

const PLACES: [&str; 2] = [r"Software\Classes\AllFilesystemObjects\shell\GimboStart.Pin", r"Software\Classes\Drive\shell\GimboStart.Pin"];
/// Tells our message from those of others.
const MARK: usize = 0x4742_5031;
const MAX: usize = 32_000;

static CAME: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn label() -> &'static str {
    tr("An Gimbo Start anheften", "Pin to Gimbo Start")
}
fn command() -> String {
    format!("\"{}\" --pin \"%1\"", util::exe_path().display())
}
/// Is the entry there, and does it lead to this program?
pub fn on() -> bool {
    PLACES.iter().all(|k| util::reg_str(HKEY_CURRENT_USER, &format!(r"{k}\command"), "").is_some_and(|s| s.eq_ignore_ascii_case(&command())))
}
pub fn state() -> crate::health::Entry {
    use crate::health::Entry;
    if on() {
        Entry::On
    } else if PLACES.iter().any(|k| util::reg_str(HKEY_CURRENT_USER, &format!(r"{k}\command"), "").is_some()) {
        Entry::Elsewhere
    } else {
        Entry::Off
    }
}
pub fn set(on: bool) -> bool {
    if !on {
        return PLACES.iter().fold(true, |ok, k| util::reg_delete_tree(HKEY_CURRENT_USER, k) && ok);
    }
    PLACES.iter().all(|k| {
        let put = |k: &str, n: &str, v: &str| util::reg_set_str(HKEY_CURRENT_USER, k, n, v);
        put(k, "MUIVerb", label()) && put(k, "Icon", &format!("\"{}\"", util::exe_path().display())) && put(k, "MultiSelectModel", "Document") && put(&format!(r"{k}\command"), "", &command())
    })
}
/// The entry speaks the language of the program.
/// One whose program is gone (the portable copy deleted after the setup) leads to this one.
pub fn renew() {
    let Some(c) = util::reg_str(HKEY_CURRENT_USER, &format!(r"{}\command", PLACES[0]), "") else { return };
    let gone = c.split('"').nth(1).is_some_and(|p| !util::is_remote(p) && !std::path::Path::new(p).exists());
    if gone || (on() && util::reg_str(HKEY_CURRENT_USER, PLACES[0], "MUIVerb").as_deref() != Some(label())) {
        set(true);
    }
}

/// The path as the Explorer hands it over. "C:\" arrives as `C:"`, its quote being masked.
fn clean(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('"');
    let s = if s.len() == 2 && s.ends_with(':') { format!("{s}\\") } else { s.to_string() };
    let b = s.as_bytes();
    let whole = (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\') || (s.starts_with(r"\\") && s.len() > 4);
    (whole && s.len() < MAX && !s.contains(char::is_control)).then_some(s)
}

/// `--pin` while no copy runs: right into the file with the settings. False: not pinned.
pub fn write(path: &str) -> bool {
    let Some(p) = clean(path) else { return false };
    let (mut l, u) = (crate::cfg::load(), crate::cfg::Usage::load());
    // never over a file that could not be read; the first start is to bring Windows' pins along
    if l.locked || crate::app::first_time(&l, &u) {
        return false;
    }
    l.cfg.is_pinned(&p) || {
        // on the page the menu will open with
        let page = crate::menu::landing(&l.cfg, u.page);
        l.cfg.pin_on(&p, page);
        crate::cfg::save(&l.cfg)
    }
}

/// `--pin`: to the running copy. False: it did not take it.
pub fn send(h: HWND, path: &str) -> bool {
    let Some(p) = clean(path) else { return false };
    let u: Vec<u16> = p.encode_utf16().collect();
    let d = COPYDATASTRUCT { dwData: MARK, cbData: (u.len() * 2) as u32, lpData: u.as_ptr() as *mut _ };
    unsafe {
        // the call may succeed and the answer still be no
        let mut took = 0;
        SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&d as *const _ as isize), SMTO_ABORTIFHUNG, 5000, Some(&mut took)).0 != 0 && took != 0
    }
}
/// Tells that nothing was pinned: once, however many files were chosen.
/// `turn`: what the others wait for, one after the other, when no copy runs.
pub fn failed(turn: Option<HANDLE>) {
    util::log("--pin: not pinned");
    unsafe {
        let m = CreateMutexW(None, true, w!("Local\\GimboStart-pin-failed"));
        if m.is_err() || GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        // nobody has set the language here yet
        crate::app::speak(crate::cfg::load().cfg.lang);
        let t = util::wide(tr("Das ließ sich nicht anheften. Bitte Gimbo Start neu starten und noch einmal versuchen.", "This could not be pinned. Please restart Gimbo Start and try again."));
        MessageBoxW(None, PCWSTR(t.as_ptr()), w!("Gimbo Start"), MB_ICONINFORMATION | MB_SETFOREGROUND);
        // read already: those still to fail must not say it again
        let Some(turn) = turn else { return };
        let mut quiet = 0;
        for _ in 0..200 {
            let free = WaitForSingleObject(turn, 0) != WAIT_TIMEOUT;
            if free {
                let _ = ReleaseMutex(turn);
            }
            quiet = if free { quiet + 1 } else { 0 };
            if quiet > 3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

/// WM_COPYDATA. Only takes note: it can come in the middle of anything.
///
/// # Safety
/// `l` has to be what Windows passes with WM_COPYDATA.
pub unsafe fn receive(l: LPARAM) -> bool {
    let p = unsafe {
        let Some(d) = (l.0 as *const COPYDATASTRUCT).as_ref() else { return false };
        let n = d.cbData as usize;
        if d.dwData != MARK || d.lpData.is_null() || n == 0 || n % 2 != 0 || n / 2 > MAX {
            return false;
        }
        let b = std::slice::from_raw_parts(d.lpData as *const u8, n);
        String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
    };
    match clean(&p) {
        Some(p) => {
            let mut g = CAME.lock().unwrap();
            if g.len() < 200 {
                g.push(p);
            }
            true
        }
        None => false,
    }
}
/// Pins what came in; true when something is new.
pub fn take(c: &mut Config, page: u32) -> bool {
    let v = std::mem::take(&mut *CAME.lock().unwrap());
    let mut new = false;
    for p in v {
        new |= !c.is_pinned(&p);
        c.pin_on(&p, page);
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_from_the_explorer() {
        for (s, want) in [(r"C:\a b\c.exe", Some(r"C:\a b\c.exe")), ("C:\"", Some(r"C:\")), ("D:\\", Some(r"D:\")), (r"\\nas\x\y.txt", Some(r"\\nas\x\y.txt")), ("calc.exe", None), ("https://x.org", None), ("", None), ("C:\\a\nb", None), ("--quit", None)] {
            assert_eq!(clean(s).as_deref(), want, "{s}");
        }
    }
    #[test]
    fn messages_of_others_are_ignored() {
        let say = |mark: usize, s: &str, cut: usize| {
            let u: Vec<u16> = s.encode_utf16().collect();
            let d = COPYDATASTRUCT { dwData: mark, cbData: (u.len() * 2 - cut) as u32, lpData: u.as_ptr() as *mut _ };
            unsafe { receive(LPARAM(&d as *const _ as isize)) }
        };
        assert!(!say(1, r"C:\x.exe", 0) && !say(MARK, r"C:\x.exe", 1) && !say(MARK, "x.exe", 0) && unsafe { !receive(LPARAM(0)) });
        assert!(say(MARK, r"C:\x.exe", 0) && say(MARK, r"C:\X.exe", 0));
        let mut c = Config::default();
        assert!(take(&mut c, 0) && !take(&mut c, 0));
        assert_eq!(c.all_pins().count(), 1);
    }
}
