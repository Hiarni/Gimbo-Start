//! The own symbol on the start button. A small window inside the taskbar covers Windows' button;
//! nothing is injected into the Explorer. When the program ends, Windows' button is back at once.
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
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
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
        }
    }
}

/// A start button: its taskbar and where it is on the screen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Found {
    pub tray: isize,
    pub r: RECT,
    /// where the invisible window of Windows was then
    pub at: Option<i32>,
}

#[derive(Clone, Copy)]
pub enum Click {
    Left = 1,
    Right = 2,
    Middle = 3,
    ShiftRight = 4,
}

pub struct Taskbar {
    look: Arc<Mutex<Look>>,
    found: Arc<Mutex<Vec<Found>>>,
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
const T_MOVE: usize = 1;
const T_SLOW: usize = 2;
const T_BACK: usize = 3;
const T_GLIDE: usize = 4;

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

fn class(h: HWND) -> String {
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
        f = Some(Found { tray: tray.0 as isize, r: eyes.and_then(|e| e.start_button(tray)).or_else(|| quick(tray))?, at });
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
    /// colours of the taskbar, one column from top to bottom
    back: Vec<u32>,
    /// what was seen last, taken over or not
    odd: Vec<u32>,
    hover: bool,
    down: bool,
    t: f32,
    drawn: Option<Drawn>,
    /// on its way since then, from this left edge
    glide: Option<(Instant, i32)>,
}
impl Button {
    /// New colours of the taskbar. Uneven ones count when they are still the same the next time:
    /// a picture seen through it, nothing that slides past.
    fn see(&mut self, px: &[u32]) {
        if even(px) || self.odd == px {
            self.back = px.iter().map(|c| c | 0xFF00_0000).collect();
        }
        self.odd = px.to_vec();
    }
    /// How far the button of Windows still is from where it is going.
    fn off(&self) -> i32 {
        self.glide.map_or(0, |(t, from)| ((from - self.f.r.left) as f32 * (1.0 - way(t.elapsed().as_millis() as f32, from < self.f.r.left))).round() as i32)
    }
    /// The part of the screen the window covers. A strip at the left stays free: there the colours
    /// of the taskbar can be read. On the way it covers a little more, as far as the gaps go.
    fn client(&self) -> RECT {
        let r = self.f.r;
        if self.glide.is_none() {
            return RECT { left: r.left + STRIP, ..r };
        }
        let o = self.off();
        RECT { left: r.left + o - PAD, right: r.right + o + PAD, ..r }
    }
}
const STRIP: i32 = 2;
const PAD: i32 = 6;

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
    /// where the middle of the symbol is
    mid: i32,
    size: (i32, i32),
    t: i32,
    hover: bool,
    down: bool,
    color: u32,
    look: u64,
    back: Vec<u32>,
}

struct State {
    look: Arc<Mutex<Look>>,
    now: Look,
    look_no: u64,
    found: Arc<Mutex<Vec<Found>>>,
    ask: Sender<()>,
    v: Vec<Button>,
    created: u32,
    light: bool,
    hooks: Vec<HWINEVENTHOOK>,
    explorer: u32,
    /// taskbars there should be a button on, and how often one was missing
    bars: (usize, u32),
    /// something slid along the taskbar last
    moved: Option<Instant>,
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
        ST.with(|s| *s.borrow_mut() = Some(State { look, now, look_no: 0, found, ask, v: Vec::new(), created, light: util::light_taskbar(), hooks: Vec::new(), explorer: 0, bars: (0, 0), moved: None }));
        let Ok(h) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("GimboStartControl"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, None, None) else {
            util::log("taskbar: no control window");
            return;
        };
        // the Explorer has fewer rights than a copy run as administrator
        let _ = ChangeWindowMessageFilterEx(h, created, MSGFLT_ALLOW, None);
        CONTROL.store(h.0 as isize, Relaxed);
        SetTimer(Some(h), T_SLOW, 5000, None);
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
        } else if ev == EVENT_OBJECT_LOCATIONCHANGE && obj == OBJID_WINDOW.0 && matches!(class(h).as_str(), "Start" | "ReBarWindow32" | "MSTaskSwWClass" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            // at once by the cheap way, exactly a moment later
            slide_along(c);
            SetTimer(Some(c), T_MOVE, if with(|s| s.rests()) == Some(false) { REST + 50 } else { 120 }, None);
        } else if ev == EVENT_OBJECT_REORDER && matches!(class(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            with(|s| s.raise());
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
                        let mut b = Button { h, f, back: Vec::new(), odd: Vec::new(), hover: false, down: false, t: if OPEN.load(Relaxed) { 2.0 } else { 0.0 }, drawn: None, glide: None };
                        place(&mut b);
                        self.v.push(b);
                    }
                }
            }
        }
        self.draw_all();
    }

    /// The taskbar has not moved for a while.
    fn rests(&self) -> bool {
        self.moved.is_none_or(|t| t.elapsed().as_millis() >= REST as u128)
    }
    fn draw_all(&mut self) {
        // what slides past would be taken for the colour of the taskbar
        let rests = self.rests();
        for i in 0..self.v.len() {
            if rests {
                sample(&mut self.v[i]);
            }
            self.draw(i);
        }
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
        // the symbol is centred on Windows' button, not on the window
        let mid = (b.f.r.right - b.f.r.left) / 2 + if b.glide.is_some() { PAD } else { -STRIP };
        if w < 4 || h < 4 {
            return;
        }
        let color = self.now.color.unwrap_or(if self.light { 0x1B1B1B } else { 0xFFFFFF });
        // a picture has three states and nothing in between
        let t = if self.now.style == Style::Image { b.t.round() } else { b.t };
        let d = Drawn { mid, size: (w, h), t: (t * 100.0) as i32, hover: b.hover, down: b.down, color, look: self.look_no, back: b.back.clone() };
        if b.drawn.as_ref() == Some(&d) {
            return;
        }
        let Some(mut s) = Surface::new(w, h) else { return };
        paint(s.px(), (w, h), mid, b, &self.now, color, self.light);
        unsafe {
            let size = SIZE { cx: w, cy: h };
            let zero = POINT::default();
            let bf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            if UpdateLayeredWindow(b.h, None, None, Some(&size), Some(s.dc), Some(&zero), COLORREF(0), Some(&bf), ULW_ALPHA).is_ok() {
                b.drawn = Some(d);
            }
        }
    }
}

