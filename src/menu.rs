//! The start menu: what is where (`build`), how it looks (`draw_menu`), what keys and mouse do.

use std::collections::HashSet;

use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{Act, App, Fx};
use crate::cfg::*;
use crate::later::Said;
use crate::gfx::{Al, Color, Rect, Surface, f, hex, rc};
use crate::launch::Go;
use crate::player::Key;
use crate::popup::Item;
use crate::ui::{self, Field, Theme};
use crate::util::{self, tr};
use crate::update::{self, Status};
use crate::{known, launch, search};

#[derive(Clone, PartialEq, Debug)]
pub enum Hit {
    App(String),
    Setting(&'static str),
    Task(usize),
    File(String, bool),
    Sum(String),
    Command(String, String),
    Web,
    /// a web shortcut: its address
    Site(String),
    /// puts this text into the search field
    Fill(String),
    /// shutting down and the like at a later time
    Later(PowerDo, crate::later::When),
    /// a group whose programs have their places
    Scene(usize),
    /// an open window, its process and its icon
    Window(isize, u32, String),
    /// a program that could be installed: name and id
    Install(String, String),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum What {
    #[default]
    Nothing,
    App(String, Option<At>),
    /// a folder of the Start menu in the list of all programs
    Folder(String),
    /// a folder of pins
    Stack(At),
    /// "Start all" of a folder of pins
    StartAll(At),
    Side(usize),
    /// "…": the symbols from this one on have no room
    Rest(usize),
    Hit(Hit),
    Group(usize),
    /// a tab, 0 = all groups
    Page(u32),
    NewPage,
    Widget(Widget),
    /// the calendar one month back or on
    Month(i32),
    /// a drive
    Place(String),
    /// a button of what is playing
    Music(crate::player::Key),
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Kind {
    #[default]
    Row,
    Tile,
    Head,
    Icon,
    Line,
    Hint,
    Tab,
    /// a small button with a sign only
    Sign,
    Link,
    /// around an open folder
    Frame,
    Card,
    Drive,
}

#[derive(Clone, Debug, Default)]
pub struct Cell {
    /// where it is with nothing scrolled
    pub r: Rect,
    pub pane: usize,
    pub kind: Kind,
    pub what: What,
    pub label: String,
    pub sub: String,
    /// own icon of a pin
    pub icon: String,
    pub new: bool,
    pub indent: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Cell(usize),
    Power,
    More,
    All,
    User,
    /// a new version of this program, or what is going to happen later
    Update,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Pane {
    pub r: Rect,
    pub at: f32,
    pub full: f32,
}
impl Pane {
    pub fn max(&self) -> f32 {
        (self.full - self.r.h).max(0.0)
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum View {
    #[default]
    Home,
    All,
}

/// Where a pin being dragged would land.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drop {
    Before(At),
    Onto(At),
    Page(u32),
    /// before this entry of the side bar
    Side(usize),
}
pub struct Drag {
    pub from: At,
    /// an entry of the side bar, not a pin
    pub side: Option<usize>,
    pub cell: usize,
    pub x: f32,
    pub y: f32,
    pub to: Option<Drop>,
    pub mark: Rect,
}

#[derive(Default)]
pub struct Menu {
    pub h: HWND,
    pub shown: bool,
    pub scale: f32,
    pub w: f32,
    pub hgt: f32,
    pub view: View,
    pub q: Field,
    pub cells: Vec<Cell>,
    pub panes: [Pane; PANES],
    /// height of the headline of the grid
    pub title: f32,
    /// height of the bar at the bottom, 0 = there is none
    pub foot: f32,
    /// width of the screen
    pub wide: f32,
    pub page: u32,
    /// the page this hour chose
    pub meant: Option<u32>,
    /// the open folder of pins
    pub stack: Option<At>,
    /// months from this one the calendar shows
    pub month: i32,
    /// the time shown last
    pub minute: String,
    /// what its button says about shutting down later
    pub later: String,
    /// the pane a finger pulls
    pub swipe: usize,
    /// below a taskbar at the top: it grows downwards
    pub hangs: bool,
    /// where it stands: what `placement` was asked with
    pub spot: Option<crate::app::Stand>,
    /// the size its window has
    pub sized: Option<(f32, f32)>,
    /// the drives of this PC
    pub roots: Vec<String>,
    pub search: Rect,
    pub power: Rect,
    pub more: Rect,
    pub all: Rect,
    pub user: Rect,
    pub update: Rect,
    pub active: Option<Spot>,
    /// the active entry was chosen by keyboard
    pub by_key: bool,
    pub down: Option<(Spot, f32, f32)>,
    pub drag: Option<Drag>,
    pub open: HashSet<String>,
    pub rename: Option<(What, Field)>,
    pub mouse: (f32, f32),
    pub bar: Option<(usize, f32)>,
    pub surface: Option<Surface>,
    pub limit: f32,
}

/// Lists: 0 programs, 1 pins beside them, 2 side bar; then the tabs and the widgets.
const PANES: usize = 5;
pub const TABS: usize = 3;
pub const WIDGETS: usize = 4;
const PAD: f32 = 8.0;
const BAR: f32 = 38.0;
/// Room for a scroll bar.
const BAR_W: f32 = 8.0;
/// Close beside these lists stands something else: their scroll bar takes its room from them.
fn bar_inside(l: Layout, p: usize) -> bool {
    p == 2 || matches!(l, Layout::Slim | Layout::Columns)
}

impl App {
    fn row_h(&self) -> f32 {
        (self.cfg.icon as f32 + 10.0).max(30.0) + self.cfg.row_gap as f32
    }
    /// The side bar as shown: nothing while it is switched off.
    pub fn side_shown(&self) -> &[Side] {
        if self.cfg.side_bar { self.bar() } else { &[] }
    }
    /// The side bar of the page in use.
    pub fn bar(&self) -> &[Side] {
        self.cfg.bar(self.page())
    }
    /// The room the longest side bar of all pages takes, None when there is none at all: the menu
    /// keeps its size whatever page is chosen.
    fn side_room(&self) -> Option<f32> {
        if !self.cfg.side_bar {
            return None;
        }
        let pages = self.cfg.pages.iter().filter(|_| self.cfg.layout != Layout::Compact).map(|p| p.id);
        std::iter::once(0).chain(pages).map(|p| self.cfg.bar(p)).filter(|v| !v.is_empty()).map(|v| v.iter().map(|s| self.side_len(s)).sum()).max_by(f32::total_cmp)
    }
    /// The bar stands upright and shows names beside its icons.
    fn side_named(&self) -> bool {
        self.cfg.layout == Layout::Columns || self.cfg.side_names && matches!(self.cfg.layout, Layout::Slim | Layout::Tiles)
    }
    fn side_across(&self) -> bool {
        matches!(self.cfg.layout, Layout::Grid | Layout::Hub | Layout::Compact)
    }
    /// How much of the bar an entry takes.
    fn side_len(&self, s: &Side) -> f32 {
        let (size, gap) = (self.cfg.side_size as f32, self.cfg.side_gap as f32);
        if s.is_line() {
            13.0
        } else if self.side_across() {
            40.0 + gap
        } else if self.side_named() {
            (size + 12.0).max(34.0) + gap
        } else {
            (size + 14.0).max(36.0) + gap
        }
    }
    /// The search field stays away until something is typed.
    fn search_away(&self) -> bool {
        self.cfg.search_box == SearchBox::Typing && !self.searching() && self.cfg.layout != Layout::Compact
    }
    /// Width of a program among tiles. All columns fit on the screen.
    fn tile_w(&self) -> f32 {
        let w = 100.0 * self.cfg.width as f32 / 100.0;
        if self.menu.wide > 0.0 { w.min((self.menu.wide - 60.0) / self.cfg.columns as f32).max(60.0) } else { w }
    }
    /// The same for list and tiles side by side: width of the list, of a tile, and how many tiles
    /// there is room for.
    fn list_and_tile(&self) -> (f32, f32, f32) {
        let list = 262.0 * self.cfg.width as f32 / 100.0;
        if self.menu.wide <= 0.0 {
            return (list, 88.0, self.cfg.columns as f32);
        }
        let (rest, n) = (self.menu.wide - 42.0 - if self.side_named() { 160.0 } else { 48.0 }, self.cfg.columns as f32);
        let tile = ((rest - 200.0) / n).clamp(60.0, 88.0);
        let list = list.min((rest - n * tile).max(200.0));
        (list, tile, ((rest - list) / tile + 0.01).floor().clamp(1.0, n))
    }
    /// Height of the tiles beside the list: the icon and two lines below it.
    fn tile_h(&self) -> f32 {
        (self.cfg.icon as f32 + 52.0).max(88.0)
    }
    pub fn searching(&self) -> bool {
        !self.menu.q.is_empty()
    }
    fn search_top(&self) -> bool {
        match self.cfg.search_pos {
            SearchPos::Top => true,
            SearchPos::Bottom => !matches!(self.cfg.layout, Layout::Compact),
            SearchPos::Auto => !matches!(self.cfg.layout, Layout::Slim | Layout::Columns),
        }
    }

    pub fn app_name(&self, target: &str) -> String {
        if let Some(k) = known::find(target) {
            return k.name().into();
        }
        if let Some(a) = self.find_app(target) {
            return a.name.clone();
        }
        if let Some(n) = self.usage.names.get(target) {
            return n.clone();
        }
        if let Some(u) = web_address(target) {
            return u.trim_end_matches('/').trim_start_matches("www.").to_string();
        }
        let p = std::path::Path::new(target);
        // only shortcuts and programs lose their ending
        let cut = p.extension().is_some_and(|x| ["lnk", "url", "exe", "appref-ms"].iter().any(|k| x.eq_ignore_ascii_case(k)));
        (if cut { p.file_stem() } else { p.file_name() }).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| target.to_string())
    }

    /// The page (tab) in use; 0 = all groups.
    pub fn page(&self) -> u32 {
        // the search bar has no tabs to get back with
        if self.cfg.layout != Layout::Compact && self.cfg.pages.iter().any(|p| p.id == self.menu.page) { self.menu.page } else { 0 }
    }
    /// The groups on the page in use.
    fn groups_shown(&self) -> Vec<usize> {
        let p = self.page();
        (0..self.cfg.pins.len()).filter(|g| p == 0 || self.cfg.pins[*g].pages.contains(&p)).collect()
    }
    /// The group shown above this one.
    pub fn group_above(&self, g: usize) -> Option<usize> {
        let v = self.groups_shown();
        let i = v.iter().position(|x| *x == g)?;
        v.get(i.checked_sub(1)?).copied()
    }
    /// Scrolls to the name being typed.
    pub fn show_rename(&mut self) {
        self.build();
        let i = self.menu.rename.as_ref().and_then(|r| self.menu.cells.iter().rposition(|c| c.what == r.0));
        if i.is_some() {
            self.menu.active = i.map(Spot::Cell);
            self.show_active();
        }
    }
    /// As many widgets as fit into `room`.
    fn plan_widgets(&self, w: f32, room: f32) -> (Vec<(Widget, Rect)>, f32) {
        // the layout "Hub" has its clock at the top
        let mut v: Vec<Widget> = self.cfg.widgets().iter().copied().filter(|k| self.cfg.layout != Layout::Hub || *k != Widget::Clock).collect();
        // shown only while there is something to show
        v.retain(|k| match k {
            Widget::Music => self.song().is_some(),
            Widget::Battery => self.battery().is_some(),
            _ => true,
        });
        let drives = if self.demo { 2 } else { self.menu.roots.len() };
        loop {
            let r = crate::widgets::arrange(&v, w, drives);
            if r.1 <= room || v.is_empty() {
                return r;
            }
            v.pop();
        }
    }

    /// Places everything for the layout chosen; `limit` is the height of the screen.
    pub fn build(&mut self) {
        // list and tiles always show all programs: there is no other view to go back from
        if self.cfg.layout == Layout::Tiles {
            self.menu.view = View::Home;
        }
        if self.menu.roots.is_empty() && !self.demo && self.cfg.widgets().contains(&Widget::Drives) {
            self.menu.roots = crate::widgets::roots();
        }
        let shown = self.groups_shown();
        let layout = self.cfg.layout;
        let find = self.searching();
        let home = !find && self.menu.view == View::Home;
        let row = self.row_h();
        let (side, has_side) = (self.side_room().unwrap_or(0.0), self.side_room().is_some());
        let (named, away) = (self.side_named(), self.search_away());
        let wider = self.cfg.width as f32 / 100.0;
        let limit = if self.menu.limit > 0.0 { self.menu.limit } else { 1400.0 };
        let top = self.search_top();
        // the list keeps room for a few rows, whatever stands above it
        let cell = self.cfg.icon.max(32) as f32 + 58.0;
        let cols = self.cfg.columns as f32;
        let tile = self.tile_w();
        let (list, small, across) = self.list_and_tile();
        let (widgets, wh) = match layout {
            Layout::Slim => self.plan_widgets(270.0 * wider, limit - 5.0 * row - 110.0),
            Layout::Columns => self.plan_widgets(300.0 * wider, limit - 5.0 * row - 150.0),
            Layout::Tiles => self.plan_widgets(across * small - 10.0, limit - 2.0 * self.tile_h() - 90.0),
            Layout::Grid => self.plan_widgets((cols * tile).max(428.0), limit - 1.5 * cell - 230.0),
            Layout::Hub => self.plan_widgets((cols * tile).max(496.0), limit - 1.3 * cell - 260.0),
            Layout::Compact => (Vec::new(), 0.0),
        };
        let tabs = !self.cfg.pages.is_empty() && layout != Layout::Compact;
        // in the grid the tabs stand in the line of the headline
        let th = if tabs && !matches!(layout, Layout::Grid | Layout::Hub) { 40.0 } else { 0.0 };
        let mut spot: Option<(f32, f32)> = None;
        self.menu.later = self.later_label();
        let new = self.badge_label();
        let new_w = if new.is_empty() { 0.0 } else { self.gfx.width(&new, f(12.5)) + 54.0 };
        let c = &self.cfg;
        let pins_h: f32 = shown.iter().map(|g| 32.0 + if c.pins[*g].closed { 0.0 } else { (c.pins[*g].items.len() as f32 / cols).ceil() * cell }).sum();
        let empty = rc(0.0, 0.0, 0.0, 0.0);
        let m = &mut self.menu;
        let keep = m.panes.map(|p| p.at);
        (m.more, m.all, m.user, m.update, m.power, m.foot) = (empty, empty, empty, empty, empty, 0.0);
        // in the bar at the bottom: with its text where the icons leave room for it
        let hint = |p: &mut Rect| {
            if new_w == 0.0 {
                return empty;
            }
            let r = rc(p.x, p.y, if new_w + 8.0 + side <= p.w { new_w } else { 38.0 }, p.h);
            (p.x, p.w) = (p.x + r.w + 8.0, p.w - r.w - 8.0);
            r
        };
        let room = if new_w > 0.0 { 40.0 } else { 0.0 };
        (m.panes[1].r, m.panes[TABS].r, m.panes[WIDGETS].r) = (empty, empty, empty);
        match layout {
            Layout::Slim => {
                let list = 270.0 * wider;
                // the column at the edge, as long as something stands in it
                let column = has_side || c.all_button || room > 0.0;
                let rail = if !(column || c.power_button) { 0.0 } else if named { 152.0 } else { 40.0 };
                m.w = if rail > 0.0 { PAD + list + 6.0 + rail + PAD - 2.0 } else { PAD + list + PAD };
                let all = if c.all_button { 40.0 } else { 0.0 };
                let extra = all + room;
                let want = (c.rows as f32 * row + wh + th).max(side + extra);
                m.hgt = (want + 3.0 * PAD + BAR).min(limit);
                let body = m.hgt - 3.0 * PAD - BAR;
                let y = if top { PAD + BAR + PAD } else { PAD };
                let sy = if top { PAD } else { PAD + body + PAD };
                m.search = rc(PAD, sy, list, BAR);
                let x = m.w - rail - PAD + 2.0;
                if c.power_button {
                    m.power = rc(x, sy, rail, BAR);
                }
                let (ly, lh) = if away { (PAD, m.hgt - 2.0 * PAD) } else { (y, body) };
                m.panes[0].r = rc(PAD, ly, if column || rail == 0.0 || away { list } else { list + 6.0 + rail - 2.0 }, lh);
                if c.all_button {
                    m.all = rc(x, y, rail, 36.0);
                }
                if room > 0.0 {
                    m.update = rc(x, y + all, rail, 36.0);
                }
                m.panes[2].r = if has_side { rc(x, y + extra, rail, body - extra) } else { empty };
            }
            Layout::Columns => {
                let (list, wing) = (300.0 * wider, 196.0);
                let column = has_side || c.show_user || c.power_button || room > 0.0;
                m.w = PAD + list + PAD + if column { wing + PAD } else { 0.0 };
                let foot = if c.all_button { 38.0 } else { 0.0 };
                let head = if c.show_user { 62.0 } else { 6.0 };
                let want = (c.rows as f32 * row + wh + th + foot + PAD + BAR).max(head + side + 14.0 + BAR + room);
                m.hgt = (want + 2.0 * PAD).min(limit);
                let y0 = if top && !away { PAD + BAR + PAD } else { PAD };
                let body = m.hgt - if away { 2.0 * PAD } else { 3.0 * PAD + BAR } - foot;
                m.search = rc(PAD, if top { PAD } else { m.hgt - PAD - BAR }, list, BAR);
                m.panes[0].r = rc(PAD, y0, list, body);
                if c.all_button {
                    m.all = rc(PAD, y0 + body, list, 34.0);
                }
                let x = PAD + list + PAD;
                if c.show_user {
                    m.user = rc(x + 6.0, PAD + 6.0, wing - 12.0, 50.0);
                }
                let low = m.hgt - PAD - if c.power_button { BAR } else { 0.0 };
                if c.power_button {
                    m.power = rc(x + 6.0, low, wing - 12.0 - 32.0, BAR - 6.0);
                    m.more = rc(m.power.right(), low, 32.0, BAR - 6.0);
                }
                m.panes[2].r = if has_side { rc(x + 6.0, PAD + head, wing - 12.0, low - 6.0 - PAD - head - room) } else { empty };
                if room > 0.0 {
                    m.update = rc(x + 6.0, low - room, wing - 12.0, 34.0);
                }
            }
            Layout::Grid => {
                let edge = 26.0;
                m.w = (2.0 * edge + cols * tile).max(480.0);
                m.foot = if c.show_user || c.power_button || has_side || new_w > 0.0 { 60.0 } else { 0.0 };
                let foot = m.foot.max(10.0);
                // as high as the pins need, within reason
                m.hgt = ((76.0 + 34.0 + pins_h + 60.0).clamp(500.0, 680.0) + wh).min(limit);
                let sy = if top { 20.0 } else { m.hgt - foot - 50.0 };
                m.search = rc(edge, sy, m.w - 2.0 * edge, 40.0);
                let mut y = if top && !away { 76.0 } else { 18.0 };
                let end = if top || away { m.hgt - foot - 6.0 } else { m.hgt - foot - 58.0 };
                if home && wh > 0.0 {
                    spot = Some((edge, y));
                    y += wh;
                }
                if c.all_button && !find {
                    m.all = rc(m.w - edge - 104.0, y, 104.0, 28.0);
                }
                m.title = y;
                m.panes[0].r = rc(edge - 6.0, y + 34.0, m.w - 2.0 * edge + 12.0, end - y - 34.0);
                let mut right = m.w - edge + 4.0;
                if c.power_button {
                    m.power = rc(m.w - edge - 34.0, m.hgt - foot + 11.0, 38.0, 38.0);
                    right = m.power.x - 6.0;
                }
                let mut left = edge - 6.0;
                if c.show_user {
                    // a long name gives way before an icon has to
                    let w = if new_w > 0.0 { (right - left - side - 56.0).clamp(54.0, 190.0) } else { 190.0 };
                    m.user = rc(edge - 6.0, m.hgt - foot + 9.0, w, 42.0);
                    left += w + 10.0;
                }
                let mut p = rc(left, m.hgt - foot + 11.0, right - left, 38.0);
                m.update = hint(&mut p);
                m.panes[2].r = if has_side { p } else { empty };
            }
            Layout::Hub => {
                let edge = 22.0;
                m.w = 2.0 * edge + (cols * tile).max(496.0);
                m.foot = if c.power_button || has_side || new_w > 0.0 { 54.0 } else { 0.0 };
                let foot = m.foot.max(12.0);
                let head = if c.show_user || c.hub.contains(&Widget::Clock) { 78.0 } else { 16.0 };
                let bar = if away { 0.0 } else { 54.0 };
                // (the height stays when the search field comes)
                m.hgt = (head + 54.0 + 34.0 + pins_h.clamp(cell, 3.0 * cell + 32.0) + 8.0 + wh + foot).min(limit);
                if c.show_user {
                    let room = if c.hub.contains(&Widget::Clock) { 150.0 } else { 0.0 };
                    m.user = rc(edge - 6.0, 12.0, m.w - 2.0 * edge + 6.0 - room, 60.0);
                }
                m.search = rc(edge, if top { head } else { m.hgt - foot - 50.0 }, m.w - 2.0 * edge, 40.0);
                let y = if top { head + bar } else { head };
                let end = m.hgt - foot - if top { 0.0 } else { bar };
                let wh = if home { wh } else { 0.0 };
                if wh > 0.0 {
                    spot = Some((edge, end - wh));
                }
                if c.all_button && !find {
                    m.all = rc(m.w - edge - 104.0, y, 104.0, 28.0);
                }
                m.title = y;
                m.panes[0].r = rc(edge - 6.0, y + 34.0, m.w - 2.0 * edge + 12.0, end - wh - y - 34.0 - 8.0);
                let mut right = m.w - edge + 6.0;
                if c.power_button {
                    m.power = rc(m.w - edge - 32.0, m.hgt - foot + 8.0, 38.0, 38.0);
                    right = m.power.x - 6.0;
                }
                let mut p = rc(edge - 6.0, m.hgt - foot + 8.0, right - edge + 6.0, 38.0);
                m.update = hint(&mut p);
                m.panes[2].r = if has_side { p } else { empty };
            }
            Layout::Tiles => {
                let rail = if !(has_side || c.power_button || room > 0.0) { 0.0 } else if named { 160.0 } else { 48.0 };
                m.w = rail + 10.0 + list + 14.0 + across * small + 10.0;
                m.hgt = (c.rows as f32 * row + 3.0 * PAD + BAR).max(560.0 + (wh + th) * 0.6).min(limit);
                let x = rail + 10.0;
                m.search = rc(x, if top { 10.0 } else { m.hgt - 10.0 - BAR }, list, BAR);
                m.panes[0].r = if away { rc(x, 10.0, list, m.hgt - 20.0) } else { rc(x, if top { 10.0 + BAR + 8.0 } else { 10.0 }, list, m.hgt - 28.0 - BAR) };
                m.panes[1].r = rc(x + list + 14.0, 10.0, across * small, m.hgt - 20.0);
                let low = m.hgt - 10.0 - if c.power_button { 38.0 } else { 0.0 };
                if c.power_button {
                    m.power = rc(5.0, low, rail - 10.0, 38.0);
                }
                m.panes[2].r = if has_side { rc(5.0, 10.0, rail - 10.0, low - 14.0 - room) } else { empty };
                if room > 0.0 {
                    m.update = rc(5.0, low - room, rail - 10.0, 38.0);
                }
            }
            Layout::Compact => {
                m.w = 560.0 * wider;
                m.foot = if c.power_button || c.all_button || has_side || new_w > 0.0 { 50.0 } else { 0.0 };
                let foot = m.foot.max(8.0);
                m.hgt = (12.0 + 50.0 + 8.0 + c.rows.min(10) as f32 * row + foot + 4.0).min(limit);
                m.search = rc(12.0, 12.0, m.w - 24.0, 50.0);
                m.panes[0].r = rc(12.0, 70.0, m.w - 24.0, m.hgt - 70.0 - foot - 2.0);
                let mut right = m.w - 12.0;
                if c.power_button {
                    m.power = rc(m.w - 50.0, m.hgt - foot + 6.0, 38.0, 38.0);
                    right = m.power.x - 6.0;
                }
                if c.all_button {
                    m.all = rc(12.0, m.hgt - foot + 6.0, 38.0, 38.0);
                }
                let x = if c.all_button { 56.0 } else { 12.0 };
                let mut p = rc(x, m.hgt - foot + 6.0, right - x, 38.0);
                m.update = hint(&mut p);
                m.panes[2].r = if has_side { p } else { empty };
            }
        }
        let old = std::mem::take(&mut m.cells);
        let over = layout == Layout::Tiles;
        if matches!(layout, Layout::Grid | Layout::Hub) {
            if home && tabs {
                m.panes[TABS].r = rc(m.search.x - 4.0, m.title - 1.0, m.search.w + 4.0 - if m.all.w > 0.0 { m.all.w + 10.0 } else { 0.0 }, 31.0);
            }
        } else if home || over {
            // widgets and tabs stand on top of the pins, which move down
            let p = &mut m.panes[over as usize].r;
            if wh > 0.0 {
                spot = Some((p.x, p.y));
            }
            if tabs {
                let t = rc(p.x, p.y + wh, p.w, 32.0);
                (p.y, p.h) = (p.y + wh + th, p.h - wh - th);
                m.panes[TABS].r = t;
            } else {
                (p.y, p.h) = (p.y + wh, p.h - wh);
            }
        }
        if away {
            m.search = empty;
        }
        if self.menu.stack.is_some_and(|a| !self.cfg.at(a).is_some_and(|p| p.is_folder())) {
            self.menu.stack = None;
        }
        if let Some((x, y)) = spot {
            let w = widgets.iter().map(|v| v.1.right()).fold(0.0, f32::max);
            self.menu.panes[WIDGETS].r = rc(x, y, w, wh);
            self.put_widgets(widgets, x, y);
        }
        if self.menu.panes[TABS].r.w > 0.0 {
            self.fill_tabs();
        }
        if self.searching() {
            self.fill_results();
        } else if self.menu.view == View::All || over || (self.cfg.pins.is_empty() && !self.cfg.most_used && self.page() == 0) {
            self.fill_all();
        } else {
            self.fill_home();
            if self.page() == 0 && !self.menu.cells.iter().any(|c| c.pane == 0) {
                self.fill_all();
            }
        }
        if over {
            self.fill_pins(1, true);
        }
        self.fill_side(if named { Kind::Row } else { Kind::Icon });
        let m = &mut self.menu;
        for p in 0..PANES {
            let full = m.cells.iter().filter(|c| c.pane == p).map(|c| c.r.bottom() - m.panes[p].r.y).fold(0.0, f32::max);
            m.panes[p].full = if p < 3 { full } else { 0.0 };
            m.panes[p].at = keep[p].clamp(0.0, m.panes[p].max());
            let k = m.panes[p];
            if bar_inside(layout, p) && k.max() > 0.5 && k.r.w >= 60.0 {
                let end = k.r.right() - BAR_W;
                for c in m.cells.iter_mut().filter(|c| c.pane == p) {
                    c.r.w = c.r.w.min(end - c.r.x);
                }
            }
        }
        // the same entry may stand elsewhere now, and another one in its place
        let now = |i: usize| {
            let c = old.get(i)?;
            let same = |n: &&Cell| n.what == c.what && n.kind == c.kind && n.pane == c.pane;
            if m.cells.get(i).filter(same).is_some() {
                return Some(i);
            }
            m.cells.iter().position(|n| same(&n)).or_else(|| {
                // a pin that moved is known by its target
                let What::App(t, Some(_)) = &c.what else { return None };
                m.cells.iter().position(|n| n.pane == c.pane && matches!(&n.what, What::App(u, Some(_)) if u == t))
            })
        };
        let spot = |s: Spot| match s {
            Spot::Cell(i) => now(i).map(Spot::Cell),
            Spot::Update if m.update.w == 0.0 => None,
            s => Some(s),
        };
        let (active, down) = (m.active.and_then(spot), m.down.and_then(|d| Some((spot(d.0)?, d.1, d.2))));
        let drag = m.drag.as_ref().map(|d| now(d.cell));
        (m.active, m.down) = (active, down);
        match (drag, &mut m.drag) {
            (Some(Some(i)), Some(d)) => {
                d.cell = i;
                match &m.cells[i].what {
                    What::App(_, Some(at)) => d.from = *at,
                    What::Side(n) => d.side = Some(*n),
                    _ => {}
                }
            }
            (Some(None), _) => m.drag = None,
            _ => {}
        }
        if find && m.active.is_none() {
            m.active = m.cells.iter().position(|c| c.pane == 0 && selectable(c)).map(Spot::Cell);
        }
        // the window goes along, whatever it was that changed the size
        let now = (self.menu.w, self.menu.hgt);
        if self.menu.shown && self.menu.sized.is_some_and(|s| s != now) {
            self.menu.sized = Some(now);
            self.fx.push(Fx::Fit);
        }
    }

    /// The tabs in one line; when it is full they get narrower.
    fn fill_tabs(&mut self) {
        let r = self.menu.panes[TABS].r;
        let mut v: Vec<(u32, String)> = vec![(0, tr("Alle", "All").into())];
        v.extend(self.cfg.pages.iter().map(|p| (p.id, p.name.clone())));
        let plus = if v.len() <= MAX_PAGES && self.cfg.page_button { 28.0 } else { 0.0 };
        let ws: Vec<f32> = v.iter().map(|x| (self.gfx.width(&x.1, f(12.5).semi()) + 24.0).max(40.0)).collect();
        // only the long ones get shorter, down to an equal share
        let (mut room, mut left, mut most) = (r.w - plus - 2.0 * v.len() as f32, ws.len(), f32::MAX);
        let mut by: Vec<f32> = ws.clone();
        by.sort_by(f32::total_cmp);
        for w in by {
            if w * left as f32 > room {
                most = (room / left as f32).max(8.0);
                break;
            }
            room -= w;
            left -= 1;
        }
        let mut x = r.x;
        for ((id, label), w) in v.into_iter().zip(ws) {
            let w = w.min(most);
            self.menu.cells.push(Cell { r: rc(x, r.y, w, r.h), pane: TABS, kind: Kind::Tab, what: What::Page(id), label, ..Default::default() });
            x += w + 2.0;
        }
        if plus > 0.0 {
            self.menu.cells.push(Cell { r: rc(x, r.y, 28.0, r.h), pane: TABS, kind: Kind::Sign, what: What::NewPage, ..Default::default() });
        }
    }

    fn end_of(&self, pane: usize) -> f32 {
        let y = self.menu.panes[pane].r.y;
        self.menu.cells.iter().filter(|c| c.pane == pane).map(|c| c.r.bottom()).fold(y, f32::max)
    }
    fn push_row(&mut self, pane: usize, what: What, label: String, sub: String, h: f32) -> &mut Cell {
        let (y, p) = (self.end_of(pane), self.menu.panes[pane].r);
        self.menu.cells.push(Cell { r: rc(p.x, y, p.w, h), pane, kind: Kind::Row, what, label, sub, ..Default::default() });
        self.menu.cells.last_mut().unwrap()
    }
    fn push_head(&mut self, pane: usize, label: &str, what: What) {
        let first = !self.menu.cells.iter().any(|c| c.pane == pane);
        self.push_row(pane, what, label.into(), String::new(), if first { 26.0 } else { 32.0 }).kind = Kind::Head;
    }

    fn fill_home(&mut self) {
        let tiles = matches!(self.cfg.layout, Layout::Grid | Layout::Hub);
        if self.cfg.most_used && self.page() == 0 {
            let v = self.most_used(if tiles { self.cfg.columns as usize } else { 5 });
            if !v.is_empty() {
                self.push_head(0, tr("Häufig verwendet", "Most used"), What::Nothing);
                let v: Vec<_> = v.into_iter().map(|t| (What::App(t, None), Pin::default())).collect();
                self.push_apps(0, v, tiles);
                if self.cfg.pins.first().is_some_and(|g| !g.items.is_empty() && g.name.is_empty() && !g.closed) && !self.is_scene(0) {
                    self.push_head(0, tr("Angeheftet", "Pinned"), What::Nothing);
                }
            }
        }
        self.fill_pins(0, tiles);
    }

    fn fill_pins(&mut self, pane: usize, tiles: bool) {
        let groups = self.cfg.pins.clone();
        let shown = self.groups_shown();
        let many = shown.len() > 1;
        for (k, g) in shown.iter().copied().enumerate() {
            let grp = &groups[g];
            let named = !grp.name.is_empty();
            // one group without a name needs no headline (the grid has one of its own), unless it is started there
            if named || grp.closed || self.is_scene(g) || (many && k > 0) || (self.cfg.layout == Layout::Tiles && (many || k == 0)) {
                self.push_head(pane, if named { &grp.name } else { tr("Angeheftet", "Pinned") }, What::Group(g));
                if grp.closed {
                    self.menu.cells.last_mut().unwrap().sub = grp.items.len().to_string();
                    continue;
                }
            }
            let v = grp.items.iter().enumerate().map(|(i, p)| (if p.is_folder() { What::Stack(at(g, i)) } else { What::App(p.target.clone(), Some(at(g, i))) }, p.clone())).collect();
            self.push_apps(pane, v, tiles);
        }
        if shown.is_empty() && (pane == 1 || self.page() != 0) {
            self.push_row(pane, What::Nothing, tr("Rechtsklick auf ein Programm heftet es hier an", "Right-click a program to pin it here").into(), String::new(), 60.0).kind = Kind::Hint;
        }
    }

    pub fn pin_label(&self, p: &Pin) -> String {
        if !p.name.is_empty() {
            p.name.clone()
        } else if p.is_folder() {
            tr("Ordner", "Folder").into()
        } else {
            self.app_name(&p.target)
        }
    }

    /// Entries below each other or as tiles. An open folder shows its programs right below.
    fn push_apps(&mut self, pane: usize, v: Vec<(What, Pin)>, tiles: bool) {
        let p = self.menu.panes[pane].r;
        self.push_in(pane, v, tiles, p.x, p.w);
    }
    fn push_in(&mut self, pane: usize, v: Vec<(What, Pin)>, tiles: bool, x: f32, w: f32) {
        let now = util::unix_now();
        let row = self.row_h();
        let mut y = self.end_of(pane);
        let (cw, ch) = if self.cfg.layout == Layout::Tiles { (self.list_and_tile().1, self.tile_h()) } else { (self.tile_w(), self.cfg.icon.max(32) as f32 + 58.0) };
        let cols = ((w + 1.0) / cw).floor().max(1.0);
        let gx = if tiles { (w - cols * cw) / 2.0 } else { 0.0 };
        let (mut col, mut open) = (0.0, None);
        for (what, pin) in v {
            let (label, new) = match &what {
                What::App(t, _) => (if pin.name.is_empty() { self.app_name(t) } else { pin.name.clone() }, self.cfg.mark_new && self.usage.is_new(t, now)),
                _ => (self.pin_label(&pin), false),
            };
            let stack = match what {
                What::Stack(a) if self.menu.stack == Some(a) => Some((a, pin.items.clone())),
                _ => None,
            };
            if tiles {
                if col >= cols {
                    (col, y) = (0.0, y + ch);
                    if let Some(s) = open.take() {
                        y = self.push_stack(pane, s, x, y, w);
                    }
                }
                self.menu.cells.push(Cell { r: rc(x + gx + col * cw, y, cw, ch), pane, kind: Kind::Tile, what, label, icon: pin.icon, new, ..Default::default() });
                col += 1.0;
                open = open.or(stack);
            } else {
                let c = self.push_row(pane, what, label, String::new(), row);
                (c.new, c.icon) = (new, pin.icon);
                if let Some((a, items)) = stack {
                    for (j, q) in items.into_iter().enumerate() {
                        let label = self.pin_label(&q);
                        let c = self.push_row(pane, What::App(q.target, Some(At { j: Some(j), ..a })), label, String::new(), row);
                        (c.indent, c.icon) = (true, q.icon);
                    }
                }
            }
        }
        if let Some(s) = open {
            self.push_stack(pane, s, x, y + ch, w);
        }
    }
    /// The open folder among tiles: a frame with its name and its programs. Where it ends.
    fn push_stack(&mut self, pane: usize, (a, items): (At, Vec<Pin>), x: f32, y: f32, w: f32) -> f32 {
        let at0 = self.menu.cells.len();
        let label = self.cfg.at(a).map(|p| self.pin_label(p)).unwrap_or_default();
        let n = items.len();
        self.menu.cells.push(Cell { r: rc(x + 1.0, y, w - 2.0, 34.0), pane, kind: Kind::Frame, ..Default::default() });
        let lw = self.gfx.width(tr("Alle starten", "Start all"), f(12.0)) + 20.0;
        if (2..=MANY).contains(&n) {
            self.menu.cells.push(Cell { r: rc(x + w - 12.0 - lw, y + 5.0, lw, 24.0), pane, kind: Kind::Link, what: What::StartAll(a), label: tr("Alle starten", "Start all").into(), ..Default::default() });
        }
        self.menu.cells.push(Cell { r: rc(x + 6.0, y + 4.0, w - 20.0 - lw, 26.0), pane, kind: Kind::Head, what: What::Stack(a), label, ..Default::default() });
        let v = items.into_iter().enumerate().map(|(j, p)| (What::App(p.target.clone(), Some(At { j: Some(j), ..a })), p)).collect();
        // the same columns as around it
        self.push_in(pane, v, true, x, w);
        let end = self.menu.cells[at0..].iter().map(|c| c.r.bottom()).fold(y, f32::max) + 4.0;
        self.menu.cells[at0].r.h = end - y;
        end + 6.0
    }

    fn most_used(&self, n: usize) -> Vec<String> {
        let now = util::unix_now();
        let mut v: Vec<(f32, &String)> = self.apps.iter().map(|a| (self.usage.weight(&a.target, now), &a.target)).filter(|x| x.0 > 0.2 && !self.cfg.is_pinned(x.1) && !self.cfg.is_hidden(x.1)).collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v.into_iter().take(n).map(|x| x.1.clone()).collect()
    }

    fn fill_all(&mut self) {
        if self.apps.is_empty() {
            let t = if self.ready { tr("Windows meldet gerade keine Programme", "Windows reports no programs right now") } else { tr("Programme werden gelesen …", "Reading programs …") };
            self.push_row(0, What::Nothing, t.into(), String::new(), 60.0).kind = Kind::Hint;
            return;
        }
        // folders stand among the programs under their own name
        enum E<'a> {
            App(&'a crate::apps::App),
            Folder(&'a str),
        }
        let apps = std::mem::take(&mut self.apps);
        let mut v: Vec<(String, E)> = Vec::new();
        let mut seen = HashSet::new();
        for a in apps.iter().filter(|a| !self.cfg.is_hidden(&a.target)) {
            if a.folder.is_empty() {
                v.push((a.key.clone(), E::App(a)));
            } else if seen.insert(a.folder.as_str()) {
                v.push((util::fold(&a.folder), E::Folder(&a.folder)));
            }
        }
        v.sort_by(|a, b| a.0.cmp(&b.0));
        let (row, now) = (self.row_h(), util::unix_now());
        let mut last = None;
        for (k, e) in &v {
            let c = k.chars().next().filter(|c| c.is_alphabetic()).map(|c| c.to_uppercase().next().unwrap_or(c)).unwrap_or('#');
            if last != Some(c) {
                last = Some(c);
                self.push_head(0, &c.to_string(), What::Nothing);
            }
            match e {
                E::App(a) => {
                    let new = self.cfg.mark_new && self.usage.is_new(&a.target, now);
                    self.push_row(0, What::App(a.target.clone(), None), a.name.clone(), String::new(), row).new = new;
                }
                E::Folder(f) => {
                    let inside: Vec<_> = apps.iter().filter(|a| a.folder == *f && !self.cfg.is_hidden(&a.target)).collect();
                    let new = self.cfg.mark_new && inside.iter().any(|a| self.usage.is_new(&a.target, now));
                    let open = self.menu.open.contains(*f);
                    self.push_row(0, What::Folder(f.to_string()), f.to_string(), String::new(), row).new = new && !open;
                    if open {
                        for a in inside {
                            let new = self.cfg.mark_new && self.usage.is_new(&a.target, now);
                            let c = self.push_row(0, What::App(a.target.clone(), None), a.name.clone(), String::new(), row);
                            c.new = new;
                            c.indent = true;
                        }
                    }
                }
            }
        }
        self.apps = apps;
        if last.is_none() {
            self.push_row(0, What::Nothing, tr("Alle Programme sind ausgeblendet. In den Einstellungen unter „Menü“ kommen sie zurück.", "All programs are hidden. The settings bring them back, under “Menu”.").into(), String::new(), 60.0).kind = Kind::Hint;
        }
    }

    fn fill_side(&mut self, kind: Kind) {
        let p = self.menu.panes[2].r;
        let across = self.side_across();
        let side = self.side_shown().to_vec();
        if side.is_empty() {
            return;
        }
        let total: f32 = side.iter().map(|s| self.side_len(s)).sum();
        // what a bar across cannot hold folds out behind "…"
        let (mut shown, mut used) = (side.len(), total);
        if across && total > p.w {
            while shown > 0 && used + 40.0 > p.w || shown > 0 && side[shown - 1].is_line() {
                shown -= 1;
                used -= self.side_len(&side[shown]);
            }
            used += 40.0;
        }
        let free = (if across { p.w } else { p.h } - used).max(0.0);
        let mut at = match self.cfg.side_place {
            // icons stand at the end next to the power button, a list begins at the top
            SidePlace::Auto if self.cfg.layout == Layout::Columns || self.cfg.layout == Layout::Compact => 0.0,
            SidePlace::Auto | SidePlace::End => free,
            SidePlace::Middle => free / 2.0,
            SidePlace::Start => 0.0,
        };
        for (i, s) in side.iter().enumerate().take(shown) {
            let l = self.side_len(s);
            let r = if across { rc(p.x + at, p.y, l, p.h) } else { rc(p.x, p.y + at, p.w, l) };
            at += l;
            let line = s.is_line();
            let label = if line { String::new() } else if s.name.is_empty() { self.app_name(&s.target) } else { s.name.clone() };
            self.menu.cells.push(Cell { r, pane: 2, kind: if line { Kind::Line } else { kind }, what: if line { What::Nothing } else { What::Side(i) }, label, ..Default::default() });
        }
        if shown < side.len() && p.w >= 40.0 {
            self.menu.cells.push(Cell { r: rc(p.x + at, p.y, 40.0, p.h), pane: 2, kind, what: What::Rest(shown), label: tr("Mehr", "More").into(), ..Default::default() });
        }
    }

    // ------------------------------------------------------------ search

    /// Open windows for a text: by the name of their program, and by their title only.
    fn windows_for(&self, q: &str) -> (Vec<crate::opened::Window>, Vec<crate::opened::Window>) {
        if q.chars().count() < 2 || !self.cfg.find_windows {
            return Default::default();
        }
        // only from the start of a word: a title holds many
        let good = |k: &str| search::score(q, k).is_some_and(|s| s >= 340);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for w in &self.windows {
            // a title that only ends like a program is none ("… - Paint It, Black")
            let its = || !w.name.is_empty() && w.tail.contains(&w.name) || self.apps.iter().any(|a| a.key == w.tail);
            if good(&w.name) || good(&w.tail) && its() {
                a.push(w.clone());
            } else if good(&w.key) {
                b.push(w.clone());
            }
        }
        a.truncate(4);
        b.truncate(3);
        (a, b)
    }
    /// Nothing found that could be started or worked out.
    pub fn no_program(&self) -> bool {
        let q = util::fold(self.menu.q.text().trim());
        // one that is hidden from the search as well is there all the same
        if !self.cfg.find_hidden && self.apps.iter().any(|a| self.cfg.is_hidden(&a.target) && search::score(&q, &a.key).is_some_and(|s| s >= 200)) {
            return false;
        }
        // one found only by a guess at a typing mistake may well be another one
        let sure = |c: &Cell| search::score(&q, &util::fold(&c.label)).is_none_or(|s| s >= 200);
        !self.menu.cells.iter().any(|c| matches!(c.what, What::Hit(Hit::App(_))) && sure(c) || matches!(c.what, What::Hit(Hit::Sum(_) | Hit::Command(..) | Hit::Site(_) | Hit::Later(..) | Hit::Scene(_))) || matches!(&c.what, What::Hit(Hit::Fill(s)) if s.starts_with('!')))
    }
    fn push_windows(&mut self, v: Vec<crate::opened::Window>, row: f32) {
        if !v.is_empty() {
            self.push_head(0, tr("Geöffnet", "Open now"), What::Nothing);
        }
        for w in v {
            self.push_row(0, What::Hit(Hit::Window(w.h, w.pid, w.icon)), w.title, String::new(), row);
        }
    }
    fn fill_results(&mut self) {
        let text = self.menu.q.text();
        let q = util::fold(text.trim());
        let row = self.row_h();
        let now = util::unix_now();
        if text.trim_start().starts_with('!') {
            if let Some((n, u)) = search::bang(&text, &self.cfg.bangs) {
                self.push_row(0, What::Hit(Hit::Site(u)), format!("{} {n}", if text.trim().contains(' ') { tr("Suchen bei", "Search on") } else { tr("Öffnen:", "Open:") }), String::new(), row);
                return;
            }
            let k = text.trim().trim_start_matches('!').to_lowercase();
            // own ones first; they win over a built-in one of the same name
            let own = self.cfg.bangs.iter().filter(|b| b.key.starts_with(&k) && !b.key.is_empty() && !b.url.trim().is_empty()).map(|b| (b.key.clone(), search::site_name(&b.url)));
            let rest = search::BANGS.iter().filter(|b| b.0.starts_with(&k) && !self.cfg.bangs.iter().any(|o| o.key == b.0 && !o.url.trim().is_empty())).map(|b| (b.0.to_string(), b.1.to_string()));
            let v: Vec<_> = own.chain(rest).collect();
            if !v.is_empty() {
                self.push_head(0, tr("Kürzel für Webseiten", "Shortcuts to web sites"), What::Nothing);
                for (k, n) in v {
                    self.push_row(0, What::Hit(Hit::Fill(format!("!{k} "))), format!("!{k}  {n}"), String::new(), row);
                }
                return;
            }
        }
        let later = crate::later::parse(&text).filter(|(p, _)| crate::later::choices(&self.cfg).contains(p));
        if let Some((p, Said::Time(w))) = later {
            let more = match w {
                crate::later::When::In(_) => tr("Eingabe stellt es ein, im Menü lässt es sich abbrechen", "Enter sets it, the menu takes it back").to_string(),
                crate::later::When::At(_) => format!("in {}", crate::later::span(crate::later::Later::new(p, w, crate::later::clock()).left(crate::later::clock()))),
            };
            self.push_row(0, What::Hit(Hit::Later(p, w)), format!("{} {}", power_name(p), crate::later::when_text(w)), more, row.max(42.0));
            return;
        }
        if let Some((p, Said::Part)) = later {
            self.push_later(p, Some(&text), row);
        }
        if let Some((words, f)) = search::filter(&text, now, search::midnight(now)).filter(|_| self.cfg.find_files) {
            self.push_files(&util::fold(&words), Some(&f), 60);
            if self.menu.cells.iter().all(|c| c.kind == Kind::Head || c.pane != 0) && self.finder.files.lock().unwrap().complete {
                self.push_row(0, What::Nothing, tr("Nichts gefunden", "Nothing found").into(), String::new(), 60.0).kind = Kind::Hint;
            }
            return;
        }
        // a group by its name, where its programs have places
        let mut scenes: Vec<(i32, usize)> = (0..self.cfg.pins.len())
            .filter(|g| self.can_start_scene(*g))
            .filter_map(|g| search::score(&q, &util::fold(&self.cfg.pins[g].name)).filter(|s| *s >= 340).map(|s| (s, g)))
            .collect();
        let mut apps: Vec<(i32, String, String, String)> = self
            .apps
            .iter()
            .filter(|a| self.cfg.find_hidden || !self.cfg.is_hidden(&a.target))
            .filter_map(|a| Some((search::score(&q, &a.key)? + (self.usage.weight(&a.target, now) * 30.0).min(150.0) as i32, a.target.clone(), a.name.clone(), a.folder.clone())))
            .collect();
        // pins may lead to programs outside the Start menu, or carry an own name
        let listed = apps.len();
        for p in self.cfg.all_pins().filter(|p| self.cfg.find_hidden || !self.cfg.is_hidden(&p.target)) {
            let n = self.pin_label(p);
            let k = util::fold(&n);
            // a shortcut of the same name is the same program; two folders of one name are two
            let f = std::path::Path::new(&p.target);
            let program = f.extension().is_none_or(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("exe")) && !(f.is_absolute() && f.extension().is_none());
            if !apps.iter().enumerate().any(|(i, a)| a.1.eq_ignore_ascii_case(&p.target) || (i < listed && program) && util::fold(&a.2) == k) {
                if let Some(s) = search::score(&q, &k) {
                    let d = f.parent().and_then(|d| d.file_name()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                    apps.push((s, p.target.clone(), n, d));
                }
            }
        }
        apps.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        // guesses only when nothing fits properly
        if apps.first().is_some_and(|a| a.0 > 160) {
            apps.retain(|a| a.0 > 100);
        }
        let mut seen = HashSet::new();
        // the same name in two folders are two programs
        apps.retain(|a| seen.insert((util::fold(&a.2), util::fold(&a.3))));
        let twice = |n: &str| seen.iter().filter(|s| s.0 == util::fold(n)).count() > 1;
        // only in front when it is meant rather than a program: it starts all of them
        let best = apps.first().map_or(0, |a| a.0);
        scenes.sort_by_key(|s| -s.0);
        let (first, behind): (Vec<_>, Vec<_>) = scenes.into_iter().partition(|s| s.0 > best);
        self.push_scenes(first, row);

        if let Some(v) = search::calc(&text) {
            let s = search::show_number(v);
            self.push_row(0, What::Hit(Hit::Sum(s.clone())), format!("= {s}"), tr("Eingabe kopiert das Ergebnis", "Enter copies the result").into(), row.max(42.0));
        }
        if let Some(c) = search::convert(&text) {
            let how = if c.bytes { tr("wie Windows mit 1024", "by 1024, as Windows does") } else { tr("Eingabe kopiert das Ergebnis", "Enter copies the result") };
            self.push_row(0, What::Hit(Hit::Sum(c.value.clone())), format!("= {} {}", c.value, c.unit), format!("{} · {how}", c.from), row.max(42.0));
        }
        let mut cmd = search::command(&text);
        let sure = apps.first().is_some_and(|a| a.0 >= 600);
        // the program itself is meant: first of all; only words of a title: after the programs
        let (mut mine, other) = self.windows_for(&q);
        if cmd.as_ref().is_some_and(|c| c.1.is_empty()) {
            self.push_windows(std::mem::take(&mut mine), row);
        }
        if let (Some((file, args)), false) = (&cmd, sure) {
            self.push_row(0, What::Hit(Hit::Command(file.clone(), args.clone())), text.trim().to_string(), tr("Ausführen", "Run").into(), row.max(42.0));
        }
        self.push_windows(mine, row);
        // (what comes first does not change what counts as found)
        let nothing = self.no_program() && behind.is_empty() && !apps.iter().take(self.cfg.find_count as usize).any(|a| search::score(&q, &util::fold(&a.2)).is_none_or(|s| s >= 200));
        let mut other = Some(other);
        let mut behind = Some(behind);
        for part in self.cfg.find_order.clone() {
            match part {
                Part::Apps => {
                if !apps.is_empty() {
                    self.push_head(0, tr("Programme", "Programs"), What::Nothing);
                    for (_, t, n, d) in std::mem::take(&mut apps).into_iter().take(self.cfg.find_count as usize) {
                        let sub = if twice(&n) { d } else { String::new() };
                        self.push_row(0, What::Hit(Hit::App(t)), n, sub, row);
                    }
                }
                self.push_scenes(behind.take().unwrap_or_default(), row);
                self.push_windows(other.take().unwrap_or_default(), row);
                }
                Part::Settings => {
                if self.cfg.find_settings {
                    let mut v: Vec<(i32, Hit, String)> = Vec::new();
                    let long = q.chars().count();
                    for ((uri, de, en, _), [kde, ken, all]) in search::SETTINGS.iter().zip(search::setting_keys()).filter(|_| long >= 2) {
                        // the other words count, but less than the name
                        let s = search::score(&q, tr(kde, ken)).or_else(|| if long < 3 { None } else { search::score(&q, all).filter(|s| *s > 150).map(|s| s / 2) });
                        if let Some(s) = s {
                            v.push((s, Hit::Setting(uri), tr(de, en).to_string()));
                        }
                    }
                    if long >= 3 {
                        v.extend(self.tasks.iter().enumerate().filter_map(|(i, t)| search::score(&q, &t.key).filter(|s| *s > 150).map(|s| (s - 30, Hit::Task(i), t.name.clone()))));
                    }
                    v.sort_by(|a, b| b.0.cmp(&a.0));
                    if !v.is_empty() {
                        self.push_head(0, tr("Einstellungen", "Settings"), What::Nothing);
                        for (_, h, n) in v.into_iter().take(5) {
                            self.push_row(0, What::Hit(h), n, String::new(), row);
                        }
                    }
                }
                }
                Part::Install => {
                if self.cfg.find_install && nothing {
                    let v = self.store.found(&text);
                    if !v.is_empty() {
                        self.push_head(0, tr("Installieren", "Install"), What::Nothing);
                    }
                    for p in v {
                        let sub = format!("{} · {}", p.id, tr("fragt nach", "asks first"));
                        self.push_row(0, What::Hit(Hit::Install(p.name.clone(), p.id)), p.name, sub, row.max(42.0));
                    }
                }
                }
                Part::Files => {
                if self.cfg.find_files && q.chars().count() >= 2 {
                    self.push_files(&q, None, 12);
                }
                }
                Part::Web => {
                if let (Some((file, args)), true) = (cmd.take(), sure) {
                    self.push_row(0, What::Hit(Hit::Command(file, args)), text.trim().to_string(), tr("Ausführen", "Run").into(), row.max(42.0));
                }
                if self.cfg.find_web {
                    let l = format!("{} {}", tr("Im Web suchen mit", "Search the web with"), search::engine_name(self.cfg.engine));
                    self.push_row(0, What::Hit(Hit::Web), l, String::new(), row);
                }
                }
            }
        }
        if let Some((p, Said::Word)) = later {
            self.push_later(p, None, row);
        }
        if self.menu.cells.iter().all(|c| c.pane != 0) {
            self.push_row(0, What::Nothing, tr("Nichts gefunden", "Nothing found").into(), String::new(), 60.0).kind = Kind::Hint;
        }
    }

    /// Is there room in the side bar for one that is not in it yet?
    fn side_takes(&self, t: &str) -> bool {
        self.cfg.side_bar && self.bar().len() < MAX_SIDE && !self.bar().iter().any(|s| s.target.eq_ignore_ascii_case(t))
    }

    fn push_scenes(&mut self, v: Vec<(i32, usize)>, row: f32) {
        for (_, g) in v {
            let name = self.cfg.pins[g].name.clone();
            self.push_row(0, What::Hit(Hit::Scene(g)), name, tr("Arbeitsumgebung starten", "Start workspace").into(), row.max(42.0));
        }
    }
    /// How a later time is written; chosen, it begins one. What was begun is kept.
    fn push_later(&mut self, p: PowerDo, begun: Option<&str>, row: f32) {
        let (l, at) = (power_name(p).to_lowercase(), tr("um", "at"));
        self.push_row(0, What::Hit(Hit::Fill(begun.map_or_else(|| format!("{l} {at} "), str::to_string))), format!("{} {at} 23:00, in 45 min …", power_name(p)), tr("Mit Zeitangabe", "At a later time").into(), row.max(42.0));
    }
    fn push_files(&mut self, q: &str, f: Option<&search::Filter>, max: usize) {
        let v = self.finder.best(q, f, max);
        let (complete, full, lost) = { let g = self.finder.files.lock().unwrap(); (g.complete, g.complete && g.full, g.lost.join(", ")) };
        let row = self.row_h().max(42.0);
        if complete && !lost.is_empty() {
            self.push_head(0, &format!("{} {lost}", tr("Dateien · nicht erreichbar:", "Files · not within reach:")), What::Nothing);
        } else if !v.is_empty() || !complete || full {
            self.push_head(0, if full { tr("Dateien · nur die ersten 150.000", "Files · only the first 150,000") } else if complete { tr("Dateien", "Files") } else { tr("Dateien · suche noch …", "Files · still searching …") }, What::Nothing);
        }
        for (p, dir) in v {
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let sub = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            self.push_row(0, What::Hit(Hit::File(p.to_string_lossy().into_owned(), dir)), n, sub, row);
        }
    }

    /// The text changed: new hits, the first one chosen.
    pub fn typed(&mut self) {
        if self.searching() {
            if self.cfg.find_files && self.menu.q.text().trim().chars().count() >= 2 && !self.demo && !self.finder.active {
                let folders = self.cfg.folders.iter().filter_map(|f| known::folder_of(f)).collect();
                self.finder.start(folders, self.main, crate::app::WM_FILES);
            }
            self.want_tasks();
            self.windows = if self.cfg.find_windows && !self.demo { crate::opened::list() } else { Vec::new() };
        }
        self.menu.panes[0].at = 0.0;
        self.build();
        if self.cfg.find_install && !self.demo {
            let t = self.menu.q.text();
            // (with conditions it is files that are wanted)
            let files = self.cfg.find_files && search::filter(&t, util::unix_now(), 0).is_some();
            let on = self.searching() && t.trim().chars().count() >= 3 && !files && self.no_program();
            self.store.ask(if on { &t } else { "" }, self.main.0 as isize, crate::app::WM_FILES);
        }
        self.menu.active = if self.searching() { self.menu.cells.iter().position(|c| c.pane == 0 && selectable(c)).map(Spot::Cell) } else { None };
        self.menu.by_key = true;
        self.repaint_menu();
    }

    /// Files came in: the list grows, the choice stays where it was. Only the web search, chosen for
    /// want of anything else, gives way to a real hit.
    pub fn more_files(&mut self) {
        if !self.menu.shown || !self.searching() {
            return;
        }
        let first = |a: &App| a.menu.cells.iter().position(|c| c.pane == 0 && selectable(c)).map(Spot::Cell);
        let old = self.active_cell().map(|c| c.what.clone());
        let was = old.clone();
        let stopgap = old == Some(What::Hit(Hit::Web)) && self.menu.active == first(self);
        let seen = self.menu.active.map(|s| self.spot_rect(s)).filter(|r| r.bottom() > self.menu.panes[0].r.y && r.y < self.menu.panes[0].r.bottom());
        self.build();
        if stopgap {
            self.menu.active = first(self);
        } else if let Some(w) = old {
            self.menu.active = self.menu.cells.iter().position(|c| c.what == w).map(Spot::Cell).or_else(|| first(self));
        } else if self.menu.active.is_none() {
            self.menu.active = first(self);
        }
        // hits that came in above it do not push it away; what was scrolled stays so
        match (seen, self.menu.active) {
            (Some(r), Some(s)) if !stopgap && self.active_cell().map(|c| &c.what) == was.as_ref() => {
                let by = self.spot_rect(s).y - r.y;
                let p = &mut self.menu.panes[0];
                if p.at == 0.0 && by != 0.0 {
                    // still at the top: no further down than needed, so what is new is seen as well
                    self.show_active();
                } else {
                    p.at = (p.at + by).clamp(0.0, p.max());
                }
            }
            (Some(_), _) => self.show_active(),
            _ => {}
        }
        self.repaint_menu();
    }

    pub fn active_cell(&self) -> Option<&Cell> {
        match self.menu.active {
            Some(Spot::Cell(i)) => self.menu.cells.get(i),
            _ => None,
        }
    }

    // ------------------------------------------------------------ geometry

    pub fn spot_rect(&self, s: Spot) -> Rect {
        let m = &self.menu;
        match s {
            Spot::Cell(i) => m.cells.get(i).map_or(rc(0.0, 0.0, 0.0, 0.0), |c| rc(c.r.x, c.r.y - m.panes[c.pane].at, c.r.w, c.r.h)),
            Spot::Power => m.power,
            Spot::More => m.more,
            Spot::All => m.all,
            Spot::User => m.user,
            Spot::Update => m.update,
        }
    }
    fn hit(&self, x: f32, y: f32) -> Option<Spot> {
        let m = &self.menu;
        for (s, r) in [(Spot::Power, m.power), (Spot::More, m.more), (Spot::All, m.all), (Spot::User, m.user), (Spot::Update, m.update)] {
            if r.has(x, y) {
                return Some(s);
            }
        }
        (0..m.cells.len()).find(|i| m.panes[m.cells[*i].pane].r.has(x, y) && clickable(&m.cells[*i]) && self.spot_rect(Spot::Cell(*i)).has(x, y)).map(Spot::Cell)
    }

    fn show_active(&mut self) {
        if let Some(Spot::Cell(i)) = self.menu.active {
            let Some(c) = self.menu.cells.get(i) else { return };
            let (r, k) = (c.r, c.pane);
            // the headline above comes along
            let up = if i > 0 && self.menu.cells[i - 1].kind == Kind::Head && self.menu.cells[i - 1].pane == k { self.menu.cells[i - 1].r.h } else { 0.0 };
            let p = &mut self.menu.panes[k];
            if r.y - up - p.at < p.r.y {
                p.at = r.y - up - p.r.y;
            } else if r.bottom() - p.at > p.r.bottom() {
                p.at = r.bottom() - p.r.bottom();
            }
            p.at = p.at.clamp(0.0, p.max());
        }
    }

    /// Arrow keys: the nearest entry in that direction, whatever the layout.
    fn go(&mut self, dx: f32, dy: f32) {
        let mut all: Vec<Spot> = (0..self.menu.cells.len()).filter(|i| selectable(&self.menu.cells[*i])).map(Spot::Cell).collect();
        for (s, r) in [(Spot::All, self.menu.all), (Spot::User, self.menu.user), (Spot::Update, self.menu.update), (Spot::Power, self.menu.power), (Spot::More, self.menu.more)] {
            if r.w > 0.0 {
                all.push(s);
            }
        }
        // in full height, as if nothing were scrolled away
        let full = |s: Spot| match s {
            Spot::Cell(i) => self.menu.cells[i].r,
            s => self.spot_rect(s),
        };
        // (a group just folded out can no longer be chosen, but it is where one stands)
        let Some(from) = self.menu.active.filter(|a| all.contains(a) || self.active_cell().is_some_and(clickable)) else {
            self.menu.active = if dy < 0.0 { all.iter().rev().find(|s| matches!(s, Spot::Cell(i) if self.menu.cells[*i].pane == 0)).copied() } else { all.first().copied() };
            self.show_active();
            return;
        };
        let pane = |s: Spot| if let Spot::Cell(i) = s { self.menu.cells[i].pane } else { 9 };
        let a = full(from);
        let (ax, ay) = (a.x + a.w / 2.0, self.spot_rect(from).y + a.h / 2.0);
        let mut best: Option<(f32, Spot)> = None;
        for s in all.iter().copied().filter(|s| *s != from) {
            // inside one list by its own order, to another one by what is on the screen
            let same = pane(s) == pane(from) && pane(s) != 9;
            let (r, cy) = if same { (full(s), a.y + a.h / 2.0) } else { (self.spot_rect(s), ay) };
            let (x, y) = (r.x + r.w / 2.0 - ax, r.y + r.h / 2.0 - cy);
            let (along, off) = if dx != 0.0 { (x * dx, y.abs()) } else { (y * dy, (r.x - ax).max(ax - r.right()).max(0.0) * 4.0 + x.abs() * 0.2) };
            if along < 4.0 || (dy != 0.0 && !same && off > 200.0) {
                continue;
            }
            let d = along + off * if dx != 0.0 { 3.0 } else { 1.0 } + if same { 0.0 } else { 60.0 };
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, s));
            }
        }
        if let Some((_, s)) = best {
            self.menu.active = Some(s);
            self.show_active();
        }
    }

    // ------------------------------------------------------------ doing

    pub fn repaint_menu(&self) {
        crate::say::fresh(crate::say::Win::Menu);
        if self.menu.shown {
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.menu.h), None, false);
            }
        }
    }

