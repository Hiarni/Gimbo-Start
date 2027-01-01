//! The own symbol on the start button. A small window inside the taskbar lies over Windows' button.
//! It paints over nothing but the symbol there, with the colours right beside it; all around the
//! taskbar itself is seen.
//! Nothing is injected into the Explorer. When the program ends, Windows' button is back at once.
//!
//! Two threads: one owns the windows and never waits for anything (it shares the taskbar's
//! input), the other asks the Explorer where its button is.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::*};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_VOLUME_DOWN, VK_VOLUME_UP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BSTR, w};

use crate::cfg::{Config, Size, Tone};
use crate::gfx::Surface;
use crate::symbol::{self, Img, Style};
use crate::{ui, util};

/// What the button looks like; replaced as a whole when the settings change.
#[derive(Clone)]
pub struct Look {
    pub on: bool,
    pub all: bool,
    pub style: Style,
    pub picture: Option<Arc<Img>>,
    pub size: Size,
    pub color: Option<u32>,
    pub motion: bool,
    /// the wheel changes the volume
    pub wheel: bool,
    /// milliseconds after which pointing opens the menu
    pub hover: Option<u32>,
}

impl Look {
    /// `picture`: the own one, when it is chosen and could be read.
    pub fn from(c: &Config, picture: Option<Arc<Img>>) -> Look {
        Look {
            on: c.button,
            all: c.button_all,
            // without a readable picture: the arrows
            style: if c.button_style == Style::Image && picture.is_none() { Style::Arrows } else { c.button_style },
            picture,
            size: c.button_size,
            color: match c.button_tone {
                // the logo is gold, on every taskbar
                Tone::Auto => (c.button_style == Style::Split).then_some(crate::symbol::GOLD),
                Tone::Accent => Some(c.accent.unwrap_or_else(util::windows_accent)),
                Tone::Custom => Some(c.button_color),
            },
            motion: ui::motion(c.motion),
            wheel: c.wheel_volume,
            hover: c.hover_open.then_some(c.hover_ms),
        }
    }
    /// Side of the symbol on a taskbar of this height.
    fn symbol(&self, h: i32) -> u32 {
        symbol_px(h, share(self.size), self.picture.as_deref())
    }
}

/// A start button: its taskbar and where it is on the screen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Found {
    pub tray: isize,
    pub r: RECT,
    /// where the invisible window of Windows was then
    pub at: Option<i32>,
    /// Windows told the place itself; else it is that of the invisible window, which is near
    pub exact: bool,
}

#[derive(Clone, Copy)]
pub enum Click {
    Left = 1,
    Right = 2,
    Middle = 3,
    ShiftRight = 4,
    /// the pointer rested on it
    Hover = 5,
}

pub struct Taskbar {
    look: Arc<Mutex<Look>>,
    found: Arc<Mutex<Vec<Found>>>,
}
/// taskbars that have our button
static OURS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
pub fn with_button() -> Vec<isize> {
    OURS.lock().unwrap().clone()
}

static CONTROL: AtomicIsize = AtomicIsize::new(0);
static MAIN: AtomicIsize = AtomicIsize::new(0);
static MSG_CLICK: AtomicIsize = AtomicIsize::new(0);
/// the menu is open: the button shows it
static OPEN: AtomicBool = AtomicBool::new(false);

const WM_LOOK: u32 = WM_APP + 1;
const WM_FOUND: u32 = WM_APP + 2;
const WM_OPEN: u32 = WM_APP + 3;
const WM_BACK: u32 = WM_APP + 4;
const WM_SEEK: u32 = WM_APP + 5;
const T_MOVE: usize = 1;
const T_SLOW: usize = 2;
const T_BACK: usize = 3;
const T_GLIDE: usize = 4;
const T_LOOK: usize = 5;
/// on the button itself: the pointer has rested long enough
const T_POINT: usize = 6;

fn hw(v: isize) -> HWND {
    HWND(v as *mut _)
}
fn tell(m: u32) {
    let h = CONTROL.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(hw(h)), m, WPARAM(0), LPARAM(0));
        }
    }
}

impl Taskbar {
    pub fn start(look: Look, main: HWND, click: u32) -> Taskbar {
        MAIN.store(main.0 as isize, Relaxed);
        MSG_CLICK.store(click as isize, Relaxed);
        let t = Taskbar { look: Arc::new(Mutex::new(look)), found: Default::default() };
        let (tx, rx) = channel();
        let (l, f) = (t.look.clone(), t.found.clone());
        let r = std::thread::Builder::new().name("button".into()).stack_size(512 * 1024).spawn(move || windows_thread(l, f, tx));
        let f = t.found.clone();
        let r2 = std::thread::Builder::new().name("locate".into()).spawn(move || locate_thread(rx, f));
        for e in [r.err(), r2.err()].into_iter().flatten() {
            util::log(&format!("taskbar: {e}"));
        }
        t
    }
    pub fn set_look(&self, l: Look) {
        *self.look.lock().unwrap() = l;
        tell(WM_LOOK);
    }
    pub fn set_open(&self, on: bool) {
        if OPEN.swap(on, Relaxed) != on {
            tell(WM_OPEN);
        }
    }
    /// Colours of the taskbar may have changed.
    pub fn refresh(&self) {
        tell(WM_BACK);
    }
    /// Looks for the start buttons anew, also after it had given up.
    pub fn seek(&self) {
        tell(WM_SEEK);
    }
    pub fn found(&self) -> Vec<Found> {
        self.found.lock().unwrap().clone()
    }
    pub fn stop(&self) {
        let h = CONTROL.load(Relaxed);
        if h != 0 {
            unsafe {
                // destroying child windows of the taskbar: wait for it, but not for ever
                SendMessageTimeoutW(hw(h), WM_CLOSE, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 800, None);
            }
        }
    }
}

// ---------------------------------------------------------------- where the button is

pub fn class(h: HWND) -> String {
    let mut b = [0u16; 64];
    unsafe { GetClassNameW(h, &mut b) };
    util::from_wide(&b)
}

pub fn trays() -> Vec<HWND> {
    let mut v = Vec::new();
    unsafe {
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) {
            v.push(h);
        }
        let mut last = None;
        while let Ok(h) = FindWindowExW(None, last, w!("Shell_SecondaryTrayWnd"), None) {
            v.push(h);
            last = Some(h);
            if v.len() > 16 {
                break;
            }
        }
    }
    v
}

/// Windows keeps an invisible window where its button is; reading it costs nothing.
fn quick(tray: HWND) -> Option<RECT> {
    unsafe {
        let s = FindWindowExW(Some(tray), None, w!("Start"), None).ok()?;
        let (mut r, mut t) = (RECT::default(), RECT::default());
        GetWindowRect(s, &mut r).ok()?;
        GetWindowRect(tray, &mut t).ok()?;
        plausible(&r, &t).then_some(r)
    }
}

/// A button lies inside its taskbar and is about as wide as it is high.
fn plausible(r: &RECT, tray: &RECT) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    w >= 16 && h >= 16 && w <= 4 * h && h <= 4 * w && r.left >= tray.left - 2 && r.right <= tray.right + 2 && r.top >= tray.top - 2 && r.bottom <= tray.bottom + 2
}

