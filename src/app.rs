//! The program's state and its windows. Everything runs on one thread; what makes Windows call
//! back at once (showing, hiding, starting) is queued as `Fx` and done when the state is free.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::cfg::*;
use crate::gfx::{Gfx, Surface};
use crate::icons::Icons;
use crate::launch::Go;
use crate::menu::{Menu, View, WM_MOUSELEAVE_, What};
use crate::popup::Popup;
use crate::settings::Set;
use crate::symbol::Img;
use crate::taskbar::{Look, Taskbar};
use crate::ui::{self, Field, Theme, hiword, loword};
use crate::util::{self, tr};
use crate::{apps, hook, launch, search, update};

pub const CLASS: PCWSTR = w!("GimboStartMain");
pub const WM_TOGGLE: u32 = WM_APP + 1;
pub const WM_CLICK: u32 = WM_APP + 2;
pub const WM_ICONS: u32 = WM_APP + 3;
pub const WM_FILES: u32 = WM_APP + 4;
pub const WM_LIST: u32 = WM_APP + 5;
pub const WM_TASKS: u32 = WM_APP + 6;
pub const WM_SHELL: u32 = WM_APP + 7;
pub const WM_NATIVE: u32 = WM_APP + 8;
pub const WM_UPDATE: u32 = WM_APP + 9;
pub const WM_FOLDER: u32 = WM_APP + 10;
/// from a second start of the program: 1 menu, 2 settings, 3 quit
pub const WM_CMD: u32 = WM_APP + 11;

const T_SAVE: usize = 1;
const T_SCAN: usize = 2;
const T_UPDATE: usize = 3;
const T_FRONT: usize = 4;
const T_SLIDE: usize = 5;
const T_THEME: usize = 6;
const T_AGAIN: usize = 7;

pub type Change = Rc<dyn Fn(&mut Config)>;

#[derive(Clone)]
pub enum Act {
    Nothing,
    Go(Go),
    Launch(String, bool),
    Power(PowerDo, bool),
    Drill(PathBuf),
    Back,
    Pin(String),
    Unpin(String),
    Rename(usize, usize),
    RenameGroup(usize),
    NewGroup(usize, usize),
    GroupUp(usize),
    /// every program of a group
    LaunchAll(usize),
    /// takes back the last change to pins and side bar
    Undo,
    SideAdd(String),
    SideRemove(String),
    SideMenu(String),
    SideMove(String, i32),
    Settings(usize),
    Set(Change),
    /// everything the settings window does beyond changing a value
    Do(crate::settings::Do),
}
impl Act {
    pub fn set(f: impl Fn(&mut Config) + 'static) -> Act {
        Act::Set(Rc::new(f))
    }
}

pub enum Fx {
    SaveUsage,
    SaveConfig,
    Apply,
    Hide,
    Go(Go),
    Power(PowerDo, bool),
    PopupShow,
    PopupHide,
    Settings(usize),
    Do(crate::settings::Do),
    Quit,
}

#[derive(Default, Clone)]
pub struct User {
    pub name: String,
    pub picture: Option<Arc<Img>>,
}

type Scanned = (Option<Vec<apps::App>>, User);

/// Pins and side bar, as they were.
type Kept = (Vec<Group>, Vec<Side>);

pub struct App {
    pub main: HWND,
    pub undo: Vec<Kept>,
    kept: Kept,
    pub cfg: Config,
    /// config.json could not be read: nothing is written over it
    pub locked: bool,
    pub usage: Usage,
    pub apps: Vec<apps::App>,
    pub ready: bool,
    pub tasks: Vec<search::Task>,
    asked_tasks: bool,
    pub finder: search::Finder,
    pub icons: Icons,
    pub gfx: Gfx,
    pub menu: Menu,
    pub popup: Popup,
    pub set: Set,
    /// colours of the menu, and of the other windows
    pub mtheme: Theme,
    pub theme: Theme,
    pub texture: Option<Arc<Img>>,
    texture_of: String,
    got_texture: Arc<Mutex<Option<(String, Option<Img>)>>>,
    asked_texture: bool,
    pub user: User,
    pub demo: bool,
    pub fx: Vec<Fx>,
    pub bar: Option<Taskbar>,
    pub update: update::Shared,
    pub folder: Arc<Mutex<Option<(u32, PathBuf, Vec<(PathBuf, bool, String)>)>>>,
    scanned: Arc<Mutex<Option<Scanned>>>,
    got_tasks: Arc<Mutex<Option<Vec<search::Task>>>>,
    scanning: bool,
    scan_again: bool,
    dirty: (bool, bool),
    slide: Option<(Instant, i32, i32, i32, i32)>,
    active: bool,
    tries: u32,
    fresh: bool,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Works on the state, then does what was queued. None while someone else has it.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let r = APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)));
    if r.is_some() {
        while let Some(x) = APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().and_then(|a| if a.fx.is_empty() { None } else { Some(a.fx.remove(0)) }))) {
            exec(x);
        }
    }
    r
}
/// The state alone, without doing what is queued.
fn peek<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

impl App {
    pub fn new(main: HWND, l: Loaded) -> windows::core::Result<App> {
        let kept = (l.cfg.pins.clone(), l.cfg.side.clone());
        let cfg = l.cfg;
        util::set_german(match cfg.lang {
            Lang::Auto => util::windows_is_german(),
            l => l == Lang::De,
        });
        Ok(App {
            main,
            undo: Vec::new(),
            kept,
            locked: l.locked,
            fresh: l.fresh,
            usage: Usage::load(),
            apps: Vec::new(),
            ready: false,
            tasks: Vec::new(),
            asked_tasks: false,
            finder: search::Finder::new(),
            icons: Icons::new(main, WM_ICONS),
            gfx: Gfx::new()?,
            menu: Menu { scale: 1.0, ..Default::default() },
            popup: Popup::default(),
            set: Set::default(),
            mtheme: Theme::menu(&cfg),
            theme: Theme::from(&cfg),
            texture: None,
            texture_of: String::new(),
            got_texture: Default::default(),
            asked_texture: false,
            user: User { name: std::env::var("USERNAME").unwrap_or_default(), picture: None },
            demo: false,
            fx: Vec::new(),
            bar: None,
            update: update::shared(),
            folder: Default::default(),
            scanned: Default::default(),
            got_tasks: Default::default(),
            scanning: false,
            scan_again: false,
            dirty: (false, false),
            slide: None,
            active: false,
            tries: 0,
            cfg,
        })
    }

