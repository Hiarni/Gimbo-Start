//! The small things above the list and in the layout "Hub": clock, load of the PC, drives,
//! calendar, countdown, note. Measuring runs on a thread of its own and only while the menu is open.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::{PCWSTR, w};

use crate::app::App;
use crate::cfg::Widget;
use crate::gfx::{Al, Rect, f, hex, rc};
use crate::menu::{Cell, Kind, WIDGETS, What};
use crate::player::{Battery, Key, Song};
use crate::ui::Theme;
use crate::util::{self, tr};

// ---------------------------------------------------------------- measuring

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Drive {
    /// "C:\"
    pub root: String,
    pub free: u64,
    pub total: u64,
}
#[derive(Clone, Default, Debug)]
pub struct Stats {
    /// percent; None = not known (yet)
    pub cpu: Option<f32>,
    pub ram: Option<f32>,
    pub gpu: Option<f32>,
    pub drives: Vec<Drive>,
    /// they were asked once: what is missing now cannot be read
    pub drives_read: bool,
}

type Stop = Arc<(Mutex<bool>, Condvar)>;

#[derive(Default)]
pub struct Meter {
    pub data: Arc<Mutex<Stats>>,
    stop: Option<Stop>,
}

const MAX_DRIVES: usize = 4;

/// The built-in drives. Asks only for their kind, which wakes no disk.
pub fn roots() -> Vec<String> {
    let m = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| m >> i & 1 == 1)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|r| unsafe { GetDriveTypeW(PCWSTR(util::wide(r).as_ptr())) } == 3)
        .take(MAX_DRIVES)
        .collect()
}
fn space(root: &str) -> Option<Drive> {
    let (mut free, mut total) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(PCWSTR(util::wide(root).as_ptr()), Some(&mut free), Some(&mut total), None) }.ok()?;
    (total > 0).then(|| Drive { root: root.into(), free, total })
}

/// Idle and whole time of the processors so far.
fn times() -> Option<(u64, u64)> {
    let mut t = [FILETIME::default(); 3];
    let [a, b, c] = &mut t;
    unsafe { GetSystemTimes(Some(a), Some(b), Some(c)) }.ok()?;
    let v = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    // the kernel's time holds the idle time
    Some((v(&t[0]), v(&t[1]) + v(&t[2])))
}
fn busy(a: (u64, u64), b: (u64, u64)) -> Option<f32> {
    let all = b.1.checked_sub(a.1).filter(|v| *v > 0)?;
    let idle = b.0.saturating_sub(a.0);
    Some((100.0 - idle as f32 * 100.0 / all as f32).clamp(0.0, 100.0))
}
fn memory() -> Option<f32> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some(m.dwMemoryLoad as f32)
}

/// The graphics card's 3D load, from the counters the Task Manager reads as well.
struct Gpu {
    q: PDH_HQUERY,
    c: PDH_HCOUNTER,
}
impl Gpu {
    fn new() -> Option<Gpu> {
        unsafe {
            let mut g = Gpu { q: PDH_HQUERY::default(), c: PDH_HCOUNTER::default() };
            if PdhOpenQueryW(None, 0, &mut g.q) != 0 {
                g.q = PDH_HQUERY::default();
                return None;
            }
            if PdhAddEnglishCounterW(g.q, w!(r"\GPU Engine(*engtype_3D)\Utilization Percentage"), 0, &mut g.c) != 0 || PdhCollectQueryData(g.q) != 0 {
                return None;
            }
            Some(g)
        }
    }
    fn load(&self) -> Option<f32> {
        unsafe {
            if PdhCollectQueryData(self.q) != 0 {
                return None;
            }
            let (mut size, mut n) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(self.c, PDH_FMT_DOUBLE, &mut size, &mut n, None);
            if size == 0 || size > 4_000_000 {
                return None;
            }
            // u64: the entries want to be aligned to eight bytes
            let mut b = vec![0u64; size as usize / 8 + 1];
            let p = b.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(self.c, PDH_FMT_DOUBLE, &mut size, &mut n, Some(p)) != 0 || n as usize * size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() > b.len() * 8 {
                return None;
            }
            let v = std::slice::from_raw_parts(p, n as usize);
            let sum: f64 = v.iter().filter(|i| i.FmtValue.CStatus <= 1).map(|i| i.FmtValue.Anonymous.doubleValue).filter(|v| v.is_finite()).sum();
            Some((sum as f32).clamp(0.0, 100.0))
        }
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        if !self.q.is_invalid() {
            unsafe {
                PdhCloseQuery(self.q);
            }
        }
    }
}

