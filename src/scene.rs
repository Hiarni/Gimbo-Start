//! A group of programs as a place to work: each opens its window where it belongs on the screen.
//! Nothing of it runs on its own; after a start the new windows are looked for, for a while.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc as Shared, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR};

use crate::app::{Act, App, Fx};
use crate::cfg::{At, Pin};
use crate::launch::Go;
use crate::opened::{self, Window};
use crate::popup::Item;
use crate::util::{self, tr};

/// Where a window stands: on which screen, and in ten thousandths of the room free there.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    /// empty: the main screen
    #[serde(skip_serializing_if = "String::is_empty")]
    pub screen: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// filling the screen
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
}
const ALL: i32 = 10_000;
impl Room {
    fn of(x: i32, y: i32, w: i32, h: i32) -> Room {
        Room { x, y, w, h, ..Default::default() }
    }
    /// Values out of a damaged file; None when there is nothing sensible left.
    pub fn tidy(&self) -> Option<Room> {
        if self.full {
            return Some(Room { full: true, screen: self.screen.clone(), ..Room::of(0, 0, ALL, ALL) });
        }
        (self.w > 0 && self.h > 0).then(|| {
            let (w, h) = (self.w.clamp(500, 2 * ALL), self.h.clamp(500, 2 * ALL));
            // some of it stays to be seen
            Room { x: self.x.clamp(300 - w, ALL - 300), y: self.y.clamp(-300, ALL - 300), w, h, ..self.clone() }
        })
    }
    fn on(&self, a: &RECT) -> RECT {
        let (w, h) = ((a.right - a.left) as i64, (a.bottom - a.top) as i64);
        let p = |v: i32, n: i64| (v as i64 * n + ALL as i64 / 2).div_euclid(ALL as i64) as i32;
        RECT { left: a.left + p(self.x, w), top: a.top + p(self.y, h), right: a.left + p(self.x + self.w, w), bottom: a.top + p(self.y + self.h, h) }
    }
    fn from(r: &RECT, s: &Screen) -> Room {
        let (w, h) = (((s.work.right - s.work.left) as i64).max(1), ((s.work.bottom - s.work.top) as i64).max(1));
        let p = |v: i32, n: i64| ((v as i64 * ALL as i64 + n / 2).div_euclid(n)) as i32;
        Room { screen: s.id.clone(), ..Room::of(p(r.left - s.work.left, w), p(r.top - s.work.top, h), p(r.right - r.left, w), p(r.bottom - r.top, h)) }
    }
}

/// The places there are to choose from.
pub fn zones() -> [(&'static str, Room); 11] {
    let (half, third) = (ALL / 2, ALL / 3);
    [
        (tr("Ganzer Bildschirm", "Whole screen"), Room { full: true, ..Room::of(0, 0, ALL, ALL) }),
        (tr("Linke Hälfte", "Left half"), Room::of(0, 0, half, ALL)),
        (tr("Rechte Hälfte", "Right half"), Room::of(half, 0, half, ALL)),
        (tr("Links oben", "Top left"), Room::of(0, 0, half, half)),
        (tr("Rechts oben", "Top right"), Room::of(half, 0, half, half)),
        (tr("Links unten", "Bottom left"), Room::of(0, half, half, half)),
        (tr("Rechts unten", "Bottom right"), Room::of(half, half, half, half)),
        (tr("Linkes Drittel", "Left third"), Room::of(0, 0, third, ALL)),
        (tr("Mittleres Drittel", "Middle third"), Room::of(third, 0, third, ALL)),
        (tr("Rechtes Drittel", "Right third"), Room::of(2 * third, 0, ALL - 2 * third, ALL)),
        (tr("Groß in der Mitte", "Large in the middle"), Room::of(1500, 1000, 7000, 8000)),
    ]
}

// ---------------------------------------------------------------- screens

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// stays the same when screens are switched on in another order
    pub id: String,
    pub work: RECT,
    main: bool,
    m: isize,
}
/// The main one first, then from left to right.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        unsafe {
            let v = &mut *(l.0 as *mut Vec<Screen>);
            let mut i = MONITORINFOEXW::default();
            i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(m, &mut i as *mut _ as *mut MONITORINFO).as_bool() {
                let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
                // 1: the name of the screen itself, not of its place
                let id = if EnumDisplayDevicesW(PCWSTR(i.szDevice.as_ptr()), 0, &mut d, 1).as_bool() { util::from_wide(&d.DeviceID) } else { String::new() };
                let id = if id.is_empty() { util::from_wide(&i.szDevice) } else { id };
                v.push(Screen { id, work: i.monitorInfo.rcWork, main: i.monitorInfo.dwFlags & 1 != 0, m: m.0 as isize });
            }
        }
        true.into()
    }
    let mut v: Vec<Screen> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v.sort_by_key(|s| (!s.main, s.work.left, s.work.top));
    v
}
/// The screen a place means; one that is not connected: the main one.
fn screen_of<'a>(v: &'a [Screen], id: &str) -> Option<&'a Screen> {
    v.iter().find(|s| s.id == id && !id.is_empty()).or(v.first())
}

// ---------------------------------------------------------------- whose window is it?