    pub fn find_app(&self, target: &str) -> Option<&apps::App> {
        self.apps.iter().find(|a| a.target.eq_ignore_ascii_case(target))
    }

    /// The settings changed: save soon, show at once.
    pub fn changed(&mut self) {
        if self.kept.0 != self.cfg.pins || self.kept.1 != self.cfg.side {
            let old = std::mem::replace(&mut self.kept, (self.cfg.pins.clone(), self.cfg.side.clone()));
            self.undo.push(old);
            if self.undo.len() > 30 {
                self.undo.remove(0);
            }
        }
        self.fx.push(Fx::SaveConfig);
        self.fx.push(Fx::Apply);
    }

    pub fn do_act(&mut self, a: Act) {
        match a {
            Act::Nothing => {}
            Act::Go(g) => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Go(g));
            }
            Act::Launch(t, admin) => self.launch(&t, admin),
            Act::Power(p, u) => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Power(p, u));
            }
            Act::Drill(d) => self.read_folder(d),
            Act::Back => {
                self.popup.path.pop();
                if let Some(d) = self.popup.path.pop() {
                    self.read_folder(d);
                }
            }
            Act::Pin(t) => {
                self.cfg.pin(&t);
                self.changed();
            }
            Act::Unpin(t) => {
                self.cfg.unpin(&t);
                self.changed();
            }
            Act::Rename(g, i) => {
                if let Some(p) = self.cfg.pins.get(g).and_then(|g| g.items.get(i)) {
                    let n = if p.name.is_empty() { self.app_name(&p.target) } else { p.name.clone() };
                    self.menu.rename = Some((What::App(p.target.clone(), Some((g, i))), Field::with(&n)));
                }
            }
            Act::RenameGroup(g) => {
                if let Some(p) = self.cfg.pins.get(g) {
                    self.menu.rename = Some((What::Group(g), Field::with(&p.name)));
                }
            }
            Act::NewGroup(g, i) => {
                self.cfg.pin_to_new_group((g, i), tr("Neue Gruppe", "New group"));
                self.changed();
                self.menu.rename = self.cfg.pins.last().map(|p| (What::Group(self.cfg.pins.len() - 1), Field::with(&p.name)));
            }
            Act::GroupUp(g) => {
                if g > 0 && g < self.cfg.pins.len() {
                    self.cfg.pins.swap(g, g - 1);
                    self.changed();
                }
            }
            Act::LaunchAll(g) => {
                let v: Vec<String> = self.cfg.pins.get(g).map(|g| g.items.iter().map(|p| p.target.clone()).collect()).unwrap_or_default();
                for t in v {
                    self.launch(&t, false);
                }
            }
            Act::Undo => {
                if let Some((pins, side)) = self.undo.pop() {
                    self.menu.rename = None;
                    self.kept = (pins.clone(), side.clone());
                    (self.cfg.pins, self.cfg.side) = (pins, side);
                    self.changed();
                }
            }
            Act::SideAdd(t) => {
                // known places sort in at the end; twice makes no sense, lines do
                if t == "-" || !self.cfg.side.iter().any(|s| s.target.eq_ignore_ascii_case(&t)) {
                    self.cfg.side.push(side(&t));
                    self.cfg.tidy();
                    self.changed();
                }
            }
            Act::SideRemove(t) => {
                self.cfg.side.retain(|s| !s.target.eq_ignore_ascii_case(&t));
                self.changed();
            }
            Act::SideMenu(t) => {
                if let Some(s) = self.cfg.side.iter_mut().find(|s| s.target.eq_ignore_ascii_case(&t)) {
                    s.menu = !s.menu;
                }
                self.changed();
            }
            Act::SideMove(t, d) => {
                if let Some(i) = self.cfg.side.iter().position(|s| s.target.eq_ignore_ascii_case(&t)) {
                    let to = i as i32 + d;
                    if to >= 0 && (to as usize) < self.cfg.side.len() {
                        self.cfg.side.swap(i, to as usize);
                        self.changed();
                    }
                }
            }
            Act::Settings(p) => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Settings(p));
            }
            Act::Set(f) => {
                f(&mut self.cfg);
                self.cfg.tidy();
                self.changed();
            }
            Act::Do(d) => self.fx.push(Fx::Do(d)),
        }
        self.repaint_menu();
    }

    /// Takes the settings over into everything that runs.
    pub fn apply(&mut self) {
        util::set_german(match self.cfg.lang {
            Lang::Auto => util::windows_is_german(),
            l => l == Lang::De,
        });
        self.mtheme = Theme::menu(&self.cfg);
        self.theme = Theme::from(&self.cfg);
        if self.texture_of != self.cfg.picture {
            self.texture_of = self.cfg.picture.clone();
            self.texture = None;
        }
        if !self.demo {
            hook::WIN_KEY.store(self.cfg.win_key, Relaxed);
            hook::CTRL_ESC.store(self.cfg.ctrl_esc, Relaxed);
            hook::SHIFT_NATIVE.store(self.cfg.shift_native, Relaxed);
            if let Some(b) = &self.bar {
                b.set_look(Look::from(&self.cfg));
            }
        }
        self.set.stale = true;
        if self.menu.shown {
            self.load_texture();
            ui::dress(self.menu.h, &self.mtheme, ui::glass_now(self.cfg.glass), self.cfg.corner);
            self.build();
            self.repaint_menu();
        }
    }
    /// The background picture is in memory only while it is seen.
    pub fn load_texture(&mut self) {
        if self.texture.is_none() && !self.cfg.picture.is_empty() {
            if !util::is_remote(&self.cfg.picture) || self.demo {
                self.texture = crate::gfx::load_picture(&self.cfg.picture, 1400).map(Arc::new);
                return;
            }
            // from the network: the menu does not wait for it
            if std::mem::replace(&mut self.asked_texture, true) {
                return;
            }
            let (p, slot, h) = (self.cfg.picture.clone(), self.got_texture.clone(), self.main.0 as isize);
            util::spawn_com("picture", move || {
                *slot.lock().unwrap() = Some((p.clone(), crate::gfx::load_picture(&p, 1400)));
                post(h, WM_ICONS, 0);
            });
        }
    }

    pub fn want_tasks(&mut self) {
        if self.asked_tasks || self.demo || !self.cfg.find_settings {
            return;
        }
        self.asked_tasks = true;
        let (slot, h) = (self.got_tasks.clone(), self.main.0 as isize);
        util::spawn_com("tasks", move || {
            *slot.lock().unwrap() = Some(search::tasks());
            post(h, WM_TASKS, 0);
        });
    }

    pub fn scan(&mut self) {
        if self.scanning {
            self.scan_again = true;
            return;
        }
        self.scanning = true;
        let (slot, h) = (self.scanned.clone(), self.main.0 as isize);
        util::spawn_com("apps", move || {
            let r = (apps::scan(), crate::user::read());
            *slot.lock().unwrap() = Some(r);
            post(h, WM_LIST, 0);
        });
    }
    fn scan_done(&mut self) {
        self.scanning = false;
        let Some((list, user)) = self.scanned.lock().unwrap().take() else { return };
        self.user = user;
        let first = !self.ready;
        self.ready = true;
        if let Some(v) = list {
            let changed = v != self.apps;
            self.apps = v;
            if changed {
                let now = util::unix_now();
                let mut dirty = self.usage.note(self.apps.iter().map(|a| a.target.clone()), now);
                let wanted: Vec<String> = self.cfg.pins.iter().flat_map(|g| g.items.iter().map(|p| p.target.clone())).chain(self.cfg.side.iter().map(|s| s.target.clone())).filter(|t| apps::is_packaged(t)).collect();
                for t in wanted {
                    if let Some(n) = self.find_app(&t).map(|a| a.name.clone()) {
                        dirty |= self.usage.names.insert(t, n.clone()) != Some(n);
                    }
                }
                if dirty {
                    self.fx.push(Fx::SaveUsage);
                }
                if !first {
                    // an updated program may have a new icon
                    self.icons.reset();
                }
            }
            if self.fresh && self.cfg.pins.is_empty() {
                self.first_pins();
            }
        }
        self.fresh = false;
        if self.scan_again {
            self.scan_again = false;
            self.scan();
        }
        self.set.stale = true;
        if self.menu.shown {
            self.build();
            self.repaint_menu();
        }
    }
    /// Nothing was pinned in Windows: what most people use, as far as it is there.
    fn first_pins(&mut self) {
        const N: &[&str] = &[
            "microsoft edge", "google chrome", "firefox", "thunderbird", "outlook", "word", "excel", "explorer", "file explorer", "fotos", "photos", "rechner", "calculator", "editor", "notepad", "paint", "snipping tool", "microsoft store", "kalender", "calendar", "uhr", "clock",
        ];
        let v: Vec<String> = N.iter().filter_map(|n| self.apps.iter().find(|a| a.key == *n)).take(self.cfg.rows as usize).map(|a| a.target.clone()).collect();
        for t in v {
            self.cfg.pin(&t);
        }
        self.changed();
    }

    // ------------------------------------------------------------ painting

    fn paint_menu(&mut self, dc: HDC) {
        let (w, h) = self.menu_px();
        let s = match self.menu.surface.take().filter(|s| s.w == w && s.h == h) {
            Some(s) => s,
            None => match Surface::new(w, h) {
                Some(s) => s,
                None => return,
            },
        };
        self.draw_menu(&s, true);
        s.blit(dc);
        self.menu.surface = Some(s);
    }
    fn paint_popup(&mut self, dc: HDC) {
        let (w, h) = ((self.popup.w * self.popup.scale).round() as i32, (self.popup.hgt * self.popup.scale).round() as i32);
        let s = match self.popup.surface.take().filter(|s| s.w == w && s.h == h) {
            Some(s) => s,
            None => match Surface::new(w, h) {
                Some(s) => s,
                None => return,
            },
        };
        self.draw_popup(&s);
        s.blit(dc);
        self.popup.surface = Some(s);
    }
    fn menu_px(&self) -> (i32, i32) {
        ((self.menu.w * self.menu.scale).round() as i32, (self.menu.hgt * self.menu.scale).round() as i32)
    }

    /// The menu as a picture: for the preview in the settings and the pictures of the README.
    pub fn picture_of_menu(&mut self, scale: f32, limit: f32) -> Option<Surface> {
        self.menu.scale = scale;
        self.menu.limit = limit;
        self.load_texture();
        self.build();
        let (w, h) = self.menu_px();
        let s = Surface::new(w, h)?;
        self.draw_menu(&s, false);
        Some(s)
    }
}