    /// It was started from here: for "most used".
    pub fn count(&mut self, target: &str) {
        self.usage.hit(target, util::unix_now());
        self.fx.push(Fx::SaveUsage);
    }
    fn start(&mut self, target: &str, g: Go) {
        if !matches!(g, Go::Properties(_) | Go::Show(_)) {
            self.count(target);
        }
        self.fx.push(Fx::Hide);
        self.fx.push(Fx::Go(g));
    }
    pub fn launch(&mut self, target: &str, admin: bool) {
        self.start(target, if admin { Go::Admin(target.into()) } else { Go::Open(target.into()) });
    }

    pub fn act_cell(&mut self, i: usize, admin: bool) {
        let Some(c) = self.menu.cells.get(i) else { return };
        let r = self.spot_rect(Spot::Cell(i));
        match c.what.clone() {
            What::App(t, _) | What::Hit(Hit::App(t)) => self.launch(&t, admin),
            What::Folder(f) => {
                if !self.menu.open.remove(&f) {
                    self.menu.open.insert(f);
                }
                self.build();
            }
            What::Rest(n) => {
                let v = self.rest_items(n);
                self.open_popup(v, r, "");
            }
            What::Side(n) => {
                let Some(s) = self.bar().get(n).cloned() else { return };
                match known::folder_of(&s.target).filter(|_| s.menu) {
                    Some(d) => self.folder_popup(d, r),
                    None => self.launch(&s.target, admin || as_admin(&s)),
                }
            }
            What::Hit(h) => {
                let g = match h {
                    Hit::Setting(u) => Go::Run(format!("ms-settings:{u}"), String::new()),
                    Hit::Task(i) => match self.tasks.get(i) {
                        Some(t) => Go::Task(t.id.clone()),
                        None => return,
                    },
                    Hit::File(p, false) if admin && runs(&p) => Go::Admin(p),
                    Hit::File(p, _) => Go::Open(p),
                    Hit::Sum(s) => Go::Copy(s),
                    Hit::Window(h, pid, _) => Go::Front(h, pid),
                    Hit::Command(f, a) if a.is_empty() && admin => Go::Admin(f),
                    Hit::Command(f, a) if admin => Go::RunAdmin(f, a),
                    Hit::Command(f, a) => Go::Run(f, a),
                    Hit::Web => Go::Run(search::web(self.cfg.engine, &self.menu.q.text()), String::new()),
                    Hit::Site(u) => Go::Run(u, String::new()),
                    Hit::Fill(s) => {
                        // not marked: what is typed next belongs behind it
                        self.menu.q.clear();
                        self.menu.q.insert(&s);
                        return self.typed();
                    }
                    Hit::Later(p, w) => {
                        self.menu.q.clear();
                        self.typed();
                        return self.do_act(Act::LaterSet(p, w));
                    }
                    Hit::Scene(g) => return self.do_act(Act::SceneStart(g)),
                    Hit::App(_) => return,
                    Hit::Install(n, id) => {
                        let v = vec![
                            Item::new('\u{E896}', tr("Installieren", "Install"), Act::Go(Go::Run(crate::winget::path(), crate::winget::install(&id)))),
                            Item::new('\u{E711}', tr("Abbrechen", "Cancel"), Act::Cancel),
                        ];
                        return self.open_popup(v, r, &format!("{n} · {id}"));
                    }
                };
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Go(g));
            }
            What::Group(g) => {
                if let Some(g) = self.cfg.pins.get_mut(g) {
                    g.closed = !g.closed;
                    self.menu.stack = None;
                    self.quiet_change();
                }
            }
            What::Stack(a) => {
                self.menu.stack = if self.menu.stack == Some(a) { None } else { Some(a) };
                let what = What::Stack(a);
                self.build();
                self.menu.active = self.menu.cells.iter().position(|c| c.what == what && selectable(c)).map(Spot::Cell);
            }
            What::StartAll(a) => self.do_act(Act::LaunchStack(a)),
            What::Page(p) => self.do_act(Act::Page(p)),
            What::NewPage => self.do_act(Act::PageNew),
            What::Month(d) => self.turn_month(d),
            What::Music(k) => {
                if !self.demo {
                    self.player.press(k, self.main.0 as isize, crate::app::WM_STATS);
                }
            }
            What::Place(p) => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Go(Go::Open(p)));
            }
            What::Widget(Widget::System) => self.start("known:taskmgr", Go::Open("known:taskmgr".into())),
            What::Widget(Widget::Battery) => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Go(Go::Run("ms-settings:powersleep".into(), String::new())));
            }
            What::Widget(w @ (Widget::Note | Widget::Countdown)) => {
                let s = Field::with(if w == Widget::Note { &self.cfg.note } else { &self.cfg.countdown });
                self.menu.rename = Some((What::Widget(w), s));
            }
            What::Widget(_) | What::Nothing => {}
        }
    }
    /// A click on the preview of a file opens it.
    pub fn peek_open(&mut self) {
        // only what the preview shows
        let same = self.peek.data.as_ref().is_some_and(|d| d.path == self.peek_target());
        if let Some(Spot::Cell(i)) = self.menu.active.filter(|_| same) {
            self.act_cell(i, false);
        }
    }
    fn turn_month(&mut self, d: i32) {
        self.menu.month = (self.menu.month + d).clamp(-1200, 1200);
        self.repaint_menu();
    }
    /// The next page, or the one before.
    fn step_page(&mut self, back: bool) {
        let mut v = vec![0];
        v.extend(self.cfg.pages.iter().map(|p| p.id));
        let (n, i) = (v.len(), v.iter().position(|p| *p == self.page()).unwrap_or(0));
        if n > 1 && !self.searching() && self.menu.view == View::Home {
            self.do_act(Act::Page(v[(i + if back { n - 1 } else { 1 }) % n]));
        }
    }

    /// Alt and a digit: the pin at that place, 0 is the tenth.
    pub fn launch_nth(&mut self, digit: u32) {
        let n = if digit == 0 { 9 } else { digit as usize - 1 };
        if self.menu.rename.is_none() {
            // as seen: a folder is one place, groups folded up have none
            let hit = self.groups_shown().into_iter().filter(|g| !self.cfg.pins[*g].closed).flat_map(|g| (0..self.cfg.pins[g].items.len()).map(move |i| at(g, i))).nth(n);
            match hit.and_then(|a| Some((a, self.cfg.at(a)?.clone()))) {
                Some((a, p)) if p.is_folder() => {
                    // the pins are not to be seen just now: back to them
                    let away = self.searching() || self.menu.view == View::All && self.cfg.layout != Layout::Tiles;
                    if away {
                        self.menu.q.clear();
                        self.menu.view = View::Home;
                        self.menu.active = None;
                    }
                    self.menu.stack = if self.menu.stack == Some(a) && !away { None } else { Some(a) };
                    self.build();
                    self.repaint_menu();
                }
                Some((_, p)) => self.launch(&p.target, false),
                None => {}
            }
        }
    }
    /// For a screen reader: chooses a spot, or does what a click does.
    pub fn choose(&mut self, s: Spot, act: bool) {
        if matches!(s, Spot::Cell(i) if i >= self.menu.cells.len()) {
            return;
        }
        self.menu.active = Some(s);
        self.menu.by_key = true;
        self.show_active();
        if act {
            self.act_spot(s, false);
        }
        self.repaint_menu();
    }
    /// The words for a button without any.
    pub fn spot_name(&self, s: Spot) -> String {
        match s {
            Spot::Cell(i) => self.menu.cells.get(i).map(|c| c.label.clone()).unwrap_or_default(),
            Spot::Power => (if self.cfg.power == PowerDo::Menu { tr("Ein/Aus", "Power") } else { power_name(self.cfg.power) }).into(),
            Spot::More => tr("Ein/Aus: weitere", "Power: more").into(),
            Spot::All => (if self.menu.view == View::All { tr("Zurück", "Back") } else { tr("Alle Programme", "All programs") }).into(),
            Spot::User => format!("{} {}", tr("Konto", "Account"), self.user.name).trim().into(),
            Spot::Update if !self.menu.later.is_empty() => self.menu.later.clone(),
            Spot::Update => format!("Gimbo Start · {}", self.update_label()),
        }
    }
    /// What a cell says when it is read out: its name, and what else stands there.
    pub fn spoken(&self, c: &Cell) -> (String, String) {
        let n = |s: &str| (s.to_string(), String::new());
        match &c.what {
            What::Month(d) => n(if *d < 0 { tr("Voriger Monat", "Previous month") } else { tr("Nächster Monat", "Next month") }),
            What::NewPage => n(tr("Neue Seite", "New page")),
            What::Music(Key::Back) => n(tr("Voriger Titel", "Previous track")),
            What::Music(Key::Next) => n(tr("Nächster Titel", "Next track")),
            What::Music(Key::Toggle) => n(if self.song().is_some_and(|s| s.playing) { tr("Pause", "Pause") } else { tr("Wiedergabe", "Play") }),
            What::Place(d) => (format!("{} {}", tr("Laufwerk", "Drive"), d.trim_end_matches('\\')), self.drive_text(d)),
            What::Widget(w) => self.widget_text(*w),
            What::App(..) if c.new => (c.label.clone(), format!("{} {}", tr("neu", "new"), c.sub).trim().into()),
            What::Side(i) if self.bar().get(*i).is_some_and(as_admin) => (c.label.clone(), format!("{} {}", tr("Administrator", "administrator"), c.sub).trim().into()),
            _ => (c.label.clone(), c.sub.clone()),
        }
    }
    fn act_spot(&mut self, s: Spot, admin: bool) {
        match s {
            Spot::Cell(i) => self.act_cell(i, admin),
            Spot::Power if self.cfg.power != PowerDo::Menu => self.do_act(Act::Power(self.cfg.power, false)),
            Spot::Power | Spot::More => self.power_popup(s),
            Spot::All => self.toggle_all(),
            Spot::User => self.user_popup(),
            Spot::Update if self.usage.later.is_some() => {
                let (v, r) = (self.later_ask(), self.spot_rect(s));
                self.open_popup(v, r, &self.later_label());
            }
            Spot::Update => {
                self.fx.push(Fx::Hide);
                self.fx.push(Fx::Settings(crate::settings::UPDATES));
                // known from before the start only: asked again, so that the page can offer it
                let ask = self.update.try_lock().is_ok_and(|s| matches!(s.status, Status::Idle | Status::Failed(_)));
                if ask && !self.demo {
                    update::check(&self.update, self.main, crate::app::WM_UPDATE, false);
                }
            }
        }
    }
    /// The new version the menu points to.
    pub fn new_version(&self) -> Option<update::Ver> {
        if !self.cfg.update_hint {
            return None;
        }
        // (pictures and tests know nothing of what was found on this PC)
        let found = if self.demo { "" } else { &self.usage.update_found };
        // never waited for: files may be deleted under this lock, and the menu has to open
        match self.update.try_lock() {
            Ok(s) => update::hint(&s.status, found, self.cfg.updates),
            Err(_) => update::hint(&Status::Idle, found, self.cfg.updates),
        }
    }
    /// What stands on that button: a later end comes before a new version.
    fn badge_label(&self) -> String {
        if self.menu.later.is_empty() { self.update_label() } else { self.later_short() }
    }
    fn update_label(&self) -> String {
        self.new_version().map(|v| format!("{} {}", tr("Update auf", "Update to"), update::ver_text(v))).unwrap_or_default()
    }
    pub fn toggle_all(&mut self) {
        self.menu.view = if self.menu.view == View::All { View::Home } else { View::All };
        self.menu.q.clear();
        self.menu.panes[0].at = 0.0;
        self.menu.active = None;
        self.build();
        self.repaint_menu();
    }

    fn power_popup(&mut self, s: Spot) {
        let r = self.spot_rect(s);
        let v = self.power_list();
        self.open_popup(v, r, "");
    }
    /// Asks once more before anything that closes the programs.
    pub fn power_sure(&mut self, p: PowerDo, updates: bool, yes: Act) {
        let name = match (p, updates) {
            (PowerDo::Restart, true) => tr("Aktualisieren und neu starten", "Update and restart"),
            (_, true) => tr("Aktualisieren und herunterfahren", "Update and shut down"),
            _ => power_name(p),
        };
        let v = vec![Item::new(power_glyph(p), &format!("{}: {name}", tr("Ja", "Yes")), yes), Item::new('\u{E711}', tr("Abbrechen", "Cancel"), Act::Cancel)];
        let title = tr("Wirklich? Offene Programme werden beendet.", "Really? Open programs will be closed.");
        if self.popup.shown {
            self.next_choice(v, title);
        } else {
            let r = self.spot_rect(Spot::Power);
            self.open_popup(v, r, title);
        }
    }
    /// Asks before a shortcut goes into the recycle bin.
    pub fn delete_sure(&mut self, t: String) {
        // one of the same name would only take its place in the list
        let also = self.find_app(&t).map(|a| a.also.clone()).unwrap_or_default();
        let v: Vec<String> = std::iter::once(t).chain(also.into_iter().filter(|p| crate::apps::is_link(p))).collect();
        let no_bin = v.iter().any(|t| crate::launch::no_bin(t));
        let (title, v) = self.delete_choice(v, no_bin);
        self.next_choice(v, title);
    }
    pub fn delete_choice(&self, v: Vec<String>, no_bin: bool) -> (&'static str, Vec<Item>) {
        let kept = v.iter().any(|t| self.cfg.is_pinned(t) || self.cfg.all_sides().any(|s| s.target.eq_ignore_ascii_case(t)));
        let title = match (kept, v.len() > 1) {
            (false, false) => tr("Verknüpfung löschen? Das Programm bleibt.", "Delete the shortcut? The program stays."),
            (true, false) => tr("Samt Anheftung löschen? Das Programm bleibt.", "Delete it and its pin? The program stays."),
            (false, true) => tr("Alle Verknüpfungen löschen? Das Programm bleibt.", "Delete all its shortcuts? The program stays."),
            (true, true) => tr("Alle samt Anheftung löschen? Das Programm bleibt.", "Delete all and the pin? The program stays."),
        };
        let yes = if no_bin { tr("Ja, endgültig löschen (Papierkorb ist aus)", "Yes, delete for good (recycle bin is off)") } else { tr("Ja, in den Papierkorb", "Yes, to the recycle bin") };
        let v = vec![Item::new('\u{E74D}', yes, Act::Go(Go::Recycle(v.clone(), self.main.0 as isize))), Item::new('\u{E711}', tr("Abbrechen", "Cancel"), Act::Cancel)];
        (title, v)
    }
    /// The choices of the power button, from the menu of the right mouse button.
    pub fn power_choices(&mut self) {
        let v = self.power_list();
        self.next_choice(v, "");
    }
    fn user_popup(&mut self) {
        let r = self.menu.user;
        let v = vec![
            Item::new('\u{E77B}', tr("Kontoeinstellungen", "Account settings"), Act::Go(Go::Run("ms-settings:yourinfo".into(), String::new()))),
            Item::new('\u{E72E}', tr("Sperren", "Lock"), Act::Power(PowerDo::Lock, false)).line(),
            Item::new('\u{F3B1}', tr("Abmelden", "Sign out"), Act::Power(PowerDo::SignOut, false)),
        ];
        self.open_popup(v, r, "");
    }

    /// The menu of the right mouse button.
    pub fn context(&mut self, s: Option<Spot>, at: Rect) {
        (self.menu.drag, self.menu.down) = (None, None);
        let mut v: Vec<Item> = Vec::new();
        let mut title = String::new();
        match s {
            Some(Spot::Cell(i)) => {
                let c = self.menu.cells[i].clone();
                title = c.label.clone();
                match c.what {
                    What::App(t, pin) => self.app_items(&mut v, &t, pin),
                    What::Hit(Hit::App(t)) => self.app_items(&mut v, &t, None),
                    What::Hit(Hit::File(p, dir)) => {
                        v.push(Item::new('\u{E8E5}', tr("Öffnen", "Open"), Act::Go(Go::Open(p.clone()))));
                        v.push(Item::new('\u{E838}', tr("Im Ordner zeigen", "Show in folder"), Act::Go(Go::Show(p.clone()))));
                        v.push(Item::new('\u{E8C8}', tr("Pfad kopieren", "Copy path"), Act::Go(Go::Copy(p.clone()))));
                        v.push(self.pin_item(&p).line());
                        if dir && self.side_takes(&p) {
                            v.push(Item::new('\u{E8A9}', tr("In die Symbolleiste", "Add to side bar"), Act::SideAdd(p)));
                        }
                    }
                    What::Hit(Hit::Command(u, a)) if a.is_empty() && web_address(&u).is_some() => {
                        v.push(Item::new('\u{E774}', tr("Öffnen", "Open"), Act::Go(Go::Run(u.clone(), String::new()))));
                        v.push(self.pin_item(&u));
                    }
                    What::Side(n) => self.side_items(&mut v, n),
                    What::Group(g) => {
                        let n = self.cfg.pins.get(g).map_or(0, |g| g.items.iter().filter(|p| !p.is_folder()).count());
                        let scene = self.is_scene(g);
                        if self.can_start_scene(g) {
                            v.push(Item::new('\u{E768}', &format!("{} ({n})", tr("Arbeitsumgebung starten", "Start workspace")), Act::SceneStart(g)));
                        } else if (2..=MANY).contains(&n) {
                            v.push(Item::new('\u{E768}', &format!("{} ({n})", tr("Alle starten", "Start all")), Act::LaunchAll(g)));
                        }
                        if (1..=MANY).contains(&n) {
                            v.push(Item::new('\u{E7C4}', tr("Fensterplätze merken …", "Keep window places …"), Act::SceneKeep(g)));
                        }
                        if scene {
                            v.push(Item::new('\u{E72C}', tr("Fensterplätze vergessen", "Forget window places"), Act::SceneForget(g)));
                        }
                        v.push(Item::new('\u{E8AC}', tr("Umbenennen", "Rename"), Act::RenameGroup(g)).line());
                        if self.group_above(g).is_some() {
                            v.push(Item::new('\u{E70E}', tr("Nach oben", "Move up"), Act::GroupUp(g)));
                        }
                        for (i, p) in self.cfg.pages.iter().enumerate() {
                            let on = self.cfg.pins.get(g).is_some_and(|g| g.pages.contains(&p.id));
                            let mut it = Item::new('\u{E7C3}', &quoted(tr("Auf Seite", "On page"), &p.name), Act::GroupPage(g, p.id)).check(on);
                            it.sep = i == 0;
                            v.push(it);
                        }
                    }
                    What::Stack(a) => {
                        let n = self.cfg.at(a).map_or(0, |p| p.items.len());
                        if (2..=MANY).contains(&n) {
                            v.push(Item::new('\u{E768}', &format!("{} ({n})", tr("Alle starten", "Start all")), Act::LaunchStack(a)));
                        }
                        v.push(Item::new('\u{E8AC}', tr("Umbenennen", "Rename"), Act::Rename(a)));
                        self.page_items(&mut v, a);
                        v.push(Item::new('\u{E8F4}', tr("Ordner auflösen", "Take folder apart"), Act::Unstack(a)).line());
                    }
                    What::Page(id) if id != 0 => {
                        title = self.cfg.pages.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
                        let i = self.cfg.pages.iter().position(|p| p.id == id).unwrap_or(0);
                        v.push(Item::new('\u{E8AC}', tr("Umbenennen", "Rename"), Act::PageRename(id)));
                        if i > 0 {
                            v.push(Item::new('\u{E76B}', tr("Nach links", "Move left"), Act::PageMove(id, -1)));
                        }
                        if i + 1 < self.cfg.pages.len() {
                            v.push(Item::new('\u{E76C}', tr("Nach rechts", "Move right"), Act::PageMove(id, 1)));
                        }
                        for (k, (w, n)) in when_names().into_iter().enumerate() {
                            let mut it = Item::new(' ', n, Act::set(move |c| if let Some(p) = c.pages.iter_mut().find(|p| p.id == id) { p.when = w })).check(self.cfg.pages[i].when == w);
                            it.sep = k == 0;
                            v.push(it);
                        }
                        if self.cfg.side_bar {
                            let own = self.cfg.own_bar(id);
                            v.push(Item::new('\u{E8A9}', tr("Eigene Symbolleiste", "Side bar of its own"), Act::SideOwn(id, !own)).check(own).line());
                        }
                        v.push(Item::new('\u{E74D}', tr("Seite entfernen", "Remove page"), Act::PageRemove(id)).line());
                    }
                    _ => {}
                }
            }
            Some(Spot::Power | Spot::More) => return self.power_popup(Spot::Power),
            _ => {}
        }
        if v.is_empty() {
            title.clear();
            for (l, g, n) in crate::settings::layouts() {
                v.push(Item::new(g, n, Act::set(move |c| c.layout = l)).check(self.cfg.layout == l));
            }
            if (self.cfg.pages.is_empty() || !self.cfg.page_button && self.cfg.pages.len() < MAX_PAGES) && self.cfg.layout != Layout::Compact {
                v.push(Item::new('\u{E710}', tr("Seite hinzufügen", "Add a page"), Act::PageNew).line());
            }
            if !self.undo.is_empty() {
                v.push(Item::new('\u{E7A7}', tr("Letzte Änderung zurück", "Undo the last change"), Act::Undo).line());
            }
        }
        // what has no button of its own is still to be had, wherever the pointer or the keys are
        if !self.cfg.all_button && self.cfg.layout != Layout::Tiles {
            let all = self.menu.view == View::All;
            v.push(Item::new(if all { '\u{E72B}' } else { '\u{E71D}' }, if all { tr("Zurück zum Angehefteten", "Back to the pinned ones") } else { tr("Alle Programme", "All programs") }, Act::AllApps).line());
        }
        if !self.cfg.power_button {
            v.push(Item::new('\u{E7E8}', tr("Ein/Aus …", "Power …"), Act::PowerMenu).line());
        }
        if !self.cfg.designs.is_empty() {
            v.push(Item::new('\u{E790}', tr("Eigene Designs …", "Own designs …"), Act::DesignMenu).line());
        }
        let mut set = Item::new('\u{E713}', tr("Gimbo Start einstellen", "Gimbo Start settings"), Act::Settings(0)).line();
        set.dot = self.new_version().is_some();
        v.push(set);
        self.open_popup(v, at, &title);
    }

    fn pin_item(&self, t: &str) -> Item {
        if self.cfg.is_pinned(t) { Item::new('\u{E77A}', tr("Lösen", "Unpin"), Act::Unpin(t.into())) } else { Item::new('\u{E718}', tr("Anheften", "Pin"), Act::Pin(t.into())) }
    }

    /// Moving a pin to a page.
    fn page_items(&self, v: &mut Vec<Item>, a: At) {
        let on = self.cfg.pins.get(a.g).map(|g| g.pages.clone()).unwrap_or_default();
        for p in self.cfg.pages.iter().filter(|p| !on.contains(&p.id)) {
            v.push(Item::new('\u{E7C3}', &quoted(tr("Auf Seite", "To page"), &p.name), Act::ToPage(a, p.id)));
        }
    }
    /// What can be done with a pin beyond starting it.
    fn arrange_items(&self, v: &mut Vec<Item>, a: At, target: &str) {
        v.push(Item::new('\u{E8AC}', tr("Umbenennen", "Rename"), Act::Rename(a)));
        v.push(Item::new('\u{E91B}', tr("Eigenes Symbol …", "Own icon …"), Act::PinIcon(a, target.into())));
        if self.cfg.at(a).is_some_and(|p| !p.icon.is_empty()) {
            v.push(Item::new('\u{E72C}', tr("Symbol zurücksetzen", "Reset icon"), Act::set(move |c| if let Some(p) = c.at_mut(a) { p.icon.clear() })));
        }
        if a.j.is_some() {
            v.push(Item::new('\u{E8F4}', tr("Aus dem Ordner nehmen", "Take out of the folder"), Act::OutOfStack(a)));
        } else {
            v.push(Item::new('\u{E8F4}', tr("In neuen Ordner", "Into a new folder"), Act::NewStack(a)));
            if web_address(target).is_none() {
                v.push(Item::new('\u{E7C4}', tr("Fensterplatz in der Gruppe …", "Window place in the group …"), Act::RoomMenu(a)));
            }
        }
        if self.cfg.pins.iter().map(|g| g.items.len()).sum::<usize>() > 1 || a.j.is_some() {
            v.push(Item::new('\u{E8B3}', tr("In neue Gruppe", "Into a new group"), Act::NewGroup(a)));
        }
        self.page_items(v, a);
    }

    fn app_items(&mut self, v: &mut Vec<Item>, t: &str, pin: Option<At>) {
        if web_address(t).is_some() {
            v.push(Item::new('\u{E774}', tr("Öffnen", "Open"), Act::Launch(t.into(), false)));
            v.push(Item::new('\u{E8C8}', tr("Adresse kopieren", "Copy address"), Act::Go(Go::Copy(t.into()))));
            v.push(self.pin_item(t).line());
            v.push(self.key_item(t));
            if let Some(p) = pin {
                self.arrange_items(v, p, t);
            }
            return;
        }
        let is_dir = !crate::apps::is_packaged(t) && known::find(t).is_none() && util::is_dir(std::path::Path::new(&util::expand(t)));
        let id = self.find_app(t).map(|a| a.aumid.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| {
            // a pin beside the Start menu: the program of the same name
            let k = util::fold(&self.app_name(t));
            self.apps.iter().find(|a| a.key == k).map(|a| a.aumid.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| if util::is_remote(&util::expand(t)) { String::new() } else { crate::apps::aumid_of(t) })
        });
        for (n, p) in crate::apps::recent(&id).into_iter().take(6) {
            let mut i = Item::new('\u{E8A5}', &n, Act::Go(Go::Open(p.clone())));
            i.icon = p;
            v.push(i);
        }
        let first = v.len();
        v.push(Item::new('\u{E8E5}', tr("Öffnen", "Open"), Act::Launch(t.into(), false)));
        if first > 0 {
            v[first].sep = true;
        }
        if is_dir {
            v.push(Item::new('\u{E8B7}', tr("Inhalt als Menü", "Contents as a menu"), Act::Drill(util::expand(t).into())));
        } else {
            v.push(Item::new('\u{E7EF}', tr("Als Administrator", "As administrator"), Act::Launch(t.into(), true)));
        }
        if !crate::apps::is_packaged(t) {
            v.push(Item::new('\u{E838}', tr("Im Ordner zeigen", "Show in folder"), Act::Go(Go::Show(t.into()))));
        }
        v.push(self.pin_item(t).line());
        v.push(self.key_item(t));
        if let Some(p) = pin {
            self.arrange_items(v, p, t);
        }
        if self.bar().iter().any(|s| s.target.eq_ignore_ascii_case(t)) {
            v.push(Item::new('\u{E738}', tr("Aus der Symbolleiste", "Remove from side bar"), Act::SideRemove(t.into())));
        } else if self.side_takes(t) {
            v.push(Item::new('\u{E8A9}', tr("In die Symbolleiste", "Add to side bar"), Act::SideAdd(t.into())));
        }
        if self.cfg.is_hidden(t) {
            v.push(Item::new('\u{E7B3}', if self.cfg.find_hidden { tr("In „Alle Programme“ wieder zeigen", "Show in “All programs” again") } else { tr("In Liste und Suche wieder zeigen", "Show in list and search again") }, Act::HideApp(t.into(), false)));
        } else if self.find_app(t).is_some() {
            v.push(Item::new('\u{ED1A}', if self.cfg.find_hidden { tr("In „Alle Programme“ ausblenden", "Hide in “All programs”") } else { tr("Aus Liste und Suche ausblenden", "Hide from list and search") }, Act::HideApp(t.into(), true)));
        }
        if self.find_app(t).is_some() && crate::apps::is_link(t) {
            v.push(Item::new('\u{ECC9}', tr("Aus dem Startmenü löschen …", "Delete from Start menu …"), Act::DeleteLink(t.into())));
        }
        if !is_dir {
            v.push(Item::new('\u{E74D}', tr("Deinstallieren …", "Uninstall …"), Act::Go(Go::Run("ms-settings:appsfeatures".into(), String::new()))).line());
        }
        if !crate::apps::is_packaged(t) {
            v.push(Item::new('\u{E946}', tr("Eigenschaften", "Properties"), Act::Go(Go::Properties(t.into()))));
        }
    }

    fn key_item(&self, t: &str) -> Item {
        let l = match self.hotkey_of(t) {
            Some(k) => format!("{}: {}", tr("Tastenkürzel", "Shortcut"), crate::keys::shown(k)),
            None => tr("Tastenkürzel …", "Shortcut …").into(),
        };
        Item::new('\u{E765}', &l, Act::Do(crate::settings::Do::Grab(t.into())))
    }
    /// What the side bar has no room for.
    fn rest_items(&self, from: usize) -> Vec<Item> {
        let mut v = Vec::new();
        let mut line = false;
        for s in self.bar().iter().skip(from) {
            if s.is_line() {
                line = true;
                continue;
            }
            let label = if s.name.is_empty() { self.app_name(&s.target) } else { s.name.clone() };
            let act = known::folder_of(&s.target).filter(|_| s.menu).map_or_else(|| Act::Launch(s.target.clone(), as_admin(s)), Act::Drill);
            v.push(Item { side: Some(s.clone()), sep: std::mem::take(&mut line), ..Item::new(' ', &label, act) });
        }
        v
    }
    fn side_items(&mut self, v: &mut Vec<Item>, n: usize) {
        let Some(s) = self.bar().get(n).cloned() else { return };
        let always = as_admin(&s);
        v.push(Item::new('\u{E8E5}', if always { tr("Normal öffnen", "Open normally") } else { tr("Öffnen", "Open") }, Act::Launch(s.target.clone(), false)));
        let runs = known::find(&s.target).is_some() && can_admin(&s.target);
        let folder = known::folder_of(&s.target).filter(|_| !runs && !crate::apps::is_packaged(&s.target)).filter(|d| util::is_dir(d));
        if runs || (folder.is_none() && known::find(&s.target).is_none() && web_address(&s.target).is_none()) {
            v.push(Item::new('\u{E7EF}', tr("Als Administrator", "As administrator"), Act::Launch(s.target.clone(), true)));
        }
        if can_admin(&s.target) {
            v.push(Item::new('\u{EA18}', tr("Immer als Administrator", "Always as administrator"), Act::side(n, &s, |s| s.admin = !s.admin)).check(s.admin));
        }
        if let Some(d) = folder {
            v.push(Item::new('\u{E8B7}', tr("Inhalt als Menü", "Contents as a menu"), Act::Drill(d)));
            v.push(Item::new('\u{E8FD}', tr("Immer als Menü öffnen", "Always open as a menu"), Act::side(n, &s, |s| s.menu = !s.menu)).check(s.menu));
        }
        v.push(Item::new('\u{E790}', tr("Name, Symbol und Farbe …", "Name, icon and colour …"), Act::SideEdit(Some(n))).line());
        if s.is_own() {
            v.push(Item::new('\u{E72C}', tr("Symbol zurücksetzen", "Reset icon"), Act::side(n, &s, Side::plain)));
        }
        let (up, down) = if self.side_across() { (tr("Nach links", "Move left"), tr("Nach rechts", "Move right")) } else { (tr("Weiter nach oben", "Move up"), tr("Weiter nach unten", "Move down")) };
        if n > 0 {
            v.push(Item::new(if self.side_across() { '\u{E76B}' } else { '\u{E70E}' }, up, Act::SideMove(n, s.target.clone(), n - 1)));
        }
        if n + 1 < self.bar().len() {
            v.push(Item::new(if self.side_across() { '\u{E76C}' } else { '\u{E70D}' }, down, Act::SideMove(n, s.target.clone(), n + 2)));
        }
        v.push(Item::new('\u{E738}', tr("Entfernen", "Remove"), Act::SideDrop(n, s.target)));
        v.push(Item::new('\u{E710}', tr("Etwas hinzufügen …", "Add something …"), Act::SideEdit(None)).line());
    }

    // ------------------------------------------------------------ keyboard

    pub fn menu_key(&mut self, vk: VIRTUAL_KEY) {
        let m = ui::mods();
        // a key ends dragging: the list may change below it
        let drag = self.menu.drag.take().is_some();
        if drag {
            self.menu.down = None;
            self.repaint_menu();
            if vk == VK_ESCAPE {
                return;
            }
        }
        if self.menu.rename.is_some() {
            match vk {
                VK_RETURN | VK_TAB => self.finish_rename(true),
                VK_ESCAPE => self.finish_rename(false),
                _ => {
                    if let Some((_, f)) = &mut self.menu.rename {
                        f.key(vk, &m);
                    }
                }
            }
            return self.repaint_menu();
        }
        let grid = matches!(self.cfg.layout, Layout::Grid | Layout::Hub | Layout::Tiles);
        // left and right move in the text only while someone is writing in it
        let in_list = self.active_cell().map_or(self.menu.active.is_none(), |c| c.pane == 0);
        let in_text = self.searching() && in_list && !(vk == VK_RIGHT && self.menu.q.at_end()) && !(grid && self.menu.active.is_none());
        match vk {
            VK_ESCAPE => {
                if self.searching() {
                    self.menu.q.clear();
                    self.typed();
                } else if self.menu.view == View::All {
                    self.toggle_all();
                } else if let Some(a) = self.menu.stack.take() {
                    let some = self.menu.active.is_some();
                    self.build();
                    if some && self.menu.active.is_none() {
                        self.menu.active = self.menu.cells.iter().position(|c| c.what == What::Stack(a) && selectable(c)).map(Spot::Cell);
                    }
                } else {
                    self.fx.push(Fx::Hide);
                }
            }
            VK_RETURN => {
                if let Some(s) = self.menu.active {
                    self.act_spot(s, m.ctrl && m.shift);
                }
            }
            VK_DOWN => self.go(0.0, 1.0),
            VK_UP => self.go(0.0, -1.0),
            VK_RIGHT if !in_text => self.go(1.0, 0.0),
            VK_LEFT if !in_text => self.go(-1.0, 0.0),
            VK_NEXT | VK_PRIOR if m.ctrl => self.step_page(vk == VK_PRIOR),
            VK_TAB if m.ctrl => self.step_page(m.shift),
            VK_NEXT | VK_PRIOR => {
                let h = self.active_cell().map_or(0.0, |c| c.r.h).max(self.row_h());
                let n = (self.menu.panes[0].r.h / h) as i32 - 1;
                for i in 0..n.max(1) {
                    let was = (self.menu.active, self.active_cell().map(|c| c.pane));
                    self.go(0.0, if vk == VK_NEXT { 1.0 } else { -1.0 });
                    // to the end of the list, not past it
                    if i > 0 && self.active_cell().map(|c| c.pane) != was.1 {
                        self.menu.active = was.0;
                        break;
                    }
                }
            }
            VK_TAB => self.next_area(m.shift),
            VK_APPS | VK_F10 if vk == VK_APPS || m.shift => {
                let p = self.menu.panes[0].r;
                let r = self.menu.active.map_or(rc(p.x + 12.0, p.y + 12.0, 1.0, 1.0), |s| self.spot_rect(s));
                self.context(self.menu.active, r);
            }
            VK_F2 => {
                match self.active_cell().map(|c| c.what.clone()) {
                    Some(What::App(_, Some(p)) | What::Stack(p)) => self.do_act(Act::Rename(p)),
                    Some(What::Group(g)) => self.do_act(Act::RenameGroup(g)),
                    Some(What::Page(p)) => self.do_act(Act::PageRename(p)),
                    _ => {}
                }
            }
            VK_Z if m.ctrl && !m.alt && !m.shift && !self.searching() => self.do_act(Act::Undo),
            _ => {
                if self.menu.q.key(vk, &m) == Some(true) {
                    return self.typed();
                }
            }
        }
        self.menu.by_key = true;
        self.repaint_menu();
    }

    /// Tab: list → pins → side bar → power, and round again.
    fn next_area(&mut self, back: bool) {
        let mut v: Vec<Spot> = Vec::new();
        for p in [0, 1, 2, TABS, WIDGETS] {
            v.extend(self.menu.cells.iter().position(|c| c.pane == p && selectable(c)).map(Spot::Cell));
        }
        for (s, r) in [(Spot::All, self.menu.all), (Spot::Update, self.menu.update), (Spot::Power, self.menu.power)] {
            if r.w > 0.0 {
                v.push(s);
            }
        }
        if v.is_empty() {
            return;
        }
        let at = self.menu.active.and_then(|a| v.iter().position(|s| *s == a || matches!((*s, a), (Spot::Cell(i), Spot::Cell(j)) if self.menu.cells[i].pane == self.menu.cells[j].pane)));
        let n = v.len();
        self.menu.active = Some(v[match at {
            None => 0,
            Some(i) if back => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
        }]);
        self.show_active();
    }

    pub fn menu_char(&mut self, u: u16) {
        // the space that chose something in the small menu is no text
        if self.popup.space && u == 32 {
            return;
        }
        if let Some((_, f)) = &mut self.menu.rename {
            f.char(u);
            self.repaint_menu();
        } else if !(self.menu.q.is_empty() && u == 32) && self.menu.q.char(u) {
            self.typed();
        }
    }

    pub fn finish_rename(&mut self, keep: bool) {
        let Some((w, f)) = self.menu.rename.take() else { return };
        if keep {
            let t = f.text().trim().to_string();
            match w {
                What::App(target, Some(a)) => {
                    let own = self.app_name(&target);
                    if let Some(p) = self.cfg.at_mut(a).filter(|p| p.target == target) {
                        p.name = if t == own { String::new() } else { t };
                    }
                }
                What::Stack(a) => {
                    if let Some(p) = self.cfg.at_mut(a).filter(|p| p.is_folder()) {
                        p.name = t;
                    }
                }
                What::Page(id) => {
                    // a tab without a name could not be told from the others
                    if let Some(p) = self.cfg.pages.iter_mut().find(|p| p.id == id).filter(|_| !t.is_empty()) {
                        p.name = t;
                    }
                }
                What::Widget(Widget::Note) => self.cfg.note = t,
                What::Widget(Widget::Countdown) => self.cfg.countdown = t,
                What::Group(g) => {
                    if let Some(g) = self.cfg.pins.get_mut(g) {
                        g.name = t;
                    }
                }
                _ => {}
            }
            self.changed();
        }
        self.build();
        self.repaint_menu();
    }

    // ------------------------------------------------------------ mouse

    /// The scroll bar of a list and the part of it to pull. Beside the list where there is room for it;
    /// else inside, and the rows end before it (`build`).
    pub fn bar_rect(&self, p: usize) -> Option<(Rect, Rect)> {
        let k = &self.menu.panes[p];
        if k.max() <= 0.5 || k.r.w < 60.0 {
            return None;
        }
        let x = k.r.right() - if bar_inside(self.cfg.layout, p) { BAR_W } else { 0.0 };
        let track = rc(x, k.r.y + 2.0, BAR_W, k.r.h - 4.0);
        let h = (track.h * k.r.h / k.full).max(28.0);
        Some((track, rc(track.x, track.y + (track.h - h) * k.at / k.max(), BAR_W, h)))
    }
    pub fn over_bar(&self, x: f32, y: f32) -> Option<usize> {
        (0..3).find(|p| self.bar_rect(*p).is_some_and(|b| b.1.inset(-6.0, 0.0).has(x, y)))
    }
    /// The list below the pointer that scrolls; its bar belongs to it.
    fn pane_to_scroll(&self, x: f32, y: f32) -> usize {
        let p = (0..3).find(|p| self.menu.panes[*p].r.has(x, y) || self.bar_rect(*p).is_some_and(|b| b.0.has(x, y)));
        p.filter(|p| self.menu.panes[*p].max() > 0.0).unwrap_or(0)
    }

    pub fn menu_mouse(&mut self, msg: u32, x: f32, y: f32) {
        // not exactly: when the window grows, its new place is reckoned in another way
        let moved = (x - self.menu.mouse.0).abs() > 0.01 || (y - self.menu.mouse.1).abs() > 0.01;
        let bar = std::mem::replace(&mut self.menu.mouse, (x, y));
        // a bar is wider while the pointer is on it
        if self.over_bar(bar.0, bar.1) != self.over_bar(x, y) {
            self.repaint_menu();
        }
        match msg {
            WM_MOUSEMOVE => {
                if let Some((p, off)) = self.menu.bar {
                    if let Some((track, thumb)) = self.bar_rect(p) {
                        let k = &mut self.menu.panes[p];
                        k.at = ((y - off - track.y) / (track.h - thumb.h).max(1.0) * (k.full - k.r.h)).clamp(0.0, (k.full - k.r.h).max(0.0));
                    }
                    return self.repaint_menu();
                }
                if self.menu.drag.is_some() {
                    return self.drag_to(x, y);
                }
                if let Some((Spot::Cell(i), dx, dy)) = self.menu.down {
                    if (x - dx).abs() + (y - dy).abs() > 7.0 && !self.searching() {
                        let c = &self.menu.cells[i];
                        let from = match (&c.what, c.kind) {
                            (What::App(_, Some(from)) | What::Stack(from), Kind::Row | Kind::Tile) => Some((*from, None)),
                            (What::Side(n), _) => Some((at(0, 0), Some(*n))),
                            _ => None,
                        };
                        if let Some((from, side)) = from {
                            self.menu.drag = Some(Drag { from, side, cell: i, x, y, to: None, mark: rc(0.0, 0.0, 0.0, 0.0) });
                            return self.drag_to(x, y);
                        }
                    }
                }
                // a menu opening under a resting pointer keeps the keyboard's choice
                if moved {
                    let s = self.hit(x, y);
                    if s != self.menu.active || self.menu.by_key {
                        if s.is_some() || !self.searching() {
                            self.menu.active = s;
                            self.menu.by_key = false;
                        }
                        self.repaint_menu();
                    }
                }
            }
            WM_LBUTTONDOWN => {
                if self.menu.rename.is_some() {
                    self.finish_rename(true);
                }
                for p in 0..3 {
                    if let Some((track, thumb)) = self.bar_rect(p).filter(|b| b.0.has(x, y)) {
                        let off = if thumb.has(x, y) { y - thumb.y } else { thumb.h / 2.0 };
                        self.menu.bar = Some((p, off));
                        let _ = track;
                        return self.menu_mouse(WM_MOUSEMOVE, x, y);
                    }
                }
                self.menu.down = self.hit(x, y).map(|s| (s, x, y));
                if self.menu.search.has(x, y) {
                    let (r, k) = (self.search_text(), self.search_font());
                    if x > self.menu.search.right() - 36.0 && self.searching() {
                        self.menu.q.clear();
                        return self.typed();
                    }
                    self.menu.q.click(&mut self.gfx, r, k, x);
                }
                self.repaint_menu();
            }
            WM_LBUTTONUP => {
                self.menu.bar = None;
                if self.menu.drag.is_some() {
                    // where it is let go counts, not the last move before
                    self.drag_to(x, y);
                }
                if let Some(d) = self.menu.drag.take() {
                    self.menu.down = None;
                    match (d.side, d.to) {
                        (Some(n), Some(Drop::Side(to))) => {
                            if self.cfg.move_side(self.page(), n, to) {
                                self.changed();
                            }
                        }
                        (None, Some(to)) => self.drop_pin(d.from, to),
                        _ => {}
                    }
                    self.build();
                    if self.menu.rename.is_some() {
                        self.show_rename();
                    }
                    return self.repaint_menu();
                }
                let s = self.hit(x, y);
                if let Some((d, _, _)) = self.menu.down.take() {
                    if s == Some(d) {
                        // the arrow at the end of a row opens its menu
                        if let Spot::Cell(i) = d {
                            let r = self.spot_rect(d);
                            if self.cfg.row_arrow && has_arrow(&self.menu.cells[i]) && x > r.right() - 34.0 {
                                self.context(Some(d), r);
                                return self.repaint_menu();
                            }
                        }
                        let m = ui::mods();
                        self.act_spot(d, m.ctrl && m.shift);
                    }
                }
                self.repaint_menu();
            }
            WM_RBUTTONUP => {
                if self.menu.rename.is_some() {
                    self.finish_rename(true);
                }
                let s = self.hit(x, y).or_else(|| self.head_at(x, y));
                self.menu.active = s;
                self.context(s, rc(x, y, 0.0, 0.0));
                self.repaint_menu();
            }
            WM_MOUSELEAVE_ => {
                if self.menu.drag.is_none() && !self.menu.by_key && !self.searching() && self.menu.active.is_some() && !self.popup.shown {
                    self.menu.active = None;
                    self.repaint_menu();
                }
            }
            _ => {}
        }
    }
    fn drop_pin(&mut self, from: At, to: Drop) {
        let done = match to {
            Drop::Before(a) => {
                let ok = self.cfg.move_pin(from, a);
                // the open folder stays open while its own programs are put in order
                if ok && !(from.j.is_some() && a.j.is_some() && (from.g, from.i) == (a.g, a.i)) {
                    self.menu.stack = None;
                }
                ok
            }
            Drop::Onto(a) => {
                let new = !self.cfg.at(a).is_some_and(|p| p.is_folder());
                let at = self.cfg.into_folder(from, a, tr("Ordner", "Folder"));
                if let Some(a) = at {
                    self.menu.stack = Some(a);
                    if new {
                        self.menu.rename = self.cfg.at(a).map(|p| (What::Stack(a), Field::with(&p.name)));
                    }
                }
                at.is_some()
            }
            Drop::Page(p) => {
                self.menu.stack = None;
                self.cfg.move_to_page(from, p)
            }
            Drop::Side(_) => false,
        };
        if done {
            self.changed();
        }
    }
    fn head_at(&self, x: f32, y: f32) -> Option<Spot> {
        let m = &self.menu;
        (0..m.cells.len()).find(|i| m.cells[*i].kind == Kind::Head && matches!(m.cells[*i].what, What::Group(_) | What::Stack(_)) && m.panes[m.cells[*i].pane].r.has(x, y) && self.spot_rect(Spot::Cell(*i)).has(x, y)).map(Spot::Cell)
    }

    /// A finger pulls the list along.
    pub fn menu_swipe(&mut self, d: f32, x: f32, y: f32, begin: bool) {
        if begin {
            // what the finger touched first is not meant as a click any more
            (self.menu.down, self.menu.drag) = (None, None);
            // Enter still starts what was found
            if !self.searching() {
                self.menu.active = None;
            }
            self.menu.swipe = self.pane_to_scroll(x, y);
        }
        let k = &mut self.menu.panes[self.menu.swipe];
        k.at = (k.at - d).clamp(0.0, k.max());
        self.repaint_menu();
    }
    pub fn menu_wheel(&mut self, delta: f32, x: f32, y: f32) {
        if self.menu.cells.iter().any(|c| c.what == What::Widget(Widget::Calendar) && c.r.has(x, y)) {
            return self.turn_month(if delta > 0.0 { -1 } else { 1 });
        }
        let p = self.pane_to_scroll(x, y);
        let k = &mut self.menu.panes[p];
        let old = k.at;
        k.at = (k.at - delta * 72.0).clamp(0.0, k.max());
        if old != k.at {
            let s = self.hit(x, y);
            if !self.menu.by_key && (s.is_some() || !self.searching()) {
                self.menu.active = s;
            }
            self.repaint_menu();
        }
    }

    /// Finds the gap between the pins next to the pointer, or the pin or tab below it.
    pub fn drag_to(&mut self, x: f32, y: f32) {
        if self.menu.drag.as_ref().is_some_and(|d| d.side.is_some()) {
            return self.drag_side(x, y);
        }
        let mut best: Option<(f32, Drop, Rect)> = None;
        let from = self.menu.drag.as_ref().map(|d| d.from);
        let folder = from.and_then(|a| self.cfg.at(a)).is_some_and(|p| p.is_folder());
        for (i, c) in self.menu.cells.iter().enumerate() {
            let r = self.spot_rect(Spot::Cell(i));
            // beside a shortened row its scroll bar still belongs to it
            let below = rc(r.x, r.y, r.w + if bar_inside(self.cfg.layout, c.pane) { BAR_W } else { 0.0 }, r.h).has(x, y);
            let (at_, tile) = match (&c.what, c.kind) {
                (What::App(_, Some(a)) | What::Stack(a), Kind::Row | Kind::Tile) => (*a, c.kind == Kind::Tile),
                (What::Group(g), _) => {
                    // onto a headline: to the front of the group
                    // (scrolled away it lies below the tabs or the search field)
                    if self.menu.panes[c.pane].r.has(x, y) && below {
                        best = Some((-1.0, Drop::Before(at(*g, 0)), rc(r.x + 4.0, r.bottom() - 2.0, r.w - 8.0, 2.0)));
                    }
                    continue;
                }
                (What::Page(p), _) if *p != 0 && r.has(x, y) => {
                    best = Some((-2.0, Drop::Page(*p), rc(r.x, r.bottom() - 2.0, r.w, 2.0)));
                    continue;
                }
                _ => continue,
            };
            if !self.menu.panes[c.pane].r.has(x, y) || (folder && at_.j.is_some()) {
                continue;
            }
            // the middle of a tile makes a folder of both; in a list only a folder takes something in
            let stack = matches!(c.what, What::Stack(_));
            let middle = if tile { (x - r.x - r.w / 2.0).abs() < r.w * 0.24 } else { stack && (y - r.y - r.h / 2.0).abs() < r.h * 0.28 };
            if below && middle && !folder && at_.j.is_none() && from != Some(at_) {
                best = Some((-1.0, Drop::Onto(at_), r));
                continue;
            }
            let (d, after, mark) = if tile {
                let after = x > r.x + r.w / 2.0;
                let mx = if after { r.right() } else { r.x };
                (((mx - x).powi(2) + (r.y + r.h / 2.0 - y).powi(2)).sqrt(), after, rc(mx - 1.0, r.y + 8.0, 2.0, r.h - 16.0))
            } else {
                let after = y > r.y + r.h / 2.0;
                let my = if after { r.bottom() } else { r.y };
                // where two rows meet, the one below the pointer counts
                ((my - y).abs() - if below { 0.01 } else { 0.0 }, after, rc(r.x + if c.indent { 26.0 } else { 4.0 }, my - 1.0, r.w - 8.0 - if c.indent { 22.0 } else { 0.0 }, 2.0))
            };
            if best.is_none_or(|b| d < b.0) {
                let n = after as usize;
                best = Some((d, Drop::Before(match at_.j {
                    Some(j) => At { j: Some(j + n), ..at_ },
                    // right below an open folder is its first place
                    None if after && !tile && !folder && stack && self.menu.stack == Some(at_) => At { j: Some(0), ..at_ },
                    None => at(at_.g, at_.i + n),
                }), mark));
            }
        }
        // at the edge the list moves on
        for p in 0..2 {
            let k = &mut self.menu.panes[p];
            if x >= k.r.x && x < k.r.right() {
                let step = if y < k.r.y + 18.0 { -8.0 } else if y > k.r.bottom() - 18.0 { 8.0 } else { 0.0 };
                k.at = (k.at + step).clamp(0.0, k.max());
            }
        }
        let inside = x > -30.0 && y > -30.0 && x < self.menu.w + 30.0 && y < self.menu.hgt + 30.0;
        if let Some(d) = &mut self.menu.drag {
            (d.x, d.y) = (x, y);
            d.to = best.filter(|_| inside).map(|b| b.1);
            d.mark = best.map_or(rc(0.0, 0.0, 0.0, 0.0), |b| b.2);
        }
        self.repaint_menu();
    }

    /// The gap in the side bar next to the pointer.
    fn drag_side(&mut self, x: f32, y: f32) {
        let across = self.side_across();
        let first = self.menu.cells.iter().position(|c| c.pane == 2).unwrap_or(0);
        let mut best: Option<(f32, usize, Rect)> = None;
        // (the entries stand in a row, lines too; "…" is none)
        for (i, c) in self.menu.cells.iter().enumerate().filter(|(_, c)| c.pane == 2 && !matches!(c.what, What::Rest(_))) {
            let r = self.spot_rect(Spot::Cell(i));
            for after in [false, true] {
                let (d, mark) = if across {
                    let m = if after { r.right() } else { r.x };
                    ((m - x).abs(), rc(m - 1.0, r.y + 6.0, 2.0, r.h - 12.0))
                } else {
                    let m = if after { r.bottom() } else { r.y };
                    ((m - y).abs(), rc(r.x + 5.0, m - 1.0, r.w - 10.0, 2.0))
                };
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, i - first + after as usize, mark));
                }
            }
            let _ = c;
        }
        if !across {
            // at the edge a long bar moves on
            let k = &mut self.menu.panes[2];
            let step = if y < k.r.y + 18.0 { -8.0 } else if y > k.r.bottom() - 18.0 { 8.0 } else { 0.0 };
            k.at = (k.at + step).clamp(0.0, k.max());
        }
        let p = self.menu.panes[2].r;
        let near = x > p.x - 40.0 && x < p.right() + 40.0 && y > p.y - 40.0 && y < p.bottom() + 40.0;
        if let Some(d) = &mut self.menu.drag {
            (d.x, d.y) = (x, y);
            d.to = best.filter(|_| near).map(|b| Drop::Side(b.1));
            d.mark = best.map_or(rc(0.0, 0.0, 0.0, 0.0), |b| b.2);
        }
        self.repaint_menu();
    }

    // ------------------------------------------------------------ drawing

    fn search_font(&self) -> crate::gfx::Fnt {
        if self.cfg.layout == Layout::Compact { f(18.0) } else { f(13.5) }
    }
    fn search_text(&self) -> Rect {
        let r = self.menu.search;
        rc(r.x + 13.0, r.y, r.w - 13.0 - 38.0, r.h)
    }

    pub fn draw_menu(&mut self, s: &Surface, sharp: bool) {
        let t = self.mtheme;
        let glass = if t.high { Glass::Solid } else if self.demo { self.cfg.glass } else { ui::glass_now(self.cfg.glass) };
        if !self.gfx.begin(s, self.menu.scale, sharp && glass == Glass::Solid) {
            return;
        }
        let alpha = if glass == Glass::Solid { 1.0 } else { self.cfg.opacity as f32 / 100.0 };
        self.gfx.clear(t.base.a(alpha));
        let whole = rc(0.0, 0.0, self.menu.w, self.menu.hgt);
        if let Some(c) = self.cfg.color2.filter(|_| self.cfg.color.is_some() && !t.high) {
            self.gfx.clear(hex(0).a(0.0));
            self.gfx.slope(whole, t.base.a(alpha), hex(c).a(alpha));
        }
        if let Some(p) = self.texture.clone().filter(|_| !t.high) {
            let mut k = self.cfg.picture_strength as f32 / 100.0;
            if self.cfg.wallpaper {
                k = k.min(crate::looks::most(&t, self.texture_range));
            }
            self.gfx.image_round(&p, whole, 0.0, k);
            if self.cfg.effect == Effect::Vignette {
                let v = match self.vignette.take().filter(|v| v.0 == t.base.0) {
                    Some(v) => v.1,
                    None => std::sync::Arc::new(crate::looks::vignette(t.base.0)),
                };
                self.gfx.image(&v, whole, 1.0);
                self.vignette = Some((t.base.0, v));
            }
        }
        self.draw_ground(&t, alpha);
        self.draw_search(&t);
        for p in 0..PANES {
            self.draw_pane(p, &t);
        }
        self.draw_buttons(&t);
        self.draw_drag(&t);
        self.draw_tip(&t);
        if crate::looks::is_retro(&self.cfg) && !t.high {
            let (w, h) = (self.menu.w, self.menu.hgt);
            for (r, c) in [(rc(0.0, 0.0, w, 2.0), 0xFFFFFF), (rc(0.0, 0.0, 2.0, h), 0xFFFFFF), (rc(0.0, h - 2.0, w, 2.0), 0x808488), (rc(w - 2.0, 0.0, 2.0, h), 0x808488)] {
                self.gfx.fill(r, hex(c));
            }
        }
        self.gfx.end();
    }

    /// Areas set apart from the ground.
    fn draw_ground(&mut self, t: &Theme, _a: f32) {
        let (w, h) = (self.menu.w, self.menu.hgt);
        let tint = |a: f32| if t.dark { hex(0).a(a) } else { hex(0xFFFFFF).a(a * 1.3) };
        match self.cfg.layout {
            Layout::Columns => {
                // the column beside the list, unless nothing stands in it
                let x = self.menu.panes[0].r.right() + PAD;
                if w - x - PAD > 1.0 {
                    self.gfx.round(rc(x, PAD, w - x - PAD, h - 2.0 * PAD), 8.0, tint(0.20));
                }
            }
            Layout::Grid | Layout::Hub | Layout::Compact => {
                let foot = self.menu.foot;
                if foot > 0.0 {
                    self.gfx.fill(rc(0.0, h - foot, w, foot), tint(0.18));
                    self.gfx.hair(0.0, h - foot, w, t.line.a(0.08));
                }
            }
            Layout::Tiles => self.gfx.fill(rc(0.0, 0.0, self.menu.panes[0].r.x - 10.0, h), tint(0.20)),
            Layout::Slim => {}
        }
    }

    fn draw_search(&mut self, t: &Theme) {
        let r = self.menu.search;
        if r.w <= 0.0 {
            return;
        }
        let rad = if self.cfg.corner == Corner::Square { 2.0 } else { 7.0 };
        self.gfx.round(r, rad, t.field.a(if t.dark { 0.78 } else { 0.86 }));
        self.gfx.frame(r, rad, if t.high { t.text } else { t.line.a(0.14) }, self.gfx.px());
        let k = self.search_font();
        let tr_ = self.search_text();
        if self.searching() {
            let caret = self.menu.rename.is_none();
            let q = self.menu.q.clone();
            q.draw(&mut self.gfx, tr_, k, t, caret);
            self.gfx.glyph('\u{E711}', rc(r.right() - 38.0, r.y, 34.0, r.h), 12.0, t.text2);
        } else {
            let hint = match self.cfg.find_files {
                true => tr("Programme und Dateien durchsuchen", "Search programs and files"),
                false => tr("Programme durchsuchen", "Search programs"),
            };
            if self.menu.rename.is_none() {
                self.gfx.fill(rc(self.gfx.snap(tr_.x), r.y + r.h / 2.0 - 8.0, self.gfx.px().max(1.0), 16.0), t.text.a(0.8));
            }
            let small = self.gfx.width(hint, k.italic()) > tr_.w - 3.0;
            self.gfx.text(hint, rc(tr_.x + 3.0, tr_.y, tr_.w + 6.0, tr_.h), if small { f(12.0) } else { k }.italic(), t.text2, Al::L);
            self.gfx.glyph('\u{E721}', rc(r.right() - 38.0, r.y, 34.0, r.h), 15.0, t.text2);
        }
    }

    fn draw_pane(&mut self, p: usize, t: &Theme) {
        let k = self.menu.panes[p];
        if k.r.w <= 0.0 || k.r.h <= 0.0 {
            return;
        }
        self.gfx.clip(k.r);
        for i in 0..self.menu.cells.len() {
            if self.menu.cells[i].pane == p {
                let r = self.spot_rect(Spot::Cell(i));
                if r.bottom() > k.r.y && r.y < k.r.bottom() {
                    self.draw_cell(i, r, t);
                }
            }
        }
        self.gfx.unclip();
        if let Some((_, th)) = self.bar_rect(p) {
            let on = self.menu.bar.is_some_and(|b| b.0 == p) || self.over_bar(self.menu.mouse.0, self.menu.mouse.1) == Some(p);
            let w = if on { 5.0 } else { 3.0 };
            self.gfx.round(rc(th.right() - w - 1.0, th.y, w, th.h), 3.0, t.text.a(if on { 0.45 } else { 0.28 }));
        }
    }

    pub fn draw_icon(&mut self, target: &str, r: Rect, size: f32, t: &Theme) {
        if web_address(target).is_some() {
            return self.gfx.glyph('\u{E774}', r, (size * 0.8).round().max(15.0), t.text);
        }
        let px = (size * self.gfx.scale).round().max(1.0) as u32;
        let b = rc(r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0, size, size);
        if let Some(k) = known::find(target) {
            if self.cfg.mono_icons || k.folder().is_none() && !matches!(k.open, known::Open::Run(f, _) if f.ends_with(".exe")) {
                return self.gfx.glyph(k.glyph, r, (size * 0.8).round().max(15.0), t.text);
            }
            let path = known_icon(k);
            match self.icons.get(&path, px) {
                Some(i) => self.gfx.image(&i, b, 1.0),
                None => self.gfx.glyph(k.glyph, r, (size * 0.8).round().max(15.0), t.text),
            }
            return;
        }
        match self.icons.get(target, px) {
            Some(i) => self.gfx.image(&i, b, 1.0),
            None => self.gfx.round(b.inset(size * 0.12, size * 0.12), size * 0.2, t.text.a(0.08)),
        }
    }

    /// The icon of an entry of the side bar: its own or its usual one, in the colour and form of the
    /// bar or its own.
    pub fn draw_side(&mut self, s: &Side, r: Rect, size: f32, alpha: f32, t: &Theme) {
        let k = known::find(&s.target);
        let web = web_address(&s.target).is_some();
        let sign = s.sign().or_else(|| match (s.icon.as_str(), k) {
            ("", Some(k)) if self.cfg.mono_icons || known_icon(k).is_empty() => Some(k.glyph),
            (crate::cfg::ORIGINAL, Some(k)) if known_icon(k).is_empty() => Some(k.glyph),
            ("" | crate::cfg::ORIGINAL, None) if web => Some('\u{E774}'),
            _ => None,
        });
        let Some(g) = sign else {
            let target = match (s.icon.as_str(), k) {
                ("" | crate::cfg::ORIGINAL, Some(k)) => known_icon(k),
                ("" | crate::cfg::ORIGINAL, None) => s.target.clone(),
                (own, _) => crate::icons::own(own),
            };
            let px = (size * self.gfx.scale).round().max(1.0) as u32;
            let b = rc(r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0, size, size);
            // a picture of one's own that is gone: the usual one
            let mut i = self.icons.get(&target, px);
            if i.is_none() && !matches!(s.icon.as_str(), "" | crate::cfg::ORIGINAL) && self.icons.missing(&target, px) {
                let usual = k.map_or(s.target.clone(), known_icon);
                i = if usual.is_empty() || web { None } else { self.icons.get(&usual, px) };
            }
            // without a picture (yet) the sign tells what it is
            return match (i, k.map(|k| k.glyph).or(web.then_some('\u{E774}'))) {
                (Some(i), _) => self.gfx.image(&i, b, alpha),
                (None, Some(g)) => self.gfx.glyph(g, r, (size * 0.8).round().max(15.0), t.text.a(alpha)),
                (None, None) => self.gfx.round(b.inset(size * 0.12, size * 0.12), size * 0.2, t.text.a(0.08)),
            };
        };
        let form = if t.high { Form::Plain } else { s.form.unwrap_or(self.cfg.side_form) };
        let c = match (s.color, self.cfg.side_tone) {
            _ if t.high => t.text,
            (Some(c), _) => hex(c),
            (None, SideTone::Text) => t.text,
            (None, SideTone::Accent) => t.link,
            (None, SideTone::Colourful) => hex(crate::signs::colour_of(&s.target)),
            (None, SideTone::Custom) => hex(self.cfg.side_color),
        };
        let gs = (size * 0.8).round().max(if size < 18.0 { 13.0 } else { 15.0 });
        let d = (size + 11.0).min(r.h).min(38.0);
        let b = rc(self.gfx.snap(r.x + (r.w - d) / 2.0), self.gfx.snap(r.y + (r.h - d) / 2.0), d, d);
        // (a thin sign needs less contrast than text)
        let seen = |on: Color| ui::readable(c, on, 3.0);
        match form {
            Form::Plain => self.gfx.glyph(g, r, gs, seen(t.hard).a(alpha)),
            Form::Tint => {
                self.gfx.round(b, d * 0.26, c.a(0.24 * alpha));
                self.gfx.glyph(g, b, (gs * 0.94).round(), seen(t.hard.mix(c, 0.24)).a(alpha));
            }
            Form::Tile | Form::Circle => {
                self.gfx.round(b, if form == Form::Tile { d * 0.26 } else { d / 2.0 }, c.a(alpha));
                self.gfx.glyph(g, b, (gs * 0.94).round(), crate::signs::on(c).a(alpha));
            }
        }
    }

    fn draw_cell(&mut self, i: usize, r: Rect, t: &Theme) {
        let c = self.menu.cells[i].clone();
        let on = self.menu.active == Some(Spot::Cell(i)) && self.menu.drag.is_none();
        let pressed = on && self.menu.down.is_some_and(|d| d.0 == Spot::Cell(i));
        let rad = if self.cfg.corner == Corner::Square { 0.0 } else { 6.0 };
        let gone = self.menu.drag.as_ref().is_some_and(|d| d.cell == i);
        let ink = if gone { t.text.a(0.35) } else { t.text };
        let onto = self.menu.drag.as_ref().is_some_and(|d| matches!((d.to, &c.what), (Some(Drop::Onto(a)), What::App(_, Some(b)) | What::Stack(b)) if a == *b));
        // an open folder among tiles has its name in the headline as well
        let twice = c.kind == Kind::Tile && matches!(c.what, What::Stack(a) if self.menu.stack == Some(a));
        let renaming = !twice && self.menu.rename.as_ref().is_some_and(|x| x.0 == c.what);
        match c.kind {
            Kind::Line => {
                if r.w > r.h {
                    self.gfx.hair(r.x + 6.0, r.y + r.h / 2.0, r.w - 12.0, t.line.a(0.2));
                } else {
                    let x = self.gfx.snap(r.x + r.w / 2.0);
                    self.gfx.fill(rc(x, r.y + 8.0, self.gfx.px(), r.h - 16.0), t.line.a(0.2));
                }
            }
            Kind::Hint => self.gfx.text(&c.label, r.inset(10.0, 10.0), f(12.5).wrap(), t.text2, Al::C),
            Kind::Head => {
                let b = rc(r.x + 10.0, r.bottom() - 26.0, r.w - 20.0, 24.0);
                let closed = !c.sub.is_empty();
                if on {
                    self.plate(b.inset(-6.0, 0.0), rad, on, pressed, t);
                }
                if renaming {
                    self.draw_rename(b, f(12.0).semi(), t);
                } else {
                    self.gfx.text(&c.label, rc(b.x, b.y, b.w - 40.0, b.h), f(12.0).semi(), t.text2, Al::L);
                    if closed || on {
                        let g = if closed { '\u{E70D}' } else { '\u{E70E}' };
                        self.gfx.glyph(g, rc(b.right() - 18.0, b.y, 18.0, b.h), 9.0, t.text2);
                        self.gfx.text(&c.sub, rc(b.right() - 60.0, b.y, 38.0, b.h), f(11.0), t.text2, Al::R);
                    }
                }
            }
            Kind::Frame => {
                self.gfx.round(r, rad.max(2.0) * 1.4, t.text.a(0.055));
                self.gfx.frame(r, rad.max(2.0) * 1.4, t.line.a(0.12), self.gfx.px());
            }
            Kind::Link => {
                self.plate(r, rad, on, pressed, t);
                self.gfx.text(&c.label, r, f(12.0), t.text2, Al::C);
            }
            Kind::Tab => {
                let now = matches!(c.what, What::Page(p) if p == self.page());
                if now || on {
                    self.gfx.round(r, rad, if now && on { t.press } else { t.hover });
                }
                if on && self.menu.by_key {
                    self.gfx.frame(r, rad, t.link.a(0.9), 1.5);
                }
                if renaming {
                    self.draw_rename(rc(r.x + 8.0, r.y + 4.0, r.w - 16.0, r.h - 8.0), f(12.5), t);
                } else {
                    self.gfx.text(&c.label, rc(r.x + 5.0, r.y, r.w - 10.0, r.h), if now { f(12.5).semi() } else { f(12.5) }, if now { t.text } else { t.text2 }, Al::C);
                }
                if now {
                    self.gfx.round(rc(r.x + r.w / 2.0 - 9.0, r.bottom() - 3.0, 18.0, 2.5), 1.2, t.link);
                }
            }
            Kind::Sign => {
                self.plate(r.inset(1.0, 2.0), rad.min(5.0), on, pressed, t);
                let g = match c.what {
                    What::Month(d) if d < 0 => '\u{E76B}',
                    What::Month(_) => '\u{E76C}',
                    What::Music(Key::Back) => '\u{E892}',
                    What::Music(Key::Next) => '\u{E893}',
                    What::Music(Key::Toggle) => if self.song().is_some_and(|s| s.playing) { '\u{E769}' } else { '\u{E768}' },
                    _ => '\u{E710}',
                };
                let (size, ink) = if matches!(c.what, What::Music(_)) { (15.0, t.text) } else { (10.0, t.text2) };
                self.gfx.glyph(g, r, size, ink);
            }
            Kind::Card => {
                if let What::Widget(w) = c.what {
                    self.draw_widget(w, r, on, t);
                    if on && self.menu.by_key {
                        self.gfx.frame(r, rad, t.link.a(0.9), 1.5);
                    }
                }
            }
            Kind::Drive => {
                if let What::Place(d) = &c.what {
                    self.draw_drive(d, r, on, t);
                }
            }
            Kind::Icon => {
                let b = r.inset(((r.w - 36.0) / 2.0).max(1.0), ((r.h - 34.0) / 2.0).max(1.0));
                self.plate(b, rad, on, pressed, t);
                if let What::Rest(_) = c.what {
                    self.gfx.glyph('\u{E712}', b, 16.0, t.text);
                }
                if let What::Side(n) = c.what {
                    if let Some(s) = self.bar().get(n).cloned() {
                        self.draw_side(&s, b, self.cfg.side_size as f32, if gone { 0.35 } else { 1.0 }, t);
                    }
                }
            }
            Kind::Tile => {
                let b = r.inset(2.0, 2.0);
                if self.cfg.layout == Layout::Tiles {
                    self.gfx.round(b, rad, if t.dark { hex(0xFFFFFF).a(0.055) } else { hex(0xFFFFFF).a(0.5) });
                }
                self.plate(b, rad, on, pressed, t);
                let size = self.cfg.icon.max(32) as f32;
                let top = b.y + if self.cfg.layout == Layout::Tiles { 10.0 } else { 9.0 };
                if onto {
                    self.gfx.round(b, rad, t.press);
                    self.gfx.frame(b, rad, t.link, 1.8);
                }
                self.draw_pin(&c, rc(b.x, top, b.w, size), size, t);
                let lr = rc(b.x + 4.0, top + size + 5.0, b.w - 8.0, 34.0);
                if renaming {
                    self.draw_rename(rc(lr.x, lr.y, lr.w, 20.0), f(12.0), t);
                } else {
                    self.gfx.text(&c.label, lr, f(12.0).wrap(), ink, Al::C);
                }
                if c.new {
                    self.gfx.dot(b.right() - 12.0, b.y + 12.0, 3.5, t.link);
                }
            }
            Kind::Row => {
                let b = r.inset(0.0, 1.0);
                self.plate(b, rad, on, pressed, t);
                if onto {
                    self.gfx.round(b, rad, t.press);
                    self.gfx.frame(b, rad, t.link, 1.8);
                }
                let icon = if matches!(c.what, What::Side(_)) { self.cfg.side_size as f32 - 2.0 } else { self.cfg.icon as f32 };
                let x = b.x + 9.0 + if c.indent { 22.0 } else { 0.0 };
                let ir = rc(x, b.y, icon, b.h);
                match &c.what {
                    What::App(..) | What::Stack(_) => self.draw_pin(&c, ir, icon, t),
                    What::Hit(Hit::App(a) | Hit::Window(_, _, a)) => self.draw_icon(a, ir, icon, t),
                    What::Side(n) => {
                        if let Some(s) = self.bar().get(*n).cloned() {
                            self.draw_side(&s, ir, icon, if gone { 0.35 } else { 1.0 }, t);
                        }
                    }
                    What::Folder(_) => self.gfx.glyph('\u{E8B7}', ir, icon * 0.78, t.text2),
                    What::Hit(h) => {
                        let g = match h {
                            Hit::Setting(_) => '\u{E713}',
                            Hit::Task(_) => '\u{E9E9}',
                            Hit::Sum(_) => '\u{E8EF}',
                            Hit::Install(..) => '\u{E896}',
                            Hit::Command(..) => '\u{E756}',
                            Hit::Later(..) => '\u{E916}',
                            Hit::Scene(_) => '\u{E768}',
                            Hit::Fill(s) if !s.starts_with('!') => '\u{E916}',
                            Hit::Web | Hit::Site(_) | Hit::Fill(_) => '\u{E774}',
                            _ => ' ',
                        };
                        if let Hit::File(p, _) = h {
                            self.draw_icon(p, ir, icon, t);
                        } else {
                            self.gfx.glyph(g, ir, icon * 0.76, if matches!(h, Hit::Install(..)) { t.link } else { t.text2 });
                        }
                    }
                    _ => {}
                }
                let arrow = on && self.cfg.row_arrow && has_arrow(&c);
                let folder = matches!(c.what, What::Folder(_) | What::Stack(_));
                let menu = matches!(c.what, What::Side(n) if self.bar().get(n).is_some_and(|s| s.menu));
                let tx = x + icon + 12.0;
                let tw = b.right() - tx - if arrow || folder || menu || matches!(c.what, What::Hit(Hit::Window(..))) { 34.0 } else if c.new { 24.0 } else { 10.0 };
                if renaming {
                    self.draw_rename(rc(tx, b.y + 2.0, tw, b.h - 4.0), f(13.0), t);
                } else if c.sub.is_empty() {
                    self.gfx.text(&c.label, rc(tx, b.y, tw, b.h), f(13.0), ink, Al::L);
                } else {
                    let m = b.y + b.h / 2.0;
                    self.gfx.text(&c.label, rc(tx, m - 18.0, tw, 19.0), f(13.0), ink, Al::L);
                    self.gfx.text(&c.sub, rc(tx, m, tw, 16.0), f(11.0), t.text2, Al::L);
                }
                if matches!(c.what, What::Hit(Hit::Window(..))) {
                    self.gfx.glyph('\u{E8A7}', rc(b.right() - 34.0, b.y, 28.0, b.h), 12.0, t.text2);
                }
                if arrow || menu {
                    self.gfx.glyph('\u{E76C}', rc(b.right() - 34.0, b.y, 28.0, b.h), 11.0, t.text2);
                } else if folder {
                    let open = matches!(&c.what, What::Folder(n) if self.menu.open.contains(n)) || matches!(&c.what, What::Stack(a) if self.menu.stack == Some(*a));
                    self.gfx.glyph(if open { '\u{E70E}' } else { '\u{E70D}' }, rc(b.right() - 34.0, b.y, 28.0, b.h), 10.0, t.text2);
                }
                if c.new && !arrow && !folder {
                    self.gfx.dot(b.right() - 14.0, b.y + b.h / 2.0, 3.5, t.link);
                }
            }
        }
    }

    /// The icon somebody chose; if there is none or it is gone, the one of the program.
    fn draw_own(&mut self, icon: &str, target: &str, r: Rect, size: f32, t: &Theme) {
        let own = crate::icons::own(icon);
        if icon.is_empty() || self.icons.missing(&own, (size * self.gfx.scale).round().max(1.0) as u32) {
            self.draw_icon(target, r, size, t);
        } else {
            self.draw_icon(&own, r, size, t);
        }
    }
    /// The icon of a pin: its own one, that of its program, or the first four of a folder.
    fn draw_pin(&mut self, c: &Cell, r: Rect, size: f32, t: &Theme) {
        match &c.what {
            What::App(a, _) => {
                self.draw_own(&c.icon, a, r, size, t);
            }
            What::Stack(a) => {
                let b = rc(r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0, size, size);
                self.gfx.round(b, size * 0.24, t.text.a(0.14));
                let v: Vec<(String, String)> = self.cfg.at(*a).map(|p| p.items.iter().take(4).map(|q| (q.icon.clone(), q.target.clone())).collect()).unwrap_or_default();
                let (k, gap) = ((size * 0.36).floor(), size * 0.08);
                let off = (size - 2.0 * k - gap) / 2.0;
                for (i, s) in v.iter().enumerate() {
                    self.draw_own(&s.0, &s.1, rc(b.x + off + (i % 2) as f32 * (k + gap), b.y + off + (i / 2) as f32 * (k + gap), k, k), k, t);
                }
            }
            _ => {}
        }
    }

    fn plate(&mut self, b: Rect, rad: f32, on: bool, pressed: bool, t: &Theme) {
        if on {
            self.gfx.round(b, rad, if pressed { t.press } else { t.hover });
            if self.menu.by_key || t.high {
                self.gfx.frame(b, rad, if t.high { t.accent } else { t.link.a(0.9) }, if t.high { 2.0 } else { 1.5 });
            }
        }
    }

    pub fn draw_rename(&mut self, r: Rect, k: crate::gfx::Fnt, t: &Theme) {
        self.gfx.round(r.inset(-4.0, 0.0), 4.0, t.field);
        self.gfx.frame(r.inset(-4.0, 0.0), 4.0, t.link, 1.0);
        if let Some((_, fl)) = self.menu.rename.clone() {
            fl.draw(&mut self.gfx, r, k, t, true);
        }
    }

    fn draw_buttons(&mut self, t: &Theme) {
        let rad = if self.cfg.corner == Corner::Square { 0.0 } else { 6.0 };
        let m = (self.menu.power, self.menu.more, self.menu.all, self.menu.user);
        let state = |a: &App, s: Spot| (a.menu.active == Some(s), a.menu.down.is_some_and(|d| d.0 == s));
        // power
        let (on, dn) = state(self, Spot::Power);
        if m.0.w > 0.0 && self.cfg.layout == Layout::Columns {
            let label = power_name(if self.cfg.power == PowerDo::Menu { PowerDo::Shutdown } else { self.cfg.power });
            let label = if self.cfg.power == PowerDo::Menu { tr("Ein/Aus", "Power") } else { label };
            self.plate(m.0, rad, on, dn, t);
            self.gfx.glyph(power_glyph(self.cfg.power), rc(m.0.x + 6.0, m.0.y, 24.0, m.0.h), 15.0, t.text);
            self.gfx.text(label, rc(m.0.x + 39.0, m.0.y, m.0.w - 42.0, m.0.h), f(13.0), t.text, Al::L);
            let (on, dn) = state(self, Spot::More);
            self.plate(m.1, rad, on, dn, t);
            self.gfx.glyph('\u{E76C}', m.1, 10.0, t.text2);
        } else {
            let b = rc(m.0.x + (m.0.w - 36.0) / 2.0, m.0.y + (m.0.h - 36.0) / 2.0, 36.0, 36.0);
            if m.0.w > 60.0 {
                self.named_button(m.0, power_glyph(self.cfg.power), &self.spot_name(Spot::Power), (on, dn), t);
            } else if m.0.w > 0.0 {
                self.plate(b, rad, on, dn, t);
                self.gfx.glyph(power_glyph(self.cfg.power), b, 17.0, t.text);
            }
        }
        // a new version of this program
        let u = self.menu.update;
        if u.w > 0.0 {
            let (on, dn) = state(self, Spot::Update);
            let wide = u.w > 60.0;
            let column = matches!(self.cfg.layout, Layout::Columns | Layout::Slim | Layout::Tiles);
            let b = if wide && column { u } else { rc(u.x, u.y + (u.h - 34.0) / 2.0, u.w, 34.0) };
            let b = if wide { b } else { rc(b.x + (b.w - 36.0) / 2.0, b.y, 36.0, b.h) };
            if wide && !column && !on {
                self.gfx.round(b, rad, t.hover);
            }
            self.plate(b, rad, on, dn || wide && !column, t);
            let i = rc(b.x + 9.0, b.y + (b.h - 18.0) / 2.0, 18.0, 18.0);
            if self.menu.later.is_empty() {
                let logo = crate::symbol::logo((i.w * self.gfx.scale).round() as u32);
                self.gfx.image(&logo, i, 1.0);
                self.gfx.dot(i.right() + 0.5, i.y, 4.0, t.link);
            } else {
                self.gfx.glyph('\u{E916}', i, 16.0, t.link);
            }
            if wide {
                let s = self.badge_label();
                self.gfx.text(&s, rc(b.x + 39.0, b.y, b.w - 42.0, b.h), f(if column { 13.0 } else { 12.5 }), t.text, Al::L);
            }
        }
        // all programs
        if m.2.w > 0.0 {
            let (on, dn) = state(self, Spot::All);
            let back = self.menu.view == View::All;
            let g = if back { '\u{E72B}' } else { '\u{E71D}' };
            let label = if back { tr("Zurück", "Back") } else { tr("Alle Programme", "All programs") };
            match self.cfg.layout {
                Layout::Columns => {
                    self.gfx.hair(m.2.x + 6.0, m.2.y, m.2.w - 12.0, t.line);
                    let b = rc(m.2.x, m.2.y + 3.0, m.2.w, m.2.h - 3.0);
                    self.plate(b, rad, on, dn, t);
                    self.gfx.glyph(g, rc(b.x + 9.0, b.y, 24.0, b.h), 13.0, t.text2);
                    self.gfx.text(label, rc(b.x + 45.0, b.y, b.w - 50.0, b.h), f(13.0), t.text, Al::L);
                }
                Layout::Grid | Layout::Hub => {
                    if !self.searching() {
                        self.gfx.round(m.2, 6.0, if on { t.press } else { t.hover });
                        self.gfx.text(if back { label } else if self.menu.panes[TABS].r.w > 0.0 { tr("Programme", "Programs") } else { tr("Alle", "All") }, rc(m.2.x + 12.0, m.2.y, m.2.w - 38.0, m.2.h), f(12.0), t.text, Al::C);
                        self.gfx.glyph(if back { '\u{E76B}' } else { '\u{E76C}' }, rc(m.2.right() - 26.0, m.2.y, 20.0, m.2.h), 9.0, t.text2);
                    }
                }
                _ if m.2.w > 60.0 => self.named_button(m.2, g, label, (on, dn), t),
                _ => {
                    let b = rc(m.2.x + (m.2.w - 36.0) / 2.0, m.2.y + (m.2.h - 34.0) / 2.0, 36.0, 34.0);
                    self.plate(b, rad, on, dn, t);
                    self.gfx.glyph(g, b, 16.0, t.text);
                }
            }
        }
        if matches!(self.cfg.layout, Layout::Grid | Layout::Hub) && self.menu.panes[TABS].r.w == 0.0 {
            let y = self.menu.title;
            let s = if self.searching() {
                tr("Ergebnisse", "Results")
            } else if self.menu.view == View::All {
                tr("Alle Programme", "All programs")
            } else if self.cfg.most_used {
                ""
            } else {
                match self.cfg.pins.first() {
                    Some(g) if !g.name.is_empty() || g.closed || self.is_scene(0) => "",
                    None => tr("Alle Programme", "All programs"),
                    _ => tr("Angeheftet", "Pinned"),
                }
            };
            self.gfx.text(s, rc(self.menu.panes[0].r.x + 10.0, y, 260.0, 28.0), f(14.0).semi(), t.text, Al::L);
        }
        if self.cfg.layout == Layout::Hub {
            let n = self.clock();
            if self.cfg.hub.contains(&Widget::Clock) {
                let x = self.menu.panes[0].r.right() - 206.0;
                self.gfx.text(&n.time, rc(x, 14.0, 200.0, 54.0), f(34.0).semi(), t.text, Al::R);
            }
            if m.3.w > 0.0 {
                let (on, dn) = state(self, Spot::User);
                self.plate(m.3, rad, on, dn, t);
                self.draw_face(rc(m.3.x + 6.0, m.3.y + 6.0, 48.0, 48.0), t);
                let first = self.user.name.split_whitespace().next().unwrap_or("").to_string();
                let s = format!("{}{}{first}", crate::widgets::greeting(n.hour), if first.is_empty() { "" } else { ", " });
                let (x, w) = (m.3.x + 68.0, m.3.w - 72.0);
                self.gfx.text(&s, rc(x, m.3.y + 8.0, w, 24.0), f(16.0).semi(), t.text, Al::L);
                self.gfx.text(&crate::widgets::long_date(n.date, false), rc(x, m.3.y + 32.0, w, 18.0), f(12.5), t.text2, Al::L);
            }
        } else if m.3.w > 0.0 {
            let (on, dn) = state(self, Spot::User);
            self.plate(m.3, rad, on, dn, t);
            let d = (m.3.h - 12.0).min(36.0);
            let pr = rc(m.3.x + 6.0, m.3.y + (m.3.h - d) / 2.0, d, d);
            self.draw_face(pr, t);
            let n = self.user.name.clone();
            self.gfx.text(&n, rc(pr.right() + 10.0, m.3.y, m.3.right() - pr.right() - 14.0, m.3.h), f(13.0).semi(), t.text, Al::L);
        }
    }

    /// A button in a side bar that shows names.
    fn named_button(&mut self, r: Rect, g: char, label: &str, (on, down): (bool, bool), t: &Theme) {
        let size = self.cfg.side_size as f32 - 2.0;
        self.plate(rc(r.x, r.y + 1.0, r.w, r.h - 2.0), if self.cfg.corner == Corner::Square { 0.0 } else { 6.0 }, on, down, t);
        self.gfx.glyph(g, rc(r.x + 9.0, r.y, size, r.h), (size * 0.8).round().max(15.0), t.text);
        self.gfx.text(label, rc(r.x + size + 21.0, r.y, r.w - size - 26.0, r.h), f(13.0), t.text, Al::L);
    }
    /// The picture of the account, or its first letter.
    fn draw_face(&mut self, r: Rect, t: &Theme) {
        let d = r.w;
        match self.user.picture.clone() {
            Some(p) => {
                // brought to its size once, smoothly
                let n = (d * self.gfx.scale).round() as u32;
                let i = match self.user.small.take().filter(|i| i.w == n) {
                    Some(i) => i,
                    None => std::sync::Arc::new(crate::symbol::from_picture(&p, 0, n)),
                };
                self.gfx.image_round(&i, r, d / 2.0, 1.0);
                self.user.small = Some(i);
            }
            None => {
                self.gfx.dot(r.x + d / 2.0, r.y + d / 2.0, d / 2.0, t.accent);
                let c: String = self.user.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                self.gfx.text(&c, r, f(d * 0.45).semi(), t.on_accent, Al::C);
            }
        }
    }

    fn draw_drag(&mut self, t: &Theme) {
        let Some(d) = &self.menu.drag else { return };
        let (mark, to, x, y, cell) = (d.mark, d.to, d.x, d.y, d.cell);
        if to.is_some_and(|d| !matches!(d, Drop::Onto(_))) {
            self.gfx.round(mark, 1.0, t.link);
        }
        let Some(c) = self.menu.cells.get(cell).cloned() else { return };
        if let What::Side(n) = c.what {
            if let Some(s) = self.bar().get(n).cloned() {
                let b = rc((x + 8.0).min(self.menu.w - 44.0).max(4.0), (y + 6.0).min(self.menu.hgt - 44.0).max(4.0), 40.0, 40.0);
                self.gfx.round(b, 7.0, t.card.a(0.96));
                self.gfx.frame(b, 7.0, t.link.a(0.7), 1.0);
                self.draw_side(&s, b, self.cfg.side_size as f32, 1.0, t);
            }
        }
        if matches!(c.what, What::App(..) | What::Stack(_)) {
            let size = self.cfg.icon as f32;
            let w = (self.gfx.width(&c.label, f(12.5)) + size + 34.0).min(220.0);
            let b = rc((x + 10.0).min(self.menu.w - w - 4.0).max(4.0), (y + 8.0).min(self.menu.hgt - size - 18.0), w, size + 12.0);
            self.gfx.round(b, 7.0, t.card.a(0.96));
            self.gfx.frame(b, 7.0, t.link.a(0.7), 1.0);
            self.draw_pin(&c, rc(b.x + 8.0, b.y, size, b.h), size, t);
            self.gfx.text(&c.label, rc(b.x + size + 17.0, b.y, w - size - 26.0, b.h), f(12.5), t.text, Al::L);
        }
    }

    /// Name of the entry under the pointer where only its icon is shown.
    fn draw_tip(&mut self, t: &Theme) {
        if self.popup.shown || self.menu.drag.is_some() {
            return;
        }
        let Some(s) = self.menu.active else { return };
        let label = match s {
            Spot::Cell(i) => match self.menu.cells.get(i) {
                Some(c) if c.kind == Kind::Icon => match c.what {
                    What::Side(n) if self.bar().get(n).is_some_and(as_admin) => format!("{} · {}", c.label, tr("Administrator", "administrator")),
                    _ => c.label.clone(),
                },
                _ => return,
            },
            Spot::Power if self.menu.power.w < 60.0 => (if self.cfg.power == PowerDo::Menu { tr("Ein/Aus", "Power") } else { power_name(self.cfg.power) }).into(),
            Spot::Update if self.menu.update.w < 60.0 => self.spot_name(s),
            Spot::All if self.menu.all.w < 60.0 => (if self.menu.view == View::All { tr("Zurück", "Back") } else { tr("Alle Programme", "All programs") }).into(),
            _ => return,
        };
        #[cfg(test)]
        {
            self.gfx.marks.borrow_mut().over = true;
        }
        let r = self.spot_rect(s);
        let w = (self.gfx.width(&label, f(12.0)) + 20.0).min(self.menu.w - 60.0);
        let h = 26.0;
        let b = match self.cfg.layout {
            Layout::Slim => rc((r.x - w - 4.0).max(4.0), r.y + (r.h - h) / 2.0, w, h),
            Layout::Tiles => rc(r.right() + 8.0, r.y + (r.h - h) / 2.0, w, h),
            _ => rc((r.x + r.w / 2.0 - w / 2.0).clamp(6.0, self.menu.w - w - 6.0), r.y - h - 5.0, w, h),
        };
        self.gfx.round(b, 6.0, if t.dark { hex(0x0C0D10) } else { hex(0x2A2C31) }.a(0.94));
        self.gfx.text(&label, b.inset(9.0, 0.0), f(12.0), hex(0xFFFFFF), Al::C);
    }
}

