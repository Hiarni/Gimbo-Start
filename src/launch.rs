//! Starting programs, opening folders, switching the PC off. Always on a thread of its own:
//! a network drive or a question by Windows must not hold up the menu.

use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Environment::*;
use windows::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES, SetSuspendState};
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::cfg::PowerDo;
use crate::{apps, known, util};

#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    /// a path, app id or "known:…"
    Open(String),
    Admin(String),
    /// program, parameters
    Run(String, String),
    /// the same as administrator
    RunAdmin(String, String),
    /// a control panel task by its item list
    Task(Vec<u8>),
    /// the Explorer with the file marked
    Show(String),
    Properties(String),
    /// shortcuts of the Start menu into the recycle bin; the window that hears when they are gone
    Recycle(Vec<String>, isize),
    Copy(String),
    /// an open window and the process it belongs to
    Front(isize, u32),
}

pub fn go(g: Go) {
    if util::dry() {
        util::log(&format!("dry: {g:?}"));
        return;
    }
    unsafe {
        // the new window may come to the front
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    util::spawn_com("launch", move || {
        if let Err(e) = run(&g) {
            // cancelled at the administrator question: not an error
            if !cancelled(&e) {
                util::log(&format!("{g:?}: {e}"));
            }
        }
    });
}

fn cancelled(e: &windows::core::Error) -> bool {
    // (the second: "Cancel" while a file is being deleted)
    e.code() == ERROR_CANCELLED.to_hresult() || e.code().0 as u32 == 0x8027_0000
}
/// The second way if the first one failed, but never after a "no" to Windows' question.
fn or_else(r: windows::core::Result<()>, second: impl FnOnce() -> windows::core::Result<()>) -> windows::core::Result<()> {
    r.or_else(|e| if cancelled(&e) { Err(e) } else { second() })
}

/// `quiet`: another way follows if this one fails, so Windows says nothing about it.
fn exec(verb: &str, file: &str, args: &str, quiet: bool) -> windows::core::Result<()> {
    let (v, f, a) = (util::wide(verb), util::wide(file), util::wide(args));
    // programs start in their own folder, as from the Explorer; tools like cmd in the user's
    let own = std::path::Path::new(file).parent().filter(|d| d.is_absolute() && !crate::search::in_path(d)).map(|d| d.to_string_lossy().into_owned());
    let d = own.or_else(|| std::env::var("USERPROFILE").ok()).map(|d| util::wide(&d)).unwrap_or(vec![0]);
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: mask(verb, quiet),
        lpVerb: if verb.is_empty() { PCWSTR::null() } else { PCWSTR(v.as_ptr()) },
        lpFile: PCWSTR(f.as_ptr()),
        lpParameters: if args.is_empty() { PCWSTR::null() } else { PCWSTR(a.as_ptr()) },
        lpDirectory: if file.to_ascii_lowercase().ends_with(".lnk") { PCWSTR::null() } else { PCWSTR(d.as_ptr()) },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut i) }
}
fn mask(verb: &str, quiet: bool) -> u32 {
    SEE_MASK_NOASYNC | if verb == "properties" { SEE_MASK_INVOKEIDLIST } else { 0 } | if quiet { SEE_MASK_FLAG_NO_UI } else { 0 }
}

fn open(t: &str, verb: &str, quiet: bool) -> windows::core::Result<()> {
    let Some(k) = known::find(t) else { return exec(verb, &apps::shell_name(t), "", quiet) };
    match &k.open {
        known::Open::Folder(_) => exec("", &k.folder().unwrap_or_default().to_string_lossy(), "", quiet),
        known::Open::Run("run", _) => unsafe {
            // the "Run" dialog of the shell
            let s: IShellDispatch = windows::Win32::System::Com::CoCreateInstance(&Shell, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)?;
            s.FileRun()
        },
        known::Open::Run("wt.exe", a) => or_else(exec(verb, "wt.exe", a, true), || exec(verb, "powershell.exe", "", quiet)),
        known::Open::Run(f, a) => exec(verb, f, a, quiet),
    }
}