impl Meter {
    /// `once`: only for the preview in the settings.
    pub fn start(&mut self, system: bool, drives: bool, h: isize, msg: u32, once: bool) {
        self.stop();
        if !system && !drives {
            return;
        }
        let stop: Stop = Default::default();
        self.stop = Some(stop.clone());
        let data = self.data.clone();
        util::spawn_com("meter", move || {
            // true: the menu closed meanwhile
            let wait = |ms: u64| {
                let g = stop.0.lock().unwrap();
                *stop.1.wait_timeout_while(g, Duration::from_millis(ms), |s| !*s).unwrap().0
            };
            if drives {
                let v: Vec<Drive> = roots().iter().filter_map(|r| space(r)).collect();
                {
                    let mut g = data.lock().unwrap();
                    (g.drives, g.drives_read) = (v, true);
                }
                crate::app::post(h, msg, 0);
            }
            if !system {
                return;
            }
            let mut last = times();
            let (mut gpu, mut pause) = (None, 250);
            for i in 0u32.. {
                if wait(pause) {
                    return;
                }
                if i == 0 {
                    gpu = Gpu::new();
                }
                pause = if i == 0 { 500 } else { 2000 };
                let now = times();
                let (c, m) = (last.zip(now).and_then(|(a, b)| busy(a, b)), memory());
                last = now;
                let g = if i == 0 { None } else { gpu.as_ref().and_then(Gpu::load) };
                {
                    let mut d = data.lock().unwrap();
                    (d.cpu, d.ram) = (c, m);
                    if i > 0 {
                        d.gpu = g;
                    }
                }
                crate::app::post(h, msg, 0);
                if once && i > 0 {
                    return;
                }
            }
        });
    }
    pub fn stop(&mut self) {
        if let Some(s) = self.stop.take() {
            *s.0.lock().unwrap() = true;
            s.1.notify_all();
        }
    }
}
impl Drop for Meter {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------------------------------------------- dates

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Date {
    pub y: i32,
    pub m: u32,
    pub d: u32,
}
/// Days since 1970-01-01 in the Gregorian calendar.
pub fn days(t: Date) -> i64 {
    let y = t.y as i64 - (t.m <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((t.m as i64 + 9) % 12) + 2) / 5 + t.d as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
/// 0 = Monday
pub fn weekday(t: Date) -> u32 {
    (days(t) + 3).rem_euclid(7) as u32
}
fn month_days(y: i32, m: u32) -> u32 {
    let next = if m == 12 { Date { y: y + 1, m: 1, d: 1 } } else { Date { y, m: m + 1, d: 1 } };
    (days(next) - days(Date { y, m, d: 1 })) as u32
}
fn shifted(t: Date, months: i32) -> (i32, u32) {
    let n = t.y * 12 + t.m as i32 - 1 + months;
    (n.div_euclid(12), n.rem_euclid(12) as u32 + 1)
}

/// "24.12. Name", "24.12.2027 Name", "2027-12-24 Name" or "12/24 Name": days to go and the name.
/// Without a year the next such day counts.
pub fn countdown(s: &str, today: Date) -> Option<(i64, String)> {
    // "24. 12. Name"
    let s = &match s.trim().split_once(". ") {
        Some((d, r)) if d.len() < 3 && d.bytes().all(|b| b.is_ascii_digit()) && r.trim_start().starts_with(|c: char| c.is_ascii_digit()) => format!("{d}.{}", r.trim_start()),
        _ => s.trim().to_string(),
    };
    let n = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '/'))).unwrap_or(s.len());
    let (date, name) = s.split_at(n);
    let sep = ['.', '-', '/'].into_iter().find(|c| date.contains(*c))?;
    let v: Vec<u32> = date.split(sep).filter(|p| !p.is_empty()).map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let (y, m, d) = match (sep, v.as_slice()) {
        ('.', [d, m]) => (None, *m, *d),
        ('.', [d, m, y]) => (Some(*y), *m, *d),
        ('-', [y, m, d]) => (Some(*y), *m, *d),
        ('/', [m, d]) => (None, *m, *d),
        ('/', [m, d, y]) => (Some(*y), *m, *d),
        _ => return None,
    };
    let y = y.map(|y| if y < 100 { y + 2000 } else { y });
    if !(1..=12).contains(&m) || d == 0 || y.is_some_and(|y| !(1900..=9999).contains(&y)) {
        return None;
    }
    let left = |y: i32| (d <= month_days(y, m)).then(|| days(Date { y, m, d }) - days(today));
    let n = match y {
        Some(y) => left(y as i32)?,
        // up to eight years: the 29th of February
        None => (0..=8).filter_map(|i| left(today.y + i)).find(|n| *n >= 0)?,
    };
    Some((n, name.trim().to_string()))
}
fn in_days(n: i64) -> String {
    match n {
        0 => tr("heute", "today").into(),
        1 => tr("morgen", "tomorrow").into(),
        -1 => tr("gestern", "yesterday").into(),
        n if n > 0 => format!("{} {n} {}", tr("noch", "in"), tr("Tage", "days")),
        n => format!("{}{} {}", tr("vor ", ""), -n, tr("Tagen", "days ago")),
    }
}