#[allow(non_upper_case_globals)]
pub const WM_MOUSELEAVE_: u32 = windows::Win32::UI::Controls::WM_MOUSELEAVE;

/// What the keyboard goes to. Of the headlines only those that hide something.
pub fn selectable(c: &Cell) -> bool {
    match c.kind {
        Kind::Head => !c.sub.is_empty(),
        Kind::Line | Kind::Hint | Kind::Frame => false,
        Kind::Card => matches!(c.what, What::Widget(Widget::System | Widget::Battery | Widget::Note | Widget::Countdown)),
        _ => true,
    }
}
/// Files that can be started as administrator.
fn runs(p: &str) -> bool {
    let p = p.to_ascii_lowercase();
    [".exe", ".lnk", ".msi", ".bat", ".cmd", ".msc"].iter().any(|e| p.ends_with(e))
}
/// Entries of the side bar that can always start as administrator: programs, no places, web sites or documents.
pub fn can_admin(t: &str) -> bool {
    match known::find(t) {
        Some(k) => matches!(k.open, known::Open::Run(f, _) if f != "explorer.exe" && (f.ends_with(".exe") || f.ends_with(".msc"))),
        None => web_address(t).is_none() && (crate::apps::is_packaged(t) || runs(t)),
    }
}
pub fn as_admin(s: &Side) -> bool {
    s.admin && can_admin(&s.target)
}
fn quoted(a: &str, b: &str) -> String {
    format!("{a} {}{b}{}", tr("„", "“"), tr("“", "”"))
}
fn clickable(c: &Cell) -> bool {
    selectable(c) || (c.kind == Kind::Head && matches!(c.what, What::Group(_) | What::Stack(_)))
}
pub fn when_names() -> [(When, &'static str); 6] {
    [
        (When::Never, tr("Nur von Hand zeigen", "Show only by hand")),
        (When::Work, tr("Mo–Fr 8–17 Uhr zuerst", "First Mon–Fri, 8 am–5 pm")),
        (When::Evening, tr("17–22 Uhr zuerst", "First 5–10 pm")),
        (When::Weekend, tr("Am Wochenende zuerst", "First at the weekend")),
        (When::Morning, tr("5–10 Uhr zuerst", "First 5–10 am")),
        (When::Night, tr("22–5 Uhr zuerst", "First 10 pm–5 am")),
    ]
}
/// The page meant for this hour.
pub fn page_for(pages: &[Page], hour: u32, weekday: u32) -> Option<u32> {
    let fits = |w: When| match w {
        When::Never => false,
        When::Work => weekday < 5 && (8..17).contains(&hour),
        When::Evening => (17..22).contains(&hour),
        When::Weekend => weekday >= 5,
        When::Morning => (5..10).contains(&hour),
        When::Night => !(5..22).contains(&hour),
    };
    pages.iter().find(|p| fits(p.when)).map(|p| p.id)
}
/// The page the menu opens with: the one meant for this hour (told apart), else the one used last.
pub fn opening_page(c: &Config, last: u32, hour: u32, weekday: u32) -> (Option<u32>, u32) {
    let meant = page_for(&c.pages, hour, weekday);
    (meant, meant.unwrap_or(if c.last_page { last } else { 0 }))
}
/// The same for right now; the search bar has no pages.
pub fn landing(c: &Config, last: u32) -> u32 {
    let n = crate::widgets::now();
    if c.layout == Layout::Compact { 0 } else { opening_page(c, last, n.hour, crate::widgets::weekday(n.date)).1 }
}
fn has_arrow(c: &Cell) -> bool {
    c.kind == Kind::Row && matches!(c.what, What::App(..) | What::Hit(Hit::App(_) | Hit::File(..)))
}

/// More than this many programs at once are a mistake, not a wish.
pub const MANY: usize = 15;
/// The part after "https://" of a web address.
pub fn web_address(t: &str) -> Option<&str> {
    let i = if t.get(..8).is_some_and(|x| x.eq_ignore_ascii_case("https://")) { 8 } else if t.get(..7).is_some_and(|x| x.eq_ignore_ascii_case("http://")) { 7 } else { return None };
    Some(&t[i..]).filter(|r| !r.is_empty())
}
/// The file whose icon stands for a place or tool of Windows.
pub fn known_icon(k: &known::Known) -> String {
    // the programs of Windows stay where they are; asked for with every picture drawn
    static SEEN: std::sync::Mutex<Vec<(&str, String)>> = std::sync::Mutex::new(Vec::new());
    if matches!(k.open, known::Open::Run(..)) {
        let mut v = SEEN.lock().unwrap();
        if let Some(s) = v.iter().find(|s| s.0 == k.key) {
            return s.1.clone();
        }
        let p = icon_path(k);
        v.push((k.key, p.clone()));
        return p;
    }
    icon_path(k)
}
fn icon_path(k: &known::Known) -> String {
    match &k.open {
        // (without one its sign is shown)
        known::Open::Folder(_) => k.folder().map(|p| p.to_string_lossy().into_owned()).filter(|p| util::is_remote(p) || std::path::Path::new(p).exists()).unwrap_or_default(),
        known::Open::Run(f, _) => ["%windir%\\", "%windir%\\System32\\", "%windir%\\System32\\WindowsPowerShell\\v1.0\\", "%localappdata%\\Microsoft\\WindowsApps\\"]
            .iter()
            .map(|d| util::expand(&format!("{d}{f}")))
            .find(|p| std::fs::symlink_metadata(p).is_ok())
            .unwrap_or_default(),
    }
}
pub fn power_name(p: PowerDo) -> &'static str {
    match p {
        PowerDo::Menu => tr("Auswahl zeigen", "Show choices"),
        PowerDo::Shutdown => tr("Herunterfahren", "Shut down"),
        PowerDo::Restart => tr("Neu starten", "Restart"),
        PowerDo::Sleep => tr("Energie sparen", "Sleep"),
        PowerDo::Hibernate => tr("Ruhezustand", "Hibernate"),
        PowerDo::Lock => tr("Sperren", "Lock"),
        PowerDo::SignOut => tr("Abmelden", "Sign out"),
    }
}
pub fn power_glyph(p: PowerDo) -> char {
    match p {
        PowerDo::Menu | PowerDo::Shutdown => '\u{E7E8}',
        PowerDo::Restart => '\u{E777}',
        PowerDo::Sleep => '\u{E708}',
        PowerDo::Hibernate => '\u{E823}',
        PowerDo::Lock => '\u{E72E}',
        PowerDo::SignOut => '\u{F3B1}',
    }
}
pub fn power_items(c: &Config) -> Vec<Item> {
    let v = power_all(&c.power_hide);
    // a list with nothing in it helps nobody
    if v.is_empty() { power_all(&[]) } else { v }
}
fn power_all(hide: &[PowerDo]) -> Vec<Item> {
    let can = launch::can();
    let i = |p: PowerDo| Item::new(power_glyph(p), power_name(p), Act::Power(p, false));
    let there = |p: &PowerDo| !hide.contains(p) && (*p != PowerDo::Sleep || can.sleep) && (*p != PowerDo::Hibernate || can.hibernate);
    let group = |v: &[PowerDo]| v.iter().filter(|p| there(p)).map(|p| i(*p)).collect::<Vec<_>>();
    let mut v = group(&[PowerDo::Lock, PowerDo::SignOut]);
    let mut add = |mut g: Vec<Item>| {
        if let Some(x) = g.first_mut() {
            x.sep = true;
        }
        v.append(&mut g);
    };
    add(group(&[PowerDo::Sleep, PowerDo::Hibernate]));
    if can.updates {
        let with = |p: PowerDo, n| there(&p).then(|| Item::new('\u{E895}', n, Act::Power(p, true)));
        add([with(PowerDo::Restart, tr("Aktualisieren und neu starten", "Update and restart")), with(PowerDo::Shutdown, tr("Aktualisieren und herunterfahren", "Update and shut down"))].into_iter().flatten().collect());
    }
    add(group(&[PowerDo::Restart, PowerDo::Shutdown]));
    v
}