/// What a shortcut leads to; if that is gone, the shortcut itself.
fn id_to_show(p: &str) -> Option<*mut windows::Win32::UI::Shell::Common::ITEMIDLIST> {
    let id = |p: &str| unsafe { ILCreateFromPathW(PCWSTR(util::wide(p).as_ptr())) };
    apps::resolve(p).map(|t| id(&t)).filter(|i| !i.is_null()).or_else(|| Some(id(p)).filter(|i| !i.is_null()))
}

/// Shortcuts that were deleted, each with one of the same name that is left, until the window takes note.
pub static GONE: std::sync::Mutex<Vec<(String, Option<String>)>> = std::sync::Mutex::new(Vec::new());

/// Whether what is deleted there is gone at once: many have switched the recycle bin off.
pub fn no_bin(p: &str) -> bool {
    use windows::Win32::Storage::FileSystem::{GetVolumeNameForVolumeMountPointW, GetVolumePathNameW};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\";
    if util::is_remote(p) || [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].iter().any(|h| util::reg_u32(*h, &format!(r"{KEY}Policies\Explorer"), "NoRecycleFiles") == Some(1)) {
        return true;
    }
    let (mut root, mut name) = ([0u16; 300], [0u16; 60]);
    unsafe {
        if GetVolumePathNameW(PCWSTR(util::wide(p).as_ptr()), &mut root).is_err() || GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut name).is_err() {
            return false;
        }
    }
    let n = util::from_wide(&name);
    let Some(id) = n.find('{').and_then(|i| n[i..].split('}').next()) else { return false };
    util::reg_u32(HKEY_CURRENT_USER, &format!(r"{KEY}Explorer\BitBucket\Volume\{id}}}"), "NukeOnDelete") == Some(1)
}
/// Windows that belong to this process and would close with it.
static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
struct Opened;
impl Opened {
    fn new() -> Opened {
        OPEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Opened
    }
}
impl Drop for Opened {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}
pub fn window_open() -> bool {
    OPEN.load(std::sync::atomic::Ordering::SeqCst) > 0
}
/// Really not there any more; one that cannot be read just now, or whose drive is away, still is.
fn gone(p: &str, folders: &[std::path::PathBuf]) -> bool {
    matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound) && folders.iter().any(|d| d.is_dir() && apps::link_in(p, std::slice::from_ref(d)))
}
/// Windows asks for administrator rights itself if they are needed, and says so if it does not work.
fn recycle(v: &[&String]) -> windows::core::Result<()> {
    unsafe {
        let op: IFileOperation = windows::Win32::System::Com::CoCreateInstance(&FileOperation, None, windows::Win32::System::Com::CLSCTX_ALL)?;
        // we have asked already; Windows asks once more only if it could not be brought back
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOFX_RECYCLEONDELETE | FOFX_ADDUNDORECORD | FOFX_SHOWELEVATIONPROMPT)?;
        for p in v {
            let i: IShellItem = SHCreateItemFromParsingName(PCWSTR(util::wide(p).as_ptr()), None)?;
            op.DeleteItem(&i, None)?;
        }
        op.PerformOperations()
    }
}

fn admin_or_not(mut way: impl FnMut(&str, bool) -> windows::core::Result<()>) -> windows::core::Result<()> {
    or_else(way("runas", true), || {
        util::log("not as administrator, the usual way then");
        way("", false)
    })
}