/// A program of the group and what is known about it.
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub target: String,
    /// as Windows calls it
    pub name: String,
    pub aumid: String,
    pub room: Option<Room>,
}
#[derive(Default, Debug)]
struct Who {
    /// the program file, in lower case; empty for folders and files
    exe: String,
    aumid: String,
    name: String,
    /// a folder, or a file some program opens: known by the title only
    title: String,
    /// the same as the Explorer calls it, "Dokumente" for "Documents"
    shown: String,
    folder: bool,
    /// nothing else of the group lies in the folder of this program
    alone: bool,
    /// the program runs all kinds of things (a script, a web page): its window alone tells nothing
    host: bool,
}
/// Is it only what it is told that makes this program what was pinned?
fn hosts(exe: &str, args: &str) -> bool {
    const ALL: [&str; 18] = ["powershell", "pwsh", "cmd", "conhost", "wt", "windowsterminal", "python", "pythonw", "py", "pyw", "java", "javaw", "node", "wscript", "cscript", "mshta", "rundll32", "mmc"];
    let stem = Path::new(exe).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let args = format!(" {}", args.to_lowercase());
    let own: &[&str] = if matches!(stem.as_str(), "firefox" | "thunderbird" | "librewolf" | "waterfox") { &[" -p ", " -profile ", " --profile "] } else { &[" --app=", " --app-id=", " --profile-directory="] };
    args != " " && (ALL.contains(&stem.as_str()) || own.iter().any(|a| args.contains(a)))
}
fn who(j: &Job) -> Who {
    let mut w = Who { aumid: if crate::apps::is_packaged(&j.target) { j.target.clone() } else { j.aumid.clone() }, name: util::fold(&j.name), ..Default::default() };
    if crate::apps::is_packaged(&j.target) {
        return w;
    }
    use crate::known::Open;
    match crate::known::find(&j.target).map(|k| &k.open) {
        // places that are windows of the Explorer too
        Some(Open::Run("explorer.exe", to)) if !to.is_empty() => {
            (w.folder, w.title) = (true, w.name.clone());
            return w;
        }
        Some(Open::Run("control.exe", _)) => {
            (w.folder, w.title) = (true, w.name.clone());
            return w;
        }
        Some(Open::Run(f, _)) => {
            if f.ends_with(".exe") {
                w.exe = if *f == "explorer.exe" { util::expand(r"%windir%\explorer.exe").to_lowercase() } else { f.to_string() };
            }
            return w;
        }
        _ => {}
    }
    // what a shortcut leads to; where that does not tell, its name has to do
    let Some(t) = crate::known::folder_of(&j.target).and_then(|d| crate::apps::leads(&d.to_string_lossy())) else { return w };
    let (mut t, args) = t;
    if t.to_lowercase().ends_with(r"\explorer.exe") && !args.is_empty() {
        // "explorer.exe D:\Photos", "explorer.exe shell:AppsFolder\…"
        let to = args.trim_matches('"');
        if let Some(a) = to.to_lowercase().strip_prefix(r"shell:appsfolder\").and_then(|a| to.get(to.len() - a.len()..)) {
            w.aumid = a.to_string();
            return w;
        }
        if !util::is_dir(Path::new(to)) {
            (w.folder, w.title) = (true, w.name.clone());
            return w;
        }
        t = to.to_string();
    }
    let p = Path::new(&t);
    let end = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if end == "exe" {
        (w.exe, w.host) = (shows(&t, &args), hosts(&t, &args));
    } else if util::is_dir(p) {
        if !util::is_remote(&t) {
            w.shown = crate::apps::item(&t).map(|i| util::fold(&crate::apps::display_name(&i))).unwrap_or_default();
        }
        (w.folder, w.title) = (true, util::fold(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(t)));
    } else if p.is_absolute() && !matches!(end.as_str(), "" | "lnk" | "url" | "appref-ms") {
        w.title = util::fold(&p.file_stem().unwrap_or_default().to_string_lossy());
    }
    w
}
/// The program that has the window. A website as an app is started by a little helper of the browser.
fn shows(exe: &str, args: &str) -> String {
    let e = exe.to_lowercase();
    let Some(b) = e.strip_suffix("_proxy.exe").filter(|_| hosts(exe, args)) else { return e };
    // (some browsers keep the name of the helper they come from)
    let own = ["brave.exe", "vivaldi.exe"].iter().map(|n| Path::new(&e).with_file_name(n)).find(|p| p.exists());
    let b = format!("{b}.exe");
    own.filter(|_| !Path::new(&b).exists()).map_or(b, |p| p.to_string_lossy().into_owned())
}
/// The same for all of a group.
fn known(jobs: &[Job]) -> Vec<Who> {
    let mut v: Vec<Who> = jobs.iter().map(who).collect();
    let dirs: Vec<(String, String)> = v.iter().map(|w| (home(&w.exe), w.exe.clone())).collect();
    for w in &mut v {
        let d = home(&w.exe);
        w.alone = !dirs.iter().any(|o| o.0 == d && o.1 != w.exe);
    }
    v
}
fn home(exe: &str) -> String {
    Path::new(exe).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()
}
/// Another program from the same folder: only when window and program came after the start.
const BESIDE: u8 = 1;
/// What runs all kinds of things: only when the window came after the start.
const NEW: u8 = 2;
/// From here on it also counts as open already.
const SURE: u8 = 3;
/// A folder or a file by the title of a window: its name comes first there, and then only what the
/// program adds. Somewhere within the title it may mean anything.
fn titled(key: &str, name: &str, folder: bool) -> u8 {
    if name.is_empty() {
        return 0;
    }
    let key = key.trim_start_matches(['*', '•', '●', ' ']);
    if let Some(r) = key.strip_prefix(name) {
        let word = r.strip_prefix(' ').and_then(|r| r.split_once(' '));
        // "Bilder und 2 weitere Registerkarten"
        let tabs = word.is_some_and(|(a, b)| matches!(a, "und" | "and") && b.starts_with(|c: char| c.is_ascii_digit()));
        if r.is_empty() || [" - ", " – ", " — "].iter().any(|d| r.starts_with(d)) || folder && tabs || !folder && (r.starts_with('.') || [" [", " (", "*", " *"].iter().any(|d| r.starts_with(d))) {
            return 6;
        }
    }
    let free = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let within = !folder && name.chars().count() > 3 && key.match_indices(name).any(|(i, _)| free(key[..i].chars().next_back()) && free(key[i + name.len()..].chars().next()));
    if within { NEW } else { 0 }
}
/// How surely the window belongs to it; 0: not at all.
fn fits(k: &Who, w: &Window) -> u8 {
    let prog = w.icon.to_lowercase();
    let explorer = prog.ends_with(r"\explorer.exe");
    if !k.title.is_empty() {
        return if explorer != k.folder { 0 } else { titled(&w.key, &k.title, k.folder).max(titled(&w.key, &k.shown, k.folder)) };
    }
    // the Explorer itself: any window of it, after those that are meant to show a folder
    if k.exe.ends_with(r"\explorer.exe") {
        return if explorer { 3 } else { 0 };
    }
    if !k.aumid.is_empty() && w.icon.eq_ignore_ascii_case(&k.aumid) {
        return 5;
    }
    let mut beside = false;
    if !k.exe.is_empty() {
        if prog == k.exe && k.host {
            let named = k.name.chars().count() > 3 && w.key.contains(&k.name);
            let says = !k.aumid.is_empty() && opened::says(w.h).is_some_and(|i| i.eq_ignore_ascii_case(&k.aumid));
            return if says { 5 } else if named { SURE } else { NEW };
        }
        if prog == k.exe {
            return 5;
        }
        // one that only starts the real one, which lies below it. One beside it may as well be another
        // program of the same maker
        let home = home(&k.exe);
        let shared = [r"\windows", r"\system32", r"\syswow64", r"\program files", r"\program files (x86)", r"\programs", r"\bin"].iter().any(|s| home.ends_with(s));
        if let Some(r) = prog.strip_prefix(&home).and_then(|r| r.strip_prefix('\\')).filter(|_| !shared && home.matches('\\').count() > 1) {
            if r.contains('\\') {
                return 4;
            }
            beside = k.alone;
        }
    }
    // what Windows hands on to an app of the same name, as with its editor
    let stem = util::fold(&Path::new(&k.exe).file_stem().unwrap_or_default().to_string_lossy());
    let is = |n: &str| !n.is_empty() && (w.name == n || w.tail == n);
    if !explorer && (is(&k.name) || is(&stem)) { SURE } else if beside { BESIDE } else { 0 }
}
/// The best window for each, none given twice. `free`: which may be taken, and how sure it is.
fn deal(who: &[(usize, &Who)], v: &[Window], free: impl Fn(usize, &Window, u8) -> bool) -> Vec<(usize, usize)> {
    let mut all: Vec<(u8, usize, usize)> = who.iter().flat_map(|(j, k)| v.iter().enumerate().map(|(i, w)| (fits(k, w), *j, i))).filter(|x| x.0 > 0 && free(x.1, &v[x.2], x.0)).collect();
    // (of equals the program first in the group, and the window used last)
    all.sort_by_key(|x| (255 - x.0, x.1, x.2));
    let (mut jobs, mut wins, mut out) = (HashSet::new(), HashSet::new(), Vec::new());
    for (_, j, i) in all {
        if !jobs.contains(&j) && !wins.contains(&i) {
            jobs.insert(j);
            wins.insert(i);
            out.push((j, i));
        }
    }
    out
}

/// Which of them are open. One without a frame (the whole screen for a film) or too busy to answer
/// counts too, when there is no better window.
fn open(all: &[Who], v: &[Window]) -> Vec<(usize, usize)> {
    let all: Vec<(usize, &Who)> = all.iter().enumerate().collect();
    let mut out = deal(&all, v, |_, w, n| n >= SURE && proper(HWND(w.h as *mut _)));
    let rest: Vec<(usize, &Who)> = all.into_iter().filter(|a| !out.iter().any(|o| o.0 == a.0)).collect();
    let more = deal(&rest, v, |_, w, n| n >= SURE && !out.iter().any(|o| v[o.1].h == w.h));
    out.extend(more);
    out
}

// ---------------------------------------------------------------- windows and places

