//! Settings (config.json) and usage counters (state.json).

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::symbol::Style;
use crate::util;

macro_rules! choice {
    ($name:ident { $($v:ident),+ } $def:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name { $($v),+ }
        impl Default for $name { fn default() -> Self { $name::$def } }
        impl $name { #[allow(dead_code)] pub const ALL: &'static [$name] = &[$($name::$v),+]; }
    };
}

choice!(Layout { Slim, Columns, Grid, Tiles, Compact, Hub } Slim);
choice!(Effect { Plain, Blur, Vignette, Gray, Dim } Plain);
choice!(Widget { Clock, System, Battery, Music, Drives, Calendar, Countdown, Note } Clock);
choice!(When { Never, Morning, Work, Evening, Night, Weekend } Never);
choice!(DayNight { Off, Hours, Windows } Off);
choice!(Mode { Auto, Light, Warm, Dark } Auto);
choice!(Glass { Acrylic, Clear, Solid } Acrylic);
choice!(Place { Auto, Left, Center, Screen } Auto);
choice!(Motion { Auto, On, Off } Auto);
choice!(SearchPos { Auto, Top, Bottom } Auto);
choice!(Corner { Round, Small, Square } Round);
choice!(Size { Small, Medium, Large } Medium);
choice!(Tone { Auto, Accent, Custom } Auto);
choice!(Middle { Nothing, AllApps, Settings, TaskManager, Windows } Settings);
choice!(PowerDo { Menu, Shutdown, Restart, Sleep, Hibernate, Lock, SignOut } Menu);
choice!(Lang { Auto, De, En } Auto);
choice!(Updates { Auto, Notify, Off } Notify);
choice!(Form { Plain, Tint, Tile, Circle } Plain);
choice!(SideTone { Text, Accent, Colourful, Custom } Text);
choice!(SidePlace { Auto, Start, Middle, End } Auto);
choice!(SearchBox { Always, Typing } Always);
choice!(Part { Apps, Settings, Install, Files, Web } Apps);
choice!(Engine { DuckDuckGo, Google, Bing, Startpage, Ecosia } DuckDuckGo);

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Pin {
    /// a path, or the app id of a packaged app ("Family!App")
    pub target: String,
    /// own name; empty = the app's
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// own icon: a picture, an icon file or a program
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// a folder of pins; it has no target of its own
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Pin>,
    /// where its window goes when its group is started
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<crate::scene::Room>,
}
impl Pin {
    pub fn is_folder(&self) -> bool {
        self.target.is_empty()
    }
}

/// Where a pin is: group, place in it, and the place inside a folder.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct At {
    pub g: usize,
    pub i: usize,
    pub j: Option<usize>,
}
pub const fn at(g: usize, i: usize) -> At {
    At { g, i, j: None }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Group {
    pub name: String,
    pub items: Vec<Pin>,
    /// folded up to its headline
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    /// ids of the pages it is on; the page "All" shows every group
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<u32>,
}

/// A page (tab) of the pinned area.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Page {
    pub id: u32,
    pub name: String,
    /// when the menu opens on this page by itself
    pub when: When,
    /// a side bar of its own; None: the one all pages share
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<Vec<Side>>,
}
pub const MAX_PAGES: usize = 8;
pub const MAX_SIDE: usize = 40;

/// An own web shortcut: "!key words" opens `url` with the words in place of %s.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Bang {
    pub key: String,
    pub url: String,
}

/// One entry of the side bar: "known:downloads", "-" (line) or a path / app id.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Side {
    pub target: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// a folder that opens as a menu instead of in the Explorer
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub menu: bool,
    /// always started as administrator
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub admin: bool,
    /// a sign of Windows' icon font in place of its own icon
    #[serde(skip_serializing_if = "String::is_empty")]
    pub glyph: String,
    /// own picture: a file, or `ORIGINAL`
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// own colour and form; None = as the whole bar
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form: Option<Form>,
}
/// The coloured icon Windows gives the entry, whatever the bar looks like.
pub const ORIGINAL: &str = "original";
impl Side {
    pub fn is_line(&self) -> bool {
        self.target == "-"
    }
    /// The sign chosen for it.
    pub fn sign(&self) -> Option<char> {
        self.glyph.chars().next()
    }
    pub fn is_own(&self) -> bool {
        !self.glyph.is_empty() || !self.icon.is_empty() || self.color.is_some() || self.form.is_some()
    }
    /// Its icon as at the beginning; the name stays.
    pub fn plain(&mut self) {
        self.glyph.clear();
        self.icon.clear();
        (self.color, self.form) = (None, None);
    }
}
/// The icon font keeps its signs in the private area.
pub fn is_sign(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub layout: Layout,
    pub mode: Mode,
    pub glass: Glass,
    /// how solid the menu is, percent
    pub opacity: u32,
    /// own menu colour, RRGGBB
    pub color: Option<u32>,
    /// own accent; None = Windows
    pub accent: Option<u32>,
    pub picture: String,
    pub picture_strength: u32,
    /// Windows' own wallpaper behind the menu in place of `picture`
    pub wallpaper: bool,
    pub effect: Effect,
    /// second colour: the ground runs from `color` to it
    pub color2: Option<u32>,
    /// own colour of the text, as far as it can be read
    pub ink: Option<u32>,
    pub corner: Corner,
    /// own looks, and two (own or ready) that take turns; the hours in minutes of the day
    pub designs: Vec<crate::designs::Design>,
    pub day_night: DayNight,
    pub day: u32,
    pub night: u32,
    pub day_from: u32,
    pub night_from: u32,
    pub scale: u32,
    pub icon: u32,
    pub rows: u32,
    pub columns: u32,
    pub place: Place,
    pub gap: u32,
    pub motion: Motion,
    pub search_pos: SearchPos,
    pub all_button: bool,
    pub most_used: bool,
    pub mark_new: bool,
    pub show_user: bool,
    pub mono_icons: bool,
    /// which of the fixed parts of the menu are there
    pub side_bar: bool,
    pub power_button: bool,
    pub page_button: bool,
    pub row_arrow: bool,
    pub search_box: SearchBox,
    /// added to the height of a row
    pub row_gap: u32,
    /// percent of the usual width
    pub width: u32,
    /// how the side bar looks
    pub side_form: Form,
    pub side_tone: SideTone,
    pub side_color: u32,
    pub side_size: u32,
    pub side_gap: u32,
    pub side_place: SidePlace,
    pub side_names: bool,
    /// programs left out by the list, and by the search unless told otherwise
    pub hidden: Vec<String>,
    /// (under a new name in the file: up to 1.2.1 it was on for everybody, and hiding seemed to do nothing)
    #[serde(rename = "search_hidden")]
    pub find_hidden: bool,

    pub pins: Vec<Group>,
    pub pages: Vec<Page>,
    pub side: Vec<Side>,

    /// what stands above the list, and what the layout "Hub" shows
    pub widgets: Vec<Widget>,
    pub hub: Vec<Widget>,
    pub note: String,
    pub countdown: String,

    pub find_files: bool,
    pub find_settings: bool,
    pub find_web: bool,
    /// windows open now are found too
    pub find_windows: bool,
    /// programs winget could install
    pub find_install: bool,
    pub engine: Engine,
    /// in which order the groups of hits come, and how many programs
    pub find_order: Vec<Part>,
    pub find_count: u32,
    pub folders: Vec<String>,
    pub bangs: Vec<Bang>,
    /// what is chosen in the search is shown beside the menu
    pub peek: bool,

    pub button: bool,
    pub button_style: Style,
    pub button_picture: String,
    pub button_size: Size,
    pub button_tone: Tone,
    pub button_color: u32,
    pub button_all: bool,

    pub win_key: bool,
    /// own shortcuts that start something
    pub hotkeys: Vec<crate::keys::Hotkey>,
    pub ctrl_esc: bool,
    pub shift_native: bool,
    pub quiet_fullscreen: bool,
    pub middle: Middle,
    pub power: PowerDo,
    /// left out of the choices of the power button
    pub power_hide: Vec<PowerDo>,
    pub power_ask: bool,
    /// a later time can be given
    pub power_later: bool,
    /// the mouse wheel on the start button changes the volume
    pub wheel_volume: bool,
    /// pointing at the start button opens the menu, after so many milliseconds
    pub hover_open: bool,
    pub hover_ms: u32,
    /// the menu opens where it was left: on that page, and in the list of all programs
    pub last_page: bool,
    pub last_view: bool,

    pub lang: Lang,
    pub updates: Updates,
    /// a new version shows itself in the menu
    pub update_hint: bool,
    pub first_done: bool,
}