const MONTHS: [(&str, &str); 12] = [("Januar", "January"), ("Februar", "February"), ("März", "March"), ("April", "April"), ("Mai", "May"), ("Juni", "June"), ("Juli", "July"), ("August", "August"), ("September", "September"), ("Oktober", "October"), ("November", "November"), ("Dezember", "December")];
const DAYS: [(&str, &str, &str, &str); 7] = [("Montag", "Monday", "Mo", "Mon"), ("Dienstag", "Tuesday", "Di", "Tue"), ("Mittwoch", "Wednesday", "Mi", "Wed"), ("Donnerstag", "Thursday", "Do", "Thu"), ("Freitag", "Friday", "Fr", "Fri"), ("Samstag", "Saturday", "Sa", "Sat"), ("Sonntag", "Sunday", "So", "Sun")];

pub struct Now {
    pub date: Date,
    pub hour: u32,
    /// as Windows writes it
    pub time: String,
}
pub fn now() -> Now {
    unsafe {
        let t = GetLocalTime();
        let time = time_text(t.wHour as u32, t.wMinute as u32);
        Now { date: Date { y: t.wYear as i32, m: (t.wMonth as u32).clamp(1, 12), d: t.wDay as u32 }, hour: t.wHour as u32, time }
    }
}
/// A time as Windows writes it.
pub fn time_text(h: u32, m: u32) -> String {
    let t = SYSTEMTIME { wYear: 2026, wMonth: 1, wDay: 1, wHour: h as u16, wMinute: m as u16, ..Default::default() };
    let mut b = [0u16; 40];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&t), PCWSTR::null(), Some(&mut b)) };
    if n > 1 { util::from_wide(&b) } else { format!("{h:02}:{m:02}") }
}
/// The day the week begins with: 0 = Monday.
fn first_day() -> u32 {
    let mut b = [0u16; 4];
    unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b)) };
    util::from_wide(&b).trim().parse().unwrap_or(0) % 7
}
pub fn long_date(t: Date, short: bool) -> String {
    let (d, m) = (DAYS[weekday(t) as usize], MONTHS[t.m as usize - 1]);
    if util::german() { format!("{}, {}. {}", if short { d.2 } else { d.0 }, t.d, m.0) } else { format!("{}, {} {}", if short { d.3 } else { d.1 }, m.1, t.d) }
}
pub fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=10 => tr("Guten Morgen", "Good morning"),
        11..=16 => tr("Guten Tag", "Good afternoon"),
        _ => tr("Guten Abend", "Good evening"),
    }
}

// ---------------------------------------------------------------- where they stand

