//! Starts with Windows without waiting. Windows works through its list of startup programs half a
//! minute after signing in, one after the other. A task of the Task Scheduler runs at once. The entry
//! in that list stays what counts: switched off there (or in the Task Manager), the task does nothing.

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
use windows::core::{BSTR, PCWSTR, PWSTR, w};

use crate::util;

pub const ARG: &str = "--early";

/// One for each user of this PC.
fn name() -> String {
    format!("Gimbo Start {}", std::env::var("USERNAME").unwrap_or_default()).trim().into()
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
/// Who is signed in, as Windows counts users.
fn sid() -> Option<String> {
    use windows::Win32::Security::{Authorization::ConvertSidToStringSidW, *};
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        // (as u64, so it lies right for the structure)
        let mut b = [0u64; 32];
        let mut n = 0;
        let r = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as *mut _), size_of_val(&b) as u32, &mut n);
        let _ = CloseHandle(t);
        r.ok()?;
        let mut s = PWSTR::null();
        ConvertSidToStringSidW((*(b.as_ptr() as *const TOKEN_USER)).User.Sid, &mut s).ok()?;
        let r = s.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(s.0 as *mut _)));
        r
    }
}
fn action(exe: &str) -> String {
    format!("<Command>{}</Command>", esc(exe))
}
/// (Without a priority of its own a task runs behind everything else.)
fn xml(exe: &str, user: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><RegistrationInfo><Description>Gimbo Start</Description></RegistrationInfo><Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers><Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals><Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT5M</ExecutionTimeLimit><Priority>5</Priority></Settings><Actions Context="Author"><Exec>{}<Arguments>{ARG}</Arguments></Exec></Actions></Task>"#,
        action(exe)
    )
}
#[derive(PartialEq, Debug)]
enum Todo {
    Nothing,
    Write,
    Delete,
}
/// `have`: the task as it is. That of another copy of the program is left alone as long as this one
/// does not start with Windows.
fn todo(on: bool, have: Option<&str>, exe: &str) -> Todo {
    let ours = have.is_some_and(|x| x.to_lowercase().contains(&action(exe).to_lowercase()));
    match (on, ours) {
        (true, false) => Todo::Write,
        (false, true) => Todo::Delete,
        _ => Todo::Nothing,
    }
}
fn sync(name: &str, on: bool, exe: &str) -> windows::core::Result<()> {
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL)?;
        let no = VARIANT::default();
        s.Connect(&no, &no, &no, &no)?;
        let f = s.GetFolder(&BSTR::from("\\"))?;
        let n = BSTR::from(name);
        let have = f.GetTask(&n).and_then(|t| t.Xml()).ok().map(|x| x.to_string());
        match todo(on, have.as_deref(), exe) {
            Todo::Nothing => {}
            Todo::Delete => f.DeleteTask(&n, 0)?,
            Todo::Write => {
                let Some(user) = sid() else { return Err(E_FAIL.into()) };
                f.RegisterTask(&n, &BSTR::from(xml(exe, &user)), TASK_CREATE_OR_UPDATE.0, &no, &no, TASK_LOGON_INTERACTIVE_TOKEN, &no)?;
            }
        }
    }
    Ok(())
}
/// Makes the task fit the switch "Start with Windows". On its own thread: the service may be slow.
pub fn fit() {
    if std::env::var_os("GIMBO_START_HOME").is_some() || cfg!(test) {
        return;
    }
    // one after the other, the last one counts
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    util::spawn_com("early", || {
        let _g = TURN.lock();
        set(crate::settings::autostart());
    });
}
fn set(on: bool) {
    // without it, it starts with Windows' list as before
    if let Err(e) = sync(&name(), on, &util::exe_path().to_string_lossy()) {
        util::log(&format!("task for the start: {e}"));
    }
}
/// The program is being removed.
pub fn forget() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    set(false);
}