pub fn side(t: &str) -> Side {
    Side { target: t.into(), ..Default::default() }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            layout: Layout::Slim,
            mode: Mode::Auto,
            glass: Glass::Acrylic,
            opacity: 55,
            color: None,
            accent: None,
            picture: String::new(),
            picture_strength: 40,
            wallpaper: false,
            effect: Effect::Plain,
            color2: None,
            ink: None,
            corner: Corner::Round,
            designs: Vec::new(),
            day_night: DayNight::Off,
            day: 8,
            night: 9,
            day_from: 7 * 60,
            night_from: 19 * 60,
            scale: 100,
            icon: 24,
            rows: 12,
            columns: 6,
            place: Place::Auto,
            gap: 8,
            motion: Motion::Auto,
            search_pos: SearchPos::Auto,
            all_button: true,
            most_used: false,
            mark_new: true,
            show_user: true,
            mono_icons: true,
            side_bar: true,
            power_button: true,
            page_button: true,
            row_arrow: true,
            search_box: SearchBox::Always,
            row_gap: 0,
            width: 100,
            side_form: Form::Plain,
            side_tone: SideTone::Text,
            side_color: 0xF5A550,
            side_size: 20,
            side_gap: 0,
            side_place: SidePlace::Auto,
            side_names: false,
            hidden: Vec::new(),
            find_hidden: false,
            pins: Vec::new(),
            pages: Vec::new(),
            widgets: Vec::new(),
            hub: Widget::ALL.iter().copied().filter(|w| !matches!(w, Widget::Countdown | Widget::Music | Widget::Battery)).collect(),
            note: String::new(),
            countdown: String::new(),
            side: ["known:documents", "known:downloads", "known:pictures", "-", "known:explorer", "known:terminal", "known:control", "known:settings"].map(side).to_vec(),
            find_files: true,
            find_settings: true,
            find_web: true,
            find_windows: true,
            find_install: false,
            engine: Engine::DuckDuckGo,
            find_order: Part::ALL.to_vec(),
            find_count: 8,
            bangs: Vec::new(),
            peek: false,
            folders: ["desktop", "documents", "downloads", "pictures", "music", "videos"].map(|k| format!("known:{k}")).to_vec(),
            button: true,
            button_style: Style::Arrows,
            button_picture: String::new(),
            button_size: Size::Medium,
            button_tone: Tone::Auto,
            button_color: 0xF3A552,
            button_all: true,
            win_key: true,
            hotkeys: Vec::new(),
            ctrl_esc: true,
            shift_native: true,
            quiet_fullscreen: false,
            middle: Middle::Settings,
            power: PowerDo::Menu,
            power_hide: Vec::new(),
            power_ask: false,
            power_later: true,
            wheel_volume: false,
            hover_open: false,
            hover_ms: 400,
            last_page: true,
            last_view: false,
            lang: Lang::Auto,
            updates: Updates::Notify,
            update_hint: true,
            first_done: false,
        }
    }
}