const GAP: f32 = 8.0;
fn height(k: Widget, drives: usize) -> f32 {
    match k {
        Widget::Clock => 62.0,
        Widget::System => 70.0,
        Widget::Drives => 14.0 + drives.max(1) as f32 * 24.0,
        Widget::Calendar => 178.0,
        Widget::Countdown | Widget::Battery => 38.0,
        Widget::Music => 60.0,
        Widget::Note => 40.0,
    }
}
/// Places the widgets in a width: one below the other, or in two columns where there is room.
pub fn arrange(list: &[Widget], w: f32, drives: usize) -> (Vec<(Widget, Rect)>, f32) {
    let has = |k| list.contains(&k);
    let mut out = Vec::new();
    if w < 440.0 {
        let mut y = 0.0;
        // side by side only where the time stays readable
        let pair = has(Widget::Clock) && has(Widget::System) && w >= 240.0;
        if pair {
            let right = 140.0;
            out.push((Widget::Clock, rc(0.0, 0.0, w - right, 66.0)));
            out.push((Widget::System, rc(w - right, 0.0, right, 66.0)));
            y = 66.0 + GAP;
        }
        for k in list.iter().filter(|k| !pair || !matches!(k, Widget::Clock | Widget::System)) {
            let h = height(*k, drives);
            out.push((*k, rc(0.0, y, w, h)));
            y += h + GAP;
        }
        return (out, y);
    }
    let half = (w - GAP) / 2.0;
    let mut cols: [Vec<(Widget, f32)>; 2] = Default::default();
    let sum = |v: &Vec<(Widget, f32)>| v.iter().map(|x| x.1 + GAP).sum::<f32>();
    if has(Widget::Calendar) {
        cols[1].push((Widget::Calendar, height(Widget::Calendar, 0)));
    }
    for k in list.iter().filter(|k| !matches!(k, Widget::Calendar | Widget::Note)) {
        let c = if has(Widget::Calendar) || sum(&cols[0]) <= sum(&cols[1]) { 0 } else { 1 };
        cols[c].push((*k, height(*k, drives)));
    }
    let h = sum(&cols[0]).max(sum(&cols[1]));
    let one = cols[0].is_empty() || cols[1].is_empty();
    for (i, v) in cols.iter().enumerate() {
        let (rest, n) = (h - sum(v), v.len());
        let mut y = 0.0;
        for (j, (k, kh)) in v.iter().enumerate() {
            // both columns end on the same line
            let kh = kh + if j + 1 == n { rest } else { 0.0 };
            out.push((*k, rc(if one { 0.0 } else { i as f32 * (half + GAP) }, y, if one { w } else { half }, kh)));
            y += kh + GAP;
        }
    }
    let mut y = h;
    if has(Widget::Note) {
        out.push((Widget::Note, rc(0.0, y, w, height(Widget::Note, 0))));
        y += height(Widget::Note, 0) + GAP;
    }
    (out, y)
}

impl App {
    pub fn clock(&self) -> Now {
        if self.demo { Now { date: Date { y: 2027, m: 3, d: 16 }, hour: 10, time: "10:24".into() } } else { now() }
    }

    pub fn song(&self) -> Option<Song> {
        if self.demo { Some(Song { title: tr("Abendlicht", "Evening light").into(), artist: "Demo-Band".into(), playing: true, back: true, next: true }) } else { self.player.song() }
    }
    pub fn battery(&self) -> Option<Battery> {
        if self.demo { Some(Battery { percent: 73, mains: false, charging: false, left: Some(15000) }) } else { crate::player::battery() }
    }

    /// The displays in words, for a screen reader.
    pub fn widget_text(&self, w: Widget) -> (String, String) {
        let p = |n: &str, v: Option<f32>| v.map(|v| format!("{n} {v:.0} %"));
        match w {
            Widget::Clock => {
                let n = self.clock();
                (n.time, long_date(n.date, false))
            }
            Widget::System => {
                let s = self.meter.data.lock().unwrap();
                (tr("Auslastung", "Load").into(), [p("CPU", s.cpu), p("RAM", s.ram), p(tr("Grafikkarte", "Graphics card"), s.gpu)].into_iter().flatten().collect::<Vec<_>>().join(", "))
            }
            Widget::Battery => (tr("Akku", "Battery").into(), self.battery().map(|b| battery_text(&b)).unwrap_or_default()),
            Widget::Music => (tr("Musik", "Music").into(), self.song().map(|s| format!("{} {}", s.title, s.artist)).unwrap_or_default()),
            // the drives are read one by one
            Widget::Drives => Default::default(),
            Widget::Calendar => {
                let (y, m) = shifted(self.clock().date, self.menu.month);
                (tr("Kalender", "Calendar").into(), format!("{} {y}", tr(MONTHS[m as usize - 1].0, MONTHS[m as usize - 1].1)))
            }
            Widget::Countdown => ("Countdown".into(), countdown(&self.cfg.countdown, self.clock().date).map(|(n, s)| format!("{s} {}", in_days(n))).unwrap_or_default()),
            Widget::Note => (tr("Notiz", "Note").into(), self.cfg.note.clone()),
        }
    }
    pub fn drive_text(&self, root: &str) -> String {
        self.meter.data.lock().unwrap().drives.iter().find(|d| d.root == root).map(|d| format!("{} {}", size(d.free), tr("frei", "free"))).unwrap_or_default()
    }