fn make(f: &Found) -> Option<HWND> {
    unsafe {
        let r = RECT { left: f.r.left + STRIP, ..f.r };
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

/// Reads the taskbar's colours beside the button, unless something lies over it there.
fn sample(b: &mut Button) {
    unsafe {
        let r = b.f.r;
        let (x, h) = (r.left, r.bottom - r.top);
        for y in [r.top + 1, r.top + h / 2, r.bottom - 2] {
            let o = WindowFromPoint(POINT { x, y });
            if GetAncestor(o, GA_ROOT) != hw(b.f.tray) {
                return;
            }
        }
        let Some(mut s) = Surface::new(1, h) else { return };
        let dc = GetDC(None);
        let ok = BitBlt(s.dc, 0, 0, 1, h, Some(dc), x, r.top, SRCCOPY).is_ok();
        ReleaseDC(None, dc);
        if ok {
            b.see(s.px());
        }
    }
}

/// Is that a taskbar, or something lying on it? A taskbar has no sudden change from one line to
/// the next, apart from its edge.
fn even(px: &[u32]) -> bool {
    let far = |a: u32, b: u32| [0, 8, 16].iter().any(|s| (a >> s & 255).abs_diff(b >> s & 255) > 28);
    px.len() < 8 || px[2..px.len() - 2].windows(2).all(|p| !far(p[0], p[1]))
}

fn paint(px: &mut [u32], (w, h): (i32, i32), mid: i32, b: &Button, look: &Look, color: u32, light: bool) {
    let plain = if light { 0xFFEEEEEEu32 } else { 0xFF202020 };
    for y in 0..h {
        let c = b.back.get(y as usize).copied().unwrap_or(plain);
        px[(y * w) as usize..((y + 1) * w) as usize].fill(c);
    }
    let cx = mid as f32;
    let cy = h as f32 / 2.0;
    let open = b.t > 1.4;
    if b.hover || open {
        let a = if b.down { 0.05 } else if open && !b.hover { 0.06 } else { 0.09 };
        let k = symbol::premul(if light { 0 } else { 0xFFFFFF }, a);
        let half = ((((b.f.r.right - b.f.r.left - STRIP).min(h) as f32) - 4.0) / 2.0).max(4.0);
        let rad = 4.0f32.min(half);
        for y in 0..h {
            for x in 0..w {
                let q = ((x as f32 + 0.5 - cx).abs() - half + rad, (y as f32 + 0.5 - cy).abs() - half + rad);
                let d = q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - rad;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    let i = (y * w + x) as usize;
                    let s = if cov >= 1.0 { k } else { symbol::premul(if light { 0 } else { 0xFFFFFF }, a * cov) };
                    px[i] = symbol::over(px[i], s);
                }
            }
        }
    }
    let n = symbol_px(h, share(look.size), look.picture.as_deref());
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
        let own = (p.w as f32).max(p.h as f32 / symbol::frames(p) as f32);
        if (own - n).abs() <= n * 0.25 && own <= h as f32 {
            return own.ceil() as u32;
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
                if with(|s| s.animate()) == Some(true) {
                    SetTimer(Some(h), T_MOVE + 10, 15, None);
                }
            }
            WM_BACK => {
                SetTimer(Some(h), T_BACK, 400, None);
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
                        if look_again(&mut s.bars, n, s.v.len()) {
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
                }
            }
            WM_MOUSELEAVE => set(&|b| {
                b.hover = false;
                b.down = false;
            }),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => set(&|b| b.down = true),
            WM_LBUTTONUP => {
                let was = with(|s| s.v.iter().any(|b| b.h == h && b.down)) == Some(true);
                set(&|b| b.down = false);
                if was {
                    click(Click::Left);
                }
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
/// changed. Without any button at all, always.
fn look_again(bars: &mut (usize, u32), want: usize, have: usize) -> bool {
    if want != bars.0 || have >= want {
        *bars = (want, 0);
    }
    if have == 0 || have >= want {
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
        assert!((0..50).all(|_| look_again(&mut b, 2, 0)));
        assert_eq!((0..50).filter(|_| look_again(&mut b, 2, 1)).count(), 12);
        assert!(!look_again(&mut b, 2, 2) && look_again(&mut b, 2, 1));
        assert!(!look_again(&mut b, 0, 0) && look_again(&mut b, 3, 1));
    }
    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }
    #[test]
    fn never_in_a_wrong_place() {
        let tray = r(0, 1408, 2560, 1440);
        assert!(plausible(&r(1220, 1408, 1251, 1440), &tray));
        for bad in [r(0, 0, 0, 0), r(1220, 1000, 1251, 1032), r(0, 1408, 2560, 1440), r(1220, 1408, 1225, 1440), r(2550, 1408, 2590, 1440)] {
            assert!(!plausible(&bad, &tray), "{bad:?}");
        }
    }
    #[test]
    fn draws_over_the_taskbar_colour() {
        let look = Look { on: true, all: true, style: Style::Arrows, picture: None, size: Size::Medium, color: None, motion: false };
        let b = Button { h: HWND::default(), f: Found { tray: 0, r: r(0, 0, 44, 48), at: None }, back: vec![0xFF303030; 48], odd: Vec::new(), hover: false, down: false, t: 0.0, drawn: None, glide: None };
        let mut px = vec![0; 42 * 48];
        paint(&mut px, (42, 48), 20, &b, &look, 0xFFFFFF, false);
        assert_eq!(px[0], 0xFF303030);
        assert!(px.iter().all(|c| c >> 24 == 255) && px.iter().any(|c| *c == 0xFFFFFFFF));
    }
    #[test]
    fn slides_along_with_the_button_of_windows() {
        // all the way, never back, and later to the right
        for right in [false, true] {
            let v: Vec<f32> = (0..=60).map(|i| way(i as f32 * 10.0, right)).collect();
            assert!(v[0] == 0.0 && v[60] == 1.0 && v.windows(2).all(|p| p[1] >= p[0]), "{v:?}");
        }
        assert!(way(100.0, false) > 0.4 && way(100.0, true) == 0.0);
        let mut b = Button { h: HWND::default(), f: Found { tray: 0, r: r(1204, 0, 1235, 32), at: None }, back: Vec::new(), odd: Vec::new(), hover: false, down: false, t: 0.0, drawn: None, glide: None };
        assert_eq!((b.client().left, b.client().right), (1206, 1235));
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
        let mut b = Button { h: HWND::default(), f: Found { tray: 0, r: RECT::default(), at: None }, back: Vec::new(), odd: Vec::new(), hover: false, down: false, t: 0.0, drawn: None, glide: None };
        let plain = vec![0x202020u32; 40];
        let mut edge = plain.clone();
        edge[20..].fill(0xF0F0F0);
        b.see(&plain);
        b.see(&edge);
        assert_eq!(b.back[30], 0xFF202020, "may be something sliding past");
        b.see(&edge);
        assert_eq!(b.back[30], 0xFFF0F0F0);
    }
    #[test]
    fn an_old_place_does_not_count() {
        let f = |left, at| Found { tray: 1, r: r(left, 0, left + 31, 32), at };
        // it moved on after the look
        assert!(too_early(&f(1204, Some(1204)), 1219, true));
        // the invisible window is there, the button of Windows not yet
        assert!(too_early(&f(1204, Some(1219)), 1219, false) && !too_early(&f(1219, Some(1219)), 1219, false));
        // at rest what was seen counts, even beside the invisible window
        assert!(!too_early(&f(1204, Some(1219)), 1219, true) && !too_early(&f(1204, None), 1219, true));
    }
}