pub fn post(h: isize, m: u32, w: usize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(h as *mut _)), m, WPARAM(w), LPARAM(0));
    }
}

// ---------------------------------------------------------------- queued work

fn exec(x: Fx) {
    let Some(main) = peek(|a| a.main) else { return };
    match x {
        Fx::SaveUsage | Fx::SaveConfig => {
            let c = matches!(x, Fx::SaveConfig);
            peek(|a| if c { a.dirty.0 = true } else { a.dirty.1 = true });
            unsafe { SetTimer(Some(main), T_SAVE, 600, None) };
        }
        Fx::Apply => {
            with(|a| {
                a.apply();
                a.repaint_set();
            });
        }
        Fx::Hide => hide(),
        Fx::Go(g) => launch::go(g),
        Fx::Power(p, u) => {
            save();
            launch::power(p, u);
        }
        Fx::PopupShow => popup_show(),
        Fx::PopupHide => popup_hide(),
        Fx::Settings(p) => crate::settings::open(p),
        Fx::Do(d) => crate::settings::perform(d),
        Fx::Quit => unsafe {
            let _ = DestroyWindow(main);
        },
    }
}

/// Writes what is waiting to be written.
pub fn save() {
    peek(|a| {
        if std::mem::take(&mut a.dirty.0) && !a.locked && !a.demo {
            save_cfg(a);
        }
        if std::mem::take(&mut a.dirty.1) && !a.demo {
            a.usage.save();
        }
    });
}
fn save_cfg(a: &mut App) {
    // a failed write is tried again with the next change
    if !crate::cfg::save(&a.cfg) {
        a.dirty.0 = true;
    }
}