    /// Cells for the widgets, from (x, y) on.
    pub fn put_widgets(&mut self, v: Vec<(Widget, Rect)>, x: f32, y: f32) {
        let cell = |r: Rect, kind: Kind, what: What| Cell { r, pane: WIDGETS, kind, what, ..Default::default() };
        for (k, r) in v {
            let r = rc(r.x + x, r.y + y, r.w, r.h);
            self.menu.cells.push(cell(r, Kind::Card, What::Widget(k)));
            match k {
                Widget::Calendar => {
                    self.menu.cells.push(cell(rc(r.right() - 64.0, r.y + 6.0, 28.0, 24.0), Kind::Sign, What::Month(-1)));
                    self.menu.cells.push(cell(rc(r.right() - 34.0, r.y + 6.0, 28.0, 24.0), Kind::Sign, What::Month(1)));
                }
                Widget::Music => {
                    let Some(s) = self.song() else { continue };
                    for (i, (k, on)) in [(Key::Back, s.back), (Key::Toggle, true), (Key::Next, s.next)].into_iter().enumerate() {
                        if on {
                            self.menu.cells.push(cell(rc(r.right() - 106.0 + i as f32 * 33.0, r.y + r.h / 2.0 - 17.0, 33.0, 34.0), Kind::Sign, What::Music(k)));
                        }
                    }
                }
                Widget::Drives => {
                    let roots = if self.demo { vec!["C:\\".into(), "D:\\".into()] } else { self.menu.roots.clone() };
                    for (i, d) in roots.into_iter().enumerate() {
                        self.menu.cells.push(cell(rc(r.x + 4.0, r.y + 7.0 + i as f32 * 24.0, r.w - 8.0, 24.0), Kind::Drive, What::Place(d)));
                    }
                }
                _ => {}
            }
        }
    }