impl Config {
    /// Values out of a hand-edited or damaged file back into what the menu can draw.
    pub fn tidy(&mut self) {
        self.hotkeys.truncate(crate::keys::MAX);
        self.opacity = self.opacity.clamp(10, 100);
        self.picture_strength = self.picture_strength.clamp(5, 100);
        self.scale = self.scale.clamp(80, 200);
        self.icon = self.icon.clamp(16, 48);
        self.rows = self.rows.clamp(6, 24);
        self.columns = self.columns.clamp(3, 10);
        self.gap = self.gap.min(60);
        self.row_gap = self.row_gap.min(20);
        self.width = self.width.clamp(90, 180);
        self.side_size = self.side_size.clamp(16, 28);
        self.side_gap = self.side_gap.min(24);
        self.find_count = self.find_count.clamp(3, 20);
        self.hover_ms = self.hover_ms.clamp(100, 1500);
        let mut seen = Vec::new();
        self.find_order.retain(|p| !seen.contains(p) && { seen.push(*p); true });
        self.find_order.extend(Part::ALL.iter().filter(|p| !seen.contains(p)));
        self.power_hide.retain(|p| *p != PowerDo::Menu);
        self.tidy_designs();
        self.hidden.retain(|t| !t.is_empty());
        let mut ids = Vec::new();
        self.pages.retain(|p| p.id != 0 && !ids.contains(&p.id) && ids.len() < MAX_PAGES && { ids.push(p.id); true });
        for g in &mut self.pins {
            for p in &mut g.items {
                p.room = p.room.take().and_then(|r| r.tidy());
                // a program is no folder, and folders do not lie in folders
                if !p.is_folder() {
                    p.items.clear();
                }
                p.items.retain(|q| !q.is_folder());
                for q in &mut p.items {
                    q.items.clear();
                    q.room = q.room.take().and_then(|r| r.tidy());
                }
            }
            g.items.retain(|p| !p.is_folder() || !p.items.is_empty());
            g.pages.retain(|p| ids.contains(p));
        }
        for v in [&mut self.widgets, &mut self.hub] {
            let mut seen = Vec::new();
            v.retain(|w| !seen.contains(w) && { seen.push(*w); true });
        }
        for b in &mut self.bangs {
            b.key = b.key.trim().trim_start_matches('!').split_whitespace().next().unwrap_or("").to_lowercase();
        }
        self.bangs.truncate(50);
        tidy_bar(&mut self.side);
        self.pages.iter_mut().filter_map(|p| p.side.as_mut()).for_each(tidy_bar);
    }
    /// Has this page a side bar of its own?
    pub fn own_bar(&self, page: u32) -> bool {
        self.pages.iter().any(|p| p.id == page && p.side.is_some())
    }
    /// The side bar of a page: its own, or the one they share (0 and pages that are gone).
    pub fn bar(&self, page: u32) -> &[Side] {
        self.pages.iter().find(|p| p.id == page).and_then(|p| p.side.as_ref()).unwrap_or(&self.side)
    }
    pub fn bar_mut(&mut self, page: u32) -> &mut Vec<Side> {
        bar_in(&mut self.side, &mut self.pages, page)
    }
    /// Every entry of every side bar.
    pub fn all_sides(&self) -> impl Iterator<Item = &Side> {
        self.side.iter().chain(self.pages.iter().filter_map(|p| p.side.as_ref()).flatten())
    }

    pub fn is_hidden(&self, target: &str) -> bool {
        self.hidden.iter().any(|t| t.eq_ignore_ascii_case(target))
    }
    pub fn hide(&mut self, target: &str, on: bool) {
        self.hidden.retain(|t| !t.eq_ignore_ascii_case(target));
        if on {
            self.hidden.push(target.into());
        }
    }
    /// Puts an entry of a side bar before place `to` of the list as it was.
    pub fn move_side(&mut self, page: u32, from: usize, to: usize) -> bool {
        let v = self.bar_mut(page);
        if from >= v.len() || to == from || to == from + 1 {
            return false;
        }
        let s = v.remove(from);
        let to = if to > from { to - 1 } else { to };
        v.insert(to.min(v.len()), s);
        true
    }
    pub fn is_pinned(&self, target: &str) -> bool {
        self.all_pins().any(|p| p.target.eq_ignore_ascii_case(target))
    }
    /// Every pinned program, those in folders too, in the order shown.
    pub fn all_pins(&self) -> impl Iterator<Item = &Pin> {
        self.pins.iter().flat_map(|g| &g.items).flat_map(|p| if p.is_folder() { p.items.iter() } else { std::slice::from_ref(p).iter() })
    }
    pub fn pin(&mut self, target: &str) {
        self.pin_on(target, 0);
    }
    /// Pins to the page with this id; 0 = the first group there is.
    pub fn pin_on(&mut self, target: &str, page: u32) {
        if self.is_pinned(target) {
            return;
        }
        let page = if self.pages.iter().any(|p| p.id == page) { page } else { 0 };
        let g = self.pins.iter().position(|g| page == 0 || g.pages.contains(&page)).unwrap_or_else(|| {
            self.pins.push(Group { pages: if page == 0 { Vec::new() } else { vec![page] }, ..Default::default() });
            self.pins.len() - 1
        });
        self.pins[g].closed = false;
        self.pins[g].items.push(Pin { target: target.into(), ..Default::default() });
    }
    pub fn unpin(&mut self, target: &str) {
        for g in &mut self.pins {
            g.items.iter_mut().for_each(|p| p.items.retain(|q| !q.target.eq_ignore_ascii_case(target)));
            g.items.retain(|p| p.is_folder() || !p.target.eq_ignore_ascii_case(target));
        }
        self.drop_empty();
    }
    /// Takes them out of the pins and out of every side bar.
    pub fn forget(&mut self, targets: &[String]) {
        for t in targets {
            self.unpin(t);
        }
        let mine = |t: &str| targets.iter().any(|x| x.eq_ignore_ascii_case(t));
        self.side.retain(|s| !mine(&s.target));
        for s in self.pages.iter_mut().filter_map(|p| p.side.as_mut()) {
            s.retain(|s| !mine(&s.target));
        }
        self.hotkeys.retain(|h| !mine(&h.target));
    }
    fn drop_empty(&mut self) {
        drop_empty(&mut self.pins);
    }
    pub fn at(&self, a: At) -> Option<&Pin> {
        let p = self.pins.get(a.g)?.items.get(a.i)?;
        match a.j {
            Some(j) => p.items.get(j),
            None => Some(p),
        }
    }
    pub fn at_mut(&mut self, a: At) -> Option<&mut Pin> {
        let p = self.pins.get_mut(a.g)?.items.get_mut(a.i)?;
        match a.j {
            Some(j) => p.items.get_mut(j),
            None => Some(p),
        }
    }
    fn take(&mut self, a: At) -> Option<Pin> {
        self.at(a)?;
        let v = &mut self.pins[a.g].items;
        Some(match a.j {
            Some(j) => v[a.i].items.remove(j),
            None => v.remove(a.i),
        })
    }
    /// Takes the pin at `from` out and puts it before `to` of the list as it was.
    pub fn move_pin(&mut self, from: At, mut to: At) -> bool {
        let Some(p) = self.at(from) else { return false };
        if to.g >= self.pins.len() || from == to {
            return false;
        }
        match to.j {
            // into a folder: only programs, and only where there is one
            Some(_) if p.is_folder() || !self.at(at(to.g, to.i)).is_some_and(|f| f.is_folder()) => return false,
            Some(j) if from.g == to.g && from.i == to.i && from.j.is_some_and(|k| k + 1 == j) => return false,
            None if from.j.is_none() && from.g == to.g && from.i + 1 == to.i => return false,
            _ => {}
        }
        let Some(p) = self.take(from) else { return false };
        if from.g == to.g {
            match (from.j, &mut to.j) {
                (None, _) if from.i < to.i => to.i -= 1,
                (Some(k), Some(j)) if from.i == to.i && k < *j => *j -= 1,
                _ => {}
            }
        }
        let v = &mut self.pins[to.g].items;
        let (v, i) = match to.j {
            Some(j) => (&mut v[to.i].items, j),
            None => (v, to.i),
        };
        let i = i.min(v.len());
        v.insert(i, p);
        self.drop_empty();
        true
    }
    /// Lays a pin onto another one: both share a folder afterwards. Where the folder is.
    pub fn into_folder(&mut self, from: At, onto: At, name: &str) -> Option<At> {
        if from == onto || onto.j.is_some() || self.at(from)?.is_folder() {
            return None;
        }
        let f = self.at_mut(onto)?;
        if !f.is_folder() {
            let first = std::mem::take(f);
            *f = Pin { name: name.into(), items: vec![first], ..Default::default() };
        }
        let n = self.at(onto)?.items.len();
        let target = self.at(from)?.target.clone();
        self.move_pin(from, At { j: Some(n), ..onto }).then_some(())?;
        // groups and folders before it may be gone or have moved up
        self.pins.iter().enumerate().find_map(|(g, x)| x.items.iter().position(|p| p.items.last().is_some_and(|q| q.target == target)).map(|i| at(g, i)))
    }
    /// A folder around one pin.
    pub fn wrap(&mut self, a: At, name: &str) -> bool {
        if a.j.is_some() {
            return false;
        }
        match self.at_mut(a) {
            Some(p) if !p.is_folder() => {
                let first = std::mem::take(p);
                *p = Pin { name: name.into(), items: vec![first], ..Default::default() };
                true
            }
            _ => false,
        }
    }
    /// The programs of a folder go back into its group.
    pub fn unwrap(&mut self, a: At) -> bool {
        if a.j.is_some() || !self.at(a).is_some_and(|p| p.is_folder()) {
            return false;
        }
        let f = self.pins[a.g].items.remove(a.i);
        self.pins[a.g].items.splice(a.i..a.i, f.items);
        true
    }
    /// Moves a pin into a group of its own at the end, on the page in use.
    pub fn pin_to_new_group(&mut self, a: At, name: &str, page: u32) {
        let old = self.pins.get(a.g).map(|g| g.pages.clone()).unwrap_or_default();
        if let Some(p) = self.take(a) {
            // seen from "All", it stays on the pages it was on
            let pages = if self.pages.iter().any(|p| p.id == page) { vec![page] } else { old };
            self.pins.push(Group { name: name.into(), items: vec![p], pages, ..Default::default() });
            self.drop_empty();
        }
    }
    /// A new page at the end; its id, or None when there are enough.
    pub fn add_page(&mut self, name: &str) -> Option<u32> {
        if self.pages.len() >= MAX_PAGES {
            return None;
        }
        let id = (1..).find(|i| !self.pages.iter().any(|p| p.id == *i))?;
        // an id used before must not bring old groups with it
        self.pins.iter_mut().for_each(|g| g.pages.retain(|p| *p != id));
        self.pages.push(Page { id, name: name.into(), ..Default::default() });
        Some(id)
    }
    /// Moves a pin to a page: into its first group, or a new one.
    pub fn move_to_page(&mut self, from: At, page: u32) -> bool {
        if !self.pages.iter().any(|p| p.id == page) || self.at(from).is_none() || self.pins[from.g].pages.contains(&page) {
            return false;
        }
        match self.pins.iter().position(|g| g.pages.contains(&page)) {
            Some(g) => {
                // as with pinning: what goes there is to be seen
                self.pins[g].closed = false;
                self.move_pin(from, at(g, usize::MAX))
            }
            None => {
                self.pin_to_new_group(from, "", page);
                true
            }
        }
    }