struct Eyes {
    a: IUIAutomation,
    cond: IUIAutomationCondition,
    cache: IUIAutomationCacheRequest,
}
impl Eyes {
    fn new() -> windows::core::Result<Eyes> {
        unsafe {
            let a: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let cond = a.CreatePropertyCondition(UIA_AutomationIdPropertyId, &windows::Win32::System::Variant::VARIANT::from(BSTR::from("StartButton")))?;
            let cache = a.CreateCacheRequest()?;
            cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
            cache.SetAutomationElementMode(AutomationElementMode_None)?;
            Ok(Eyes { a, cond, cache })
        }
    }
    fn start_button(&self, tray: HWND) -> Option<RECT> {
        unsafe {
            let e = self.a.ElementFromHandle(tray).ok()?.FindFirstBuildCache(TreeScope_Descendants, &self.cond, &self.cache).ok()?;
            let r = e.CachedBoundingRectangle().ok()?;
            let mut t = RECT::default();
            GetWindowRect(tray, &mut t).ok()?;
            plausible(&r, &t).then_some(r)
        }
    }
}

/// While a closed program fades out, Windows still tells the old place, although its invisible
/// window (`now`) is at the new one already.
fn too_early(f: &Found, now: i32, rests: bool) -> bool {
    f.at.is_some_and(|at| at != now) || !rests && (f.r.left - now).abs() > 2
}
fn look_for(tray: HWND, eyes: Option<&Eyes>) -> Option<Found> {
    let mut f = None;
    for _ in 0..3 {
        let at = quick(tray).map(|q| q.left);
        let told = eyes.and_then(|e| e.start_button(tray));
        f = Some(Found { tray: tray.0 as isize, r: told.or_else(|| quick(tray))?, at, exact: told.is_some() });
        // moved meanwhile: which of the two places that was nobody knows
        if quick(tray).map(|q| q.left) == at {
            break;
        }
    }
    f
}

fn locate_thread(rx: Receiver<()>, found: Arc<Mutex<Vec<Found>>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut eyes = Eyes::new().ok();
    while rx.recv().is_ok() {
        // several requests while the last one ran: one answer
        while rx.try_recv().is_ok() {}
        if eyes.is_none() {
            eyes = Eyes::new().ok();
        }
        let new: Vec<Found> = trays().into_iter().filter_map(|t| look_for(t, eyes.as_ref())).collect();
        *found.lock().unwrap() = new;
        tell(WM_FOUND);
    }
}

// ---------------------------------------------------------------- the windows

/// Is the pointer on a taskbar other than the main one?
pub fn on_other_bar() -> bool {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p).is_ok() && class(GetAncestor(WindowFromPoint(p), GA_ROOT)) == "Shell_SecondaryTrayWnd"
    }
}
/// One of our buttons on a taskbar?
pub fn is_button(h: HWND) -> bool {
    class(h) == "GimboStartButton"
}
/// The screen a taskbar belongs to. A hidden one lies almost wholly beside its screen, so its
/// place says nothing: the main taskbar is on the main screen, the others carry a note.
pub fn monitor(f: &Found) -> windows::Win32::Graphics::Gdi::HMONITOR {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let t = HWND(f.tray as *mut _);
        if class(t) == "Shell_TrayWnd" {
            return MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        }
        let m = HMONITOR(GetPropW(t, w!("TaskbarMonitor")).0);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !m.is_invalid() && GetMonitorInfoW(m, &mut i).as_bool() { m } else { MonitorFromRect(&f.r, MONITOR_DEFAULTTOPRIMARY) }
    }
}

struct Button {
    h: HWND,
    f: Found,
    /// the taskbar behind the symbol
    ground: Option<Ground>,
    /// what was seen last, taken over or not
    odd: Vec<u32>,
    /// what the window shows, and since when
    mine: Vec<u32>,
    since: Instant,
    hover: bool,
    down: bool,
    t: f32,
    drawn: Option<Drawn>,
    /// on its way since then, from this left edge
    glide: Option<(Instant, i32)>,
    /// opening by pointing waits for the pointer to leave this place, or to rest there
    aim: Option<(i32, i32)>,
    /// something that always stays on top lies above it since then
    covered: Option<Instant>,
}
impl Button {
    fn new(h: HWND, f: Found) -> Button {
        Button { h, f, ground: None, odd: Vec::new(), mine: Vec::new(), since: Instant::now(), hover: false, down: false, t: if OPEN.load(Relaxed) { 2.0 } else { 0.0 }, drawn: None, glide: None, aim: None, covered: None }
    }
    /// How far the button of Windows still is from where it is going.
    fn off(&self) -> i32 {
        self.glide.map_or(0, |(t, from)| ((from - self.f.r.left) as f32 * (1.0 - way(t.elapsed().as_millis() as f32, from < self.f.r.left))).round() as i32)
    }
    /// The part of the screen the window covers. On the way a little more, as far as the gaps go.
    fn client(&self) -> RECT {
        let r = self.f.r;
        if self.glide.is_none() {
            return r;
        }
        let o = self.off();
        RECT { left: r.left + o - PAD, right: r.right + o + PAD, ..r }
    }
    /// The taskbar as it was just seen (`cap`, the whole button). True when it looks different.
    fn see(&mut self, cap: &[u32], symbol: u32) -> bool {
        let r = self.f.r;
        let Some((new, raw)) = Ground::read(cap, &self.mine, (r.right - r.left, r.bottom - r.top), symbol, (r.left, r.top)) else { return false };
        // uneven colours count when they are still the same the next time: a picture seen through
        // it, nothing that slides past
        let sure = even(&raw[0]) && even(&raw[1]);
        let raw = raw.concat();
        if !sure && self.odd != raw {
            self.odd = raw;
            return false;
        }
        self.odd = raw;
        if self.ground.as_ref().is_some_and(|g| g.like(&new)) {
            return false;
        }
        self.ground = Some(new);
        true
    }
}
const PAD: i32 = 6;

/// The taskbar behind the symbol, made from what is seen left and right of it.
#[derive(Clone, PartialEq, Debug)]
struct Ground {
    /// the colours of these two columns, from top to bottom
    v: [Vec<[f32; 3]>; 2],
    /// where on the screen they are
    x: [f32; 2],
    top: i32,
    /// how grainy it is
    grain: f32,
}
/// Half the side of what is painted over, as a share of the height: Windows' symbol takes 0.22 to 0.25.
const HIDE: f32 = 0.26;
/// and as many pixels more to its soft edge
const SOFT: f32 = 2.0;