    pub fn draw_widget(&mut self, k: Widget, r: Rect, on: bool, t: &Theme) {
        let rad = if self.cfg.corner == crate::cfg::Corner::Square { 0.0 } else { 8.0 };
        let plain = matches!(k, Widget::Clock) || (k == Widget::System && r.w < 150.0);
        if !plain {
            self.gfx.round(r, rad, t.text.a(if on { 0.12 } else { 0.06 }));
        } else if on {
            self.gfx.round(r, rad, t.hover);
        }
        match k {
            Widget::Clock => {
                let n = self.clock();
                let big = if r.w < 150.0 { 30.0 } else { 34.0 };
                let size = if self.gfx.width(&n.time, f(big).semi()) > r.w - 12.0 { 22.0 } else { big };
                self.gfx.text(&n.time, rc(r.x + 8.0, r.y + 2.0, r.w - 8.0, 38.0), f(size).semi(), t.text, Al::L);
                let long = long_date(n.date, false);
                let s = if self.gfx.width(&long, f(12.0)) > r.w - 12.0 { long_date(n.date, true) } else { long };
                self.gfx.text(&s, rc(r.x + 9.0, r.y + 40.0, r.w - 10.0, 18.0), f(12.0), t.text2, Al::L);
            }
            Widget::System => {
                let s = if self.demo { Stats { cpu: Some(23.0), ram: Some(61.0), gpu: Some(38.0), ..Default::default() } } else { self.meter.data.lock().unwrap().clone() };
                let mut v = vec![("CPU", s.cpu, 0x4FB6E8), ("RAM", s.ram, 0xF3A552)];
                if s.gpu.is_some() {
                    v.push(("GPU", s.gpu, 0x5FCE9A));
                }
                // the place for a third ring stays free, so nothing jumps when its value comes
                let step = (r.w / 3.0).min(74.0);
                let x0 = r.x + (r.w - step * 3.0) / 2.0;
                for (i, (n, p, c)) in v.into_iter().enumerate() {
                    let (cx, cy) = (x0 + step * (i as f32 + 0.5), r.y + (r.h - 66.0) / 2.0 + 24.0);
                    let c = if t.dark { hex(c) } else { hex(c).mix(hex(0), 0.18) };
                    self.gfx.circle(cx, cy, 18.0, t.text.a(0.15), 4.0);
                    if let Some(p) = p {
                        self.gfx.arc(cx, cy, 18.0, p / 100.0, c, 4.0);
                    }
                    let s = p.map_or("–".into(), |p| format!("{:.0}", p));
                    self.gfx.text(&s, rc(cx - 18.0, cy - 10.0, 36.0, 20.0), f(11.5).semi(), t.text, Al::C);
                    self.gfx.text(n, rc(cx - 24.0, cy + 21.0, 48.0, 16.0), f(10.5), t.text2, Al::C);
                }
            }
            Widget::Drives => {}
            Widget::Music => {
                let Some(s) = self.song() else { return };
                let b = rc(r.x + 8.0, r.y + r.h / 2.0 - 22.0, 44.0, 44.0);
                self.gfx.round(b, rad.min(6.0), t.accent);
                self.gfx.glyph('\u{E8D6}', b, 20.0, t.on_accent);
                let (x, w) = (b.right() + 10.0, r.w - 62.0 - 110.0);
                let m = r.y + r.h / 2.0;
                if s.artist.is_empty() || s.title.is_empty() {
                    let one = if s.title.is_empty() { s.artist } else { s.title };
                    self.gfx.text(&one, rc(x, m - 10.0, w, 20.0), f(13.0), t.text, Al::L);
                } else {
                    self.gfx.text(&s.title, rc(x, m - 19.0, w, 20.0), f(13.0), t.text, Al::L);
                    self.gfx.text(&s.artist, rc(x, m + 1.0, w, 17.0), f(11.5), t.text2, Al::L);
                }
            }
            Widget::Battery => {
                let Some(b) = self.battery() else { return };
                self.gfx.glyph(if b.mains { '\u{E83E}' } else { '\u{E83F}' }, rc(r.x + 8.0, r.y, 24.0, r.h), 16.0, t.text2);
                let name = tr("Akku", "Battery");
                self.gfx.text(name, rc(r.x + 40.0, r.y, 60.0, r.h), f(12.5), t.text, Al::L);
                let s = battery_text(&b);
                let sw = self.gfx.width(&s, f(12.0)).ceil() + 4.0;
                self.gfx.text(&s, rc(r.right() - 10.0 - sw, r.y, sw, r.h), f(12.0), t.text2, Al::R);
                let x = r.x + 40.0 + self.gfx.width(name, f(12.5)).ceil() + 12.0;
                let bar = rc(x, r.y + r.h / 2.0 - 2.5, r.right() - 10.0 - sw - 10.0 - x, 5.0);
                if bar.w > 12.0 {
                    self.gfx.round(bar, 2.5, t.text.a(0.16));
                    let c = if b.percent <= 15 && !b.mains { t.danger } else { t.link };
                    self.gfx.round(rc(bar.x, bar.y, (bar.w * b.percent as f32 / 100.0).max(5.0), bar.h), 2.5, c);
                }
            }
            Widget::Calendar => self.draw_calendar(r, t),
            Widget::Countdown => {
                let s = self.cfg.countdown.clone();
                let (a, b) = match countdown(&s, self.clock().date) {
                    Some((n, name)) => (if name.is_empty() { tr("Countdown", "Countdown").to_string() } else { name }, in_days(n)),
                    None if s.trim().is_empty() => (tr("Countdown: Datum und Name", "Countdown: date and name").into(), String::new()),
                    None => (format!("{s}  ({})", tr("z. B. 24.12. Ferien", "e.g. 12/24 Holidays")), String::new()),
                };
                self.edit_line(k, '\u{E787}', &a, &b, r, t);
            }
            Widget::Note => {
                let s = self.cfg.note.clone();
                let s = if s.is_empty() { tr("Notiz: anklicken und schreiben", "Note: click and write").to_string() } else { s };
                self.edit_line(k, '\u{E70B}', &s, "", r, t);
            }
        }
    }
    fn edit_line(&mut self, k: Widget, g: char, a: &str, b: &str, r: Rect, t: &Theme) {
        self.gfx.glyph(g, rc(r.x + 8.0, r.y, 24.0, r.h), 14.0, t.text2);
        let bw = if b.is_empty() { 0.0 } else { self.gfx.width(b, f(12.5).semi()) + 8.0 };
        let tr_ = rc(r.x + 40.0, r.y, r.w - 50.0 - bw, r.h);
        if self.menu.rename.as_ref().is_some_and(|x| x.0 == What::Widget(k)) {
            return self.draw_rename(rc(r.x + 42.0, r.y + (r.h - 24.0) / 2.0, r.w - 54.0, 24.0), f(12.5), t);
        }
        // a longer note takes two lines
        if b.is_empty() && self.gfx.width(a, f(12.5)) > tr_.w {
            self.gfx.text(a, rc(tr_.x, r.y + (r.h - 30.0) / 2.0, tr_.w, 32.0), f(11.5).wrap(), t.text, Al::L);
        } else {
            self.gfx.text(a, tr_, f(12.5), t.text, Al::L);
            self.gfx.text(b, rc(r.right() - 10.0 - bw, r.y, bw, r.h), f(12.5).semi(), t.link, Al::R);
        }
    }