    pub fn widgets(&self) -> &[Widget] {
        match self.layout {
            Layout::Hub => &self.hub,
            Layout::Compact => &[],
            _ => &self.widgets,
        }
    }
    /// Takes over how another configuration looks, nothing else.
    pub fn look_like(&mut self, o: &Config) {
        (self.mode, self.glass, self.opacity, self.color, self.color2) = (o.mode, o.glass, o.opacity, o.color, o.color2);
        (self.ink, self.accent, self.corner, self.wallpaper, self.effect) = (o.ink, o.accent, o.corner, o.wallpaper, o.effect);
        self.picture = o.picture.clone();
        self.picture_strength = o.picture_strength;
    }
}

// ---------------------------------------------------------------- files

pub fn path() -> PathBuf {
    util::home_dir().join("config.json")
}

pub struct Loaded {
    pub cfg: Config,
    /// the file is there but could not be read: never overwrite it with defaults
    pub locked: bool,
    pub fresh: bool,
}

/// Marks a backup, which holds the settings one level deeper.
pub const KEEP: &str = "Gimbo Start";

/// The settings, and whether all of the file could be understood.
fn parse(b: &[u8]) -> Option<(Config, bool)> {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let mut v: Value = serde_json::from_slice(b).ok()?;
    // a backup put here by hand
    if v["app"] == KEEP && v["config"].is_object() {
        v = v["config"].take();
    }
    let (mut c, whole): (Config, bool) = read(v)?;
    c.tidy();
    Some((c, whole))
}