fn popup_show() {
    let Some((h, r, t, corner)) = peek(|a| {
        let r = a.popup_place();
        a.popup.shown = true;
        a.popup.surface = None;
        (a.popup.h, r, a.popup.theme.unwrap_or(a.theme), a.cfg.corner)
    }) else {
        return;
    };
    unsafe {
        ui::dress(h, &t, ui::glass_now(Glass::Acrylic), if corner == Corner::Square { Corner::Square } else { Corner::Round });
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_NOREDRAW);
        let dc = GetDC(Some(h));
        peek(|a| a.paint_popup(dc));
        ReleaseDC(Some(h), dc);
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW);
        // glass is drawn only for windows that look active
        SendMessageW(h, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(0)));
        let _ = InvalidateRect(Some(h), None, false);
    }
}
pub fn popup_hide() {
    let h = peek(|a| {
        let was = a.popup.shown;
        a.popup.shown = false;
        a.popup.asked += 1;
        a.popup.surface = None;
        a.popup.items.clear();
        was.then_some(a.popup.h)
    });
    if let Some(Some(h)) = h {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
        with(|a| {
            a.repaint_menu();
            a.repaint_set();
        });
    }
}

// ---------------------------------------------------------------- the menu comes and goes

/// Where a menu of w × h goes. `button`: the start button and its taskbar.
fn placement(c: &Config, mon: &RECT, work: &RECT, button: Option<(RECT, RECT)>, w: i32, h: i32, k: f32, centered: bool) -> (i32, i32) {
    let gap = (c.gap as f32 * k).round() as i32;
    let place = match c.place {
        Place::Auto if c.layout == Layout::Compact => Place::Screen,
        p => p,
    };
    let mid = |a: i32, b: i32, s: i32| a + (b - a - s) / 2;
    if place == Place::Screen {
        return (mid(work.left, work.right, w), work.top + ((work.bottom - work.top - h) as f32 * 0.42) as i32);
    }
    let (btn, tray) = button.unwrap_or((RECT { left: mon.left, top: mon.bottom, right: mon.left, bottom: mon.bottom }, RECT { left: mon.left, top: mon.bottom - 1, right: mon.right, bottom: mon.bottom }));
    let upright = tray.bottom - tray.top > tray.right - tray.left;
    let (mut x, mut y);
    if upright {
        let left = (tray.left + tray.right) / 2 < (mon.left + mon.right) / 2;
        x = if left { work.left.max(tray.right) + gap } else { work.right.min(tray.left) - gap - w };
        y = match place {
            Place::Center => mid(work.top, work.bottom, h),
            _ => btn.top,
        };
    } else {
        let top = (tray.top + tray.bottom) / 2 < (mon.top + mon.bottom) / 2;
        y = if top { work.top.max(tray.bottom) + gap } else { work.bottom.min(tray.top) - gap - h };
        x = match place {
            Place::Center => mid(work.left, work.right, w),
            Place::Left => work.left + gap,
            _ if centered && button.is_some() => mid(btn.left, btn.right, w),
            _ if button.is_none() && centered => mid(work.left, work.right, w),
            _ => btn.left.max(work.left + gap),
        };
    }
    x = x.min(work.right - gap - w).max(work.left + gap.min(4));
    y = y.min(work.bottom - gap.min(4) - h).max(work.top + gap.min(4));
    (x, y)
}

fn full_screen_game() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// `tray`: the taskbar whose button was clicked; None = by keyboard.
pub fn toggle(tray: Option<isize>) {
    let Some((shown, quiet)) = peek(|a| (a.menu.shown, a.cfg.quiet_fullscreen)) else { return };
    if shown {
        hide();
    } else if !(tray.is_none() && quiet && full_screen_game()) {
        show(tray, View::Home);
    }
}