    fn draw_calendar(&mut self, r: Rect, t: &Theme) {
        let today = self.clock().date;
        let (y, m) = shifted(today, self.menu.month);
        let title = format!("{} {y}", tr(MONTHS[m as usize - 1].0, MONTHS[m as usize - 1].1));
        self.gfx.text(&title, rc(r.x + 12.0, r.y + 6.0, r.w - 80.0, 24.0), f(12.5).semi(), t.text, Al::L);
        let first = if self.demo { 0 } else { first_day() };
        let cw = (r.w - 16.0) / 7.0;
        for i in 0..7u32 {
            let d = DAYS[((first + i) % 7) as usize];
            self.gfx.text(tr(d.2, &d.3[..2]), rc(r.x + 8.0 + i as f32 * cw, r.y + 32.0, cw, 18.0), f(10.5), t.text2, Al::C);
        }
        let lead = (weekday(Date { y, m, d: 1 }) + 7 - first) % 7;
        for d in 1..=month_days(y, m) {
            let k = lead + d - 1;
            let b = rc(r.x + 8.0 + (k % 7) as f32 * cw, r.y + 51.0 + (k / 7) as f32 * 20.0, cw, 20.0);
            let now = (y, m, d) == (today.y, today.m, today.d);
            if now {
                self.gfx.dot(b.x + cw / 2.0, b.y + 10.0, 10.0, t.accent);
            }
            let end = (first + k) % 7 >= 5;
            self.gfx.text(&d.to_string(), b, if now { f(11.5).semi() } else { f(11.5) }, if now { t.on_accent } else if end { t.text2 } else { t.text }, Al::C);
        }
    }

    pub fn draw_drive(&mut self, root: &str, r: Rect, on: bool, t: &Theme) {
        if on {
            self.gfx.round(r, 5.0, t.hover);
        }
        let d = if self.demo {
            Some(if root.starts_with('C') { Drive { root: root.into(), free: 271 << 30, total: 931 << 30 } } else { Drive { root: root.into(), free: 1130 << 30, total: 1863 << 30 } })
        } else {
            self.meter.data.lock().unwrap().drives.iter().find(|d| d.root == root).cloned()
        };
        self.gfx.text(root.trim_end_matches('\\'), rc(r.x + 8.0, r.y, 24.0, r.h), f(12.0).semi(), t.text, Al::L);
        // locked, or gone meanwhile
        let none = if self.meter.data.lock().unwrap().drives_read { "–" } else { "…" };
        let s = d.as_ref().map_or(none.into(), |d| format!("{} {}", size(d.free), tr("frei", "free")));
        self.gfx.text(&s, rc(r.right() - 92.0, r.y, 86.0, r.h), f(11.5), t.text2, Al::R);
        let b = rc(r.x + 36.0, r.y + r.h / 2.0 - 2.5, r.w - 36.0 - 98.0, 5.0);
        self.gfx.round(b, 2.5, t.text.a(0.16));
        if let Some(d) = d {
            let p = 1.0 - d.free as f32 / d.total as f32;
            // nearly full is worth a look
            let c = if p > 0.92 { t.danger } else { t.link };
            self.gfx.round(rc(b.x, b.y, (b.w * p.clamp(0.0, 1.0)).max(5.0), b.h), 2.5, c);
        }
    }
}