/// Takes what can be understood; a single value it does not know (of a newer version, or typed by
/// hand) falls back alone.
pub fn read<T: serde::de::DeserializeOwned>(v: Value) -> Option<(T, bool)> {
    if !v.is_object() {
        return None;
    }
    if let Ok(c) = T::deserialize(&v) {
        return Some((c, true));
    }
    let v = mend(v, &|v| T::deserialize(v).is_ok())?;
    Some((T::deserialize(&v).ok()?, false))
}
/// `v` without the parts that keep `ok` from being true.
fn mend(v: Value, ok: &dyn Fn(&Value) -> bool) -> Option<Value> {
    if ok(&v) {
        return Some(v);
    }
    let so_far = std::cell::RefCell::new(match v {
        Value::Object(_) => Value::Object(Default::default()),
        Value::Array(_) => Value::Array(Vec::new()),
        _ => return None,
    });
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                let put = |x: Value| so_far.borrow_mut().as_object_mut().unwrap().insert(k.clone(), x);
                let good = mend(x, &|x| {
                    put(x.clone());
                    ok(&so_far.borrow())
                });
                so_far.borrow_mut().as_object_mut().unwrap().remove(&k);
                if let Some(x) = good {
                    so_far.borrow_mut().as_object_mut().unwrap().insert(k, x);
                }
            }
        }
        Value::Array(a) => {
            for x in a {
                let good = mend(x, &|x| {
                    so_far.borrow_mut().as_array_mut().unwrap().push(x.clone());
                    let r = ok(&so_far.borrow());
                    so_far.borrow_mut().as_array_mut().unwrap().pop();
                    r
                });
                if let Some(x) = good {
                    so_far.borrow_mut().as_array_mut().unwrap().push(x);
                }
            }
        }
        _ => {}
    }
    let v = so_far.into_inner();
    ok(&v).then_some(v)
}

/// The side bar of a page out of settings or of an earlier state of them.
pub fn bar_in<'a>(side: &'a mut Vec<Side>, pages: &'a mut [Page], page: u32) -> &'a mut Vec<Side> {
    pages.iter_mut().find(|p| p.id == page).and_then(|p| p.side.as_mut()).unwrap_or(side)
}
fn tidy_bar(v: &mut Vec<Side>) {
    let mut seen: Vec<String> = Vec::new();
    v.retain(|p| p.is_line() || !p.target.is_empty() && { let t = p.target.to_lowercase(); !seen.contains(&t) && { seen.push(t); true } });
    v.truncate(MAX_SIDE);
    for s in v {
        // one sign of the font, nothing else
        s.glyph = s.glyph.chars().next().filter(|c| is_sign(*c)).map(String::from).unwrap_or_default();
        s.color = s.color.map(|c| c & 0xFF_FFFF);
    }
}
fn drop_empty(pins: &mut Vec<Group>) {
    for g in pins.iter_mut() {
        g.items.retain(|p| !p.is_folder() || !p.items.is_empty());
    }
    pins.retain(|g| !g.items.is_empty());
}
/// A shortcut is gone: what leads there goes too, or leads to the one that is left.
pub fn follow(pins: &mut Vec<Group>, side: &mut Vec<Side>, pages: &mut [Page], hidden: &mut Vec<String>, t: &str, to: Option<&str>) {
    let same = |a: &str, b: Option<&str>| b.is_some_and(|b| a.eq_ignore_ascii_case(b));
    // one that is there already is not wanted twice
    let pin = to.filter(|_| !pins.iter().flat_map(|g| &g.items).any(|p| same(&p.target, to) || p.items.iter().any(|q| same(&q.target, to))));
    let out = to.filter(|_| !hidden.iter().any(|h| same(h, to)));
    let keep = |x: &mut String, to: Option<&str>| {
        let is = x.eq_ignore_ascii_case(t);
        if let Some(to) = to.filter(|_| is) {
            *x = to.into();
        }
        !is || to.is_some()
    };
    for g in pins.iter_mut() {
        g.items.iter_mut().for_each(|p| p.items.retain_mut(|q| keep(&mut q.target, pin)));
        g.items.retain_mut(|p| p.is_folder() || keep(&mut p.target, pin));
    }
    drop_empty(pins);
    for v in std::iter::once(side).chain(pages.iter_mut().filter_map(|p| p.side.as_mut())) {
        let bar = to.filter(|_| !v.iter().any(|s| same(&s.target, to)));
        v.retain_mut(|s| keep(&mut s.target, bar));
    }
    hidden.retain_mut(|h| keep(h, out));
}

pub fn load() -> Loaded {
    load_from(&path())
}

/// The drive or share is not there (yet): that a file is missing says nothing then.
pub fn away(p: &std::path::Path) -> bool {
    away_by(p, |a| std::fs::metadata(a).map(|_| ()))
}
fn away_by(p: &std::path::Path, look: impl Fn(&std::path::Path) -> std::io::Result<()>) -> bool {
    // (of a share often only the own folder may be read)
    let there = |r: std::io::Result<()>| r.map_or_else(|e| e.kind() == std::io::ErrorKind::PermissionDenied, |()| true);
    p.is_absolute() && !p.ancestors().skip(1).any(|a| there(look(a)))
}
/// Another program may hold it for a moment.
fn read_patiently(p: &std::path::Path) -> std::io::Result<Vec<u8>> {
    for i in 0..5 {
        match std::fs::read(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(60 << i)),
            r => return r,
        }
    }
    std::fs::read(p)
}

pub fn load_from(p: &std::path::Path) -> Loaded {
    let bak = p.with_extension("bak.json");
    let mut err = None;
    for i in 0..5 {
        match std::fs::read(p) {
            Ok(b) => {
                if let Some((cfg, whole)) = parse(&b) {
                    if !whole {
                        util::log("config.json: some values not understood, kept as config.bad.json");
                        let _ = std::fs::copy(p, p.with_extension("bad.json"));
                    }
                    return Loaded { cfg, locked: false, fresh: false };
                }
                // damaged: kept beside, the last good one takes its place
                util::log("config.json damaged, using the last good copy");
                let _ = std::fs::copy(p, p.with_extension("bad.json"));
                return match read_patiently(&bak) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        util::log(&format!("config.bak.json cannot be read ({e}), nothing will be saved"));
                        Loaded { cfg: Config::default(), locked: true, fresh: false }
                    }
                    r => match r.ok().and_then(|b| parse(&b)) {
                        Some((cfg, _)) => Loaded { cfg, locked: false, fresh: false },
                        None => Loaded { cfg: Config::default(), locked: false, fresh: true },
                    },
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !away(p) => {
                return Loaded { cfg: Config::default(), locked: false, fresh: true };
            }
            Err(e) => err = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(60 << i));
    }
    util::log(&format!("config.json cannot be read ({:?}), nothing will be saved", err));
    Loaded { cfg: Config::default(), locked: true, fresh: false }
}

pub fn save(c: &Config) -> bool {
    save_to(&path(), c)
}

pub fn save_to(p: &std::path::Path, c: &Config) -> bool {
    let Ok(data) = serde_json::to_vec_pretty(c) else { return false };
    // only a readable file becomes the good copy
    if let Ok(old) = std::fs::read(p) {
        if old == data {
            return true;
        }
        if parse(&old).is_some() {
            let _ = util::write_safe(&p.with_extension("bak.json"), &old);
        }
    }
    match util::write_safe(p, &data) {
        Ok(()) => true,
        Err(e) => {
            util::log(&format!("config.json not saved: {e}"));
            false
        }
    }
}

