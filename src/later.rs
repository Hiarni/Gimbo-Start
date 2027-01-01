//! Shutting down, restarting or sleeping later: "in 30 minutes", "at 23:00". A small window says so a
//! minute before and takes a no. What was missed while the PC slept is not made up for.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::app::{self, Act, App, Fx, T_LATER};
use crate::cfg::{Config, Corner, Glass, PowerDo};
use crate::gfx::{Al, Rect, Surface, f, rc};
use crate::menu::{WM_MOUSELEAVE_, power_glyph, power_name};
use crate::popup::Item;
use crate::ui;
use crate::util::{self, tr};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    /// minutes from now
    In(u32),
    /// minutes of the day
    At(u32),
}

/// What is going to happen. Kept in state.json: a new start of this program does not forget it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Later {
    pub what: PowerDo,
    /// unix seconds for a time of day, seconds since Windows started for a span
    due: u64,
    span: bool,
    /// when it was set, and when Windows had started: after the next start it counts no more
    set: u64,
    boot: u64,
    /// how far the clock on the wall was ahead for that time of day, in the time zone it was set in
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ahead: Option<i64>,
}

/// Both clocks: that on the wall, and the seconds since Windows started (those asleep count).
#[derive(Clone, Copy)]
pub struct Clock {
    unix: u64,
    up: u64,
}
pub fn clock() -> Clock {
    Clock { unix: util::unix_now(), up: crate::hook::ticks() / 1000 }
}

#[derive(PartialEq, Debug)]
pub enum Step {
    /// nothing to do for so many milliseconds
    Wait(u32),
    /// the window is there, with so many seconds left
    Warn(i64),
    Go(PowerDo),
    Missed,
}

/// So long the window asks before anything happens, however late it is.
const WARN: i64 = 60;
/// Later than this it was missed: the PC slept.
const LATE: i64 = 90;
const MOST: u32 = 24 * 60;

impl Later {
    pub fn new(what: PowerDo, w: When, c: Clock) -> Later {
        let (due, span) = match w {
            When::In(m) => (c.up + m.clamp(1, MOST) as u64 * 60, true),
            When::At(m) => (next(c.unix, m), false),
        };
        Later { what, due, span, set: c.up, boot: c.unix.saturating_sub(c.up), ahead: if span { None } else { crate::search::ahead(None, due) } }
    }
    /// In another time zone "at 23:00" is another moment. True: it was moved.
    fn travel(&mut self, zone: crate::search::Zone) -> bool {
        let (Some(was), Some(now)) = (self.ahead, crate::search::ahead(zone, self.due)) else { return false };
        if was == now {
            return false;
        }
        self.due = self.due.saturating_add_signed(was - now);
        self.ahead = Some(now);
        true
    }
    pub fn left(&self, c: Clock) -> i64 {
        self.due as i64 - if self.span { c.up } else { c.unix } as i64
    }
    /// Windows has not been started anew since, and it makes sense (the file may say anything).
    fn holds(&self, c: Clock) -> bool {
        c.up >= self.set && self.boot.abs_diff(c.unix.saturating_sub(c.up)) < 7200 && self.left(c) <= MOST as i64 * 60 + 7200 && possible(self.what)
    }
    /// `warned`: since when the window is there, in seconds since Windows started.
    fn step(&self, warned: Option<u64>, c: Clock) -> Step {
        let left = self.left(c);
        match warned {
            Some(w) => {
                let been = c.up as i64 - w as i64;
                let rest = left.max(WARN - been);
                match rest {
                    // put off meanwhile, or the clock was set back
                    r if r > WARN + 5 => Step::Wait(1000),
                    r if r > 0 => Step::Warn(r),
                    r if r < -LATE => Step::Missed,
                    _ => Step::Go(self.what),
                }
            }
            None if left < -LATE => Step::Missed,
            None if left <= WARN => Step::Warn(WARN.max(left)),
            // looked at now and then: the clock may be set, and a timer does not count while the PC sleeps
            None => Step::Wait((left - WARN).clamp(1, 30) as u32 * 1000),
        }
    }
}
fn possible(p: PowerDo) -> bool {
    matches!(p, PowerDo::Shutdown | PowerDo::Restart | PowerDo::Sleep | PowerDo::Hibernate)
}
/// The next time the clock shows this minute of the day.
fn next(now: u64, m: u32) -> u64 {
    let at = |t: u64| crate::search::day_at(t, m / 60 % 24, m % 60).unwrap_or(t);
    let today = at(now);
    // from noon, a day on is the next one, also when the clocks change
    if today > now { today } else { at(at_noon(now) + 86_400) }
}
fn at_noon(t: u64) -> u64 {
    crate::search::day_at(t, 12, 0).unwrap_or(t)
}