/// As it is seen: Windows counts an invisible edge around it as well.
fn seen(h: HWND) -> Option<(RECT, RECT)> {
    unsafe {
        let (mut all, mut see) = (RECT::default(), RECT::default());
        GetWindowRect(h, &mut all).ok()?;
        let ok = DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut see as *mut _ as *mut _, size_of::<RECT>() as u32).is_ok();
        // (one on its way to another screen may tell nonsense)
        let near = |a: i32, b: i32| (a - b).abs() < 64;
        let sane = ok && near(all.left, see.left) && near(all.top, see.top) && near(all.right, see.right) && near(all.bottom, see.bottom);
        Some((all, if sane { see } else { all }))
    }
}
/// Where a window stands now. Folded up, Windows only tells where it was before it was put to a side:
/// None, unless it filled the screen.
fn room_of(h: HWND, v: &[Screen]) -> Option<Room> {
    unsafe {
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let s = v.iter().find(|s| s.m == m.0 as isize)?;
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let down = IsIconic(h).as_bool();
        if down {
            GetWindowPlacement(h, &mut p).ok()?;
        }
        if IsZoomed(h).as_bool() || down && p.flags.contains(WPF_RESTORETOMAXIMIZED) {
            return Some(Room { full: true, screen: s.id.clone(), ..Room::of(0, 0, ALL, ALL) });
        }
        let r = if down { return None } else { seen(h)?.1 };
        // without a frame and over all of it: a film, or F11
        if !proper(h) && r.left <= s.work.left && r.top <= s.work.top && r.right >= s.work.right && r.bottom >= s.work.bottom {
            return Some(Room { full: true, screen: s.id.clone(), ..Room::of(0, 0, ALL, ALL) });
        }
        Room::from(&r, s).tidy()
    }
}
/// Puts a window to its place. True: it stands there already.
fn put(h: HWND, room: &Room, v: &[Screen]) -> bool {
    let Some(s) = screen_of(v, &room.screen) else { return true };
    unsafe {
        let here = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize == s.m;
        let (big, down) = (IsZoomed(h).as_bool(), IsIconic(h).as_bool());
        if room.full && big && here {
            return true;
        }
        if down {
            // it may fill the screen again by that: looked at in the next round
            let _ = ShowWindowAsync(h, SW_RESTORE);
            return false;
        }
        if big {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        let Some((all, see)) = seen(h) else { return true };
        // filling a screen begins on that screen
        let to = if room.full { Room::of(1500, 1500, 7000, 7000).on(&s.work) } else { room.on(&s.work) };
        let sizes = GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0;
        let near = |a: i32, b: i32| (a - b).abs() <= 3;
        let there = !big && near(see.left, to.left) && near(see.top, to.top) && (!sizes || near(see.right, to.right) && near(see.bottom, to.bottom));
        if there && !room.full {
            return true;
        }
        let edge = if big { [0; 4] } else { [see.left - all.left, see.top - all.top, all.right - see.right, all.bottom - see.bottom] };
        let (x, y) = (to.left - edge[0], to.top - edge[1]);
        let how = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | if sizes { SET_WINDOW_POS_FLAGS(0) } else { SWP_NOSIZE };
        // (refused by a program with administrator rights: that one stays where it is)
        let r = SetWindowPos(h, None, x, y, to.right + edge[2] - x, to.bottom + edge[3] - y, how);
        if room.full && GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_MAXIMIZEBOX.0 != 0 {
            let _ = ShowWindowAsync(h, SW_MAXIMIZE);
        }
        r.is_err()
    }
}
/// A window to work in, not the picture a program shows while it starts.
fn proper(h: HWND) -> bool {
    unsafe {
        let s = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        (s & WS_CAPTION.0 == WS_CAPTION.0 || s & WS_THICKFRAME.0 != 0) && !IsHungAppWindow(h).as_bool()
    }
}

// ---------------------------------------------------------------- starting

/// So long the windows of a start are waited for.
const PATIENCE: Duration = Duration::from_secs(45);
/// A program that puts its window where it was the last time does so within this time.
const SETTLED: Duration = Duration::from_secs(3);
/// A window to sign in was closed: within this time the real one comes.
const NEXT: Duration = Duration::from_secs(4);
/// No window after this time: whoever starts it again means it (a question of Windows denied, say).
const SLOW: Duration = Duration::from_secs(15);

/// A program that was started, and the place its window is to have. One without a place counts too:
/// its window belongs to no other.
struct Seat {
    target: String,
    room: Option<Room>,
    who: Who,
    begin: Instant,
    /// when it was really started last
    ran: Instant,
    /// windows and programs that were there before the start
    before: Shared<(HashSet<isize>, HashSet<u32>)>,
    at: Option<Sits>,
    /// since when the window it had is closed
    gone: Option<Instant>,
}
#[derive(Clone, Copy)]
struct Sits {
    h: isize,
    pid: u32,
    since: Instant,
    /// how often it was put there
    n: u32,
    /// it is there now, and is not moved any more
    stands: bool,
}
impl Sits {
    fn new(w: &Window) -> Sits {
        Sits { h: w.h, pid: w.pid, since: Instant::now(), n: 0, stands: false }
    }
    fn there(&self) -> bool {
        let h = HWND(self.h as *mut _);
        opened::owner(h) == self.pid && unsafe { IsWindowVisible(h) }.as_bool()
    }
}
/// All that is waited for, of several groups maybe; one thread looks after it.
#[derive(Default)]
struct Hall {
    seats: Vec<Seat>,
    watched: bool,
}
static HALL: Mutex<Hall> = Mutex::new(Hall { seats: Vec::new(), watched: false });

/// Does the user move this window right now?
fn moving(h: HWND) -> bool {
    let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(0, &mut g) }.is_ok() && g.flags.contains(GUI_INMOVESIZE) && g.hwndMoveSize == h
}
/// Without a frame and over all of its screen: a film, or F11.
fn fills(h: HWND) -> bool {
    let (s, _) = crate::ui::monitor_info(unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) });
    !proper(h) && seen(h).is_some_and(|(r, _)| r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom)
}
/// Starts what is not open yet and puts every window to its place.
pub fn start(jobs: Vec<Job>) {
    if util::dry() {
        return util::log(&format!("dry: scene {jobs:?}"));
    }
    util::spawn_com("scene", move || {
        let before = opened::list();
        let known = known(&jobs);
        let (go, watch) = {
            let mut hall = HALL.lock().unwrap();
            let go = hall.enter(jobs, known, &before, fills);
            (go, !std::mem::replace(&mut hall.watched, true))
        };
        for t in go {
            crate::launch::go(Go::Open(t));
        }
        if watch {
            while let Some(ms) = { HALL.lock().unwrap().look() } {
                std::thread::sleep(Duration::from_millis(ms));
            }
        }
    });
}
impl Hall {
    /// Takes in a group and tells what is to be started. A second start of the same program goes on
    /// where the first one is.
    fn enter(&mut self, jobs: Vec<Job>, known: Vec<Who>, before: &[Window], film: impl Fn(HWND) -> bool) -> Vec<String> {
        let open = open(&known, before);
        let there = Shared::new(before.iter().map(|w| (w.h, w.pid)).unzip());
        let mut go = Vec::new();
        for (i, (j, who)) in jobs.into_iter().zip(known).enumerate() {
            let old = self.seats.iter().position(|s| s.target.eq_ignore_ascii_case(&j.target)).map(|n| self.seats.remove(n)).filter(|s| s.begin.elapsed() < PATIENCE);
            let found = open.iter().find(|o| o.0 == i).map(|o| &before[o.1]);
            let mut seat = Seat { target: j.target, room: j.room, who, begin: Instant::now(), ran: old.as_ref().map_or_else(Instant::now, |o| o.ran), before: there.clone(), at: None, gone: None };
            if let Some(w) = found {
                let h = HWND(w.h as *mut _);
                // (one that shows a film on the whole screen goes on doing so, and the picture of a
                // program that starts is not its window yet)
                let film = film(h);
                if film || proper(h) {
                    seat.at = Some(Sits { stands: film, ..Sits::new(w) });
                }
            } else if old.as_ref().is_none_or(|o| !o.at.is_some_and(|a| a.there()) && o.gone.map_or(o.ran.elapsed() > SLOW, |t| t.elapsed() > NEXT)) {
                seat.ran = Instant::now();
                go.push(seat.target.clone());
            }
            if let Some(o) = old {
                // what came since the first start is not one of before
                seat.before = o.before;
                if go.last() != Some(&seat.target) {
                    seat.gone = o.gone;
                }
                seat.at = o.at.filter(|a| a.there()).map(|a| Sits { since: Instant::now(), n: 0, stands: film(HWND(a.h as *mut _)), ..a }).or(seat.at);
            }
            self.seats.push(seat);
        }
        go
    }
    /// One round, and the milliseconds until the next. None: nothing is waited for any more.
    fn look(&mut self) -> Option<u64> {
        self.seats.retain(|s| s.begin.elapsed() < PATIENCE);
        if !self.seats.iter().any(|s| s.room.is_some()) {
            *self = Hall::default();
            return None;
        }
        // a click or a pull in a window is not to end beside it
        let busy = unsafe { if GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 { GetForegroundWindow() } else { HWND::default() } };
        let v = screens();
        for s in &mut self.seats {
            let Some(a) = &mut s.at else { continue };
            if !a.there() {
                // only the window to sign in, or to load: the real one is still to come
                (s.at, s.gone) = (None, Some(Instant::now()));
                continue;
            }
            let Some(room) = s.room.as_ref().filter(|_| !a.stands) else { continue };
            let h = HWND(a.h as *mut _);
            // whoever moves it right now knows where it belongs
            if moving(h) {
                a.stands = true;
            } else if h == busy {
                a.since = Instant::now();
            } else if a.n < 6 && !put(h, room, &v) {
                a.n += 1;
            } else if a.since.elapsed() > SETTLED {
                a.stands = true;
            }
        }
        if self.seats.iter().any(|s| s.at.is_none()) {
            self.fill(&opened::list(), |w| proper(HWND(w.h as *mut _)));
        }
        let calm = self.seats.iter().all(|s| s.at.is_some_and(|a| a.stands || s.room.is_none()));
        Some(if calm { 600 } else { 200 })
    }
    /// Gives the windows that are new to those who have none yet.
    fn fill(&mut self, now: &[Window], good: impl Fn(&Window) -> bool) {
        let taken: HashSet<isize> = self.seats.iter().filter_map(|s| s.at.map(|a| a.h)).collect();
        let empty: Vec<(usize, &Who)> = self.seats.iter().enumerate().filter(|s| s.1.at.is_none()).map(|(i, s)| (i, &s.who)).collect();
        let found = deal(&empty, now, |i, w, n| {
            let (old, ran) = &*self.seats[i].before;
            (n > BESIDE || !ran.contains(&w.pid)) && !old.contains(&w.h) && !taken.contains(&w.h) && good(w)
        });
        for (i, w) in found {
            (self.seats[i].at, self.seats[i].gone) = (Some(Sits::new(&now[w])), None);
        }
    }
}

