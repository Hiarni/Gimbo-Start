//! The own symbol on the start button. A small window inside the taskbar covers Windows' button;
//! nothing is injected into the Explorer. When the program ends, Windows' button is back at once.
//!
//! Two threads: one owns the windows and never waits for anything (it shares the taskbar's
//! input), the other asks the Explorer where its button is.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::*};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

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
        let new: Vec<Found> = trays().into_iter().filter_map(|t| Some(Found { tray: t.0 as isize, r: eyes.as_ref().and_then(|e| e.start_button(t)).or_else(|| quick(t))? })).collect();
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
    hover: bool,
    down: bool,
    t: f32,
    drawn: Option<Drawn>,
}
#[derive(PartialEq, Clone)]
struct Drawn {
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
        ST.with(|s| *s.borrow_mut() = Some(State { look, now, look_no: 0, found, ask, v: Vec::new(), created, light: util::light_taskbar(), hooks: Vec::new(), explorer: 0, bars: (0, 0) }));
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
        } else if obj == OBJID_WINDOW.0 && matches!(class(h).as_str(), "Start" | "ReBarWindow32" | "MSTaskSwWClass" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            // at once by the cheap way, exactly a moment later
            with(|s| s.follow());
            SetTimer(Some(c), T_MOVE, 120, None);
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
            }
            self.hooks.push(SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS));
        }
    }

    /// Moves the windows along with the invisible one of Windows, keeping their exact offset.
    fn follow(&mut self) {
        for b in &mut self.v {
            if let Some(q) = quick(hw(b.f.tray)) {
                let d = q.left - b.f.r.left;
                if d.abs() > 2 {
                    b.f.r.left += d;
                    b.f.r.right += d;
                    place(b);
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
        for f in want {
            match self.v.iter_mut().find(|b| b.f.tray == f.tray) {
                Some(b) => {
                    if b.f != f {
                        b.f = f;
                        place(b);
                    }
                }
                None => {
                    if let Some(h) = make(&f) {
                        let mut b = Button { h, f, back: Vec::new(), hover: false, down: false, t: if OPEN.load(Relaxed) { 2.0 } else { 0.0 }, drawn: None };
                        place(&mut b);
                        self.v.push(b);
                    }
                }
            }
        }
        self.draw_all();
    }

    fn draw_all(&mut self) {
        for i in 0..self.v.len() {
            sample(&mut self.v[i]);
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
        let r = client(&b.f);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w < 4 || h < 4 {
            return;
        }
        let color = self.now.color.unwrap_or(if self.light { 0x1B1B1B } else { 0xFFFFFF });
        // a picture has three states and nothing in between
        let t = if self.now.style == Style::Image { b.t.round() } else { b.t };
        let d = Drawn { size: (w, h), t: (t * 100.0) as i32, hover: b.hover, down: b.down, color, look: self.look_no, back: b.back.clone() };
        if b.drawn.as_ref() == Some(&d) {
            return;
        }
        let Some(mut s) = Surface::new(w, h) else { return };
        paint(s.px(), w, h, b, &self.now, color, self.light);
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

/// The part of the button the window covers. A strip at the left stays free: there the colours
/// of the taskbar can be read.
fn client(f: &Found) -> RECT {
    RECT { left: f.r.left + STRIP, ..f.r }
}
const STRIP: i32 = 2;

fn make(f: &Found) -> Option<HWND> {
    unsafe {
        let r = client(f);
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
        let r = client(&b.f);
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
            b.back = s.px().iter().map(|c| c | 0xFF00_0000).collect();
        }
    }
}

fn paint(px: &mut [u32], w: i32, h: i32, b: &Button, look: &Look, color: u32, light: bool) {
    let plain = if light { 0xFFEEEEEEu32 } else { 0xFF202020 };
    for y in 0..h {
        let c = b.back.get(y as usize).copied().unwrap_or(plain);
        px[(y * w) as usize..((y + 1) * w) as usize].fill(c);
    }
    // the symbol is centred on Windows' button, the window is a little narrower on the left
    let cx = (w - STRIP) as f32 / 2.0;
    let cy = h as f32 / 2.0;
    let open = b.t > 1.4;
    if b.hover || open {
        let a = if b.down { 0.05 } else if open && !b.hover { 0.06 } else { 0.09 };
        let k = symbol::premul(if light { 0 } else { 0xFFFFFF }, a);
        let half = (((w.min(h) as f32) - 4.0) / 2.0).max(4.0);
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
                T_BACK => {
                    let _ = KillTimer(Some(h), T_BACK);
                    with(|s| {
                        s.light = util::light_taskbar();
                        s.draw_all();
                    });
                }
                // whatever no message came for: a wallpaper change, a taskbar that was late
                T_SLOW => {
                    with(|s| {
                        s.listen();
                        s.follow();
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
        let b = Button { h: HWND::default(), f: Found { tray: 0, r: r(0, 0, 44, 48) }, back: vec![0xFF303030; 48], hover: false, down: false, t: 0.0, drawn: None };
        let mut px = vec![0; 42 * 48];
        paint(&mut px, 42, 48, &b, &look, 0xFFFFFF, false);
        assert_eq!(px[0], 0xFF303030);
        assert!(px.iter().all(|c| c >> 24 == 255) && px.iter().any(|c| *c == 0xFFFFFFFF));
    }
    #[test]
    fn small_pictures_stay_sharp() {
        let p = Img::new(19, 56, vec![0; 19 * 56]);
        assert_eq!(symbol_px(32, 0.52, Some(&p)), 19);
        assert_eq!(symbol_px(48, 0.52, Some(&Img::new(200, 200, vec![0; 40000]))), 25);
    }
}
