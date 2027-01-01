//! The windows open now, for the search: whoever types the name of a running program mostly wants
//! to go back to it.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR};

use crate::util;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Window {
    pub h: isize,
    pub pid: u32,
    pub title: String,
    /// the program file, or the app id of a packaged app: its icon is shown
    pub icon: String,
    /// prepared for searching: the title, the name of the program file, the end of the title
    pub key: String,
    pub name: String,
    pub tail: String,
}

/// The windows Alt+Tab would show, the one used last first. Asks no other program for anything,
/// so none that hangs can hold this up.
pub fn list() -> Vec<Window> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let v = unsafe { &mut *(l.0 as *mut Vec<Window>) };
        if let Some(w) = unsafe { look(h) } {
            v.push(w);
        }
        (v.len() < 200).into()
    }
    let mut v: Vec<Window> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

unsafe fn look(h: HWND) -> Option<Window> {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return None;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let owned = GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        if ex & WS_EX_TOOLWINDOW.0 != 0 || (owned || ex & WS_EX_NOACTIVATE.0 != 0) && ex & WS_EX_APPWINDOW.0 == 0 {
            return None;
        }
        // apps put to sleep, and what lies on another virtual desktop
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4).is_ok() && cloaked != 0 {
            return None;
        }
        let mut b = [0u16; 256];
        let n = GetWindowTextW(h, &mut b).max(0) as usize;
        let title = crate::util::tidy(&String::from_utf16_lossy(&b[..n]));
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let n = GetClassNameW(h, &mut b).max(0) as usize;
        if title.is_empty() || pid == GetCurrentProcessId() || matches!(String::from_utf16_lossy(&b[..n]).as_str(), "Progman" | "WorkerW") {
            return None;
        }
        let (exe, app) = exe_of(pid).unwrap_or_default();
        // packaged apps share one program that draws their frame; their id says who they are
        let icon = if exe.to_lowercase().ends_with(r"\applicationframehost.exe") || exe.to_lowercase().contains(r"\windowsapps\") { app_id(h).or(app).filter(|i| crate::apps::is_packaged(i)).unwrap_or(exe.clone()) } else { exe.clone() };
        Some(window(h.0 as isize, pid, title, icon, &exe))
    }
}

pub fn window(h: isize, pid: u32, title: String, icon: String, exe: &str) -> Window {
    let stem = std::path::Path::new(exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // "Letter – Editor": most programs write their name at the end
    let last = [" - ", " – ", " — "].iter().filter_map(|s| title.rsplit_once(s)).map(|p| p.1).min_by_key(|s| s.len()).unwrap_or(&title);
    let tail = util::fold(last);
    let name = if stem.eq_ignore_ascii_case("ApplicationFrameHost") { tail.clone() } else { util::fold(&stem) };
    Window { key: util::fold(&title), name, tail, h, pid, title, icon }
}

/// The program file of a process, and the id of the app it belongs to.
unsafe fn exe_of(pid: u32) -> Option<(String, Option<String>)> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = vec![0u16; 1024];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let exe = String::from_utf16_lossy(&b[..n as usize]);
        // a program of the Store that draws its window itself says it only here
        let mut n = b.len() as u32;
        let app = (ok && GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr()))).is_ok()).then(|| util::from_wide(&b[..n as usize]));
        let _ = CloseHandle(p);
        ok.then_some((exe, app))
    }
}
/// What a window calls itself: a web page as an app, or another profile of a browser.
pub fn says(h: isize) -> Option<String> {
    unsafe { app_id(HWND(h as *mut _)) }
}
unsafe fn app_id(h: HWND) -> Option<String> {
    unsafe {
        let s: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        Some(s.GetValue(&crate::apps::PKEY_APP_ID).ok()?.to_string()).filter(|s| !s.is_empty())
    }
}

/// The process a window belongs to; 0: it is gone.
pub fn owner(h: HWND) -> u32 {
    let mut p = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut p));
    }
    p
}
/// Brings a window to the front, unless it has been closed meanwhile.
pub fn front(h: isize, pid: u32) -> bool {
    unsafe {
        let h = HWND(h as *mut _);
        let mut now = 0;
        GetWindowThreadProcessId(h, Some(&mut now));
        // the number of a closed window may belong to another one by now
        if now == 0 || now != pid {
            return false;
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        // a question the program asks lies over its window
        let top = GetLastActivePopup(h);
        SetForegroundWindow(if IsWindowVisible(top).as_bool() { top } else { h }).as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_window_goes_by_its_program_too() {
        let w = window(1, 2, "Brief - Notizen - Editor".into(), String::new(), r"C:\Windows\notepad.exe");
        assert_eq!((w.key.as_str(), w.name.as_str(), w.tail.as_str()), ("brief - notizen - editor", "notepad", "editor"));
        assert_eq!(window(1, 2, "Rechner".into(), "x!App".into(), r"C:\Windows\System32\ApplicationFrameHost.exe").name, "rechner");
        // reading them is quick, and none of ours is among them
        let t = std::time::Instant::now();
        let n = list().len();
        println!("{n} windows in {:?}", t.elapsed());
        assert!(list().iter().all(|w| w.pid != std::process::id() && !w.title.trim().is_empty()));
        assert!(t.elapsed().as_millis() < 500, "{:?}", t.elapsed());
        assert!(!front(0, 1) && !front(0, 0));
    }
}