fn run(g: &Go) -> windows::core::Result<()> {
    match g {
        Go::Open(t) => open(t, "", false),
        // some apps of the Store cannot run as administrator: better the usual way than not at all
        Go::Admin(t) => admin_or_not(|verb, quiet| open(t, verb, quiet)),
        Go::Run(f, a) => exec("", &util::expand(f), &util::expand(a), false),
        Go::RunAdmin(f, a) => exec("runas", &util::expand(f), &util::expand(a), false),
        Go::Task(id) => {
            let mut i = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | SEE_MASK_INVOKEIDLIST, lpIDList: id.as_ptr() as *mut _, nShow: SW_SHOWNORMAL.0, ..Default::default() };
            unsafe { ShellExecuteExW(&mut i) }
        }
        Go::Show(p) => unsafe {
            let Some(id) = id_to_show(p) else { return Err(ERROR_FILE_NOT_FOUND.into()) };
            let r = SHOpenFolderAndSelectItems(id, None, 0);
            ILFree(Some(id));
            r
        },
        Go::Recycle(v, h) => {
            let _open = Opened::new();
            let d = apps::menu_folders();
            if !v.iter().all(|p| apps::link_in(p, &d)) {
                return Err(ERROR_ACCESS_DENIED.into());
            }
            // the question may have stood there for a while: an uninstaller can have been faster
            let left: Vec<&String> = v.iter().filter(|p| !gone(p, &d)).collect();
            let r = if left.is_empty() { Ok(()) } else { recycle(&left) };
            let went: Vec<String> = v.iter().filter(|p| gone(p, &d)).cloned().collect();
            if !went.is_empty() {
                let left = v.iter().find(|p| !went.contains(p)).cloned();
                GONE.lock().unwrap().extend(went.into_iter().map(|p| (p, left.clone())));
                crate::app::post(*h, crate::app::WM_GONE, 0);
            }
            r
        }
        Go::Properties(p) => {
            let _open = Opened::new();
            exec("properties", &apps::shell_name(p), "", false)?;
            // the property window lives in this process: keep the thread's messages going while it is open
            unsafe {
                let me = windows::Win32::System::Threading::GetCurrentProcessId();
                let mut idle = 0;
                while idle < 20 {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                    let mut h = None;
                    let mut open = false;
                    while let Ok(n) = FindWindowExW(None, h, windows::core::w!("#32770"), None) {
                        let mut pid = 0;
                        GetWindowThreadProcessId(n, Some(&mut pid));
                        open |= pid == me;
                        h = Some(n);
                    }
                    idle = if open { 0 } else { idle + 1 };
                    std::thread::sleep(std::time::Duration::from_millis(if open { 15 } else { 60 }));
                }
            }
            Ok(())
        }
        Go::Front(h, pid) => {
            crate::opened::front(*h, *pid);
            Ok(())
        }
        Go::Copy(t) => {
            copy(t);
            Ok(())
        }
    }
}

pub fn copy(t: &str) {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    let w = util::wide(t);
    unsafe {
        for _ in 0..25 {
            if OpenClipboard(None).is_ok() {
                let _ = EmptyClipboard();
                if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2) {
                    let p = GlobalLock(h) as *mut u16;
                    if !p.is_null() {
                        std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                        let _ = GlobalUnlock(h);
                        if SetClipboardData(13, Some(HANDLE(h.0))).is_err() {
                            let _ = GlobalFree(Some(h));
                        }
                    }
                }
                let _ = CloseClipboard();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    util::log("clipboard in use by another program, nothing copied");
}
pub fn paste() -> Option<String> {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    unsafe {
        // another program may just be reading it
        if !(0..10).any(|i| OpenClipboard(None).is_ok() || { std::thread::sleep(std::time::Duration::from_millis(5 * i)); false }) {
            return None;
        }
        let r = GetClipboardData(13).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let n = GlobalSize(g) / 2;
            let s = util::from_wide(std::slice::from_raw_parts(p, n));
            let _ = GlobalUnlock(g);
            Some(s)
        });
        let _ = CloseClipboard();
        r
    }
}

// ---------------------------------------------------------------- power

pub struct Can {
    pub sleep: bool,
    pub hibernate: bool,
    pub updates: bool,
}
pub fn can() -> Can {
    // (a virtual machine that runs the tests cannot sleep)
    if cfg!(test) {
        return Can { sleep: true, hibernate: true, updates: false };
    }
    let mut c = SYSTEM_POWER_CAPABILITIES::default();
    let ok = unsafe { GetPwrCapabilities(&mut c) };
    let u = r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired";
    Can { sleep: ok && (c.SystemS1 || c.SystemS2 || c.SystemS3 || c.AoAc), hibernate: ok && c.SystemS4 && c.HiberFilePresent, updates: key_exists(u) }
}
fn key_exists(k: &str) -> bool {
    use windows::Win32::System::Registry::*;
    let w = util::wide(k);
    unsafe {
        let mut h = HKEY::default();
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(w.as_ptr()), None, KEY_QUERY_VALUE, &mut h).is_ok();
        if ok {
            let _ = RegCloseKey(h);
        }
        ok
    }
}