pub fn show(tray: Option<isize>, view: View) {
    popup_hide();
    let ready = peek(|a| {
        let found = a.bar.as_ref().map(|b| b.found()).unwrap_or_default();
        unsafe {
            let front = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
            let on = crate::taskbar::monitor;
            // the taskbar clicked, else the one on the screen in use, else the main one
            let f = match tray {
                Some(t) => found.iter().find(|f| f.tray == t),
                None => found.iter().find(|f| on(f) == front),
            }
            .or(found.first());
            let m = f.map(on).unwrap_or(front);
            let (mon, work) = ui::monitor_info(m);
            let k = ui::dpi_scale(m) * a.cfg.scale as f32 / 100.0;
            a.menu.scale = k;
            a.menu.limit = (work.bottom - work.top) as f32 / k - 2.0 * a.cfg.gap as f32 - 4.0;
            a.menu.view = view;
            a.menu.q.clear();
            a.menu.active = None;
            a.menu.by_key = false;
            a.menu.down = None;
            a.menu.drag = None;
            a.menu.bar = None;
            a.menu.rename = None;
            a.menu.open.clear();
            a.menu.panes = Default::default();
            // where the pointer is now does not choose anything
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            a.mtheme = Theme::menu(&a.cfg);
            a.load_texture();
            a.build();
            let (w, h) = a.menu_px();
            let b = f.map(|f| {
                let mut t = RECT::default();
                let _ = GetWindowRect(HWND(f.tray as *mut _), &mut t);
                (f.r, t)
            });
            let centered = util::reg_u32(windows::Win32::System::Registry::HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarAl").unwrap_or(1) == 1;
            let (x, y) = placement(&a.cfg, &mon, &work, b, w, h, k, centered);
            a.menu.mouse = ((p.x - x) as f32 / k, (p.y - y) as f32 / k);
            a.menu.shown = true;
            a.menu.surface = None;
            a.active = false;
            a.tries = 0;
            // it slides in from the taskbar's side
            let dir = if b.is_some_and(|b| b.1.top + b.1.bottom < mon.top + mon.bottom && b.1.right - b.1.left > b.1.bottom - b.1.top) { -1 } else { 1 };
            let off = if ui::motion(a.cfg.motion) { (14.0 * k) as i32 * dir } else { 0 };
            a.slide = (off != 0).then(|| (Instant::now(), x, y, off, 0));
            if let Some(b) = &a.bar {
                b.set_open(true);
            }
            (a.menu.h, x, y + off, w, h, a.mtheme, ui::glass_now(a.cfg.glass), a.cfg.corner)
        }
    });
    let Some((h, x, y, w, hh, t, glass, corner)) = ready else { return };
    unsafe {
        ui::dress(h, &t, glass, corner);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, hh, SWP_NOACTIVATE | SWP_NOREDRAW);
        let dc = GetDC(Some(h));
        peek(|a| a.paint_menu(dc));
        ReleaseDC(Some(h), dc);
        let _ = ShowWindow(h, SW_SHOWNA);
        // drawn once more for windows managers that drop what is painted while hidden
        let _ = RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
        front(h);
        SetTimer(Some(h), T_FRONT, 120, None);
        if peek(|a| a.slide.is_some()) == Some(true) {
            SetTimer(Some(h), T_SLIDE, 8, None);
        }
    }
}

/// Windows gives the focus only to the program of the last input; an empty one counts.
pub fn front(h: HWND) {
    unsafe {
        let i = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        SendInput(&[i], size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(h);
    }
}

pub fn hide() {
    let r = peek(|a| {
        if !a.menu.shown {
            return None;
        }
        // a name being typed is kept
        a.finish_rename(true);
        a.menu.shown = false;
        if let Some(b) = &a.bar {
            b.set_open(false);
        }
        Some(a.menu.h)
    });
    popup_hide();
    if let Some(Some(h)) = r {
        unsafe {
            let _ = KillTimer(Some(h), T_FRONT);
            let _ = KillTimer(Some(h), T_SLIDE);
            let _ = ReleaseCapture();
            let _ = ShowWindow(h, SW_HIDE);
        }
        with(|a| {
            // back to a small footprint
            a.menu.surface = None;
            a.menu.cells = Vec::new();
            a.menu.active = None;
            a.menu.down = None;
            a.menu.q.clear();
            a.finder.stop();
            a.gfx.trim();
            if a.set.h.is_invalid() {
                if !util::is_remote(&a.cfg.picture) {
                    a.texture = None;
                }
                let keep: std::collections::HashSet<String> =
                    a.cfg.pins.iter().flat_map(|g| g.items.iter().map(|p| p.target.clone())).chain(a.cfg.side.iter().map(|s| s.target.clone())).chain(a.cfg.side.iter().filter_map(|s| crate::known::find(&s.target)).map(crate::menu::known_icon)).chain(a.apps.iter().map(|x| x.target.clone())).collect();
                a.icons.trim(|t| keep.contains(t));
            }
        });
    }
}

// ---------------------------------------------------------------- windows

fn at(l: LPARAM, k: f32) -> (f32, f32) {
    (loword(l.0) as f32 / k, hiword(l.0) as f32 / k)
}
/// Wheel messages carry screen coordinates.
fn at_screen(h: HWND, l: LPARAM, k: f32) -> (f32, f32) {
    let mut p = POINT { x: loword(l.0), y: hiword(l.0) };
    unsafe {
        let _ = ScreenToClient(h, &mut p);
    }
    (p.x as f32 / k, p.y as f32 / k)
}
fn paint(h: HWND, f: impl FnOnce(&mut App, HDC)) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let ok = peek(|a| f(a, dc)).is_some();
        let _ = EndPaint(h, &ps);
        if !ok {
            // the state was in use: a moment later
            SetTimer(Some(h), T_AGAIN, 15, None);
        }
    }
}
pub fn watch_leave(h: HWND) {
    unsafe {
        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 });
    }
}

