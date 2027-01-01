//! The program's state and its windows. Everything runs on one thread; what makes Windows call
//! back at once (showing, hiding, starting) is queued as `Fx` and done when the state is free.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
use crate::say::Win;
use crate::{apps, hook, launch, search, update};

pub const CLASS: PCWSTR = w!("GimboStartMain");
pub const WM_TOGGLE: u32 = WM_APP + 1;
pub const WM_CLICK: u32 = WM_APP + 2;
pub const WM_ICONS: u32 = WM_APP + 3;
pub const WM_FILES: u32 = WM_APP + 4;
pub const WM_LIST: u32 = WM_APP + 5;
pub const WM_TASKS: u32 = WM_APP + 6;
pub const WM_SHELL: u32 = WM_APP + 7;
/// a picture chosen in the settings was looked at
pub const WM_CHOSEN: u32 = WM_APP + 18;
pub const WM_REFUSED: u32 = WM_APP + 19;
pub const WM_NATIVE: u32 = WM_APP + 8;
pub const WM_UPDATE: u32 = WM_APP + 9;
pub const WM_FOLDER: u32 = WM_APP + 10;
/// from a second start of the program: 1 menu, 2 settings, 3 quit
pub const WM_CMD: u32 = WM_APP + 11;
pub const WM_STATS: u32 = WM_APP + 12;
pub const WM_PEEK: u32 = WM_APP + 13;
/// from a screen reader
pub const WM_SAY: u32 = WM_APP + 14;
/// a shortcut was deleted
pub const WM_GONE: u32 = WM_APP + 15;
pub const WM_SCENE: u32 = WM_APP + 16;
pub const WM_CHECKS: u32 = WM_APP + 17;

const T_SAVE: usize = 1;
/// what could not be written is tried again after this time
const AGAIN: std::time::Duration = std::time::Duration::from_secs(30);
const T_SCAN: usize = 2;
const T_UPDATE: usize = 3;
const T_FRONT: usize = 4;
const T_SLIDE: usize = 5;
const T_THEME: usize = 6;
const T_AGAIN: usize = 7;
const T_TICK: usize = 8;
const T_PIN: usize = 9;
const T_NATIVE: usize = 10;
const T_ENLIST: usize = 11;
pub const T_LATER: usize = 12;

pub type Change = Rc<dyn Fn(&mut Config)>;
pub type SideChange = Rc<dyn Fn(&mut crate::cfg::Side)>;

#[derive(Clone)]
pub enum Act {
    /// a line to read, not to choose
    Nothing,
    /// only closes the choices
    Cancel,
    Go(Go),
    Launch(String, bool),
    Power(PowerDo, bool),
    /// asked and answered
    PowerNow(PowerDo, bool),
    PowerMenu,
    /// at a later time: what, when, set, and what to do with it
    LaterWhat,
    LaterWhen(PowerDo),
    LaterSet(PowerDo, crate::later::When),
    LaterType(PowerDo),
    LaterAsk,
    LaterMore,
    LaterOff,
    LaterNow,
    LaterYes,
    /// an own design: put on, kept, renewed, removed
    Wear(u32),
    DesignMenu,
    DesignKeep,
    DesignOver(u32),
    DesignDrop(u32),
    AllApps,
    /// out of the list of all programs, or back into it
    HideApp(String, bool),
    /// asks whether its shortcut is to be deleted
    DeleteLink(String),
    Drill(PathBuf),
    Back,
    Pin(String),
    Unpin(String),
    Rename(At),
    RenameGroup(usize),
    NewGroup(At),
    GroupUp(usize),
    /// every program of a group
    LaunchAll(usize),
    /// the same with every window in its place; remembers the places; forgets them
    SceneStart(usize),
    SceneKeep(usize),
    SceneForget(usize),
    /// the place of one program: what there is, the one chosen, on another screen
    RoomMenu(At),
    RoomSet(At, String, Option<crate::scene::Room>),
    RoomScreen(At, String, crate::scene::Room),
    /// folders of pins: around one, apart, out of it, start all
    NewStack(At),
    Unstack(At),
    OutOfStack(At),
    LaunchStack(At),
    /// asks for a picture; the program tells whether the pin is still the same
    PinIcon(At, String),
    Page(u32),
    PageNew,
    PageRename(u32),
    PageMove(u32, i32),
    PageRemove(u32),
    /// a group on a page, or no longer
    GroupPage(usize, u32),
    ToPage(At, u32),
    /// a ready-made design; None = back to the look before
    Design(Option<usize>),
    /// takes back the last change to pins and side bar
    Undo,
    SideAdd(String),
    SideRemove(String),
    /// one entry; its target tells whether it is still the same
    SideDrop(usize, String),
    SideSet(usize, String, SideChange),
    /// before that place
    SideMove(usize, String, usize),
    /// a side bar of its own for a page, or none; and the one the settings show
    SideOwn(u32, bool),
    SideBar(u32),
    /// the page of the settings for it, with this entry open
    SideEdit(Option<usize>),
    Settings(usize),
    Set(Change),
    /// everything the settings window does beyond changing a value
    Do(crate::settings::Do),
}
impl Act {
    pub fn set(f: impl Fn(&mut Config) + 'static) -> Act {
        Act::Set(Rc::new(f))
    }
    pub fn side(n: usize, s: &crate::cfg::Side, f: impl Fn(&mut crate::cfg::Side) + 'static) -> Act {
        Act::SideSet(n, s.target.clone(), Rc::new(f))
    }
}

pub enum Fx {
    SaveUsage,
    SaveConfig,
    Apply,
    Hide,
    Go(Go),
    Scene(Vec<crate::scene::Job>),
    Power(PowerDo, bool),
    PopupShow,
    PopupHide,
    /// a later time was set or called off
    Later,
    /// the window of the menu takes its new size
    Fit,
    Settings(usize),
    Do(crate::settings::Do),
    Quit,
}

#[derive(Default, Clone)]
pub struct User {
    pub name: String,
    /// the full one, not that for signing in
    pub full: bool,
    pub picture: Option<Arc<Img>>,
    /// the same at the size drawn last
    pub small: Option<Arc<Img>>,
}

type Scanned = (Vec<apps::App>, bool);
/// Screen, its free part, start button with its taskbar, and whether that is centred.
pub type Stand = (RECT, RECT, Option<(RECT, RECT)>, bool);
/// A picture on its way from a worker: for which key, and what came of it.
type Coming = Arc<Mutex<Option<(String, Option<Img>)>>>;

/// Pins, side bar, pages and hidden programs, as they were.
pub type Kept = (Vec<Group>, Vec<Side>, Vec<Page>, Vec<String>);
pub fn keep_of(c: &Config) -> Kept {
    (c.pins.clone(), c.side.clone(), c.pages.clone(), c.hidden.clone())
}

pub struct App {
    pub main: HWND,
    pub undo: Vec<Kept>,
    pub kept: Kept,
    pub cfg: Config,
    /// config.json could not be read: nothing is written over it
    pub locked: bool,
    /// the last try to write the settings failed
    pub unsaved: bool,
    /// the settings could not be saved: not before this moment again, or when they change
    save_at: Option<Instant>,
    pub usage: Usage,
    pub apps: Vec<apps::App>,
    pub ready: bool,
    /// the list was read since the start (not only the one of the last time)
    pub listed: bool,
    pub tasks: Vec<search::Task>,
    /// open when the last letter was typed
    pub windows: Vec<crate::opened::Window>,
    /// own shortcuts as told to Windows, and whether it took them
    pub hot: Vec<(Option<(u32, u16)>, bool)>,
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
    pub texture_range: (u8, u8),
    pub vignette: Option<(u32, Arc<Img>)>,
    /// the look before the last design
    /// with more than colours to bring back?
    pub meter: crate::widgets::Meter,
    pub player: crate::player::Player,
    pub store: crate::winget::Store,
    pub peek: crate::peek::Peek,
    pub notice: crate::later::Notice,
    texture_of: String,
    got_texture: Coming,
    asked_texture: bool,
    /// the own picture of the start button, its key, and whether it is on its way
    button: Option<Arc<Img>>,
    button_of: String,
    got_button: Coming,
    /// the displays the open menu was last measured for
    watched: Vec<Widget>,
    pub got_rooms: Arc<Mutex<Option<crate::scene::Kept>>>,
    /// how many checks were asked for, and when the last one is to look
    pub asked_check: Arc<AtomicU32>,
    /// the last picture chosen for the button and for the menu
    pub pictures_asked: [u32; 2],
    pub check_at: Option<Instant>,
    pub got_checks: Arc<Mutex<Option<(u32, Vec<crate::health::Check>)>>>,
    pub got_thumbs: Arc<Mutex<Vec<(String, Option<Img>)>>>,
    asked_button: bool,
    got_user: Arc<Mutex<Option<User>>>,
    /// how often opening the menu asked for the full name, and when it was asked for last
    user_tries: (u32, Option<Instant>),
    asked_user: bool,
    pub user: User,
    pub demo: bool,
    pub fx: Vec<Fx>,
    pub bar: Option<Taskbar>,
    pub update: update::Shared,
    pub folder: Arc<Mutex<Option<crate::popup::Folder>>>,
    scanned: Arc<Mutex<Option<Scanned>>>,
    got_tasks: Arc<Mutex<Option<Vec<search::Task>>>>,
    scanning: bool,
    scan_again: bool,
    /// deleted while the list is being read
    gone: Vec<String>,
    /// lists in a row that were not whole
    short_scans: u32,
    /// when a list with holes came last
    short_at: Option<Instant>,
    dirty: (bool, bool),
    slide: Option<(Instant, i32, i32, i32, i32)>,
    active: bool,
    /// when pointing at the start button opened the menu
    hovered: Option<Instant>,
    tries: i32,
    /// how often Windows' own menu was looked for without being in front yet
    native: isize,
    told: Option<(bool, u64)>,
    /// when the menu opened in place of Windows' own, over which window, and whether the mouse was there
    instead: Option<(Instant, isize, bool)>,
    /// how much larger than 100 % the screen was the menu opened on last
    dpi: Option<f32>,
    /// the shell told of changes: a program may have a new icon
    icons_old: bool,
    /// icon and menu size the icons are fetched for
    icon_size: (u32, u32),
    /// the screen to open on, when what was in front there no longer is
    screen: Option<isize>,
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
pub fn peek<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

impl App {
    pub fn new(main: HWND, l: Loaded) -> windows::core::Result<App> {
        let kept = keep_of(&l.cfg);
        let usage = Usage::load();
        let fresh = first_time(&l, &usage);
        let cfg = l.cfg;
        speak(cfg.lang);
        let icon_size = (cfg.icon, cfg.scale);
        Ok(App {
            main,
            undo: Vec::new(),
            kept,
            locked: l.locked,
            unsaved: false,
            save_at: None,
            fresh,
            usage,
            apps: Vec::new(),
            ready: false,
            listed: false,
            tasks: Vec::new(),
            windows: Vec::new(),
            hot: Vec::new(),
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
            texture_range: (0, 0),
            vignette: None,
            meter: Default::default(),
            player: Default::default(),
            store: Default::default(),
            peek: Default::default(),
            notice: Default::default(),
            texture_of: String::new(),
            got_texture: Default::default(),
            asked_texture: false,
            button: None,
            button_of: String::new(),
            got_button: Default::default(),
            watched: Vec::new(),
            got_rooms: Default::default(),
            asked_check: Default::default(),
            pictures_asked: [0; 2],
            check_at: None,
            got_checks: Default::default(),
            got_thumbs: Default::default(),
            asked_button: false,
            got_user: Default::default(),
            user_tries: (0, None),
            asked_user: false,
            short_scans: 0,
            short_at: None,
            user: User { name: std::env::var("USERNAME").unwrap_or_default(), ..Default::default() },
            demo: false,
            fx: Vec::new(),
            bar: None,
            update: update::shared(),
            folder: Default::default(),
            scanned: Default::default(),
            got_tasks: Default::default(),
            scanning: false,
            scan_again: false,
            gone: Vec::new(),
            dirty: (false, false),
            slide: None,
            active: false,
            hovered: None,
            tries: 0,
            native: 0,
            told: None,
            instead: None,
            dpi: None,
            icons_old: false,
            icon_size,
            screen: None,
            cfg,
        })
    }

    pub fn find_app(&self, target: &str) -> Option<&apps::App> {
        self.apps.iter().find(|a| a.target.eq_ignore_ascii_case(target))
    }