/// "271 GB", "1,1 TB" as the Explorer counts.
/// "73 % · 4 h 10", "40 % · lädt"
pub fn battery_text(b: &Battery) -> String {
    let more = match b.left {
        Some(s) if s >= 3600 => format!(" · {} h {:02}", s / 3600, s % 3600 / 60),
        Some(s) => format!(" · {} min", s / 60),
        None if b.charging => format!(" · {}", tr("lädt", "charging")),
        None if b.mains => format!(" · {}", tr("am Netz", "plugged in")),
        None => String::new(),
    };
    format!("{} %{more}", b.percent)
}
pub fn size(b: u64) -> String {
    let (mut v, mut u) = (b as f64, 0);
    while v >= 1000.0 && u < 5 {
        v /= 1024.0;
        u += 1;
    }
    let s = if v < 10.0 && u > 0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {}", if util::german() { s.replace('.', ",") } else { s }, ["B", "KB", "MB", "GB", "TB", "PB"][u])
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: Date = Date { y: 2026, m: 12, d: 30 };
    #[test]
    fn calendar() {
        assert_eq!((days(Date { y: 1970, m: 1, d: 1 }), days(Date { y: 2000, m: 3, d: 1 })), (0, 11_017));
        assert_eq!((weekday(T), weekday(Date { y: 2024, m: 2, d: 29 }), weekday(Date { y: 1969, m: 12, d: 28 })), (2, 3, 6));
        assert_eq!((month_days(2024, 2), month_days(2100, 2), month_days(2026, 12)), (29, 28, 31));
        assert_eq!((shifted(T, 1), shifted(T, -12), shifted(T, -24 * 12)), ((2027, 1), (2025, 12), (2002, 12)));
    }
    #[test]
    fn days_to_go() {
        for (s, want) in [
            ("31.12. Silvester", Some((1, "Silvester"))),
            ("30.12.", Some((0, ""))),
            ("24.12. Heiligabend", Some((359, "Heiligabend"))),
            ("2027-01-01 Neujahr 2027", Some((2, "Neujahr 2027"))),
            ("1/1 New Year", Some((2, "New Year"))),
            ("29.2. Schalttag", Some((426, "Schalttag"))),
            ("1.12.26 alt", Some((-29, "alt"))),
            ("31.2. nie", None),
            ("Urlaub", None),
            ("", None),
            ("99999999999.1. x", None),
            ("1.13. x", None),
            ("...", None),
        ] {
            assert_eq!(countdown(s, T), want.map(|(n, t)| (n, t.to_string())), "{s}");
        }
    }
    #[test]
    fn nothing_overlaps() {
        for bits in 0..256u32 {
            let l: Vec<Widget> = Widget::ALL.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).map(|x| *x.1).collect();
            for w in [170.0, 262.0, 300.0, 440.0, 580.0] {
                let (v, h) = arrange(&l, w, 3);
                assert_eq!(v.len(), l.len());
                assert!(v.iter().all(|x| x.1.w >= 100.0), "{l:?} {w}");
                assert_eq!(h == 0.0, l.is_empty());
                for (i, (_, a)) in v.iter().enumerate() {
                    assert!(a.x >= 0.0 && a.right() <= w + 0.1 && a.bottom() <= h, "{l:?} {w}");
                    for (_, b) in &v[i + 1..] {
                        assert!(a.right() <= b.x + 0.1 || b.right() <= a.x + 0.1 || a.bottom() <= b.y + 0.1 || b.bottom() <= a.y + 0.1, "{l:?} {w} {a:?} {b:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn sizes_and_load() {
        util::set_german(false);
        assert_eq!((size(0), size(999), size(1536), size(271 << 30), size(1130 << 30)), ("0 B".into(), "999 B".into(), "1.5 KB".into(), "271 GB".into(), "1.1 TB".into()));
        assert_eq!((busy((0, 0), (50, 200)), busy((5, 5), (5, 5))), (Some(75.0), None));
        let b = |percent, mains, charging, left| battery_text(&Battery { percent, mains, charging, left });
        assert_eq!((b(73, false, false, Some(15000)), b(9, false, false, Some(540)), b(40, true, true, None), b(100, true, false, None), b(50, false, false, None)), ("73 % · 4 h 10".into(), "9 % · 9 min".into(), "40 % · charging".into(), "100 % · plugged in".into(), "50 %".into()));
        assert!(memory().is_some_and(|m| m > 0.0 && m <= 100.0) && !roots().is_empty());
        assert!(space(&roots()[0]).is_some_and(|d| d.total > d.free));
    }
    #[test]
    fn a_day_with_spaces() {
        assert_eq!(countdown("24. 12. Urlaub", T).map(|c| c.1), Some("Urlaub".into()));
        assert_eq!(countdown("24. 12. Urlaub", T), countdown("24.12. Urlaub", T));
        assert_eq!(countdown("3. Advent", T), None);
    }
}