// ---------------------------------------------------------------- remembering

/// The places read for a group: which question it answers, the group by its first program and its
/// name, and where each program stands (None: it has no window now).
pub struct Kept {
    turn: u32,
    g: usize,
    rooms: Vec<(String, Option<Room>)>,
}

#[cfg(test)]
impl Kept {
    pub fn new(turn: u32, g: usize, rooms: Vec<(String, Option<Room>)>) -> Kept {
        Kept { turn, g, rooms }
    }
}

/// A slow answer never takes the place of a later one.
fn lay(slot: &std::sync::Mutex<Option<Kept>>, k: Kept) {
    let mut s = slot.lock().unwrap();
    if s.as_ref().is_none_or(|o| o.turn < k.turn) {
        *s = Some(k);
    }
}

impl App {
    fn jobs(&self, v: &[Pin]) -> Vec<Job> {
        v.iter()
            .filter(|p| !p.is_folder())
            .map(|p| {
                let a = self.find_app(&p.target);
                Job { target: p.target.clone(), name: a.map_or_else(|| self.app_name(&p.target), |a| a.name.clone()), aumid: a.map(|a| a.aumid.clone()).unwrap_or_default(), room: p.room.clone() }
            })
            .collect()
    }
    /// Do the programs of this group have places?
    pub fn is_scene(&self, g: usize) -> bool {
        self.cfg.pins.get(g).is_some_and(|g| g.items.iter().any(|p| p.room.is_some()))
    }
    /// More at once than that are a mistake, here as everywhere.
    pub fn can_start_scene(&self, g: usize) -> bool {
        self.is_scene(g) && self.cfg.pins[g].items.iter().filter(|p| !p.is_folder()).count() <= crate::menu::MANY
    }
    pub fn scene_start(&mut self, g: usize) {
        if !self.can_start_scene(g) {
            return;
        }
        let jobs = self.cfg.pins.get(g).map(|g| self.jobs(&g.items)).unwrap_or_default();
        for j in &jobs {
            self.count(&j.target);
        }
        self.fx.push(Fx::Hide);
        self.fx.push(Fx::Scene(jobs));
    }
    /// Reads where the windows of a group stand now; the answer comes as a message.
    pub fn scene_keep(&mut self, g: usize) {
        let Some(jobs) = self.cfg.pins.get(g).map(|g| self.jobs(&g.items)) else { return };
        self.next_choice(vec![Item::new('\u{E7C4}', tr("Die Fenster werden angesehen …", "Looking at the windows …"), Act::Nothing)], tr("Fensterplätze", "Window places"));
        let (turn, slot, h) = (self.popup.asked, self.got_rooms.clone(), self.main.0 as isize);
        if self.demo {
            return;
        }
        util::spawn_com("places", move || {
            let (v, s) = (opened::list(), screens());
            let found = open(&known(&jobs), &v);
            let rooms = jobs.iter().enumerate().map(|(i, j)| (j.target.clone(), found.iter().find(|f| f.0 == i).and_then(|f| room_of(HWND(v[f.1].h as *mut _), &s)))).collect();
            lay(&slot, Kept { turn, g, rooms });
            crate::app::post(h, crate::app::WM_SCENE, 0);
        });
    }
    pub fn rooms_came(&mut self) {
        let Some(k) = self.got_rooms.lock().unwrap().take() else { return };
        // closed or gone elsewhere meanwhile: nothing changes behind anybody's back
        if k.turn != self.popup.asked || !self.popup.shown {
            return;
        }
        let Some(g) = self.cfg.pins.get_mut(k.g).filter(|g| k.rooms.iter().all(|r| g.items.iter().any(|p| p.target == r.0))) else { return };
        let n = k.rooms.iter().filter(|r| r.1.is_some()).count();
        for (t, r) in &k.rooms {
            if let (Some(p), Some(r)) = (g.items.iter_mut().find(|p| p.target == *t), r) {
                p.room = Some(r.clone());
            }
        }
        let rows = g.items.clone();
        if n > 0 {
            self.changed();
        }
        let mut v: Vec<Item> = rows
            .iter()
            .filter(|p| !p.is_folder())
            .map(|p| {
                let open = k.rooms.iter().any(|r| r.0 == p.target && r.1.is_some());
                let l = self.pin_label(p);
                Item { room: p.room.clone(), ..Item::new('\u{E711}', &if open { l } else if p.room.is_some() { format!("{l} ({})", tr("wie bisher", "as before")) } else { format!("{l} ({})", tr("nicht offen oder minimiert", "not open or minimised")) }, Act::Nothing) }
            })
            .collect();
        v.push(Item::new('\u{E73E}', if n > 0 { tr("Gut so", "Fine") } else { tr("Erst die Fenster öffnen und hinstellen", "First open the windows and arrange them") }, Act::Cancel).line());
        let title = format!("{}: {n} {} {}", tr("Plätze gemerkt", "Places kept"), tr("von", "of"), k.rooms.len());
        self.fill_popup(v, &title);
    }