impl Ground {
    /// `mine`: what the own window adds to the picture. Also returns the colours as they were seen.
    fn read(cap: &[u32], mine: &[u32], (w, h): (i32, i32), symbol: u32, at: (i32, i32)) -> Option<(Ground, [Vec<u32>; 2])> {
        let half = (h as f32 * HIDE + SOFT).max(symbol as f32 / 2.0);
        let mid = w as f32 / 2.0;
        let x = [((mid - half).floor() as i32 - 2).max(0), ((mid + half).ceil() as i32).min(w - 2)];
        if w < 8 || h < 8 || x[1] <= x[0] + 2 || cap.len() < (w * h) as usize || !(mine.is_empty() || mine.len() == cap.len()) {
            return None;
        }
        let mut raw = [Vec::new(), Vec::new()];
        let mut v = [Vec::new(), Vec::new()];
        let mut grain = 0.0;
        for k in 0..2 {
            let mut seen: Vec<Option<[f32; 3]>> = (0..h)
                .map(|y| {
                    let c: Vec<[f32; 3]> = (0..2).map(|i| (y * w + x[k] + i) as usize).filter_map(|i| under(cap[i], mine.get(i).copied().unwrap_or(0))).collect();
                    (!c.is_empty()).then(|| [0, 1, 2].map(|j| c.iter().map(|c| c[j]).sum::<f32>() / c.len() as f32))
                })
                .collect();
            if seen.iter().flatten().count() * 2 < h as usize {
                return None;
            }
            // hidden by the own symbol: like the next one
            for y in 1..seen.len() {
                seen[y] = seen[y].or(seen[y - 1]);
            }
            for y in (1..seen.len()).rev() {
                seen[y - 1] = seen[y - 1].or(seen[y]);
            }
            let c: Vec<[f32; 3]> = seen.into_iter().flatten().collect();
            // the edge line at the top and bottom stays out of it
            let (lo, hi) = (2, c.len() - 2);
            v[k] = (0..c.len())
                .map(|y| {
                    let (a, b) = (y.saturating_sub(3).max(lo).min(hi - 1), (y + 4).clamp(lo + 1, hi));
                    [0, 1, 2].map(|j| c[a..b].iter().map(|c| c[j]).sum::<f32>() / (b - a) as f32)
                })
                .collect::<Vec<_>>();
            grain += (lo..hi).map(|y| (c[y][1] - v[k][y][1]).abs()).sum::<f32>() / (hi - lo) as f32 / 2.0;
            raw[k] = c.iter().map(|c| rgb(*c)).collect();
        }
        // the mean of two neighbours is calmer than each of them
        Some((Ground { v, x: x.map(|x| (at.0 + x + 1) as f32), top: at.1, grain: (grain * 1.4).min(3.0) }, raw))
    }
    /// Its colour at this place of the screen; a little way beyond as well, for a button on its way.
    fn at(&self, x: i32, y: i32) -> u32 {
        let i = ((y - self.top).max(0) as usize).min(self.v[0].len() - 1);
        let t = ((x as f32 + 0.5 - self.x[0]) / (self.x[1] - self.x[0])).clamp(-1.0, 2.0);
        // the same grain at the same place, whenever it is drawn
        let n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
        let n = (n ^ n >> 15).wrapping_mul(0x2C1B_3C6D);
        let n = ((n ^ n >> 12) & 1023) as f32 / 511.5 - 1.0;
        rgb([0, 1, 2].map(|j| self.v[0][i][j] * (1.0 - t) + self.v[1][i][j] * t + n * self.grain * 2.0))
    }
    /// The difference is not worth a new picture.
    fn like(&self, o: &Ground) -> bool {
        self.x == o.x && self.top == o.top && self.v[0].len() == o.v[0].len() && (self.grain - o.grain).abs() < 0.5 && self.v.iter().flatten().zip(o.v.iter().flatten()).all(|(a, b)| (0..3).all(|j| (a[j] - b[j]).abs() < 1.0))
    }
}
/// What is seen behind the own window, unless that hides it.
fn under(seen: u32, mine: u32) -> Option<[f32; 3]> {
    let a = mine >> 24;
    (a < 170).then(|| [16, 8, 0].map(|s| (((seen >> s & 255) as f32 - (mine >> s & 255) as f32) * 255.0 / (255 - a) as f32).clamp(0.0, 255.0)))
}
fn rgb(c: [f32; 3]) -> u32 {
    c.iter().fold(0, |o, v| o << 8 | (v + 0.5).clamp(0.0, 255.0) as u32)
}

/// How the button of Windows slides, as measured: milliseconds after its invisible window jumped,
/// and the share of the way. To the right a program was closed, which fades out first.
fn way(ms: f32, right: bool) -> f32 {
    const W: [(f32, f32); 12] = [(20.0, 0.0), (45.0, 0.05), (68.0, 0.13), (81.0, 0.2), (90.0, 0.33), (95.0, 0.45), (106.0, 0.6), (123.0, 0.73), (151.0, 0.87), (181.0, 0.94), (235.0, 0.98), (WAY, 1.0)];
    let ms = if right { ms - FADE } else { ms };
    let i = W.iter().position(|w| w.0 > ms).unwrap_or(W.len());
    match i {
        0 => 0.0,
        12 => 1.0,
        i => W[i - 1].1 + (W[i].1 - W[i - 1].1) * (ms - W[i - 1].0) / (W[i].0 - W[i - 1].0),
    }
}
const WAY: f32 = 290.0;
const FADE: f32 = 168.0;
/// after that the taskbar rests, and its colours can be read
const REST: u32 = 650;

#[derive(PartialEq, Clone)]
struct Drawn {
    size: (i32, i32),
    t: i32,
    hover: bool,
    down: bool,
    color: u32,
    look: u64,
    light: bool,
    /// its corner on the screen, and what is behind it
    x: i32,
    y: i32,
    ground: Option<Ground>,
}

struct State {
    look: Arc<Mutex<Look>>,
    now: Look,
    look_no: u64,
    found: Arc<Mutex<Vec<Found>>>,
    ask: Sender<()>,
    v: Vec<Button>,
    /// turned so far, less than a notch
    wheel: i32,
    /// where the pointer was a moment ago
    mouse: (i32, i32),
    created: u32,
    light: bool,
    hooks: Vec<HWINEVENTHOOK>,
    explorer: u32,
    /// taskbars there should be a button on, and how often one was missing
    bars: (usize, u32),
    /// something slid along the taskbar last
    moved: Option<Instant>,
    /// the taskbar is watched closely until then, and its colours have kept changing since
    until: Instant,
    busy: Option<Instant>,
}

thread_local!(static ST: std::cell::RefCell<Option<State>> = const { std::cell::RefCell::new(None) });

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    ST.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn windows_thread(look: Arc<Mutex<Look>>, found: Arc<Mutex<Vec<Found>>>, ask: Sender<()>) {
    unsafe {
        ui::register(w!("GimboStartControl"), Some(control), false);
        ui::register(w!("GimboStartButton"), Some(button), false);
        let created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let now = look.lock().unwrap().clone();
        ST.with(|s| *s.borrow_mut() = Some(State { look, now, look_no: 0, found, ask, v: Vec::new(), wheel: 0, mouse: pointer(), created, light: util::light_taskbar(), hooks: Vec::new(), explorer: 0, bars: (0, 0), moved: None, until: Instant::now(), busy: None }));
        let Ok(h) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("GimboStartControl"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None) else {
            util::log("taskbar: no control window");
            return;
        };
        // the Explorer has fewer rights than a copy run as administrator
        let _ = ChangeWindowMessageFilterEx(h, created, MSGFLT_ALLOW, None);
        CONTROL.store(h.0 as isize, Relaxed);
        // what was changed until now nobody could tell it
        tell(WM_LOOK);
        SetTimer(Some(h), T_SLOW, 5000, None);
        SetTimer(Some(h), T_LOOK, CALM, None);
        with(|s| s.listen());
        with(|s| s.ask.send(()));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        CONTROL.store(0, Relaxed);
    }
}