fn shutdown_right() {
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t).is_err() {
            return;
        }
        let mut p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() }] };
        if LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut p.Privileges[0].Luid).is_ok() {
            let _ = AdjustTokenPrivileges(t, false, Some(&p), 0, None, None);
        }
        let _ = CloseHandle(t);
    }
}

/// What Windows did not do, and why.
pub static REFUSED: std::sync::Mutex<Option<(PowerDo, String)>> = std::sync::Mutex::new(None);

pub fn power(what: PowerDo, with_updates: bool, main: HWND) {
    power_by(what, with_updates, EXIT_WINDOWS_FLAGS(0), main);
}
/// At the time set before, maybe with nobody there: what does not answer any more is not waited for.
/// Unsaved work still holds it up.
pub fn power_later(what: PowerDo, main: HWND) {
    power_by(what, false, EWX_FORCEIFHUNG, main);
}
fn power_by(what: PowerDo, with_updates: bool, more: EXIT_WINDOWS_FLAGS, main: HWND) {
    let main = main.0 as isize;
    if util::dry() {
        util::log(&format!("dry: {what:?} {with_updates}"));
        return;
    }
    util::spawn_com("power", move || unsafe {
        shutdown_right();
        let why = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
        let r: windows::core::Result<()> = match what {
            PowerDo::Menu => Ok(()),
            PowerDo::Lock => LockWorkStation(),
            PowerDo::SignOut => ExitWindowsEx(EWX_LOGOFF, why),
            PowerDo::Sleep | PowerDo::Hibernate => SetSuspendState(what == PowerDo::Hibernate, false, false).then_some(()).ok_or_else(windows::core::Error::from_thread),
            PowerDo::Shutdown | PowerDo::Restart if with_updates => {
                let f = if what == PowerDo::Restart { SHUTDOWN_RESTART } else { SHUTDOWN_POWEROFF };
                let e = InitiateShutdownW(None, None, 0, f | SHUTDOWN_INSTALL_UPDATES, why);
                WIN32_ERROR(e).ok()
            }
            // programs with unsaved work may still object, as in Windows' own menu
            PowerDo::Shutdown => ExitWindowsEx(EWX_POWEROFF | EWX_HYBRID_SHUTDOWN | more, why),
            PowerDo::Restart => ExitWindowsEx(EWX_REBOOT | more, why),
        };
        if let Err(e) = r {
            util::log(&format!("{what:?}: {e}"));
            // (Windows does not do it while nobody has signed in again)
            let why = if e.code() == ERROR_MACHINE_LOCKED.to_hresult() { util::tr("Der PC war gesperrt.", "The PC was locked.").to_string() } else { e.message() };
            *REFUSED.lock().unwrap() = Some((what, why));
            crate::app::post(main, crate::app::WM_REFUSED, 0);
        }
    });
}

/// Windows changed the environment (a new PATH): programs we start must get the new one.
pub fn refresh_environment() {
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut t).is_err() {
            return;
        }
        let mut b = std::ptr::null_mut();
        if CreateEnvironmentBlock(&mut b, Some(t), false).is_ok() && !b.is_null() {
            let mut new = Vec::new();
            let mut p = b as *const u16;
            while *p != 0 {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                new.push(String::from_utf16_lossy(std::slice::from_raw_parts(p, n)));
                p = p.add(n + 1);
            }
            let _ = DestroyEnvironmentBlock(b);
            for (k, v) in changes(&new, &std::env::vars().collect::<Vec<_>>()) {
                let (k, w) = (util::wide(&k), v.map(|v| util::wide(&v)));
                let _ = SetEnvironmentVariableW(PCWSTR(k.as_ptr()), w.as_ref().map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr())));
            }
        }
        let _ = CloseHandle(t);
    }
}