    /// Where the window of a pinned program goes when its group is started.
    pub fn room_menu(&mut self, a: At) {
        let Some(p) = self.cfg.at(a).cloned() else { return };
        let now = p.room.clone();
        let on = now.as_ref().map(|r| r.screen.clone()).unwrap_or_default();
        let screens = if self.demo { Vec::new() } else { screens() };
        let here = screen_of(&screens, &on).map(|s| s.id.clone());
        let set = |r: Option<Room>| Act::RoomSet(a, p.target.clone(), r);
        let same = |x: &Room, y: &Room| (x.x - y.x).abs() < 60 && (x.y - y.y).abs() < 60 && (x.w - y.w).abs() < 60 && (x.h - y.h).abs() < 60 && x.full == y.full;
        let mut v: Vec<Item> = zones().into_iter().map(|(n, r)| Item { room: Some(r.clone()), on: Some(now.as_ref().is_some_and(|x| same(x, &r))), ..Item::new(' ', n, set(Some(Room { screen: on.clone(), ..r }))) }).collect();
        if let Some(r) = now.as_ref().filter(|r| !zones().iter().any(|z| same(&z.1, r))) {
            v.insert(0, Item { room: Some(r.clone()), on: Some(true), ..Item::new(' ', tr("Gemerkter Platz", "Kept place"), set(Some(r.clone()))) });
        }
        if screens.len() > 1 {
            for (i, s) in screens.iter().enumerate() {
                let r = Room { screen: if s.main { String::new() } else { s.id.clone() }, ..now.clone().unwrap_or_else(|| zones()[0].1.clone()) };
                let mut it = Item::new('\u{E7F4}', &format!("{} {}{}", tr("Bildschirm", "Screen"), i + 1, if s.main { tr(" (Haupt)", " (main)") } else { "" }), Act::RoomScreen(a, p.target.clone(), r)).check(now.is_some() && here.as_ref() == Some(&s.id));
                it.sep = i == 0;
                v.push(it);
            }
        }
        if now.is_some() {
            v.push(Item::new('\u{E711}', tr("Kein fester Platz", "No fixed place"), set(None)).line());
        }
        self.next_choice(v, &self.pin_label(&p));
    }
    pub fn room_set(&mut self, a: At, target: &str, r: Option<Room>) {
        if let Some(p) = self.cfg.at_mut(a).filter(|p| p.target == target) {
            p.room = r;
            self.changed();
        }
    }
    pub fn scene_forget(&mut self, g: usize) {
        if let Some(g) = self.cfg.pins.get_mut(g) {
            for p in &mut g.items {
                p.room = None;
                p.items.iter_mut().for_each(|q| q.room = None);
            }
            self.changed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_slow_answer_does_not_replace_a_later_one() {
        let s = std::sync::Mutex::new(None);
        let n = |s: &std::sync::Mutex<Option<Kept>>| s.lock().unwrap().as_ref().map(|k| k.turn);
        for (turn, now) in [(2, 2), (1, 2), (3, 3)] {
            lay(&s, Kept { turn, g: 0, rooms: Vec::new() });
            assert_eq!(n(&s), Some(now));
        }
    }
    use crate::opened::window;

    #[test]
    fn a_place_survives_the_way_there_and_back() {
        for work in [RECT { left: 0, top: 0, right: 1920, bottom: 1032 }, RECT { left: -2560, top: -200, right: 0, bottom: 1192 }, RECT { left: 1920, top: 0, right: 5760, bottom: 2112 }] {
            let s = Screen { id: "s".into(), work, main: true, m: 1 };
            for (n, z) in zones() {
                let r = z.on(&work);
                assert!(r.left >= work.left && r.right <= work.right + 1 && r.top >= work.top && r.bottom <= work.bottom + 1, "{n} {r:?}");
                let back = Room::from(&r, &s).on(&work);
                assert!((back.left - r.left).abs() < 2 && (back.right - r.right).abs() < 2 && (back.bottom - r.bottom).abs() < 2, "{n}");
            }
            // the halves meet and fill the screen
            let (l, r) = (zones()[1].1.on(&work), zones()[2].1.on(&work));
            assert!(l.right == r.left && l.left == work.left && r.right == work.right);
        }
        // nonsense from a file
        assert!(Room::default().tidy().is_none() && Room::of(0, 0, -5, 3).tidy().is_none());
        let r = Room::of(i32::MIN / 2, i32::MAX / 2, i32::MAX, 1).tidy().unwrap();
        assert!(r.x + r.w >= 300 && r.y < ALL && r.h == 500, "{r:?}");
        assert_eq!(Room { full: true, ..Room::of(-9, 9, 0, 0) }.tidy().unwrap().w, ALL);
    }
    #[test]
    fn whose_window_it_is() {
        let exe = |p: &str| Who { exe: p.to_lowercase(), alone: true, ..Default::default() };
        let w = |p: &str, t: &str| window(1, 2, t.into(), p.into(), p);
        // itself; the one it starts, which lies below it; not any other in a folder for all
        assert_eq!(fits(&exe(r"C:\A\Editor.exe"), &w(r"c:\a\editor.EXE", "x")), 5);
        assert_eq!(fits(&exe(r"C:\Users\x\AppData\Local\Discord\Update.exe"), &w(r"C:\Users\x\AppData\Local\Discord\app-1.0\Discord.exe", "Discord")), 4);
        assert_eq!(fits(&exe(r"C:\Windows\System32\cmd.exe"), &w(r"C:\Windows\System32\notepad.exe", "x")), 0);
        assert_eq!(fits(&exe(r"C:\Windows\notepad.exe"), &w(r"C:\Windows\System32\mspaint.exe", "x")), 0);
        // one beside it only after the start, and not when that is another one of the group
        assert_eq!(fits(&exe(r"C:\P\Office\winword.exe"), &w(r"C:\P\Office\EXCEL.EXE", "Mappe1 - Excel")), 1);
        assert_eq!(fits(&Who { alone: false, ..exe(r"C:\P\Office\winword.exe") }, &w(r"C:\P\Office\EXCEL.EXE", "Mappe1 - Excel")), 0);
        // so the other one being open does not count as this one being open
        let office = |p: &str| [exe(&format!(r"C:\P\Office\{p}"))];
        let v = [w(r"C:\P\Office\EXCEL.EXE", "Mappe1 - Excel")];
        assert!(open(&office("winword.exe"), &v).is_empty() && open(&office("excel.exe"), &v) == [(0, 0)]);
        // a script: any window of what runs it only after the start, unless the title names it
        let ps = [Who { host: true, name: "backup".into(), ..exe(r"C:\W\powershell.exe") }];
        let v = [w(r"C:\W\powershell.exe", "Windows PowerShell")];
        assert!(fits(&ps[0], &v[0]) == NEW && open(&ps, &v).is_empty());
        assert_eq!(fits(&ps[0], &w(r"C:\W\powershell.exe", "Backup läuft")), SURE);
        assert!(hosts(r"C:\b\chrome.exe", "--profile-directory=\"Profile 1\" --app-id=x") && hosts(r"C:\b\firefox.exe", "-P Arbeit") && hosts("cmd.exe", "/k x"));
        assert!(!hosts(r"C:\b\chrome.exe", "") && !hosts("cmd.exe", "") && !hosts(r"C:\S\steam.exe", "-silent") && !hosts(r"C:\D\Update.exe", "--processStart Discord.exe"));
        // a website as an app: the helper starts it, the browser has the window
        assert_eq!((shows(r"C:\b\Chrome_proxy.exe", "--app-id=x").as_str(), shows(r"C:\b\msedge_proxy.exe", "--app-id=x").as_str(), shows(r"C:\b\net_proxy.exe", "-v").as_str()), (r"c:\b\chrome.exe", r"c:\b\msedge.exe", r"c:\b\net_proxy.exe"));
        assert!(hosts(r"C:\b\chrome_proxy.exe", "--profile-directory=Default --app-id=x"));
        let app = Who { exe: shows(r"C:\b\chrome_proxy.exe", "--app-id=x"), host: true, name: "karten".into(), ..Default::default() };
        assert_eq!((fits(&app, &w(r"C:\b\chrome.exe", "Wien - Ort")), fits(&app, &w(r"C:\b\chrome.exe", "Karten - Wien"))), (NEW, SURE));
        // (a shortcut to one, read for real; the browser beside the helper may have another name)
        std::thread::spawn(|| unsafe {
            use windows::core::{Interface, PCWSTR};
            use windows::Win32::System::Com::*;
            let d = std::env::temp_dir().join(format!("gimbo-web-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            let (f, l) = (d.join("chrome_proxy.exe"), d.join("Karten.lnk"));
            std::fs::write(&f, b"x").unwrap();
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            let s: windows::Win32::UI::Shell::IShellLinkW = CoCreateInstance(&windows::Win32::UI::Shell::ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            s.SetPath(PCWSTR(util::wide(&f.to_string_lossy()).as_ptr())).unwrap();
            s.SetArguments(windows::core::w!("--profile-directory=Default --app-id=x")).unwrap();
            s.cast::<IPersistFile>().unwrap().Save(PCWSTR(util::wide(&l.to_string_lossy()).as_ptr()), true).unwrap();
            let name = || Path::new(&who(&Job { target: l.to_string_lossy().into(), name: "Karten".into(), ..Default::default() }).exe).file_name().unwrap().to_string_lossy().into_owned();
            assert_eq!(name(), "chrome.exe");
            std::fs::write(d.join("brave.exe"), b"x").unwrap();
            assert_eq!(name(), "brave.exe");
            std::fs::write(d.join("chrome.exe"), b"x").unwrap();
            assert_eq!(name(), "chrome.exe");
            let _ = std::fs::remove_dir_all(&d);
        })
        .join()
        .unwrap();
        // the Explorer: any window of it, but a folder comes first
        let ex = exe(r"C:\Windows\explorer.exe");
        assert_eq!((fits(&ex, &w(r"C:\Windows\explorer.exe", "Start – Explorer")), fits(&ex, &w(r"C:\Windows\notepad.exe", "Explorer"))), (3, 0));
        assert_eq!(fits(&exe(r"D:\tool.exe"), &w(r"D:\andere\b.exe", "x")), 0);
        assert_eq!(fits(&exe(r"C:\Windows\System32\notepad.exe"), &window(1, 2, "x".into(), "Fam!App".into(), r"C:\Program Files\WindowsApps\Fam\Notepad.exe")), 3);
        // an app of the Store by its id, and by name where nothing else is known
        let app = Who { aumid: "Fam!App".into(), name: "rechner".into(), ..Default::default() };
        assert_eq!(fits(&app, &window(1, 2, "Rechner".into(), "fam!app".into(), "")), 5);
        assert_eq!(fits(&app, &window(1, 2, "Rechner".into(), r"C:\x\calc.exe".into(), r"C:\x\calc.exe")), 3);
        // a folder is a window of the Explorer with its name; a file is part of some title
        let dir = Who { title: "projekte".into(), folder: true, ..Default::default() };
        assert!(fits(&dir, &w(r"C:\Windows\explorer.exe", "Projekte – Explorer")) > 0 && fits(&dir, &w(r"C:\Windows\explorer.exe", "Projekte")) > 0);
        assert_eq!(fits(&dir, &w(r"C:\b\browser.exe", "Projekte")) + fits(&dir, &w(r"C:\Windows\explorer.exe", "Projekte2")), 0);
        let doc = Who { title: "haushalt 2027".into(), ..Default::default() };
        assert!(fits(&doc, &w(r"C:\o\calc.exe", "Haushalt 2027.ods - Calc")) > 0);
        // its name within another word, or that of a longer one, is another thing
        for (key, name, folder, want) in [
            ("flugplan - browser", "plan", false, 0),
            ("neuer plan fur heute - browser", "plan", false, NEW),
            ("*plan – editor", "plan", false, 6),
            ("plan.xlsx - excel", "plan", false, 6),
            ("plan b.xlsx - excel", "plan", false, NEW),
            ("bilder 2024 – explorer", "bilder", true, 0),
            ("bilder – explorer", "bilder", true, 6),
            ("bilder und 2 weitere registerkarten – explorer", "bilder", true, 6),
            ("bilder und musik", "bilder", true, 0),
            ("abc - editor", "", false, 0),
        ] {
            assert_eq!(titled(key, name, folder), want, "{key}");
        }
    }
    #[test]
    fn what_a_pinned_program_leads_to() {
        std::thread::spawn(|| {
            use windows::Win32::System::Com::*;
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
            let dir = std::env::temp_dir().join(format!("gimbo-start-wer-{}", std::process::id()));
            std::fs::create_dir_all(dir.join("Projekte")).unwrap();
            let job = |t: &str, n: &str| who(&Job { target: t.into(), name: n.into(), ..Default::default() });
            let link = |to: &str, args: &str| unsafe {
                use windows::core::Interface;
                let l: windows::Win32::UI::Shell::IShellLinkW = CoCreateInstance(&windows::Win32::UI::Shell::ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                l.SetPath(PCWSTR(util::wide(to).as_ptr())).unwrap();
                l.SetArguments(PCWSTR(util::wide(args).as_ptr())).unwrap();
                let p = dir.join("Steam.lnk");
                l.cast::<IPersistFile>().unwrap().Save(PCWSTR(util::wide(&p.to_string_lossy()).as_ptr()), true).unwrap();
                p.to_string_lossy().into_owned()
            };
            let w = job(&link(&util::expand(r"%windir%\System32\charmap.exe"), ""), "Zeichentabelle");
            assert!(w.exe.ends_with(r"\charmap.exe") && w.title.is_empty() && w.name == "zeichentabelle", "{w:?}");
            let tab = window(1, 2, "Steam :: Angebote - Browser".into(), r"C:\b\browser.exe".into(), r"C:\b\browser.exe");
            assert_eq!(fits(&w, &tab), 0);
            let w = job(&link(&dir.join("Projekte").to_string_lossy(), ""), "x");
            assert!(w.folder && w.title == "projekte");
            // what the Explorer or a browser is told to show
            let ex = util::expand(r"%windir%\explorer.exe");
            let w = job(&link(&ex, &format!("\"{}\"", dir.join("Projekte").display())), "x");
            assert!(w.folder && w.title == "projekte" && w.exe.is_empty(), "{w:?}");
            let w = job(&link(&ex, r"shell:AppsFolder\Fam_1!App"), "Mein Spiel");
            assert!(w.aumid == "Fam_1!App" && w.exe.is_empty() && !w.folder, "{w:?}");
            let w = job(&link(&util::expand(r"%windir%\System32\cmd.exe"), "/k backup"), "Backup");
            assert!(w.host && w.exe.ends_with("cmd.exe"), "{w:?}");
            // a shortcut that leads nowhere goes by its name, not by that of its file
            let w = job(&dir.join("weg.lnk").to_string_lossy(), "Spiel");
            assert!(w.title.is_empty() && w.exe.is_empty() && w.name == "spiel", "{w:?}");
            // as the Explorer calls it
            let c = job(r"C:\", "x");
            assert!(c.folder && c.shown.contains("(c:)"), "{c:?}");
            let d = job("known:documents", "Dokumente");
            assert!(d.folder && !d.shown.is_empty(), "{d:?}");
            let (pc, ex, cmd) = (job("known:computer", "Dieser PC"), job("known:explorer", "Explorer"), job("known:cmd", "Eingabeaufforderung"));
            assert!(pc.folder && pc.title == "dieser pc" && ex.exe.ends_with(r"\explorer.exe") && cmd.exe == "cmd.exe");
            let two = known(&[Job { target: r"C:\P\O\a.exe".into(), ..Default::default() }, Job { target: r"C:\P\O\b.exe".into(), ..Default::default() }, Job { target: r"C:\P\X\c.exe".into(), ..Default::default() }]);
            assert_eq!(two.iter().map(|w| w.alone).collect::<Vec<_>>(), [false, false, true]);
            let _ = std::fs::remove_dir_all(&dir);
        })
        .join()
        .unwrap();
    }
    #[test]
    fn every_window_goes_to_one_program_only() {
        let (a, b) = (Who { exe: r"c:\a\e.exe".into(), ..Default::default() }, Who { exe: r"c:\a\e.exe".into(), ..Default::default() });
        let other = Who { name: "e".into(), ..Default::default() };
        let v = [window(1, 1, "eins".into(), r"C:\a\e.exe".into(), r"C:\a\e.exe"), window(2, 1, "zwei".into(), r"C:\a\e.exe".into(), r"C:\a\e.exe")];
        assert_eq!(deal(&[(0, &a), (1, &b)], &v, |_, _, _| true), [(0, 0), (1, 1)]);
        // the surer one first, and nothing for the third
        assert_eq!(deal(&[(0, &other), (1, &a)], &v[..1], |_, _, _| true), [(1, 0)]);
        assert!(deal(&[(0, &a)], &v, |_, _, _| false).is_empty());
        // a program and a file it shows: each its own window, in whichever order
        let doc = Who { title: "budget".into(), ..Default::default() };
        let v = [window(1, 1, "Budget.xlsx - Excel".into(), r"C:\a\e.exe".into(), r"C:\a\e.exe"), window(2, 1, "Mappe1 - Excel".into(), r"C:\a\e.exe".into(), r"C:\a\e.exe")];
        for (i, j) in [(0, 1), (1, 0)] {
            let mut d = deal(&[(i, &a), (j, &doc)], &v, |_, _, _| true);
            d.sort_by_key(|x| x.1);
            assert_eq!(d, [(j, 0), (i, 1)]);
        }
    }
    #[test]
    fn a_second_start_goes_on_where_the_first_one_is() {
        let job = |t: &str, room: bool| Job { target: t.into(), room: room.then(|| zones()[1].1.clone()), ..Default::default() };
        let jobs = |v: &[(&str, bool)]| v.iter().map(|(t, r)| job(t, *r)).collect::<Vec<_>>();
        let enter = |h: &mut Hall, v: &[(&str, bool)], w: &[Window]| {
            let j = jobs(v);
            let k = known(&j);
            h.enter(j, k, w, |_| false)
        };
        let win = |h: isize, pid: u32, p: &str, t: &str| window(h, pid, t.into(), p.into(), p);
        let (a, b, c) = (r"C:\P\A\a.exe", r"C:\P\B\b.exe", r"C:\P\C\c.exe");
        let mut h = Hall::default();
        let first = [win(-5, 1, c, "c alt")];
        assert_eq!(enter(&mut h, &[(a, true), (b, false)], &first), [a, b]);
        // again while nothing is there yet: not started twice; another group: waits beside it
        assert!(enter(&mut h, &[(a, true), (b, false)], &first).is_empty() && h.seats.len() == 2);
        assert!(enter(&mut h, &[(c, true)], &first).is_empty() && h.seats.len() == 3);
        // the windows come; one without a place has its own all the same
        let now = [win(-7, 3, b, "b"), win(-6, 2, a, "a"), win(-5, 1, c, "c alt")];
        h.fill(&now, |_| true);
        let at = |h: &Hall, t: &str| h.seats.iter().find(|s| s.target == t).and_then(|s| s.at).map(|a| a.h);
        assert_eq!((at(&h, a), at(&h, b), at(&h, c)), (Some(-6), Some(-7), None));
        // those windows are none of this test's making, so they are gone again: the next one counts
        assert!(h.look().is_some() && at(&h, a).is_none() && h.seats.iter().find(|s| s.target == a).unwrap().gone.is_some());
        assert!(enter(&mut h, &[(a, true)], &first).is_empty(), "only the window to sign in was closed");
        h.seats.iter_mut().for_each(|s| s.gone = s.gone.map(|t| t.checked_sub(NEXT * 2).unwrap()));
        h.seats.iter_mut().find(|s| s.target == a).unwrap().gone = Instant::now().checked_sub(NEXT * 2);
        assert_eq!(enter(&mut h, &[(a, true)], &first), [a], "closed by the user");
        h.fill(&[win(-8, 2, a, "a"), now[2].clone()], |_| true);
        assert_eq!((at(&h, a), at(&h, c)), (Some(-8), None));
        // none came for quite a while: started again, and only once
        h.fill(&[], |_| true);
        h.seats.iter_mut().filter(|s| s.target == b).for_each(|s| (s.at, s.gone, s.ran) = (None, None, s.ran.checked_sub(SLOW * 2).unwrap()));
        assert_eq!(enter(&mut h, &[(b, false)], &first), [b]);
        assert!(enter(&mut h, &[(b, false)], &first).is_empty());
        // closed a moment ago stays known from one start to the next, however long it has been running
        let ago = |s: u64| Instant::now().checked_sub(Duration::from_secs(s));
        let set = |h: &mut Hall, gone, ran: Option<Instant>| h.seats.iter_mut().filter(|s| s.target == b).for_each(|s| (s.at, s.gone, s.ran) = (None, gone, ran.unwrap()));
        set(&mut h, ago(1), ago(20));
        assert!(enter(&mut h, &[(b, false)], &first).is_empty() && enter(&mut h, &[(b, false)], &first).is_empty());
        set(&mut h, ago(2), ago(10));
        assert!(enter(&mut h, &[(b, false)], &first).is_empty());
        set(&mut h, ago(5), ago(10));
        assert_eq!(enter(&mut h, &[(b, false)], &first), [b]);
        // (started again: what was closed before that counts no more)
        assert!(enter(&mut h, &[(b, false)], &first).is_empty());
        // a window that is really there, one of this test: it is not started again after the one to
        // sign in was closed, and a film in it stays as it is
        unsafe {
            let own = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, windows::core::w!("STATIC"), windows::core::w!("x"), WS_POPUP | WS_VISIBLE, -4000, -4000, 10, 10, None, None, None, None).unwrap();
            let seat = h.seats.iter_mut().find(|s| s.target == b).unwrap();
            seat.gone = Instant::now().checked_sub(NEXT * 2);
            let pid = opened::owner(own);
            seat.at = Some(Sits { h: own.0 as isize, pid, since: Instant::now(), n: 3, stands: false });
            let j = jobs(&[(b, true)]);
            let k = known(&j);
            assert!(h.enter(j, k, &first, |_| true).is_empty());
            assert!(h.seats.iter().find(|s| s.target == b).unwrap().at.unwrap().stands);
            let _ = DestroyWindow(own);
        }
        // the window came before the second start, and is none that counts as open: it is not one of before
        let mut h2 = Hall::default();
        assert_eq!(enter(&mut h2, &[(a, true)], &first), [a]);
        let game = win(-10, 5, r"C:\P\A\spiel.exe", "Spiel");
        assert!(enter(&mut h2, &[(a, true)], &[game.clone(), first[0].clone()]).is_empty());
        h2.fill(&[game.clone()], |_| true);
        assert_eq!(at(&h2, a), Some(-10));
        // and one of a program that ran before is none of ours
        let mut h2 = Hall::default();
        enter(&mut h2, &[(a, true)], &[win(-11, 5, r"C:\P\A\spiel.exe", "alt")]);
        h2.fill(&[game.clone()], |_| true);
        assert_eq!(at(&h2, a), None);
        // a window that was given is not given again
        let mut h2 = Hall::default();
        let same = || Who { exe: a.to_lowercase(), ..Default::default() };
        h2.enter(jobs(&[("x", true), ("y", true)]), vec![same(), same()], &[], |_| false);
        for _ in 0..2 {
            h2.fill(&[win(-12, 6, a, "a")], |_| true);
            assert_eq!((at(&h2, "x"), at(&h2, "y")), (Some(-12), None));
        }
        // over at last
        h.seats.iter_mut().for_each(|s| s.begin = Instant::now().checked_sub(PATIENCE).unwrap());
        assert!(h.look().is_none() && h.seats.is_empty());
        // a folder without a place keeps its window from the Explorer that has one
        let mut h = Hall::default();
        let dir = Who { folder: true, title: "projekte".into(), ..Default::default() };
        let ex = Who { exe: r"c:\windows\explorer.exe".into(), ..Default::default() };
        h.enter(jobs(&[("known:explorer", true), (r"D:\Projekte", false)]), vec![ex, dir], &[], |_| false);
        h.fill(&[win(-9, 1, r"C:\Windows\explorer.exe", "Projekte – Explorer")], |_| true);
        assert_eq!((at(&h, "known:explorer"), at(&h, r"D:\Projekte")), (None, Some(-9)));
    }
    #[test]
    fn places_forgotten_are_forgotten_in_folders_too() {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Default::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.cfg.pin("C:\\a.exe");
        a.cfg.pins[0].items[0].room = Some(zones()[1].1.clone());
        assert!(a.cfg.wrap(crate::cfg::at(0, 0), "x") && !a.is_scene(0));
        a.scene_forget(0);
        assert!(a.cfg.pins[0].items[0].items[0].room.is_none());
    }
    /// Opens two small programs of Windows for real: only by hand, `-- --ignored live_scene`.
    #[test]
    #[ignore]
    fn live_scene() {
        let job = |t: &str, z: usize| Job { target: t.into(), room: Some(zones()[z].1.clone()), ..Default::default() };
        let (v, old) = (screens(), opened::list());
        let jobs = || vec![job(r"C:\Windows\System32\msinfo32.exe", 2), job(r"C:\Windows\System32\charmap.exe", 3)];
        let new = || opened::list().into_iter().filter(|w| !old.iter().any(|o| o.h == w.h)).collect::<Vec<_>>();
        let show = |n: &str| new().iter().for_each(|w| println!("{n}: {} {:?} {:?}", w.title, room_of(HWND(w.h as *mut _), &v), seen(HWND(w.h as *mut _)).map(|s| s.1)));
        println!("{v:?}");
        start(jobs());
        std::thread::sleep(Duration::from_secs(6));
        show("started");
        let n = new();
        // the second time nothing is started, and what was moved goes back
        for w in &n {
            put(HWND(w.h as *mut _), &zones()[6].1, &v);
        }
        std::thread::sleep(Duration::from_millis(500));
        show("moved");
        start(jobs());
        std::thread::sleep(Duration::from_secs(4));
        show("again");
        let m = new();
        for w in &m {
            unsafe {
                let _ = PostMessageW(Some(HWND(w.h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        assert!(n.len() == 2 && m.len() == 2);
    }
    /// A window to sign in that stays longer than it takes to settle, then the real one; once closed,
    /// once only hidden. By hand: `-- --ignored live_sign_in`.
    #[test]
    #[ignore]
    fn live_sign_in() {
        use windows::Win32::System::Com::*;
        use windows::core::Interface;
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        let dir = std::env::temp_dir().join(format!("gimbo-start-anmelden-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for end in ["Close", "Hide"] {
            let script = dir.join("a.ps1");
            std::fs::write(&script, format!("Add-Type -AssemblyName System.Windows.Forms\n$a = New-Object Windows.Forms.Form; $a.Text = 'Anmelden'; $a.Show()\n$t = Get-Date; while (((Get-Date) - $t).TotalSeconds -lt 5) {{ [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 }}\n$a.{end}()\n$b = New-Object Windows.Forms.Form; $b.Text = 'Gimbo Haupt'; $b.Show()\n$t = Get-Date; while (((Get-Date) - $t).TotalSeconds -lt 5) {{ [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 }}\n")).unwrap();
            let link = dir.join("a.lnk");
            unsafe {
                let l: windows::Win32::UI::Shell::IShellLinkW = CoCreateInstance(&windows::Win32::UI::Shell::ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                l.SetPath(PCWSTR(util::wide(&util::expand(r"%windir%\System32\WindowsPowerShell\v1.0\powershell.exe")).as_ptr())).unwrap();
                l.SetArguments(PCWSTR(util::wide(&format!("-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"", script.display())).as_ptr())).unwrap();
                l.cast::<IPersistFile>().unwrap().Save(PCWSTR(util::wide(&link.to_string_lossy()).as_ptr()), true).unwrap();
            }
            let (v, z) = (screens(), zones()[6].1.clone());
            let group = || vec![Job { target: link.to_string_lossy().into_owned(), room: Some(z.clone()), ..Default::default() }];
            start(group());
            let (mut first, mut last) = (None, None);
            for i in 0..70 {
                // impatient: the same group once more, and another one, while it still asks to sign in
                if i == 15 {
                    start(group());
                    start(Vec::new());
                }
                assert!(opened::list().iter().filter(|w| w.title == "Anmelden").count() < 2, "started twice");
                std::thread::sleep(Duration::from_millis(200));
                for w in opened::list() {
                    let r = room_of(HWND(w.h as *mut _), &v);
                    match w.title.as_str() {
                        "Anmelden" => first = r,
                        "Gimbo Haupt" => last = r,
                        _ => {}
                    }
                }
            }
            println!("{end}: {first:?} {last:?}");
            let near = |r: &Option<Room>| r.as_ref().is_some_and(|r| (r.x - z.x).abs() < 30 && (r.y - z.y).abs() < 30);
            assert!(near(&first) && near(&last), "{end}");
            // (closed for good by now, so the next round starts it again)
            std::thread::sleep(NEXT);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_real_window_goes_to_its_place() {
        unsafe extern "system" fn p(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let v = screens();
        let Some(s) = v.first().cloned() else { return };
        assert!(s.main && !s.id.is_empty() && v.iter().filter(|s| s.main).count() == 1);
        unsafe {
            crate::ui::register(windows::core::w!("GimboStartSceneTest"), Some(p), false);
            // (never shown: where it is counts all the same)
            let h = CreateWindowExW(WS_EX_TOOLWINDOW, windows::core::w!("GimboStartSceneTest"), windows::core::w!("x"), WS_OVERLAPPEDWINDOW, 50, 60, 500, 400, None, None, None, None).unwrap();
            assert!(proper(h) && opened::owner(h) == std::process::id());
            let turn = || {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            };
            for z in [1usize, 6, 10] {
                let r = zones()[z].1.clone();
                let mut n = 0;
                while !put(h, &r, &v) && n < 5 {
                    turn();
                    n += 1;
                }
                assert!((1..5).contains(&n), "{z}: {n}");
                let got = room_of(h, &v).unwrap();
                let (a, b) = (got.on(&s.work), r.on(&s.work));
                assert!((a.left - b.left).abs() <= 4 && (a.right - b.right).abs() <= 4 && (a.bottom - b.bottom).abs() <= 4, "{z}: {a:?} {b:?}");
            }
            // folded up it does not tell where it stood, unless it filled the screen; then it does so again
            // (see-through, so nobody sees it)
            SetWindowLongPtrW(h, GWL_EXSTYLE, (WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE).0 as isize);
            SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).unwrap();
            let fold = |full: bool| {
                let p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, flags: if full { WPF_RESTORETOMAXIMIZED } else { WINDOWPLACEMENT_FLAGS(0) }, showCmd: SW_SHOWMINNOACTIVE.0 as u32, rcNormalPosition: RECT { left: 80, top: 90, right: 600, bottom: 500 }, ..Default::default() };
                SetWindowPlacement(h, &p).unwrap();
                turn();
            };
            fold(false);
            assert!(room_of(h, &v).is_none());
            fold(true);
            assert!(room_of(h, &v).is_some_and(|r| r.full));
            let full = zones()[0].1.clone();
            let mut n = 0;
            while !put(h, &full, &v) && n < 6 {
                turn();
                n += 1;
            }
            let r = seen(h).unwrap().1;
            assert!(n < 6 && IsZoomed(h).as_bool() && r.right - r.left >= s.work.right - s.work.left - 4, "{n} {r:?} {:?}", s.work);
            let _ = DestroyWindow(h);
            assert_eq!(opened::owner(h), 0);
        }
    }
}