/// Starts a program as if the Explorer had: what a task starts itself belongs to the task, and ends with it.
fn by_explorer(line: &str) -> windows::core::Result<()> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(FindWindowW(w!("Shell_TrayWnd"), None)?, Some(&mut pid));
        let parent = OpenProcess(PROCESS_CREATE_PROCESS, false, pid)?;
        let mut n = 0;
        let _ = InitializeProcThreadAttributeList(None, 1, None, &mut n);
        // (as u64, so it lies right for the structure)
        let mut b = vec![0u64; n.div_ceil(8)];
        let l = LPPROC_THREAD_ATTRIBUTE_LIST(b.as_mut_ptr() as *mut _);
        let r = InitializeProcThreadAttributeList(Some(l), 1, None, &mut n).and_then(|()| {
            let mut line = util::wide(line);
            let mut si = STARTUPINFOEXW { lpAttributeList: l, ..Default::default() };
            si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            let mut pi = PROCESS_INFORMATION::default();
            let r = UpdateProcThreadAttribute(l, 0, PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize, Some(&parent as *const _ as *const _), size_of::<HANDLE>(), None, None)
                .and_then(|()| CreateProcessW(PCWSTR::null(), Some(PWSTR(line.as_mut_ptr())), None, None, false, EXTENDED_STARTUPINFO_PRESENT, None, PCWSTR::null(), &si.StartupInfo, &mut pi));
            DeleteProcThreadAttributeList(l);
            if r.is_ok() {
                let _ = CloseHandle(pi.hThread);
                let _ = CloseHandle(pi.hProcess);
            }
            r
        });
        let _ = CloseHandle(parent);
        r
    }
}
/// Started by the task: waits for the taskbar and starts the program itself.
pub fn run() {
    if !crate::settings::autostart() {
        return;
    }
    // (two minutes: the task is ended after five)
    for _ in 0..2400 {
        if unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.is_ok() {
            // if not, Windows' list starts it in a moment
            if let Err(e) = by_explorer(&format!("\"{}\" --autostart", util::exe_path().display())) {
                util::log(&format!("early start: {e}"));
            }
            return;
        }
        unsafe { Sleep(50) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_switch_decides() {
        let x = xml(r"C:\A & B\GimboStart.exe", "S-1-5-21-1");
        assert!(x.contains(r"<Command>C:\A &amp; B\GimboStart.exe</Command><Arguments>--early</Arguments>"));
        assert_eq!(todo(true, None, r"C:\A & B\GimboStart.exe"), Todo::Write);
        assert_eq!(todo(true, Some(&x), r"c:\a & b\gimbostart.exe"), Todo::Nothing);
        assert_eq!(todo(true, Some(&x), r"D:\GimboStart.exe"), Todo::Write);
        assert_eq!(todo(false, Some(&x), r"C:\A & B\GimboStart.exe"), Todo::Delete);
        assert_eq!(todo(false, Some(&x), r"D:\GimboStart.exe"), Todo::Nothing);
        assert_eq!(todo(false, None, r"D:\GimboStart.exe"), Todo::Nothing);
    }
    /// The real service, without administrator rights. The task leads to nothing and is gone at the end.
    #[test]
    fn windows_takes_the_task() {
        std::thread::spawn(|| {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            }
            let (n, exe) = (format!("Gimbo Start Test {}", std::process::id()), r"C:\gibt & es nicht\x.exe");
            let there = || unsafe {
                let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL).unwrap();
                let no = VARIANT::default();
                s.Connect(&no, &no, &no, &no).unwrap();
                s.GetFolder(&BSTR::from("\\")).unwrap().GetTask(&BSTR::from(n.as_str())).and_then(|t| t.Xml()).ok().map(|x| x.to_string())
            };
            sync(&n, true, exe).unwrap();
            let have = there();
            let fits = todo(true, have.as_deref(), exe);
            sync(&n, false, exe).unwrap();
            assert_eq!(fits, Todo::Nothing, "{have:?}");
            assert!(have.is_some_and(|x| x.contains("LogonTrigger") && x.contains("<Priority>5</Priority>") && !x.contains("HighestAvailable")));
            assert!(there().is_none());
        })
        .join()
        .unwrap();
    }
}