/// Variables to set (Some) and to drop (None). Our own GIMBO_… stay.
fn changes(new: &[String], old: &[(String, String)]) -> Vec<(String, Option<String>)> {
    let new: Vec<(&str, &str)> = new.iter().filter(|l| !l.starts_with('=')).filter_map(|l| l.split_once('=')).collect();
    let mut out: Vec<(String, Option<String>)> =
        new.iter().filter(|(k, v)| !old.iter().any(|(ok, ov)| ok.eq_ignore_ascii_case(k) && ov == v)).map(|(k, v)| (k.to_string(), Some(v.to_string()))).collect();
    out.extend(old.iter().filter(|(k, _)| !k.starts_with('=') && !k.starts_with("GIMBO_") && !new.iter().any(|(n, _)| n.eq_ignore_ascii_case(k))).map(|(k, _)| (k.clone(), None)));
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_no_to_the_question_is_final() {
        use super::*;
        let mut n = 0;
        let r = or_else(Err(ERROR_CANCELLED.into()), || {
            n += 1;
            Ok(())
        });
        assert!(cancelled(&r.unwrap_err()) && n == 0);
        let r = or_else(Err(ERROR_NO_ASSOCIATION.into()), || {
            n += 1;
            Ok(())
        });
        assert!(r.is_ok() && n == 1);
    }
    #[test]
    fn a_shortcut_to_nothing_is_shown_itself() {
        use super::*;
        use windows::Win32::System::Com::*;
        use windows::core::Interface;
        let d = std::env::temp_dir().join(format!("gimbo-start-show-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = |n: &str| d.join(n).to_string_lossy().into_owned();
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            l.SetPath(PCWSTR(util::wide(&p("gone.exe")).as_ptr())).unwrap();
            l.cast::<IPersistFile>().unwrap().Save(PCWSTR(util::wide(&p("a.lnk")).as_ptr()), true).unwrap();
        }
        assert!(id_to_show(&p("gone.exe")).is_none());
        let id = id_to_show(&p("a.lnk"));
        unsafe { ILFree(id.map(|i| i as *const _)) };
        let _ = std::fs::remove_dir_all(&d);
        assert!(id.is_some());
    }
    #[test]
    fn a_shortcut_that_is_gone_already_counts() {
        use super::*;
        let d = apps::menu_folders();
        let p = d[0].join("Gibt es nicht 4711.lnk").to_string_lossy().into_owned();
        run(&Go::Recycle(vec![p.clone()], 0)).unwrap();
        assert!(GONE.lock().unwrap().contains(&(p.clone(), None)) && !window_open());
        // elsewhere nothing is touched, and a folder that is away says nothing
        assert!(run(&Go::Recycle(vec![p.clone(), "C:\\x.lnk".into()], 0)).is_err());
        assert!(!gone("Q:\\menu\\a.lnk", &["Q:\\menu".into()]));
        let o = Opened::new();
        assert!(window_open());
        drop(o);
    }
    #[test]
    fn only_the_last_way_complains() {
        use super::*;
        let ways = |first: WIN32_ERROR| {
            let mut v = Vec::new();
            let r = admin_or_not(|verb, quiet| {
                v.push((verb.to_string(), quiet));
                if v.len() == 1 { Err(first.into()) } else { Ok(()) }
            });
            (r.is_ok(), v)
        };
        assert_eq!(ways(ERROR_NO_ASSOCIATION), (true, vec![("runas".into(), true), (String::new(), false)]));
        assert_eq!(ways(ERROR_CANCELLED), (false, vec![("runas".into(), true)]));
        assert!(mask("runas", true) & SEE_MASK_FLAG_NO_UI != 0 && mask("runas", false) & SEE_MASK_FLAG_NO_UI == 0);
        assert!(mask("properties", false) & SEE_MASK_INVOKEIDLIST != 0 && mask("", true) & SEE_MASK_INVOKEIDLIST == 0);
        // (with a window about it this test would hang)
        let gone = std::env::temp_dir().join("gimbo start gone.exe");
        assert!(exec("runas", &gone.to_string_lossy(), "", true).is_err());
    }
    #[test]
    fn environment_changes() {
        let new = ["=C:=C:\\".to_string(), "PATH=a;b".into(), "NEW=1".into(), "Same=x".into()];
        let old = [("Path".to_string(), "a".to_string()), ("GONE".into(), "1".into()), ("SAME".into(), "x".into()), ("GIMBO_START_HOME".into(), "t".into())];
        let mut c = super::changes(&new, &old);
        c.sort();
        assert_eq!(c, [("GONE".into(), None), ("NEW".into(), Some("1".into())), ("PATH".into(), Some("a;b".into()))]);
    }
}