// ---------------------------------------------------------------- usage

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    /// target (lower case) → (how often, last time in unix seconds)
    pub used: HashMap<String, (u32, u64)>,
    /// apps seen so far; what is not in here is new
    pub seen: HashMap<String, u64>,
    /// names of pinned packaged apps, known before the app list is read
    pub names: HashMap<String, String>,
    /// last attempt, and when GitHub last answered
    pub update_checked: u64,
    pub update_answered: u64,
    /// the newer version found, for after a restart
    pub update_found: String,
    /// the program that wrote this
    pub version: String,
    /// where the menu was left
    pub page: u32,
    pub all: bool,
    /// shutting down and the like at a later time
    pub later: Option<crate::later::Later>,
    /// which of two designs was put on last, and for day or night
    pub phase: String,
    /// how it looked before a design was put on; true: all of it, not only the colours
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_look: Option<(crate::designs::Look, bool)>,
    /// could not be read: not to be overwritten
    #[serde(skip)]
    pub locked: bool,
}

const NEW_FOR: u64 = 3 * 86_400;

impl Usage {
    /// Notes which version is at work now. The settings of a newer one are kept beside before this one
    /// leaves out what it does not know. True: to be saved.
    pub fn now_by(&mut self, now: crate::update::Ver, config: &std::path::Path) -> bool {
        let v = crate::update::ver_text(now);
        if self.version == v {
            return false;
        }
        if crate::update::parse_version(&self.version).is_some_and(|w| w > now) {
            util::log(&format!("settings of the newer version {}: kept as config.newer.json", self.version));
            let _ = std::fs::copy(config, config.with_extension("newer.json"));
        }
        self.version = v;
        true
    }
    pub fn load() -> Usage {
        Usage::load_from(&util::home_dir().join("state.json"))
    }
    fn load_from(p: &std::path::Path) -> Usage {
        for i in 0..4 {
            match std::fs::read(p) {
                Ok(b) => return serde_json::from_slice(&b).ok().and_then(read).map_or_else(Usage::default, |u| u.0),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && !away(p) => return Usage::default(),
                Err(e) if i == 3 => util::log(&format!("state.json cannot be read: {e}")),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(60 << i)),
            }
        }
        Usage { locked: true, ..Default::default() }
    }
    /// False: to be tried again.
    pub fn save(&self, home: &std::path::Path) -> bool {
        self.locked || self.save_to(&home.join("state.json"))
    }
    fn save_to(&self, p: &std::path::Path) -> bool {
        let Ok(b) = serde_json::to_vec(self) else { return true };
        util::write_safe(p, &b).inspect_err(|e| util::log(&format!("state.json not saved: {e}"))).is_ok()
    }
    pub fn hit(&mut self, target: &str, now: u64) {
        let e = self.used.entry(target.to_lowercase()).or_default();
        e.0 = e.0.saturating_add(1);
        e.1 = now;
        if self.used.len() > 400 {
            // the oldest go
            let mut v: Vec<(u64, String)> = self.used.iter().map(|(k, v)| (v.1, k.clone())).collect();
            v.sort();
            for (_, k) in v.into_iter().take(100) {
                self.used.remove(&k);
            }
        }
    }
    /// How much an app is in use: starts, fading with the weeks since the last one.
    pub fn weight(&self, target: &str, now: u64) -> f32 {
        self.used.get(&target.to_lowercase()).map_or(0.0, |(n, t)| {
            // (a time to come: the clock was wrong once)
            let weeks = now.abs_diff(*t) as f32 / 604_800.0;
            (*n as f32).sqrt() / (1.0 + weeks * 0.5)
        })
    }
    /// Notes apps not seen before. The first list ever is not "new".
    pub fn note(&mut self, targets: impl Iterator<Item = String>, now: u64) -> bool {
        let first = self.seen.is_empty();
        let mut changed = false;
        for t in targets {
            let t = t.to_lowercase();
            if !self.seen.contains_key(&t) {
                self.seen.insert(t, if first { 0 } else { now });
                changed = true;
            }
        }
        changed
    }
    pub fn is_new(&self, target: &str, now: u64) -> bool {
        let t = target.to_lowercase();
        self.seen.get(&t).is_some_and(|s| *s > 0 && now.checked_sub(*s).is_some_and(|d| d < NEW_FOR)) && !self.used.contains_key(&t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gimbo-start-cfg-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn settings_of_a_newer_version_are_kept() {
        let d = dir("neuer");
        let c = d.join("config.json");
        std::fs::write(&c, r#"{"rows":9,"spaeter":1}"#).unwrap();
        let mut u = Usage::default();
        // from before versions were noted, the same again, and up
        assert!(u.now_by((1, 4, 0), &c) && !u.now_by((1, 4, 0), &c) && u.now_by((1, 5, 0), &c));
        assert!(!d.join("config.newer.json").exists());
        // and down
        assert!(u.now_by((1, 4, 0), &c) && u.version == "1.4.0");
        assert!(std::fs::read_to_string(d.join("config.newer.json")).unwrap().contains("spaeter"));
        let _ = std::fs::remove_dir_all(&d);
    }
    fn with(names: &[&[&str]]) -> Config {
        Config { pins: names.iter().map(|g| Group { items: g.iter().map(|t| Pin { target: t.to_string(), ..Default::default() }).collect(), ..Default::default() }).collect(), ..Default::default() }
    }
    fn flat(c: &Config) -> String {
        let one = |p: &Pin| if p.is_folder() { format!("({})", p.items.iter().map(|q| q.target.as_str()).collect::<String>()) } else { p.target.clone() };
        c.pins.iter().map(|g| g.items.iter().map(one).collect::<String>()).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn a_share_whose_root_may_not_be_read_is_there() {
        use std::io::{Error, ErrorKind};
        let p = std::path::Path::new(r"\\server\users$\anna\AppData\GimboStart\config.json");
        let own = |a: &std::path::Path| a.ends_with("AppData").then_some(()).ok_or(Error::from(ErrorKind::NotFound));
        assert!(!away_by(p, own));
        assert!(!away_by(p, |_| Err(ErrorKind::PermissionDenied.into())));
        assert!(away_by(p, |_| Err(ErrorKind::NotFound.into())));
    }
    #[test]
    fn a_drive_that_is_away_is_no_first_start() {
        let free = (b'D'..=b'Z').rev().map(|c| format!("{}:\\", c as char)).find(|r| std::fs::metadata(r).is_err()).unwrap();
        let p = std::path::PathBuf::from(free).join("AppData").join("config.json");
        let l = load_from(&p);
        assert!(l.locked && !l.fresh && Usage::load_from(&p).locked);
        // only the folder is missing: the first start
        let d = std::env::temp_dir().join(format!("gimbo-start-away-{}", std::process::id()));
        assert!(load_from(&d.join("config.json")).fresh && !Usage::load_from(&d.join("config.json")).locked);
        // damaged, and the good copy cannot be read just now
        std::fs::create_dir_all(d.join("config.bak.json")).unwrap();
        std::fs::write(d.join("config.json"), "{ half").unwrap();
        let l = load_from(&d.join("config.json"));
        assert!(l.locked && !l.fresh);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn moving_pins() {
        for (from, to, want) in [((0, 0), (0, 3), "bca|xy"), ((0, 2), (0, 0), "cab|xy"), ((0, 1), (1, 0), "ac|bxy"), ((1, 1), (0, 1), "aybc|x"), ((0, 0), (0, 1), "abc|xy")] {
            let mut c = with(&[&["a", "b", "c"], &["x", "y"]]);
            c.move_pin(at(from.0, from.1), at(to.0, to.1));
            assert_eq!(flat(&c), want, "{from:?} {to:?}");
        }
        let mut c = with(&[&["a"], &["x"]]);
        assert!(!c.move_pin(at(5, 0), at(0, 0)));
        c.move_pin(at(0, 0), at(1, 1));
        assert_eq!(flat(&c), "xa");
    }
    #[test]
    fn folders_of_pins() {
        let inside = |g, i, j| At { g, i, j: Some(j) };
        let mut c = with(&[&["a", "b", "c", "d"], &["x"]]);
        assert_eq!(c.into_folder(at(0, 0), at(0, 2), "F"), Some(at(0, 1)));
        assert_eq!(flat(&c), "b(ca)d|x");
        assert_eq!(c.into_folder(at(0, 2), at(0, 1), ""), Some(at(0, 1)));
        assert_eq!((flat(&c), c.pins[0].items[1].name.as_str()), ("b(cad)|x".into(), "F"));
        // no folder in a folder, none onto itself
        assert!(c.into_folder(at(0, 1), at(1, 0), "").is_none() && !c.move_pin(at(0, 1), inside(0, 1, 0)));
        assert!(c.is_pinned("a") && c.all_pins().count() == 5);
        assert!(c.move_pin(inside(0, 1, 0), inside(0, 1, 3)) && !c.move_pin(inside(0, 1, 0), inside(0, 1, 1)));
        assert_eq!(flat(&c), "b(adc)|x");
        // the program before the folder goes in: the folder moves up meanwhile
        assert!(c.move_pin(at(0, 0), inside(0, 1, 1)));
        assert_eq!(flat(&c), "(abdc)|x");
        assert!(c.move_pin(inside(0, 0, 3), at(0, 0)) && c.move_pin(inside(0, 1, 0), at(1, 9)));
        assert_eq!(flat(&c), "c(bd)|xa");
        c.unpin("b");
        c.unpin("d");
        assert_eq!(flat(&c), "c|xa");
        assert!(c.wrap(at(1, 0), "G") && !c.wrap(at(1, 0), "G"));
        assert_eq!(flat(&c), "c|(x)a");
        assert!(c.unwrap(at(1, 0)) && !c.unwrap(at(1, 0)));
        assert_eq!(flat(&c), "c|xa");
        // an emptied folder goes with its last program
        c.wrap(at(0, 0), "");
        c.move_pin(inside(0, 0, 0), at(1, 0));
        assert_eq!(flat(&c), "cxa");
    }
    #[test]
    fn pages_hold_groups() {
        let mut c = with(&[&["a", "b"]]);
        let (p, q) = (c.add_page("P").unwrap(), c.add_page("Q").unwrap());
        c.pin_on("c", p);
        c.pin_on("d", p);
        c.pin_on("e", 99);
        assert_eq!((flat(&c), c.pins[1].pages.clone()), ("abe|cd".into(), vec![p]));
        assert!(c.move_to_page(at(0, 0), p) && c.move_to_page(at(0, 0), q) && !c.move_to_page(at(1, 0), p));
        assert_eq!(flat(&c), "e|cda|b");
        // a page that is gone leaves its groups on "All"
        c.pages.retain(|x| x.id != p);
        c.tidy();
        assert!(c.pins[1].pages.is_empty() && c.pins[2].pages == [q]);
        while c.add_page("n").is_some() {}
        assert_eq!(c.pages.len(), MAX_PAGES);
    }
    #[test]
    fn entries_move_in_the_side_bar() {
        let all = |v: &str| Config { side: v.chars().map(|c| Side { target: c.into(), ..Default::default() }).collect(), ..Default::default() };
        for (from, to, want) in [(0, 2, "bacd"), (0, 4, "bcda"), (3, 0, "dabc"), (1, 1, "abcd"), (1, 2, "abcd"), (9, 0, "abcd"), (0, 99, "bcda")] {
            let mut c = all("abcd");
            let moved = c.move_side(0, from, to);
            let now: String = c.side.iter().map(|s| s.target.as_str()).collect();
            assert!(now == want && moved == (want != "abcd"), "{from} {to}: {now}");
        }
    }
    #[test]
    fn a_file_of_the_first_version_looks_the_same() {
        let mut c: Config = serde_json::from_str(r#"{"side":[{"target":"known:downloads","name":"","menu":false},{"target":"-"}],"mono_icons":true}"#).unwrap();
        c.tidy();
        assert!(c.side.len() == 2 && !c.side[0].is_own() && c.side[1].is_line());
        assert!(c.side_bar && c.power_button && c.all_button && !c.wheel_volume && !c.hover_open && !c.power_ask && !c.side_names && c.hidden.is_empty());
        assert_eq!((c.row_gap, c.width, c.side_gap, c.find_count, c.side_form, c.side_tone), (0, 100, 0, 8, Form::Plain, SideTone::Text));
        assert_eq!(c.find_order, Part::ALL);
        // the same place twice, but as many lines as wanted
        c.side = ["known:music", "-", "KNOWN:music", "-"].map(|t| Side { target: t.into(), ..Default::default() }).to_vec();
        c.tidy();
        assert_eq!(c.side.len(), 3);
        // values from somewhere else
        (c.width, c.side_size, c.hover_ms, c.find_count, c.find_order) = (9999, 0, 0, 0, vec![Part::Web, Part::Web]);
        c.tidy();
        assert_eq!((c.width, c.side_size, c.hover_ms, c.find_count), (180, 16, 100, 3));
        assert!(c.find_order.len() == Part::ALL.len() && c.find_order[0] == Part::Web);
    }
    #[test]
    fn odd_values_are_put_right() {
        let mut c: Config = serde_json::from_str(r#"{"pages":[{"id":0},{"id":3},{"id":3}],"pins":[{"pages":[3,7],"items":[{"target":""},{"target":"a","items":[{"target":"z"}]},{"items":[{"target":"b"},{"items":[{"target":"c"}]}]}]}],"widgets":["clock","clock"],"bangs":[{"key":" !Ab c","url":"x"}]}"#).unwrap();
        c.tidy();
        assert_eq!((flat(&c), c.pages.len(), c.pins[0].pages.clone(), c.widgets.len(), c.bangs[0].key.as_str()), ("a(b)".into(), 1, vec![3], 1, "ab"));
    }
    #[test]
    fn round_trip_and_unknown_fields() {
        // the old switch was on for everybody
        let c: Config = serde_json::from_str("{\"hidden\":[\"a.lnk\"],\"find_hidden\":true}").unwrap();
        assert!(c.is_hidden("A.lnk") && !c.find_hidden);
        assert!(serde_json::from_str::<Config>("{\"search_hidden\":true}").unwrap().find_hidden);
        let d = dir("rt");
        let p = d.join("config.json");
        let mut c = with(&[&["a"]]);
        c.layout = Layout::Tiles;
        assert!(save_to(&p, &c));
        assert_eq!(load_from(&p).cfg, c);
        std::fs::write(&p, br#"{"layout":"grid","future":1,"rows":999}"#).unwrap();
        let l = load_from(&p);
        assert_eq!((l.cfg.layout, l.cfg.rows), (Layout::Grid, 24));
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn damaged_file_falls_back_to_the_good_copy() {
        let d = dir("bad");
        let p = d.join("config.json");
        let mut c = with(&[&["a"]]);
        save_to(&p, &c);
        c.pin("b");
        save_to(&p, &c);
        std::fs::write(&p, b"{ half").unwrap();
        let l = load_from(&p);
        assert_eq!(flat(&l.cfg), "a");
        assert!(p.with_extension("bad.json").exists());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn unreadable_is_not_missing() {
        // a folder in place of the file: there, but not readable
        let d = dir("lock");
        let p = d.join("config.json");
        std::fs::create_dir(&p).unwrap();
        assert!(load_from(&p).locked && Usage::load_from(&p).locked);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn new_apps() {
        let mut u = Usage::default();
        u.note(["A".to_string()].into_iter(), 1000);
        assert!(!u.is_new("a", 1000));
        u.note(["A".to_string(), "B".to_string()].into_iter(), 2000);
        assert!(u.is_new("b", 2000) && !u.is_new("b", 2000 + NEW_FOR));
        u.hit("B", 2100);
        assert!(!u.is_new("b", 2100));
    }
    #[test]
    fn one_unknown_value_costs_only_itself() {
        let d = dir("mend");
        let p = d.join("config.json");
        std::fs::write(&p, r#"{"layout":"Morgen","rows":9,"columns":"viele","widgets":["clock","Zukunft"],"pages":[{"id":3,"name":"P","when":"Irgendwann"}],"pins":[{"name":"G","items":[{"target":"a.lnk"},{"target":5},{"target":"b.lnk","name":7}]}],"neu":{"x":1}}"#).unwrap();
        let l = load_from(&p);
        assert!(!l.locked && !l.fresh && d.join("config.bad.json").exists());
        let (c, want) = (l.cfg, Config::default());
        assert_eq!((c.layout, c.rows, c.columns, c.widgets.clone()), (want.layout, 9, want.columns, vec![Widget::Clock]));
        assert_eq!((c.pages.len(), c.pages[0].name.as_str()), (1, "P"));
        assert_eq!(c.all_pins().map(|p| p.target.as_str()).collect::<Vec<_>>(), ["a.lnk", "b.lnk"]);
        assert!(parse(b"[]").is_none() && parse(b"null").is_none());
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn what_could_not_be_written_is_tried_again() {
        let d = std::env::temp_dir().join(format!("gimbo-start-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        // a folder of that name is in the way
        std::fs::create_dir_all(d.join("state.json/x")).unwrap();
        let u = Usage { page: 2, ..Default::default() };
        assert!(!u.save_to(&d.join("state.json")));
        std::fs::remove_dir_all(d.join("state.json")).unwrap();
        assert!(u.save_to(&d.join("state.json")) && Usage::load_from(&d.join("state.json")).page == 2);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn a_clock_that_was_wrong_once() {
        let mut u = Usage::default();
        u.seen.insert("x".into(), 5_000_000);
        u.used.insert("y".into(), (4, 900_000_000));
        assert!(!u.is_new("x", 1000) && u.weight("y", 1000) < 0.1);
    }
    #[test]
    fn a_backup_put_in_place_by_hand() {
        let d = dir("backup");
        let p = d.join("config.json");
        let mut c = Config { rows: 9, ..Default::default() };
        c.pin("a.lnk");
        std::fs::write(&p, serde_json::to_vec(&serde_json::json!({ "app": KEEP, "version": "1", "config": c })).unwrap()).unwrap();
        let l = load_from(&p);
        assert!(l.cfg.rows == 9 && l.cfg.is_pinned("a.lnk") && !l.fresh && !d.join("config.bad.json").exists());
        let _ = std::fs::remove_dir_all(d);
    }
    #[test]
    fn a_pin_moved_to_a_page_is_seen() {
        let mut c = Config::default();
        c.pin("a");
        let p = c.add_page("P").unwrap();
        c.pins.push(Group { pages: vec![p], closed: true, items: vec![Pin { target: "b".into(), ..Default::default() }], ..Default::default() });
        assert!(c.move_to_page(at(0, 0), p));
        let g = c.pins.iter().find(|g| g.pages.contains(&p)).unwrap();
        assert!(!g.closed && g.items.len() == 2);
    }
}