unsafe extern "system" fn event(_: HWINEVENTHOOK, ev: u32, h: HWND, obj: i32, _: i32, _: u32, _: u32) {
    unsafe {
        let c = hw(CONTROL.load(Relaxed));
        if ev == EVENT_SYSTEM_FOREGROUND {
            SetTimer(Some(c), T_BACK, 250, None);
            watch(c, 800, false);
        } else if matches!(ev, EVENT_SYSTEM_MOVESIZESTART | EVENT_SYSTEM_MOVESIZEEND | EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND) {
            // a window is seen through the taskbar
            watch(c, if ev == EVENT_SYSTEM_MOVESIZESTART { 20_000 } else { 800 }, ev == EVENT_SYSTEM_MOVESIZEEND);
        } else if matches!(ev, EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE) {
            // the same without a word: only windows that stand for themselves and are not tiny
            let mut r = RECT::default();
            if obj == OBJID_WINDOW.0 && GetAncestor(h, GA_ROOT) == h && !is_button(h) && GetWindowRect(h, &mut r).is_ok() && (r.right - r.left).min(r.bottom - r.top) >= 40 {
                watch(c, 600, false);
            }
        } else if ev == EVENT_OBJECT_LOCATIONCHANGE && obj == OBJID_WINDOW.0 && matches!(class(h).as_str(), "Start" | "ReBarWindow32" | "MSTaskSwWClass" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            // at once by the cheap way, exactly a moment later
            slide_along(c);
            SetTimer(Some(c), T_MOVE, if with(|s| s.rests()) == Some(false) { REST + 50 } else { 120 }, None);
        } else if ev == EVENT_OBJECT_REORDER && matches!(class(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            with(|s| s.raise());
        }
    }
}

/// How often the colours of the taskbar are looked at, in milliseconds: usually, when they are
/// about to change, and when they never stop doing so (a film behind it).
const CALM: u32 = 1000;
const CLOSE: u32 = 40;
const LONG: u32 = 150;

/// The hand moved the pointer on the button, none of whose keys is pressed: from here it may rest.
fn came(aim: &mut Option<(i32, i32)>, p: (i32, i32), pressed: bool) -> bool {
    if pressed {
        *aim = None;
    }
    let yes = aim.is_some_and(|q| away(q, p));
    if yes {
        *aim = Some(p);
    }
    yes
}

/// The colours of the taskbar are likely to change now. `end`: what kept changing them is over.
fn watch(c: HWND, ms: u64, end: bool) {
    let any = with(|s| {
        s.until = until(s.until, Instant::now() + std::time::Duration::from_millis(ms), end);
        !s.v.is_empty()
    });
    if any == Some(true) {
        unsafe { SetTimer(Some(c), T_LOOK, CLOSE, None) };
    }
}
/// Something short does not cut off what lasts longer.
fn until(was: Instant, new: Instant, end: bool) -> Instant {
    if end { new } else { was.max(new) }
}
fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}
/// The hand moved it, more than one that rests does.
fn away(a: (i32, i32), b: (i32, i32)) -> bool {
    (a.0 - b.0).abs().max((a.1 - b.1).abs()) > 2
}
/// Whole notches of the wheel; what is left counts on, but not in the other direction.
fn notches(rest: &mut i32, d: i32) -> i32 {
    if rest.signum() * d.signum() < 0 {
        *rest = 0;
    }
    *rest += d;
    let n = *rest / 120;
    *rest -= n * 120;
    n.clamp(-10, 10)
}
/// Keys do not get past a program with more rights in front; the taskbar takes the same as a message.
fn volume(tray: isize, up: bool) {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        let open = pid == 0 || OpenProcess(PROCESS_QUERY_INFORMATION, false, pid).map(|h| CloseHandle(h)).is_ok();
        if open {
            let key = if up { VK_VOLUME_UP } else { VK_VOLUME_DOWN };
            crate::hook::send(&[(key, false), (key, true)]);
        } else {
            // APPCOMMAND_VOLUME_UP and _DOWN
            let what: isize = if up { 10 } else { 9 };
            let _ = PostMessageW(Some(hw(tray)), WM_APPCOMMAND, WPARAM(tray as usize), LPARAM(what << 16));
        }
    }
}

/// Follows the button of Windows, and sees to it that the way is gone to its end.
fn slide_along(c: HWND) {
    if with(|s| s.follow()) == Some(true) {
        unsafe {
            SetTimer(Some(c), T_GLIDE, 10, None);
            SetTimer(Some(c), T_BACK, REST + 50, None);
        }
    }
}