unsafe extern "system" fn menu_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => paint(h, |a, dc| if a.menu.shown { a.paint_menu(dc) }),
            WM_ERASEBKGND => return LRESULT(1),
            // no frame of its own
            WM_NCCALCSIZE if w.0 != 0 => {}
            WM_ACTIVATE => {
                let on = loword(w.0 as isize) != 0;
                peek(|a| a.active = on);
                if !on {
                    hide();
                }
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                let popup = peek(|a| a.popup.shown) == Some(true);
                if popup && matches!(m, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
                    popup_hide();
                    return LRESULT(0);
                }
                match m {
                    WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                        SetCapture(h);
                    }
                    WM_LBUTTONUP => {}
                    WM_MOUSEMOVE => watch_leave(h),
                    WM_RBUTTONDOWN | WM_MBUTTONDOWN => return LRESULT(0),
                    _ => {}
                }
                if !(popup && m == WM_MOUSEMOVE) {
                    let m = if m == WM_LBUTTONDBLCLK { WM_LBUTTONDOWN } else { m };
                    with(|a| {
                        let (x, y) = at(l, a.menu.scale);
                        a.menu_mouse(m, x, y)
                    });
                }
                // afterwards: it sends WM_CAPTURECHANGED at once, which ends the dragging
                if m == WM_LBUTTONUP {
                    let _ = ReleaseCapture();
                }
            }
            WM_MOUSELEAVE_ => {
                with(|a| a.menu_mouse(m, -1.0, -1.0));
            }
            WM_CAPTURECHANGED => {
                with(|a| {
                    if a.menu.drag.take().is_some() {
                        a.repaint_menu();
                    }
                    a.menu.bar = None;
                });
            }
            WM_MOUSEWHEEL => {
                with(|a| {
                    if a.popup.shown {
                        a.popup_wheel(hiword(w.0 as isize) as f32 / 120.0);
                    } else {
                        let (x, y) = at_screen(h, l, a.menu.scale);
                        a.menu_wheel(hiword(w.0 as isize) as f32 / 120.0, x, y);
                    }
                });
            }
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(w.0 as u16);
                with(|a| if a.popup.shown { a.popup_key(vk) } else { a.menu_key(vk) });
            }
            WM_SYSKEYDOWN if w.0 as u16 == VK_F10.0 => {
                with(|a| if !a.popup.shown { a.menu_key(VK_F10) });
            }
            WM_SYSKEYDOWN if w.0 as u16 == VK_F4.0 => hide(),
            WM_SYSKEYDOWN if (0x30..=0x39).contains(&w.0) => {
                // held down it does not start again and again
                if l.0 >> 30 & 1 == 0 {
                    with(|a| if !a.popup.shown { a.launch_nth(w.0 as u32 - 0x30) });
                }
            }
            // no beep for Alt and a digit
            WM_SYSCHAR if (0x30..=0x39).contains(&w.0) => {}
            WM_CHAR => {
                with(|a| if !a.popup.shown { a.menu_char(w.0 as u16) });
            }
            WM_TIMER => match w.0 {
                T_AGAIN => {
                    let _ = KillTimer(Some(h), T_AGAIN);
                    let _ = InvalidateRect(Some(h), None, false);
                }
                T_SLIDE => slide(h),
                T_FRONT => watch_front(h),
                _ => {}
            },
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(None, IDC_ARROW).ok());
                return LRESULT(1);
            }
            // Windows ends or the taskbar went: no menu left standing
            WM_DISPLAYCHANGE => hide(),
            WM_CLOSE => hide(),
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

fn slide(h: HWND) {
    let Some(Some((t, x, y, off, _))) = peek(|a| a.slide) else { return };
    let p = (t.elapsed().as_secs_f32() / 0.13).min(1.0);
    let e = 1.0 - (1.0 - p).powi(3);
    unsafe {
        let _ = SetWindowPos(h, None, x, y + (off as f32 * (1.0 - e)).round() as i32, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOREDRAW);
        if p >= 1.0 {
            let _ = KillTimer(Some(h), T_SLIDE);
            peek(|a| a.slide = None);
        }
    }
}

/// Did the menu get the focus? Tries again; without it, a click elsewhere still closes it.
fn watch_front(h: HWND) {
    unsafe {
        if GetForegroundWindow() == h {
            peek(|a| a.tries = 0);
            let _ = KillTimer(Some(h), T_FRONT);
            return;
        }
        let n = peek(|a| {
            a.tries += 1;
            a.tries
        });
        if n.is_some_and(|n| n <= 4) {
            front(h);
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let over = GetAncestor(WindowFromPoint(p), GA_ROOT);
        let popup = peek(|a| a.popup.h).unwrap_or_default();
        // the start button closes the menu itself when it is let go
        if GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 && over != h && over != popup && !crate::taskbar::is_button(WindowFromPoint(p)) {
            hide();
        }
    }
}

unsafe extern "system" fn popup_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => paint(h, |a, dc| if a.popup.shown { a.paint_popup(dc) }),
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCCALCSIZE if w.0 != 0 => {}
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP => {
                if m == WM_MOUSEMOVE {
                    watch_leave(h);
                }
                with(|a| {
                    let (x, y) = at(l, a.popup.scale);
                    a.popup_mouse(m, x, y)
                });
            }
            WM_MOUSELEAVE_ => {
                with(|a| a.popup_mouse(m, -1.0, -1.0));
            }
            WM_MOUSEWHEEL => {
                with(|a| a.popup_wheel(hiword(w.0 as isize) as f32 / 120.0));
            }
            WM_TIMER if w.0 == T_AGAIN => {
                let _ = KillTimer(Some(h), T_AGAIN);
                let _ = InvalidateRect(Some(h), None, false);
            }
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(None, IDC_ARROW).ok());
                return LRESULT(1);
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

