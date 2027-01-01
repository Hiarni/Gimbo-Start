//! Starts with Windows without waiting. Windows works through its list of startup programs half a
//! minute after signing in, one after the other. A task of the Task Scheduler runs at once. The entry
//! in that list stays what counts: switched off there (or in the Task Manager), the task does nothing.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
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
const DAY: u64 = 86_400;
/// The task ends by itself after so many days, and is put off at a start of the program: one left over
/// (the program deleted by hand, or removed by a setup that did not know the task) goes away.
const LASTS: u64 = 120 * DAY;
/// A moment (seconds since 1970) as the Task Scheduler writes it.
fn moment(s: u64) -> String {
    let (d, t) = (s / DAY, s % DAY);
    // days → date, counted in years that begin in March
    let z = d + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as u64;
    format!("{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}Z", t / 3600, t / 60 % 60, t % 60)
}
fn action(exe: &str) -> String {
    format!("<Command>{}</Command>", esc(exe))
}
/// (Without a priority of its own a task runs behind everything else.)
fn xml(exe: &str, user: &str, now: u64) -> String {
    format!(
        r#"<?xml version="1.0"?><Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task"><RegistrationInfo><Description>Gimbo Start</Description></RegistrationInfo><Triggers><LogonTrigger><Enabled>true</Enabled><EndBoundary>{}</EndBoundary><UserId>{user}</UserId></LogonTrigger></Triggers><Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals><Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><DeleteExpiredTaskAfter>PT0S</DeleteExpiredTaskAfter><ExecutionTimeLimit>PT5M</ExecutionTimeLimit><Priority>5</Priority></Settings><Actions Context="Author"><Exec>{}<Arguments>{ARG}</Arguments></Exec></Actions></Task>"#,
        moment(now + LASTS),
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
fn todo(on: bool, have: Option<&str>, exe: &str, now: u64) -> Todo {
    let ours = have.is_some_and(|x| x.to_lowercase().contains(&action(exe).to_lowercase()));
    // (written like this, the later one is the greater one)
    let end = have.and_then(|x| x.split("<EndBoundary>").nth(1)?.split('<').next());
    let long = end.is_some_and(|e| e > moment(now + LASTS / 2).as_str());
    match (on, ours) {
        (true, false) => Todo::Write,
        (true, true) if !long => Todo::Write,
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
        let now = util::unix_now();
        match todo(on, have.as_deref(), exe, now) {
            Todo::Nothing => {}
            Todo::Delete => f.DeleteTask(&n, 0)?,
            Todo::Write => {
                let Some(user) = crate::user::sid() else { return Err(E_FAIL.into()) };
                f.RegisterTask(&n, &BSTR::from(xml(exe, &user, now)), TASK_CREATE_OR_UPDATE.0, &no, &no, TASK_LOGON_INTERACTIVE_TOKEN, &no)?;
            }
        }
    }
    Ok(())
}
/// how often it is being made to fit just now
static FITTING: AtomicU32 = AtomicU32::new(0);
/// Is the task there, for this copy of the program? Not on the thread of a window: it waits for `fit`.
pub fn there() -> bool {
    for _ in 0..60 {
        if FITTING.load(Relaxed) == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let task = || unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL)?;
        let no = VARIANT::default();
        s.Connect(&no, &no, &no, &no)?;
        let t = s.GetFolder(&BSTR::from("\\"))?.GetTask(&BSTR::from(name()))?;
        Ok::<_, windows::core::Error>((t.Enabled()?.as_bool(), t.Xml()?))
    };
    // (somebody may have switched it off, all of it or only what sets it off)
    task().is_ok_and(|(on, x)| on && !x.to_string().contains("<Enabled>false") && todo(true, Some(&x.to_string()), &util::exe_path().to_string_lossy(), util::unix_now()) == Todo::Nothing)
}
/// Makes the task fit the switch "Start with Windows". On its own thread: the service may be slow.
pub fn fit() {
    if std::env::var_os("GIMBO_START_HOME").is_some() || cfg!(test) {
        return;
    }
    // one after the other, the last one counts
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    FITTING.fetch_add(1, Relaxed);
    util::spawn_com("early", || {
        {
            let _g = TURN.lock();
            set(crate::settings::autostart());
        }
        FITTING.fetch_sub(1, Relaxed);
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
const ENDED: &str = r"Software\GimboStart\Ended";
/// When this user signed in: another number each time.
fn signed_in() -> Option<u64> {
    use windows::Win32::System::RemoteDesktop::*;
    unsafe {
        let (mut p, mut n) = (PWSTR::null(), 0);
        WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfo, &mut p, &mut n).ok()?;
        let t = (n as usize >= size_of::<WTSINFOW>()).then(|| (p.0 as *const WTSINFOW).read_unaligned().LogonTime as u64);
        WTSFreeMemory(p.0 as *mut _);
        t.filter(|t| *t != 0)
    }
}
/// Somebody ended the program. Windows' list, which comes later than the task, is not to start it again.
pub fn ended() {
    if std::env::var_os("GIMBO_START_HOME").is_none() {
        ended_in(ENDED);
    }
}
fn ended_in(key: &str) {
    if let Some(t) = signed_in() {
        util::reg_set_for_now(HKEY_CURRENT_USER, key, "Session", &t.to_string());
    }
}
/// Started with Windows: was it ended already since signing in?
pub fn was_ended() -> bool {
    was_ended_in(ENDED)
}
fn was_ended_in(key: &str) -> bool {
    same(util::reg_str(HKEY_CURRENT_USER, key, "Session"), signed_in())
}
fn same(ended: Option<String>, now: Option<u64>) -> bool {
    now.is_some_and(|n| ended.is_some_and(|e| e == n.to_string()))
}
/// Somebody started it again.
pub fn wanted() {
    util::reg_delete_tree(HKEY_CURRENT_USER, ENDED);
}

/// The settings may lie on a drive that comes later: without them the program would run with none.
fn settings_there() -> bool {
    !crate::cfg::away(&util::home_dir())
}
#[derive(PartialEq, Debug)]
enum Waited {
    Ready,
    TooLong,
    /// a setup or `--quit` wants it gone
    Leave,
}
/// Meanwhile the setup sees the mutex (it finds no window yet, and the file is in use), and `leave`
/// ends the waiting.
fn hold_on(ready: impl Fn() -> bool, every: u32, most: u64, tail: &str) -> Waited {
    unsafe {
        let here = CreateMutexW(None, false, PCWSTR(util::wide(&format!(r"Local\GimboStart-Wait{tail}")).as_ptr()));
        let go = CreateEventW(None, true, false, PCWSTR(util::wide(&format!(r"Local\GimboStart-Leave{tail}")).as_ptr()));
        let t = std::time::Instant::now();
        let r = loop {
            if ready() {
                break Waited::Ready;
            }
            if t.elapsed().as_secs() >= most {
                break Waited::TooLong;
            }
            match &go {
                Ok(e) if WaitForSingleObject(*e, every) == WAIT_OBJECT_0 => break Waited::Leave,
                Ok(_) => {}
                Err(_) => Sleep(every),
            }
        };
        for h in [here, go].into_iter().flatten() {
            let _ = CloseHandle(h);
        }
        r
    }
}
/// Ends the copies that are still waiting.
pub fn leave() {
    leave_at(tail());
}
fn leave_at(tail: &str) {
    unsafe {
        if let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(util::wide(&format!(r"Local\GimboStart-Leave{tail}")).as_ptr())) {
            let _ = SetEvent(e);
            let _ = CloseHandle(e);
        }
    }
}
fn tail() -> &'static str {
    if std::env::var_os("GIMBO_START_HOME").is_some() { "-test" } else { "" }
}
/// Started with Windows: waits for the drive of the settings, two minutes at most. false: it is to end.
pub fn wait() -> bool {
    settings_there() || hold_on(settings_there, 250, 120, tail()) != Waited::Leave
}

/// Started by the task: waits for the taskbar and starts the program itself.
pub fn run() {
    if !crate::settings::autostart() {
        return;
    }
    // (two minutes: the task is ended after five)
    let ready = || unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.is_ok() && settings_there();
    if hold_on(ready, 50, 120, tail()) == Waited::Ready {
        // if not, Windows' list starts it in a moment
        if let Err(e) = by_explorer(&format!("\"{}\" --autostart", util::exe_path().display())) {
            util::log(&format!("early start: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_switch_decides() {
        let now = 1_798_761_600;
        let x = xml(r"C:\A & B\GimboStart.exe", "S-1-5-21-1", now);
        let todo = |on, have: Option<&str>, exe: &str| todo(on, have, exe, now);
        assert!(x.contains(r"<Command>C:\A &amp; B\GimboStart.exe</Command><Arguments>--early</Arguments>"));
        assert_eq!(todo(true, None, r"C:\A & B\GimboStart.exe"), Todo::Write);
        assert_eq!(todo(true, Some(&x), r"c:\a & b\gimbostart.exe"), Todo::Nothing);
        assert_eq!(todo(true, Some(&x), r"D:\GimboStart.exe"), Todo::Write);
        assert_eq!(todo(false, Some(&x), r"C:\A & B\GimboStart.exe"), Todo::Delete);
        assert_eq!(todo(false, Some(&x), r"D:\GimboStart.exe"), Todo::Nothing);
        assert_eq!(todo(false, None, r"D:\GimboStart.exe"), Todo::Nothing);
        // it ends by itself, and is put off in time; one without an end gets one
        assert!(x.contains("<EndBoundary>2027-05-01T00:00:00Z</EndBoundary>"));
        let later = |d: u64| super::todo(true, Some(&x), r"C:\A & B\GimboStart.exe", now + d * DAY);
        assert_eq!((later(59), later(61)), (Todo::Nothing, Todo::Write));
        let x = x.replace("EndBoundary", "Nichts");
        assert_eq!(todo(true, Some(&x), r"C:\A & B\GimboStart.exe"), Todo::Write);
    }
    #[test]
    fn a_waiting_copy_can_be_ended() {
        let tail = format!("-T{}", std::process::id());
        assert_eq!(hold_on(|| true, 10, 5, &tail), Waited::Ready);
        assert_eq!(hold_on(|| false, 10, 0, &tail), Waited::TooLong);
        let t = tail.clone();
        let w = std::thread::spawn(move || hold_on(|| false, 20_000, 30, &t));
        let seen = || unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(util::wide(&format!(r"Local\GimboStart-Wait{tail}")).as_ptr())).map(|h| CloseHandle(h)).is_ok() };
        let t = std::time::Instant::now();
        // (the setup sees it, and it goes at once when told)
        let mut was = false;
        while !w.is_finished() && t.elapsed().as_secs() < 15 {
            was |= seen();
            if was {
                leave_at(&tail);
            }
            unsafe { Sleep(5) };
        }
        assert!(was && w.is_finished());
        assert_eq!(w.join().unwrap(), Waited::Leave);
        assert!(!seen());
    }
    #[test]
    fn moments() {
        for (s, w) in [(0, "1970-01-01T00:00:00Z"), (951_782_400, "2000-02-29T00:00:00Z"), (1_735_689_599, "2024-12-31T23:59:59Z"), (4_107_542_400, "2100-03-01T00:00:00Z")] {
            assert_eq!(moment(s), w);
        }
    }
    #[test]
    fn ended_counts_for_this_sign_in_only() {
        assert!(signed_in().is_some());
        assert!(same(Some("7".into()), Some(7)));
        let key = format!(r"Software\GimboStart-Test-{}", std::process::id());
        assert!(!was_ended_in(&key));
        ended_in(&key);
        assert!(was_ended_in(&key));
        util::reg_delete_tree(HKEY_CURRENT_USER, &key);
        assert!(!was_ended_in(&key));
        assert!(!same(Some("7".into()), Some(8)) && !same(None, Some(7)) && !same(Some("7".into()), None));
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
            let fits = todo(true, have.as_deref(), exe, util::unix_now());
            sync(&n, false, exe).unwrap();
            assert_eq!(fits, Todo::Nothing, "{have:?}");
            assert!(have.is_some_and(|x| x.contains("LogonTrigger") && x.contains("<Priority>5</Priority>") && !x.contains("HighestAvailable")));
            assert!(there().is_none());
        })
        .join()
        .unwrap();
    }
}