impl State {
    /// Listens to windows of the Explorer moving, and to the window in front changing.
    fn listen(&mut self) {
        unsafe {
            let mut pid = 0;
            if let Ok(t) = FindWindowW(w!("Shell_TrayWnd"), None) {
                GetWindowThreadProcessId(t, Some(&mut pid));
            }
            if pid == self.explorer && !self.hooks.is_empty() {
                return;
            }
            for h in self.hooks.drain(..) {
                let _ = UnhookWinEvent(h);
            }
            self.explorer = pid;
            if pid != 0 {
                self.hooks.push(SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(event), pid, 0, WINEVENT_OUTOFCONTEXT));
                self.hooks.push(SetWinEventHook(EVENT_OBJECT_REORDER, EVENT_OBJECT_REORDER, None, Some(event), pid, 0, WINEVENT_OUTOFCONTEXT));
            }
            self.hooks.push(SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS));
            self.hooks.push(SetWinEventHook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND, None, Some(event), 0, 0, WINEVENT_OUTOFCONTEXT));
            self.hooks.push(SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE, None, Some(event), 0, 0, WINEVENT_OUTOFCONTEXT));
            self.hooks.push(SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, None, Some(event), 0, 0, WINEVENT_OUTOFCONTEXT));
        }
    }

    /// Moves the windows along with the invisible one of Windows, keeping their exact offset.
    /// True when one of them is on its way.
    fn follow(&mut self) -> bool {
        let slides = ui::animations();
        let mut any = false;
        for b in &mut self.v {
            if let Some(q) = quick(hw(b.f.tray)) {
                let d = q.left - b.f.at.unwrap_or(b.f.r.left);
                if d.abs() > 2 {
                    let at = b.f.r.left + b.off();
                    b.f.r.left += d;
                    b.f.r.right += d;
                    b.f.at = Some(q.left);
                    // the menu asks there, and so does the next look at all of them
                    for f in self.found.lock().unwrap().iter_mut().filter(|f| f.tray == b.f.tray) {
                        *f = b.f;
                    }
                    // a taskbar that moves as a whole takes the button along
                    b.glide = (slides && d.abs() < 400).then(|| (Instant::now(), at));
                    any = true;
                    place(b);
                }
            }
        }
        if any {
            self.moved = Some(Instant::now());
            for i in 0..self.v.len() {
                self.draw(i);
            }
        }
        any
    }

    /// The next step of buttons on their way; true while there is one.
    fn glide(&mut self) -> bool {
        let mut more = false;
        for i in 0..self.v.len() {
            let b = &mut self.v[i];
            let Some((t, from)) = b.glide else { continue };
            if t.elapsed().as_millis() as f32 > WAY + if from < b.f.r.left { FADE } else { 0.0 } {
                b.glide = None;
            }
            more |= b.glide.is_some();
            place(b);
            self.draw(i);
        }
        more
    }

    /// The Explorer put one of its windows over a button: back to the top. Windows of other
    /// programs stay where they are, or two would push each other away for ever.
    fn raise(&mut self) {
        unsafe {
            for b in &self.v {
                let (mut mine, mut above) = (RECT::default(), GetWindow(b.h, GW_HWNDPREV));
                let _ = GetWindowRect(b.h, &mut mine);
                for _ in 0..40 {
                    let Ok(h) = above else { break };
                    let (mut pid, mut r, mut both) = (0, RECT::default(), RECT::default());
                    GetWindowThreadProcessId(h, Some(&mut pid));
                    if pid == self.explorer && IsWindowVisible(h).as_bool() && GetWindowRect(h, &mut r).is_ok() && IntersectRect(&mut both, &mine, &r).as_bool() {
                        let _ = SetWindowPos(b.h, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
                        break;
                    }
                    above = GetWindow(h, GW_HWNDPREV);
                }
            }
        }
    }

    fn sync(&mut self) {
        let found: Vec<Found> = if self.now.on { self.found.lock().unwrap().clone() } else { Vec::new() };
        let main = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.map(|h| h.0 as isize).unwrap_or(0);
        let want: Vec<Found> = found.into_iter().filter(|f| self.now.all || f.tray == main).collect();
        unsafe {
            self.v.retain(|b| {
                let keep = want.iter().any(|f| f.tray == b.f.tray) && IsWindow(Some(b.h)).as_bool();
                if !keep && IsWindow(Some(b.h)).as_bool() {
                    let _ = DestroyWindow(b.h);
                }
                keep
            });
        }
        let rests = self.rests();
        for f in want {
            match self.v.iter_mut().find(|b| b.f.tray == f.tray) {
                Some(b) => {
                    if quick(hw(f.tray)).is_some_and(|q| too_early(&f, q.left, rests)) {
                        // measured before it moved on or on the way: another look once it rests
                        for x in self.found.lock().unwrap().iter_mut().filter(|x| x.tray == f.tray) {
                            *x = b.f;
                        }
                        unsafe { SetTimer(Some(hw(CONTROL.load(Relaxed))), T_MOVE, REST + 50, None) };
                        continue;
                    }
                    if b.f != f {
                        if let Some(g) = &mut b.glide {
                            // the exact place is known now: the same way, ending there
                            g.1 += f.r.left - b.f.r.left;
                        }
                        b.f = f;
                        place(b);
                    }
                }
                None => {
                    if quick(hw(f.tray)).is_some_and(|q| too_early(&f, q.left, false)) {
                        unsafe { SetTimer(Some(hw(CONTROL.load(Relaxed))), T_MOVE, REST + 50, None) };
                    }
                    if let Some(h) = make(&f) {
                        let mut b = Button::new(h, f);
                        // before it is seen: nothing of its own is in the picture yet
                        sample(&mut b, self.now.symbol(f.r.bottom - f.r.top));
                        // a pointer that waits here already did not come to it
                        self.mouse = pointer();
                        place(&mut b);
                        self.v.push(b);
                        unsafe { SetTimer(Some(hw(CONTROL.load(Relaxed))), T_LOOK, CLOSE, None) };
                    }
                }
            }
        }
        *OURS.lock().unwrap() = self.v.iter().map(|b| b.f.tray).collect();
        self.draw_all();
    }

    /// The taskbar has not moved for a while.
    fn rests(&self) -> bool {
        self.moved.is_none_or(|t| t.elapsed().as_millis() >= REST as u128)
    }
    fn draw_all(&mut self) {
        self.look();
        for i in 0..self.v.len() {
            self.draw(i);
        }
    }
    /// Looks at the colours of the taskbar; true when they changed.
    fn look(&mut self) -> bool {
        // what slides past would be taken for the colour of the taskbar, and an open menu throws its
        // shadow on it, which would then count twice
        if !self.rests() || OPEN.load(Relaxed) {
            return false;
        }
        let mut any = false;
        for b in &mut self.v {
            // what was just drawn may not be on the screen yet
            if b.glide.is_none() && b.t.fract() == 0.0 && (b.mine.is_empty() || b.since.elapsed().as_millis() >= 60) {
                any |= sample(b, self.now.symbol(b.f.r.bottom - b.f.r.top));
            }
        }
        any
    }
    /// One look, and how long to wait for the next one.
    fn watch(&mut self) -> u32 {
        let now = Instant::now();
        if self.look() {
            for i in 0..self.v.len() {
                self.draw(i);
            }
            self.busy.get_or_insert(now);
            self.until = self.until.max(now + std::time::Duration::from_millis(600));
        }
        if now >= self.until {
            self.busy = None;
            return CALM;
        }
        if self.busy.is_some_and(|b| now - b > std::time::Duration::from_secs(5)) { LONG } else { CLOSE }
    }

    fn goal(&self, b: &Button) -> f32 {
        if OPEN.load(Relaxed) || b.down {
            2.0
        } else if b.hover {
            1.0
        } else {
            0.0
        }
    }

    /// Next step towards the state wanted; true while there is a way to go.
    fn animate(&mut self) -> bool {
        let mut more = false;
        for i in 0..self.v.len() {
            let g = self.goal(&self.v[i]);
            let b = &mut self.v[i];
            if b.t != g {
                let step = if self.now.motion { 0.14 } else { 2.0 };
                b.t += (g - b.t).clamp(-step, step);
                if (g - b.t).abs() < 0.01 {
                    b.t = g;
                }
                more |= b.t != g;
            }
            self.draw(i);
        }
        more
    }

    fn draw(&mut self, i: usize) {
        let b = &mut self.v[i];
        let r = b.client();
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w < 4 || h < 4 {
            return;
        }
        let color = self.now.color.unwrap_or(if self.light { 0x1B1B1B } else { 0xFFFFFF });
        // a picture has three states and nothing in between
        let t = if self.now.style == Style::Image { b.t.round() } else { b.t };
        let d = Drawn { size: (w, h), t: (t * 100.0) as i32, hover: b.hover, down: b.down, color, look: self.look_no, light: self.light, x: r.left, y: r.top, ground: b.ground.clone() };
        if b.drawn.as_ref() == Some(&d) {
            return;
        }
        let Some(mut s) = Surface::new(w, h) else { return };
        paint(s.px(), r, b, &self.now, color, self.light);
        unsafe {
            let size = SIZE { cx: w, cy: h };
            let zero = POINT::default();
            let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            if UpdateLayeredWindow(b.h, None, None, Some(&size), Some(s.dc), Some(&zero), COLORREF(0), Some(&bf), ULW_ALPHA).is_ok() {
                b.drawn = Some(d);
                b.mine = s.px().to_vec();
                b.since = Instant::now();
            }
        }
    }
}

fn make(f: &Found) -> Option<HWND> {
    unsafe {
        let r = f.r;
        let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("GimboStartButton"), w!("Gimbo Start"), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, None, None).ok()?;
        // as a child it moves, hides and stays on top together with the taskbar
        SetWindowLongPtrW(h, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS).0 as isize);
        if SetParent(h, Some(hw(f.tray))).is_err() {
            util::log("taskbar: the Explorer does not take the button");
            let _ = DestroyWindow(h);
            return None;
        }
        Some(h)
    }
}

fn place(b: &mut Button) {
    unsafe {
        let mut t = RECT::default();
        if GetWindowRect(hw(b.f.tray), &mut t).is_err() {
            return;
        }
        let r = b.client();
        let _ = SetWindowPos(b.h, Some(HWND_TOP), r.left - t.left, r.top - t.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_ASYNCWINDOWPOS);
    }
}

/// Reads the taskbar's colours beside the symbol, unless something lies over it there.
fn sample(b: &mut Button, symbol: u32) -> bool {
    unsafe {
        let r = b.f.r;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        for (x, y) in [(r.left + 1, r.top + 1), (r.left + 1, r.bottom - 2), (r.left + w / 2, r.top + h / 2), (r.right - 2, r.top + 1), (r.right - 2, r.bottom - 2)] {
            if GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) != hw(b.f.tray) {
                return false;
            }
        }
        // the same shadow from a menu of Windows
        let above = GetAncestor(WindowFromPoint(POINT { x: r.left + w / 2, y: r.top - 16 }), GA_ROOT);
        if !b.mine.is_empty() && above != hw(b.f.tray) && !above.is_invalid() && GetWindowLongPtrW(above, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
            // but one that stays there would hold it up for ever
            if b.covered.get_or_insert_with(Instant::now).elapsed().as_secs() < 30 {
                return false;
            }
        } else {
            b.covered = None;
        }
        let Some(mut s) = Surface::new(w, h) else { return false };
        let dc = GetDC(None);
        let ok = BitBlt(s.dc, 0, 0, w, h, Some(dc), r.left, r.top, SRCCOPY).is_ok();
        ReleaseDC(None, dc);
        ok && b.see(s.px(), symbol)
    }
}