/// What can be put off: as chosen for the power button, and able to on this PC.
pub fn choices(c: &Config) -> Vec<PowerDo> {
    let can = crate::launch::can();
    let all = [PowerDo::Shutdown, PowerDo::Restart, PowerDo::Sleep, PowerDo::Hibernate];
    let v: Vec<_> = all.into_iter().filter(|p| !c.power_hide.contains(p) && (*p != PowerDo::Sleep || can.sleep) && (*p != PowerDo::Hibernate || can.hibernate)).collect();
    if c.power_later { v } else { Vec::new() }
}

/// "24 min", "1 h 5 min".
pub fn span(s: i64) -> String {
    let m = (s.max(1) + 59) / 60;
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}
pub fn when_text(w: When) -> String {
    match w {
        When::In(m) if m % 60 == 0 => format!("in {} {}", m / 60, if m == 60 { tr("Stunde", "hour") } else { tr("Stunden", "hours") }),
        When::In(m) if m < 60 => format!("in {m} {}", if m == 1 { tr("Minute", "minute") } else { tr("Minuten", "minutes") }),
        When::In(m) => format!("in {}", span(m as i64 * 60)),
        When::At(m) => format!("{} {}", tr("um", "at"), crate::widgets::time_text(m / 60 % 24, m % 60)),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Said {
    Word,
    /// the time is still being typed
    Part,
    Time(When),
}
/// "herunterfahren in 45", "restart at 11:15 pm".
pub fn parse(s: &str) -> Option<(PowerDo, Said)> {
    const WORDS: [(PowerDo, &[&str]); 4] = [
        (PowerDo::Shutdown, &["herunterfahren", "runterfahren", "ausschalten", "shut down", "shutdown", "turn off", "power off"]),
        (PowerDo::Restart, &["neu starten", "neustarten", "neustart", "restart", "reboot"]),
        (PowerDo::Sleep, &["energie sparen", "standby", "schlafen", "sleep"]),
        (PowerDo::Hibernate, &["ruhezustand", "hibernate"]),
    ];
    let s = s.to_lowercase();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (p, rest) = WORDS.iter().find_map(|(p, v)| v.iter().find_map(|w| s.strip_prefix(w)).map(|r| (*p, r)))?;
    if rest.is_empty() {
        return Some((p, Said::Word));
    }
    let rest = rest.strip_prefix(' ')?;
    let (kind, t) = rest.split_once(' ').unwrap_or((rest, ""));
    match kind {
        "in" => Some((p, minutes(t).map_or(Said::Part, |m| Said::Time(When::In(m))))),
        "um" | "at" => Some((p, of_day(t).map_or(Said::Part, |m| Said::Time(When::At(m))))),
        _ => None,
    }
}
fn minutes(t: &str) -> Option<u32> {
    match t {
        "einer stunde" | "an hour" | "one hour" => return Some(60),
        "einer halben stunde" | "half an hour" => return Some(30),
        _ => {}
    }
    if let Some((h, m)) = t.split_once(':') {
        let (h, m): (u32, u32) = (h.parse().ok()?, m.strip_suffix(" h").unwrap_or(m).parse().ok()?);
        return (m < 60 && h < 25).then_some(h * 60 + m).filter(|m| (1..=MOST).contains(m));
    }
    // "45", "2 h", "1 h 30 min", "1 std 15"
    let (n, unit, rest) = amount(t)?;
    let m = match rest {
        "" => (n * unit).round(),
        _ if unit == 60.0 => {
            let (min, one, end) = amount(rest)?;
            if one != 1.0 || !end.is_empty() || min >= 60.0 {
                return None;
            }
            (n * unit + min).round()
        }
        _ => return None,
    };
    (1.0..=MOST as f32).contains(&m).then_some(m as u32)
}
/// A number, the minutes its unit has, and what follows.
fn amount(t: &str) -> Option<(f32, f32, &str)> {
    let end = t.find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.').unwrap_or(t.len());
    let n: f32 = t[..end].replace(',', ".").parse().ok()?;
    let t = t[end..].trim_start();
    let end = t.find(|c: char| c == ' ' || c.is_ascii_digit()).unwrap_or(t.len());
    let unit = match &t[..end] {
        "" | "m" | "min" | "min." | "minute" | "minuten" | "minutes" | "mins" => 1.0,
        "h" | "std" | "std." | "stunde" | "stunden" | "hour" | "hours" => 60.0,
        _ => return None,
    };
    let rest = t[end..].trim_start();
    Some((n, unit, rest.strip_prefix("und ").or(rest.strip_prefix("and ")).unwrap_or(rest)))
}
fn of_day(t: &str) -> Option<u32> {
    let t = t.trim();
    let (t, late) = match ["am", "pm"].iter().find_map(|s| Some((t.strip_suffix(s)?.trim(), *s == "pm"))) {
        Some((t, late)) => (t, Some(late)),
        None => (t, None),
    };
    // "23 uhr", "23 uhr 15"
    let t = t.replace(" uhr ", ":").replace("uhr", "");
    let t = t.trim();
    let (h, m) = t.split_once([':', '.']).unwrap_or((t, "0"));
    if m.is_empty() || m.len() > 2 || h.len() > 2 {
        return None;
    }
    let (mut h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if let Some(late) = late {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + if late { 12 } else { 0 };
    }
    (h <= 24 && m < 60 && (h < 24 || m == 0)).then_some(h % 24 * 60 + m)
}

// ---------------------------------------------------------------- in the menu

impl App {
    /// "Shut down in 24 min", as long as that is so.
    pub fn later_label(&self) -> String {
        self.usage.later.as_ref().map(|l| format!("{} in {}", power_name(l.what), span(l.left(clock())))).unwrap_or_default()
    }
    /// The same in few words, for the button in the menu.
    pub fn later_short(&self) -> String {
        let Some(l) = &self.usage.later else { return String::new() };
        let what = match l.what {
            PowerDo::Shutdown => tr("Aus", "Off"),
            PowerDo::Restart => tr("Neustart", "Restart"),
            PowerDo::Sleep => tr("Schlafen", "Sleep"),
            p => power_name(p),
        };
        format!("{what} in {}", span(l.left(clock())))
    }
    /// What the power button offers, with the line for a later time.
    pub fn power_list(&self) -> Vec<Item> {
        let mut v = crate::menu::power_items(&self.cfg);
        if self.usage.later.is_some() {
            v.push(Item::new('\u{E916}', &format!("{} …", self.later_label()), Act::LaterAsk).line());
        } else if !choices(&self.cfg).is_empty() {
            v.push(Item::new('\u{E916}', tr("Mit Zeitangabe …", "At a later time …"), Act::LaterWhat).line());
        }
        v
    }
    /// First what, then when.
    pub fn later_what(&mut self) {
        let v = choices(&self.cfg);
        if let [p] = v[..] {
            return self.later_when(p);
        }
        let v = v.into_iter().map(|p| Item::new(power_glyph(p), &format!("{} …", power_name(p)), Act::LaterWhen(p))).collect();
        self.next_choice(v, tr("Später", "Later"));
    }
    pub fn later_when(&mut self, p: PowerDo) {
        let v = self.later_times(p, crate::search::minute_of_day());
        self.next_choice(v, power_name(p));
    }
    pub fn later_times(&self, p: PowerDo, now: u32) -> Vec<Item> {
        let it = |w: When| Item::new('\u{E916}', &when_text(w), Act::LaterSet(p, w));
        let mut v: Vec<Item> = [15, 30, 60, 120].into_iter().map(|m| it(When::In(m))).collect();
        // the next full hours, none that is as good as now
        let first = (now + 20).div_ceil(60);
        v.extend((first..first + 4).map(|h| Item { glyph: '\u{E823}', ..it(When::At(h % 24 * 60)) }));
        v[4].sep = true;
        v.push(Item::new('\u{E70F}', tr("Andere Zeit eintippen …", "Type another time …"), Act::LaterType(p)).line());
        v
    }
    /// For what is set already.
    pub fn later_ask(&mut self) -> Vec<Item> {
        let Some(l) = &self.usage.later else { return Vec::new() };
        vec![
            Item::new('\u{E711}', tr("Doch nicht", "Call it off"), Act::LaterOff),
            Item::new('\u{E710}', tr("30 Minuten später", "30 minutes later"), Act::LaterMore),
            Item::new(power_glyph(l.what), tr("Jetzt gleich", "Right now"), Act::LaterNow).line(),
        ]
    }
    /// The search takes the time.
    pub fn later_type(&mut self, p: PowerDo) {
        self.menu.q.clear();
        self.menu.q.insert(&format!("{} {} ", power_name(p).to_lowercase(), tr("um", "at")));
        self.typed();
    }
    pub fn later_set(&mut self, l: Option<Later>) {
        self.usage.later = l;
        self.notice.since = None;
        self.fx.push(Fx::SaveUsage);
        self.fx.push(Fx::Later);
        if self.menu.shown {
            self.build();
        }
    }
    pub fn later_more(&mut self) {
        if let Some(mut l) = self.usage.later.clone() {
            // (from the window it may be over already)
            let over = (-l.left(clock())).max(0) as u64;
            l.due += over + 1800;
            l.ahead = l.ahead.and(crate::search::ahead(None, l.due));
            self.later_set(Some(l));
        }
    }
    /// Does "right now" wait for a second word?
    pub fn later_asks(&self) -> bool {
        self.usage.later.as_ref().is_some_and(|l| self.asks_first(l.what))
    }
    pub fn later_now(&mut self) {
        if let Some(l) = self.usage.later.clone() {
            self.later_set(None);
            self.fx.push(Fx::Hide);
            self.fx.push(Fx::Power(l.what, false));
        }
    }
    /// At the start: only what was set since Windows started.
    pub fn later_kept(&mut self) {
        if self.usage.later.as_ref().is_some_and(|l| !l.holds(clock())) {
            self.usage.later = None;
            self.fx.push(Fx::SaveUsage);
        }
    }
}

// ---------------------------------------------------------------- the window

#[derive(Default)]
pub struct Notice {
    pub h: HWND,
    shown: bool,
    scale: f32,
    /// since when it asks, in seconds since Windows started
    since: Option<u64>,
    rest: i64,
    hot: Option<usize>,
    down: Option<usize>,
}

const W: f32 = 372.0;
const H: f32 = 132.0;

fn buttons() -> [(Rect, &'static str); 3] {
    let w = (W - 32.0 - 16.0) / 3.0;
    [tr("Abbrechen", "Cancel"), tr("+30 Minuten", "+30 minutes"), tr("Jetzt", "Now")].map(|s| s).into_iter().enumerate().map(|(i, s)| (rc(16.0 + i as f32 * (w + 8.0), 80.0, w, 32.0), s)).collect::<Vec<_>>().try_into().unwrap()
}

impl App {
    pub fn draw_notice(&mut self, s: &Surface) {
        let t = self.theme;
        let Some(p) = self.usage.later.as_ref().map(|l| l.what) else { return };
        if !self.gfx.begin(s, self.notice.scale, true) {
            return;
        }
        self.gfx.clear(t.base.mix(t.card, 0.6));
        let c = rc(16.0, 16.0, 44.0, 44.0);
        self.gfx.round(c, 10.0, t.accent.a(0.2));
        self.gfx.glyph(power_glyph(p), c, 20.0, t.link);
        let head = format!("{} in {} s", power_name(p), self.notice.rest);
        self.gfx.text(&head, rc(74.0, 16.0, W - 90.0, 24.0), f(15.0).semi(), t.text, Al::L);
        let what = if matches!(p, PowerDo::Shutdown | PowerDo::Restart) { tr("Nicht Gespeichertes jetzt noch sichern.", "Save your work now.") } else { tr("Offene Programme bleiben offen.", "Open programs stay open.") };
        self.gfx.text(what, rc(74.0, 40.0, W - 90.0, 20.0), f(12.5), t.text2, Al::L);
        let rad = if self.cfg.corner == Corner::Square { 0.0 } else { 6.0 };
        for (i, (r, s)) in buttons().into_iter().enumerate() {
            let (on, dn) = (self.notice.hot == Some(i), self.notice.down == Some(i));
            if i == 0 {
                self.gfx.round(r, rad, if on { t.accent.mix(t.on_accent, 0.12) } else { t.accent });
            } else {
                self.gfx.round(r, rad, if dn && on { t.press } else if on { t.hover } else { t.card });
                self.gfx.frame(r, rad, t.line, 1.0);
            }
            self.gfx.text(s, r, f(13.0), if i == 0 { t.on_accent } else { t.text }, Al::C);
        }
        self.gfx.fill(rc(0.0, H - 3.0, W * (self.notice.rest as f32 / WARN as f32).clamp(0.0, 1.0), 3.0), t.accent);
        self.gfx.end();
    }
    /// The window as a picture, for the README and the tests.
    pub fn notice_picture(&mut self, scale: f32, rest: i64, hot: Option<usize>) -> Option<Surface> {
        (self.notice.scale, self.notice.rest, self.notice.hot) = (scale, rest, hot);
        let s = Surface::new((W * scale).round() as i32, (H * scale).round() as i32)?;
        self.draw_notice(&s);
        Some(s)
    }
    fn notice_mouse(&mut self, m: u32, x: f32, y: f32) {
        let hit = buttons().iter().position(|b| b.0.has(x, y));
        match m {
            WM_LBUTTONDOWN => self.notice.down = hit,
            WM_LBUTTONUP => {
                let was = self.notice.down.take();
                match hit.filter(|h| Some(*h) == was) {
                    Some(0) => self.later_set(None),
                    Some(1) => self.later_more(),
                    Some(_) => self.later_now(),
                    None => {}
                }
            }
            _ => {}
        }
        self.notice.hot = hit;
        unsafe {
            let _ = InvalidateRect(Some(self.notice.h), None, false);
        }
    }
    fn later_step(&mut self, c: Clock) -> Option<Step> {
        let s = self.usage.later.as_ref()?.step(self.notice.since, c);
        match s {
            Step::Wait(_) => self.notice.since = None,
            Step::Warn(n) => {
                self.notice.since.get_or_insert(c.up);
                self.notice.rest = n;
            }
            Step::Go(_) | Step::Missed => {
                if s == Step::Missed {
                    util::log("the time to shut down passed while the PC slept: left alone");
                }
                self.later_set(None);
            }
        }
        Some(s)
    }
}

/// The time goes on: called by the timer, after waking up, and when something was changed.
pub fn tick() {
    app::with(|a| {
        if a.usage.later.as_mut().is_some_and(|l| l.travel(None)) {
            a.fx.push(Fx::SaveUsage);
        }
    });
    // (somebody else has the state just now: the timer comes again)
    let Some((main, step)) = app::peek(|a| (a.main, a.later_step(clock()))) else { return };
    unsafe {
        match step {
            None | Some(Step::Missed) => {
                let _ = KillTimer(Some(main), T_LATER);
                hide();
            }
            Some(Step::Wait(ms)) => {
                SetTimer(Some(main), T_LATER, ms, None);
                hide();
            }
            Some(Step::Warn(_)) => {
                SetTimer(Some(main), T_LATER, 1000, None);
                show();
            }
            Some(Step::Go(p)) => {
                // written down first that it is done
                app::with(|_| {});
                hide();
                app::hide();
                app::save();
                crate::launch::power_later(p);
            }
        }
    }
    // what changed is written down, and the open menu shows it
    app::with(|a| {
        if a.menu.shown && a.menu.later != a.later_label() {
            a.build();
            a.repaint_menu();
        }
    });
}

fn show() {
    let Some((h, was, text, t, corner)) = app::peek(|a| {
        let was = std::mem::replace(&mut a.notice.shown, true);
        let text = a.usage.later.as_ref().map(|l| format!("Gimbo Start: {} {}", power_name(l.what), tr("in einer Minute", "in one minute"))).unwrap_or_default();
        (a.notice.h, was, text, a.theme, a.cfg.corner)
    }) else {
        return;
    };
    unsafe {
        if !was {
            let m = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
            let (_, work) = ui::monitor_info(m);
            let k = ui::dpi_scale(m);
            app::peek(|a| {
                a.notice.scale = k;
                (a.notice.hot, a.notice.down) = (None, None);
            });
            let (w, hh, gap) = ((W * k).round() as i32, (H * k).round() as i32, (12.0 * k) as i32);
            let t16 = util::wide(&text);
            let _ = SetWindowTextW(h, PCWSTR(t16.as_ptr()));
            ui::dress(h, &t, Glass::Solid, if corner == Corner::Square { Corner::Square } else { Corner::Round });
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), work.right - w - gap, work.bottom - hh - gap, w, hh, SWP_NOACTIVATE | SWP_SHOWWINDOW);
            // a screen reader reads the title out
            windows::Win32::UI::Accessibility::NotifyWinEvent(EVENT_SYSTEM_ALERT, h, OBJID_WINDOW.0, 0);
        }
        let _ = InvalidateRect(Some(h), None, false);
    }
}
fn hide() {
    if let Some(Some(h)) = app::peek(|a| std::mem::take(&mut a.notice.shown).then_some(a.notice.h)) {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

pub unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                app::with(|a| {
                    let k = a.notice.scale;
                    if let Some(s) = Surface::new((W * k).round() as i32, (H * k).round() as i32) {
                        a.draw_notice(&s);
                        s.blit(dc);
                    }
                });
                let _ = EndPaint(h, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCCALCSIZE if w.0 != 0 => {}
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                if m == WM_MOUSEMOVE {
                    app::watch_leave(h);
                }
                app::with(|a| {
                    let k = a.notice.scale;
                    a.notice_mouse(m, ui::loword(l.0) as f32 / k, ui::hiword(l.0) as f32 / k)
                });
            }
            WM_MOUSELEAVE_ => {
                app::with(|a| a.notice_mouse(m, -1.0, -1.0));
            }
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(None, IDC_ARROW).ok());
                return LRESULT(1);
            }
            // it closes only with an answer
            WM_CLOSE => {}
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const C: Clock = Clock { unix: 1_800_000_000, up: 50_000 };
    fn on(s: u64) -> Clock {
        Clock { unix: C.unix + s, up: C.up + s }
    }

    #[test]
    fn what_is_typed() {
        use PowerDo::*;
        let (i, a) = (|m| Said::Time(When::In(m)), |h: u32, m: u32| Said::Time(When::At(h * 60 + m)));
        for (s, want) in [
            ("herunterfahren in 45", Some((Shutdown, i(45)))),
            ("Herunterfahren  in 45 Min", Some((Shutdown, i(45)))),
            ("shutdown in 2h", Some((Shutdown, i(120)))),
            ("shut down in half an hour", Some((Shutdown, i(30)))),
            ("neu starten in 1,5 std", Some((Restart, i(90)))),
            ("neustart in 1:30", Some((Restart, i(90)))),
            ("neustart in 1 h 30 min", Some((Restart, i(90)))),
            ("neustart in 1 std 15", Some((Restart, i(75)))),
            ("neustart in 2h5m", Some((Restart, i(125)))),
            ("neustart in 2 stunden und 5 minuten", Some((Restart, i(125)))),
            ("neustart in 5 min 2 h", Some((Restart, Said::Part))),
            ("neustart in 1 h 75 min", Some((Restart, Said::Part))),
            ("ruhezustand um 23", Some((Hibernate, a(23, 0)))),
            ("energie sparen um 23.15", Some((Sleep, a(23, 15)))),
            ("sleep at 11:15 pm", Some((Sleep, a(23, 15)))),
            ("sleep at 12am", Some((Sleep, a(0, 0)))),
            ("herunterfahren um 7 uhr 5", Some((Shutdown, a(7, 5)))),
            ("herunterfahren um 24 uhr", Some((Shutdown, a(0, 0)))),
            // not yet, or never, a time
            ("herunterfahren", Some((Shutdown, Said::Word))),
            ("herunterfahren um", Some((Shutdown, Said::Part))),
            ("herunterfahren um 23:", Some((Shutdown, Said::Part))),
            ("herunterfahren um 24:30", Some((Shutdown, Said::Part))),
            ("herunterfahren um 7:61", Some((Shutdown, Said::Part))),
            ("herunterfahren in 0", Some((Shutdown, Said::Part))),
            ("herunterfahren in 2000", Some((Shutdown, Said::Part))),
            ("herunterfahren in -5", Some((Shutdown, Said::Part))),
            ("herunterfahren in nan", Some((Shutdown, Said::Part))),
            ("herunterfahren verhindern", None),
            ("sleepy", None),
            ("neustartmanager", None),
            ("in 5", None),
        ] {
            assert_eq!(parse(s), want, "{s}");
        }
        // what "Type another time" writes is understood in both languages
        for p in [Shutdown, Restart, Sleep, Hibernate] {
            assert_eq!(parse(&format!("{} {} 23:15", power_name(p), tr("um", "at"))), Some((p, a(23, 15))), "{p:?}");
        }
    }
    #[test]
    fn a_minute_before_it_asks() {
        let l = Later::new(PowerDo::Shutdown, When::In(30), C);
        assert_eq!(l.step(None, C), Step::Wait(30_000));
        assert_eq!(l.step(None, on(1735)), Step::Wait(5_000));
        assert_eq!(l.step(None, on(1740)), Step::Warn(60));
        assert_eq!(l.step(Some(on(1740).up), on(1799)), Step::Warn(1));
        assert_eq!(l.step(Some(on(1740).up), on(1800)), Step::Go(PowerDo::Shutdown));
        // noticed late it still asks for a minute
        assert_eq!(l.step(None, on(1830)), Step::Warn(60));
        assert_eq!(l.step(Some(on(1830).up), on(1889)), Step::Warn(1));
        assert_eq!(l.step(Some(on(1830).up), on(1890)), Step::Go(PowerDo::Shutdown));
        // "in one minute" asks at once
        assert_eq!(Later::new(PowerDo::Sleep, When::In(1), C).step(None, C), Step::Warn(60));
    }
    #[test]
    fn what_the_pc_slept_through_does_not_happen() {
        let l = Later::new(PowerDo::Shutdown, When::In(30), C);
        assert_eq!(l.step(None, on(1800 + 91)), Step::Missed);
        // it slept while the window was asking
        assert_eq!(l.step(Some(on(1750).up), on(30_000)), Step::Missed);
    }
    #[test]
    fn the_clock_of_the_wall_counts_only_for_a_time_of_day() {
        // the clock is set an hour back
        let back = Clock { unix: C.unix - 3600 + 1800, up: C.up + 1800 };
        assert_eq!(Later::new(PowerDo::Shutdown, When::In(30), C).left(back), 0);
        let m = crate::search::minute_of(C.unix) + 30;
        let l = Later::new(PowerDo::Shutdown, When::At(m % 1440), C);
        assert!((1741..=1800).contains(&l.left(C)), "{}", l.left(C));
        assert_eq!(l.left(back), l.left(C) + 1800);
        // the window goes away again
        assert!(matches!(l.step(Some(C.up + 1795), back), Step::Wait(_)));
    }
    #[test]
    fn a_time_of_day_travels_along() {
        use windows::Win32::System::Time::TIME_ZONE_INFORMATION;
        let zone = |m: i32| TIME_ZONE_INFORMATION { Bias: -m, ..Default::default() };
        let (berlin, london) = (zone(60), zone(0));
        // at 23:00 in Berlin
        let mut l = Later { due: 1_800_050_400, ahead: Some(3600), ..Later::new(PowerDo::Shutdown, When::At(0), C) };
        assert!(!l.travel(Some(&berlin)) && l.due == 1_800_050_400);
        // an hour later in London, and back again
        assert!(l.travel(Some(&london)) && l.due == 1_800_054_000 && !l.travel(Some(&london)));
        assert!(l.travel(Some(&berlin)) && l.due == 1_800_050_400);
        // a span stays one, and one kept by an older version as well
        let mut s = Later::new(PowerDo::Shutdown, When::In(30), C);
        assert!(s.ahead.is_none() && !s.travel(Some(&london)));
    }
    #[test]
    fn the_next_time_that_hour_comes() {
        let m = crate::search::minute_of(C.unix);
        for (d, want) in [(1, 60), (719, 719 * 60), (0, 86_400), (1439, 1439 * 60)] {
            let n = next(C.unix, (m + d) % 1440);
            let w = C.unix - C.unix % 60 + want;
            // (an hour more or less when the clocks change that night)
            assert!(n > C.unix && (n == w || n.abs_diff(w) == 3600), "{d}: {n} {w}");
        }
    }
    #[test]
    fn kept_until_windows_starts_anew() {
        let l = Later::new(PowerDo::Restart, When::In(600), C);
        let l: Later = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert!(l.holds(on(60)));
        assert!(!l.holds(Clock { unix: C.unix + 600, up: 300 }), "started anew");
        assert!(!l.holds(Clock { unix: C.unix + 90_000, up: C.up + 100 }), "another day");
        for x in [PowerDo::Menu, PowerDo::SignOut] {
            assert!(!Later { what: x, ..l.clone() }.holds(C));
        }
        assert!(!Later { due: u64::MAX / 4, ..l }.holds(C));
    }
    #[test]
    fn spans() {
        assert_eq!([-5, 30, 60, 61, 3600, 3601, 8100].map(span), ["1 min", "1 min", "1 min", "2 min", "1 h", "1 h 1 min", "2 h 15 min"]);
    }
}