    /// The settings changed: save soon, show at once.
    pub fn changed(&mut self) {
        if self.kept.0 != self.cfg.pins || self.kept.1 != self.cfg.side || self.kept.2 != self.cfg.pages || self.kept.3 != self.cfg.hidden {
            let old = std::mem::replace(&mut self.kept, keep_of(&self.cfg));
            self.undo.push(old);
            if self.undo.len() > 30 {
                self.undo.remove(0);
            }
        }
        // a page that is gone was not left open: another one may get its number
        if self.usage.page != 0 && !self.cfg.pages.iter().any(|p| p.id == self.usage.page) {
            self.usage.page = 0;
            self.fx.push(Fx::SaveUsage);
        }
        if self.cfg.layout == Layout::Compact || !self.cfg.pages.iter().any(|p| p.id == self.set.bar) {
            self.set.bar = 0;
        }
        self.note_names();
        self.fx.push(Fx::SaveConfig);
        self.fx.push(Fx::Apply);
    }
    /// Remembers what pinned packaged apps are called: known at the next start before the list is.
    fn note_names(&mut self) {
        let wanted: Vec<String> = self.cfg.all_pins().map(|p| &p.target).chain(self.cfg.all_sides().map(|s| &s.target)).filter(|t| apps::is_packaged(t)).cloned().collect();
        let mut new = false;
        for t in wanted {
            if let Some(n) = self.find_app(&t).map(|a| a.name.clone()).filter(|n| self.usage.names.get(&t) != Some(n)) {
                self.usage.names.insert(t, n);
                new = true;
            }
        }
        if new {
            self.fx.push(Fx::SaveUsage);
        }
    }
    /// The page the menu is on, or the one it will open with.
    fn page_ahead(&self) -> u32 {
        if self.menu.shown { self.page() } else { crate::menu::landing(&self.cfg, self.usage.page) }
    }
    /// The page to open with next time. (One that came by the hour was not chosen.)
    fn page_left(&self) -> u32 {
        if self.menu.meant == Some(self.menu.page) || self.cfg.layout == Layout::Compact { self.usage.page } else { self.page() }
    }
    /// Whether all programs were open. (List and tiles have no such view.)
    fn all_left(&self) -> bool {
        if self.cfg.layout == Layout::Tiles { self.usage.all } else { self.menu.view == View::All }
    }
    /// Which message about Windows' own menu was followed last, and how long ago.
    fn told(&self) -> Option<(bool, u128)> {
        self.told.map(|(e, t)| (e, hook::ticks().saturating_sub(t) as u128))
    }
    /// The menu opened by itself a moment ago: a click or key on its way then is not meant to close it.
    fn just_opened(&self) -> bool {
        self.menu.shown && self.hovered.is_some_and(|t| t.elapsed().as_millis() < 700)
    }
    /// Pins what the Explorer sent; true when there was something new.
    fn pin_waiting(&mut self) -> bool {
        let p = self.page_ahead();
        let new = crate::shellmenu::take(&mut self.cfg, p);
        if new {
            self.changed();
        }
        new
    }
    /// Pins taken over from Windows lead to its own copy of a shortcut: to the program itself, so
    /// it counts as pinned in the list too.
    fn own_targets(&mut self) {
        let copy = |t: &str| t.to_lowercase().contains(r"\user pinned\startmenu\");
        let apps = &self.apps;
        let taken: std::collections::HashSet<String> = self.cfg.all_pins().map(|p| p.target.to_lowercase()).collect();
        let mut any = false;
        let keys = &mut self.cfg.hotkeys;
        let pins = self.cfg.pins.iter_mut().flat_map(|g| &mut g.items).flat_map(|p| if p.is_folder() { p.items.iter_mut() } else { std::slice::from_mut(p).iter_mut() });
        for p in pins.filter(|p| copy(&p.target)) {
            let key = util::fold(&std::path::Path::new(&p.target).file_stem().unwrap_or_default().to_string_lossy());
            let mut fit = apps.iter().filter(|a| a.key == key);
            if let (Some(a), None) = (fit.next(), fit.next()) {
                if !taken.contains(&a.target.to_lowercase()) {
                    for k in keys.iter_mut().filter(|k| k.target.eq_ignore_ascii_case(&p.target)) {
                        k.target = a.target.clone();
                    }
                    p.target = a.target.clone();
                    any = true;
                }
            }
        }
        if any {
            self.quiet_change();
        }
    }

    /// A change of the pins that is not worth taking back (a group folded up).
    pub fn quiet_change(&mut self) {
        self.keep_quiet();
        self.changed();
    }
    /// Taking back an earlier change leaves the quiet ones since then alone.
    pub fn keep_quiet(&mut self) {
        let (_, side, was, _) = std::mem::replace(&mut self.kept, keep_of(&self.cfg));
        // the same for the name of an entry of the side bar
        let (mut side, mut was) = (side, was);
        for page in std::iter::once(0).chain(self.cfg.pages.iter().filter(|p| p.side.is_some()).map(|p| p.id)) {
            // (a page that had none of its own until now has nothing to follow)
            if page != 0 && !was.iter().any(|p| p.id == page && p.side.is_some()) {
                continue;
            }
            for n in self.cfg.bar(page).iter().filter(|n| !n.is_line()) {
                let Some(old) = crate::cfg::bar_in(&mut side, &mut was, page).iter().find(|s| s.target == n.target).map(|s| s.name.clone()).filter(|o| *o != n.name) else { continue };
                for (_, side, pages, _) in self.undo.iter_mut().rev() {
                    if page != 0 && !pages.iter().any(|p| p.id == page && p.side.is_some()) {
                        break;
                    }
                    match crate::cfg::bar_in(side, pages, page).iter_mut().find(|s| s.target == n.target && s.name == old) {
                        Some(s) => s.name = n.name.clone(),
                        None => break,
                    }
                }
            }
        }
        // a name that was just typed: back to where the page got the one before
        for n in &self.cfg.pages {
            let Some(old) = was.iter().find(|p| p.id == n.id).map(|p| &p.name).filter(|o| **o != n.name) else { continue };
            for (_, _, pages, _) in self.undo.iter_mut().rev() {
                match pages.iter_mut().find(|p| p.id == n.id && p.name == *old) {
                    Some(p) => p.name = n.name.clone(),
                    None => break,
                }
            }
        }
        for (pins, ..) in &mut self.undo {
            for (g, n) in pins.iter_mut().zip(&self.cfg.pins).filter(|(g, n)| g.name == n.name) {
                g.closed = n.closed;
            }
        }
    }

    pub fn do_act(&mut self, a: Act) {
        match a {
            Act::Nothing | Act::Cancel => {}
            Act::Go(g) => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Go(g));
            }
            Act::Launch(t, admin) => self.launch(&t, admin),
            Act::Power(p, u) if self.asks_first(p) => self.power_sure(p, u, Act::PowerNow(p, u)),
            Act::PowerMenu => self.power_choices(),
            Act::LaterWhat => self.later_what(),
            Act::LaterWhen(p) => self.later_when(p),
            Act::LaterSet(p, w) => self.later_set(Some(crate::later::Later::new(p, w, crate::later::clock()))),
            Act::LaterType(p) => self.later_type(p),
            Act::LaterAsk => {
                let (v, l) = (self.later_ask(), self.later_label());
                self.next_choice(v, &l);
            }
            Act::LaterMore => self.later_more(),
            Act::LaterOff => self.later_set(None),
            // (the window a minute before asks itself)
            Act::LaterNow if self.later_asks() => {
                if let Some(p) = self.usage.later.as_ref().map(|l| l.what) {
                    self.power_sure(p, false, Act::LaterYes);
                }
            }
            Act::LaterNow | Act::LaterYes => self.later_now(),
            Act::AllApps => self.toggle_all(),
            Act::HideApp(t, on) => {
                self.cfg.hide(&t, on);
                self.changed();
            }
            Act::DeleteLink(t) => self.delete_sure(t),
            Act::Power(p, u) | Act::PowerNow(p, u) => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Power(p, u));
            }
            Act::Drill(d) => self.read_folder(d, self.popup.path.clone()),
            Act::Back => {
                // the way counts once the folder is shown: a second click meanwhile asks the same
                let mut way = self.popup.path.clone();
                way.pop();
                if let Some(d) = way.pop() {
                    self.read_folder(d, way);
                }
            }
            Act::Pin(t) => {
                let p = self.page();
                self.cfg.pin_on(&t, p);
                self.changed();
            }
            Act::Unpin(t) => {
                self.menu.stack = None;
                self.cfg.unpin(&t);
                self.changed();
            }
            Act::Rename(a) => {
                if let Some(p) = self.cfg.at(a) {
                    let w = if p.is_folder() { What::Stack(a) } else { What::App(p.target.clone(), Some(a)) };
                    self.menu.rename = Some((w, Field::with(&self.pin_label(p))));
                }
            }
            Act::NewStack(a) => {
                if self.cfg.wrap(a, tr("Ordner", "Folder")) {
                    self.menu.stack = Some(a);
                    self.changed();
                    self.menu.rename = self.cfg.at(a).map(|p| (What::Stack(a), Field::with(&p.name)));
                    self.show_rename();
                }
            }
            Act::Unstack(a) => {
                if self.cfg.unwrap(a) {
                    self.menu.stack = None;
                    self.changed();
                }
            }
            Act::OutOfStack(a) => {
                if self.cfg.move_pin(a, crate::cfg::at(a.g, a.i + 1)) {
                    self.changed();
                }
            }
            Act::LaunchStack(a) => {
                let v: Vec<String> = self.cfg.at(a).map(|p| p.items.iter().map(|q| q.target.clone()).collect()).unwrap_or_default();
                for t in v {
                    self.launch(&t, false);
                }
            }
            Act::PinIcon(a, t) => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Do(crate::settings::Do::PinIcon(a, t)));
            }
            Act::Page(p) => {
                self.menu.page = p;
                self.menu.stack = None;
                self.menu.active = None;
                (self.menu.panes[0].at, self.menu.panes[1].at) = (0.0, 0.0);
                self.build();
            }
            Act::PageNew => {
                if let Some(id) = self.cfg.add_page(tr("Seite", "Page")) {
                    self.menu.page = id;
                    self.menu.stack = None;
                    // the tabs are seen only on the first view
                    self.menu.view = View::Home;
                    self.menu.q.clear();
                    self.changed();
                    self.menu.rename = self.cfg.pages.last().map(|p| (What::Page(id), Field::with(&p.name)));
                    self.show_rename();
                }
            }
            Act::PageRename(id) => {
                if let Some(p) = self.cfg.pages.iter().find(|p| p.id == id) {
                    self.menu.rename = Some((What::Page(id), Field::with(&p.name)));
                }
            }
            Act::PageMove(id, d) => {
                if let Some(i) = self.cfg.pages.iter().position(|p| p.id == id) {
                    let to = i as i32 + d;
                    if to >= 0 && (to as usize) < self.cfg.pages.len() {
                        self.cfg.pages.swap(i, to as usize);
                        self.changed();
                    }
                }
            }
            Act::PageRemove(id) => {
                self.cfg.pages.retain(|p| p.id != id);
                self.cfg.tidy();
                self.changed();
            }
            Act::GroupPage(g, id) => {
                self.menu.stack = None;
                if let Some(g) = self.cfg.pins.get_mut(g) {
                    match g.pages.iter().position(|p| *p == id) {
                        Some(i) => drop(g.pages.remove(i)),
                        None => g.pages.push(id),
                    }
                    self.changed();
                }
            }
            Act::ToPage(a, id) => {
                self.menu.stack = None;
                if self.cfg.move_to_page(a, id) {
                    self.changed();
                }
            }
            Act::Design(n) => {
                match n {
                    Some(n) => {
                        let Some(new) = crate::looks::design(n) else { return };
                        self.keep_look(false);
                        self.cfg.look_like(&new);
                    }
                    None => match self.usage.old_look.take() {
                        Some((l, true)) => l.put(&mut self.cfg),
                        Some((l, false)) => self.cfg.look_like(&l.config()),
                        None => return,
                    },
                }
                self.fx.push(Fx::SaveUsage);
                self.changed();
            }
            Act::Wear(id) => self.wear(id),
            Act::DesignMenu => {
                let v = self.design_items();
                self.next_choice(v, tr("Eigene Designs", "Own designs"));
            }
            Act::DesignKeep => self.design_keep(),
            Act::DesignOver(id) => self.design_over(id),
            Act::DesignDrop(id) => self.design_drop(id),
            Act::RenameGroup(g) => {
                if let Some(p) = self.cfg.pins.get(g) {
                    self.menu.rename = Some((What::Group(g), Field::with(&p.name)));
                }
            }
            Act::NewGroup(a) => {
                self.menu.stack = None;
                let p = self.page();
                self.cfg.pin_to_new_group(a, tr("Neue Gruppe", "New group"), p);
                self.changed();
                self.menu.rename = self.cfg.pins.last().map(|p| (What::Group(self.cfg.pins.len() - 1), Field::with(&p.name)));
                self.show_rename();
            }
            Act::GroupUp(g) => {
                // past those the page does not show
                if let Some(to) = self.group_above(g) {
                    self.menu.stack = None;
                    self.cfg.pins.swap(g, to);
                    self.changed();
                }
            }
            Act::SceneStart(g) => self.scene_start(g),
            Act::SceneKeep(g) => self.scene_keep(g),
            Act::SceneForget(g) => self.scene_forget(g),
            Act::RoomMenu(a) => self.room_menu(a),
            Act::RoomSet(a, t, r) => self.room_set(a, &t, r),
            Act::RoomScreen(a, t, r) => {
                self.room_set(a, &t, Some(r));
                self.room_menu(a);
            }
            Act::LaunchAll(g) => {
                // folders are left alone: opening them all at once is hardly meant
                let v: Vec<String> = self.cfg.pins.get(g).map(|g| g.items.iter().filter(|p| !p.is_folder()).map(|p| p.target.clone()).collect()).unwrap_or_default();
                for t in v {
                    self.launch(&t, false);
                }
            }
            Act::Undo => {
                if let Some(old) = self.undo.pop() {
                    self.menu.rename = None;
                    self.menu.stack = None;
                    self.kept = old.clone();
                    (self.cfg.pins, self.cfg.side, self.cfg.pages, self.cfg.hidden) = old;
                    self.changed();
                }
            }
            Act::SideAdd(t) => {
                // known places sort in at the end; twice makes no sense, lines do
                let v = self.cfg.bar_mut(self.bar_id());
                if v.len() < crate::cfg::MAX_SIDE && (t == "-" || !v.iter().any(|s| s.target.eq_ignore_ascii_case(&t))) {
                    v.push(side(&t));
                    self.cfg.tidy();
                    self.changed();
                }
            }
            Act::SideRemove(t) => {
                self.cfg.bar_mut(self.bar_id()).retain(|s| !s.target.eq_ignore_ascii_case(&t));
                self.changed();
            }
            Act::SideDrop(n, t) => {
                let v = self.cfg.bar_mut(self.bar_id());
                if v.get(n).is_some_and(|s| s.target == t) {
                    v.remove(n);
                    self.changed();
                }
            }
            Act::SideSet(n, t, f) => {
                if let Some(s) = self.cfg.bar_mut(self.bar_id()).get_mut(n).filter(|s| s.target == t) {
                    f(s);
                    self.cfg.tidy();
                    self.changed();
                }
            }
            Act::SideMove(n, t, to) => {
                let b = self.bar_id();
                if self.cfg.bar(b).get(n).is_some_and(|s| s.target == t) && self.cfg.move_side(b, n, to) {
                    self.changed();
                }
            }
            // it begins with what the page showed until now
            Act::SideOwn(id, on) => {
                let now = self.cfg.side.clone();
                if let Some(p) = self.cfg.pages.iter_mut().find(|p| p.id == id && p.side.is_some() != on) {
                    p.side = on.then_some(now);
                    self.end_side_name();
                    self.changed();
                }
            }
            Act::SideBar(id) => {
                self.set.bar = id;
                self.end_side_name();
                self.set.open.clear();
                self.set.stale = true;
                self.repaint_set();
            }
            Act::SideEdit(n) => {
                self.fx.push(Fx::Hide);
                let b = self.bar_id();
                let b = if self.cfg.own_bar(b) { b } else { 0 };
                self.fx.push(Fx::Do(crate::settings::Do::SideEdit(b, n)));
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

    /// Whose side bar is meant: that of the page in the open menu, or the one in the settings.
    pub fn bar_id(&self) -> u32 {
        if self.menu.shown { self.page() } else { self.set.bar }
    }
    /// Anything that closes the programs waits for a second word, if wanted.
    pub fn asks_first(&self, p: PowerDo) -> bool {
        self.cfg.power_ask && matches!(p, PowerDo::Shutdown | PowerDo::Restart | PowerDo::SignOut)
    }
    /// Shortcuts of programs were deleted: nothing here leads there any more, not even an undo.
    fn link_gone(&mut self, gone: &[(String, Option<String>)]) {
        if gone.is_empty() {
            return;
        }
        // from the Explorer, only just now: it may be this one
        self.pin_waiting();
        // these know their target by its place, and places change now
        self.finish_rename(true);
        self.end_side_name();
        self.menu.stack = None;
        if self.popup.shown {
            self.fx.push(Fx::PopupHide);
        }
        if self.scanning {
            self.gone.extend(gone.iter().map(|g| g.0.clone()));
            self.scan_again = true;
        }
        let moved = apps::without(&mut self.apps, &gone.iter().map(|g| g.0.clone()).collect::<Vec<_>>());
        for (t, left) in gone {
            let to = left.as_deref().or_else(|| moved.iter().find(|m| m.0.eq_ignore_ascii_case(t)).map(|m| m.1.as_str()));
            crate::cfg::follow(&mut self.cfg.pins, &mut self.cfg.side, &mut self.cfg.pages, &mut self.cfg.hidden, t, to);
            for (pins, side, pages, hidden) in &mut self.undo {
                crate::cfg::follow(pins, side, pages, hidden, t, to);
            }
            match to {
                Some(to) => {
                    if self.hotkey_of(to).is_some() {
                        self.cfg.hotkeys.retain(|h| !h.target.eq_ignore_ascii_case(t));
                    }
                    self.cfg.hotkeys.iter_mut().filter(|h| h.target.eq_ignore_ascii_case(t)).for_each(|h| h.target = to.into());
                    // not a new program
                    self.usage.seen.entry(to.to_lowercase()).or_insert(0);
                    self.fx.push(Fx::SaveUsage);
                }
                None => self.cfg.hotkeys.retain(|h| !h.target.eq_ignore_ascii_case(t)),
            }
        }
        self.kept = keep_of(&self.cfg);
        self.undo.dedup();
        while self.undo.last() == Some(&self.kept) {
            self.undo.pop();
        }
        self.changed();
    }
    /// Nothing would be lost if the program started anew now.
    pub fn may_restart(&self) -> bool {
        !self.dirty.0 && self.save_at.is_none() && !crate::launch::window_open()
    }
    /// Takes the settings over into everything that runs.
    pub fn apply(&mut self) {
        speak(self.cfg.lang);
        self.mtheme = Theme::menu(&self.cfg);
        self.theme = Theme::from(&self.cfg);
        if !self.demo {
            // read ahead: the menu opens without waiting for it
            self.load_texture();
            crate::shellmenu::renew();
            hook::WIN_KEY.store(self.cfg.win_key, Relaxed);
            hook::CTRL_ESC.store(self.cfg.ctrl_esc, Relaxed);
            hook::SHIFT_NATIVE.store(self.cfg.shift_native, Relaxed);
            self.set_hotkeys(self.set.grab.is_none());
            self.load_button();
            // while its picture is on the way the button stays as it is
            if let Some(b) = self.bar.as_ref().filter(|_| !self.button_waits()) {
                b.set_look(self.look());
            }
        }
        self.set.stale = true;
        if self.set.checked != self.check_key() {
            self.examine_again(900);
        }
        let size = (self.cfg.icon, self.cfg.scale);
        if !self.demo && std::mem::replace(&mut self.icon_size, size) != size {
            self.icons.new_sizes();
            self.icons_ahead();
        }
        if self.menu.shown {
            if self.watched != self.cfg.widgets() {
                self.watch();
            }
            self.load_texture();
            ui::dress(self.menu.h, &self.mtheme, ui::glass_now(self.cfg.glass), self.cfg.corner);
            self.build();
            self.repaint_menu();
        }
    }
    /// Measures what the open menu shows, and listens to the music if it is there.
    fn watch(&mut self) {
        self.watched = self.cfg.widgets().to_vec();
        if self.demo {
            return;
        }
        let has = |w: Widget| self.watched.contains(&w);
        let (system, drives, music) = (has(Widget::System), has(Widget::Drives), has(Widget::Music));
        self.meter.start(system, drives, self.main.0 as isize, WM_STATS, false);
        if music {
            self.player.open(self.main.0 as isize, WM_STATS, false);
        }
    }
    /// Which picture belongs behind the menu, and in what state; empty = none.
    fn picture_key(&self) -> String {
        if self.cfg.wallpaper {
            crate::looks::wallpaper().map(|(p, t)| format!("{:?}|{t}|{p}", self.cfg.effect)).unwrap_or_default()
        } else if self.cfg.picture.is_empty() {
            String::new()
        } else {
            format!("{:?}|{}|{}", self.cfg.effect, stamp(&self.cfg.picture), self.cfg.picture)
        }
    }
    /// The start button as it is to look now.
    pub fn look(&self) -> Look {
        let mut l = Look::from(&self.cfg, self.button.clone());
        // Windows' own rather than a symbol nobody chose, for the moment until the picture is there
        l.on &= !(self.button_waits() && self.button.is_none());
        l
    }
    /// A picture is on its way, and still wanted.
    fn button_waits(&self) -> bool {
        self.asked_button && self.cfg.button && !self.button_key().is_empty()
    }
    fn button_key(&self) -> String {
        let p = &self.cfg.button_picture;
        if self.cfg.button_style != crate::symbol::Style::Image || p.is_empty() {
            return String::new();
        }
        format!("{}|{p}", stamp(p))
    }
    /// Reads the picture of the start button once, on a worker: it may be large or far away.
    pub fn load_button(&mut self) {
        let key = self.button_key();
        if key.is_empty() {
            self.button = None;
            return self.button_of.clear();
        }
        if key == self.button_of && self.button.is_some() {
            return;
        }
        let path = self.cfg.button_picture.clone();
        if self.demo {
            self.button = crate::gfx::load_picture(&path, 768).map(Arc::new);
            self.button_of = key;
            return;
        }
        if std::mem::replace(&mut self.asked_button, true) {
            return;
        }
        let (slot, h) = (self.got_button.clone(), self.main.0 as isize);
        util::spawn_com("picture", move || {
            let i = crate::gfx::load_picture(&path, 768);
            *slot.lock().unwrap() = Some((key, i));
            post(h, WM_ICONS, 0);
        });
    }
    fn button_came(&mut self) {
        let Some((key, i)) = self.got_button.lock().unwrap().take() else { return };
        self.asked_button = false;
        if key != self.button_key() {
            self.load_button();
        } else {
            self.button = i.map(Arc::new);
            self.button_of = key;
        }
        if let Some(b) = self.bar.as_ref().filter(|_| !self.button_waits()) {
            b.set_look(self.look());
        }
        self.repaint_set();
    }
    /// The picture behind the menu, no larger than needed; it stays, so opening waits for nothing.
    pub fn load_texture(&mut self) {
        if self.demo && self.cfg.wallpaper {
            return;
        }
        let key = self.picture_key();
        if key.is_empty() {
            self.texture = None;
            return self.texture_of.clear();
        }
        if key == self.texture_of && self.texture.is_some() {
            return;
        }
        let (path, e) = (key.splitn(3, '|').nth(2).unwrap_or_default().to_string(), self.cfg.effect);
        if self.demo {
            self.texture = crate::looks::read(&path, e).map(Arc::new);
            self.texture_of = key;
            return;
        }
        // the menu does not wait for it; until then the old one stays
        if std::mem::replace(&mut self.asked_texture, true) {
            return;
        }
        let (slot, h) = (self.got_texture.clone(), self.main.0 as isize);
        util::spawn_com("picture", move || {
            let i = crate::looks::read(&path, e);
            *slot.lock().unwrap() = Some((key, i));
            post(h, WM_ICONS, 0);
        });
    }
    fn texture_came(&mut self) {
        let Some((key, i)) = self.got_texture.lock().unwrap().take() else { return };
        self.asked_texture = false;
        if key != self.picture_key() {
            // something else is wanted by now
            return self.load_texture();
        }
        if let Some(i) = i {
            self.texture_range = crate::looks::range(&i);
            self.texture = Some(Arc::new(i));
            self.texture_of = key;
            self.set.stale = true;
            self.repaint_set();
            self.repaint_menu();
        } else if !self.cfg.wallpaper {
            // not the one chosen before
            if self.texture.take().is_some() {
                self.set.stale = true;
                self.repaint_set();
                self.repaint_menu();
            }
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
            let r = apps::scan();
            if r.1 {
                apps::keep(&r.0);
            }
            crate::designs::sweep(&util::home_dir(), &crate::designs::pictures());
            *slot.lock().unwrap() = Some(r);
            post(h, WM_LIST, 0);
        });
        self.ask_user();
    }
    /// Opening the menu: does the list still have holes after all the tries? The folder in the network
    /// may be there by now.
    fn list_due(&self) -> bool {
        self.short_scans > 5 && self.short_at.is_some_and(|t| t.elapsed().as_secs() > 60)
    }
    /// Opening the menu: is the full name to be asked for again?
    fn name_due(&self) -> bool {
        let (n, t) = self.user_tries;
        !self.user.full && n < 10 && t.is_some_and(|t| t.elapsed().as_secs() > 60)
    }
    /// On its own thread: it may ask the network.
    fn ask_user(&mut self) {
        self.user_tries.1 = Some(Instant::now());
        if !std::mem::replace(&mut self.asked_user, true) {
            let (slot, h) = (self.got_user.clone(), self.main.0 as isize);
            util::spawn_com("user", move || {
                *slot.lock().unwrap() = Some(crate::user::read());
                post(h, WM_ICONS, 0);
            });
        }
    }
    fn scan_done(&mut self) {
        self.scanning = false;
        let gone = std::mem::take(&mut self.gone);
        let Some((mut v, whole)) = self.scanned.lock().unwrap().take() else { return };
        apps::without(&mut v, &gone);
        // right after signing in the shell may have little to tell: ask again, a few times
        self.short_scans = if whole { 0 } else { self.short_scans + 1 };
        self.short_at = (!whole).then(Instant::now);
        let again = (1..6).contains(&self.short_scans);
        if again {
            unsafe { SetTimer(Some(self.main), T_SCAN, 1500 << self.short_scans, None) };
        }
        self.ready |= !again || !v.is_empty();
        if std::mem::take(&mut self.icons_old) {
            // shown as they are until the new ones are there
            self.icons.renew();
        }
        // a list with holes takes the place of a good one only when it stays that way
        if !v.is_empty() && (whole || self.apps.is_empty() || !again) {
            let changed = v != self.apps;
            self.apps = v;
            if changed || !self.listed {
                let now = util::unix_now();
                // what only comes later is not new
                if whole && self.usage.note(self.apps.iter().flat_map(|a| std::iter::once(&a.target).chain(&a.also)).cloned(), now) {
                    self.fx.push(Fx::SaveUsage);
                }
                self.note_names();
                if whole {
                    self.own_targets();
                }
            }
            if self.fresh && !again && self.cfg.pins.is_empty() {
                self.first_pins();
            }
        }
        // (no programs at all is an answer too)
        if !again && !std::mem::replace(&mut self.listed, true) {
            self.examine_again(0);
        }
        // a Start menu folder in the network can be read: now it can be watched without waiting
        if whole && !self.demo && !FOLDERS_READ.swap(true, Relaxed) {
            unsafe { SetTimer(Some(self.main), T_ENLIST, 50, None) };
        }
        self.fresh &= again;
        if !again && !self.cfg.first_done {
            self.cfg.first_done = true;
            self.fx.push(Fx::SaveConfig);
        }
        if self.scan_again {
            self.scan_again = false;
            self.scan();
        }
        self.set.stale = true;
        if self.menu.shown {
            self.build();
            self.repaint_menu();
        }
        self.icons_ahead();
    }
    /// Fetches the icons of all programs, in the size they will have in the menu.
    fn icons_ahead(&mut self) {
        // not opened yet: most likely on the main screen
        let dpi = self.dpi.unwrap_or_else(|| ui::dpi_scale(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }));
        let k = dpi * self.cfg.scale as f32 / 100.0;
        let px = |size: u32| (size as f32 * k).round().max(1.0) as u32;
        let (row, tile) = (px(self.cfg.icon as u32), px(self.cfg.icon.max(32) as u32));
        let pins: Vec<String> = self.cfg.all_pins().filter(|p| p.icon.is_empty() && crate::known::find(&p.target).is_none() && crate::menu::web_address(&p.target).is_none()).map(|p| p.target.clone()).collect();
        self.icons.ahead(pins.iter().map(|t| t.as_str()), row);
        self.icons.ahead(pins.iter().map(|t| t.as_str()), tile);
        self.icons.ahead(self.apps.iter().map(|a| a.target.as_str()), row);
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
        // nobody did this by hand: there is nothing to take back, and taking back something else leaves it
        for (pins, ..) in self.undo.iter_mut().filter(|u| u.0.iter().all(|g| g.items.is_empty())) {
            *pins = self.cfg.pins.clone();
        }
        self.quiet_change();
    }
    /// Without a readable file nothing is saved: better a no than a pin that is gone after the next start.
    fn takes_pins(&self) -> bool {
        !self.locked || self.demo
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
        self.icons.noting = true;
        self.draw_menu(&s, true);
        self.icons.noting = false;
        s.blit(dc);
        self.peek_check();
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
        self.icons.noting = self.menu.shown;
        self.draw_popup(&s);
        self.icons.noting = false;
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
            let new = with(|a| {
                let was = a.theme;
                a.day_now();
                a.apply();
                a.repaint_set();
                was != a.theme
            });
            if new == Some(true) {
                crate::settings::redress();
            }
        }
        Fx::Hide => hide(),
        Fx::Go(g) => launch::go(g),
        Fx::Scene(v) => crate::scene::start(v),
        Fx::Power(p, u) => {
            save();
            launch::power(p, u, peek(|a| a.main).unwrap_or_default());
        }
        Fx::PopupShow => popup_show(),
        Fx::PopupHide => popup_hide(),
        Fx::Fit => fit_menu(),
        Fx::Later => crate::later::tick(),
        Fx::Settings(p) => crate::settings::open(p),
        Fx::Do(d) => crate::settings::perform(d),
        Fx::Quit => unsafe {
            let _ = DestroyWindow(main);
        },
    }
}