/// Is that a taskbar, or something lying on it? A taskbar has no sudden change from one line to
/// the next, apart from its edge.
fn even(px: &[u32]) -> bool {
    let far = |a: u32, b: u32| [0, 8, 16].iter().any(|s| (a >> s & 255).abs_diff(b >> s & 255) > 28);
    px.len() < 8 || px[2..px.len() - 2].windows(2).all(|p| !far(p[0], p[1]))
}

/// Windows' own highlight under the pointer: how much of white, and of white or black at its edge.
fn highlight(light: bool, down: bool) -> (f32, (u32, f32)) {
    match (light, down) {
        (false, false) => (0.055, (0xFFFFFF, 0.03)),
        (false, true) => (0.035, (0xFFFFFF, 0.03)),
        (true, false) => (0.55, (0, 0.06)),
        (true, true) => (0.3, (0, 0.05)),
    }
}

/// `at`: where on the screen the window is. Every pixel gets a trace of something, or clicks there
/// would go to the button of Windows.
fn paint(px: &mut [u32], at: RECT, b: &Button, look: &Look, color: u32, light: bool) {
    let (w, h) = (at.right - at.left, at.bottom - at.top);
    let plain = if light { 0xEEEEEEu32 } else { 0x202020 };
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    // on its way it is not known to the pixel where the symbol of Windows is
    let hide = (h as f32 * HIDE + if b.glide.is_some() { w as f32 / 2.0 - h as f32 * HIDE - SOFT } else { 0.0 }, h as f32 * HIDE);
    let soft = |d: f32, half: f32| (1.0 - (d - half) / SOFT).clamp(0.0, 1.0);
    for y in 0..h {
        for x in 0..w {
            let a = soft((x as f32 + 0.5 - cx).abs(), hide.0) * soft((y as f32 + 0.5 - cy).abs(), hide.1);
            let c = b.ground.as_ref().map_or(plain, |g| g.at(at.left + x, at.top + y));
            px[(y * w + x) as usize] = symbol::over(1 << 24, symbol::premul(c, a));
        }
    }
    if b.hover || b.t > 1.4 {
        // as large as those of the programs beside it
        let k = h as f32 / 32.0;
        let inset = if h >= 40 { 4.0 * (k / 1.5).max(1.0).round() } else { 2.0 };
        let half = (((b.f.r.right - b.f.r.left) as f32 / 2.0 - 1.5).max(4.0).floor() + cx.fract(), cy - inset);
        let rad = 4.0f32.min(half.0).min(half.1);
        let (fill, edge) = highlight(light, b.down);
        for y in 0..h {
            for x in 0..w {
                let q = ((x as f32 + 0.5 - cx).abs() - half.0 + rad, (y as f32 + 0.5 - cy).abs() - half.1 + rad);
                let d = q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - rad;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let i = (y * w + x) as usize;
                    px[i] = symbol::over(px[i], symbol::premul(0xFFFFFF, fill * cov));
                    let line = cov * (1.5 + d).clamp(0.0, 1.0);
                    px[i] = symbol::over(px[i], symbol::premul(edge.0, edge.1 * line));
                }
            }
        }
    }
    let n = look.symbol(h);
    let img = match &look.picture {
        Some(p) if look.style == Style::Image => symbol::from_picture(p, b.t.round() as u32, n),
        _ => symbol::render(look.style, b.t, n, color),
    };
    let (ox, oy) = ((cx - n as f32 / 2.0).round() as i32, (cy - n as f32 / 2.0).round() as i32);
    for y in 0..n as i32 {
        for x in 0..n as i32 {
            let (tx, ty) = (x + ox, y + oy);
            if tx >= 0 && ty >= 0 && tx < w && ty < h {
                let i = (ty * w + tx) as usize;
                px[i] = symbol::over(px[i], img.px[(y * n as i32 + x) as usize]);
            }
        }
    }
}

/// How much of the button's height the symbol takes.
pub fn share(s: Size) -> f32 {
    match s {
        Size::Small => 0.42,
        Size::Medium => 0.52,
        Size::Large => 0.66,
    }
}
/// Side of the symbol in pixels. A picture close to that size is shown as it is, unscaled and sharp.
pub fn symbol_px(h: i32, share: f32, pic: Option<&Img>) -> u32 {
    let n = (h as f32 * share).round().max(8.0);
    if let Some(p) = pic {
        let own = symbol::cell(p);
        if (own as f32 - n).abs() <= n * 0.25 && own as i32 <= h {
            return own;
        }
    }
    n as u32
}