unsafe extern "system" fn main_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_TOGGLE => toggle(None),
            WM_CLICK => click(w.0, l.0),
            WM_CMD => match w.0 {
                1 => toggle(None),
                2 => crate::settings::open(0),
                3 => {
                    let _ = DestroyWindow(h);
                }
                _ => {}
            },
            WM_NATIVE => {
                // Windows' own menu came although the key is ours: a program with administrator
                // rights is in front and we did not see the key
                if peek(|a| a.cfg.button && a.cfg.win_key) == Some(true) && matches!(hook::front_program().as_str(), "startmenuexperiencehost.exe" | "searchhost.exe" | "searchapp.exe") {
                    hook::send(&[(VK_ESCAPE, false), (VK_ESCAPE, true)]);
                    toggle(None);
                }
            }
            WM_ICONS => {
                with(|a| {
                    let got = a.got_texture.lock().unwrap().take();
                    if let Some((p, i)) = got {
                        a.asked_texture = false;
                        if p == a.cfg.picture && i.is_some() {
                            a.texture = i.map(Arc::new);
                            a.repaint_menu();
                        }
                    }
                    if a.icons.collect() {
                        a.repaint_menu();
                        if a.popup.shown {
                            a.repaint_popup();
                        }
                        a.set.stale = true;
                        a.repaint_set();
                    }
                });
            }
            WM_FILES => {
                with(|a| a.more_files());
            }
            WM_FOLDER => {
                with(|a| a.folder_ready());
            }
            WM_LIST => {
                with(|a| {
                    a.scan_done();
                    a.repaint_set();
                });
            }
            WM_TASKS => {
                with(|a| {
                    if let Some(v) = a.got_tasks.lock().unwrap().take() {
                        a.tasks = v;
                    }
                    a.more_files();
                });
            }
            WM_SHELL => {
                // installing brings many of these: read once it is quiet
                SetTimer(Some(h), T_SCAN, 2500, None);
            }
            WM_UPDATE => crate::settings::update_changed(),
            WM_TIMER => match w.0 {
                T_SAVE => {
                    let _ = KillTimer(Some(h), T_SAVE);
                    save();
                }
                T_SCAN => {
                    let _ = KillTimer(Some(h), T_SCAN);
                    with(|a| a.scan());
                }
                T_THEME => {
                    let _ = KillTimer(Some(h), T_THEME);
                    with(|a| {
                        a.apply();
                        a.repaint_set();
                    });
                    crate::settings::redress();
                }
                T_UPDATE => crate::settings::update_tick(),
                _ => {}
            },
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DWMCOLORIZATIONCOLORCHANGED => {
                // only here it is a text; the colour message carries a number
                if m == WM_SETTINGCHANGE && l.0 != 0 && PCWSTR(l.0 as *const u16).to_string().is_ok_and(|s| s == "Environment") {
                    // on its own thread: the network may be asked for the user's profile
                    std::thread::spawn(launch::refresh_environment);
                }
                SetTimer(Some(h), T_THEME, 500, None);
            }
            WM_WTSSESSION_CHANGE => {
                if w.0 as u32 == WTS_SESSION_UNLOCK || w.0 as u32 == WTS_CONSOLE_CONNECT || w.0 as u32 == WTS_REMOTE_CONNECT {
                    hook::renew();
                } else {
                    hide();
                }
            }
            WM_POWERBROADCAST => {
                if w.0 as u32 == PBT_APMRESUMEAUTOMATIC {
                    hook::renew();
                    peek(|a| a.bar.as_ref().map(|b| b.refresh()));
                }
                return LRESULT(1);
            }
            WM_ENDSESSION => {
                if w.0 != 0 {
                    save();
                }
            }
            WM_DESTROY => {
                hide();
                save();
                hook::stop();
                peek(|a| a.bar.take()).flatten().map(|b| b.stop());
                PostQuitMessage(0);
            }
            _ if m != 0 && m == EXPLORER.load(Relaxed) => {
                // the Explorer started anew and knows nothing of our wish for messages
                watch_shell(h);
                SetTimer(Some(h), T_SCAN, 2500, None);
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}
static EXPLORER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A click on the start button.
fn click(kind: usize, tray: isize) {
    match kind {
        1 => toggle(Some(tray)),
        2 => {
            hide();
            hook::open_quick();
        }
        4 => crate::settings::open(0),
        3 => match peek(|a| a.cfg.middle).unwrap_or_default() {
            Middle::Nothing => {}
            Middle::AllApps => {
                hide();
                show(Some(tray), View::All);
            }
            Middle::Settings => crate::settings::open(0),
            Middle::TaskManager => launch::go(Go::Open("known:taskmgr".into())),
            Middle::Windows => {
                hide();
                hook::open_native();
            }
        },
        _ => {}
    }
}

/// Asks to be told when programs are installed or removed.
unsafe fn watch_shell(h: HWND) {
    thread_local!(static ASKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) });
    unsafe {
        for id in ASKED.with(|v| v.take()) {
            let _ = SHChangeNotifyDeregister(id);
        }
        let names: Vec<String> = apps::menu_folders().into_iter().map(|p| p.to_string_lossy().into_owned()).chain(["shell:AppsFolder".to_string()]).collect();
        for n in names {
            let w = util::wide(&n);
            let mut id = std::ptr::null_mut();
            if SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut id, 0, None).is_ok() {
                let e = SHChangeNotifyEntry { pidl: id, fRecursive: true.into() };
                let what = SHCNE_CREATE | SHCNE_DELETE | SHCNE_RENAMEITEM | SHCNE_MKDIR | SHCNE_RMDIR | SHCNE_RENAMEFOLDER | SHCNE_UPDATEDIR | SHCNE_UPDATEITEM;
                let id_of = SHChangeNotifyRegister(h, SHCNRF_ShellLevel | SHCNRF_InterruptLevel | SHCNRF_RecursiveInterrupt | SHCNRF_NewDelivery, what.0 as i32, WM_SHELL, 1, &e);
                if id_of != 0 {
                    ASKED.with(|v| v.borrow_mut().push(id_of));
                } else {
                    util::log(&format!("no change messages for {n}"));
                }
                windows::Win32::System::Com::CoTaskMemFree(Some(id as *const _));
            }
        }
    }
}

pub fn windows_of_app(h: HWND) -> windows::core::Result<(HWND, HWND)> {
    unsafe {
        ui::register(w!("GimboStartMenu"), Some(menu_proc), true);
        ui::register(w!("GimboStartPopup"), Some(popup_proc), true);
        let menu = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("GimboStartMenu"), w!("Gimbo Start"), WS_POPUP, 0, 0, 10, 10, Some(h), None, None, None)?;
        let popup = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("GimboStartPopup"), w!(""), WS_POPUP, 0, 0, 10, 10, Some(menu), None, None, None)?;
        Ok((menu, popup))
    }
}

pub fn put(a: App) {
    APP.with(|s| *s.borrow_mut() = Some(a));
}
pub fn take() -> Option<App> {
    APP.with(|s| s.borrow_mut().take())
}

/// First start: what is pinned in Windows comes along.
fn import(c: &mut Config) {
    for p in apps::windows_pins() {
        let id = apps::aumid_of(&p);
        c.pin(if apps::is_packaged(&id) { &id } else { &p });
    }
    c.rows = c.rows.max(c.pins.first().map_or(0, |g| g.items.len() as u32)).min(14);
}