/// Writes what is waiting to be written, also what failed a moment ago.
pub fn save() {
    peek(|a| a.dirty.0 |= a.save_at.take().is_some());
    save_due();
}
fn save_due() {
    let new = peek(|a| {
        // from the Explorer, only just now
        let new = a.pin_waiting();
        if new {
            a.dirty.0 = true;
        }
        if let Some(t) = a.write_due(&util::home_dir()) {
            unsafe { SetTimer(Some(a.main), T_SAVE, t.as_millis() as u32, None) };
        }
        new
    });
    if new == Some(true) {
        // an open menu shows it at once
        with(|_| {});
    }
}
impl App {
    /// Writes what is due, and tells when to come again for what could not be written.
    fn write_due(&mut self, home: &std::path::Path) -> Option<Duration> {
        if self.save_at.is_some_and(|t| t <= Instant::now()) {
            self.dirty.0 = true;
        }
        if std::mem::take(&mut self.dirty.0) && !self.locked && !self.demo {
            self.save_cfg(home);
        }
        let mut next = self.save_at.map(|t| t.saturating_duration_since(Instant::now()) + Duration::from_millis(20));
        if std::mem::take(&mut self.dirty.1) && !self.demo && !self.usage.save(home) {
            // held by another program: again in a while
            self.dirty.1 = true;
            next = Some(next.map_or(AGAIN, |t| t.min(AGAIN)));
        }
        next
    }
    fn save_cfg(&mut self, home: &std::path::Path) {
        let failed = !crate::cfg::save_to(&home.join("config.json"), &self.cfg);
        if failed {
            // a full disk, a file held by another program: again in a while
            util::log("settings: again in 30 seconds");
        }
        self.save_at = failed.then(|| Instant::now() + AGAIN);
        if self.unsaved != failed {
            self.unsaved = failed;
            self.repaint_set();
        }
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
        crate::say::popup_closed(h);
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
        // (peek: what is queued waits, a menu that closes has to be gone first)
        peek(|a| {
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

/// `tray`: the taskbar whose button was clicked; None = by keyboard.
pub fn toggle(tray: Option<isize>) {
    let Some((shown, quiet)) = peek(|a| (a.menu.shown, a.cfg.quiet_fullscreen)) else { return };
    if shown {
        hide();
    } else if !(tray.is_none() && quiet && hook::full_screen_game()) {
        show(tray, View::Home);
    }
}

pub fn show(tray: Option<isize>, view: View) {
    popup_hide();
    let ready = peek(|a| {
        let mut found = a.bar.as_ref().map(|b| b.found()).unwrap_or_default();
        unsafe {
            // the Explorer may be gone, and its taskbars with it
            found.retain(|f| IsWindow(Some(HWND(f.tray as *mut _))).as_bool());
            let front = a.screen.map_or_else(|| MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY), |s| HMONITOR(s as *mut _));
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
            a.dpi = Some(ui::dpi_scale(m));
            a.icons.again();
            a.instead = None;
            // right after signing in the company may not have told it (many accounts have none)
            if !a.demo && a.list_due() {
                a.scan();
            }
            if !a.demo && a.name_due() {
                a.user_tries.0 += 1;
                a.ask_user();
            }
            a.menu.limit = (work.bottom - work.top) as f32 / k - 2.0 * a.cfg.gap as f32 - 4.0;
            // where it was left, if wanted
            a.menu.view = if view == View::Home && a.cfg.last_view && a.usage.all { View::All } else { view };
            a.menu.wide = (work.right - work.left) as f32 / k;
            a.menu.q.clear();
            a.menu.active = None;
            a.menu.by_key = false;
            a.menu.down = None;
            a.menu.drag = None;
            a.menu.bar = None;
            a.menu.rename = None;
            a.menu.open.clear();
            a.menu.stack = None;
            a.menu.month = 0;
            a.menu.roots.clear();
            let n = crate::widgets::now();
            (a.menu.meant, a.menu.page) = crate::menu::opening_page(&a.cfg, a.usage.page, n.hour, crate::widgets::weekday(n.date));
            a.menu.minute = n.time;
            a.watch();
            a.menu.panes = Default::default();
            // where the pointer is now does not choose anything
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            a.mtheme = Theme::menu(&a.cfg);
            a.load_texture();
            // a picture on the network may be there by now
            if a.button.is_none() {
                a.load_button();
            }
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
            a.menu.spot = Some((mon, work, b, centered));
            a.menu.sized = Some((a.menu.w, a.menu.hgt));
            a.menu.surface = None;
            a.active = false;
            a.tries = 0;
            // it slides in from the taskbar's side
            let dir = if b.is_some_and(|b| b.1.top + b.1.bottom < mon.top + mon.bottom && b.1.right - b.1.left > b.1.bottom - b.1.top) { -1 } else { 1 };
            // beside an upright taskbar the upper edge stands at the button
            a.menu.hangs = dir == -1 || b.is_some_and(|b| b.1.bottom - b.1.top > b.1.right - b.1.left);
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
        // (always: a clock or a time to shut down may come while it is open)
        SetTimer(Some(h), T_TICK, 1000, None);
        if peek(|a| a.slide.is_some()) == Some(true) {
            SetTimer(Some(h), T_SLIDE, 8, None);
        }
    }
}

/// Another song, or none any more: the open menu makes room for it or closes the gap. The edge
/// at the taskbar stays where it is.
fn song_changed() {
    with(|a| {
        if !a.menu.shown || !a.cfg.widgets().contains(&Widget::Music) {
            return;
        }
        let on = match a.menu.active {
            Some(crate::menu::Spot::Cell(i)) => a.menu.cells.get(i).map(|c| c.what.clone()),
            _ => None,
        };
        a.build();
        if let Some(w) = on {
            a.menu.active = a.menu.cells.iter().position(|c| c.what == w).map(crate::menu::Spot::Cell);
        }
    });
}
/// The open menu needs more or less room than it has: the edge at the taskbar stays, and all of it
/// stays on the screen. A new width places it anew.
fn fit_menu() {
    let r = peek(|a| {
        let mut r = RECT::default();
        if !a.menu.shown {
            return None;
        }
        unsafe { GetWindowRect(a.menu.h, &mut r) }.ok()?;
        let (w, h) = a.menu_px();
        let (d, wide) = (r.bottom - r.top - h, r.right - r.left != w);
        if d == 0 && !wide {
            return None;
        }
        let from = a.slide.as_ref().map_or(r.top, |s| s.2);
        let (x, y) = match &a.menu.spot {
            Some((mon, work, button, centered)) if wide => placement(&a.cfg, mon, work, *button, w, h, a.menu.scale, *centered),
            _ => {
                let (_, work) = ui::monitor_info(unsafe { MonitorFromWindow(a.menu.h, MONITOR_DEFAULTTONEAREST) });
                (r.left, from + moved(from, d, a.menu.hangs, h, (work.top, work.bottom)))
            }
        };
        let (right, down) = (x - r.left, y - from);
        if let Some(s) = &mut a.slide {
            (s.1, s.2) = (x, y);
        }
        a.menu.mouse.0 -= right as f32 / a.menu.scale;
        a.menu.mouse.1 -= down as f32 / a.menu.scale;
        Some((a.menu.h, x, r.top + down, w, h))
    });
    if let Some(Some((h, x, y, w, hh))) = r {
        unsafe {
            let _ = SetWindowPos(h, None, x, y, w, hh, SWP_NOACTIVATE | SWP_NOZORDER);
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, false);
        }
    }
}
/// How far the upper edge goes when the height changes by `d` to `h`.
fn moved(top: i32, d: i32, hangs: bool, h: i32, work: (i32, i32)) -> i32 {
    let to = if hangs { top } else { top + d };
    to.min(work.1 - h).max(work.0) - top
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
        a.hovered = None;
        let left = (a.page_left(), a.all_left());
        if (a.usage.page, a.usage.all) != left {
            (a.usage.page, a.usage.all) = left;
            a.fx.push(Fx::SaveUsage);
        }
        a.meter.stop();
        a.player.close();
        // the preview in the settings asks for itself again
        a.set.asked_song = false;
        a.store.ask("", 0, 0);
        if let Some(b) = &a.bar {
            b.set_open(false);
        }
        Some(a.menu.h)
    });
    popup_hide();
    if let Some(Some(h)) = r {
        // only peek until it is gone: a dialog waiting in the queue would open with the menu in front
        peek(|a| a.peek.want.clear());
        crate::peek::hide();
        crate::say::closed();
        unsafe {
            let _ = KillTimer(Some(h), T_FRONT);
            let _ = KillTimer(Some(h), T_SLIDE);
            let _ = KillTimer(Some(h), T_TICK);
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
                let keep: std::collections::HashSet<String> =
                    a.cfg.all_pins().flat_map(|p| [p.target.clone(), crate::icons::own(&p.icon)]).chain(a.cfg.all_sides().flat_map(|s| [s.target.clone(), crate::icons::own(&s.icon)])).chain(a.cfg.all_sides().filter_map(|s| crate::known::find(&s.target)).map(crate::menu::known_icon)).chain(a.apps.iter().map(|x| x.target.clone())).collect();
                a.icons.trim(|t| keep.contains(t));
                a.icons.drop_sizes();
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
            WM_PAINT => {
                paint(h, |a, dc| if a.menu.shown { a.paint_menu(dc) });
                crate::say::changed(h, Win::Menu);
            }
            WM_GETOBJECT => return crate::say::answer(h, Win::Menu, w, l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)),
            WM_SAY => crate::say::act(Win::Menu, l.0 as i32, w.0 == 1),
            WM_ERASEBKGND => return LRESULT(1),
            // no frame of its own
            WM_NCCALCSIZE if w.0 != 0 => {}
            WM_ACTIVATE => {
                let on = loword(w.0 as isize) != 0;
                peek(|a| a.active = on);
                if !on {
                    if peek(|a| a.menu.shown).unwrap_or_default() && still_ours() {
                        hurry();
                    } else {
                        hide();
                    }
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
            WM_GESTURENOTIFY | WM_GESTURE => {
                let Some(s) = ui::swipe(h, m, l) else { return DefWindowProcW(h, m, w, l) };
                with(|a| {
                    let k = a.menu.scale;
                    a.menu_swipe(s.d / k, s.x as f32 / k, s.y as f32 / k, s.begin)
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
            // meant for Windows' menu, which was in front a moment ago
            WM_KEYDOWN if w.0 as u16 == VK_ESCAPE.0 && GetMessageExtraInfo().0 as usize == hook::MAGIC => {}
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(w.0 as u16);
                with(|a| {
                    // held down, the space bar is still the one that chose
                    a.popup.space &= vk == VK_SPACE && l.0 >> 30 & 1 == 1;
                    let held = l.0 >> 30 & 1 == 1;
                    if a.popup.shown { a.popup_down(vk, held) } else { a.menu_key(vk) }
                });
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
                with(|a| if a.menu.shown && !a.popup.shown { a.menu_char(w.0 as u16) });
            }
            WM_TIMER => match w.0 {
                T_AGAIN => {
                    let _ = KillTimer(Some(h), T_AGAIN);
                    let _ = InvalidateRect(Some(h), None, false);
                }
                T_SLIDE => slide(h),
                T_FRONT => watch_front(h),
                T_TICK => {
                    with(|a| {
                        let t = crate::widgets::now().time;
                        if t != a.menu.minute {
                            a.menu.minute = t;
                            a.repaint_menu();
                        }
                        if a.later_label() != a.menu.later {
                            a.build();
                            a.repaint_menu();
                        }
                    });
                }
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

/// The menu was opened in place of Windows' own. `over`: what the mouse was over before.
fn in_place(over: HWND) {
    let u = hook::under();
    let on = over.0 as isize == u;
    peek(|a| a.instead = a.menu.shown.then(|| (Instant::now(), u, on)));
    hurry();
}
/// The window the mouse is over.
fn at_mouse() -> HWND {
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        GetAncestor(WindowFromPoint(p), GA_ROOT)
    }
}
/// Windows' menu tells that it is open: still because of the press our menu opened for?
fn just_in_place() -> bool {
    peek(|a| a.menu.shown && a.instead.is_some_and(|(t, ..)| t.elapsed().as_millis() < 1000)) == Some(true)
}
/// The menu is not in front. Did Windows do that while its own menu closed, or somebody who went elsewhere?
fn still_ours() -> bool {
    let Some((t, under, was)) = peek(|a| a.instead).flatten() else { return false };
    let ms = t.elapsed().as_millis();
    let to = if cfg!(test) { hook::Front::Before } else { hook::front(under) };
    hook::given_back(Some(ms), !cfg!(test) && went(ms, was), to)
}
/// Is somebody clicking, or opening Windows' search?
fn went(ms: u128, was: bool) -> bool {
    unsafe {
        let down = |k: &[VIRTUAL_KEY]| k.iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0);
        if down(&[VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]) || down(&[VK_LWIN, VK_RWIN]) && down(&[VK_S, VK_Q]) {
            return true;
        }
        hook::clicked_unseen(ms, was, at_mouse() == GetForegroundWindow())
    }
}
/// Windows' own menu is closing: only while it does, the focus is free to be taken. So the open menu
/// asks for it often for a while.
fn hurry() {
    if let Some(Some(h)) = peek(|a| {
        a.tries = -30;
        a.menu.shown.then_some(a.menu.h)
    }) {
        unsafe { SetTimer(Some(h), T_FRONT, 15, None) };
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
        // it never had the focus, and by now another window has
        if let Some((t, under, _)) = peek(|a| a.instead).flatten() {
            if t.elapsed().as_millis() < 3000 && hook::front(under) == hook::Front::Other {
                return hide();
            }
        }
        let n = peek(|a| {
            a.tries += 1;
            a.tries
        });
        if n == Some(0) {
            SetTimer(Some(h), T_FRONT, 120, None);
        }
        if n.is_some_and(|n| n <= 4) {
            front(h);
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let over = GetAncestor(WindowFromPoint(p), GA_ROOT);
        let (popup, side) = peek(|a| (a.popup.h, a.peek.h)).unwrap_or_default();
        // the start button closes the menu itself when it is let go
        if GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 && over != h && over != popup && over != side && !crate::taskbar::is_button(WindowFromPoint(p)) {
            hide();
        }
    }
}

unsafe extern "system" fn popup_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                paint(h, |a, dc| if a.popup.shown { a.paint_popup(dc) });
                crate::say::changed(h, Win::Popup);
            }
            WM_GETOBJECT => return crate::say::answer(h, Win::Popup, w, l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)),
            WM_SAY => crate::say::act(Win::Popup, l.0 as i32, w.0 == 1),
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
            WM_GESTURENOTIFY | WM_GESTURE => {
                let Some(s) = ui::swipe(h, m, l) else { return DefWindowProcW(h, m, w, l) };
                with(|a| {
                    a.popup.down = false;
                    // the wheel moves 72 at a time
                    a.popup_wheel(s.d / a.popup.scale / 72.0)
                });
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
            WM_TOGGLE => {
                if peek(|a| a.just_opened()) != Some(true) {
                    toggle(None);
                }
                if peek(|a| a.menu.shown) != Some(true) {
                    hook::done();
                }
            }
            WM_CLICK => click(w.0, l.0),
            WM_HOTKEY => {
                with(|a| a.hotkey_pressed(w.0));
            }
            WM_CMD => match w.0 {
                1 => toggle(None),
                2 => crate::settings::open(0),
                3 => {
                    let _ = DestroyWindow(h);
                }
                _ => {}
            },
            WM_COPYDATA => {
                if peek(|a| a.takes_pins()) == Some(false) || !crate::shellmenu::receive(l) {
                    return LRESULT(0);
                }
                // several files at once come one after the other, and are taken back together
                SetTimer(Some(h), T_PIN, 400, None);
                return LRESULT(1);
            }
            WM_NATIVE => {
                if w.0 != 0 {
                    // the key was pressed over a program with administrator rights; Windows' menu is
                    // closed already
                    let _ = KillTimer(Some(h), T_NATIVE);
                    if peek(|a| hook::new_press(a.told(), true) || a.told.is_some_and(|(_, t)| hook::pressed_since(t))) == Some(true) {
                        peek(|a| a.screen = Some(l.0));
                        // 2: over a game, asked before Windows' menu took its screen
                        if peek(|a| !a.just_opened() && (w.0 == 1 || a.menu.shown || !a.cfg.quiet_fullscreen)) == Some(true) {
                            let over = at_mouse();
                            toggle(None);
                            in_place(over);
                        }
                        peek(|a| {
                            a.screen = None;
                            a.told = Some((true, hook::ticks()));
                        });
                    }
                    return LRESULT(0);
                }
                // Windows' own menu came although the key is ours: we did not see the key
                // (or somebody clicked Windows' button on a screen where it was left alone)
                let meant = peek(|a| a.cfg.button && a.cfg.win_key && (a.cfg.button_all || !crate::taskbar::on_other_bar()));
                if meant == Some(true) && hook::ours() {
                    let again = peek(|a| a.told.is_some_and(|(_, t)| hook::reopened(t))) == Some(true);
                    // (pressed anew, and closed again while that was still to be told)
                    let start = hook::is_start(&hook::front_program()) || again && hook::escaped();
                    match hook::follow(start, hook::more_to_come(), l.0) {
                        Some(true) => {
                            hook::close_native();
                            // Windows may have dropped the hook
                            hook::renew();
                            if !again && just_in_place() {
                                // a busy PC: still the same press
                                hurry();
                            } else if again || peek(|a| hook::new_press(a.told(), false)) == Some(true) {
                                let over = at_mouse();
                                toggle(None);
                                in_place(over);
                                peek(|a| a.told = Some((false, hook::ticks())));
                            }
                        }
                        None => {
                            SetTimer(Some(h), T_NATIVE, 20, None);
                            peek(|a| a.native = l.0 + 1);
                        }
                        Some(false) => {}
                    }
                }
            }
            WM_ICONS => {
                with(|a| {
                    a.texture_came();
                    a.thumbs_came();
                    a.button_came();
                    if let Some(u) = a.got_user.lock().unwrap().take() {
                        a.asked_user = false;
                        a.user = u;
                        a.repaint_menu();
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
            WM_PEEK => crate::peek::came(w.0 == 1),
            WM_CHECKS => {
                with(|a| a.checks_came());
            }
            WM_SCENE => {
                with(|a| a.rooms_came());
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
            WM_GONE => {
                let v = std::mem::take(&mut *crate::launch::GONE.lock().unwrap());
                with(|a| a.link_gone(&v));
            }
            WM_STATS => {
                if w.0 == 1 {
                    song_changed();
                }
                with(|a| {
                    a.repaint_menu();
                    // the preview in the settings shows the values too
                    if !a.menu.shown && !a.set.h.is_invalid() {
                        a.set.stale = true;
                        a.repaint_set();
                    }
                });
            }
            WM_CHOSEN => crate::settings::picture_chosen(),
            WM_REFUSED => crate::later::refused(),
            WM_TASKS => {
                with(|a| {
                    if let Some(v) = a.got_tasks.lock().unwrap().take() {
                        a.tasks = v;
                    }
                    a.more_files();
                });
            }
            WM_SHELL => {
                // what it says does not matter, but its memory has to be given back
                let l = SHChangeNotification_Lock(HANDLE(w.0 as *mut _), l.0 as u32, None, None);
                if !l.is_invalid() {
                    let _ = SHChangeNotification_Unlock(l);
                }
                peek(|a| a.icons_old = true);
                // installing brings many of these: read once it is quiet
                SetTimer(Some(h), T_SCAN, 2500, None);
            }
            WM_UPDATE => crate::settings::update_changed(),
            WM_TIMER => match w.0 {
                T_SAVE => {
                    let _ = KillTimer(Some(h), T_SAVE);
                    save_due();
                }
                T_PIN => {
                    let _ = KillTimer(Some(h), T_PIN);
                    with(|a| a.pin_waiting());
                }
                T_ENLIST => enlist(h, false),
                T_SCAN => {
                    let _ = KillTimer(Some(h), T_SCAN);
                    with(|a| a.scan());
                }
                T_THEME => {
                    let _ = KillTimer(Some(h), T_THEME);
                    with(|a| {
                        a.day_now();
                        a.apply();
                        a.repaint_set();
                    });
                    crate::settings::redress();
                }
                T_UPDATE => {
                    with(|a| a.day_now());
                    crate::settings::update_tick();
                }
                T_LATER => crate::later::tick(),
                T_NATIVE => {
                    let _ = KillTimer(Some(h), T_NATIVE);
                    if let Some(n) = peek(|a| a.native) {
                        let _ = PostMessageW(Some(h), WM_NATIVE, WPARAM(0), LPARAM(n));
                    }
                }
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
            WM_DISPLAYCHANGE => {
                with(|a| {
                    a.dpi = None;
                    a.icons.new_sizes();
                    a.icons_ahead();
                });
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
                    crate::later::tick();
                    with(|a| a.day_now());
                }
                return LRESULT(1);
            }
            WM_TIMECHANGE => {
                crate::later::tick();
                with(|a| a.day_now());
            }
            WM_ENDSESSION => {
                if w.0 != 0 {
                    // a name being typed is kept
                    hide();
                    // whatever ends Windows now: the next start begins anew
                    with(|a| a.later_set(None));
                    save();
                    crate::update::settle();
                }
            }
            WM_DESTROY => {
                hide();
                save();
                crate::update::settle();
                hook::stop();
                peek(|a| a.bar.take()).flatten().map(|b| b.stop());
                PostQuitMessage(0);
            }
            _ if m != 0 && m == EXPLORER.load(Relaxed) => {
                // the Explorer started anew and knows nothing of our wish for messages
                enlist(h, true);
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
        1 => {
            if peek(|a| a.just_opened()) != Some(true) {
                toggle(Some(tray));
            }
        }
        5 => {
            if peek(|a| !a.menu.shown && a.cfg.hover_open) == Some(true) {
                show(Some(tray), View::Home);
                peek(|a| a.hovered = Some(Instant::now()));
            }
        }
        2 => {
            hide();
            hook::to_bar(tray);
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
                hook::to_bar(tray);
                hook::open_native();
            }
        },
        _ => {}
    }
}

/// What the shell is asked to tell. Right after signing in it may not be ready for that: tried again until
/// all of it is there. `anew`: nothing asked before counts any more.
fn enlist(h: HWND, anew: bool) {
    #[derive(Default)]
    struct Asked {
        native: Option<(windows::Win32::UI::Shell::IAppVisibility, u32)>,
        locked: bool,
        shell: bool,
        /// but for folders in the network
        near: bool,
        tries: u32,
    }
    thread_local!(static ASKED: RefCell<Asked> = RefCell::default());
    let mut a = ASKED.take();
    if anew {
        (a.shell, a.tries) = (false, 0);
        // a list is read after this, and tells whether the network answers
        FOLDERS_READ.store(false, Relaxed);
    }
    if anew || a.native.is_none() {
        a.native = hook::watch_native(a.native.take());
    }
    if !a.locked {
        a.locked = unsafe { WTSRegisterSessionNotification(h, NOTIFY_FOR_THIS_SESSION) }.is_ok();
    }
    let read = FOLDERS_READ.load(Relaxed);
    if !a.shell || a.near && read {
        let late = a.tries > 0 && !a.shell;
        (a.shell, a.near) = unsafe { watch_shell(h, read) };
        if a.shell && late {
            // what happened until now was not told
            unsafe { SetTimer(Some(h), T_SCAN, 2500, None) };
        }
    }
    let all = a.shell && a.locked && a.native.is_some();
    a.tries += 1;
    unsafe {
        if all || a.tries > 8 {
            if !all {
                util::log(&format!("not told by the shell: programs {}, locking {}, menu {}", a.shell, a.locked, a.native.is_some()));
            }
            let _ = KillTimer(Some(h), T_ENLIST);
        } else {
            SetTimer(Some(h), T_ENLIST, 5000 << (a.tries - 1).min(4), None);
        }
    }
    ASKED.set(a);
}

static FOLDERS_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Asks to be told when programs are installed or removed: whether that worked for all of the places, and
/// whether one in the network was left out (`far`: it answers).
unsafe fn watch_shell(h: HWND, far: bool) -> (bool, bool) {
    thread_local!(static ASKED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) });
    unsafe {
        for id in ASKED.with(|v| v.take()) {
            let _ = SHChangeNotifyDeregister(id);
        }
        let (mut all, mut near) = (true, false);
        let mut names = vec!["shell:AppsFolder".to_string()];
        for p in apps::menu_folders_to_be() {
            let Some(p) = p else {
                all = false;
                continue;
            };
            let s = p.to_string_lossy().into_owned();
            if util::is_remote(&s) && !far {
                near = true;
            } else if util::is_remote(&s) || p.exists() || crate::cfg::away(&p) {
                names.push(s);
            }
        }
        for n in names {
            let w = util::wide(&n);
            let mut id = std::ptr::null_mut();
            let before = ASKED.with(|v| v.borrow().len());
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
            all &= ASKED.with(|v| v.borrow().len()) > before;
        }
        (all, near)
    }
}

pub fn windows_of_app(h: HWND) -> windows::core::Result<(HWND, HWND)> {
    unsafe {
        ui::register(w!("GimboStartMenu"), Some(menu_proc), true);
        ui::register(w!("GimboStartPopup"), Some(popup_proc), true);
        ui::register(w!("GimboStartPeek"), Some(crate::peek::proc), true);
        ui::register(w!("GimboStartNotice"), Some(crate::later::proc), true);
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
        EXPLORER.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        for m in [WM_CMD, WM_COPYDATA, EXPLORER.load(Relaxed)] {
            let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
        }
        let mut l = load();
        let fresh = l.fresh;
        if fresh {
            import(&mut l.cfg);
        }
        let mut a = App::new(h, l)?;
        (a.menu.h, a.popup.h) = windows_of_app(h)?;
        a.peek.h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("GimboStartPeek"), w!(""), WS_POPUP, 0, 0, 10, 10, Some(a.menu.h), None, None, None)?;
        a.notice.h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("GimboStartNotice"), w!("Gimbo Start"), WS_POPUP, 0, 0, 10, 10, None, None, None, None)?;
        a.later_kept();
        if a.usage.now_by(update::current(), &crate::cfg::path()) {
            a.fx.push(Fx::SaveUsage);
        }
        a.day_now();
        hook::OWN.store(a.menu.h.0 as isize, Relaxed);
        a.apply();
        a.bar = Some(Taskbar::start(a.look(), h, WM_CLICK));
        if fresh {
            a.dirty.0 = true;
        } else {
            a.apps = apps::kept();
            a.ready = !a.apps.is_empty();
        }
        a.scan();
        put(a);
        crate::early::fit();
        hook::start(h, WM_TOGGLE, WM_NATIVE);
        enlist(h, false);
        SetTimer(Some(h), T_UPDATE, 60_000, None);
        if fresh {
            SetTimer(Some(h), T_SAVE, 600, None);
        }
        with(|a| update::cleanup(&a.update));
        crate::later::tick();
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

/// Is there still something to be pinned at the start? The very first one may have ended before the
/// programs were read; whoever has seen them took the pins off.
pub fn first_time(l: &Loaded, u: &Usage) -> bool {
    l.fresh || !l.locked && !l.cfg.first_done && l.cfg.pins.is_empty() && u.seen.is_empty() && !u.locked
}

/// The language of everything shown from now on.
pub fn speak(l: Lang) {
    util::set_german(match l {
        Lang::Auto => util::windows_is_german(),
        l => l == Lang::De,
    });
}

/// When a picture was last changed; on the network nobody asks, that may take long.
fn stamp(p: &str) -> u128 {
    let f = util::expand(p);
    if util::is_remote(&f) {
        return 0;
    }
    std::fs::metadata(&f).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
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
    /// The Windows key over a game with administrator rights: nothing opens, and what is remembered
    /// for that one press does not stay.
    #[test]
    fn key_over_a_game_with_more_rights() {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Config::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.cfg.quiet_fullscreen = true;
        put(a);
        let send = |w: usize, l: isize| unsafe { main_proc(HWND::default(), WM_NATIVE, WPARAM(w), LPARAM(l)) };
        let state = || peek(|a| (a.menu.shown, a.screen, a.told.map(|t| t.0))).unwrap();
        send(2, 77);
        assert_eq!(state(), (false, None, Some(true)));
        // the other message is about the same press
        peek(|a| a.told = Some((false, hook::ticks())));
        send(2, 77);
        assert_eq!(state(), (false, None, Some(false)));
        take();
    }
    /// Many lists may be read before the company answers: opening the menu still asks.
    #[test]
    fn the_full_name_is_asked_for_when_the_menu_opens() {
        let mut a = demo(0);
        let ago = |s| Instant::now().checked_sub(std::time::Duration::from_secs(s));
        assert!(!a.name_due());
        for _ in 0..10 {
            a.ask_user();
        }
        assert!(!a.name_due());
        a.user_tries.1 = ago(61);
        assert!(a.name_due());
        a.user_tries.0 = 10;
        assert!(!a.name_due());
        a.user_tries.0 = 0;
        a.user.full = true;
        assert!(!a.name_due());
    }
    /// The Esc for Windows' menu may arrive in ours; typed, it closes it.
    #[test]
    fn the_esc_for_windows_is_not_for_us() {
        let mut a = demo(0);
        a.menu.shown = true;
        put(a);
        let esc = || unsafe { menu_proc(HWND::default(), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0)) };
        let was = unsafe { SetMessageExtraInfo(LPARAM(hook::MAGIC as isize)) };
        esc();
        assert!(peek(|a| a.menu.shown) == Some(true));
        unsafe { SetMessageExtraInfo(was) };
        esc();
        assert!(peek(|a| a.menu.shown) == Some(false));
        take();
    }
    /// Told by the shell, the icons are renewed even when the list is the same; not otherwise.
    #[test]
    fn an_updated_program_gets_its_new_icon() {
        let mut a = demo(0);
        a.icons.put("a.lnk", 24, crate::symbol::Img::new(1, 1, vec![0]));
        for (told, want) in [(false, false), (true, true)] {
            a.icons_old = told;
            *a.scanned.lock().unwrap() = Some((vec![store("A", "", "a.lnk")], true));
            a.scan_done();
            assert!(a.icons.is_old("a.lnk", 24) == want && !a.icons_old);
        }
    }
    /// Windows gives the focus back to the program in front, twice: the menu that just opened stays.
    #[test]
    fn focus_given_back_leaves_the_menu_open() {
        let mut a = demo(0);
        a.menu.shown = true;
        put(a);
        let lose = || unsafe { menu_proc(HWND::default(), WM_ACTIVATE, WPARAM(0), LPARAM(0)) };
        let shown = || peek(|a| a.menu.shown) == Some(true);
        in_place(HWND::default());
        lose();
        lose();
        assert!(shown() && peek(|a| a.tries) == Some(-30));
        // on a busy PC Windows' menu tells of it late: still the same press
        let ago = |ms| peek(|a| a.instead = Instant::now().checked_sub(std::time::Duration::from_millis(ms)).map(|t| (t, 0, false)));
        ago(600);
        assert!(just_in_place());
        ago(1200);
        assert!(!just_in_place());
        // later it is somebody who went elsewhere
        peek(|a| a.instead = Instant::now().checked_sub(std::time::Duration::from_secs(2)).map(|t| (t, 0, false)));
        lose();
        assert!(!shown());
        // opened in the usual way: at once
        peek(|a| (a.menu.shown, a.instead) = (true, None));
        lose();
        assert!(!shown());
        take();
    }
    #[test]
    fn the_choice_stays_with_its_entry() {
        use crate::menu::Spot;
        use crate::cfg::{Pin, at};
        let mut a = demo(5);
        let inside = a.cfg.pins[0].items.split_off(3);
        a.cfg.pins[0].items.insert(1, Pin { name: "O".into(), items: inside, ..Default::default() });
        a.menu.stack = Some(at(0, 1));
        a.build();
        let last = a.menu.cells.iter().position(|c| matches!(c.what, What::App(_, Some(crate::cfg::At { j: Some(1), .. })))).unwrap();
        a.menu.active = Some(Spot::Cell(last));
        a.menu_key(VK_ESCAPE);
        assert_eq!(a.active_cell().unwrap().what, What::Stack(at(0, 1)));
        // a program installed meanwhile stands before it
        let app = |n: &str| apps::App { key: n.into(), name: n.into(), target: format!("{n}.lnk"), folder: String::new(), aumid: String::new(), also: Vec::new() };
        a.apps = vec![app("bbb"), app("ccc")];
        a.menu.view = View::All;
        a.build();
        let i = a.menu.cells.iter().rposition(|c| matches!(c.what, What::App(..))).unwrap();
        a.menu.active = Some(Spot::Cell(i));
        let was = a.active_cell().unwrap().what.clone();
        a.apps.insert(0, app("aaa"));
        a.build();
        assert!(a.menu.active != Some(Spot::Cell(i)) && a.active_cell().unwrap().what == was);
        // gone: nothing is chosen rather than its neighbour
        a.apps.clear();
        a.build();
        assert!(a.menu.active.is_none());
    }
    #[test]
    fn searching_by_keyboard() {
        use crate::menu::Spot;
        let mut a = demo(5);
        (a.cfg.layout, a.cfg.all_button) = (Layout::Grid, true);
        a.menu.q = ui::Field::with("demo");
        a.typed();
        assert!(a.menu.all.w == 0.0);
        a.menu_key(VK_RIGHT);
        assert!(a.menu.active != Some(Spot::All));
        // from the side bar back to the hits, the caret stays at the end
        a.cfg.layout = Layout::Slim;
        a.menu.q.clear();
        a.menu.q.insert("demo");
        a.typed();
        a.menu_key(VK_RIGHT);
        assert!(a.active_cell().is_none_or(|c| c.pane != 0));
        a.menu_key(VK_LEFT);
        assert!(a.active_cell().is_some_and(|c| c.pane == 0) && a.menu.q.at_end());
        // nothing found is said, tabs or not
        a.cfg.add_page("S");
        (a.cfg.layout, a.cfg.find_web, a.cfg.find_files, a.cfg.find_settings) = (Layout::Tiles, false, false, false);
        a.menu.q = ui::Field::with("qqqqzz");
        a.typed();
        assert!(a.menu.cells.iter().any(|c| c.pane == 0 && c.kind == crate::menu::Kind::Hint));
    }
    fn store(n: &str, folder: &str, target: &str) -> apps::App {
        apps::App { key: util::fold(n), name: n.into(), target: target.into(), folder: folder.into(), aumid: String::new(), also: Vec::new() }
    }
    #[test]
    fn the_space_that_chooses_is_no_text() {
        use crate::popup::Item;
        let mut a = demo(2);
        a.cfg.pins[0].name = "Arbeit".into();
        a.build();
        (a.popup.shown, a.popup.items, a.popup.active) = (true, vec![Item::new(' ', "x", Act::RenameGroup(0))], Some(0));
        a.popup_key(VK_SPACE);
        a.popup.shown = false;
        // held down for a while
        a.menu_char(32);
        a.menu_char(32);
        a.finish_rename(true);
        assert_eq!(a.cfg.pins[0].name, "Arbeit");
        a.popup.space = false;
        // the next one is text again
        a.do_act(Act::RenameGroup(0));
        a.menu_char(32);
        a.menu_char(b'x' as u16);
        a.finish_rename(true);
        assert_eq!(a.cfg.pins[0].name, "x");
    }
    #[test]
    fn a_page_gets_its_old_name_back() {
        let mut a = demo(2);
        let id = a.cfg.add_page("Arbeit").unwrap();
        a.changed();
        a.cfg.pages[0].name = "Büro".into();
        a.changed();
        a.cfg.pins[0].closed = true;
        a.quiet_change();
        a.do_act(Act::Undo);
        assert_eq!(a.cfg.pages[0].name, "Arbeit");
        // another page with the same number is another page
        a.cfg.pages.clear();
        a.changed();
        assert_eq!(a.cfg.add_page("Neu"), Some(id));
        a.changed();
        a.cfg.pages[0].name = "Privat".into();
        a.keep_quiet();
        a.do_act(Act::Undo);
        assert!(a.cfg.pages.is_empty());
        a.do_act(Act::Undo);
        assert_eq!(a.cfg.pages[0].name, "Arbeit");
    }
    #[test]
    fn the_first_place_of_an_open_folder() {
        use crate::cfg::{At, at};
        use crate::menu::{Drag, Drop, Spot};
        let mut a = demo(6);
        let f = a.cfg.into_folder(at(0, 2), at(0, 1), "F").unwrap();
        for _ in 0..2 {
            a.cfg.into_folder(at(0, 2), f, "").unwrap();
        }
        a.menu.stack = Some(f);
        a.build();
        let cell = |a: &App, p: At| a.menu.cells.iter().position(|c| matches!(&c.what, What::App(_, Some(b)) | What::Stack(b) if *b == p)).unwrap();
        let to = |a: &mut App, from: At, over: At, part: f32| {
            let i = cell(a, from);
            a.menu.drag = Some(Drag { from, side: None, cell: i, x: 0.0, y: 0.0, to: None, mark: Default::default() });
            let r = a.spot_rect(Spot::Cell(cell(a, over)));
            a.drag_to(r.x + 60.0, r.y + r.h * part);
            a.menu.drag.take().unwrap().to
        };
        let first = Some(Drop::Before(At { j: Some(0), ..f }));
        let (third, next) = (At { j: Some(2), ..f }, at(0, f.i + 1));
        assert!(to(&mut a, third, At { j: Some(0), ..f }, 0.12) == first);
        assert!(to(&mut a, third, f, 0.95) == first);
        // the row below the folder does not lead into it
        assert!(to(&mut a, at(0, 0), next, 0.12) == Some(Drop::Before(next)));
        // nor beside it, on the scroll bar of a long list
        (a.cfg.layout, a.cfg.row_gap, a.menu.limit) = (crate::cfg::Layout::Slim, 20, 330.0);
        for i in 0..12 {
            a.cfg.pin(&format!("C:\\more {i}.exe"));
        }
        a.build();
        let (bar, k) = (a.bar_rect(0).unwrap().0, a.menu.panes[0]);
        let i = cell(&a, next);
        a.menu.panes[0].at = (a.menu.cells[i].r.y - k.r.y - k.r.h / 2.0).clamp(0.0, k.max());
        let r = a.spot_rect(Spot::Cell(i));
        assert!(r.right() <= bar.x && k.r.has(r.x, r.y + 4.0));
        for x in [r.x + 60.0, bar.x + 4.0] {
            a.menu.drag = Some(Drag { from: at(0, 0), side: None, cell: cell(&a, at(0, 0)), x: 0.0, y: 0.0, to: None, mark: Default::default() });
            a.drag_to(x, r.y + r.h * 0.25);
            assert!(a.menu.drag.take().unwrap().to == Some(Drop::Before(next)), "{x}");
        }
    }
    #[test]
    fn two_programs_of_one_name() {
        let mut a = demo(0);
        a.apps = vec![store("Konfiguration", "Produkt A", "a.lnk"), store("Konfiguration", "Produkt B", "b.lnk"), store("Konfigurator", "Produkt B", "c.lnk")];
        a.menu.shown = true;
        a.menu.q.insert("konfig");
        a.typed();
        let v: Vec<_> = a.menu.cells.iter().filter(|c| matches!(c.what, What::Hit(crate::menu::Hit::App(_)))).map(|c| c.sub.as_str()).collect();
        assert_eq!(v, ["", "Produkt A", "Produkt B"]);
    }
    #[test]
    fn pins_of_windows_are_the_programs_themselves() {
        let mut a = demo(0);
        a.usage = Default::default();
        let old = r"C:\Q\User Pinned\StartMenu\Firefox.lnk";
        a.cfg.pin(old);
        a.cfg.pin(r"C:\Q\User Pinned\StartMenu\Alt.lnk");
        a.cfg.give_hotkey(old, "Ctrl+Alt+F".into());
        a.kept = keep_of(&a.cfg);
        *a.scanned.lock().unwrap() = Some((vec![store("Firefox", "", r"P\Firefox.lnk"), store("Rechner", "", "Fam_1!App")], true));
        a.scan_done();
        assert!(a.cfg.is_pinned(r"P\Firefox.lnk") && !a.cfg.is_pinned(old) && a.cfg.all_pins().count() == 2 && a.undo.is_empty());
        // its shortcut comes along
        assert!(a.hotkey_of(r"P\Firefox.lnk") == Some("Ctrl+Alt+F") && a.hotkey_of(old).is_none());
        // what a packaged app is called is known from the moment it is pinned
        a.do_act(Act::Pin("Fam_1!App".into()));
        assert_eq!(a.usage.names.get("Fam_1!App").map(String::as_str), Some("Rechner"));
    }
    #[test]
    fn a_first_start_that_ended_early() {
        let first = |c: Config, locked, seen: bool| {
            let mut u = Usage::default();
            if seen {
                u.seen.insert("paint.lnk".into(), 1);
            }
            first_time(&Loaded { cfg: c, locked, fresh: false }, &u)
        };
        assert!(first(Config::default(), false, false) && !first(Config::default(), true, false));
        // whoever wants no pins keeps it that way
        assert!(!first(Config::default(), false, true) && !first(Config { first_done: true, ..Default::default() }, false, false));
        let mut a = demo(0);
        (a.usage, a.fresh) = (Usage::default(), true);
        *a.scanned.lock().unwrap() = Some((vec![store("Paint", "", "paint.lnk")], true));
        a.scan_done();
        assert!(a.cfg.is_pinned("paint.lnk") && a.cfg.first_done);
    }
    #[test]
    fn a_drag_stays_with_its_entry() {
        use crate::menu::{Drag, Spot};
        let mut a = demo(4);
        a.build();
        let at = |a: &App, t: &str| a.menu.cells.iter().position(|c| matches!(&c.what, What::App(u, Some(_)) if u == t));
        let i = at(&a, "demo!2").unwrap();
        let What::App(_, Some(from)) = a.menu.cells[i].what.clone() else { panic!() };
        a.menu.drag = Some(Drag { from, side: None, cell: i, x: 0.0, y: 0.0, to: None, mark: Default::default() });
        a.menu.down = Some((Spot::Cell(i), 0.0, 0.0));
        a.cfg.unpin("demo!0");
        a.build();
        let i = at(&a, "demo!2").unwrap();
        let d = a.menu.drag.as_ref().unwrap();
        assert!(d.cell == i && matches!(&a.menu.cells[i].what, What::App(_, Some(x)) if *x == d.from) && a.menu.down.unwrap().0 == Spot::Cell(i));
        // the dragged one itself is gone
        a.cfg.unpin("demo!2");
        a.build();
        assert!(a.menu.drag.is_none() && a.menu.down.is_none());
    }
    #[test]
    fn a_choice_that_is_gone_stays_among_the_hits() {
        let mut a = demo(3);
        a.cfg.add_page("Seite").unwrap();
        a.cfg.layout = crate::cfg::Layout::Tiles;
        (a.menu.shown, a.cfg.find_settings) = (true, false);
        a.menu.q.insert("rechnung");
        a.typed();
        let add = |a: &mut App, way: &str| {
            for i in 0..12 {
                a.finder.files.lock().unwrap().list.push(search::File { path: format!("C:\\{way}{i:02}.txt").into(), key: format!("{way}{i:02}.txt").into(), dir: false, size: 1, changed: 1 });
            }
            a.more_files();
        };
        add(&mut a, "x-rechnung");
        let last = a.menu.cells.iter().rposition(|c| matches!(&c.what, What::Hit(crate::menu::Hit::File(..)))).unwrap();
        let old = a.menu.cells[last].what.clone();
        a.menu.active = Some(crate::menu::Spot::Cell(last));
        add(&mut a, "rechnung");
        assert!(!a.menu.cells.iter().any(|c| c.what == old));
        assert_eq!(a.active_cell().unwrap().pane, 0);
    }
    #[test]
    fn an_own_picture_is_read_again_when_it_changed() {
        let p = std::env::temp_dir().join(format!("gimbo-start-own-{}.png", std::process::id()));
        std::fs::write(&p, "a").unwrap();
        let mut a = demo(0);
        a.cfg.picture = p.to_string_lossy().into();
        let was = a.picture_key();
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000)).unwrap();
        assert_ne!(a.picture_key(), was);
        assert_eq!(a.picture_key().splitn(3, '|').nth(2), Some(a.cfg.picture.as_str()));
        std::fs::remove_file(&p).unwrap();
        // gone for good: the old one goes too, and only once
        a.texture = Some(Arc::new(crate::symbol::Img::new(1, 1, vec![0])));
        for want in [true, false] {
            a.set.stale = false;
            *a.got_texture.lock().unwrap() = Some((a.picture_key(), None));
            a.texture_came();
            assert!(a.texture.is_none() && a.set.stale == want);
        }
    }
    #[test]
    fn a_slow_button_picture_holds_nothing_up() {
        let mut a = demo(0);
        (a.cfg.button, a.cfg.button_style, a.cfg.button_picture) = (true, crate::symbol::Style::Image, r"\\nas\x.png".into());
        a.asked_button = true;
        assert!(a.button_waits() && !a.look().on);
        a.cfg.button_style = Config::default().button_style;
        assert!(!a.button_waits() && a.look().on);
        a.cfg.button_style = crate::symbol::Style::Image;
        a.cfg.button = false;
        assert!(!a.button_waits() && !a.look().on);
    }
    #[test]
    fn a_file_found_later_takes_the_place_of_the_web_search() {
        use crate::menu::Hit;
        let mut a = demo(3);
        (a.menu.shown, a.cfg.find_settings) = (true, false);
        a.menu.q.insert("zebra");
        a.typed();
        assert_eq!(a.active_cell().unwrap().what, What::Hit(Hit::Web));
        let file = |n: &str| search::File { path: format!("C:\\{n}").into(), key: n.into(), dir: false, size: 1, changed: 1 };
        a.finder.files.lock().unwrap().list.push(file("zebra-b.txt"));
        a.more_files();
        let is = |a: &App, n: &str| matches!(&a.active_cell().unwrap().what, What::Hit(Hit::File(p, _)) if p.ends_with(n));
        assert!(is(&a, "zebra-b.txt"));
        // from then on the choice stays
        a.finder.files.lock().unwrap().list.push(file("zebra"));
        a.more_files();
        assert!(is(&a, "zebra-b.txt"));
    }
    #[test]
    fn long_tabs_leave_room_for_short_ones() {
        let mut a = demo(5);
        a.cfg.add_page("A");
        a.cfg.add_page(&"x".repeat(60));
        a.build();
        let w: Vec<f32> = a.menu.cells.iter().filter(|c| c.kind == crate::menu::Kind::Tab).map(|c| c.r.w).collect();
        assert!(w[0] >= 40.0 && w[1] >= 40.0 && w[2] > w[1] && w.iter().sum::<f32>() < a.menu.w, "{w:?}");
    }
    #[test]
    fn hidden_headlines_take_nothing() {
        use crate::menu::Spot;
        use crate::cfg::{Group, at};
        let mut a = demo(12);
        a.cfg.pins.push(Group { name: "B".into(), items: a.cfg.pins[0].items.clone(), ..Default::default() });
        a.cfg.add_page("S");
        a.menu.limit = 420.0;
        a.build();
        let tab = a.menu.cells.iter().position(|c| c.kind == crate::menu::Kind::Tab && c.what != What::Page(0)).unwrap();
        let (t, head) = (a.spot_rect(Spot::Cell(tab)), a.menu.cells.iter().find(|c| c.what == What::Group(1)).unwrap().r);
        a.menu.panes[0].at = head.y - t.y;
        a.menu.drag = Some(crate::menu::Drag { from: at(0, 0), side: None, cell: 0, to: None, x: 0.0, y: 0.0, mark: Default::default() });
        a.menu_mouse(WM_MOUSEMOVE, t.x + 10.0, t.y + 10.0);
        assert!(matches!(a.menu.drag.as_ref().unwrap().to, Some(crate::menu::Drop::Page(_))));
    }
    #[test]
    fn dragging_a_row_by_mouse() {
        let mut a = demo(6);
        a.build();
        let name = |a: &App, i: usize| a.cfg.pins[0].items[i].target.clone();
        a.menu_mouse(WM_MOUSEMOVE, 60.0, 25.0);
        a.menu_mouse(WM_LBUTTONDOWN, 60.0, 25.0);
        for y in [35.0, 60.0] {
            a.menu_mouse(WM_MOUSEMOVE, 60.0, y);
        }
        // the pointer jumps away and back; where it is let go counts
        a.menu_mouse(WM_MOUSEMOVE, -900.0, 60.0);
        a.menu_mouse(WM_LBUTTONUP, 60.0, 95.0);
        assert!(name(&a, 0) == "demo!1" && a.menu.drag.is_none() && a.cfg.all_pins().count() == 6);
        // outside of the menu nothing happens
        a.build();
        a.menu_mouse(WM_LBUTTONDOWN, 60.0, 25.0);
        a.menu_mouse(WM_MOUSEMOVE, 60.0, 60.0);
        a.menu_mouse(WM_LBUTTONUP, -900.0, 60.0);
        assert!(name(&a, 0) == "demo!1");
    }
    fn demo(pins: usize) -> App {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Config::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.menu.limit = 900.0;
        for i in 0..pins {
            a.cfg.pin(&format!("demo!{i}"));
        }
        a.kept = keep_of(&a.cfg);
        a
    }
    /// Every layout with everything switched on: nothing overlaps, nothing leaves the menu.
    #[test]
    fn everything_fits_in_every_layout() {
        use crate::cfg::at;
        use crate::menu::{Kind, TABS, WIDGETS};
        for l in Layout::ALL.iter().copied() {
            for limit in [440.0, 700.0, 1300.0] {
                for (cols, icon, new) in [(3, 48, true), (6, 24, false), (6, 24, true), (10, 36, true)] {
                    for top in [SearchPos::Top, SearchPos::Bottom] {
                        let mut a = demo(20);
                        (a.menu.limit, a.cfg.layout, a.cfg.columns, a.cfg.icon, a.cfg.search_pos) = (limit, l, cols, icon, top);
                        a.cfg.widgets = Widget::ALL.to_vec();
                        a.cfg.hub = Widget::ALL.to_vec();
                        for _ in 0..8 {
                            a.cfg.add_page("Ein ziemlich langer Name");
                        }
                        a.cfg.into_folder(at(0, 5), at(0, 2), "Ordner");
                        a.cfg.into_folder(at(0, 6), at(0, 2), "Ordner");
                        a.menu.stack = Some(at(0, 2));
                        if new {
                            a.new_version_there();
                        }
                        a.build();
                        let m = &a.menu;
                        let what = format!("{l:?} {limit} {cols} {icon} {top:?} {new}");
                        // the hint has a place of its own
                        let u = m.update;
                        assert_eq!(u.w > 0.0, new, "{what}");
                        for r in m.panes.iter().map(|p| p.r).chain([m.search, m.power, m.more, m.all, m.user]).filter(|r| new && r.w > 0.0) {
                            assert!(u.right() <= r.x + 0.1 || r.right() <= u.x + 0.1 || u.bottom() <= r.y + 0.1 || r.bottom() <= u.y + 0.1, "{what} {u:?} {r:?}");
                        }
                        assert!(u.x >= 0.0 && u.y >= 0.0 && u.right() <= m.w && u.bottom() <= m.hgt, "{what} {u:?}");
                        assert!(m.hgt <= limit + 0.1, "{what}");
                        for p in &m.panes {
                            assert!(p.r.w == 0.0 || (p.r.x >= -0.1 && p.r.y >= -0.1 && p.r.right() <= m.w + 0.1 && p.r.bottom() <= m.hgt + 0.1), "{what} {:?}", p.r);
                        }
                        assert!(m.panes[0].r.h >= 60.0, "{what}: list {:?}", m.panes[0].r);
                        for p in [TABS, WIDGETS] {
                            let r = m.panes[p].r;
                            assert!(m.cells.iter().filter(|c| c.pane == p).all(|c| c.r.x >= r.x - 0.1 && c.r.right() <= r.right() + 0.1 && c.r.bottom() <= r.bottom() + 0.1), "{what} pane {p}");
                            for q in 0..3 {
                                let s = m.panes[q].r;
                                assert!(r.w == 0.0 || s.w == 0.0 || r.right() <= s.x + 0.1 || s.right() <= r.x + 0.1 || r.bottom() <= s.y + 0.1 || s.bottom() <= r.y + 0.1, "{what} {p}/{q} {r:?} {s:?}");
                            }
                        }
                        let v: Vec<_> = m.cells.iter().filter(|c| !matches!(c.kind, Kind::Frame | Kind::Card | Kind::Drive | Kind::Sign)).collect();
                        for (i, x) in v.iter().enumerate() {
                            for y in &v[i + 1..] {
                                let (r, s) = (x.r, y.r);
                                assert!(x.pane != y.pane || r.right() <= s.x + 0.6 || s.right() <= r.x + 0.6 || r.bottom() <= s.y + 0.6 || s.bottom() <= r.y + 0.6, "{what}: {x:?} {y:?}");
                            }
                        }
                    }
                }
            }
        }
    }
    /// The same with parts missing and with the sizes at their limits.
    #[test]
    fn everything_fits_with_parts_missing() {
        use crate::menu::Kind;
        for l in Layout::ALL.iter().copied() {
            for limit in [440.0, 900.0] {
                for bits in 0..64u32 {
                    let on = |b: u32| bits >> b & 1 == 1;
                    let mut a = demo(20);
                    (a.menu.limit, a.cfg.layout) = (limit, l);
                    (a.cfg.side_bar, a.cfg.power_button, a.cfg.all_button, a.cfg.side_names) = (on(0), on(1), on(2), on(3));
                    a.cfg.search_box = if on(4) { SearchBox::Always } else { SearchBox::Typing };
                    (a.cfg.row_gap, a.cfg.width, a.cfg.side_size, a.cfg.side_gap) = if on(5) { (20, 180, 28, 24) } else { (0, 90, 16, 0) };
                    (a.cfg.show_user, a.cfg.page_button) = (on(1), on(2));
                    a.cfg.side_place = [SidePlace::Auto, SidePlace::Start, SidePlace::Middle, SidePlace::End][(bits % 4) as usize];
                    a.build();
                    for typed in [false, true] {
                        if typed {
                            a.menu.q = Field::with("demo");
                            a.build();
                        }
                        let m = &a.menu;
                        let what = format!("{l:?} {limit} {bits:06b} {typed}");
                        assert!(m.hgt <= limit + 0.1 && m.w > 100.0, "{what} {} {}", m.w, m.hgt);
                        assert!(m.panes[0].r.h >= 60.0 && m.panes[0].r.w >= 100.0, "{what} {:?}", m.panes[0].r);
                        assert!(m.power.w > 0.0 || !on(1), "{what}");
                        assert!(on(1) || m.power.w == 0.0, "{what}");
                        // whoever types sees what
                        assert!(m.search.w > 0.0 || !typed && !on(4), "{what}");
                        let places: Vec<crate::gfx::Rect> = [m.panes[0].r, m.panes[2].r, m.search, m.power, m.all, m.user].into_iter().filter(|r| r.w > 0.0 && r.h > 0.0).collect();
                        for (i, r) in places.iter().enumerate() {
                            assert!(r.x >= -0.1 && r.y >= -0.1 && r.right() <= m.w + 0.1 && r.bottom() <= m.hgt + 0.1, "{what} {r:?} {} {}", m.w, m.hgt);
                            for s in &places[i + 1..] {
                                assert!(r.right() <= s.x + 0.6 || s.right() <= r.x + 0.6 || r.bottom() <= s.y + 0.6 || s.bottom() <= r.y + 0.6, "{what} {r:?} {s:?} {places:?}");
                            }
                        }
                        let v: Vec<_> = m.cells.iter().filter(|c| !matches!(c.kind, Kind::Frame | Kind::Card | Kind::Drive | Kind::Sign)).collect();
                        for (i, x) in v.iter().enumerate() {
                            for y in &v[i + 1..] {
                                let (r, s) = (x.r, y.r);
                                assert!(x.pane != y.pane || r.right() <= s.x + 0.6 || s.right() <= r.x + 0.6 || r.bottom() <= s.y + 0.6 || s.bottom() <= r.y + 0.6, "{what}: {x:?} {y:?}");
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn two_pins_of_one_name_are_both_found() {
        use crate::menu::{Hit, What};
        let mut a = demo(0);
        for t in [r"C:\Kunde A\Rechnungen", r"C:\Kunde B\Rechnungen", r"C:\Kunde A\Rechnungen"] {
            a.cfg.pin(t);
        }
        // a shortcut of a program that is listed already is not another one
        a.apps = vec![store("Werkzeug", "Menü", "Werkzeug.lnk")];
        a.cfg.pin(r"C:\Desktop\Werkzeug.lnk");
        let mut hits = |q: &str| {
            a.menu.q.clear();
            a.menu.q.insert(q);
            a.build();
            a.menu.cells.iter().filter_map(|c| if let What::Hit(Hit::App(t)) = &c.what { Some((t.clone(), c.sub.clone())) } else { None }).collect::<Vec<_>>()
        };
        let v = hits("rechnungen");
        assert!(v.len() == 2 && v[0].0 != v[1].0 && v.iter().all(|x| x.1.starts_with("Kunde ")), "{v:?}");
        assert_eq!(hits("werkzeug").len(), 1);
    }
    #[test]
    fn a_hidden_program_shows_up_nowhere_but_in_the_search() {
        let app = |n: &str, d: &str| apps::App { target: format!("{n}.lnk"), name: n.into(), key: util::fold(n), folder: d.into(), aumid: String::new(), also: Vec::new() };
        let mut a = demo(0);
        a.apps = vec![app("Editor", ""), app("Edelstein", ""), app("Hilfe", "Spiel"), app("Start", "Spiel")];
        a.cfg.find_files = false;
        for t in ["Editor.lnk", "HILFE.LNK", "Start.lnk"] {
            a.usage.hit(t, 1);
            a.do_act(Act::HideApp(t.into(), true));
        }
        a.do_act(Act::HideApp("editor.lnk".into(), true));
        assert_eq!(a.cfg.hidden.len(), 3, "each one once");
        a.menu.view = View::All;
        a.build();
        let seen = |a: &App| a.menu.cells.iter().map(|c| format!("{:?}", c.what)).collect::<Vec<_>>().join(" ").to_lowercase();
        let s = seen(&a);
        assert!(s.contains("edelstein") && !s.contains("editor") && !s.contains("hilfe") && !s.contains("spiel"), "{s}");
        for (find, there) in [(true, true), (false, false)] {
            a.cfg.find_hidden = find;
            a.menu.q = Field::with("edit");
            a.build();
            assert_eq!(seen(&a).contains("editor.lnk"), there);
        }
        // pinned or not
        a.cfg.pin("Editor.lnk");
        a.build();
        assert!(!seen(&a).contains("editor.lnk"));
        a.menu.q = Field::default();
        a.do_act(Act::HideApp("Editor.lnk".into(), false));
        a.build();
        assert!(seen(&a).contains("editor.lnk"));
    }
    #[test]
    fn entries_of_the_side_bar_by_hand() {
        let mut a = demo(3);
        a.cfg.side = ["C:\\a", "-", "C:\\b", "-", "C:\\c"].map(|t| crate::cfg::Side { target: t.into(), ..Default::default() }).to_vec();
        let names = |a: &App| a.cfg.side.iter().map(|s| s.target.trim_start_matches("C:\\").to_string()).collect::<String>();
        a.build();
        // pulled below the last one
        let r = |a: &App, i: usize| a.spot_rect(crate::menu::Spot::Cell(a.menu.cells.iter().position(|c| c.what == What::Side(i)).unwrap()));
        let (from, to) = (r(&a, 0), r(&a, 4));
        a.menu_mouse(WM_MOUSEMOVE, from.x + 9.0, from.y + 9.0);
        a.menu_mouse(WM_LBUTTONDOWN, from.x + 9.0, from.y + 9.0);
        a.menu_mouse(WM_MOUSEMOVE, from.x + 9.0, from.y + 30.0);
        a.menu_mouse(WM_LBUTTONUP, to.x + 9.0, to.bottom() - 2.0);
        assert_eq!(names(&a), "-b-ca");
        assert!(a.menu.drag.is_none() && !a.fx.iter().any(|x| matches!(x, Fx::Go(_))), "nothing starts");
        // far away: nothing happens
        a.build();
        let from = r(&a, 1);
        a.menu_mouse(WM_LBUTTONDOWN, from.x + 9.0, from.y + 9.0);
        a.menu_mouse(WM_MOUSEMOVE, from.x + 9.0, from.y + 30.0);
        a.menu_mouse(WM_LBUTTONUP, -900.0, from.y);
        assert_eq!(names(&a), "-b-ca");
        // the second line of two alike goes, not the first
        a.do_act(Act::SideDrop(2, "-".into()));
        assert_eq!(names(&a), "-bca");
        // one that stands somewhere else by now is left alone
        a.do_act(Act::SideDrop(1, "C:\\c".into()));
        a.do_act(Act::SideMove(0, "C:\\b".into(), 3));
        a.do_act(Act::side(2, &a.cfg.side[1].clone(), |s| s.name = "falsch".into()));
        a.do_act(Act::side(1, &a.cfg.side[1].clone(), |s| (s.name, s.glyph, s.color) = ("Neu".into(), "zwei".into(), Some(0xFF12_3456))));
        assert_eq!(names(&a), "-bca");
        assert!(a.cfg.side[1].name == "Neu" && a.cfg.side[1].glyph.is_empty() && a.cfg.side[1].color == Some(0x12_3456) && a.cfg.side[2].name.is_empty(), "{:?}", a.cfg.side);
    }
    #[test]
    fn an_entry_always_as_administrator() {
        use crate::cfg::Side;
        let mut a = demo(0);
        let e = |t: &str| Side { target: t.into(), admin: true, ..Default::default() };
        // only programs can: places, web sites, folders and documents open as usual
        a.cfg.side = vec![e("C:\\a.exe"), e("known:services"), e("demo!app"), e("known:downloads"), e("https://example.org/"), e("C:\\ordner"), e("C:\\b.pdf"), e("known:explorer"), Side { admin: false, ..e("C:\\c.exe") }];
        a.build();
        let started = |a: &mut App, i: usize, admin: bool| {
            a.fx.clear();
            let c = a.menu.cells.iter().position(|c| c.what == What::Side(i)).unwrap();
            a.act_cell(c, admin);
            a.fx.iter().find_map(|x| match x { Fx::Go(g) => Some(g.clone()), _ => None }).unwrap()
        };
        for i in 0..a.cfg.side.len() {
            let t = a.cfg.side[i].target.clone();
            let want = if i < 3 { Go::Admin(t) } else { Go::Open(t) };
            assert_eq!(started(&mut a, i, false), want);
        }
        assert_eq!(started(&mut a, 8, true), Go::Admin("C:\\c.exe".into()));
        assert!(crate::menu::can_admin("C:\\Windows\\System32\\gpedit.msc"));
        // it is read out too
        let said = |a: &App, i: usize| a.spoken(a.menu.cells.iter().find(|c| c.what == What::Side(i)).unwrap()).1.to_lowercase().contains("administrator");
        assert!(said(&a, 0) && !said(&a, 3) && !said(&a, 8));
        // switched on and off by its menu; both ways stay there for once
        a.do_act(Act::side(0, &a.cfg.side[0].clone(), |s| s.admin = false));
        a.build();
        assert_eq!(started(&mut a, 0, false), Go::Open("C:\\a.exe".into()));
        // kept in the file, and an old file knows nothing of it
        let t = serde_json::to_string(&a.cfg.side[1]).unwrap();
        assert!(t.contains("admin") && serde_json::from_str::<Side>(&t).unwrap().admin);
        assert!(!serde_json::from_str::<Side>("{\"target\":\"C:\\\\a.exe\"}").unwrap().admin);
    }
    #[test]
    fn the_first_pins_are_nothing_to_take_back() {
        let mut a = demo(0);
        a.cfg.pins = vec![Default::default()];
        a.changed();
        a.undo.clear();
        a.apps = vec![crate::apps::App { target: "C:\\paint.lnk".into(), name: "Paint".into(), key: "paint".into(), folder: String::new(), aumid: String::new(), also: Vec::new() }];
        let t = a.apps[0].target.clone();
        // changed while the programs were still being read
        a.cfg.side.pop();
        a.changed();
        let n = a.undo.len();
        a.first_pins();
        assert!(a.cfg.is_pinned(&t) && a.undo.len() == n && n == 1);
        a.do_act(Act::Undo);
        assert!(a.cfg.is_pinned(&t) && a.undo.is_empty());
    }
    #[test]
    fn nothing_is_pinned_that_cannot_be_kept() {
        let mut a = demo(0);
        a.locked = true;
        assert!(a.takes_pins());
        a.demo = false;
        assert!(!a.takes_pins());
        a.locked = false;
        assert!(a.takes_pins());
    }
    #[test]
    fn the_scroll_bar_belongs_to_the_rows() {
        let mut a = demo(30);
        a.cfg.layout = crate::cfg::Layout::Slim;
        a.menu.limit = 420.0;
        a.cfg.pins.truncate(1);
        a.cfg.pins.push(crate::cfg::Group { name: "B".into(), closed: true, ..Default::default() });
        a.build();
        let bar = a.bar_rect(0).unwrap();
        a.menu.panes[0].at = a.menu.panes[0].max();
        let i = a.menu.cells.iter().position(|c| c.what == What::Group(1)).unwrap();
        let r = a.spot_rect(crate::menu::Spot::Cell(i));
        let from = crate::cfg::at(0, 0);
        for x in [r.x + 40.0, bar.0.x + 4.0] {
            a.menu.drag = Some(crate::menu::Drag { from, side: None, cell: 0, x: 0.0, y: 0.0, to: None, mark: crate::gfx::rc(0.0, 0.0, 0.0, 0.0) });
            a.drag_to(x, r.y + 12.0);
            assert_eq!(a.menu.drag.take().unwrap().to, Some(crate::menu::Drop::Before(crate::cfg::at(1, 0))), "{x}");
        }
        a.menu.panes[0].at = 0.0;
        let th = a.bar_rect(0).unwrap().1;
        assert_eq!((a.over_bar(th.x + 2.0, th.y + 5.0), a.over_bar(th.x - 40.0, th.y + 5.0)), (Some(0), None));
    }
    #[test]
    fn deleting_a_shortcut_asks_and_takes_it_out_everywhere() {
        let mut a = demo(0);
        let d = apps::menu_folders().remove(0);
        let t = d.join("Gibt es nicht.lnk").to_string_lossy().into_owned();
        let app = |t: &str| apps::App { target: t.into(), name: "Weg".into(), key: "weg".into(), folder: String::new(), aumid: String::new(), also: Vec::new() };
        a.apps = vec![app(&t), app("C:\\weg.exe")];
        a.build();
        let offered = |a: &mut App, t: &str| {
            let i = a.menu.cells.iter().position(|c| matches!(&c.what, What::App(x, _) if x == t)).unwrap();
            a.context(Some(crate::menu::Spot::Cell(i)), Default::default());
            a.popup.items.iter().position(|i| matches!(i.act, Act::DeleteLink(_)))
        };
        a.menu.view = View::All;
        a.build();
        assert!(offered(&mut a, "C:\\weg.exe").is_none(), "never the program itself");
        let i = offered(&mut a, &t).unwrap();
        a.fx.clear();
        a.popup_act(i);
        // only a question so far, in the same window
        assert!(!a.fx.iter().any(|x| matches!(x, Fx::Go(_) | Fx::PopupHide)) && a.popup.items.len() == 2 && matches!(a.popup.items[1].act, Act::Cancel));
        a.popup_act(0);
        assert!(a.fx.iter().any(|x| matches!(x, Fx::Go(Go::Recycle(p, _)) if p.len() == 1 && p[0] == t)) && a.apps.len() == 2);
        // the one of the same name goes with it; a held key does not answer
        let twin = d.join("X\\Gibt es nicht.lnk").to_string_lossy().into_owned();
        a.apps[0].also = vec![twin.clone(), "C:\\weg.exe".into()];
        a.delete_sure(t.clone());
        a.popup.active = Some(0);
        a.fx.clear();
        a.popup_down(VK_RETURN, true);
        assert!(!a.fx.iter().any(|x| matches!(x, Fx::Go(_))));
        a.popup_down(VK_RETURN, false);
        assert!(a.fx.iter().any(|x| matches!(x, Fx::Go(Go::Recycle(p, _)) if *p == [t.clone(), twin.clone()])));
        a.apps[0].also.clear();
        // gone for good: nothing leads there any more
        a.cfg.pin(&t);
        a.cfg.side.push(crate::cfg::side(&t.to_uppercase()));
        a.cfg.hidden = vec![t.clone(), "C:\\b.lnk".into()];
        a.cfg.hotkeys.push(crate::keys::Hotkey { target: t.clone(), keys: "Alt+F9".into() });
        let n = a.cfg.side.len();
        a.link_gone(&[(t.clone(), None)]);
        assert!(!a.cfg.is_pinned(&t) && a.cfg.side.len() == n - 1 && a.cfg.hidden == ["C:\\b.lnk"] && a.cfg.hotkeys.is_empty() && a.apps.len() == 1);
    }
    #[test]
    fn a_deleted_shortcut_stays_away() {
        let app = |t: &str| apps::App { target: t.into(), name: t.into(), key: t.into(), folder: String::new(), aumid: String::new(), also: Vec::new() };
        let mut a = demo(0);
        a.cfg.pins.clear();
        a.cfg.side.clear();
        a.cfg.hotkeys.clear();
        a.apps = ["a.lnk", "b.lnk", "c.lnk"].map(app).to_vec();
        a.kept = keep_of(&a.cfg);
        a.undo.clear();
        for t in ["b.lnk", "a.lnk", "c.lnk"] {
            a.cfg.pin(t);
            a.changed();
        }
        // undo takes back what was before it, and never leads to nothing
        a.popup.shown = true;
        a.link_gone(&[("b.lnk".into(), None)]);
        assert!(a.fx.iter().any(|x| matches!(x, Fx::PopupHide)));
        a.popup.shown = false;
        assert!(a.cfg.is_pinned("a.lnk") && a.cfg.is_pinned("c.lnk") && !a.cfg.is_pinned("b.lnk") && a.undo.len() == 2);
        for left in [1, 0] {
            a.do_act(Act::Undo);
            assert!(!a.cfg.is_pinned("b.lnk") && a.cfg.all_pins().count() == left);
        }
        // a list read since before then still has it
        a.scanning = true;
        a.link_gone(&[("c.lnk".into(), None)]);
        *a.scanned.lock().unwrap() = Some((vec![app("a.lnk"), app("c.lnk")], true));
        a.scan_done();
        assert!(a.find_app("c.lnk").is_none() && a.find_app("a.lnk").is_some());
        // one of the same name is left: pin and keys lead there, and it is not new
        a.apps = vec![apps::App { also: vec!["d2.lnk".into()], ..app("d.lnk") }];
        a.cfg.pin("d.lnk");
        a.cfg.hotkeys.push(crate::keys::Hotkey { target: "d.lnk".into(), keys: "Alt+F9".into() });
        a.link_gone(&[("d.lnk".into(), None)]);
        assert!(a.cfg.is_pinned("d2.lnk") && !a.cfg.is_pinned("d.lnk") && a.hotkey_of("d2.lnk").is_some() && a.find_app("d2.lnk").is_some());
        assert!(a.usage.seen.contains_key("d2.lnk") && !a.usage.is_new("d2.lnk", util::unix_now()));
        // the hidden one of two went, the other could not: the question says so, the pin moves over
        a.apps = vec![apps::App { also: vec!["g2.lnk".into()], ..app("g.lnk") }];
        a.cfg.pin("g2.lnk");
        a.cfg.hotkeys.push(crate::keys::Hotkey { target: "g2.lnk".into(), keys: "Alt+F8".into() });
        assert_eq!(a.delete_choice(vec!["g.lnk".into(), "g2.lnk".into()], false).0, a.delete_choice(vec!["g2.lnk".into(), "g.lnk".into()], false).0);
        a.link_gone(&[("g2.lnk".into(), Some("g.lnk".into()))]);
        assert!(a.cfg.is_pinned("g.lnk") && !a.cfg.is_pinned("g2.lnk") && a.hotkey_of("g.lnk").is_some() && a.find_app("g.lnk").is_some());
        // pinned both: one pin is left
        a.cfg.pin("g3.lnk");
        a.link_gone(&[("g3.lnk".into(), Some("g.lnk".into()))]);
        assert_eq!(a.cfg.all_pins().filter(|p| p.target == "g.lnk").count(), 1);
        // a group being renamed keeps its name when the one before it goes
        a.cfg.pins = vec![crate::cfg::Group::default(), crate::cfg::Group::default()];
        for (g, t) in a.cfg.pins.iter_mut().zip(["d2.lnk", "e.lnk"]) {
            g.items.push(crate::cfg::Pin { target: t.into(), ..Default::default() });
        }
        a.menu.rename = Some((crate::menu::What::Group(1), crate::ui::Field::with("Spiele")));
        a.link_gone(&[("d2.lnk".into(), None)]);
        assert!(a.cfg.pins.len() == 1 && a.cfg.pins[0].name == "Spiele" && a.menu.rename.is_none());
        // the update waits for what is not written yet
        a.dirty.0 = true;
        assert!(!a.may_restart() && !a.quiet(500));
        // also for what nobody has read yet
        a.dirty.0 = false;
        assert!(a.quiet(500));
        a.notice.failed = Some((PowerDo::Shutdown, "x".into()));
        assert!(!a.quiet(500));
        a.notice.failed = None;
        // and for what failed a moment ago
        (a.dirty.0, a.save_at) = (false, Some(Instant::now()));
        assert!(!a.may_restart());
        a.save_at = None;
        assert!(a.may_restart());
    }
    #[test]
    fn what_could_not_be_written_is_written_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("gimbo-spaeter-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Default::default(), locked: false, fresh: false }).unwrap();
        (a.demo, a.usage.locked) = (false, false);
        let (cfg, state) = (d.join("config.json"), d.join("state.json"));
        let rows = || -> Option<u64> { serde_json::from_slice::<serde_json::Value>(&std::fs::read(&cfg).ok()?).ok()?["rows"].as_u64() };
        a.cfg.rows = 9;
        a.dirty = (true, true);
        assert!(a.write_due(&d).is_none() && rows() == Some(9) && a.dirty == (false, false));
        // another program holds both
        let hold = |p| std::fs::OpenOptions::new().read(true).share_mode(1).open(p).unwrap();
        let held = (hold(&cfg), hold(&state));
        a.cfg.rows = 7;
        a.usage.hit("x", 1);
        a.dirty = (true, true);
        let next = a.write_due(&d).unwrap();
        assert!(next > AGAIN / 2 && next <= AGAIN && a.save_at.is_some() && a.unsaved && a.dirty == (false, true));
        drop(held);
        // not before its time, unless the program ends
        a.write_due(&d);
        assert!(rows() == Some(9) && !a.dirty.1 && std::fs::read_to_string(&state).unwrap().contains("\"x\""));
        a.save_at = Some(Instant::now());
        assert!(a.write_due(&d).is_none() && rows() == Some(7) && !a.unsaved && a.save_at.is_none());
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn the_question_before_deleting_fits() {
        let mut a = demo(0);
        for de in [true, false] {
            util::set_german(de);
            for pinned in [false, true] {
                for n in [1, 2] {
                    if pinned {
                        a.cfg.pin("x.lnk");
                    } else {
                        a.cfg.unpin("x.lnk");
                    }
                    for no_bin in [false, true] {
                        let (title, items) = a.delete_choice(vec!["x.lnk".to_string(); n], no_bin);
                        a.next_choice(items, title);
                        let w = a.gfx.width(title, crate::gfx::f(12.0).semi());
                        assert!(w + 34.0 <= 380.0, "{title}: {w}");
                    }
                }
            }
        }
    }
    #[test]
    fn ending_programs_asks_if_wanted() {
        let mut a = demo(0);
        let goes = |a: &App| a.fx.iter().any(|x| matches!(x, Fx::Power(..)));
        a.do_act(Act::Power(PowerDo::Restart, false));
        assert!(goes(&a), "as before");
        a.fx.clear();
        a.cfg.power_ask = true;
        a.build();
        a.do_act(Act::Power(PowerDo::Restart, false));
        assert!(!goes(&a) && a.popup.items.len() == 2 && matches!(a.popup.items[1].act, Act::Cancel));
        let yes = a.popup.items[0].act.clone();
        a.do_act(yes);
        assert!(goes(&a));
        a.fx.clear();
        // locking ends nothing
        a.do_act(Act::Power(PowerDo::Lock, false));
        assert!(goes(&a));
        // chosen away; never all of them
        a.cfg.power_hide = vec![PowerDo::Shutdown];
        let has = |a: &App, p: PowerDo| crate::menu::power_items(&a.cfg).iter().any(|i| matches!(i.act, Act::Power(q, _) if q == p));
        assert!(!has(&a, PowerDo::Shutdown) && has(&a, PowerDo::Restart));
        a.cfg.power_hide = vec![PowerDo::Lock, PowerDo::SignOut, PowerDo::Sleep, PowerDo::Hibernate, PowerDo::Restart, PowerDo::Shutdown];
        assert!(has(&a, PowerDo::Shutdown));
    }
    #[test]
    fn a_later_end_is_seen_and_called_off() {
        use crate::later::When;
        use crate::menu::Spot;
        for l in Layout::ALL.iter().copied() {
            let mut a = demo(6);
            a.cfg.layout = l;
            a.menu.shown = true;
            a.build();
            assert_eq!(a.menu.update.w, 0.0);
            let line = |a: &App| a.power_list().iter().find(|i| matches!(i.act, Act::LaterWhat | Act::LaterAsk)).map(|i| i.act.clone());
            assert!(matches!(line(&a), Some(Act::LaterWhat)));
            a.do_act(Act::LaterSet(PowerDo::Shutdown, When::In(95)));
            // the button is there at once, in place of a new version
            a.new_version_there();
            a.build();
            assert!(a.menu.update.w > 0.0 && a.spot_name(Spot::Update).ends_with("in 1 h 35 min"), "{l:?} {}", a.spot_name(Spot::Update));
            assert!(matches!(line(&a), Some(Act::LaterAsk)) && a.fx.iter().any(|f| matches!(f, Fx::Later)) && a.fx.iter().any(|f| matches!(f, Fx::SaveUsage)));
            a.choose(Spot::Update, true);
            assert!(a.popup.items.len() == 3 && matches!(a.popup.items[0].act, Act::LaterOff));
            a.do_act(Act::LaterMore);
            assert!(a.later_label().ends_with("in 2 h 5 min"));
            a.do_act(Act::LaterOff);
            assert!(a.usage.later.is_none() && a.spot_name(Spot::Update).starts_with("Gimbo Start"));
            assert!(!a.fx.iter().any(|f| matches!(f, Fx::Power(..))));
        }
    }
    #[test]
    fn a_later_end_by_typing() {
        use crate::menu::Hit;
        let mut a = demo(6);
        a.menu.shown = true;
        let type_in = |a: &mut App, s: &str| {
            a.menu.q.clear();
            a.menu.q.insert(s);
            a.typed();
        };
        let first = |a: &App| a.menu.cells.iter().find(|c| crate::menu::selectable(c)).map(|c| c.what.clone());
        type_in(&mut a, "herunterfahren in 45");
        assert!(matches!(first(&a), Some(What::Hit(Hit::Later(PowerDo::Shutdown, crate::later::When::In(45))))));
        a.act_cell(a.menu.cells.iter().position(crate::menu::selectable).unwrap(), false);
        assert!(a.menu.q.is_empty() && a.later_label().ends_with("in 45 min"));
        // begun: how it goes on, never a search on the web by mistake
        for s in ["herunterfahren um", "herunterfahren um 2x"] {
            type_in(&mut a, s);
            assert!(matches!(first(&a), Some(What::Hit(Hit::Fill(_)))), "{s}");
        }
        a.later_type(PowerDo::Sleep);
        assert!(matches!(first(&a), Some(What::Hit(Hit::Fill(_)))) && crate::later::parse(&a.menu.q.text()).is_some());
        // switched off, or not among the choices
        for off in [true, false] {
            a.cfg.power_later = !off;
            a.cfg.power_hide = if off { Vec::new() } else { vec![PowerDo::Shutdown] };
            type_in(&mut a, "herunterfahren in 45");
            assert!(!a.menu.cells.iter().any(|c| matches!(c.what, What::Hit(Hit::Later(..)))));
        }
    }
    #[test]
    fn what_is_hidden_is_still_to_be_had() {
        let mut a = demo(14);
        a.build();
        let has = |a: &App, f: fn(&Act) -> bool| a.popup.items.iter().any(|i| f(&i.act));
        // into the side bar only while there is room
        let was = a.cfg.side.clone();
        for n in [crate::cfg::MAX_SIDE - 1, crate::cfg::MAX_SIDE] {
            a.cfg.side = (0..n).map(|i| side(&format!("C:\\{i}.exe"))).collect();
            a.build();
            a.menu.active = a.menu.cells.iter().position(|c| matches!(c.what, What::App(..))).map(crate::menu::Spot::Cell);
            a.menu_key(VK_APPS);
            assert_eq!(has(&a, |x| matches!(x, Act::SideAdd(_))), n < crate::cfg::MAX_SIDE);
        }
        (a.cfg.side, a.menu.active) = (was, None);
        a.build();
        a.menu_key(VK_APPS);
        assert!(!a.popup.items.is_empty() && !has(&a, |x| matches!(x, Act::AllApps | Act::PowerMenu)), "they have buttons");
        (a.cfg.all_button, a.cfg.power_button, a.cfg.side_bar, a.cfg.page_button) = (false, false, false, false);
        a.cfg.add_page("Eins");
        a.build();
        for down in [false, true] {
            // nothing chosen, or a program
            a.menu.active = a.menu.cells.iter().position(|c| down && matches!(c.what, What::App(..))).map(crate::menu::Spot::Cell);
            a.menu_key(VK_APPS);
            assert!(has(&a, |x| matches!(x, Act::AllApps)) && has(&a, |x| matches!(x, Act::PowerMenu)), "{down}");
            assert!(!has(&a, |x| matches!(x, Act::SideAdd(_))), "the bar is not seen");
            assert_eq!(has(&a, |x| matches!(x, Act::PageNew)), !down);
        }
    }
    #[test]
    fn the_page_it_opens_with() {
        use crate::menu::opening_page;
        let mut c = Config::default();
        (c.add_page("Abend"), c.add_page("Arbeit"));
        c.pages[0].when = When::Evening;
        let (e, w) = (c.pages[0].id, c.pages[1].id);
        c.last_page = true;
        assert_eq!([opening_page(&c, w, 12, 1), opening_page(&c, w, 18, 1), opening_page(&c, 0, 12, 1)], [(None, w), (Some(e), e), (None, 0)]);
        c.last_page = false;
        assert_eq!(opening_page(&c, w, 12, 1), (None, 0));
        // what the Explorer sends goes there as well, before the menu was open once
        c.pages[0].when = When::Never;
        c.last_page = true;
        assert_eq!(crate::menu::landing(&c, w), w);
        c.layout = Layout::Compact;
        assert_eq!(crate::menu::landing(&c, w), 0);
    }
    #[test]
    fn the_page_left_open() {
        let mut a = demo(2);
        (a.cfg.add_page("Abend"), a.cfg.add_page("Arbeit"));
        let (e, w) = (a.cfg.pages[0].id, a.cfg.pages[1].id);
        (a.usage.page, a.menu.shown, a.cfg.last_page) = (w, true, true);
        // came by the hour, chosen by hand, gone, none in the search bar
        (a.menu.page, a.menu.meant) = (e, Some(e));
        assert_eq!((a.page_left(), a.page_ahead()), (w, e));
        (a.menu.page, a.menu.meant) = (0, Some(e));
        assert_eq!(a.page_left(), 0);
        (a.menu.page, a.menu.meant) = (99, None);
        assert_eq!(a.page_left(), 0);
        a.cfg.layout = Layout::Compact;
        assert_eq!(a.page_left(), w);
        // closed: what the Explorer sends goes where the menu will open
        (a.cfg.layout, a.menu.shown, a.menu.page) = (Layout::Slim, false, e);
        assert_eq!(a.page_ahead(), w);
    }
    #[test]
    fn a_key_on_its_way_does_not_close() {
        let mut a = demo(1);
        a.menu.shown = true;
        assert!(!a.just_opened());
        a.hovered = Some(Instant::now());
        assert!(a.just_opened());
        a.menu.shown = false;
        assert!(!a.just_opened());
        a.menu.shown = true;
        a.hovered = Instant::now().checked_sub(std::time::Duration::from_millis(800));
        assert!(!a.just_opened());
    }
    #[test]
    fn hiding_can_be_taken_back() {
        let mut a = demo(2);
        a.do_act(Act::Pin("demo!9".into()));
        a.do_act(Act::HideApp("demo!1".into(), true));
        a.do_act(Act::Undo);
        assert!(a.cfg.hidden.is_empty() && a.cfg.is_pinned("demo!9"));
        a.do_act(Act::Undo);
        assert!(!a.cfg.is_pinned("demo!9"));
    }
    #[test]
    fn list_and_tiles_have_no_view_to_go_back_from() {
        let mut a = demo(3);
        a.cfg.add_page("Eins");
        (a.cfg.layout, a.menu.view, a.menu.shown) = (Layout::Tiles, View::All, true);
        a.build();
        assert!(a.menu.view == View::Home);
        // what another layout left open is not forgotten here
        a.usage.all = true;
        assert!(a.all_left());
        a.cfg.layout = Layout::Slim;
        assert!(!a.all_left());
        a.cfg.layout = Layout::Tiles;
        a.menu_key(VK_ESCAPE);
        assert!(a.fx.iter().any(|f| matches!(f, Fx::Hide)));
    }
    #[test]
    fn a_typed_name_survives_taking_back() {
        let mut a = demo(2);
        a.do_act(Act::Pin("demo!9".into()));
        a.cfg.side[0].name = "Neu".into();
        a.keep_quiet();
        a.changed();
        a.do_act(Act::Undo);
        assert!(a.cfg.side[0].name == "Neu" && a.cfg.all_pins().count() == 2);
    }
    #[test]
    fn a_new_page_is_not_the_one_left_open() {
        let mut a = demo(1);
        a.cfg.add_page("Eins");
        let id = a.cfg.pages[0].id;
        a.usage.page = id;
        a.changed();
        assert_eq!(a.usage.page, id);
        a.do_act(Act::PageRemove(id));
        assert_eq!(a.usage.page, 0);
        a.cfg.add_page("Zwei");
        a.changed();
        assert!(a.cfg.pages[0].id == id && a.usage.page == 0);
    }
    #[test]
    fn tiles_fit_on_the_screen() {
        for wide in [640.0, 768.0, 960.0, 1024.0, 1280.0, 1920.0] {
            for width in [90, 100, 180] {
                for names in [false, true] {
                    let mut a = demo(30);
                    a.menu.wide = wide;
                    (a.cfg.layout, a.cfg.columns, a.cfg.width, a.cfg.side_names) = (Layout::Tiles, 10, width, names);
                    a.build();
                    assert!(a.menu.w <= wide, "{wide} {width} {names}: {}", a.menu.w);
                    assert!(a.menu.panes[0].r.w >= 199.0);
                }
            }
        }
    }
    #[test]
    fn the_chosen_hit_stays_in_sight() {
        let mut a = demo(0);
        a.menu.shown = true;
        a.apps = (0..6).map(|i| apps::App { target: format!("f{i}.lnk"), name: format!("Feuer {i}"), key: format!("feuer {i}"), folder: String::new(), aumid: String::new(), also: Vec::new() }).collect();
        a.cfg.find_order = vec![Part::Settings, Part::Files, Part::Apps, Part::Install, Part::Web];
        (a.cfg.find_settings, a.cfg.find_web) = (false, false);
        a.menu.q = Field::with("feuer");
        a.build();
        a.menu.active = a.menu.cells.iter().position(|c| c.pane == 0 && matches!(c.what, What::Hit(_))).map(crate::menu::Spot::Cell);
        let what = |a: &App| a.active_cell().map(|c| c.what.clone());
        let was = what(&a);
        for i in 0..30 {
            a.finder.files.lock().unwrap().list.push(search::File { path: format!("C:\\x\\feuer{i}.txt").into(), key: format!("feuer{i}.txt"), dir: false, size: 1, changed: 1 });
        }
        a.more_files();
        assert_eq!(what(&a), was);
        let (r, p) = (a.spot_rect(a.menu.active.unwrap()), a.menu.panes[0].r);
        assert!(r.y > p.y - 1.0 && r.bottom() < p.bottom() + 1.0 && a.menu.panes[0].at > 0.0, "{r:?} {p:?}");
        assert!(r.y > p.y + 80.0, "what came in above is seen as well: {r:?}");
        // scrolled a little: nothing new came, nothing moves
        let at = a.menu.panes[0].at - (p.bottom() - r.h / 2.0 - r.y);
        assert!(at > 0.0 && at < a.menu.panes[0].max());
        a.menu.panes[0].at = at;
        a.more_files();
        assert_eq!(a.menu.panes[0].at, at);
    }
    #[test]
    fn hits_in_the_wanted_order_and_number() {
        let mut a = demo(0);
        a.apps = (0..20).map(|i| apps::App { target: format!("e{i}.lnk"), name: format!("Einstellung {i}"), key: format!("einstellung {i}"), folder: String::new(), aumid: String::new(), also: Vec::new() }).collect();
        a.cfg.find_files = false;
        a.cfg.find_web = true;
        a.menu.q = Field::with("einstellung");
        let kinds = |a: &App| a.menu.cells.iter().filter_map(|c| match &c.what { What::Hit(h) => Some(format!("{h:?}")), _ => None }).collect::<Vec<_>>();
        a.build();
        let first = kinds(&a);
        let programs = |v: &[String]| v.iter().filter(|s| s.contains(".lnk")).count();
        assert!(programs(&first) == 8 && first[0].contains(".lnk"), "{first:?}");
        a.cfg.find_count = 3;
        a.cfg.find_order = vec![Part::Web, Part::Settings, Part::Files, Part::Install, Part::Apps];
        a.build();
        let v = kinds(&a);
        assert!(programs(&v) == 3 && !v[0].contains(".lnk") && v.last().unwrap().contains(".lnk"), "{v:?}");
    }
    #[test]
    fn a_full_side_bar_folds_out() {
        for l in [Layout::Grid, Layout::Hub, Layout::Compact] {
            for n in [0usize, 1, 5, 12, 13, 14, 30, 60] {
                let mut a = demo(0);
                a.cfg.layout = l;
                (a.cfg.side_size, a.cfg.side_gap) = [(20, 0), (28, 24), (16, 3)][n % 3];
                a.cfg.side = (0..n).map(|i| crate::cfg::Side { target: if i % 5 == 4 { "-".into() } else { format!("C:\\p{i}.exe") }, ..Default::default() }).collect();
                a.build();
                let p = a.menu.panes[2].r;
                let shown: Vec<_> = a.menu.cells.iter().filter(|c| matches!(c.what, What::Side(_))).collect();
                let rest: Vec<_> = a.menu.cells.iter().filter_map(|c| if let What::Rest(i) = c.what { Some((i, c.r)) } else { None }).collect();
                assert!(shown.iter().map(|c| c.r).chain(rest.iter().map(|r| r.1)).all(|r| r.x >= p.x - 0.1 && r.right() <= p.right() + 0.1), "{n}");
                // each one is either in the bar or behind the dots, none in both
                let hidden = rest.first().map_or(0, |r| a.cfg.side[r.0..].iter().filter(|s| s.target != "-").count());
                assert_eq!(shown.len() + hidden, a.cfg.side.iter().filter(|s| s.target != "-").count(), "{n}");
                assert!(rest.is_empty() || hidden > 0 && n > 5, "{n}");
                if let Some(i) = a.menu.cells.iter().position(|c| matches!(c.what, What::Rest(_))) {
                    a.menu.active = Some(crate::menu::Spot::Cell(i));
                    a.menu_key(VK_RETURN);
                    assert_eq!(a.popup.items.len(), hidden);
                    assert!(!a.popup.items[0].label.is_empty() && matches!(a.popup.items[0].act, Act::Launch(..)));
                }
            }
        }
    }
    #[test]
    fn a_finger_pulls_the_list() {
        let mut a = demo(40);
        a.cfg.rows = 6;
        a.build();
        let p = a.menu.panes[0].r;
        let (x, y) = (p.x + 20.0, p.y + 60.0);
        assert!(a.menu.panes[0].max() > 100.0);
        a.menu_mouse(WM_LBUTTONDOWN, x, y);
        a.menu_swipe(0.0, x, y, true);
        a.menu_swipe(-50.0, x, y - 50.0, false);
        // on beyond the edge of the list: still the same one
        a.menu_swipe(-20.0, x, -900.0, false);
        assert_eq!(a.menu.panes[0].at, 70.0);
        a.menu_swipe(500.0, x, y, false);
        assert_eq!(a.menu.panes[0].at, 0.0);
        // lifted: nothing starts
        a.menu_mouse(WM_LBUTTONUP, x, y);
        assert!(!a.fx.iter().any(|x| matches!(x, Fx::Go(_))));
    }
    #[test]
    fn installing_asks_first() {
        use crate::menu::Hit;
        let mut a = demo(0);
        a.apps = vec![apps::App { target: "Editor.lnk".into(), name: "Editor".into(), key: "editor".into(), folder: String::new(), aumid: String::new(), also: Vec::new() }];
        a.cfg.find_files = false;
        let pack = |n: &str| vec![crate::winget::Pack { name: n.into(), id: "A.B".into() }];
        let at = |a: &App| a.menu.cells.iter().position(|c| matches!(c.what, What::Hit(Hit::Install(..))));
        // one that is there but hidden from the search too is not offered
        a.store.put("editor", pack("Editor"));
        (a.cfg.find_install, a.cfg.find_hidden, a.menu.q) = (true, false, Field::with("editor"));
        for hidden in [true, false] {
            a.apps[0].target = if hidden { "Editor.lnk" } else { "Other.lnk" }.into();
            a.cfg.hidden = vec!["Editor.lnk".into()];
            a.build();
            assert!(at(&a).is_none(), "{hidden}");
        }
        (a.cfg.find_install, a.cfg.find_hidden) = (false, true);
        a.apps[0].target = "Editor.lnk".into();
        a.cfg.hidden.clear();
        a.store.put("zebra", pack("Zebra"));
        a.menu.q = Field::with("zebra");
        a.build();
        assert!(at(&a).is_none(), "off until switched on");
        a.cfg.find_install = true;
        a.build();
        a.menu.active = at(&a).map(crate::menu::Spot::Cell);
        a.menu_key(VK_RETURN);
        // only the question, nothing started
        assert!(!a.fx.iter().any(|x| matches!(x, Fx::Go(_))));
        assert_eq!(a.popup.items.len(), 2);
        // the second choice leaves it at that
        a.popup_key(VK_DOWN);
        a.popup_key(VK_DOWN);
        a.popup_key(VK_RETURN);
        assert!(a.fx.iter().any(|x| matches!(x, Fx::PopupHide)) && !a.fx.iter().any(|x| matches!(x, Fx::Go(_))));
        a.popup.active = None;
        a.popup_key(VK_DOWN);
        a.popup_key(VK_RETURN);
        assert!(a.fx.iter().any(|x| matches!(x, Fx::Go(Go::Run(_, p)) if p.contains("--id A.B --exact"))));
        // a guess at a typing mistake is no program of that name
        a.store.put("edim", pack("Edim"));
        a.menu.q = Field::with("edim");
        a.build();
        assert!(at(&a).is_some());
        // there is a program of that name: nothing to install; and never for another text
        a.store.put("edi", pack("Edi"));
        a.menu.q = Field::with("edi");
        a.build();
        assert!(at(&a).is_none());
        a.menu.q = Field::with("zebr");
        a.build();
        assert!(at(&a).is_none());
    }
    #[test]
    fn a_running_program_is_gone_back_to() {
        use crate::menu::Hit;
        let mut a = demo(0);
        a.apps = ["Editor", "Audacity", "Microsoft Edge"].map(|n| apps::App { target: format!("{n}.lnk"), name: n.into(), key: util::fold(n), folder: String::new(), aumid: String::new(), also: Vec::new() }).to_vec();
        a.windows = vec![
            crate::opened::window(11, 1, "Brief - Editor".into(), "n.exe".into(), r"C:\notepad.exe"),
            crate::opened::window(14, 4, util::tidy("Seite - Microsoft\u{200b} Edge"), "e.exe".into(), r"C:\msedge.exe"),
            crate::opened::window(12, 2, "Audiobücher - Firefox".into(), "f.exe".into(), r"C:\firefox.exe"),
        ];
        let hits = |a: &mut App, q: &str| {
            a.menu.q = Field::with(q);
            a.build();
            a.menu.cells.iter().filter_map(|c| match &c.what {
                What::Hit(Hit::Window(h, ..)) => Some(h.to_string()),
                What::Hit(Hit::App(t)) => Some(t.clone()),
                _ => None,
            }).collect::<Vec<_>>()
        };
        // the program meant: its window first, then the program for a second one
        assert_eq!(hits(&mut a, "edi"), ["11", "Editor.lnk"]);
        assert_eq!(hits(&mut a, "notep"), ["11"]);
        assert_eq!(hits(&mut a, "edge"), ["14", "Microsoft Edge.lnk"]);
        // a word in a title does not push itself before a program
        assert_eq!(hits(&mut a, "aud"), ["Audacity.lnk", "12"]);
        // Enter takes the first one, even where the text could be run
        for q in ["edi", "notepad"] {
            a.menu.q = Field::with(q);
            a.build();
            a.fx.clear();
            a.menu_key(VK_RETURN);
            assert!(a.fx.iter().any(|x| matches!(x, Fx::Go(Go::Front(11, 1)))), "{q}");
        }
        // a song is no program, whatever it is called
        a.windows.push(crate::opened::window(13, 3, "The Band - Audacity Blues".into(), "s.exe".into(), r"C:\Spotify.exe"));
        assert_eq!(hits(&mut a, "audac"), ["Audacity.lnk", "13"]);
        assert_eq!(hits(&mut a, "spoti"), ["13"]);
        a.cfg.find_windows = false;
        assert_eq!(hits(&mut a, "edi"), ["Editor.lnk"]);
        assert!(hits(&mut a, "5 km in mm").is_empty() && a.menu.cells.iter().any(|c| matches!(&c.what, What::Hit(Hit::Sum(s)) if s == "5000000")));
    }
    #[test]
    fn a_new_version_shows_itself_in_the_menu() {
        use crate::menu::Spot;
        for l in Layout::ALL.iter().copied() {
            let mut a = demo(5);
            a.cfg.layout = l;
            a.new_version_there();
            a.build();
            // every icon of the side bar is still there
            assert_eq!(a.menu.cells.iter().filter(|c| c.pane == 2).count(), a.cfg.side.len(), "{l:?}");
            let r = a.menu.update;
            a.menu_mouse(WM_LBUTTONDOWN, r.x + r.w / 2.0, r.y + r.h / 2.0);
            a.menu_mouse(WM_LBUTTONUP, r.x + r.w / 2.0, r.y + r.h / 2.0);
            assert!(a.fx.iter().any(|x| matches!(x, Fx::Settings(crate::settings::UPDATES))), "{l:?}");
            // with the keyboard too, and once it is gone nothing stays chosen
            a.menu.active = Some(Spot::Update);
            a.build();
            assert_eq!(a.menu.active, Some(Spot::Update));
            a.cfg.update_hint = false;
            a.build();
            assert!(a.menu.active.is_none() && a.menu.update.w == 0.0, "{l:?}");
        }
        // the menu does not wait while the updater works on its files
        let mut a = demo(5);
        let u = a.update.clone();
        let _held = u.lock().unwrap();
        a.build();
        assert_eq!(a.menu.update.w, 0.0);
    }
    #[test]
    fn a_page_with_a_side_bar_of_its_own() {
        use crate::cfg::side;
        for l in Layout::ALL.iter().copied() {
            let mut a = demo(6);
            (a.cfg.layout, a.menu.shown) = (l, true);
            let (work, play) = (a.cfg.add_page("Arbeit").unwrap(), a.cfg.add_page("Spiele").unwrap());
            a.kept = keep_of(&a.cfg);
            let all: Vec<String> = a.cfg.side.iter().map(|s| s.target.clone()).collect();
            let shown = |a: &App| a.menu.cells.iter().filter(|c| c.pane == 2).filter_map(|c| if let What::Side(i) = c.what { Some(a.bar()[i].target.clone()) } else { None }).collect::<Vec<_>>();
            a.do_act(Act::Page(work));
            let size = (a.menu.w, a.menu.hgt);
            // it begins with what was there; from then on each has its own
            a.do_act(Act::SideOwn(work, true));
            assert!(a.cfg.own_bar(work) && a.cfg.bar(work) == &a.cfg.side[..] && !a.cfg.own_bar(play));
            if l == Layout::Compact {
                // no tabs, so no pages: the shared one
                assert_eq!(a.bar().len(), all.len());
                continue;
            }
            a.do_act(Act::SideRemove("known:downloads".into()));
            a.do_act(Act::SideAdd("C:\\werkzeug.exe".into()));
            a.do_act(Act::SideMove(a.bar().len() - 1, "C:\\werkzeug.exe".into(), 0));
            a.do_act(Act::side(0, &a.bar()[0].clone(), |s| s.admin = true));
            a.build();
            assert!(shown(&a)[0] == "C:\\werkzeug.exe" && a.bar()[0].admin && !shown(&a).contains(&"known:downloads".to_string()), "{l:?}");
            assert_eq!(a.cfg.side.iter().map(|s| s.target.clone()).collect::<Vec<_>>(), all, "{l:?}: the shared one is as it was");
            for p in [play, 0] {
                a.do_act(Act::Page(p));
                assert!(shown(&a) == all.iter().filter(|t| *t != "-").cloned().collect::<Vec<_>>() && (l == Layout::Hub || (a.menu.w, a.menu.hgt) == size), "{l:?}");
            }
            // empty, and longer than the shared one: the menu keeps one size (the hub follows its pins)
            a.do_act(Act::SideOwn(play, true));
            a.cfg.bar_mut(play).clear();
            a.cfg.bar_mut(work).extend((0..6).map(|i| side(&format!("C:\\{i}.exe"))));
            a.do_act(Act::Page(play));
            let long = (a.menu.w, a.menu.hgt);
            assert!(shown(&a).is_empty());
            a.do_act(Act::Page(work));
            assert!(l == Layout::Hub || (a.menu.w, a.menu.hgt) == long, "{l:?}");
            // one that leads to a deleted program goes from all of them, even out of what can be undone
            a.link_gone(&[("C:\\werkzeug.exe".into(), None)]);
            assert!(a.cfg.all_sides().all(|s| s.target != "C:\\werkzeug.exe"));
            a.do_act(Act::SideOwn(work, false));
            assert_eq!(a.bar().len(), all.len());
            a.do_act(Act::Undo);
            assert!(a.cfg.own_bar(work) && a.bar().iter().all(|s| s.target != "C:\\werkzeug.exe"));
        }
    }
    #[test]
    fn the_check_puts_things_right() {
        use crate::health::{Check, Entry, Key, Saves, State, every};
        let mut a = demo(3);
        let line = |a: &App, c: Check| a.check_line(&c);
        for de in [true, false] {
            util::set_german(de);
            for c in every() {
                let l = line(&a, c.clone());
                assert!(!l.title.is_empty() && !l.sub.is_empty(), "{c:?}");
                // what is off by choice, or wrong and ours to change, offers the way out
                assert!(l.state != State::Good || l.mend.is_none(), "{c:?}");
            }
        }
        util::set_german(std::env::var_os("GIMBO_START_ENGLISH").is_none());
        let mend = |a: &mut App, c: Check| {
            let m = a.check_line(&c).mend.unwrap().1;
            a.do_act(m);
        };
        (a.cfg.win_key, a.cfg.button) = (false, false);
        mend(&mut a, Check::Key(Key::Off));
        mend(&mut a, Check::Button(None));
        assert!(a.cfg.win_key && a.cfg.button);
        // pins that lead nowhere: out of the groups, their folders and every side bar, and back again
        a.cfg.side.push(crate::cfg::Side { target: "DEMO!1".into(), ..Default::default() });
        a.cfg.folders = vec!["C:\\weg".into(), "C:\\da".into()];
        a.kept = keep_of(&a.cfg);
        let (pins, side) = (a.cfg.pins.clone(), a.cfg.side.len());
        mend(&mut a, Check::Pins(vec!["demo!1".into()], 0));
        assert!(!a.cfg.is_pinned("demo!1") && a.cfg.is_pinned("demo!2") && a.cfg.side.len() == side - 1);
        a.do_act(Act::Undo);
        assert!(a.cfg.pins == pins && a.cfg.side.len() == side);
        mend(&mut a, Check::Folders(Some((1, vec!["C:\\weg".into()], 0))));
        assert_eq!(a.cfg.folders, ["C:\\da"]);
        // the sum of it
        let sum = |a: &mut App, v: Vec<Check>| {
            a.set.checks = Some(v);
            a.check_sum()
        };
        let good = sum(&mut a, vec![Check::Saves(Saves::Good), Check::Explorer(Entry::Off), Check::Key(Key::Renewed)]);
        let one = sum(&mut a, vec![Check::Saves(Saves::Locked), Check::Key(Key::Good)]);
        let two = sum(&mut a, vec![Check::Saves(Saves::Locked), Check::Key(Key::Deaf)]);
        assert!(good != one && one != two && two.starts_with('2'));
        // while it runs nothing old is shown as the answer, and the answer ends it
        a.examine(0);
        assert!(a.set.checking && a.check_sum() != two);
        *a.got_checks.lock().unwrap() = Some((a.asked_check.load(Relaxed), Vec::new()));
        a.checks_came();
        assert!(!a.set.checking && a.set.checks.as_ref().is_some_and(|v| v.is_empty()));
    }
    #[test]
    fn a_group_as_a_place_to_work() {
        use crate::menu::{Hit, Spot, What};
        use crate::scene::zones;
        let mut a = demo(3);
        a.cfg.pins[0].name = "Büro".into();
        a.cfg.pins[0].items[2] = crate::cfg::Pin { name: "Mappe".into(), items: vec![crate::cfg::Pin { target: "demo!9".into(), ..Default::default() }], ..Default::default() };
        a.kept = keep_of(&a.cfg);
        let has = |a: &App, f: fn(&Act) -> bool| a.popup.items.iter().any(|i| f(&i.act));
        let head = |a: &mut App| {
            a.build();
            let i = a.menu.cells.iter().position(|c| c.what == What::Group(0)).unwrap();
            a.context(Some(Spot::Cell(i)), a.spot_rect(Spot::Cell(i)));
        };
        // without a place everything is as before
        head(&mut a);
        assert!(has(&a, |x| matches!(x, Act::LaunchAll(0))) && has(&a, |x| matches!(x, Act::SceneKeep(0))) && !has(&a, |x| matches!(x, Act::SceneStart(_) | Act::SceneForget(_))));
        assert!(!serde_json::to_string(&a.cfg).unwrap().contains("\"room\""));
        // a place out of the list; another screen keeps the part of it
        let pin = crate::cfg::at(0, 1);
        a.do_act(Act::RoomMenu(pin));
        assert!(a.popup.items.len() == zones().len() && a.popup.items.iter().all(|i| i.on == Some(false)));
        let i = a.popup.items.iter().position(|i| i.label == zones()[2].0).unwrap();
        a.popup_act(i);
        assert_eq!(a.cfg.at(pin).unwrap().room.as_ref(), Some(&zones()[2].1));
        a.do_act(Act::RoomMenu(pin));
        assert!(a.popup.items.iter().filter(|i| i.on == Some(true)).map(|i| i.label.as_str()).eq([zones()[2].0]) && matches!(a.popup.items.last().unwrap().act, Act::RoomSet(_, _, None)));
        // without a name the group shows a headline now, and only one: it is started there
        a.cfg.pins[0].name.clear();
        for most in [false, true] {
            a.cfg.most_used = most;
            a.usage.hit("demo!0", util::unix_now());
            a.build();
            assert_eq!(a.menu.cells.iter().filter(|c| c.label == crate::util::tr("Angeheftet", "Pinned")).map(|c| c.what.clone()).collect::<Vec<_>>(), [What::Group(0)]);
        }
        a.cfg.pins[0].name = "Büro".into();
        // the pin is another one by now: nothing happens
        a.kept = keep_of(&a.cfg);
        a.do_act(Act::RoomSet(pin, "demo!0".into(), None));
        assert!(a.cfg.at(pin).unwrap().room.is_some());
        // starting: every program once, the folder not; counted as used
        head(&mut a);
        assert!(has(&a, |x| matches!(x, Act::SceneStart(0))) && !has(&a, |x| matches!(x, Act::LaunchAll(_))));
        a.fx.clear();
        a.do_act(Act::SceneStart(0));
        let Some(Fx::Scene(v)) = a.fx.iter().find(|f| matches!(f, Fx::Scene(_))) else { panic!() };
        assert!(v.iter().map(|j| j.target.as_str()).eq(["demo!0", "demo!1"]) && v[0].room.is_none() && v[1].room.is_some());
        assert!(a.fx.iter().any(|f| matches!(f, Fx::Hide)) && a.usage.weight("demo!1", util::unix_now()) > 0.0);
        // found by its name
        a.menu.q.insert("büro");
        a.typed();
        assert!(a.menu.cells.iter().any(|c| c.what == What::Hit(Hit::Scene(0))));
        a.menu.q.clear();
        a.typed();
        // written, read, undone
        let c: Config = serde_json::from_str(&serde_json::to_string(&a.cfg).unwrap()).unwrap();
        assert!(c == a.cfg);
        a.do_act(Act::SceneForget(0));
        assert!(!a.is_scene(0));
        a.do_act(Act::Undo);
        assert!(a.is_scene(0));
        // groups and pins that are gone
        for x in [Act::SceneStart(9), Act::SceneKeep(9), Act::SceneForget(9), Act::RoomMenu(crate::cfg::at(9, 9)), Act::RoomSet(crate::cfg::at(9, 9), String::new(), None)] {
            a.do_act(x);
        }
    }
    #[test]
    fn a_place_to_work_is_not_started_for_a_program() {
        use crate::menu::{Hit, What};
        let mut a = demo(3);
        a.cfg.pins[0].name = "Word und Mail".into();
        a.cfg.pins[0].items[1].room = Some(crate::scene::zones()[1].1.clone());
        a.cfg.pins[0].items[0].name = "Word".into();
        let first = |a: &mut App, q: &str| {
            a.menu.q.clear();
            a.menu.q.insert(q);
            a.typed();
            let hits: Vec<What> = a.menu.cells.iter().filter(|c| matches!(c.what, What::Hit(Hit::App(_) | Hit::Scene(_)))).map(|c| c.what.clone()).collect();
            (hits[0].clone(), hits.contains(&What::Hit(Hit::Scene(0))))
        };
        for q in ["w", "word"] {
            let (f, there) = first(&mut a, q);
            assert!(matches!(f, What::Hit(Hit::App(_))) && there, "{q}: {f:?}");
        }
        assert_eq!(first(&mut a, "word und").0, What::Hit(Hit::Scene(0)));
        // as many as start at once anywhere else, and no more
        while a.cfg.pins[0].items.len() < 15 {
            let n = a.cfg.pins[0].items.len();
            a.cfg.pin(&format!("demo!x{n}"));
        }
        assert!(a.can_start_scene(0));
        a.cfg.pin("demo!zuviel");
        a.menu.q.clear();
        a.menu.q.insert("word und");
        a.typed();
        assert!(!a.can_start_scene(0) && !a.menu.cells.iter().any(|c| matches!(c.what, What::Hit(Hit::Scene(_)))));
        a.fx.clear();
        a.do_act(Act::SceneStart(0));
        assert!(a.fx.is_empty());
    }
    #[test]
    fn a_later_time_asks_and_keeps_what_is_typed() {
        use crate::menu::{Hit, Spot, What};
        let mut a = demo(1);
        a.cfg.power_ask = true;
        let goes = |a: &App| a.fx.iter().any(|x| matches!(x, Fx::Power(..)));
        a.do_act(Act::LaterSet(PowerDo::Shutdown, crate::later::When::In(60)));
        a.build();
        a.do_act(Act::LaterAsk);
        let i = a.popup.items.iter().position(|i| matches!(i.act, Act::LaterNow)).unwrap();
        a.popup_act(i);
        assert!(!goes(&a) && a.popup.items.len() == 2 && a.usage.later.is_some());
        let yes = a.popup.items[0].act.clone();
        a.do_act(yes);
        assert!(goes(&a) && a.usage.later.is_none(), "it is done with, also when it is broken off");
        a.do_act(Act::LaterSet(PowerDo::Shutdown, crate::later::When::In(60)));
        // without the question at once
        a.fx.clear();
        a.cfg.power_ask = false;
        a.do_act(Act::LaterNow);
        assert!(goes(&a) && a.usage.later.is_none());
        // a time not understood stays as it was typed
        let t = format!("{} in 1 h 99", crate::menu::power_name(PowerDo::Shutdown).to_lowercase());
        a.menu.q.insert(&t);
        a.typed();
        let i = a.menu.cells.iter().position(|c| matches!(c.what, What::Hit(Hit::Fill(_)))).unwrap();
        a.choose(Spot::Cell(i), true);
        assert_eq!(a.menu.q.text(), t);
        // the word alone is no reason not to look for a program of that name
        a.menu.q.clear();
        a.menu.q.insert("standby");
        a.typed();
        assert!(a.menu.cells.iter().any(|c| matches!(c.what, What::Hit(Hit::Fill(_)))) && a.no_program());
    }
    #[test]
    fn a_folder_opened_by_its_digit_is_seen() {
        use crate::menu::{View, What};
        let mut a = demo(2);
        a.cfg.pins[0].items[1] = crate::cfg::Pin { name: "Mappe".into(), items: vec![crate::cfg::Pin { target: "demo!9".into(), ..Default::default() }], ..Default::default() };
        let seen = |a: &App| a.menu.cells.iter().any(|c| c.indent && matches!(c.what, What::App(_, Some(_))));
        a.menu.view = View::All;
        a.build();
        a.launch_nth(2);
        assert!(seen(&a) && a.menu.view == View::Home);
        a.launch_nth(2);
        assert!(!seen(&a));
        a.menu.q.insert("demo");
        a.typed();
        a.launch_nth(2);
        assert!(seen(&a) && a.menu.q.is_empty());
    }
    #[test]
    fn places_read_late_change_nothing() {
        use crate::scene::{Kept, zones};
        let mut a = demo(2);
        let z = zones()[1].1.clone();
        let send = |a: &mut App, turn: u32, t: &str| {
            *a.got_rooms.lock().unwrap() = Some(Kept::new(turn, 0, vec![("demo!0".into(), Some(z.clone())), (t.into(), None)]));
            a.rooms_came();
        };
        a.do_act(Act::SceneKeep(0));
        let turn = a.popup.asked;
        // closed meanwhile; an older question; a program that has left the group
        send(&mut a, turn, "demo!1");
        a.popup.shown = true;
        send(&mut a, turn - 1, "demo!1");
        send(&mut a, turn, "demo!7");
        assert!(!a.is_scene(0));
        // one window was open, the other keeps what it had
        a.cfg.pins[0].items[1].room = Some(zones()[4].1.clone());
        send(&mut a, turn, "demo!1");
        assert!(a.cfg.pins[0].items[0].room.as_ref() == Some(&z) && a.cfg.pins[0].items[1].room.as_ref() == Some(&zones()[4].1));
        assert!(a.popup.items.len() == 3 && a.popup.title.contains('1') && a.popup.title.contains('2'));
    }
    #[test]
    fn the_settings_change_the_side_bar_they_show() {
        let mut a = demo(3);
        let id = a.cfg.add_page("Arbeit").unwrap();
        a.kept = keep_of(&a.cfg);
        a.do_act(Act::SideBar(id));
        a.do_act(Act::SideOwn(id, true));
        a.do_act(Act::SideAdd("C:\\a.exe".into()));
        let n = a.cfg.side.len();
        assert!(a.cfg.bar(id).len() == n + 1 && a.cfg.bar(0).len() == n);
        a.do_act(Act::SideBar(0));
        a.do_act(Act::SideAdd("C:\\b.exe".into()));
        assert!(a.cfg.bar(id).len() == n + 1 && a.cfg.bar(0).len() == n + 1);
        // a name typed for an entry of the page is not taken back by an earlier undo
        a.cfg.bar_mut(id)[0].name = "Meins".into();
        a.keep_quiet();
        a.do_act(Act::Undo);
        assert!(a.cfg.bar(id)[0].name == "Meins" && a.cfg.bar(0).len() == n && a.cfg.bar(0)[0].name.is_empty());
        // the page goes: its bar goes with it, and the settings show the shared one
        a.do_act(Act::SideBar(id));
        a.do_act(Act::PageRemove(id));
        a.do_act(Act::SideDrop(0, a.cfg.side[0].target.clone()));
        assert_eq!(a.cfg.side.len(), n - 1);
        // written and read again
        a.do_act(Act::Undo);
        a.do_act(Act::Undo);
        let t = serde_json::to_string(&a.cfg).unwrap();
        let c: Config = serde_json::from_str(&t).unwrap();
        assert!(c == a.cfg && c.own_bar(id));
    }
    #[test]
    fn pages_folders_and_groups_by_hand() {
        use crate::cfg::at;
        let mut a = demo(6);
        a.do_act(Act::PageNew);
        let id = a.cfg.pages[0].id;
        // the new tab waits for its name, and shows nothing yet
        assert!(a.menu.page == id && matches!(a.menu.rename, Some((What::Page(p), _)) if p == id));
        a.menu.rename = Some((What::Page(id), Field::with("Arbeit")));
        a.finish_rename(true);
        assert_eq!(a.cfg.pages[0].name, "Arbeit");
        a.do_act(Act::Pin("demo!neu".into()));
        a.do_act(Act::ToPage(at(0, 0), id));
        a.build();
        let n = |a: &App| a.menu.cells.iter().filter(|c| matches!(c.what, What::App(..))).count();
        assert_eq!(n(&a), 2);
        a.do_act(Act::Page(0));
        a.build();
        assert_eq!(n(&a), 7);
        a.do_act(Act::NewStack(at(0, 0)));
        a.do_act(Act::Back);
        a.menu.rename = None;
        a.build();
        assert_eq!((a.menu.stack, n(&a), a.cfg.all_pins().count()), (Some(at(0, 0)), 7, 7));
        a.do_act(Act::Unstack(at(0, 0)));
        assert!(a.cfg.pins[0].items.iter().all(|p| !p.is_folder()));
        a.cfg.pins[0].closed = true;
        a.build();
        assert_eq!(n(&a), 2);
        a.do_act(Act::PageRemove(id));
        a.build();
        assert!(a.page() == 0 && a.cfg.all_pins().count() == 7 && a.cfg.pins.iter().all(|g| g.pages.is_empty()));
        a.do_act(Act::Undo);
        assert_eq!((a.cfg.pages.len(), a.cfg.pages[0].name.as_str()), (1, "Arbeit"));
    }
    #[test]
    fn what_the_reviews_found() {
        use crate::cfg::{Pin, at};
        let mut a = demo(5);
        let inside = a.cfg.pins[0].items.split_off(3);
        a.cfg.pins[0].items.insert(0, Pin { name: "O".into(), items: inside, ..Default::default() });
        a.build();
        // Alt+1 opens the folder in the first place, Alt+2 starts what comes next
        a.launch_nth(1);
        assert!(a.menu.stack == Some(at(0, 0)) && a.fx.is_empty());
        a.launch_nth(2);
        assert!(format!("{:?}", a.fx.len()) != "0");
        a.fx.clear();
        // a new page from "All programs" is seen while it is named
        a.menu.view = View::All;
        a.do_act(Act::PageNew);
        let id = a.menu.page;
        assert!(a.menu.cells.iter().any(|c| c.what == What::Page(id)));
        a.menu.rename = None;
        // three groups, the middle one not on the page
        a.cfg.pin_to_new_group(at(0, 1), "B", 0);
        a.cfg.pin_to_new_group(at(0, 1), "C", 0);
        (a.cfg.pins[0].pages, a.cfg.pins[2].pages) = (vec![id], vec![id]);
        a.do_act(Act::GroupUp(2));
        assert_eq!((a.cfg.pins[0].name.as_str(), a.cfg.pins[1].name.as_str(), a.group_above(2)), ("C", "B", Some(0)));
        // from "All" a new group stays on the page of the old one
        a.do_act(Act::Page(0));
        a.do_act(Act::NewGroup(at(2, 0)));
        assert_eq!(a.cfg.pins.last().unwrap().pages, vec![id]);
        // the search bar shows every group
        (a.menu.page, a.cfg.layout, a.menu.rename) = (id, Layout::Compact, None);
        a.build();
        assert!(a.page() == 0);
        // a key ends dragging
        a.menu.drag = Some(crate::menu::Drag { from: at(0, 0), side: None, cell: 0, to: None, x: 0.0, y: 0.0, mark: Default::default() });
        a.menu_key(VK_F2);
        assert!(a.menu.drag.is_none());
    }
    #[test]
    fn a_design_can_be_taken_back() {
        let mut a = demo(2);
        (a.cfg.accent, a.cfg.picture, a.cfg.rows) = (Some(0x123456), "x.png".into(), 9);
        let old = a.cfg.clone();
        for i in 0..crate::looks::designs().len() {
            a.do_act(Act::Design(Some(i)));
            assert!(a.cfg.rows == 9 && a.cfg.pins == old.pins);
        }
        a.do_act(Act::Design(None));
        assert!(a.cfg == old && a.usage.old_look.is_none());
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
    #[test]
    fn a_list_with_holes() {
        let mut a = demo(0);
        let app = |n: &str| apps::App { key: n.into(), name: n.into(), target: format!("{n}.lnk"), folder: String::new(), aumid: String::new(), also: Vec::new() };
        let say = |a: &mut App, v: Vec<apps::App>, whole| {
            *a.scanned.lock().unwrap() = Some((v, whole));
            a.scan_done();
        };
        a.usage = Default::default();
        a.fresh = true;
        say(&mut a, vec![], false);
        assert!(!a.ready && a.fresh);
        say(&mut a, vec![app("editor")], false);
        assert!(a.ready && a.fresh && a.apps.len() == 1 && a.cfg.pins.is_empty() && a.usage.seen.is_empty());
        say(&mut a, vec![app("editor"), app("paint")], true);
        assert!(!a.fresh && a.apps.len() == 2 && a.cfg.is_pinned("paint.lnk") && !a.usage.is_new("paint.lnk", util::unix_now()));
        say(&mut a, vec![app("editor")], false);
        assert_eq!(a.apps.len(), 2);
        // it stays that way: then that is all there is
        for _ in 0..6 {
            say(&mut a, vec![], false);
        }
        assert!(a.short_scans > 5 && a.apps.len() == 2 && a.listed);
        // opening the menu asks once more, but not every time
        assert!(!a.list_due());
        a.short_at = Instant::now().checked_sub(std::time::Duration::from_secs(61));
        assert!(a.list_due());
        say(&mut a, vec![app("paint")], false);
        assert!(a.apps.len() == 1 && a.apps[0].name == "paint");
        // the same on the very first start: something gets pinned in the end
        let mut a = demo(0);
        (a.usage, a.fresh) = (Default::default(), true);
        for _ in 0..6 {
            say(&mut a, vec![app("paint")], false);
        }
        assert!(!a.fresh && a.cfg.is_pinned("paint.lnk"));
        // a list that is whole at once has been read, and is not asked for again
        let mut a = demo(0);
        a.apps.clear();
        say(&mut a, vec![app("paint")], true);
        assert!(a.listed && !a.list_due());
    }
    #[test]
    fn taking_back_leaves_quiet_changes() {
        let mut a = demo(3);
        let id = a.cfg.add_page("Seite").unwrap();
        a.changed();
        a.do_act(Act::Unpin("demo!1".into()));
        a.cfg.pages[0].name = "Arbeit".into();
        a.keep_quiet();
        a.do_act(Act::Undo);
        assert!(a.cfg.is_pinned("demo!1") && a.cfg.pages[0].id == id && a.cfg.pages[0].name == "Arbeit");
    }
    #[test]
    fn a_growing_menu_stays_on_the_screen() {
        // at the taskbar the lower edge stays, hanging from it the upper one
        assert_eq!((moved(500, -50, false, 450, (0, 1040)), moved(50, -50, true, 450, (0, 1040))), (-50, 0));
        // in the middle of the screen there may be no room above
        assert_eq!(22 + moved(22, -34, false, 1020, (0, 1040)), 0);
        assert_eq!(moved(100, -900, true, 1000, (0, 1040)), -60);
        // the pointer at rest chooses nothing when the window moved under it
        let mut a = demo(9);
        a.build();
        (a.menu.mouse, a.menu.by_key, a.menu.active) = ((60.0, 101.0 / 1.5), true, Some(crate::menu::Spot::Power));
        a.menu.mouse.1 += 50.0 / 1.5;
        a.menu_mouse(WM_MOUSEMOVE, 60.0, 151.0 / 1.5);
        assert!(a.menu.active == Some(crate::menu::Spot::Power));
    }
    #[test]
    fn the_window_follows_every_new_size() {
        let mut a = demo(12);
        a.cfg.layout = Layout::Hub;
        a.build();
        a.menu.shown = true;
        a.menu.sized = Some((a.menu.w, a.menu.hgt));
        let fits = |a: &mut App| std::mem::take(&mut a.fx).iter().filter(|x| matches!(x, Fx::Fit)).count();
        a.build();
        assert_eq!(fits(&mut a), 0);
        // a new page is empty: less room is needed; back to all: more
        a.do_act(Act::PageNew);
        a.build();
        assert!(fits(&mut a) > 0 && a.menu.sized == Some((a.menu.w, a.menu.hgt)));
        a.do_act(Act::Page(0));
        assert_eq!(fits(&mut a), 1);
        a.cfg.layout = Layout::Slim;
        a.build();
        assert_eq!(fits(&mut a), 1);
    }
    #[test]
    fn a_finger_leaves_the_hit_chosen() {
        let mut a = demo(0);
        a.apps = (0..30).map(|n| apps::App { target: format!("{n}.lnk"), name: format!("Editor {n}"), key: format!("editor {n}"), folder: String::new(), aumid: String::new(), also: Vec::new() }).collect();
        a.menu.q = Field::with("edi");
        a.build();
        let r = a.menu.panes[0].r;
        a.menu_swipe(0.0, r.x + 9.0, r.y + 9.0, true);
        a.menu_key(VK_RETURN);
        assert!(a.fx.iter().any(|x| matches!(x, Fx::Go(_))));
    }
    #[test]
    fn as_many_shortcuts_as_windows_is_told() {
        let mut a = demo(0);
        for i in 0..crate::keys::MAX {
            assert!(!a.hotkeys_full("new.lnk"));
            a.cfg.give_hotkey(&format!("{i}.lnk"), format!("Ctrl+Alt+F{i}"));
        }
        assert!(a.hotkeys_full("new.lnk") && !a.hotkeys_full("3.LNK"));
        a.cfg.give_hotkey("new.lnk", "Ctrl+Alt+Q".into());
        a.cfg.tidy();
        assert_eq!(a.cfg.hotkeys.len(), crate::keys::MAX);
    }
}