unsafe extern "system" fn control(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_LOOK => {
                with(|s| {
                    let n = s.look.lock().unwrap().clone();
                    s.now = n;
                    s.look_no += 1;
                    s.sync();
                });
            }
            WM_FOUND => {
                with(|s| s.sync());
            }
            WM_OPEN => {
                if with(|s| {
                    // open already: pointing has nothing left to do, not after closing either
                    if OPEN.load(Relaxed) {
                        s.v.iter_mut().for_each(|b| b.aim = None);
                    }
                    s.animate()
                }) == Some(true) {
                    SetTimer(Some(h), T_MOVE + 10, 15, None);
                }
            }
            WM_BACK => {
                SetTimer(Some(h), T_BACK, 400, None);
            }
            WM_SEEK => {
                with(|s| {
                    s.bars = (0, 0);
                    s.ask.send(())
                });
            }
            WM_TIMER => match w.0 {
                T_MOVE => {
                    let _ = KillTimer(Some(h), T_MOVE);
                    with(|s| s.ask.send(()));
                }
                T_GLIDE => {
                    if with(|s| s.glide()) != Some(true) {
                        let _ = KillTimer(Some(h), T_GLIDE);
                    }
                }
                T_LOOK => {
                    match with(|s| {
                        s.mouse = pointer();
                        (!s.v.is_empty()).then(|| s.watch())
                    }) {
                        Some(Some(n)) => {
                            SetTimer(Some(h), T_LOOK, n, None);
                        }
                        // nothing to look at until there is a button again
                        Some(None) => {
                            let _ = KillTimer(Some(h), T_LOOK);
                        }
                        None => {}
                    }
                }
                T_BACK => {
                    let _ = KillTimer(Some(h), T_BACK);
                    let left = with(|s| {
                        s.light = util::light_taskbar();
                        s.draw_all();
                        s.moved.map_or(0, |t| (REST as u128).saturating_sub(t.elapsed().as_millis()))
                    });
                    // too early to look at the colours: once more when it rests
                    if let Some(n) = left.filter(|n| *n > 0) {
                        SetTimer(Some(h), T_BACK, n as u32 + 20, None);
                    }
                }
                // whatever no message came for: a wallpaper change, a taskbar that was late
                T_SLOW => {
                    with(|s| s.listen());
                    slide_along(h);
                    with(|s| {
                        s.raise();
                        s.draw_all();
                        let n = if !s.now.on { 0 } else if s.now.all { trays().len() } else { 1 };
                        if look_again(&mut s.bars, n, s.v.len(), s.v.iter().all(|b| b.f.exact)) {
                            let _ = s.ask.send(());
                        }
                    });
                }
                _ => {
                    if with(|s| s.animate()) != Some(true) {
                        let _ = KillTimer(Some(h), w.0);
                    }
                }
            },
            WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED | WM_THEMECHANGED => {
                SetTimer(Some(h), T_BACK, 400, None);
                SetTimer(Some(h), T_MOVE, 500, None);
                watch(h, 3000, false);
            }
            WM_CLOSE => {
                with(|s| {
                    for b in s.v.drain(..) {
                        let _ = DestroyWindow(b.h);
                    }
                    for k in s.hooks.drain(..) {
                        let _ = UnhookWinEvent(k);
                    }
                });
                let _ = DestroyWindow(h);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ if m != 0 && with(|s| s.created == m) == Some(true) => {
                // the Explorer started anew: its old windows and ours in them are gone
                // (or only the scaling changed, then they are still there)
                with(|s| {
                    for b in s.v.drain(..) {
                        if IsWindow(Some(b.h)).as_bool() {
                            let _ = DestroyWindow(b.h);
                        }
                    }
                    s.listen();
                });
                SetTimer(Some(h), T_MOVE, 700, None);
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

unsafe extern "system" fn button(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let c = Some(hw(CONTROL.load(Relaxed)));
        let set = |f: &dyn Fn(&mut Button)| {
            with(|s| {
                if let Some(b) = s.v.iter_mut().find(|b| b.h == h) {
                    f(b);
                }
            });
            let _ = PostMessageW(c, WM_OPEN, WPARAM(0), LPARAM(0));
        };
        let click = |k: Click| {
            let tray = with(|s| s.v.iter().find(|b| b.h == h).map(|b| b.f.tray)).flatten().unwrap_or(0);
            let _ = PostMessageW(Some(hw(MAIN.load(Relaxed))), MSG_CLICK.load(Relaxed) as u32, WPARAM(k as usize), LPARAM(tray));
        };
        match m {
            // the taskbar must not take the focus from the menu
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                if with(|s| s.v.iter().any(|b| b.h == h && !b.hover)) == Some(true) {
                    set(&|b| b.hover = true);
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 });
                    // once for every time the pointer comes: a menu closed below it stays closed
                    with(|s| {
                        let (from, on) = (s.mouse, s.now.hover.is_some() && !OPEN.load(Relaxed));
                        if let Some(b) = s.v.iter_mut().find(|b| b.h == h) {
                            b.aim = on.then_some(from);
                        }
                    });
                }
                // Only the hand counts, not a button that slid under the pointer; and it has to rest
                let (p, pressed) = (pointer(), w.0 & 0x13 != 0);
                let wait = with(|s| {
                    let b = s.v.iter_mut().find(|b| b.h == h)?;
                    if came(&mut b.aim, p, pressed) { s.now.hover } else { None }
                })
                .flatten();
                if let Some(ms) = wait {
                    SetTimer(Some(h), T_POINT, ms, None);
                } else if pressed {
                    let _ = KillTimer(Some(h), T_POINT);
                }
            }
            WM_MOUSELEAVE => {
                let _ = KillTimer(Some(h), T_POINT);
                with(|s| (s.wheel, s.mouse) = (0, pointer()));
                set(&|b| {
                    b.hover = false;
                    b.down = false;
                    b.aim = None;
                });
            }
            WM_TIMER if w.0 == T_POINT => {
                let _ = KillTimer(Some(h), T_POINT);
                let waits = with(|s| s.v.iter_mut().find(|b| b.h == h).and_then(|b| b.aim.take())).flatten().is_some();
                let mut p = POINT::default();
                let there = waits && GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == h;
                if there && !OPEN.load(Relaxed) {
                    click(Click::Hover);
                }
            }
            WM_MOUSEWHEEL if with(|s| s.now.wheel) == Some(true) => {
                // fine wheels send parts of a notch
                let (n, tray) = with(|s| (notches(&mut s.wheel, (w.0 >> 16) as u16 as i16 as i32), s.v.iter().find(|b| b.h == h).map_or(0, |b| b.f.tray))).unwrap_or((0, 0));
                for _ in 0..n.abs() {
                    volume(tray, n > 0);
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let _ = KillTimer(Some(h), T_POINT);
                set(&|b| (b.down, b.aim) = (true, None));
            }
            WM_LBUTTONUP => {
                let was = with(|s| s.v.iter().any(|b| b.h == h && b.down)) == Some(true);
                set(&|b| b.down = false);
                if was {
                    click(Click::Left);
                }
            }
            WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                let _ = KillTimer(Some(h), T_POINT);
                set(&|b| b.aim = None);
            }
            WM_RBUTTONUP => click(if w.0 & 0x4 != 0 { Click::ShiftRight } else { Click::Right }),
            WM_MBUTTONUP => click(Click::Middle),
            WM_CONTEXTMENU => {}
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(None, IDC_ARROW).ok());
                return LRESULT(1);
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

/// `--check`: what the program sees of the taskbar.
pub fn report() -> String {
    let mut s = String::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let e = Eyes::new().ok();
    for t in trays() {
        s += &format!("{} {:?}\n  quick {:?}\n  exact {:?}\n", class(t), t.0, quick(t), e.as_ref().and_then(|e| e.start_button(t)));
    }
    s
}

/// A taskbar without our button may have been late: ask for a minute, then only when something
/// changed. Without any button at all, always. The same while the place is known only about (`sure`).
fn look_again(bars: &mut (usize, u32), want: usize, have: usize, sure: bool) -> bool {
    if want != bars.0 || have >= want && sure {
        *bars = (want, 0);
    }
    if have == 0 || have >= want && sure {
        return have < want;
    }
    bars.1 += 1;
    bars.1 <= 12
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_late_taskbar_gets_its_button() {
        let mut b = (0, 0);
        assert!((0..50).all(|_| look_again(&mut b, 2, 0, true)));
        assert_eq!((0..50).filter(|_| look_again(&mut b, 2, 1, true)).count(), 12);
        assert!(!look_again(&mut b, 2, 2, true) && look_again(&mut b, 2, 1, true));
        assert!(!look_again(&mut b, 0, 0, true) && look_again(&mut b, 3, 1, true));
        // all there, but one of them only about where it belongs
        assert_eq!((0..50).filter(|_| look_again(&mut b, 2, 2, false)).count(), 12);
        assert!(!look_again(&mut b, 2, 2, true) && look_again(&mut b, 2, 2, false));
    }
    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }
    #[test]
    fn wheel_and_pointer() {
        let mut r = 0;
        // fine steps add up, the other direction starts anew
        assert_eq!([60, 60, 30, -120, 240, -30, -90].map(|d| notches(&mut r, d)), [0, 1, 0, -1, 2, 0, -1]);
        assert_eq!(notches(&mut r, 32767), 10);
        assert!(!away((5, 5), (5, 5)) && !away((5, 5), (7, 3)) && away((5, 5), (8, 5)) && away((5, 5), (5, 1)));
        // at rest nothing, moved: yes, and again only after more of it; a press ends it
        let mut aim = Some((5, 5));
        assert_eq!([((6, 5), false), ((20, 5), false), ((20, 5), false), ((30, 5), false), ((40, 5), true), ((60, 5), false)].map(|(p, d)| came(&mut aim, p, d)), [false, true, false, true, false, false]);
        let (t, s) = (Instant::now(), std::time::Duration::from_secs(1));
        assert_eq!([until(t + 20 * s, t + s, false), until(t, t + s, false), until(t + 20 * s, t + s, true)], [t + 20 * s, t + s, t + s]);
    }
    #[test]
    fn never_in_a_wrong_place() {
        let tray = r(0, 1408, 2560, 1440);
        assert!(plausible(&r(1220, 1408, 1251, 1440), &tray));
        for bad in [r(0, 0, 0, 0), r(1220, 1000, 1251, 1032), r(0, 1408, 2560, 1440), r(1220, 1408, 1225, 1440), r(2550, 1408, 2590, 1440)] {
            assert!(!plausible(&bad, &tray), "{bad:?}");
        }
    }
    fn button_at(rect: RECT) -> Button {
        let mut b = Button::new(HWND::default(), Found { tray: 0, r: rect, at: None, exact: true });
        b.t = 0.0;
        b
    }
    /// A grainy taskbar with a wide change of colour, `n` pixels of Windows' symbol in the middle.
    fn bar(w: i32, h: i32, light: bool, shift: i32, logo: i32) -> Vec<u32> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                if (x * 2 + 1 - w).abs() < logo && (y * 2 + 1 - h).abs() < logo {
                    return 0xFF4C_C2FF;
                }
                let g = (x * 7 + y * 13) % 3 - 1;
                let k = x * 44 / w;
                let v = if light { [225 - k + shift, 232, 205 + k] } else { [30 + k + shift, 34, 60 - k] };
                v.iter().fold(0xFF, |o, v| o << 8 | (v + g).clamp(0, 255) as u32)
            })
            .collect()
    }
    fn seen(back: &[u32], mine: &[u32]) -> Vec<u32> {
        back.iter().zip(mine).map(|(b, m)| symbol::over(*b, *m)).collect()
    }
    /// Every symbol, size and state on every height, light and dark: nothing of Windows' symbol is
    /// left, no box around the own one, and a click anywhere is ours.
    #[test]
    fn only_the_own_symbol_is_seen() {
        use Style::*;
        for style in [Arrows, Diamond, Tiles, Dots, Ring, Bars, Split, Chevrons, Triangle, Circle, Menu, Plus, Hex, Spark, Orbit, Layers, Levels, Blocks] {
            for size in [Size::Small, Size::Medium, Size::Large] {
                for (w, h) in [(31, 32), (44, 48), (55, 60), (66, 72), (88, 96)] {
                    for (light, hover, t) in [(false, false, 0.0), (true, false, 0.0), (false, true, 1.0), (true, true, 1.0), (false, false, 2.0), (true, false, 2.0)] {
                        let look = Look { on: true, all: true, style, picture: None, size, color: None, motion: false, wheel: false, hover: None };
                        let (ink, n) = (if light { 0x1B1B1B } else { 0xFFFFFF }, look.symbol(h));
                        let mut b = button_at(r(0, 0, w, h));
                        (b.hover, b.t) = (hover, t);
                        let logo = h * 46 / 100;
                        assert!(b.see(&bar(w, h, light, 0, logo), n));
                        // twice: the second time its own picture is in what it sees, and the taskbar changed
                        let mut px = vec![0; (w * h) as usize];
                        paint(&mut px, b.f.r, &b, &look, ink, light);
                        b.mine = px.clone();
                        assert!(!b.see(&seen(&bar(w, h, light, 0, logo), &px), n) || light, "{style:?} {h} sees itself");
                        assert!(b.see(&seen(&bar(w, h, light, 12, logo), &px), n));
                        paint(&mut px, b.f.r, &b, &look, ink, light);
                        assert!(px.iter().all(|p| p >> 24 > 0));
                        // the same on a taskbar that never had the symbol of Windows
                        let (real, bare) = (seen(&bar(w, h, light, 12, logo), &px), bar(w, h, light, 12, 0));
                        let own = symbol::render(style, t, n, ink);
                        let (ox, oy) = ((w as f32 / 2.0 - n as f32 / 2.0).round() as i32, (h as f32 / 2.0 - n as f32 / 2.0).round() as i32);
                        let glow = highlight(light, false).0;
                        for (i, (a, c)) in real.iter().zip(&bare).enumerate() {
                            let (x, y) = (i as i32 % w - ox, i as i32 / w - oy);
                            if x >= 0 && y >= 0 && x < n as i32 && y < n as i32 && own.px[(y * n as i32 + x) as usize] >> 24 > 0 {
                                continue;
                            }
                            let lit = symbol::over(*c, symbol::premul(0xFFFFFF, glow));
                            // with the highlight anything between the two, at its edge a little darker
                            let on = hover || t > 1.4;
                            let near = [0, 8, 16].iter().all(|s| {
                                let (a, c, l) = ((a >> s & 255) as i32, (c >> s & 255) as i32, (lit >> s & 255) as i32);
                                if on { a >= c.min(l) - 15 && a <= c.max(l) + 12 } else { (a - c).abs() <= 7 }
                            });
                            assert!(near, "{style:?} {size:?} {w}x{h} light {light} hover {hover} at {x},{y}: {a:x} {c:x}");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn slides_along_with_the_button_of_windows() {
        // all the way, never back, and later to the right
        for right in [false, true] {
            let v: Vec<f32> = (0..=60).map(|i| way(i as f32 * 10.0, right)).collect();
            assert!(v[0] == 0.0 && v[60] == 1.0 && v.windows(2).all(|p| p[1] >= p[0]), "{v:?}");
        }
        assert!(way(100.0, false) > 0.4 && way(100.0, true) == 0.0);
        let mut b = button_at(r(1204, 0, 1235, 32));
        assert_eq!((b.client().left, b.client().right), (1204, 1235));
        // just begun: still where it came from, and a little wider
        b.glide = Some((Instant::now(), 1219));
        assert_eq!((b.client().left, b.client().right), (1213, 1256));
    }
    #[test]
    fn a_logo_is_no_colour_of_the_taskbar() {
        let bar: Vec<u32> = (0..32).map(|i| 0xFF20_2428 + i * 0x0001_0101).collect();
        assert!(even(&bar));
        let mut logo = bar.clone();
        logo[9..23].fill(0xFF4C_C2FF);
        assert!(!even(&logo));
        // its edge may be lighter
        let mut edge = bar;
        edge[0] = 0xFF60_6060;
        assert!(even(&edge));
    }
    #[test]
    fn small_pictures_stay_sharp() {
        let p = Img::new(19, 56, vec![0; 19 * 56]);
        assert_eq!(symbol_px(32, 0.52, Some(&p)), 19);
        assert_eq!(symbol_px(48, 0.52, Some(&Img::new(200, 200, vec![0; 40000]))), 25);
    }
    #[test]
    fn uneven_colours_count_the_second_time() {
        let mut b = button_at(r(0, 0, 31, 32));
        let plain = bar(31, 32, false, 0, 0);
        let mut edge = plain.clone();
        edge[31 * 16..].fill(0xFFF0_F0F0);
        assert!(b.see(&plain, 17) && !b.see(&edge, 17), "may be something sliding past");
        assert!(b.see(&edge, 17) && b.ground.as_ref().unwrap().at(15, 24) & 255 > 0xE0);
    }
    #[test]
    fn an_old_place_does_not_count() {
        let f = |left, at| Found { tray: 1, r: r(left, 0, left + 31, 32), at, exact: true };
        // it moved on after the look
        assert!(too_early(&f(1204, Some(1204)), 1219, true));
        // the invisible window is there, the button of Windows not yet
        assert!(too_early(&f(1204, Some(1219)), 1219, false) && !too_early(&f(1219, Some(1219)), 1219, false));
        // at rest what was seen counts, even beside the invisible window
        assert!(!too_early(&f(1204, Some(1219)), 1219, true) && !too_early(&f(1204, None), 1219, true));
    }
}