/// The program: until it is told to end.
pub fn run(open: usize, first_settings: bool) -> windows::core::Result<()> {
    unsafe {
        windows::Win32::System::Ole::OleInitialize(None)?;
        ui::register(CLASS, Some(main_proc), false);
        // an ordinary window, never shown: message-only ones get no broadcasts
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("Gimbo Start"), WS_POPUP, 0, 0, 0, 0, None, None, None, None)?;
        // the second copy may run without administrator rights, this one with
        for m in [WM_CMD] {
            let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
        }
        let mut l = load();
        let fresh = l.fresh;
        if fresh {
            import(&mut l.cfg);
        }
        let mut a = App::new(h, l)?;
        (a.menu.h, a.popup.h) = windows_of_app(h)?;
        a.apply();
        a.bar = Some(Taskbar::start(Look::from(&a.cfg), h, WM_CLICK));
        if fresh {
            a.dirty.0 = true;
        }
        a.scan();
        put(a);
        hook::start(h, WM_TOGGLE);
        let _watch = hook::watch_native(WM_NATIVE);
        let _ = WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION);
        EXPLORER.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        watch_shell(h);
        SetTimer(Some(h), T_UPDATE, 60_000, None);
        if fresh {
            SetTimer(Some(h), T_SAVE, 600, None);
        }
        update::cleanup();
        if first_settings || (fresh && open == 0) {
            crate::settings::open(0);
        } else if open == 1 {
            toggle(None);
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        drop(take());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }
    #[test]
    fn changes_can_be_taken_back() {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Config::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.menu.limit = 900.0;
        let side = a.cfg.side.clone();
        a.do_act(Act::Pin("demo!one".into()));
        a.do_act(Act::Pin("https://example.org/".into()));
        a.do_act(Act::set(|c| c.icon = 32));
        a.do_act(Act::SideRemove(side[0].target.clone()));
        assert_eq!((a.undo.len(), a.app_name("https://www.example.org/")), (3, "example.org".into()));
        a.do_act(Act::Undo);
        a.do_act(Act::Undo);
        // only pins and side bar go back, other settings stay
        assert!(a.cfg.side == side && a.cfg.is_pinned("demo!one") && !a.cfg.is_pinned("https://example.org/") && a.cfg.icon == 32);
        a.do_act(Act::Undo);
        a.do_act(Act::Undo);
        assert!(!a.cfg.is_pinned("demo!one") && a.undo.is_empty());
    }
    #[test]
    fn typing_shows_shortcuts_and_conditions() {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Config::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.menu.limit = 900.0;
        for (t, rows) in [("!", search::BANGS.len() + 1), ("!yt", 1), ("!yt katzen", 1), ("ext:pdf", 1)] {
            a.menu.q = Field::with(t);
            a.typed();
            assert_eq!(a.menu.cells.iter().filter(|c| c.pane == 0).count(), rows, "{t}");
        }
        a.menu.q = Field::with("!");
        a.typed();
        a.menu_key(VK_RETURN);
        assert_eq!(a.menu.q.text(), "!g ");
    }
    #[test]
    fn a_removed_entry_is_no_longer_chosen() {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Config::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.cfg.pin("demo!one");
        a.menu.limit = 900.0;
        a.build();
        let n = a.menu.cells.len();
        let last = a.cfg.side.last().unwrap().target.clone();
        a.menu.active = Some(crate::menu::Spot::Cell(n - 1));
        a.menu.down = Some((crate::menu::Spot::Cell(n - 1), 0.0, 0.0));
        a.do_act(Act::SideRemove(last));
        a.build();
        assert!(a.menu.cells.len() < n);
        assert!(a.menu.active.is_none() && a.menu.down.is_none());
        a.menu_key(VK_TAB);
        a.context(a.menu.active, crate::gfx::Rect::default());
    }
    #[test]
    fn stays_on_the_screen_at_every_edge() {
        let mon = r(0, 0, 2560, 1440);
        let cases = [
            (r(0, 1408, 2560, 1440), r(0, 0, 2560, 1408), r(1220, 1408, 1251, 1440)),
            (r(0, 0, 2560, 32), r(0, 32, 2560, 1440), r(0, 0, 40, 32)),
            (r(0, 0, 48, 1440), r(48, 0, 2560, 1440), r(0, 0, 48, 48)),
            (r(2512, 0, 2560, 1440), r(0, 0, 2512, 1440), r(2512, 1392, 2560, 1440)),
            // hides itself: the work area is the whole screen
            (r(0, 1408, 2560, 1440), mon, r(2500, 1408, 2540, 1440)),
        ];
        for (tray, work, btn) in cases {
            for layout in Layout::ALL {
                for place in Place::ALL {
                    for centered in [true, false] {
                        let c = Config { layout: *layout, place: *place, ..Default::default() };
                        let (x, y) = placement(&c, &mon, &work, Some((btn, tray)), 330, 470, 1.0, centered);
                        assert!(x >= work.left && y >= work.top && x + 330 <= work.right && y + 470 <= work.bottom, "{layout:?} {place:?} {x} {y}");
                        // never over the taskbar
                        assert!(*place == Place::Screen || x >= tray.right || x + 330 <= tray.left || y >= tray.bottom || y + 470 <= tray.top, "{tray:?} {x} {y}");
                    }
                }
            }
        }
    }
    #[test]
    fn above_the_button() {
        let c = Config::default();
        let b = Some((r(1220, 1408, 1251, 1440), r(0, 1408, 2560, 1440)));
        assert_eq!(placement(&c, &r(0, 0, 2560, 1440), &r(0, 0, 2560, 1408), b, 330, 470, 1.0, true), (1071, 930));
        // no taskbar found: still somewhere sensible
        let (x, y) = placement(&c, &r(0, 0, 1920, 1080), &r(0, 0, 1920, 1080), None, 330, 470, 1.0, true);
        assert_eq!((x, y), (795, 601));
    }
}
