//! The settings window. Each page is a list of groups with rows; drawing them also notes what
//! can be clicked. Every change counts at once.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::app::{self, Act, App, Change, Fx};
use crate::cfg::*;
use crate::gfx::{Al, Rect, Surface, f, hex, rc};
use crate::launch::Go;
use crate::menu::{WM_MOUSELEAVE_, power_name};
use crate::popup::Item;
use crate::symbol::{self, Img, STYLES, Style};
use crate::ui::{self, Field, Theme, hiword, loword};
use crate::update::{self, Status};
use crate::util::{self, tr};
use crate::say::{Is, Node, Role, Win};
use crate::{known, search};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Paint {
    Menu,
    Accent,
    Button,
    Second,
    Ink,
    /// the side bar, and one entry of it
    Bar,
    Side(usize),
}

/// What is typed in the settings.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Txt {
    Find,
    Note,
    Countdown,
    Page(u32),
    /// the name of an own design
    Design(u32),
    Key(usize),
    Url(usize),
    /// the name of an entry of the side bar, and the words for a sign
    Side(usize),
    Sign,
    /// the address of a web site for the side bar
    Site,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Do {
    Page(usize),
    Fold(String),
    Autostart(bool),
    ShellMenu(bool),
    MenuPicture,
    ButtonPicture,
    Colour(Paint),
    AddFile,
    AddFolder,
    AddSite,
    AddSearchFolder,
    PinIcon(At, String),
    /// a picture, or the icon of a program, for an entry of the side bar
    SideIcon(usize, String, bool),
    /// opens or closes what can be changed about an entry
    SideOpen(String),
    /// the page with this entry open
    SideEdit(u32, Option<usize>),
    /// waits for the keys that shall start this
    Grab(String),
    Export,
    Import,
    Reset,
    /// an own design into a file, and one out of a file
    DesignSave(u32),
    DesignOpen,
    OpenHome,
    /// the check of everything, and putting right what its nth line says
    Examine,
    Mend(usize),
    FindBars,
    Taskbar(&'static str, u32),
    AutoHide(bool),
    Check,
    Install,
    Cancel,
    ShowMenu,
    Quit,
}

#[derive(Clone)]
enum Hot {
    Act(Act),
    Choice(Vec<Item>),
    Text(Txt, String),
    Slide { v: u32, min: u32, max: u32, step: u32, set: Rc<dyn Fn(&mut Config, u32)> },
}

/// What a screen reader is told about a control.
#[derive(Clone, Default)]
struct Word {
    name: String,
    more: String,
    role: Role,
    on: Option<bool>,
    value: Option<String>,
    range: Option<[u32; 4]>,
}

#[derive(Default)]
pub struct Set {
    pub h: HWND,
    pub scale: f32,
    pub w: f32,
    pub hgt: f32,
    pub page: usize,
    pub at: f32,
    pub full: f32,
    hot: Vec<(Rect, Hot)>,
    /// for screen readers: what each of them is called
    names: Vec<Word>,
    /// for the one that comes next
    part: Word,
    over: Option<usize>,
    focus: Option<usize>,
    down: Option<usize>,
    /// the content scrolls below this height, the page list does not
    nav: usize,
    surface: Option<Surface>,
    /// the preview is out of date
    pub stale: bool,
    preview: Option<Arc<Img>>,
    back: Option<Arc<Img>>,
    folds: HashSet<String>,
    /// asked to reset, waiting for a yes since then
    sure: Option<std::time::Instant>,
    /// the own design last chosen, and the one asked about before it goes
    pub mine: u32,
    /// (or is written over)
    pub drop: Option<(u32, std::time::Instant, bool)>,
    /// pictures of own designs by their file, and how the designs look in small
    pub thumbs: HashMap<String, Option<Arc<Img>>>,
    cards: HashMap<u32, (crate::designs::Look, bool, u32, Arc<Img>)>,
    /// how many things could be clicked when the focus was set, and where it was
    ring: (usize, Rect),
    note: String,
    mouse: (f32, f32),
    pub find: String,
    /// the next keys pressed become the shortcut of this
    pub grab: Option<String>,
    /// the field being typed in
    edit: Option<(Txt, Field)>,
    /// what stood in it
    before: String,
    /// the designs in small, and the size they were drawn for
    samples: (u32, Vec<Arc<Img>>),
    /// load and drives as last measured for the preview
    measured: (bool, bool),
    /// what is playing was asked for the preview
    pub asked_song: bool,
    /// the page whose side bar is shown; 0: the one they share
    pub bar: u32,
    /// the entry of the side bar being changed, by its target
    pub open: String,
    opened: Option<std::time::Instant>,
    /// what kind of sign is looked for
    sign: String,
    /// a web site about to be added
    site: String,
    /// where the entries of the side bar stand, and the one being carried
    entries: Vec<(Rect, usize)>,
    /// an entry to bring into view; -1: where new ones are added
    seek: Option<i32>,
    carry: Option<Carry>,
    /// what the check found, and whether one is running
    pub checks: Option<Vec<crate::health::Check>>,
    pub checking: bool,
    /// the last one started, and the settings it was about
    pub checked: String,
    /// a field to bring into view
    show: Option<Txt>,
    /// the key that chose something also writes a space
    eat: bool,
}
/// An entry of the side bar on its way to another place.
#[derive(Clone, Copy)]
struct Carry {
    from: usize,
    x: f32,
    y: f32,
    /// further than a click trembles
    moved: bool,
    to: Option<usize>,
}

enum Ctl {
    None,
    Toggle(bool, Act),
    Seg(Vec<(String, bool, Act)>),
    Slide(u32, u32, u32, u32, &'static str, Rc<dyn Fn(&mut Config, u32)>),
    /// text, what it does, important
    Buttons(Vec<(String, Act, bool)>),
    Choice(String, Vec<Item>),
    Colours(Option<u32>, bool, Rc<dyn Fn(&mut Config, Option<u32>)>, Paint),
    Glyphs(Vec<(char, Act, bool)>),
    /// fields: what, now, hint, width; then small buttons
    Texts(Vec<(Txt, String, &'static str, f32)>, Vec<(char, Act, bool)>),
    Layouts,
    Designs,
    /// the own designs
    Mine,
    Styles,
    Bar,
    /// ready looks of the side bar
    Rails,
    /// signs to choose from: for which entry, the one it has, and what is there
    Signs(usize, String, Option<char>, Vec<(&'static str, Vec<char>)>),
    Fold(String, Vec<String>, Vec<(String, String)>),
}
struct Row {
    glyph: char,
    /// target whose icon stands in place of the sign
    icon: String,
    /// an entry of the side bar: drawn as it looks there, and to be dragged
    side: Option<usize>,
    label: String,
    sub: String,
    ctl: Ctl,
    indent: bool,
    dim: bool,
    /// the sign in the colour for: this is fine, this is not
    tint: Option<bool>,
}
fn row(glyph: char, label: &str, sub: &str, ctl: Ctl) -> Row {
    Row { glyph, icon: String::new(), side: None, label: label.into(), sub: sub.into(), ctl, indent: false, dim: false, tint: None }
}
impl Row {
    /// Cannot be used now. (These three always can.)
    fn off(&self) -> bool {
        self.dim && !matches!(self.ctl, Ctl::Fold(..) | Ctl::Layouts | Ctl::Designs | Ctl::Mine)
    }
    /// Counts only then.
    fn when(mut self, on: bool) -> Row {
        self.dim = !on;
        self
    }
    /// Belongs to the row above, and counts only while that is on.
    fn of(mut self, on: bool) -> Row {
        self.indent = true;
        self.dim = !on;
        self
    }
}
type Group = (String, Vec<Row>);

fn seg<T: PartialEq + Copy + 'static>(now: T, v: &[(T, &'static str)], set: fn(&mut Config, T)) -> Ctl {
    Ctl::Seg(v.iter().map(|(x, n)| (n.to_string(), *x == now, { let x = *x; Act::set(move |c| set(c, x)) })).collect())
}
fn toggle(on: bool, set: fn(&mut Config, bool)) -> Ctl {
    Ctl::Toggle(on, Act::set(move |c| set(c, !on)))
}
fn slide(v: u32, min: u32, max: u32, step: u32, unit: &'static str, set: fn(&mut Config, u32)) -> Ctl {
    Ctl::Slide(v, min, max, step, unit, Rc::new(set))
}
fn choice<T: PartialEq + Copy + 'static>(now: T, v: &[(T, &'static str)], set: fn(&mut Config, T)) -> Ctl {
    let name = v.iter().find(|x| x.0 == now).map_or("", |x| x.1);
    Ctl::Choice(name.into(), v.iter().map(|(x, n)| { let x = *x; Item::new(' ', n, Act::set(move |c| set(c, x))).check(x == now) }).collect())
}
fn button(label: &str, d: Do) -> (String, Act, bool) {
    (label.into(), Act::Do(d), false)
}

pub fn layouts() -> Vec<(Layout, char, &'static str)> {
    vec![
        (Layout::Slim, '\u{E8FD}', tr("Schlank", "Slim")),
        (Layout::Columns, '\u{E8A4}', tr("Zwei Spalten", "Two columns")),
        (Layout::Grid, '\u{E80A}', tr("Raster", "Grid")),
        (Layout::Tiles, '\u{ECA5}', tr("Liste und Kacheln", "List and tiles")),
        (Layout::Compact, '\u{E721}', tr("Suchleiste", "Search bar")),
        (Layout::Hub, '\u{E80F}', tr("Zentrale", "Hub")),
    ]
}
/// Ready looks of the side bar: how the icons stand there, and in what colour.
const RAILS: [(Form, SideTone); 6] = [(Form::Plain, SideTone::Text), (Form::Plain, SideTone::Accent), (Form::Plain, SideTone::Colourful), (Form::Tint, SideTone::Colourful), (Form::Tile, SideTone::Colourful), (Form::Circle, SideTone::Colourful)];
/// They are about the plain signs, so those are switched on with them.
fn rail_act(x: (Form, SideTone)) -> Act {
    Act::set(move |c| (c.side_form, c.side_tone, c.mono_icons) = (x.0, x.1, true))
}
fn rail_on(c: &Config, x: (Form, SideTone)) -> bool {
    c.mono_icons && (c.side_form, c.side_tone) == x
}
fn rail_name(i: usize) -> &'static str {
    [tr("Fein", "Fine"), tr("Akzent", "Accent"), tr("Bunt", "Colourful"), tr("Hauch", "Tinted"), tr("Kacheln", "Tiles"), tr("Kreise", "Circles")][i]
}
fn part_name(p: Part) -> &'static str {
    match p {
        Part::Apps => tr("Programme", "Programs"),
        Part::Settings => tr("Einstellungen von Windows", "Windows settings"),
        Part::Install => tr("Programme zum Installieren", "Programs to install"),
        Part::Files => tr("Dateien", "Files"),
        Part::Web => tr("Suche im Web", "Web search"),
    }
}
pub fn style_name(s: Style) -> &'static str {
    match s {
        Style::Arrows => tr("Pfeile", "Arrows"),
        Style::Diamond => tr("Raute", "Diamond"),
        Style::Tiles => tr("Kacheln", "Tiles"),
        Style::Dots => tr("Punkte", "Dots"),
        Style::Ring => tr("Ring", "Ring"),
        Style::Bars => tr("Striche", "Bars"),
        Style::Image => tr("Eigenes Bild", "Own picture"),
        Style::Split => tr("Geteilte Raute", "Split diamond"),
        Style::Chevrons => tr("Doppelpfeil", "Double arrow"),
        Style::Triangle => tr("Dreieck", "Triangle"),
        Style::Circle => tr("Pfeil im Kreis", "Arrow in circle"),
        Style::Menu => tr("Menükreuz", "Menu cross"),
        Style::Plus => tr("Plus", "Plus"),
        Style::Hex => tr("Wabe", "Honeycomb"),
        Style::Spark => tr("Funke", "Spark"),
        Style::Orbit => tr("Umlauf", "Orbit"),
        Style::Layers => tr("Ebenen", "Layers"),
        Style::Levels => tr("Pegel", "Levels"),
        Style::Blocks => tr("Bausteine", "Blocks"),
    }
}

/// the page "Updates and about"
pub const UPDATES: usize = 8;
pub fn pages() -> [(char, &'static str); 9] {
    [
        ('\u{E8FC}', tr("Menü", "Menu")),
        ('\u{E790}', tr("Aussehen", "Appearance")),
        ('\u{E7C4}', tr("Startknopf", "Start button")),
        ('\u{E8A9}', tr("Symbolleiste", "Side bar")),
        ('\u{E721}', tr("Suche", "Search")),
        ('\u{E765}', tr("Tasten und Maus", "Keys and mouse")),
        ('\u{E90E}', tr("Windows-Taskleiste", "Windows taskbar")),
        ('\u{E713}', tr("Allgemein", "General")),
        ('\u{E895}', tr("Updates und Info", "Updates and about")),
    ]
}

const ADV: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Auto {
    On,
    Off,
    /// switched off in the Task Manager
    Denied,
    /// another copy of the program starts
    Elsewhere,
}
pub fn autostart_how() -> Auto {
    match util::reg_str(HKEY_CURRENT_USER, RUN, "GimboStart") {
        None => Auto::Off,
        Some(_) if util::reg_binary(HKEY_CURRENT_USER, APPROVED, "GimboStart").is_some_and(|b| b.first().is_some_and(|x| x & 1 == 1)) => Auto::Denied,
        Some(s) if s.to_lowercase().contains(&util::exe_path().to_string_lossy().to_lowercase()) => Auto::On,
        Some(_) => Auto::Elsewhere,
    }
}
pub fn autostart() -> bool {
    autostart_how() == Auto::On
}
pub fn set_autostart(on: bool) -> bool {
    if on {
        util::reg_delete(HKEY_CURRENT_USER, APPROVED, "GimboStart");
        util::reg_set_str(HKEY_CURRENT_USER, RUN, "GimboStart", &format!("\"{}\" --autostart", util::exe_path().display()))
    } else {
        util::reg_delete(HKEY_CURRENT_USER, RUN, "GimboStart")
    }
}

/// The settings of Windows' taskbar this page offers: key below HKCU, value, what counts when it is missing.
fn tb(name: &str) -> (&'static str, &'static str, u32) {
    match name {
        "al" => (ADV, "TaskbarAl", 1),
        "view" => (ADV, "ShowTaskViewButton", 1),
        "glom" => (ADV, "TaskbarGlomLevel", 0),
        "seconds" => (ADV, "ShowSecondsInSystemClock", 0),
        "all" => (ADV, "MMTaskbarEnabled", 1),
        "end" => (r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced\TaskbarDeveloperSettings", "TaskbarEndTask", 0),
        _ => (r"Software\Microsoft\Windows\CurrentVersion\Search", "SearchboxTaskbarMode", 2),
    }
}
fn tb_now(name: &str) -> u32 {
    let (k, v, d) = tb(name);
    util::reg_u32(HKEY_CURRENT_USER, k, v).unwrap_or(d)
}
fn auto_hide() -> bool {
    use windows::Win32::UI::Shell::*;
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() }) as u32 & ABS_AUTOHIDE != 0 }
}

impl App {
    fn rows_of(&self, page: usize) -> Vec<Group> {
        let home = if self.demo { r"%APPDATA%\GimboStart".to_string() } else { util::home_dir().to_string_lossy().into_owned() };
        let c = &self.cfg;
        let act = Act::Do;
        let tb_toggle = |n: &'static str| {
            let on = tb_now(n) != 0;
            Ctl::Toggle(on, act(Do::Taskbar(n, !on as u32)))
        };
        let tb_seg = |n: &'static str, v: &[(u32, &'static str)]| {
            let now = tb_now(n);
            Ctl::Seg(v.iter().map(|(x, l)| (l.to_string(), *x == now, act(Do::Taskbar(n, *x)))).collect())
        };
        match page {
            0 => {
                let mut look = vec![row('\u{E8FC}', tr("Einteilung", "Arrangement"), tr("Wie das Menü eingeteilt ist. Jeder Aufbau nutzt dieselben Anheftungen.", "How the menu is arranged. Every layout uses the same pins."), Ctl::Layouts)];
                let rows = matches!(c.layout, Layout::Slim | Layout::Columns | Layout::Compact | Layout::Tiles);
                if rows {
                    look.push(row('\u{E8CB}', tr("Zeilen", "Rows"), tr("So viele Programme passen ohne Blättern", "Programs shown without scrolling"), slide(c.rows, 6, 24, 1, "", |c, v| c.rows = v)));
                }
                if !rows || c.layout == Layout::Tiles {
                    look.push(row('\u{E80A}', tr("Spalten", "Columns"), "", slide(c.columns, 3, 10, 1, "", |c, v| c.columns = v)));
                }
                look.push(row('\u{E91B}', tr("Größe der Symbole", "Icon size"), "", slide(c.icon, 16, 48, 4, " px", |c, v| c.icon = v)));
                look.push(row('\u{E8FD}', tr("Mehr Platz zwischen den Zeilen", "More room between rows"), tr("Für Listen, auch in der Suche", "For lists, in the search too"), slide(c.row_gap, 0, 20, 2, " px", |c, v| c.row_gap = v)));
                look.push(row('\u{E8AB}', tr("Breite", "Width"), if c.layout == Layout::Tiles { tr("Der Liste neben den Kacheln", "Of the list beside the tiles") } else { tr("Für lange Namen", "For long names") }, slide(c.width, 90, 180, 5, " %", |c, v| c.width = v)));
                let hub = c.layout == Layout::Hub;
                let names = [
                    (Widget::Clock, '\u{E823}', tr("Uhr und Datum", "Clock and date"), ""),
                    (Widget::System, '\u{E9D9}', tr("Auslastung", "Load"), tr("CPU, RAM und Grafikkarte. Misst nur, solange das Menü offen ist.", "CPU, RAM and graphics card. Measures only while the menu is open.")),
                    (Widget::Battery, '\u{E83F}', tr("Akku", "Battery"), if self.battery().is_some() { tr("Stand und Restzeit. Ein Klick öffnet die Einstellungen dazu.", "Level and time left. A click opens its settings.") } else { tr("Dieser PC hat keinen Akku, die Anzeige bleibt weg", "This PC has no battery, the display stays away") }),
                    (Widget::Music, '\u{E8D6}', tr("Musik", "Music"), tr("Titel, zurück, Pause, weiter. Nur da, solange etwas läuft oder pausiert ist.", "Title, back, pause, next. Only there while something plays or is paused.")),
                    (Widget::Drives, '\u{EDA2}', tr("Laufwerke", "Drives"), tr("Freier Platz. Ein Klick öffnet das Laufwerk.", "Free space. A click opens the drive.")),
                    (Widget::Calendar, '\u{E787}', tr("Kalender", "Calendar"), tr("Der Monat, mit dem Mausrad weiter und zurück", "The month; the mouse wheel moves on and back")),
                    (Widget::Countdown, '\u{E916}', "Countdown", ""),
                    (Widget::Note, '\u{E70B}', tr("Notiz", "Note"), ""),
                ];
                let mut extra = Vec::new();
                for (w, g, n, sub) in names {
                    let on = if hub { c.hub.contains(&w) } else { c.widgets.contains(&w) };
                    extra.push(row(g, n, sub, Ctl::Toggle(on, Act::set(move |c| {
                        let v = if hub { &mut c.hub } else { &mut c.widgets };
                        if on { v.retain(|x| *x != w) } else { v.push(w) }
                        // always in the same order
                        v.sort_by_key(|x| Widget::ALL.iter().position(|y| y == x));
                    }))));
                    if on && w == Widget::Countdown {
                        extra.push(row(' ', tr("Datum und Name", "Date and name"), "", Ctl::Texts(vec![(Txt::Countdown, c.countdown.clone(), tr("24.12. Heiligabend", "12/24 Christmas Eve"), 260.0)], vec![])).of(true));
                    }
                    if on && w == Widget::Note {
                        extra.push(row(' ', "Text", tr("Geht auch direkt im Menü", "Also right in the menu"), Ctl::Texts(vec![(Txt::Note, c.note.clone(), "", 300.0)], vec![])).of(true));
                    }
                }
                if c.layout == Layout::Compact {
                    extra = vec![row('\u{E946}', tr("Bei „Suchleiste“ ist dafür kein Platz", "There is no room for them with “Search bar”"), tr("Alle anderen Einteilungen zeigen sie über den Programmen", "All other arrangements show them above the programs"), Ctl::None)];
                }
                let mut tabs = Vec::new();
                let n = c.pages.len();
                for (i, p) in c.pages.iter().enumerate() {
                    let id = p.id;
                    let mv = |d: i32| Act::PageMove(id, d);
                    tabs.push(row('\u{E7C3}', "", "", Ctl::Texts(vec![(Txt::Page(id), p.name.clone(), tr("Name", "Name"), 200.0)], vec![('\u{E70E}', mv(-1), i > 0), ('\u{E70D}', mv(1), i + 1 < n), ('\u{E711}', Act::PageRemove(id), true)])));
                    let v = crate::menu::when_names();
                    let now = v.iter().find(|x| x.0 == p.when).map_or("", |x| x.1);
                    tabs.push(row(' ', tr("Beim Öffnen", "On opening"), &p.name, Ctl::Choice(now.into(), v.into_iter().map(|(w, n)| Item::new(' ', n, Act::set(move |c| if let Some(p) = c.pages.iter_mut().find(|p| p.id == id) { p.when = w })).check(w == p.when)).collect())).of(true));
                }
                if n < MAX_PAGES {
                    tabs.push(row('\u{E710}', tr("Neue Seite", "New page"), tr("Reiter über den Anheftungen, etwa „Arbeit“ und „Spielen“. Programme per Rechtsklick oder Ziehen auf den Reiter dorthin.", "Tabs above the pins, such as “Work” and “Games”. Programs get there by right-clicking or by dragging them onto the tab."), Ctl::Buttons(vec![(tr("Hinzufügen", "Add").into(), Act::set(|c| { c.add_page(tr("Seite", "Page")); }), false)])));
                }
                let mut hidden = Vec::new();
                for t in &c.hidden {
                    let u = t.clone();
                    let mut r = row(' ', &self.app_name(t), "", Ctl::Buttons(vec![(tr("Wieder zeigen", "Show again").into(), Act::HideApp(u, false), false)]));
                    r.icon = t.clone();
                    hidden.push(r);
                }
                if hidden.is_empty() {
                    hidden.push(row('\u{ED1A}', tr("Keine", "None"), tr("Rechtsklick auf ein Programm, dann „ausblenden“", "Right-click a program, then “Hide”"), Ctl::None));
                }
                hidden.push(row('\u{E721}', tr("In der Suche trotzdem finden", "Still find them in the search"), "", toggle(c.find_hidden, |c, v| c.find_hidden = v)));
                vec![
                    (tr("Aufbau", "Layout").into(), look),
                    (if hub { tr("Anzeigen in der Zentrale", "Shown in the hub") } else { tr("Anzeigen über den Programmen", "Shown above the programs") }.into(), extra),
                    (tr("Seiten", "Pages").into(), tabs),
                    (
                        tr("Knöpfe und Teile", "Buttons and parts").into(),
                        vec![
                            row('\u{E71D}', tr("Knopf „Alle Programme“", "Button “All programs”"), tr("Ohne ihn bleiben Suche und Anheftungen. Die Liste gibt es dann per Rechtsklick im Menü.", "Without it, search and pins remain. The list is then behind a right click in the menu."), toggle(c.all_button, |c, v| c.all_button = v)),
                            row('\u{E7E8}', tr("Knopf „Ein/Aus“", "Button “Power”"), tr("Ohne ihn per Rechtsklick im Menü", "Without it, by right-clicking in the menu"), toggle(c.power_button, |c, v| c.power_button = v)),
                            row('\u{E77B}', tr("Konto zeigen", "Show account"), tr("Bei „Zwei Spalten“, „Raster“ und „Zentrale“", "With “Two columns”, “Grid” and “Hub”"), toggle(c.show_user, |c, v| c.show_user = v)),
                            row('\u{E8A9}', tr("Symbolleiste", "Side bar"), tr("Die Einträge bleiben gemerkt", "Its entries are kept"), toggle(c.side_bar, |c, v| c.side_bar = v)),
                            row('\u{E721}', tr("Suchfeld", "Search box"), tr("„Beim Tippen“: Es erscheint mit dem ersten Buchstaben. Bei „Suchleiste“ bleibt es immer.", "“When typing”: it appears with the first letter. With “Search bar” it always stays."), seg(c.search_box, &[(SearchBox::Always, tr("Immer", "Always")), (SearchBox::Typing, tr("Beim Tippen", "When typing"))], |c, v| c.search_box = v)),
                            row(' ', tr("Platz des Suchfelds", "Place of the search box"), "", seg(c.search_pos, &[(SearchPos::Auto, tr("Automatisch", "Automatic")), (SearchPos::Top, tr("Oben", "Top")), (SearchPos::Bottom, tr("Unten", "Bottom"))], |c, v| c.search_pos = v)).of(true),
                            row('\u{E710}', tr("Plus neben den Reitern", "Plus beside the tabs"), tr("Legt eine neue Seite an", "Adds a new page"), toggle(c.page_button, |c, v| c.page_button = v)),
                            row('\u{E76C}', tr("Pfeil am Ende einer Zeile", "Arrow at the end of a row"), tr("Öffnet dasselbe wie ein Rechtsklick", "Opens the same as a right click"), toggle(c.row_arrow, |c, v| c.row_arrow = v)),
                        ],
                    ),
                    (
                        tr("Inhalt", "Contents").into(),
                        vec![
                            row('\u{E81C}', tr("Häufig verwendete zeigen", "Show most used"), tr("Zählt nur auf diesem PC, was du hier startest", "Counts only on this PC what you start here"), toggle(c.most_used, |c, v| c.most_used = v)),
                            row('\u{E734}', tr("Neue Programme markieren", "Mark new programs"), tr("Mit einem Punkt, drei Tage lang oder bis zum ersten Start", "With a dot, for three days or until first started"), toggle(c.mark_new, |c, v| c.mark_new = v)),
                        ],
                    ),
                    (tr("Ausgeblendete Programme", "Hidden programs").into(), hidden),
                    (
                        tr("Beim Öffnen", "On opening").into(),
                        vec![
                            row('\u{E7C3}', tr("Zuletzt gewählte Seite", "Page chosen last"), tr("Aus: immer „Alle“. Seiten mit eigener Uhrzeit gehen vor.", "Off: always “All”. Pages with hours of their own come first."), toggle(c.last_page, |c, v| c.last_page = v)),
                            row('\u{E71D}', tr("„Alle Programme“, wenn es zuletzt offen war", "“All programs” if it was open last"), "", toggle(c.last_view, |c, v| c.last_view = v)),
                        ],
                    ),
                    (
                        tr("Platz auf dem Bildschirm", "Place on the screen").into(),
                        vec![
                            row('\u{E819}', tr("Öffnet", "Opens"), "", seg(c.place, &[(Place::Auto, tr("Am Startknopf", "At the button")), (Place::Left, tr("Links", "Left")), (Place::Center, tr("Mitte", "Centre")), (Place::Screen, tr("Bildschirmmitte", "Screen centre"))], |c, v| c.place = v)),
                            row('\u{E8AB}', tr("Abstand zur Taskleiste", "Gap to the taskbar"), "", slide(c.gap, 0, 60, 2, " px", |c, v| c.gap = v)),
                        ],
                    ),
                ]
            }
            1 => {
                let modes = [(Mode::Auto, tr("Wie Windows", "Like Windows")), (Mode::Light, tr("Hell", "Light")), (Mode::Warm, tr("Warm", "Warm")), (Mode::Dark, tr("Dunkel", "Dark"))];
                let mut look = vec![
                    row('\u{E793}', tr("Design", "Theme"), "", seg(c.mode, &modes, |c, v| c.mode = v)),
                    row('\u{E790}', tr("Farbe des Menüs", "Menu colour"), tr("Die Schrift wird von selbst hell oder dunkel", "The text turns light or dark by itself"), Ctl::Colours(c.color, true, Rc::new(|c, v| c.color = v), Paint::Menu)),
                    row(' ', tr("Verläuft nach", "Runs into"), "", Ctl::Colours(c.color2, true, Rc::new(|c, v| c.color2 = v), Paint::Second)).of(c.color.is_some()),
                    row('\u{E8D2}', tr("Farbe der Schrift", "Text colour"), tr("Gilt nur, wenn sie auf dem Menü gut lesbar ist", "Counts only where it is easy to read on the menu"), Ctl::Colours(c.ink, true, Rc::new(|c, v| c.ink = v), Paint::Ink)),
                    row('\u{E771}', tr("Akzentfarbe", "Accent colour"), "", Ctl::Colours(c.accent, true, Rc::new(|c, v| c.accent = v), Paint::Accent)),
                ];
                look.push(row('\u{E81E}', tr("Hintergrund", "Background"), if c.glass == Glass::Acrylic && ui::glass_now(Glass::Acrylic) != Glass::Acrylic { tr("In Windows sind die Transparenzeffekte aus, darum deckend", "Transparency effects are off in Windows, so it is solid") } else { "" }, seg(c.glass, &[(Glass::Acrylic, tr("Milchglas", "Frosted")), (Glass::Clear, tr("Durchsichtig", "Clear")), (Glass::Solid, tr("Deckend", "Solid"))], |c, v| c.glass = v)));
                look.push(row(' ', tr("Deckkraft", "Opacity"), "", slide(c.opacity, 10, 100, 5, " %", |c, v| c.opacity = v)).of(c.glass != Glass::Solid));
                look.push(row('\u{E7B5}', tr("Hintergrundbild von Windows", "Windows’ wallpaper"), tr("Liegt hinter dem Menü und wechselt mit", "Lies behind the menu and changes along"), toggle(c.wallpaper, |c, v| c.wallpaper = v)));
                let mut pic = vec![button(if c.picture.is_empty() { tr("Auswählen …", "Choose …") } else { tr("Ändern …", "Change …") }, Do::MenuPicture)];
                if !c.picture.is_empty() {
                    pic.push((tr("Entfernen", "Remove").into(), Act::set(|c| c.picture.clear()), false));
                }
                let name = std::path::Path::new(&c.picture).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                look.push(row('\u{E91B}', tr("Bild im Hintergrund", "Background picture"), &name, Ctl::Buttons(pic)));
                look.last_mut().unwrap().dim = c.wallpaper;
                if !c.picture.is_empty() || c.wallpaper {
                    let fx = [(Effect::Plain, tr("Ohne", "None")), (Effect::Blur, tr("Milchglas", "Frosted")), (Effect::Vignette, tr("Dunkler Rand", "Dark edge")), (Effect::Gray, tr("Grau", "Grey")), (Effect::Dim, tr("Dunkler", "Dimmed"))];
                    look.push(row(' ', tr("Wirkung", "Effect"), "", seg(c.effect, &fx, |c, v| c.effect = v)).of(true));
                    look.push(row(' ', tr("Stärke des Bildes", "Picture strength"), "", slide(c.picture_strength, 5, 100, 5, " %", |c, v| c.picture_strength = v)).of(true));
                }
                let mut ready = vec![row('\u{E790}', tr("Mit einem Klick", "With one click"), tr("Ändert nur Farben, Hintergrund und Ecken. „Standard“ ist das Aussehen vom Anfang.", "Changes only colours, background and corners. “Standard” is the look from the beginning."), Ctl::Designs)];
                if self.usage.old_look.is_some() {
                    ready.push(row('\u{E7A7}', tr("Voriges Aussehen", "Previous look"), "", Ctl::Buttons(vec![(tr("Zurückholen", "Bring back").into(), Act::Design(None), false)])));
                }
                let room = c.designs.len() < crate::designs::MAX;
                let mut keep = Vec::new();
                if room {
                    keep.push((tr("Merken", "Keep").into(), Act::DesignKeep, false));
                    keep.push(button(tr("Aus Datei …", "From a file …"), Do::DesignOpen));
                }
                let mut mine = vec![row('\u{E74E}', tr("Jetziges Aussehen merken", "Keep the present look"), if room { tr("Farben, Aufbau, Symbolleiste und Startknopf unter einem Namen", "Colours, layout, side bar and start button under a name") } else { tr("Mehr Designs gehen nicht, erst eines entfernen", "No more designs are possible, remove one first") }, Ctl::Buttons(keep))];
                if !c.designs.is_empty() {
                    mine.push(row(' ', "", "", Ctl::Mine).of(true));
                }
                if let Some(d) = self.design_open() {
                    let sure = |over: bool| self.set.drop.is_some_and(|x| (x.0, x.2) == (d.id, over));
                    mine.push(row(' ', tr("Name", "Name"), "", Ctl::Texts(vec![(Txt::Design(d.id), d.name.clone(), tr("Name des Designs", "Name of the design"), 310.0)], Vec::new())).of(true));
                    let mut b = Vec::new();
                    if !c.wears(&d.look) {
                        b.push((if sure(true) { tr("Wirklich überschreiben", "Really overwrite") } else { tr("Jetziges Aussehen übernehmen", "Take over the present look") }.into(), Act::DesignOver(d.id), sure(true)));
                    }
                    b.push(button(tr("Als Datei weitergeben …", "Pass on as a file …"), Do::DesignSave(d.id)));
                    b.push((if sure(false) { tr("Wirklich entfernen", "Really remove") } else { tr("Entfernen", "Remove") }.into(), Act::DesignDrop(d.id), sure(false)));
                    mine.push(row(' ', "", "", Ctl::Buttons(b)).of(true));
                }
                let turns = c.day_night != DayNight::Off;
                let any = |now: u32, set: fn(&mut Config, u32)| {
                    let mut v: Vec<Item> = (0..crate::looks::designs().len() as u32).chain(c.designs.iter().map(|d| d.id)).map(|n| Item::new('\u{E790}', &crate::designs::design_name(c, n), Act::set(move |c| set(c, n))).check(n == now)).collect();
                    if let Some(i) = v.get_mut(crate::looks::designs().len()) {
                        i.sep = true;
                    }
                    Ctl::Choice(crate::designs::design_name(c, now), v)
                };
                let hours = |now: u32, (a, b): (u32, u32), set: fn(&mut Config, u32)| {
                    let n = |m: u32| crate::widgets::time_text(m / 60, m % 60);
                    Ctl::Choice(n(now), (a..=b).step_by(30).map(|m| Item::new('\u{E823}', &n(m), Act::set(move |c| set(c, m))).check(m == now)).collect())
                };
                let mut day = vec![row('\u{E706}', tr("Zwei Designs im Wechsel", "Two designs taking turns"), if c.day_night == DayNight::Windows { tr("Ist Windows hell, gilt es als Tag", "While Windows is light, it counts as day") } else { tr("Am Tag das eine, abends das andere", "One by day, the other in the evening") }, seg(c.day_night, &[(DayNight::Off, tr("Aus", "Off")), (DayNight::Hours, tr("Nach Uhrzeit", "By the hour")), (DayNight::Windows, tr("Mit Windows", "With Windows"))], |c, v| c.day_night = v))];
                if turns {
                    let (own, both) = (c.day.max(c.night) >= crate::designs::OWN, c.day.min(c.night) >= crate::designs::OWN);
                    day.push(row(' ', tr("Am Tag", "By day"), tr("Von Hand Geändertes bleibt bis zum nächsten Wechsel", "What you change by hand stays until the next change"), any(c.day, |c, v| c.day = v)).of(true));
                    day.push(row(' ', tr("In der Nacht", "At night"), if own && !both { tr("Nur die Farben wechseln. Aufbau und Startknopf wechseln mit, wenn beide eigene Designs sind.", "Only the colours change. Layout and start button change too if both are own designs.") } else { "" }, any(c.night, |c, v| c.night = v)).of(true));
                }
                if c.day_night == DayNight::Hours {
                    day.push(row(' ', tr("Tag ab", "Day from"), "", hours(c.day_from, crate::designs::DAY, |c, v| c.day_from = v)).of(true));
                    day.push(row(' ', tr("Nacht ab", "Night from"), "", hours(c.night_from, crate::designs::NIGHT, |c, v| c.night_from = v)).of(true));
                }
                vec![
                    (tr("Fertige Designs", "Ready designs").into(), ready),
                    (tr("Eigene Designs", "Own designs").into(), mine),
                    (tr("Tag und Nacht", "Day and night").into(), day),
                    (tr("Farben", "Colours").into(), look),
                    (
                        tr("Form", "Shape").into(),
                        vec![
                            row('\u{E739}', tr("Ecken", "Corners"), "", seg(c.corner, &[(Corner::Round, tr("Rund", "Round")), (Corner::Small, tr("Leicht rund", "Slightly round")), (Corner::Square, tr("Eckig", "Square"))], |c, v| c.corner = v)),
                            row('\u{E8A3}', tr("Größe des Menüs", "Menu size"), tr("Zusätzlich zur Skalierung von Windows", "On top of Windows’ scaling"), slide(c.scale, 80, 200, 5, " %", |c, v| c.scale = v)),
                            row('\u{E916}', tr("Bewegung", "Motion"), "", seg(c.motion, &[(Motion::Auto, tr("Wie Windows", "Like Windows")), (Motion::On, tr("An", "On")), (Motion::Off, tr("Aus", "Off"))], |c, v| c.motion = v)),
                        ],
                    ),
                ]
            }
            2 => {
                let mut v = vec![
                    row('\u{E7C4}', tr("Eigenes Symbol zeigen", "Show own symbol"), tr("Liegt über dem Startknopf von Windows. Endet Gimbo Start, ist der alte sofort wieder da.", "Lies over Windows’ start button. When Gimbo Start ends, the old one is back at once."), toggle(c.button, |c, v| c.button = v)),
                    row(' ', "", "", Ctl::Bar).of(c.button),
                    row(' ', tr("Symbol", "Symbol"), "", Ctl::Styles).of(c.button),
                ];
                if c.button_style == Style::Image {
                    let name = std::path::Path::new(&c.button_picture).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    v.push(row(' ', tr("Bild", "Picture"), &if name.is_empty() { tr("PNG, JPG oder ICO. Drei gleiche Teile untereinander zeigen normal, Maus darüber, geöffnet.", "PNG, JPG or ICO. Three equal parts below each other show normal, pointed at, open.").to_string() } else { name }, Ctl::Buttons(vec![button(tr("Auswählen …", "Choose …"), Do::ButtonPicture)])).of(c.button));
                }
                v.push(row(' ', tr("Größe", "Size"), "", seg(c.button_size, &[(Size::Small, tr("Klein", "Small")), (Size::Medium, tr("Mittel", "Medium")), (Size::Large, tr("Groß", "Large"))], |c, v| c.button_size = v)).of(c.button));
                if c.button_style != Style::Image {
                    v.push(row(' ', tr("Farbe", "Colour"), "", seg(c.button_tone, &[(Tone::Auto, tr("Passend zur Leiste", "To match")), (Tone::Accent, tr("Akzent", "Accent")), (Tone::Custom, tr("Eigene", "Own"))], |c, v| c.button_tone = v)).of(c.button));
                    if c.button_tone == Tone::Custom {
                        v.push(row(' ', tr("Eigene Farbe", "Own colour"), "", Ctl::Colours(Some(c.button_color), false, Rc::new(|c, v| c.button_color = v.unwrap_or(c.button_color)), Paint::Button)).of(c.button));
                    }
                }
                v.push(row(' ', tr("Auf allen Bildschirmen", "On all screens"), tr("Aus: nur auf der Haupttaskleiste", "Off: only on the main taskbar"), toggle(c.button_all, |c, v| c.button_all = v)).of(c.button));
                vec![(tr("Symbol auf der Taskleiste", "Symbol on the taskbar").into(), v)]
            }
            3 => {
                // (the search bar shows no pages, so none of their bars)
                let paged = c.layout != Layout::Compact;
                let (of, bar) = (self.set.bar, c.bar(self.set.bar));
                let n = bar.len();
                let across = matches!(c.layout, Layout::Grid | Layout::Hub | Layout::Compact);
                let forms = |all: bool| {
                    let mut v = vec![(Some(Form::Plain), tr("Ohne", "None")), (Some(Form::Tint), tr("Hauch", "Tinted")), (Some(Form::Tile), tr("Kachel", "Tile")), (Some(Form::Circle), tr("Kreis", "Circle"))];
                    if all {
                        v.insert(0, (None, tr("Wie die Leiste", "As the bar")));
                    }
                    v
                };
                let mut look = Vec::new();
                if !c.side_bar {
                    look.push(row('\u{E8A9}', tr("Symbolleiste zeigen", "Show the side bar"), tr("Sie ist gerade ausgeblendet", "It is hidden at the moment"), toggle(false, |c, v| c.side_bar = v)));
                }
                look.push(row('\u{E790}', tr("Mit einem Klick", "With one click"), tr("Gilt für alle Einträge ohne eigene Farbe oder Form", "For all entries without a colour or shape of their own"), Ctl::Rails));
                let only = if c.mono_icons { "" } else { tr("Nur für schlichte Symbole", "Only for plain icons") };
                look.push(row(' ', tr("Form", "Shape"), only, seg(Some(c.side_form), &forms(false), |c, v| c.side_form = v.unwrap_or_default())).of(true));
                look.push(row(' ', tr("Farbe", "Colour"), only, seg(c.side_tone, &[(SideTone::Text, tr("Wie die Schrift", "As the text")), (SideTone::Accent, tr("Akzent", "Accent")), (SideTone::Colourful, tr("Bunt", "Colourful")), (SideTone::Custom, tr("Eigene", "Own"))], |c, v| c.side_tone = v)).of(true));
                if c.side_tone == SideTone::Custom {
                    look.push(row(' ', tr("Eigene Farbe", "Own colour"), "", Ctl::Colours(Some(c.side_color), false, Rc::new(|c, v| c.side_color = v.unwrap_or(c.side_color)), Paint::Bar)).of(true));
                }
                look.push(row('\u{E8B9}', tr("Schlichte Symbole", "Plain icons"), tr("Aus: Einträge ohne eigenes Symbol zeigen die bunten von Windows", "Off: entries without an icon of their own show Windows’ coloured ones"), toggle(c.mono_icons, |c, v| c.mono_icons = v)));
                look.push(row('\u{E91B}', tr("Größe der Symbole", "Icon size"), "", slide(c.side_size, 16, 28, 1, " px", |c, v| c.side_size = v)));
                look.push(row('\u{E8AB}', tr("Abstand", "Spacing"), "", slide(c.side_gap, 0, 24, 2, " px", |c, v| c.side_gap = v)));
                look.push(row('\u{E819}', tr("Platz in der Leiste", "Place in the bar"), "", seg(c.side_place, &[(SidePlace::Auto, tr("Automatisch", "Automatic")), (SidePlace::Start, if across { tr("Links", "Left") } else { tr("Oben", "Top") }), (SidePlace::Middle, tr("Mitte", "Middle")), (SidePlace::End, if across { tr("Rechts", "Right") } else { tr("Unten", "Bottom") })], |c, v| c.side_place = v)));
                let mut names = row('\u{E8D2}', tr("Namen neben den Symbolen", "Names beside the icons"), tr("Bei „Schlank“ und „Liste und Kacheln“, die Leiste wird dafür breiter. „Zwei Spalten“ zeigt sie immer.", "With “Slim” and “List and tiles”, the bar gets wider for it. “Two columns” always shows them."), toggle(c.side_names, |c, v| c.side_names = v));
                names.dim = !matches!(c.layout, Layout::Slim | Layout::Tiles);
                look.push(names);

                let mut v = Vec::new();
                for (i, s) in bar.iter().enumerate() {
                    let line = s.is_line();
                    let own = if line { String::new() } else { self.app_name(&s.target) };
                    let label = if line { tr("Trennlinie", "Line").to_string() } else if s.name.is_empty() { own.clone() } else { s.name.clone() };
                    let mv = |to: usize| Act::SideMove(i, s.target.clone(), to);
                    let mut g = Vec::new();
                    if !line {
                        g.push(('\u{E70F}', Act::Do(Do::SideOpen(s.target.clone())), true));
                        if known::folder_of(&s.target).is_some_and(|d| util::is_dir(&d)) {
                            g.push(('\u{E8FD}', Act::side(i, s, |s| s.menu = !s.menu), true));
                        }
                    }
                    g.push(('\u{E70E}', mv(i.saturating_sub(1)), i > 0));
                    g.push(('\u{E70D}', mv(i + 2), i + 1 < n));
                    g.push(('\u{E711}', Act::SideDrop(i, s.target.clone()), true));
                    let mut r = row(if line { '\u{E738}' } else { ' ' }, &label, if s.menu { tr("Öffnet als Menü", "Opens as a menu") } else if crate::menu::as_admin(s) { tr("Startet als Administrator", "Starts as administrator") } else { "" }, Ctl::Glyphs(g));
                    r.side = Some(i);
                    v.push(r);
                    if line || self.set.open != s.target {
                        continue;
                    }
                    let t = s.target.clone();
                    v.push(row(' ', tr("Name", "Name"), "", Ctl::Texts(vec![(Txt::Side(i), s.name.clone(), "", 220.0)], vec![])).of(true));
                    if crate::menu::can_admin(&t) {
                        let way = [(false, tr("Normal", "Normally")), (true, tr("Als Administrator", "As administrator"))].map(|(on, n)| (n.to_string(), s.admin == on, Act::side(i, s, move |s| s.admin = on)));
                        v.push(row(' ', tr("Starten", "Start"), tr("Als Administrator fragt Windows jedes Mal nach. Apps, die das nicht können, starten normal.", "As administrator, Windows asks every time. Apps that cannot do it start normally."), Ctl::Seg(way.into())).of(true));
                    }
                    let mut b = vec![button(tr("Eigenes Bild …", "Own picture …"), Do::SideIcon(i, t.clone(), false)), button(tr("Von einem Programm …", "From a program …"), Do::SideIcon(i, t.clone(), true))];
                    if known::find(&t).is_some_and(|k| !crate::menu::known_icon(k).is_empty()) {
                        b.push((tr("Original", "Original").into(), Act::side(i, s, |s| { s.glyph.clear(); s.icon = ORIGINAL.into() }), s.icon == ORIGINAL));
                    }
                    if s.is_own() {
                        b.push((tr("Zurücksetzen", "Reset").into(), Act::side(i, s, Side::plain), false));
                    }
                    let now = if s.sign().is_some() { tr("Aus der Sammlung", "From the collection").to_string() } else if s.icon == ORIGINAL { tr("Das bunte von Windows", "Windows’ coloured one").into() } else if !s.icon.is_empty() { std::path::Path::new(&s.icon).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { tr("Wie vorgegeben", "As given").into() };
                    v.push(row(' ', tr("Symbol", "Icon"), &now, Ctl::Buttons(b)).of(true));
                    v.push(row(' ', tr("Sammlung", "Collection"), "", Ctl::Texts(vec![(Txt::Sign, self.set.sign.clone(), tr("Symbol suchen", "Find an icon"), 220.0)], vec![])).of(true));
                    v.push(row(' ', "", "", Ctl::Signs(i, t.clone(), s.sign(), crate::signs::find(&self.set.sign))).of(true));
                    let u = t.clone();
                    v.push(row(' ', tr("Farbe", "Colour"), tr("Nur für Symbole aus der Sammlung und schlichte", "Only for icons from the collection and plain ones"), Ctl::Colours(s.color, true, Rc::new(move |c, v| if let Some(s) = c.bar_mut(of).get_mut(i).filter(|s| s.target == u) { s.color = v }), Paint::Side(i))).of(true));
                    let form = forms(true).into_iter().map(|(f, n)| (n.to_string(), s.form == f, Act::side(i, s, move |s| s.form = f))).collect();
                    v.push(row(' ', tr("Form", "Shape"), "", Ctl::Seg(form)).of(true));
                }
                if v.is_empty() {
                    v.push(row('\u{E946}', tr("Noch nichts in der Leiste", "Nothing in the bar yet"), "", Ctl::None));
                }
                let full = n >= crate::cfg::MAX_SIDE;
                let free: Vec<Item> = known::ALL.iter().filter(|k| !bar.iter().any(|s| s.target.strip_prefix("known:") == Some(k.key))).map(|k| Item::new(k.glyph, k.name(), Act::SideAdd(format!("known:{}", k.key)))).collect();
                // which page's: only where there are pages, and of their own only where they have one
                let page = c.pages.iter().find(|p| p.id == of);
                let mut whose = Vec::new();
                if !c.pages.is_empty() {
                    let all = tr("Alle Seiten", "All pages");
                    let mut v = vec![Item::new('\u{E8A9}', all, Act::SideBar(0)).check(page.is_none())];
                    v.extend(c.pages.iter().map(|p| Item::new('\u{E7C3}', &p.name, Act::SideBar(p.id)).check(p.id == of)));
                    v[1].sep = true;
                    whose.push(row('\u{E7C3}', tr("Leiste von", "Bar of"), if !paged { tr("Das Layout „Suchleiste“ zeigt keine Seiten, nur diese gemeinsame Leiste", "The “Search bar” layout shows no pages, only this shared bar") } else { tr("Jede Seite kann eine eigene haben, etwa andere Einträge bei „Arbeit“ als bei „Spiele“", "Every page can have its own, such as other entries for “Work” than for “Games”") }, Ctl::Choice(page.map_or(all.into(), |p| p.name.clone()), v)));
                    whose[0].dim = !paged;
                    if let Some(p) = page {
                        let own = p.side.is_some();
                        whose.push(row(' ', tr("Eigene Leiste für diese Seite", "A bar of its own for this page"), if own { tr("Aus: Sie zeigt wieder die gemeinsame, ihre Einträge gehen verloren", "Off: it shows the shared one again, its own entries are lost") } else { tr("Sie zeigt die gemeinsame. Die eigene beginnt mit deren Einträgen.", "It shows the shared one. Its own begins with the same entries.") }, Ctl::Toggle(own, Act::SideOwn(p.id, !own))).of(true));
                    }
                }
                let shared = page.is_some_and(|p| p.side.is_none());
                let mut all = if whose.is_empty() { Vec::new() } else { vec![(tr("Seite", "Page").into(), whose)] };
                all.extend([
                    (tr("Aussehen der Leiste", "Look of the bar").into(), look),
                    (
                        tr("Hinzufügen", "Add").into(),
                        if full { vec![row('\u{E710}', tr("Die Symbolleiste ist voll", "The side bar is full"), tr("Erst einen Eintrag entfernen", "Remove an entry first"), Ctl::None)] } else { vec![row('\u{E710}', tr("Neuer Eintrag", "New entry"), tr("Programme gehen auch per Rechtsklick im Menü", "Programs also by right-clicking them in the menu"), Ctl::Buttons(vec![button(tr("Programm …", "Program …"), Do::AddFile), button(tr("Ordner …", "Folder …"), Do::AddFolder), (tr("Trennlinie", "Line").into(), Act::SideAdd("-".into()), false)])), row(' ', tr("Ort oder Werkzeug von Windows", "Place or tool of Windows"), "", Ctl::Choice(tr("Auswählen", "Choose").into(), free)).of(true), row('\u{E774}', tr("Webseite", "Web site"), "", Ctl::Texts(vec![(Txt::Site, self.set.site.clone(), "https://example.org", 240.0)], vec![('\u{E710}', Act::Do(Do::AddSite), site(&self.set.site).is_some())]))] },
                    ),
                    (tr("Einträge · zum Ordnen ziehen, zum Anpassen anklicken", "Entries · drag to sort, click to change").into(), v),
                ]);
                if shared {
                    all.truncate(2);
                }
                all
            }
            4 => {
                let mut fl = vec![row('\u{E8A5}', tr("Dateien finden", "Find files"), tr("Liest die Ordner beim Suchen selbst und vergisst sie danach. Kein Index, kein Dienst.", "Reads the folders itself while searching and forgets them afterwards. No index, no service."), toggle(c.find_files, |c, v| c.find_files = v))];
                for (i, d) in c.folders.iter().enumerate() {
                    let name = known::find(d).map(|k| k.name().to_string()).unwrap_or_else(|| d.clone());
                    fl.push(row(' ', &name, "", Ctl::Glyphs(vec![('\u{E711}', Act::set(move |c| if i < c.folders.len() { c.folders.remove(i); }), true)])).of(c.find_files));
                }
                fl.push(row(' ', tr("Weiterer Ordner", "Another folder"), "", Ctl::Buttons(vec![button(tr("Hinzufügen …", "Add …"), Do::AddSearchFolder)])).of(c.find_files));
                fl.push(row('\u{E8FF}', tr("Vorschau neben dem Menü", "Preview beside the menu"), tr("Bild, erste Zeilen, Größe und Datum der gewählten Datei", "Picture, first lines, size and date of the chosen file"), toggle(c.peek, |c, v| c.peek = v)).of(c.find_files));
                let mut own = Vec::new();
                for (i, b) in c.bangs.iter().enumerate() {
                    own.push(row('!', "", "", Ctl::Texts(vec![(Txt::Key(i), b.key.clone(), tr("Kürzel", "Letters"), 84.0), (Txt::Url(i), b.url.clone(), "https://example.org/?q=%s", 330.0)], vec![('\u{E711}', Act::set(move |c| if i < c.bangs.len() { c.bangs.remove(i); }), true)])));
                }
                if c.bangs.len() < 50 {
                    own.push(row('\u{E710}', tr("Neues Kürzel", "New shortcut"), tr("„!k katzen“ sucht dann dort. %s steht für den Suchtext. Eingebaut sind schon !g, !yt, !w und mehr: im Menü „!“ tippen.", "“!k cats” then searches there. %s stands for the text. Built in are !g, !yt, !w and more: type “!” in the menu."), Ctl::Buttons(vec![(tr("Hinzufügen", "Add").into(), Act::set(|c| c.bangs.push(Default::default())), false)])));
                }
                let mut order = vec![row('\u{E8FD}', tr("Höchstens so viele Programme", "At most this many programs"), "", slide(c.find_count, 3, 20, 1, "", |c, v| c.find_count = v))];
                let n = c.find_order.len();
                for (i, p) in c.find_order.iter().enumerate() {
                    let mv = |a: usize, b: usize| Act::set(move |c| if a.max(b) < c.find_order.len() { c.find_order.swap(a, b) });
                    let on = match p {
                        Part::Apps => true,
                        Part::Settings => c.find_settings,
                        Part::Install => c.find_install,
                        Part::Files => c.find_files,
                        Part::Web => c.find_web,
                    };
                    let mut r = row(' ', &format!("{}. {}", i + 1, part_name(*p)), if on { "" } else { tr("Ist ausgeschaltet", "Is switched off") }, Ctl::Glyphs(vec![('\u{E70E}', mv(i, i.saturating_sub(1)), i > 0), ('\u{E70D}', mv(i, i + 1), i + 1 < n)]));
                    r.indent = true;
                    order.push(r);
                }
                let en: Vec<_> = Engine::ALL.iter().map(|e| (*e, search::engine_name(*e))).collect();
                vec![
                    (tr("Dateien", "Files").into(), fl),
                    (
                        tr("Mehr finden", "Find more").into(),
                        vec![
                            row('\u{E8A7}', tr("Offene Fenster", "Open windows"), tr("Wer den Namen eines laufenden Programms tippt, wechselt mit der Eingabetaste dorthin", "Type the name of a running program and Enter takes you to its window"), toggle(c.find_windows, |c, v| c.find_windows = v)),
                            row('\u{E713}', tr("Einstellungen von Windows", "Windows settings"), tr("Auch die Aufgaben der Systemsteuerung", "Including the tasks of the Control Panel"), toggle(c.find_settings, |c, v| c.find_settings = v)),
                            row('\u{E896}', tr("Programme zum Installieren", "Programs to install"), if crate::winget::there() || self.demo { tr("Gibt es kein Programm mit diesem Namen, sucht winget von Windows danach. Installiert wird erst nach deinem Ja.", "When there is no program of this name, Windows’ winget looks for it. Installs only after your yes.") } else { tr("Dafür fehlt winget (App-Installer aus dem Microsoft Store)", "This needs winget (App Installer from the Microsoft Store)") }, toggle(c.find_install, |c, v| c.find_install = v)),
                            row('\u{E774}', tr("Suche im Web anbieten", "Offer a web search"), tr("Erst beim Auswählen geht dein Text an die Suchmaschine", "Your text goes to the search engine only when you choose it"), toggle(c.find_web, |c, v| c.find_web = v)),
                            row(' ', tr("Suchmaschine", "Search engine"), "", choice(c.engine, &en, |c, v| c.engine = v)).of(c.find_web),
                        ],
                    ),
                    (tr("Reihenfolge der Treffer", "Order of the hits").into(), order),
                    (tr("Eigene Webkürzel", "Own web shortcuts").into(), own),
                    (
                        tr("Gut zu wissen", "Good to know").into(),
                        vec![row('\u{E8EF}', tr("Rechnen", "Calculate"), tr("„12,5*3“ oder „(2+3)^2“ eintippen, Eingabe kopiert das Ergebnis", "Type “12.5*3” or “(2+3)^2”, Enter copies the result"), Ctl::None), row('\u{E756}', tr("Befehle", "Commands"), tr("„ping 1.1.1.1“, „cmd“ oder einen Pfad eintippen. Strg+Umschalt+Eingabe startet als Administrator.", "Type “ping 1.1.1.1”, “cmd” or a path. Ctrl+Shift+Enter starts as administrator."), Ctl::None)],
                    ),
                ]
            }
            5 => {
                let mid = [(Middle::Nothing, tr("Nichts", "Nothing")), (Middle::AllApps, tr("Alle Programme", "All programs")), (Middle::Settings, tr("Diese Einstellungen", "These settings")), (Middle::TaskManager, tr("Task-Manager", "Task Manager")), (Middle::Windows, tr("Startmenü von Windows", "Windows’ Start menu"))];
                let mut power = Vec::new();
                let pw: Vec<_> = PowerDo::ALL.iter().map(|p| (*p, power_name(*p))).collect();
                power.push(                    row('\u{E7E8}', tr("Ein Klick", "One click"), tr("Rechtsklick zeigt immer die Auswahl", "A right click always shows the choices"), choice(c.power, &pw, |c, v| c.power = v)));
                power.push(row('\u{E9CE}', tr("Vorher nachfragen", "Ask first"), tr("Beim Herunterfahren, Neustarten und Abmelden", "Before shutting down, restarting and signing out"), toggle(c.power_ask, |c, v| c.power_ask = v)));
                power.push(row('\u{E916}', tr("Mit Zeitangabe", "At a later time"), tr("„In 30 Minuten“ oder „um 23:00“ in der Auswahl, in der Suche „herunterfahren in 45“", "“In 30 minutes” or “at 23:00” among the choices, in the search “shut down in 45”"), toggle(c.power_later, |c, v| c.power_later = v)));
                power.push(row('\u{E8FD}', tr("In der Auswahl", "Among the choices"), tr("Ist nichts davon an, erscheinen alle", "With none of them on, all appear"), Ctl::None));
                for p in PowerDo::ALL.iter().copied().filter(|p| *p != PowerDo::Menu) {
                    let on = !c.power_hide.contains(&p);
                    power.push(row(' ', power_name(p), "", Ctl::Toggle(on, Act::set(move |c| {
                        c.power_hide.retain(|x| *x != p);
                        if on {
                            c.power_hide.push(p);
                        }
                    }))).of(true));
                }
                vec![
                    (
                        tr("Tastatur", "Keyboard").into(),
                        vec![
                            row('\u{E770}', tr("Windows-Taste öffnet Gimbo Start", "Windows key opens Gimbo Start"), tr("Kürzel wie Win+E oder Win+L bleiben, wie sie sind", "Shortcuts such as Win+E or Win+L stay as they are"), toggle(c.win_key, |c, v| c.win_key = v)),
                            row(' ', tr("Umschalt+Windows-Taste öffnet das von Windows", "Shift+Windows key opens Windows’ own"), "", toggle(c.shift_native, |c, v| c.shift_native = v)).of(c.win_key),
                            row(' ', tr("In Vollbildspielen nicht öffnen", "Do not open in full-screen games"), "", toggle(c.quiet_fullscreen, |c, v| c.quiet_fullscreen = v)).of(c.win_key),
                            row('\u{E765}', tr("Strg+Esc", "Ctrl+Esc"), "", toggle(c.ctrl_esc, |c, v| c.ctrl_esc = v)),
                        ],
                    ),
                    (tr("Eigene Tastenkürzel", "Own shortcuts").into(), self.key_rows()),
                    (
                        tr("Maus auf dem Startknopf", "Mouse on the start button").into(),
                        vec![
                            row('\u{E962}', tr("Mittlere Taste", "Middle button"), "", choice(c.middle, &mid, |c, v| c.middle = v)),
                            row('\u{E767}', tr("Mausrad ändert die Lautstärke", "The wheel changes the volume"), tr("Solange die Maus über dem eigenen Startknopf steht", "While the pointer is over the own start button"), toggle(c.wheel_volume, |c, v| c.wheel_volume = v)).when(c.button),
                            row('\u{E8B0}', tr("Schon beim Zeigen öffnen", "Open by pointing at it"), tr("Ohne Klick, sobald die Maus auf dem eigenen Startknopf ruht", "Without a click, once the pointer rests on the own start button"), toggle(c.hover_open, |c, v| c.hover_open = v)).when(c.button),
                            row(' ', tr("Nach", "After"), "", slide(c.hover_ms, 100, 1500, 100, " ms", |c, v| c.hover_ms = v)).of(c.hover_open && c.button),
                            row('\u{E945}', tr("Rechte Taste", "Right button"), tr("Das Schnellmenü von Windows (Win+X). Mit Umschalt: diese Einstellungen.", "Windows’ quick menu (Win+X). With Shift: these settings."), Ctl::None),
                        ],
                    ),
(tr("Ein/Aus-Knopf", "Power button").into(), power),
                ]
            }
            6 => {
                let hide = auto_hide();
                vec![(
                    tr("Einstellungen von Windows, hier an einem Ort", "Windows’ own settings, here in one place").into(),
                    vec![
                        row('\u{E8E3}', tr("Ausrichtung", "Alignment"), "", tb_seg("al", &[(0, tr("Links", "Left")), (1, tr("Mitte", "Centre"))])),
                        row('\u{E721}', tr("Suche in der Taskleiste", "Search in the taskbar"), tr("Gimbo Start bringt eine eigene mit", "Gimbo Start brings its own"), tb_seg("search", &[(0, tr("Aus", "Off")), (1, tr("Symbol", "Icon")), (3, tr("Symbol und Text", "Icon and text")), (2, tr("Feld", "Box"))])),
                        row('\u{E7C4}', tr("Taskansicht", "Task view"), "", tb_toggle("view")),
                        row('\u{E8FD}', tr("Fenster zusammenfassen", "Combine windows"), "", tb_seg("glom", &[(0, tr("Immer", "Always")), (1, tr("Wenn voll", "When full")), (2, tr("Nie", "Never"))])),
                        row('\u{E823}', tr("Sekunden in der Uhr", "Seconds in the clock"), "", tb_toggle("seconds")),
                        row('\u{E711}', tr("„Task beenden“ im Rechtsklickmenü", "“End task” in the context menu"), "", tb_toggle("end")),
                        row('\u{E7F4}', tr("Taskleiste auf allen Bildschirmen", "Taskbar on all screens"), "", tb_toggle("all")),
                        row('\u{E70D}', tr("Automatisch ausblenden", "Hide automatically"), "", Ctl::Toggle(hide, act(Do::AutoHide(!hide)))),
                    ],
                )]
            }
            7 => {
                let auto = autostart();
                let sm = crate::shellmenu::on();
                let mut test = vec![row('\u{E9D9}', tr("Funktioniert alles?", "Does everything work?"), &self.check_sum(), Ctl::Buttons(if self.set.checking { Vec::new() } else { vec![button(if self.set.checks.is_some() { tr("Noch einmal", "Once more") } else { tr("Jetzt prüfen", "Check now") }, Do::Examine)] }))];
                for (i, k) in self.set.checks.iter().flatten().enumerate() {
                    use crate::health::State;
                    let l = self.check_line(k);
                    let g = match l.state {
                        State::Good => '\u{E73E}',
                        State::Off => '\u{E738}',
                        State::Bad => '\u{E7BA}',
                    };
                    let mut r = row(g, l.title, &l.sub, l.mend.map_or(Ctl::None, |(n, _)| Ctl::Buttons(vec![(n.into(), act(Do::Mend(i)), l.state == State::Bad)])));
                    r.tint = (l.state != State::Off).then_some(l.state == State::Good);
                    test.push(r);
                }
                vec![
                    (
                        "Start".into(),
                        vec![
                            row('\u{E7E8}', tr("Mit Windows starten", "Start with Windows"), "", Ctl::Toggle(auto, act(Do::Autostart(!auto)))),
                            row('\u{E718}', tr("„An Gimbo Start anheften“ im Explorer", "“Pin to Gimbo Start” in the Explorer"), tr("Rechtsklick auf Programme, Dateien, Ordner und Laufwerke. In Windows 11 unter „Weitere Optionen anzeigen“ oder mit Umschalt und Rechtsklick.", "Right-click programs, files, folders and drives. In Windows 11 below “Show more options” or with Shift and right-click."), Ctl::Toggle(sm, act(Do::ShellMenu(!sm)))),
                            row('\u{F2B7}', tr("Sprache", "Language"), "", seg(c.lang, &[(Lang::Auto, tr("Wie Windows", "Like Windows")), (Lang::De, "Deutsch"), (Lang::En, "English")], |c, v| c.lang = v)),
                        ],
                    ),
                    (
                        tr("Daten", "Data").into(),
                        vec![
                            row('\u{E74E}', tr("Einstellungen sichern", "Back up settings"), tr("Eine Datei mit allen Einstellungen und Anheftungen", "One file with all settings and pins"), Ctl::Buttons(vec![button(tr("Sichern …", "Back up …"), Do::Export), button(tr("Wiederherstellen …", "Restore …"), Do::Import)])),
                            row('\u{E72C}', tr("Auf Anfang", "Start over"), tr("Alle Einstellungen zurücksetzen. Anheftungen, Seiten, Einträge der Symbolleiste, Ausgeblendetes, eigene Designs, Kürzel und Texte bleiben.", "Resets all settings. Pins, pages, entries of the side bar, hidden programs, own designs, shortcuts and texts stay."), Ctl::Buttons(vec![(if self.set.sure.is_some() { tr("Wirklich zurücksetzen", "Really reset") } else { tr("Zurücksetzen", "Reset") }.into(), act(Do::Reset), self.set.sure.is_some())])),
                            row('\u{E838}', tr("Ordner mit den Einstellungen", "Folder with the settings"), &home, Ctl::Buttons(vec![button(tr("Öffnen", "Open"), Do::OpenHome)])),
                        ],
                    ),
                    (tr("Selbsttest", "Self-test").into(), test),
                    (tr("Beenden", "Quit").into(), vec![row('\u{F3B1}', tr("Gimbo Start beenden", "Quit Gimbo Start"), tr("Startknopf und Windows-Taste gehören danach wieder Windows", "Start button and Windows key then belong to Windows again"), Ctl::Buttons(vec![button(tr("Beenden", "Quit"), Do::Quit)]))]),
                ]
            }
            _ => self.about_rows(),
        }
    }

    fn about_rows(&self) -> Vec<Group> {
        let c = &self.cfg;
        let (status, checked) = {
            let s = self.update.lock().unwrap();
            (s.status.clone(), last_answer(s.checked, self.usage.update_answered, util::unix_now()))
        };
        let mut sub = match &status {
            Status::Idle if checked > 0 => format!("{} {}", tr("Zuletzt geprüft:", "Last checked:"), when(checked)),
            Status::Idle => tr("Noch nicht geprüft", "Not checked yet").into(),
            Status::Checking => tr("Wird geprüft …", "Checking …").into(),
            Status::Current => format!("{} {}", tr("Aktuell. Geprüft:", "Up to date. Checked:"), when(checked)),
            Status::Available(r) => format!("Version {} {}", update::ver_text(r.version), tr("ist da", "is available")),
            Status::Failed(e) => e.clone(),
            Status::Loading { done, total } => format!("{:.1} MB {} {:.1} MB", *done as f64 / 1e6, tr("von", "of"), *total as f64 / 1e6),
            Status::Installing => tr("Wird geprüft und eingesetzt …", "Checking and installing …").into(),
            Status::Staged(r, _) => format!("Version {} {}", update::ver_text(r.version), if c.updates == Updates::Auto { tr("ist geladen und kommt, sobald der PC kurz ruht", "is loaded and comes once the PC rests for a moment") } else { tr("ist geladen", "is loaded") }),
            Status::Placed => tr("Startet neu …", "Restarting …").into(),
        };
        let b = match &status {
            Status::Available(r) if r.signed => vec![(tr("Jetzt aktualisieren", "Update now").to_string(), Act::Do(Do::Install), true)],
            Status::Available(_) => {
                sub += tr(". Ohne gültige Signatur, wird nicht installiert.", ". Without a valid signature, it is not installed.");
                vec![(tr("Seite öffnen", "Open page").to_string(), link("/releases"), false), button(tr("Jetzt prüfen", "Check now"), Do::Check)]
            }
            Status::Staged(..) => vec![(tr("Jetzt neu starten", "Restart now").to_string(), Act::Do(Do::Install), true)],
            Status::Loading { .. } => vec![button(tr("Abbrechen", "Cancel"), Do::Cancel)],
            Status::Checking | Status::Installing | Status::Placed => Vec::new(),
            _ => vec![button(tr("Jetzt prüfen", "Check now"), Do::Check)],
        };
        let mut up = vec![row('\u{E895}', &format!("Gimbo Start {}", env!("CARGO_PKG_VERSION")), &sub, Ctl::Buttons(b))];
        if let Status::Available(r) | Status::Staged(r, _) = &status {
            for n in &r.news {
                up.push(row(' ', "", n, Ctl::None).of(true));
            }
        }
        up.push(row('\u{E787}', "Updates", tr("Automatisch lädt nur signierte Pakete und setzt sie ein, wenn niemand am PC ist", "Automatic loads signed packages only and installs them while nobody is at the PC"), seg(c.updates, &[(Updates::Auto, tr("Automatisch", "Automatic")), (Updates::Notify, tr("Nur Hinweis", "Notify only")), (Updates::Off, tr("Aus", "Off"))], |c, v| c.updates = v)));
        let mut hint = row('\u{EA8F}', tr("Hinweis im Menü", "Hint in the menu"), tr("Ein eigenes Symbol im Menü, solange eine neue Version wartet", "A symbol of its own in the menu while a new version is waiting"), toggle(c.update_hint, |c, v| c.update_hint = v));
        hint.dim = c.updates == Updates::Off;
        up.push(hint);
        let log = update::changelog();
        let fold = |e: &update::Entry| row(' ', "", "", Ctl::Fold(e.version.clone(), e.points.clone(), e.fixes.clone()));
        let mut news: Vec<Row> = log.iter().take(1).map(fold).collect();
        if log.len() > 1 {
            news.push(row(' ', "", "", Ctl::Fold(format!("{} · {}", tr("Frühere Versionen", "Earlier versions"), log.len() - 1), Vec::new(), Vec::new())));
            if self.set.folds.iter().any(|f| f.contains(" · ")) {
                news.extend(log.iter().skip(1).map(fold));
            }
        }
        vec![
            (tr("Programm", "Program").into(), up),
            (tr("Neuerungen", "What’s new").into(), news),
            (
                tr("Datenschutz", "Privacy").into(),
                vec![
                    row('\u{E72E}', tr("Nichts über dich geht hinaus", "Nothing about you leaves this PC"), tr("Keine Konten, keine Werbung, keine Messdaten. Zähler für häufig verwendete Programme liegen nur auf diesem PC.", "No accounts, no ads, no telemetry. Counters for most used programs stay on this PC."), Ctl::None),
                    row('\u{E774}', tr("Verbindungen ins Internet", "Internet connections"), tr("GitHub für Updates (oben abschaltbar), die Suchmaschine bei einer Websuche. winget nur, wenn du es bei der Suche einschaltest.", "GitHub for updates (switch off above), the search engine for a web search. winget only if you switch it on for the search."), Ctl::None),
                ],
            ),
            ("Info".into(), vec![row('\u{E943}', tr("Quelltext und Hilfe", "Source code and help"), "github.com/Hiarni/Gimbo-Start · GPL-3.0", Ctl::Buttons(vec![(tr("Öffnen", "Open").into(), link(""), false)]))]),
        ]
    }

    // ------------------------------------------------------------ drawing

    fn ctl_w(&mut self, c: &Ctl) -> f32 {
        match c {
            Ctl::None | Ctl::Fold(..) => 0.0,
            Ctl::Toggle(..) => 42.0,
            Ctl::Seg(v) => v.iter().map(|x| self.gfx.width(&x.0, f(12.5)).ceil() + 24.0).sum::<f32>() + 6.0,
            Ctl::Slide(..) => 230.0,
            Ctl::Buttons(v) => v.iter().map(|x| self.gfx.width(&x.0, f(12.5)).ceil() + 28.0 + 8.0).sum::<f32>() - if v.is_empty() { 0.0 } else { 8.0 },
            Ctl::Choice(s, _) => (self.gfx.width(s, f(12.5)).ceil() + 46.0).max(150.0),
            Ctl::Colours(_, none, _, _) => (SWATCH.len() + 1 + *none as usize) as f32 * 26.0,
            Ctl::Glyphs(v) => v.len() as f32 * 32.0,
            Ctl::Texts(v, g) => v.iter().map(|x| x.3 + 8.0).sum::<f32>() + g.len() as f32 * 32.0 - if g.is_empty() { 8.0 } else { 0.0 },
            _ => 9999.0,
        }
    }

    pub fn repaint_set(&self) {
        crate::say::fresh(Win::Settings);
        if !self.set.h.is_invalid() {
            unsafe {
                let _ = InvalidateRect(Some(self.set.h), None, false);
            }
        }
    }
    /// The words for the next `hot` outside a row.
    fn called(&mut self, name: &str, role: Role, on: Option<bool>) {
        self.set.part = Word { name: name.into(), role, on, ..Default::default() };
    }
    fn hot(&mut self, r: Rect, h: Hot, dim: bool) -> (bool, bool) {
        let part = std::mem::take(&mut self.set.part);
        if dim {
            return (false, false);
        }
        self.set.hot.push((r, h));
        self.set.names.push(part);
        let i = self.set.hot.len() - 1;
        (self.set.over == Some(i), self.set.down == Some(i) && self.set.over == Some(i))
    }
    fn focus_ring(&mut self, r: Rect, rad: f32, t: &Theme) {
        if self.set.focus.is_some() && self.set.focus == Some(self.set.hot.len() - 1) {
            self.gfx.frame(r.inset(-2.0, -2.0), rad + 2.0, t.link, 1.5);
        }
    }

    pub fn set_nodes(&self) -> Vec<Node> {
        let off = |i: usize, r: &Rect| i >= self.set.nav && (r.bottom() <= 0.0 || r.y >= self.set.hgt);
        self.set
            .hot
            .iter()
            .zip(&self.set.names)
            .enumerate()
            .map(|(i, ((r, _), w))| Node { key: if i < self.set.nav { w.name.clone() } else { format!("{} {}", self.set.page, w.name) }, name: w.name.clone(), more: w.more.clone(), role: w.role, r: *r, on: w.on, is: Is::At(i), off: off(i, r), value: w.value.clone(), range: w.range, ..Default::default() })
            .collect()
    }
    /// What the controls of a row are called, one for each `hot` it gives.
    fn words(&self, r: &Row) -> Vec<Word> {
        if r.off() {
            return Vec::new();
        }
        let l = &r.label;
        let join = |p: &str| if p.is_empty() || l == p { l.clone() } else if l.is_empty() { p.into() } else { format!("{l}: {p}") };
        let w = |p: &str, role: Role, on: Option<bool>| Word { name: join(p), role, on, ..Default::default() };
        let one = |p: &str, on: bool| w(p, Role::Button, Some(on));
        let signs = |v: &[(char, Act, bool)]| {
            let n = |g: char| match g {
                '\u{E70E}' => tr("nach oben", "move up"),
                '\u{E70D}' => tr("nach unten", "move down"),
                '\u{E711}' => tr("entfernen", "remove"),
                '\u{E8FD}' => tr("als Menü öffnen", "open as a menu"),
                '\u{E70F}' => tr("anpassen", "change"),
                '\u{E710}' => tr("hinzufügen", "add"),
                _ => "",
            };
            v.iter().filter(|x| x.2).map(|x| w(n(x.0), Role::Button, None)).collect::<Vec<_>>()
        };
        match &r.ctl {
            Ctl::Toggle(on, _) => vec![w("", Role::Check, Some(*on))],
            Ctl::Seg(v) => v.iter().map(|x| one(&x.0, x.1)).collect(),
            Ctl::Buttons(v) => v.iter().map(|x| w(&x.0, Role::Button, None)).collect(),
            Ctl::Glyphs(v) => signs(v),
            Ctl::Choice(n, _) => vec![Word { more: n.clone(), ..w("", Role::Button, None) }],
            Ctl::Texts(v, g) => {
                let mut o: Vec<Word> = v.iter().map(|x| Word { value: Some(x.1.clone()), ..w(x.2, Role::Edit, None) }).collect();
                o.extend(signs(g));
                o
            }
            Ctl::Layouts => layouts().into_iter().map(|(l, _, n)| one(n, self.cfg.layout == l)).collect(),
            Ctl::Designs => crate::looks::designs().into_iter().enumerate().filter_map(|(i, (n, _))| crate::looks::design(i).map(|d| one(n, self.looks_like(&d)))).collect(),
            Ctl::Mine => self.cfg.designs.iter().map(|d| one(&d.name, self.cfg.wears(&d.look))).collect(),
            Ctl::Styles => STYLES.into_iter().map(|s| one(style_name(s), self.cfg.button_style == s)).collect(),
            Ctl::Slide(v, min, max, step, unit, _) => vec![Word { more: format!("{v}{unit}"), range: Some([*v, *min, *max, *step]), ..w("", Role::Slider, None) }],
            Ctl::Fold(n, ..) => vec![one(n, self.set.folds.contains(n))],
            Ctl::Colours(now, none, set, which) => colours(*now, *none, set, *which)
                .into_iter()
                .map(|(c, on, _)| match c {
                    Swatch::Colour(c) => one(&format!("#{:06X}", c & 0xFF_FFFF), on),
                    Swatch::None => one(tr("Vorgabe", "Default"), on),
                    Swatch::Own(_) => one(tr("Eigene Farbe", "Own colour"), on),
                })
                .collect(),
            Ctl::Rails => (0..RAILS.len()).map(|i| one(rail_name(i), rail_on(&self.cfg, RAILS[i]))).collect(),
            Ctl::Signs(_, _, now, v) => v.iter().flat_map(|g| &g.1).map(|c| one(&crate::signs::name(*c), *now == Some(*c))).collect(),
            Ctl::Bar | Ctl::None => Vec::new(),
        }
    }
    fn looks_like(&self, d: &Config) -> bool {
        let mut x = self.cfg.clone();
        x.look_like(d);
        x == self.cfg
    }
    pub fn set_focus(&self) -> Option<usize> {
        self.set.focus
    }
    /// For a screen reader: chooses a control, or does what a click does.
    pub fn choose_set(&mut self, i: usize, act: bool) {
        if i >= self.set.hot.len() {
            return;
        }
        self.set.edit = None;
        let slides = matches!(self.set.hot[i].1, Hot::Slide { .. });
        if act && !slides {
            self.set_run(i);
        } else {
            self.focus_on(i);
        }
        self.repaint_set();
    }
    pub fn slide_to(&mut self, i: usize, v: u32) {
        if let Some((_, Hot::Slide { min, max, set, .. })) = self.set.hot.get(i).cloned() {
            self.do_act(Act::Set(value(set, v.clamp(min, max))));
            self.repaint_set();
        }
    }
    fn preview_wanted(&self) -> bool {
        matches!(self.set.page, 0 | 1 | 3) && self.set.w >= 960.0
    }

    pub fn draw_set(&mut self, s: &Surface) {
        let t = self.theme;
        let (w, h) = (self.set.w, self.set.hgt);
        let show = self.preview_wanted();
        if show && self.set.stale && !self.menu.shown {
            self.set.stale = false;
            self.set.preview = self.preview(290.0, h - 110.0);
        }
        self.set.hot.clear();
        self.set.names.clear();
        self.set.entries.clear();
        let find = self.set.find.trim().to_string();
        let rows = if find.is_empty() { self.rows_of(self.set.page) } else { self.rows_found(&find) };
        if !self.gfx.begin(s, self.set.scale, true) {
            return;
        }
        self.gfx.clear(t.base);
        const NAV: f32 = 208.0;
        self.gfx.fill(rc(0.0, 0.0, NAV, h), t.side);
        let logo = symbol::logo((24.0 * self.set.scale).round() as u32);
        self.gfx.image(&logo, rc(19.0, 15.0, 24.0, 24.0), 1.0);
        self.gfx.text("Gimbo Start", rc(52.0, 12.0, 140.0, 30.0), f(15.0).semi(), t.text, Al::L);
        let hint = self.new_version().is_some();
        // in a low window they move together: the button below stays free
        let step = ((h - 48.0 - 8.0 - 96.0 - 9.0) / pages().len() as f32).clamp(20.0, 38.0);
        for (i, (g, n)) in pages().iter().enumerate() {
            let r = rc(10.0, 96.0 + i as f32 * step + if i >= 6 { 9.0 } else { 0.0 }, NAV - 20.0, step - 4.0);
            if i == 6 {
                self.gfx.hair(20.0, r.y - 7.0, NAV - 40.0, t.line);
            }
            let on = self.set.page == i && find.is_empty();
            self.called(n, Role::Tab, Some(i == self.set.page));
            let (over, _) = self.hot(r, Hot::Act(Act::Do(Do::Page(i))), false);
            if on || over {
                self.gfx.round(r, 6.0, if on { t.press } else { t.hover });
            }
            if on {
                self.gfx.round(rc(r.x, r.y + (r.h - 16.0) / 2.0, 3.0, 16.0), 1.5, t.link);
            }
            self.gfx.glyph(*g, rc(r.x + 8.0, r.y, 26.0, r.h), 15.0, if on { t.text } else { t.text2 });
            if i == UPDATES && hint {
                self.gfx.dot(r.right() - 12.0, r.y + r.h / 2.0, 3.5, t.link);
            }
            let k = if on { f(13.0).semi() } else { f(13.0) };
            self.gfx.text(n, rc(r.x + 42.0, r.y, r.w - 44.0, r.h), k, t.text, Al::L);
            self.focus_ring(r, 6.0, &t);
        }
        self.draw_field(Txt::Find, self.set.find.clone(), tr("Einstellung suchen", "Find a setting"), rc(12.0, 54.0, NAV - 24.0, 32.0), false, &t);
        self.focus_ring(rc(12.0, 54.0, NAV - 24.0, 32.0), 6.0, &t);
        let b = rc(14.0, h - 48.0, NAV - 28.0, 34.0);
        self.push_button(b, tr("Menü zeigen", "Show menu"), Act::Do(Do::ShowMenu), false, false, &t);
        self.set.nav = self.set.hot.len();

        // the page
        let right = if show { 330.0 } else { 0.0 };
        let area = rc(NAV, 0.0, w - NAV - right, h);
        let cw = (area.w - 48.0).min(1000.0);
        let x = area.x + (area.w - cw) / 2.0;
        self.gfx.clip(area);
        let mut y = 20.0 - self.set.at;
        self.gfx.text(if find.is_empty() { pages()[self.set.page].1 } else { tr("Gefunden", "Found") }, rc(x, y, cw, 34.0), f(22.0).semi(), t.text, Al::L);
        y += 46.0;
        if rows.is_empty() {
            self.gfx.text(tr("Dazu gibt es keine Einstellung", "There is no setting for that"), rc(x + 2.0, y, cw, 24.0), f(13.0), t.text2, Al::L);
        }
        let mut say = Vec::new();
        if !self.set.note.is_empty() {
            say.push(self.set.note.clone());
        }
        if self.locked && !self.demo {
            say.push(
                tr("Die Datei mit den Einstellungen war beim Start gesperrt. Änderungen gelten nur, bis Gimbo Start endet. Bitte Gimbo Start neu starten.", "The settings file was locked at the start. Changes last only until Gimbo Start ends. Please restart Gimbo Start.").to_string(),
            );
        }
        if self.unsaved {
            say.push(tr("Die Einstellungen ließen sich nicht speichern. Gimbo Start versucht es weiter.", "The settings could not be saved. Gimbo Start keeps trying.").to_string());
        }
        for n in say {
            let hh = self.gfx.measure(&n, f(12.5).wrap(), cw - 32.0).1 + 18.0;
            self.gfx.round(rc(x, y, cw, hh), 8.0, t.link.a(0.16));
            self.gfx.text(&n, rc(x + 16.0, y + 9.0, cw - 32.0, hh), f(12.5).wrap(), t.text, Al::L);
            y += hh + 14.0;
        }
        for (title, rows) in rows {
            if rows.is_empty() {
                continue;
            }
            self.gfx.text(&title, rc(x + 2.0, y, cw, 22.0), f(13.0).semi(), t.text, Al::L);
            y += 28.0;
            let hs: Vec<f32> = rows.iter().map(|r| self.row_height(r, cw)).collect();
            let sum: f32 = hs.iter().sum();
            self.gfx.round(rc(x, y, cw, sum), 8.0, t.card);
            self.gfx.frame(rc(x, y, cw, sum), 8.0, t.line, self.gfx.px());
            for (i, (r, rh)) in rows.into_iter().zip(hs).enumerate() {
                if i > 0 {
                    let off = if r.indent { 52.0 } else { 0.0 };
                    self.gfx.hair(x + off, y, cw - off, t.line);
                }
                if y + rh > -40.0 && y < h + 40.0 {
                    self.draw_row(r, rc(x, y, cw, rh), &t);
                } else {
                    // out of sight, but Tab still finds it
                    self.skip_row(r, rc(x, y, cw, rh));
                }
                y += rh;
            }
            y += 20.0;
        }
        self.draw_carry(&t);
        self.gfx.unclip();
        self.set.full = y + self.set.at + 8.0;
        let max = (self.set.full - h).max(0.0);
        if max > 0.0 {
            let th = (h * h / self.set.full).max(40.0);
            let ty = 3.0 + (h - 6.0 - th) * self.set.at / max;
            self.gfx.round(rc(area.right() - 7.0, ty, 4.0, th), 2.0, t.text.a(0.28));
        }
        if show {
            self.draw_preview(rc(w - right, 0.0, right, h), &t);
        }
        self.gfx.end();
        // The focus is a place in the list of what can be clicked. When that list changed, it goes
        // to what stands in the same spot, or nowhere: never to something else
        if let Some(i) = self.set.focus {
            let (n, r) = self.set.ring;
            if n != self.set.hot.len() && n != 0 {
                self.set.focus = self.set.hot.iter().position(|h| (h.0.x - r.x).abs() < 0.5 && (h.0.y - r.y).abs() < 0.5 && (h.0.w - r.w).abs() < 0.5);
                if self.set.focus != Some(i) {
                    self.repaint_set();
                }
            }
        }
        self.set.ring = self.set.focus.and_then(|i| self.set.hot.get(i)).map_or((0, Rect::default()), |h| (self.set.hot.len(), h.0));
        if let Some(id) = self.set.show.take() {
            if let Some((i, r)) = self.set.hot.iter().position(|h| matches!(&h.1, Hot::Text(x, _) if *x == id)).map(|i| (i, self.set.hot[i].0)) {
                let was = self.set.at;
                if r.y < 60.0 || r.bottom() > h - 20.0 {
                    self.set.at = (was + r.y - h / 2.0).clamp(0.0, max);
                }
                self.set.focus = Some(i);
                self.set.ring = (self.set.hot.len(), Rect { y: r.y + was - self.set.at, ..r });
                self.repaint_set();
            }
        }
        if let Some(n) = self.set.seek.take() {
            // the entry asked for from the menu, or where to add one
            let add = self.set.hot.iter().find(|h| matches!(h.1, Hot::Act(Act::Do(Do::AddFile)))).map(|h| h.0.y - 110.0).filter(|_| n < 0);
            if let Some(y) = add.or_else(|| self.set.entries.iter().find(|e| e.1 == n.max(0) as usize).map(|e| e.0.y - 60.0)) {
                let at = (y + self.set.at).clamp(0.0, max);
                if at != self.set.at {
                    self.set.at = at;
                    self.repaint_set();
                }
            }
        }
        if self.set.at > max {
            self.set.at = max;
            self.repaint_set();
        }
    }

    /// The menu as it will look, small enough for the space.
    fn preview(&mut self, w: f32, h: f32) -> Option<Arc<Img>> {
        let k = self.set.scale;
        self.menu.limit = 900.0;
        self.menu.scale = k;
        // until the menu was open once nobody knows how wide the screen is
        if !self.menu.shown && !self.set.h.is_invalid() {
            let work = ui::monitor_info(unsafe { MonitorFromWindow(self.set.h, MONITOR_DEFAULTTONEAREST) }).1;
            self.menu.wide = (work.right - work.left) as f32 / (k * self.cfg.scale as f32 / 100.0);
        }
        self.menu.view = Default::default();
        // the page whose side bar is being changed
        self.menu.page = if self.set.page == 3 { self.set.bar } else { 0 };
        self.menu.q.clear();
        self.menu.active = None;
        (self.menu.stack, self.menu.month) = (None, 0);
        self.menu.roots.clear();
        self.mtheme = Theme::menu(&self.cfg);
        let w_ = self.cfg.widgets();
        let (system, drives) = (w_.contains(&Widget::System), w_.contains(&Widget::Drives));
        if !self.demo && (system || drives) && std::mem::replace(&mut self.set.measured, (system, drives)) != (system, drives) {
            self.meter.start(system, drives, self.main.0 as isize, app::WM_STATS, true);
        }
        if !self.demo && w_.contains(&Widget::Music) && !std::mem::replace(&mut self.set.asked_song, true) {
            self.player.open(self.main.0 as isize, app::WM_STATS, true);
        }
        self.build();
        let z = (w / self.menu.w).min(h / self.menu.hgt).min(1.0);
        let mut s = self.picture_of_menu(k * z, 900.0)?;
        let (sw, sh) = (s.w as u32, s.h as u32);
        Some(Arc::new(Img::new(sw, sh, s.px().to_vec())))
    }
    fn draw_preview(&mut self, r: Rect, t: &Theme) {
        self.gfx.text(tr("Vorschau", "Preview"), rc(r.x + 8.0, 27.0, r.w - 20.0, 24.0), f(13.0).semi(), t.text2, Al::L);
        let b = rc(r.x + 4.0, 62.0, r.w - 20.0, r.h - 82.0);
        // something to shine through
        let px = ((b.w * self.set.scale) as u32, (b.h * self.set.scale) as u32);
        if self.set.back.as_ref().is_none_or(|i| (i.w, i.h) != px) {
            let v = symbol::glow(px.0, px.1, if t.dark { 0x2F4A68 } else { 0x8FB3D4 }, &[(0.2, 0.1, 0.45, 0xF3A552), (0.95, 0.45, 0.5, 0xE0637A), (0.1, 0.95, 0.55, 0x2FA58C)]);
            self.set.back = Some(Arc::new(Img::new(px.0, px.1, v)));
        }
        if let Some(i) = self.set.back.clone() {
            self.gfx.image_round(&i, b, 10.0, 1.0);
        }
        self.gfx.clip(b);
        if let Some(p) = self.set.preview.clone() {
            let k = self.set.scale;
            let (w, h) = (p.w as f32 / k, p.h as f32 / k);
            let at = rc(b.x + (b.w - w) / 2.0, (b.y + (b.h - h) / 2.0).max(b.y), w, h);
            let rad = match self.cfg.corner {
                Corner::Round => 8.0,
                Corner::Small => 4.0,
                Corner::Square => 0.0,
            } * w / self.menu.w.max(1.0);
            self.gfx.image_round(&p, at, rad, 1.0);
            self.gfx.frame(at, rad, self.mtheme.text.a(0.25), self.gfx.px());
        }
        self.gfx.unclip();
    }

    fn below(&mut self, r: &Row, w: f32) -> bool {
        let c = self.ctl_w(&r.ctl);
        c > 0.0 && (c > (w - 70.0) * 0.66 || matches!(r.ctl, Ctl::Layouts | Ctl::Designs | Ctl::Mine | Ctl::Styles | Ctl::Bar | Ctl::Rails | Ctl::Signs(..)))
    }
    /// How many buttons go into each line.
    fn lines(&mut self, v: &[(String, Act, bool)], w: f32) -> Vec<usize> {
        let (mut out, mut x) = (vec![0], 0.0);
        for b in v {
            let bw = self.gfx.width(&b.0, f(12.5)).ceil() + 28.0;
            if x > 0.0 && x + bw > w {
                out.push(0);
                x = 0.0;
            }
            *out.last_mut().unwrap() += 1;
            x += bw + 8.0;
        }
        out
    }
    fn text_w(&mut self, r: &Row, w: f32) -> f32 {
        let left = if r.glyph == ' ' && r.icon.is_empty() && r.side.is_none() && !r.indent { 16.0 } else { 52.0 };
        w - left - 16.0 - if self.below(r, w) { 0.0 } else { self.ctl_w(&r.ctl) + 14.0 }
    }
    fn row_height(&mut self, r: &Row, w: f32) -> f32 {
        if let Ctl::Fold(n, p, x) = &r.ctl {
            if !self.set.folds.contains(n) || n.contains(" · ") {
                return 42.0;
            }
            let mut h = 48.0;
            for s in p {
                h += self.gfx.measure(s, f(12.5).wrap(), w - 72.0).1 + 5.0;
            }
            for (a, b) in x {
                h += self.gfx.measure(&format!("{a}: {b}"), f(12.0).wrap(), w - 72.0).1 + 4.0;
            }
            return h + 6.0;
        }
        let tw = self.text_w(r, w);
        let mut h = 0.0;
        if !r.label.is_empty() {
            h += self.gfx.measure(&r.label, f(13.5).wrap(), tw).1;
        }
        if !r.sub.is_empty() {
            h += self.gfx.measure(&r.sub, f(12.0).wrap(), tw).1 + if r.label.is_empty() { 0.0 } else { 2.0 };
        }
        let slim = matches!(r.ctl, Ctl::Glyphs(_)) || (r.label.is_empty() && matches!(r.ctl, Ctl::None));
        let min = if slim { 38.0 } else if r.indent { 46.0 } else { 54.0 };
        h += if slim { 12.0 } else { 20.0 };
        if self.below(r, w) {
            h += match &r.ctl {
                Ctl::Buttons(v) => self.lines(v, w - 68.0).len() as f32 * 36.0,
                Ctl::Rails => (((w - 68.0) / 100.0).floor().max(1.0), RAILS.len()).rows() * 84.0,
                Ctl::Signs(_, _, _, v) => signs_h(v, w - 68.0),
                Ctl::Layouts => (((w - 68.0) / 124.0).floor().max(1.0), layouts().len()).rows() * 104.0,
                Ctl::Designs => (((w - 68.0) / 124.0).floor().max(1.0), crate::looks::designs().len()).rows() * 96.0,
                Ctl::Mine => (((w - 68.0) / 124.0).floor().max(1.0), self.cfg.designs.len()).rows() * 96.0,
                Ctl::Styles => (((w - 68.0) / 84.0).floor().max(1.0), STYLES.len()).rows() * 78.0,
                Ctl::Bar => 58.0,
                _ => 36.0,
            } + if r.label.is_empty() { 0.0 } else { 4.0 };
        }
        h.max(min)
    }

    fn skip_row(&mut self, r: Row, b: Rect) {
        if let Some(i) = r.side {
            self.set.entries.push((b, i));
        }
        let w = self.words(&r);
        self.set.names.extend(w);
        let mut add = |h: Hot| if !r.off() { self.set.hot.push((b, h)) };
        match &r.ctl {
            Ctl::Toggle(_, a) => add(Hot::Act(a.clone())),
            Ctl::Seg(v) => v.iter().for_each(|x| add(Hot::Act(x.2.clone()))),
            Ctl::Buttons(v) => v.iter().for_each(|x| add(Hot::Act(x.1.clone()))),
            Ctl::Glyphs(v) => v.iter().filter(|x| x.2).for_each(|x| add(Hot::Act(x.1.clone()))),
            Ctl::Choice(_, v) => add(Hot::Choice(v.clone())),
            Ctl::Texts(v, g) => {
                v.iter().for_each(|x| add(Hot::Text(x.0, x.1.clone())));
                g.iter().filter(|x| x.2).for_each(|x| add(Hot::Act(x.1.clone())));
            }
            Ctl::Layouts => layouts().into_iter().for_each(|(l, ..)| add(Hot::Act(Act::set(move |c| c.layout = l)))),
            Ctl::Designs => (0..crate::looks::designs().len()).for_each(|i| add(Hot::Act(Act::Design(Some(i))))),
            Ctl::Mine => self.cfg.designs.iter().map(|d| d.id).collect::<Vec<_>>().into_iter().for_each(|i| add(Hot::Act(Act::Wear(i)))),
            Ctl::Rails => RAILS.into_iter().for_each(|x| add(Hot::Act(rail_act(x)))),
            Ctl::Signs(i, t, _, v) => v.iter().flat_map(|g| &g.1).for_each(|c| add(Hot::Act(sign_act(*i, t, *c)))),
            Ctl::Styles => STYLES.into_iter().for_each(|s| add(Hot::Act(Act::set(move |c| c.button_style = s)))),
            Ctl::Slide(v, min, max, step, _, set) => add(Hot::Slide { v: *v, min: *min, max: *max, step: *step, set: set.clone() }),
            Ctl::Fold(n, ..) => add(Hot::Act(Act::Do(Do::Fold(n.clone())))),
            Ctl::Colours(now, none, set, which) => colours(*now, *none, set, *which).into_iter().for_each(|x| add(Hot::Act(x.2))),
            _ => {}
        }
        debug_assert_eq!(self.set.names.len(), self.set.hot.len());
    }

    fn push_button(&mut self, b: Rect, label: &str, a: Act, strong: bool, dim: bool, t: &Theme) {
        self.called(label, Role::Button, None);
        let (over, down) = self.hot(b, Hot::Act(a), dim);
        let c = if strong { t.accent.mix(t.on_accent, if over { 0.12 } else { 0.0 }) } else if t.dark { t.seg.mix(t.text, if over { 0.10 } else { 0.0 }) } else { t.seg.mix(t.text, if over { 0.06 } else { 0.0 }) };
        self.gfx.round(b, 6.0, c.a(if down { 0.75 } else if dim { 0.4 } else { 1.0 }));
        self.gfx.text(label, b, f(12.5), if strong { t.on_accent } else { t.text.a(if dim { 0.4 } else { 1.0 }) }, Al::C);
        if !dim {
            self.focus_ring(b, 6.0, t);
        }
    }

    fn draw_row(&mut self, r: Row, b: Rect, t: &Theme) {
        if let Some(i) = r.side {
            self.set.entries.push((b, i));
        }
        let (n, w) = (self.set.names.len(), self.words(&r));
        self.draw_ctl(r, b, t);
        self.set.names.truncate(n);
        self.set.names.extend(w);
        debug_assert_eq!(self.set.names.len(), self.set.hot.len());
    }
    fn draw_ctl(&mut self, r: Row, b: Rect, t: &Theme) {
        let k = if r.dim { 0.45 } else { 1.0 };
        let (ink, ink2) = (t.text.a(k), t.text2.a(k));
        if let Ctl::Fold(n, p, x) = &r.ctl {
            let bar = rc(b.x, b.y, b.w, 42.0);
            let (over, _) = self.hot(bar, Hot::Act(Act::Do(Do::Fold(n.clone()))), false);
            if over {
                self.gfx.round(bar.inset(3.0, 3.0), 6.0, t.hover);
            }
            self.focus_ring(bar.inset(4.0, 4.0), 5.0, t);
            let open = self.set.folds.contains(n);
            self.gfx.glyph(if open { '\u{E70D}' } else { '\u{E76C}' }, rc(b.x + 14.0, b.y, 22.0, 42.0), 10.0, ink2);
            self.gfx.text(n, rc(b.x + 48.0, b.y, 200.0, 42.0), f(13.5).semi(), ink, Al::L);
            if !open {
                if let Some(s) = p.first() {
                    let nw = self.gfx.width(n, f(13.5).semi());
                    self.gfx.text(s, rc(b.x + 62.0 + nw, b.y, b.w - 78.0 - nw, 42.0), f(12.0), ink2, Al::L);
                }
            } else if !n.contains(" · ") {
                let mut y = b.y + 44.0;
                for s in p {
                    let h = self.gfx.measure(s, f(12.5).wrap(), b.w - 72.0).1;
                    self.gfx.dot(b.x + 42.0, y + 9.0, 2.0, t.link);
                    self.gfx.text(s, rc(b.x + 52.0, y, b.w - 68.0, h + 2.0), f(12.5).wrap(), ink, Al::L);
                    y += h + 5.0;
                }
                for (a, s) in x {
                    let s = format!("{a}: {s}");
                    let h = self.gfx.measure(&s, f(12.0).wrap(), b.w - 72.0).1;
                    self.gfx.text(&s, rc(b.x + 52.0, y, b.w - 68.0, h + 2.0), f(12.0).wrap(), ink2, Al::L);
                    y += h + 4.0;
                }
            }
            return;
        }
        let below = self.below(&r, b.w);
        let tw = self.text_w(&r, b.w);
        let has = r.glyph != ' ' || !r.icon.is_empty() || r.side.is_some();
        let tx = b.x + if has || r.indent { 52.0 } else { 16.0 };
        let lh = if r.label.is_empty() { 0.0 } else { self.gfx.measure(&r.label, f(13.5).wrap(), tw).1 };
        let sh = if r.sub.is_empty() { 0.0 } else { self.gfx.measure(&r.sub, f(12.0).wrap(), tw).1 };
        let all = lh + sh + if lh > 0.0 && sh > 0.0 { 2.0 } else { 0.0 };
        let y = if below { b.y + 10.0 } else { b.y + (b.h - all) / 2.0 };
        if has {
            let ir = rc(b.x + 14.0, if below { y - 6.0 } else { b.y }, 26.0, if below { 32.0 } else { b.h });
            match r.side.and_then(|i| self.cfg.bar(self.set.bar).get(i)).filter(|s| !s.is_line()).cloned() {
                Some(s) => self.draw_side(&s, rc(b.x + 9.0, b.y + (b.h - 32.0) / 2.0, 36.0, 32.0), 20.0, 1.0, t),
                None if r.icon.is_empty() => self.gfx.glyph(r.glyph, ir, 16.0, match r.tint {
                    Some(true) => t.link,
                    Some(false) => t.danger,
                    None => ink2,
                }),
                None => self.draw_icon(&r.icon, ir, 18.0, t),
            }
        }
        if lh > 0.0 {
            self.gfx.text(&r.label, rc(tx, y, tw + 2.0, lh + 1.0), f(13.5).wrap(), ink, Al::L);
        }
        if sh > 0.0 {
            self.gfx.text(&r.sub, rc(tx, y + all - sh, tw + 2.0, sh + 1.0), f(12.0).wrap(), ink2, Al::L);
        }
        let cw = self.ctl_w(&r.ctl);
        let at = if below { rc(tx, y + all + if all > 0.0 { 8.0 } else { 0.0 }, b.right() - 16.0 - tx, b.bottom() - y - all - 14.0) } else { rc(b.right() - 16.0 - cw, b.y, cw, b.h) };
        let mid = if below { at.y + 14.0 } else { at.y + at.h / 2.0 };
        match r.ctl {
            Ctl::Toggle(on, a) => {
                let p = rc(at.x, mid - 11.0, 42.0, 22.0);
                let (over, _) = self.hot(p.inset(-6.0, -6.0), Hot::Act(a), r.dim);
                if on {
                    self.gfx.round(p, 11.0, t.accent.mix(t.text, if over { 0.1 } else { 0.0 }).a(k));
                    self.gfx.dot(p.right() - 11.0, mid, 7.0, t.on_accent.a(k));
                } else {
                    self.gfx.round(p, 11.0, t.text.a(if over { 0.12 } else { 0.05 }));
                    self.gfx.frame(p, 11.0, t.text2.a(k), 1.2);
                    self.gfx.dot(p.x + 11.0, mid, 6.0, ink2);
                }
                if !r.dim {
                    self.focus_ring(p, 11.0, t);
                }
            }
            Ctl::Seg(v) => {
                // too many for one line: smaller parts would be cut, so they wrap by their own width
                let g = rc(at.x, mid - 15.0, cw.min(at.w), 30.0);
                self.gfx.round(g, 7.0, t.seg.a(k * if t.dark { 0.55 } else { 0.8 }));
                let z = (g.w - 6.0) / (cw - 6.0);
                let mut x = g.x + 3.0;
                for (n, on, a) in v {
                    let w = (self.gfx.width(&n, f(12.5)).ceil() + 24.0) * z;
                    let p = rc(x, g.y + 3.0, w, 24.0);
                    let (over, _) = self.hot(p, Hot::Act(a), r.dim);
                    if on {
                        self.gfx.round(p, 5.0, if t.dark { t.text.a(0.17 * k) } else { t.card.a(k) });
                        self.gfx.round(rc(p.x + p.w / 2.0 - 8.0, p.bottom() - 3.0, 16.0, 2.0), 1.0, t.link.a(k));
                    } else if over {
                        self.gfx.round(p, 5.0, t.hover);
                    }
                    self.gfx.text(&n, p, f(12.5), if on { ink } else { ink2 }, Al::C);
                    if !r.dim {
                        self.focus_ring(p, 5.0, t);
                    }
                    x += w;
                }
            }
            Ctl::Slide(v, min, max, step, unit, set) => {
                let line = rc(at.x + 8.0, mid - 2.0, 154.0, 4.0);
                let z = (v.clamp(min, max) - min) as f32 / (max - min) as f32;
                let (over, _) = self.hot(rc(line.x, mid - 14.0, line.w, 28.0), Hot::Slide { v, min, max, step, set }, r.dim);
                self.gfx.round(line, 2.0, t.text.a(0.2 * k));
                self.gfx.round(rc(line.x, line.y, line.w * z, 4.0), 2.0, t.accent.a(k));
                let cx = line.x + line.w * z;
                self.gfx.dot(cx, mid, 8.5, if t.dark { hex(0x4A4D57) } else { hex(0xFFFFFF) });
                self.gfx.circle(cx, mid, 8.5, t.line, 1.0);
                self.gfx.dot(cx, mid, if over { 5.5 } else { 4.5 }, t.accent.a(k));
                self.gfx.text(&format!("{v}{unit}"), rc(at.right() - 60.0, mid - 12.0, 60.0, 24.0), f(12.5), ink, Al::R);
                if !r.dim {
                    self.focus_ring(rc(cx - 9.0, mid - 9.0, 18.0, 18.0), 9.0, t);
                }
            }
            Ctl::Buttons(v) => {
                let lines = if below { self.lines(&v, b.w - 68.0) } else { vec![v.len()] };
                let mut v = v.into_iter();
                for (l, n) in lines.into_iter().enumerate() {
                    let mut x = at.x;
                    for (n, a, strong) in v.by_ref().take(n) {
                        let w = self.gfx.width(&n, f(12.5)).ceil() + 28.0;
                        self.push_button(rc(x, mid - 15.0 + l as f32 * 36.0, w, 30.0), &n, a, strong, r.dim, t);
                        x += w + 8.0;
                    }
                }
            }
            Ctl::Choice(n, v) => {
                let p = rc(at.x, mid - 15.0, cw.min(at.w), 30.0);
                let (over, _) = self.hot(p, Hot::Choice(v), r.dim);
                self.gfx.round(p, 6.0, t.seg.a(k * if over { 1.0 } else { 0.75 }));
                self.gfx.text(&n, rc(p.x + 12.0, p.y, p.w - 40.0, p.h), f(12.5), ink, Al::L);
                self.gfx.glyph('\u{E70D}', rc(p.right() - 30.0, p.y, 24.0, p.h), 9.0, ink2);
                if !r.dim {
                    self.focus_ring(p, 6.0, t);
                }
            }
            Ctl::Colours(now, none, set, which) => {
                let mut x = at.x;
                for (c, on, a) in colours(now, none, &set, which) {
                    let (cx, cy) = (x + 13.0, mid);
                    let (over, _) = self.hot(rc(x, mid - 13.0, 26.0, 26.0), Hot::Act(a), r.dim);
                    match c {
                        Swatch::Colour(c) => {
                            self.gfx.dot(cx, cy, if over { 9.5 } else { 8.5 }, hex(c).a(k));
                            self.gfx.circle(cx, cy, 8.5, t.text.a(0.25), 1.0);
                        }
                        Swatch::None => self.gfx.glyph('\u{E72C}', rc(x, mid - 13.0, 26.0, 26.0), 13.0, if over { ink } else { ink2 }),
                        Swatch::Own(c) => {
                            if let Some(c) = c {
                                self.gfx.dot(cx, cy, 8.5, hex(c).a(k));
                            }
                            self.gfx.circle(cx, cy, 8.5, ink2, 1.2);
                            let g = c.map_or(ink, |c| if ui::contrast(hex(c), hex(0xFFFFFF)) > 3.0 { hex(0xFFFFFF) } else { hex(0) });
                            self.gfx.glyph('\u{E710}', rc(x, mid - 13.0, 26.0, 26.0), 9.0, g);
                        }
                    }
                    if on {
                        self.gfx.circle(cx, cy, 12.0, t.link, 1.8);
                    }
                    if !r.dim {
                        self.focus_ring(rc(x + 1.0, mid - 12.0, 24.0, 24.0), 12.0, t);
                    }
                    x += 26.0;
                }
            }
            Ctl::Texts(v, g) => {
                let mut x = at.x;
                // a narrow window shortens the last field
                let short = (cw - at.w).max(0.0);
                let n = v.len();
                for (i, (id, now, hint, w)) in v.into_iter().enumerate() {
                    let w = if i + 1 == n { (w - short).max(60.0) } else { w };
                    self.draw_field(id, now, hint, rc(x, mid - 15.0, w, 30.0), r.dim, t);
                    x += w + 8.0;
                }
                self.draw_glyphs(g, x, mid, r.dim, t);
            }
            Ctl::Designs => {
                let cols = ((at.w + 8.0) / 124.0).floor().max(1.0) as usize;
                let px = ((100.0 * self.gfx.scale) as u32, (52.0 * self.gfx.scale) as u32);
                if self.set.samples.0 != px.0 {
                    self.set.samples = (px.0, (0..crate::looks::designs().len()).filter_map(|i| crate::looks::sample(i, px.0, px.1)).map(Arc::new).collect());
                }
                for (i, (n, _)) in crate::looks::designs().into_iter().enumerate() {
                    let p = rc(at.x + (i % cols) as f32 * 124.0, at.y + (i / cols) as f32 * 96.0, 116.0, 88.0);
                    let Some(d) = crate::looks::design(i) else { continue };
                    let (on, s) = (self.looks_like(&d), self.set.samples.1.get(i).cloned());
                    self.draw_card(p, &d, s, n, on, Act::Design(Some(i)), t);
                }
            }
            Ctl::Mine => {
                self.want_thumbs();
                let cols = ((at.w + 8.0) / 124.0).floor().max(1.0) as usize;
                let px = ((100.0 * self.gfx.scale) as u32, (52.0 * self.gfx.scale) as u32);
                for (i, d) in self.cfg.designs.clone().into_iter().enumerate() {
                    let p = rc(at.x + (i % cols) as f32 * 124.0, at.y + (i / cols) as f32 * 96.0, 116.0, 88.0);
                    let c = d.look.config();
                    let pic = self.set.thumbs.get(&d.look.picture).cloned().flatten();
                    if self.set.cards.get(&d.id).is_none_or(|k| k.0 != d.look || k.1 != pic.is_some() || k.2 != px.0) {
                        let s = Arc::new(crate::looks::sample_of(&c, pic.as_deref(), px.0, px.1));
                        self.set.cards.insert(d.id, (d.look.clone(), pic.is_some(), px.0, s));
                    }
                    let s = self.set.cards.get(&d.id).map(|k| k.3.clone());
                    let on = self.cfg.wears(&d.look);
                    self.draw_card(p, &c, s, &d.name, on, Act::Wear(d.id), t);
                }
            }
            Ctl::Glyphs(v) => self.draw_glyphs(v, at.x, mid, r.dim, t),
            Ctl::Layouts => {
                let cols = ((at.w + 8.0) / 124.0).floor().max(1.0) as usize;
                for (i, (l, _, n)) in layouts().into_iter().enumerate() {
                    let p = rc(at.x + (i % cols) as f32 * 124.0, at.y + (i / cols) as f32 * 104.0, 116.0, 96.0);
                    let on = self.cfg.layout == l;
                    let (over, _) = self.hot(p, Hot::Act(Act::set(move |c| c.layout = l)), false);
                    self.gfx.round(p, 8.0, if over || on { t.press } else { t.hover });
                    if on {
                        self.gfx.frame(p, 8.0, t.link, 1.8);
                    }
                    self.mini(l, rc(p.x + 10.0, p.y + 9.0, p.w - 20.0, 58.0), t);
                    self.gfx.text(n, rc(p.x + 2.0, p.bottom() - 26.0, p.w - 4.0, 22.0), f(11.5), if on { t.text } else { t.text2 }, Al::C);
                    self.focus_ring(p, 8.0, t);
                }
            }
            Ctl::Styles => {
                let cols = ((at.w + 8.0) / 84.0).floor().max(1.0) as usize;
                for (i, s) in STYLES.into_iter().enumerate() {
                    let p = rc(at.x + (i % cols) as f32 * 84.0, at.y + (i / cols) as f32 * 78.0, 76.0, 70.0);
                    let on = self.cfg.button_style == s;
                    let (over, _) = self.hot(p, Hot::Act(Act::set(move |c| c.button_style = s)), r.dim);
                    self.gfx.round(p, 8.0, if over || on { t.press } else { t.hover });
                    if on {
                        self.gfx.frame(p, 8.0, t.link.a(k), 1.8);
                    }
                    let ir = rc(p.x + (p.w - 24.0) / 2.0, p.y + 13.0, 24.0, 24.0);
                    if s == Style::Image {
                        self.gfx.glyph('\u{E91B}', ir, 20.0, ink);
                    } else {
                        let img = symbol::render(s, if over { 1.0 } else { 0.0 }, (24.0 * self.gfx.scale) as u32, t.text.0);
                        self.gfx.image(&img, ir, k);
                    }
                    self.gfx.text(style_name(s), rc(p.x, p.bottom() - 25.0, p.w, 20.0), f(11.0), ink2, Al::C);
                    if !r.dim {
                        self.focus_ring(p, 8.0, t);
                    }
                }
            }
            Ctl::Rails => {
                let cols = ((at.w + 8.0) / 100.0).floor().max(1.0) as usize;
                let m = Theme::menu(&self.cfg);
                let now = (self.cfg.side_form, self.cfg.side_tone);
                for (i, x) in RAILS.into_iter().enumerate() {
                    let p = rc(at.x + (i % cols) as f32 * 100.0, at.y + (i / cols) as f32 * 84.0, 92.0, 76.0);
                    let on = rail_on(&self.cfg, x);
                    let (over, _) = self.hot(p, Hot::Act(rail_act(x)), r.dim);
                    self.gfx.round(p, 8.0, if over || on { t.press } else { t.hover });
                    if on {
                        self.gfx.frame(p, 8.0, t.link, 1.8);
                    }
                    let b = rc(p.x + 7.0, p.y + 8.0, p.w - 14.0, 38.0);
                    self.gfx.round(b, 5.0, m.base);
                    // drawn by the same hand as in the menu
                    (self.cfg.side_form, self.cfg.side_tone) = x;
                    for (k, (n, g)) in [("downloads", '\u{E896}'), ("pictures", '\u{E8B9}'), ("settings", '\u{E713}')].into_iter().enumerate() {
                        let s = Side { target: format!("known:{n}"), glyph: g.into(), ..Default::default() };
                        self.draw_side(&s, rc(b.x + 1.0 + k as f32 * 25.5, b.y, 25.0, b.h), 13.0, 1.0, &m);
                    }
                    (self.cfg.side_form, self.cfg.side_tone) = now;
                    self.gfx.text(rail_name(i), rc(p.x + 2.0, p.bottom() - 26.0, p.w - 4.0, 22.0), f(11.5), if on { t.text } else { t.text2 }, Al::C);
                    self.focus_ring(p, 8.0, t);
                }
            }
            Ctl::Signs(n, target, now, v) => {
                let cols = (at.w / SIGN).floor().max(1.0) as usize;
                let mut y = at.y;
                for (head, signs) in v {
                    self.gfx.text(head, rc(at.x + 4.0, y, at.w, 22.0), f(11.5), t.text2, Al::L);
                    y += 22.0;
                    for (k, c) in signs.iter().copied().enumerate() {
                        let p = rc(at.x + (k % cols) as f32 * SIGN, y + (k / cols) as f32 * SIGN, SIGN - 4.0, SIGN - 4.0);
                        let on = now == Some(c);
                        let (over, _) = self.hot(p, Hot::Act(sign_act(n, &target, c)), false);
                        if over || on {
                            self.gfx.round(p, 6.0, if on { t.press } else { t.hover });
                        }
                        if on {
                            self.gfx.frame(p, 6.0, t.link, 1.6);
                        }
                        self.gfx.glyph(c, p, 17.0, t.text);
                        self.focus_ring(p, 6.0, t);
                    }
                    y += signs.len().div_ceil(cols) as f32 * SIGN + 6.0;
                }
            }
            Ctl::Bar => self.draw_bar(rc(at.x, at.y, at.w, 44.0), k),
            Ctl::None | Ctl::Fold(..) => {}
        }
    }

    /// The entry being carried, and the gap it would go into.
    fn draw_carry(&mut self, t: &Theme) {
        let Some(c) = self.set.carry.filter(|c| c.moved) else { return };
        let gap = c.to.and_then(|to| self.set.entries.iter().find(|e| e.1 == to).map(|e| (e.0, e.0.y)).or_else(|| self.set.entries.iter().find(|e| e.1 + 1 == to).map(|e| (e.0, e.0.bottom()))));
        if let Some((r, y)) = gap {
            self.gfx.round(rc(r.x + 6.0, y - 1.5, r.w - 12.0, 3.0), 1.5, t.link);
        }
        let Some(s) = self.cfg.bar(self.set.bar).get(c.from).cloned() else { return };
        let label = if s.is_line() { tr("Trennlinie", "Line").to_string() } else if s.name.is_empty() { self.app_name(&s.target) } else { s.name.clone() };
        let w = (self.gfx.width(&label, f(12.5)) + 62.0).min(260.0);
        let b = rc((c.x + 12.0).min(self.set.w - w - 8.0), (c.y + 8.0).min(self.set.hgt - 44.0), w, 38.0);
        self.gfx.round(b, 7.0, t.card.mix(t.text, 0.08));
        self.gfx.frame(b, 7.0, t.link, 1.0);
        if s.is_line() {
            self.gfx.glyph('\u{E738}', rc(b.x + 6.0, b.y, 34.0, b.h), 14.0, t.text2);
        } else {
            self.draw_side(&s, rc(b.x + 6.0, b.y, 34.0, b.h), 20.0, 1.0, t);
        }
        self.gfx.text(&label, rc(b.x + 48.0, b.y, w - 56.0, b.h), f(12.5), t.text, Al::L);
    }
    fn carry_to(&mut self, x: f32, y: f32) {
        let Some(mut c) = self.set.carry else { return };
        c.moved |= (x - c.x).abs() + (y - c.y).abs() > 6.0;
        if !c.moved {
            return;
        }
        (c.x, c.y) = (x, y);
        // at the edge the page moves on
        if y < 40.0 {
            self.set_scroll(-14.0);
        } else if y > self.set.hgt - 40.0 {
            self.set_scroll(14.0);
        }
        // the gap that is nearest: above each entry, or below it (below what is open under it)
        let mut v: Vec<(f32, usize)> = self.set.entries.iter().flat_map(|e| [((e.0.y - y).abs(), e.1), ((e.0.bottom() - y).abs() + 0.1, e.1 + 1)]).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let area = self.set.entries.first().map(|e| (e.0.x, e.0.right()));
        c.to = v.first().filter(|_| area.is_some_and(|a| x > a.0 - 60.0 && x < a.1 + 60.0)).map(|x| x.1);
        self.set.carry = Some(c);
        self.repaint_set();
    }
    fn carry_end(&mut self) -> bool {
        let Some(c) = self.set.carry.take() else { return false };
        if let Some(t) = self.cfg.bar(self.set.bar).get(c.from).map(|s| s.target.clone()) {
            if !c.moved && t != "-" {
                self.fx.push(Fx::Do(Do::SideOpen(t)));
            } else if let Some(to) = c.to.filter(|_| c.moved) {
                self.do_act(Act::SideMove(c.from, t, to));
            }
        }
        self.repaint_set();
        true
    }

    /// A design in small: its ground, its text and its accent.
    fn draw_card(&mut self, p: Rect, d: &Config, s: Option<Arc<Img>>, name: &str, on: bool, a: Act, t: &Theme) {
        let (over, _) = self.hot(p, Hot::Act(a), false);
        self.gfx.round(p, 8.0, if over || on { t.press } else { t.hover });
        if on {
            self.gfx.frame(p, 8.0, t.link, 1.8);
        }
        let b = rc(p.x + 8.0, p.y + 8.0, 100.0, 52.0);
        let m = Theme::menu(d);
        if let Some(s) = s {
            self.gfx.image_round(&s, b, if d.corner == Corner::Square { 0.0 } else { 5.0 }, 1.0);
        }
        self.gfx.text("Aa", rc(b.x + 10.0, b.y + 6.0, 40.0, 24.0), f(15.0).semi(), m.text, Al::L);
        self.gfx.round(rc(b.x + 10.0, b.y + 34.0, 44.0, 3.0), 1.5, m.text2);
        self.gfx.round(rc(b.x + 10.0, b.y + 41.0, 30.0, 3.0), 1.5, m.text2.a(0.7));
        self.gfx.dot(b.right() - 16.0, b.bottom() - 15.0, 6.0, m.accent);
        self.gfx.text(name, rc(p.x + 2.0, p.bottom() - 25.0, p.w - 4.0, 22.0), f(11.0), if on { t.text } else { t.text2 }, Al::C);
        self.focus_ring(p, 8.0, t);
    }
    fn draw_glyphs(&mut self, v: Vec<(char, Act, bool)>, mut x: f32, mid: f32, dim: bool, t: &Theme) {
        for (g, a, on) in v {
            let p = rc(x + 1.0, mid - 15.0, 30.0, 30.0);
            let (over, _) = self.hot(p, Hot::Act(a), dim || !on);
            if over {
                self.gfx.round(p, 5.0, t.hover);
            }
            self.gfx.glyph(g, p, 12.0, if on { t.text2.a(if dim { 0.45 } else { 1.0 }) } else { t.text2.a(0.3) });
            if on && !dim {
                self.focus_ring(p, 5.0, t);
            }
            x += 32.0;
        }
    }
    fn draw_field(&mut self, id: Txt, now: String, hint: &str, p: Rect, dim: bool, t: &Theme) {
        self.called(hint, Role::Edit, None);
        self.set.part.value = Some(now.clone());
        self.hot(p, Hot::Text(id, now.clone()), dim);
        let left = if id == Txt::Find { 32.0 } else { 10.0 };
        let r = rc(p.x + left, p.y, p.w - left - 10.0, p.h);
        let k = f(12.5);
        self.gfx.round(p, 6.0, t.field);
        if id == Txt::Find {
            self.gfx.glyph('\u{E721}', rc(p.x + 6.0, p.y, 22.0, p.h), 12.0, t.text2);
        }
        let edit = self.set.edit.take();
        let on = edit.as_ref().is_some_and(|e| e.0 == id);
        self.gfx.frame(p, 6.0, if on { t.link } else { t.line }, if on { 1.5 } else { self.gfx.px() });
        match &edit {
            Some((_, e)) if on => {
                if e.is_empty() {
                    self.gfx.text(hint, r, k, t.text2.a(0.6), Al::L);
                }
                e.draw(&mut self.gfx, r, k, t, true);
            }
            _ if now.is_empty() => self.gfx.text(hint, r, k, t.text2.a(0.75), Al::L),
            _ => self.gfx.text(&now, r, k, t.text.a(if dim { 0.45 } else { 1.0 }), Al::L),
        }
        self.set.edit = edit;
    }

    /// Rows of all pages that hold every word looked for.
    fn rows_found(&self, q: &str) -> Vec<Group> {
        let q = util::fold(q);
        let words: Vec<&str> = q.split_whitespace().collect();
        let names = pages();
        let mut out = Vec::new();
        for (p, page) in names.iter().enumerate() {
            for (title, rows) in self.rows_of(p) {
                let head = util::fold(&format!("{} {title}", page.1));
                let of = util::fold(&title);
                // the group is meant, all of it
                let all = !words.is_empty() && of == words.join(" ");
                let fits = |r: &Row| {
                        let more = match &r.ctl {
                            Ctl::Seg(v) => v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(" "),
                            Ctl::Buttons(v) => v.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(" "),
                            Ctl::Choice(_, v) => v.iter().map(|x| x.label.as_str()).collect::<Vec<_>>().join(" "),
                            Ctl::Layouts => layouts().iter().map(|x| x.2).collect::<Vec<_>>().join(" "),
                            Ctl::Designs => crate::looks::designs().iter().map(|x| x.0).collect::<Vec<_>>().join(" "),
                            Ctl::Mine => c_names(&self.cfg),
                            Ctl::Styles => STYLES.iter().map(|s| style_name(*s)).collect::<Vec<_>>().join(" "),
                            Ctl::Rails => (0..RAILS.len()).map(rail_name).collect::<Vec<_>>().join(" "),
                            _ => String::new(),
                        };
                        let own = util::fold(&format!("{} {} {more}", r.label, r.sub));
                        (!r.label.is_empty() || matches!(r.ctl, Ctl::Mine)) && words.iter().any(|w| own.contains(w)) && words.iter().all(|w| own.contains(w) || head.contains(w))
                };
                // by its name alone only when nothing in it says more
                let all = all || q.trim().chars().count() > 2 && of.starts_with(q.trim()) && !rows.iter().any(fits);
                let v: Vec<Row> = rows.into_iter().filter(|r| all || fits(r)).collect();
                if !v.is_empty() {
                    out.push((format!("{} › {title}", page.1), v));
                }
            }
        }
        out
    }

    /// The three states of the start button on a piece of taskbar.
    fn draw_bar(&mut self, r: Rect, k: f32) {
        let light = util::light_taskbar();
        self.gfx.round(r, 8.0, if light { hex(0xEEF1F5) } else { hex(0x1C1D21) });
        let ink = if light { hex(0x1B1B1B) } else { hex(0xFFFFFF) };
        let look = self.look();
        let n = crate::taskbar::symbol_px((44.0 * self.gfx.scale) as i32, crate::taskbar::share(look.size), look.picture.as_deref());
        let names = [tr("Normal", "Normal"), tr("Maus darüber", "Pointed at"), tr("Geöffnet", "Open")];
        let step = r.w / 3.0;
        // a narrow window needs the room for the words
        let (edge, gap) = if step < 150.0 { (8.0, 8.0) } else { (16.0, 10.0) };
        for (i, name) in names.into_iter().enumerate() {
            let img = match &look.picture {
                Some(p) if look.style == Style::Image => symbol::from_picture(p, i as u32, n),
                _ => symbol::render(look.style, i as f32, n, look.color.unwrap_or(ink.0)),
            };
            let d = n as f32 / self.gfx.scale;
            let x = r.x + step * i as f32 + edge;
            let b = rc(x, r.y + 5.0, 34.0, 34.0);
            if i > 0 {
                self.gfx.round(b, 5.0, ink.a(0.09));
            }
            self.gfx.image(&img, rc(b.x + (34.0 - d) / 2.0, b.y + (34.0 - d) / 2.0, d, d), k);
            self.gfx.text(name, rc(b.right() + gap, r.y, step - 38.0 - edge - gap, r.h), f(12.0), ink.a(0.75 * k), Al::L);
        }
    }

    /// A layout in a few strokes.
    fn mini(&mut self, l: Layout, r: Rect, t: &Theme) {
        let g = &mut self.gfx;
        let (bg, ink, hi) = (if t.dark { hex(0x111216) } else { hex(0xFFFFFF) }, t.text.a(0.5), t.link);
        let line = |g: &mut crate::gfx::Gfx, x: f32, y: f32, w: f32| {
            g.dot(x + 2.0, y + 1.5, 2.0, ink);
            g.round(rc(x + 7.0, y, w - 7.0, 3.0), 1.5, ink.a(0.32));
        };
        let mid = |w: f32| r.x + (r.w - w) / 2.0;
        match l {
            Layout::Slim => {
                let b = rc(mid(44.0), r.y, 44.0, r.h);
                g.round(b, 4.0, bg);
                for i in 0..5 {
                    line(g, b.x + 5.0, b.y + 6.0 + i as f32 * 8.0, 23.0);
                    g.dot(b.right() - 7.0, b.y + 14.0 + i as f32 * 8.0, 2.0, ink);
                }
                g.round(rc(b.x + 4.0, b.bottom() - 11.0, 26.0, 7.0), 2.0, hi.a(0.6));
            }
            Layout::Columns => {
                let b = rc(mid(66.0), r.y, 66.0, r.h);
                g.round(b, 4.0, bg);
                g.round(rc(b.x + 40.0, b.y + 3.0, 23.0, b.h - 6.0), 3.0, ink.a(0.13));
                for i in 0..5 {
                    line(g, b.x + 5.0, b.y + 6.0 + i as f32 * 8.0, 28.0);
                    g.round(rc(b.x + 44.0, b.y + 8.0 + i as f32 * 8.0, 15.0, 3.0), 1.5, ink.a(0.4));
                }
                g.round(rc(b.x + 4.0, b.bottom() - 11.0, 32.0, 7.0), 2.0, hi.a(0.6));
            }
            Layout::Grid => {
                let b = rc(mid(66.0), r.y, 66.0, r.h);
                g.round(b, 4.0, bg);
                g.round(rc(b.x + 6.0, b.y + 5.0, 54.0, 7.0), 3.0, hi.a(0.6));
                for i in 0..12 {
                    g.round(rc(b.x + 8.0 + (i % 4) as f32 * 14.0, b.y + 18.0 + (i / 4) as f32 * 10.0, 7.0, 6.0), 1.5, ink);
                }
                g.fill(rc(b.x, b.bottom() - 8.0, b.w, 1.0), ink.a(0.25));
            }
            Layout::Tiles => {
                let b = rc(r.x, r.y, r.w, r.h);
                g.round(b, 4.0, bg);
                g.round(rc(b.x, b.y, 9.0, b.h), 3.0, ink.a(0.2));
                for i in 0..5 {
                    line(g, b.x + 14.0, b.y + 6.0 + i as f32 * 8.0, 26.0);
                }
                g.round(rc(b.x + 13.0, b.bottom() - 11.0, 28.0, 7.0), 2.0, hi.a(0.6));
                for i in 0..9 {
                    g.round(rc(b.x + 48.0 + (i % 3) as f32 * 15.0, b.y + 6.0 + (i / 3) as f32 * 15.0, 13.0, 13.0), 2.0, ink.a(0.5));
                }
            }
            Layout::Hub => {
                let b = rc(mid(72.0), r.y, 72.0, r.h);
                g.round(b, 4.0, bg);
                g.dot(b.x + 9.0, b.y + 8.0, 4.0, hi);
                g.round(rc(b.x + 16.0, b.y + 6.0, 20.0, 3.0), 1.5, ink.a(0.4));
                g.round(rc(b.x + 5.0, b.y + 15.0, 62.0, 6.0), 2.0, hi.a(0.6));
                for i in 0..5 {
                    g.round(rc(b.x + 7.0 + i as f32 * 12.5, b.y + 25.0, 7.0, 6.0), 1.5, ink);
                }
                for x in [5.0, 38.0] {
                    g.round(rc(b.x + x, b.y + 36.0, 29.0, 17.0), 2.5, ink.a(0.25));
                }
            }
            Layout::Compact => {
                let b = rc(r.x + 4.0, r.y + 6.0, r.w - 8.0, r.h - 14.0);
                g.round(b, 4.0, bg);
                g.round(rc(b.x + 5.0, b.y + 5.0, b.w - 10.0, 10.0), 3.0, hi.a(0.6));
                for i in 0..3 {
                    line(g, b.x + 7.0, b.y + 20.0 + i as f32 * 8.0, b.w - 22.0);
                }
            }
        }
    }

    // ------------------------------------------------------------ input

    fn set_hit(&self, x: f32, y: f32) -> Option<usize> {
        self.set.hot.iter().position(|(r, _)| r.has(x, y))
    }
    fn set_run(&mut self, i: usize) {
        let Some((r, h)) = self.set.hot.get(i).cloned() else { return };
        self.grab_end();
        let sure = matches!(&h, Hot::Act(Act::Do(Do::Reset)));
        if !sure && !matches!(&h, Hot::Act(Act::Do(Do::Fold(_)))) {
            self.set.sure = None;
            self.set.note.clear();
            if !matches!(&h, Hot::Act(Act::DesignDrop(_) | Act::DesignOver(_))) {
                self.set.drop = None;
            }
        }
        match h {
            Hot::Act(a) => {
                let had = (self.cfg.bangs.len(), self.cfg.pages.len());
                self.do_act(a);
                // added from the search: its fields are on their page, among all the others
                let page = if self.cfg.bangs.len() > had.0 { 4 } else { 0 };
                if !self.set.find.is_empty() && (page == 4 || self.cfg.pages.len() > had.1) {
                    self.set.find.clear();
                    (self.set.page, self.set.at, self.set.edit) = (page, 0.0, None);
                    self.repaint_set();
                }
            }
            Hot::Choice(v) => self.open_choice(v, r),
            Hot::Text(id, now) => {
                self.set.focus = Some(i);
                self.begin_edit(id, &now);
            }
            Hot::Slide { .. } => {}
        }
        self.repaint_set();
    }
    fn set_slide(&mut self, i: usize, x: f32) {
        if let Some((r, Hot::Slide { v, min, max, step, set })) = self.set.hot.get(i).cloned() {
            let z = ((x - r.x) / r.w).clamp(0.0, 1.0);
            let n = min + (((max - min) as f32 * z / step as f32).round() as u32 * step).min(max - min);
            if n != v {
                self.do_act(Act::Set(value(set, n)));
            }
        }
    }
    fn set_mouse(&mut self, m: u32, x: f32, y: f32) {
        self.set.mouse = (x, y);
        match m {
            WM_MOUSEMOVE => {
                if self.set.carry.is_some() {
                    return self.carry_to(x, y);
                }
                if let Some(i) = self.set.down.filter(|i| matches!(self.set.hot.get(*i), Some((_, Hot::Slide { .. })))) {
                    return self.set_slide(i, x);
                }
                let o = self.set_hit(x, y);
                if o != self.set.over {
                    self.set.over = o;
                    self.repaint_set();
                }
            }
            WM_LBUTTONDOWN => {
                self.set.focus = None;
                self.set.over = self.set_hit(x, y);
                self.set.down = self.set.over;
                let hit = self.set.over.and_then(|i| self.set.hot.get(i)).cloned();
                let hit_none = hit.is_none();
                match hit {
                    // a second click puts the caret there
                    Some((r, Hot::Text(id, _))) if self.set.edit.as_ref().is_some_and(|e| e.0 == id) => {
                        let left = if id == Txt::Find { 32.0 } else { 10.0 };
                        if let Some((_, e)) = &mut self.set.edit {
                            e.click(&mut self.gfx, rc(r.x + left, r.y, r.w - left - 10.0, r.h), f(12.5), x);
                        }
                        self.set.focus = self.set.over;
                        self.set.down = None;
                    }
                    _ => self.set.edit = None,
                }
                if let Some(i) = self.set.down {
                    self.set_slide(i, x);
                }
                if hit_none {
                    self.set.carry = self.set.entries.iter().find(|e| e.0.has(x, y)).map(|e| Carry { from: e.1, x, y, moved: false, to: None });
                }
                self.repaint_set();
            }
            WM_LBUTTONUP => {
                if self.set.carry.is_some() {
                    self.carry_to(x, y);
                    self.carry_end();
                    return;
                }
                let d = self.set.down.take();
                if d.is_some() && d == self.set_hit(x, y) {
                    self.set_run(d.unwrap());
                }
                self.repaint_set();
            }
            _ => {
                self.set.over = None;
                self.repaint_set();
            }
        }
    }
    fn set_scroll(&mut self, d: f32) {
        let old = self.set.at;
        self.set.at = (self.set.at + d).clamp(0.0, (self.set.full - self.set.hgt).max(0.0));
        if old != self.set.at {
            self.repaint_set();
        }
    }
    fn begin_edit(&mut self, id: Txt, now: &str) {
        let mut e = Field::with(now);
        e.long = matches!(id, Txt::Url(_) | Txt::Site);
        if matches!(id, Txt::Design(_)) {
            e.most = crate::designs::LONGEST;
        }
        self.set.before = now.into();
        self.set.edit = Some((id, e));
    }
    /// Typed text counts at once.
    fn typed_in(&mut self) {
        let Some((id, s)) = self.set.edit.as_ref().map(|e| (e.0, e.1.text())) else { return };
        match id {
            Txt::Find => {
                self.set.find = s;
                self.set.at = 0.0;
                return;
            }
            Txt::Sign => {
                self.set.sign = s;
                return;
            }
            Txt::Site => {
                self.set.site = s;
                return;
            }
            Txt::Side(i) => {
                if let Some(e) = self.cfg.bar_mut(self.set.bar).get_mut(i).filter(|e| !e.is_line()) {
                    e.name = s.trim().into();
                }
                self.keep_quiet();
            }
            Txt::Note => self.cfg.note = s,
            Txt::Countdown => self.cfg.countdown = s,
            Txt::Page(id) => {
                // left empty, the old name stays
                let s = if s.trim().is_empty() { self.set.before.clone() } else { s.trim().into() };
                if let Some(p) = self.cfg.pages.iter_mut().find(|p| p.id == id) {
                    p.name = s;
                }
                self.keep_quiet();
            }
            Txt::Design(id) => {
                let s = if s.trim().is_empty() { self.set.before.clone() } else { s };
                if let Some(d) = self.cfg.designs.iter_mut().find(|d| d.id == id) {
                    d.name = s;
                }
                self.cfg.tidy_designs();
            }
            Txt::Key(i) | Txt::Url(i) => {
                if let Some(b) = self.cfg.bangs.get_mut(i) {
                    if matches!(id, Txt::Key(_)) { b.key = s } else { b.url = s.trim().into() }
                }
                self.cfg.tidy();
            }
        }
        self.changed();
    }
    fn set_char(&mut self, u: u16) {
        if std::mem::take(&mut self.set.eat) && u == 32 {
            return;
        }
        // letters of a shortcut are one word
        if matches!(self.set.edit, Some((Txt::Key(_), _))) && (u == 32 || u == 33) {
            return;
        }
        if self.set.edit.as_mut().is_some_and(|e| e.1.char(u)) {
            self.typed_in();
            self.repaint_set();
        }
    }
    fn step_focus(&mut self, vk: VIRTUAL_KEY, n: usize) {
        let back = vk == VK_UP || (vk == VK_TAB && ui::key_down(VK_SHIFT));
        let i = match self.set.focus {
            None => self.set.page,
            Some(i) if back => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
        };
        self.focus_on(i);
    }
    fn focus_on(&mut self, i: usize) {
        self.set.focus = Some(i);
        if i >= self.set.nav {
            let r = self.set.hot[i].0;
            if r.y < 60.0 {
                self.set_scroll(r.y - 90.0);
            } else if r.bottom() > self.set.hgt - 20.0 {
                self.set_scroll(r.bottom() - self.set.hgt + 60.0);
            }
        }
        if let Some((_, Hot::Text(id, now))) = self.set.focus.and_then(|i| self.set.hot.get(i)).cloned() {
            self.begin_edit(id, &now);
        }
    }
    /// The list of own shortcuts.
    fn key_rows(&self) -> Vec<Row> {
        let c = &self.cfg;
        let mut v = Vec::new();
        let wait = |t: &str| self.set.grab.as_deref().is_some_and(|g| g.eq_ignore_ascii_case(t));
        let press = || (tr("Tasten drücken …", "Press the keys …").to_string(), Act::Do(Do::Grab(String::new())), true);
        for (i, h) in c.hotkeys.iter().enumerate() {
            let taken = !self.demo && self.set.grab.is_none() && self.hot.get(i).is_some_and(|x| !x.1);
            let b = if wait(&h.target) { press() } else { (crate::keys::shown(&h.keys), Act::Do(Do::Grab(h.target.clone())), false) };
            let t = h.target.clone();
            let mut r = row(' ', &self.app_name(&h.target), if taken { tr("Geht gerade nicht: Ein anderes Programm hat diese Tasten", "Does not work now: another program has these keys") } else { "" }, Ctl::Buttons(vec![b, (tr("Entfernen", "Remove").into(), Act::set(move |c| c.hotkeys.retain(|h| h.target != t)), false)]));
            r.icon = h.target.clone();
            v.push(r);
        }
        if let Some(g) = self.set.grab.as_ref().filter(|g| self.hotkey_of(g).is_none()) {
            let mut r = row(' ', &self.app_name(g), "", Ctl::Buttons(vec![press()]));
            r.icon = g.clone();
            v.push(r);
        }
        if c.hotkeys.len() < crate::keys::MAX {
            let mut free: Vec<Item> = Vec::new();
            for p in c.pins.iter().flat_map(|g| &g.items).flat_map(|p| if p.is_folder() { p.items.iter().collect::<Vec<_>>() } else { vec![p] }) {
                if self.hotkey_of(&p.target).is_none() && !free.iter().any(|i| i.icon == p.target) {
                    free.push(Item { icon: p.target.clone(), ..Item::new(' ', &self.pin_label(p), Act::Do(Do::Grab(p.target.clone()))) });
                }
            }
            v.push(row('\u{E710}', tr("Neues Tastenkürzel", "New shortcut"), tr("Startet eine Anheftung, ohne das Menü zu öffnen. Geht auch per Rechtsklick auf jedes Programm im Menü.", "Starts a pin without opening the menu. Also by right-clicking any program in the menu."), if free.is_empty() { Ctl::None } else { Ctl::Choice(tr("Auswählen", "Choose").into(), free) }));
        }
        v
    }
    /// Keys pressed while a shortcut is waited for.
    fn grab_key(&mut self, vk: VIRTUAL_KEY) {
        let Some(t) = self.set.grab.clone() else { return };
        if vk == VK_ESCAPE {
            return self.grab_end();
        }
        self.set.note = match self.try_hotkey(&t, crate::keys::held(), vk.0) {
            crate::keys::Try::More => return,
            crate::keys::Try::No(s) => s,
            crate::keys::Try::Yes(k) if !self.hotkey_free(&k) => format!("{}: {}", crate::keys::shown(&k), tr("Windows oder ein anderes Programm hat diese Tasten schon. Bitte andere nehmen.", "Windows or another program already has these keys. Please choose others.")),
            crate::keys::Try::Yes(_) if self.hotkeys_full(&t) => format!("{} ({})", tr("Mehr Tastenkürzel gehen nicht", "No more shortcuts are possible"), crate::keys::MAX),
            crate::keys::Try::Yes(k) => {
                self.set.note.clear();
                self.set.grab = None;
                return self.do_act(Act::set(move |c| c.give_hotkey(&t, k.clone())));
            }
        };
        self.set.at = 0.0;
        self.repaint_set();
    }
    fn grab_end(&mut self) {
        if self.set.grab.take().is_some() {
            self.set.note.clear();
            if !self.demo {
                self.set_hotkeys(true);
            }
            self.repaint_set();
        }
    }
    fn set_key(&mut self, vk: VIRTUAL_KEY) {
        if self.set.grab.is_some() {
            return self.grab_key(vk);
        }
        if self.set.carry.take().is_some() {
            self.repaint_set();
            if vk == VK_ESCAPE {
                return;
            }
        }
        let n = self.set.hot.len();
        let m = ui::mods();
        if vk == VK_F && m.ctrl && !m.alt {
            let i = self.set.hot.iter().position(|h| matches!(h.1, Hot::Text(Txt::Find, _)));
            self.set.focus = i;
            self.set.edit = Some((Txt::Find, Field::with(&self.set.find)));
            return self.repaint_set();
        }
        if let Some((id, e)) = &mut self.set.edit {
            match vk {
                VK_ESCAPE | VK_RETURN => {
                    if *id == Txt::Site && vk == VK_RETURN {
                        self.fx.push(Fx::Do(Do::AddSite));
                    }
                    if *id == Txt::Find && vk == VK_ESCAPE {
                        self.set.find.clear();
                    }
                    self.set.edit = None;
                }
                VK_TAB | VK_DOWN | VK_UP => {
                    self.set.edit = None;
                    self.step_focus(vk, n);
                }
                _ => {
                    if e.key(vk, &m) == Some(true) {
                        self.typed_in();
                    }
                }
            }
            return self.repaint_set();
        }
        match vk {
            VK_ESCAPE if !self.set.find.is_empty() => self.set.find.clear(),
            VK_ESCAPE => self.fx.push(Fx::Settings(usize::MAX)),
            VK_TAB | VK_DOWN | VK_UP if n > 0 => self.step_focus(vk, n),
            VK_RETURN | VK_SPACE => {
                // a space would land in the field right after
                let field = self.set.focus.and_then(|i| self.set.hot.get(i)).is_some_and(|h| matches!(h.1, Hot::Text(..)));
                if let Some(i) = self.set.focus.filter(|_| vk == VK_RETURN || !field) {
                    // (or in one that opens now)
                    self.set.eat = vk == VK_SPACE;
                    self.set_run(i);
                }
            }
            VK_LEFT | VK_RIGHT => {
                if let Some((_, Hot::Slide { v, min, max, step, set })) = self.set.focus.and_then(|i| self.set.hot.get(i)).cloned() {
                    let n = if vk == VK_LEFT { v.saturating_sub(step).max(min) } else { (v + step).min(max) };
                    self.do_act(Act::Set(value(set, n)));
                }
            }
            VK_NEXT => self.set_scroll(self.set.hgt * 0.8),
            VK_PRIOR => self.set_scroll(-self.set.hgt * 0.8),
            VK_HOME => self.set_scroll(-1e6),
            VK_END => self.set_scroll(1e6),
            _ => {}
        }
        self.repaint_set();
    }

    fn paint_set(&mut self, dc: HDC) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.set.h, &mut r);
        }
        if r.right < 1 || r.bottom < 1 {
            return;
        }
        (self.set.w, self.set.hgt) = (r.right as f32 / self.set.scale, r.bottom as f32 / self.set.scale);
        let s = match self.set.surface.take().filter(|s| s.w == r.right && s.h == r.bottom) {
            Some(s) => s,
            None => match Surface::new(r.right, r.bottom) {
                Some(s) => s,
                None => return,
            },
        };
        self.draw_set(&s);
        s.blit(dc);
        self.set.surface = Some(s);
    }

    /// A page as a picture (README).
    #[cfg(test)]
    pub fn scroll_picture(&mut self, at: f32) {
        self.set.at = at;
        let s = Surface::new((self.set.w * self.set.scale) as i32, (self.set.hgt * self.set.scale) as i32).unwrap();
        self.draw_set(&s);
    }
    #[cfg(test)]
    pub fn type_find(&mut self, t: &str) {
        self.set.edit = Some((Txt::Find, Field::with(t)));
        self.typed_in();
        self.scroll_picture(0.0);
    }
    #[cfg(test)]
    pub fn typing(&self) -> bool {
        self.set.edit.is_some()
    }
    /// An entry of the side bar was just opened or closed, and the page moved with it.
    fn moved_away(&self) -> bool {
        let twice = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
        self.set.opened.is_some_and(|o| o.elapsed().as_millis() <= twice as u128)
    }
    /// Says something at the top of the page.
    pub fn set_note(&mut self, s: &str) {
        self.set.note = s.into();
        self.set.at = 0.0;
        self.repaint_set();
    }
    /// A design just kept: its name is there to be typed over.
    pub fn name_design(&mut self, id: u32) {
        self.set.mine = id;
        if let Some(n) = self.cfg.design(id).map(|d| d.name.clone()) {
            // not among the hits of the search, and where it can be seen
            self.set.find.clear();
            self.set.page = 1;
            self.begin_edit(Txt::Design(id), &n);
            self.set.show = Some(Txt::Design(id));
            self.repaint_set();
        }
    }
    pub fn open_entry(&mut self, i: usize) {
        // among the hits of the search there is no room for it: on its own page
        self.set.find.clear();
        self.set.page = 3;
        self.set.open = self.cfg.bar(self.set.bar).get(i).map(|s| s.target.clone()).unwrap_or_default();
        self.set.seek = Some(i as i32);
        self.set.sign.clear();
        self.set.opened = Some(std::time::Instant::now());
    }
    /// Scrolls the page so that this one stands at the top.
    pub fn scroll_to(&mut self, label: &str) -> Option<()> {
        let i = self.set.names.iter().position(|n| n.name == label)?;
        self.set.at = (self.set.hot[i].0.y + self.set.at - 76.0).max(0.0);
        Some(())
    }
    /// The same page once more, where it has scrolled to.
    pub fn picture_again(&mut self) -> Option<Surface> {
        let k = self.set.scale;
        let s = Surface::new((self.set.w * k) as i32, (self.set.hgt * k) as i32)?;
        self.draw_set(&s);
        Some(s)
    }
    pub fn picture_of_page(&mut self, page: usize, w: f32, h: f32, scale: f32) -> Option<Surface> {
        self.set.page = page;
        self.set.at = 0.0;
        self.set.over = None;
        self.set.stale = true;
        self.set.scale = scale;
        (self.set.w, self.set.hgt) = (w, h);
        let s = Surface::new((w * scale) as i32, (h * scale) as i32)?;
        self.draw_set(&s);
        Some(s)
    }
}

fn value(set: Rc<dyn Fn(&mut Config, u32)>, n: u32) -> Change {
    Rc::new(move |c| set(c, n))
}
fn link(p: &str) -> Act {
    Act::Go(Go::Run(format!("https://github.com/{}{p}", update::REPO), String::new()))
}
/// When GitHub answered last, now or before this start; a time to come says nothing.
fn last_answer(now_known: u64, kept: u64, now: u64) -> u64 {
    if now_known > 0 { now_known } else if kept > now + 60 { 0 } else { kept }
}
fn when(t: u64) -> String {
    let m = util::unix_now().saturating_sub(t) / 60;
    match m {
        0..=1 => tr("gerade eben", "just now").into(),
        2..=59 => format!("{}{m} min{}", tr("vor ", ""), tr("", " ago")),
        60..=2879 => format!("{}{} h{}", tr("vor ", ""), m / 60, tr("", " ago")),
        _ => format!("{}{} {}{}", tr("vor ", ""), m / 1440, tr("Tagen", "days"), tr("", " ago")),
    }
}

/// What was typed as the address of a web site.
fn site(s: &str) -> Option<String> {
    let s = s.trim();
    let u = if crate::menu::web_address(s).is_some() { s.to_string() } else if s.contains("://") { return None } else { format!("https://{s}") };
    let host = crate::menu::web_address(&u)?.split(['/', '?', '#']).next().unwrap_or_default().to_string();
    // a single word may be the name of a computer at home, but only when it is said to be an address
    let full = s.contains("://") && !host.starts_with(':');
    (!u.contains(char::is_whitespace) && !host.is_empty() && !host.starts_with('.') && (full || host.contains('.') && !host.ends_with('.') || host.starts_with("localhost"))).then_some(u)
}
/// side of a sign to choose, with the gap to the next
const SIGN: f32 = 40.0;
fn signs_h(v: &[(&'static str, Vec<char>)], w: f32) -> f32 {
    let cols = (w / SIGN).floor().max(1.0) as usize;
    v.iter().map(|g| 28.0 + g.1.len().div_ceil(cols) as f32 * SIGN).sum::<f32>().max(8.0) + 8.0
}
fn sign_act(n: usize, target: &str, c: char) -> Act {
    Act::SideSet(n, target.into(), Rc::new(move |s| {
        s.glyph = c.into();
        s.icon.clear();
    }))
}

trait Rows {
    fn rows(self) -> f32;
}
impl Rows for (f32, usize) {
    fn rows(self) -> f32 {
        (self.1 as f32 / self.0).ceil()
    }
}

const ACCENTS: [u32; 8] = [0xF3A552, 0xE0637A, 0xB07CE8, 0x5B8DEF, 0x2FA5C9, 0x2FA58C, 0x7CB342, 0xD9A21B];
const SWATCH: [u32; 8] = [0x0F1012, 0x3A3D44, 0x24476B, 0x1F5F57, 0x5A2F52, 0xF3A552, 0xD9DEE6, 0xF3E6D2];
const INKS: [u32; 8] = [0xFFFFFF, 0xF3CD86, 0xF7B7A3, 0xD9C2F5, 0xB5D8F7, 0xB8E8D0, 0x33291A, 0x101115];
enum Swatch {
    Colour(u32),
    None,
    Own(Option<u32>),
}
fn colours(now: Option<u32>, none: bool, set: &Rc<dyn Fn(&mut Config, Option<u32>)>, which: Paint) -> Vec<(Swatch, bool, Act)> {
    let act = |v: Option<u32>| {
        let s = set.clone();
        Act::set(move |c| s(c, v))
    };
    let mut out = Vec::new();
    if none {
        out.push((Swatch::None, now.is_none(), act(None)));
    }
    let list = match which {
        Paint::Menu | Paint::Second => SWATCH,
        Paint::Ink => INKS,
        Paint::Bar | Paint::Side(_) => crate::signs::COLOURS,
        _ => ACCENTS,
    };
    out.extend(list.iter().map(|c| (Swatch::Colour(*c), now == Some(*c), act(Some(*c)))));
    let own = now.filter(|c| !list.contains(c));
    out.push((Swatch::Own(own), own.is_some(), Act::Do(Do::Colour(which))));
    out
}

// ---------------------------------------------------------------- the window

/// Opens the window on a page, or brings it to the front. usize::MAX closes it.
pub fn open(page: usize) {
    let Some(h) = app::with(|a| a.set.h) else { return };
    unsafe {
        if page == usize::MAX {
            if !h.is_invalid() {
                let _ = DestroyWindow(h);
            }
            return;
        }
        app::hide();
        if !h.is_invalid() {
            app::with(|a| {
                a.set.page = page.min(8);
                a.grab_end();
                a.set.find.clear();
                a.set.edit = None;
                a.set.at = 0.0;
                a.set.stale = true;
                a.repaint_set();
            });
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            app::front(h);
            return;
        }
        ui::register(w!("GimboStartSettings"), Some(proc), false);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let m = MonitorFromPoint(p, MONITOR_DEFAULTTOPRIMARY);
        let (_, work) = ui::monitor_info(m);
        let k = ui::dpi_scale(m);
        let (w, hh) = (((1080.0 * k) as i32).min(work.right - work.left - 20), ((760.0 * k) as i32).min(work.bottom - work.top - 20));
        let (x, y) = (work.left + (work.right - work.left - w) / 2, work.top + (work.bottom - work.top - hh) / 2);
        let title = util::wide(tr("Gimbo Start – Einstellungen", "Gimbo Start – Settings"));
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("GimboStartSettings"), PCWSTR(title.as_ptr()), WS_OVERLAPPEDWINDOW, x, y, w, hh, None, None, None, None) else {
            util::log("settings window: not created");
            return;
        };
        app::with(|a| {
            a.set = Set { h, scale: k, page: page.min(8), stale: true, ..Default::default() };
            ui::dress_frame(h, &a.theme, a.theme.base);
        });
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        app::front(h);
    }
}
/// The title bar follows a new theme.
pub fn redress() {
    app::with(|a| {
        if !a.set.h.is_invalid() {
            a.set.samples = Default::default();
            a.set.cards.clear();
            a.set.back = None;
            ui::dress_frame(a.set.h, &a.theme, a.theme.base);
        }
    });
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                app::with(|a| if a.set.h == h { a.paint_set(dc) });
                let _ = EndPaint(h, &ps);
                crate::say::changed(h, Win::Settings);
            }
            WM_GETOBJECT => return crate::say::answer(h, Win::Settings, w, l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)),
            app::WM_SAY => crate::say::act(Win::Settings, l.0 as i32, w.0 == 1),
            WM_ERASEBKGND => return LRESULT(1),
            WM_GETMINMAXINFO => {
                let k = ui::dpi_scale(MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY));
                let i = &mut *(l.0 as *mut MINMAXINFO);
                let (_, work) = ui::monitor_info(MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY));
                i.ptMinTrackSize = POINT { x: ((720.0 * k) as i32).min(work.right - work.left), y: ((500.0 * k) as i32).min(work.bottom - work.top) };
            }
            WM_SIZE => {
                app::with(|a| {
                    a.set.stale = true;
                    a.repaint_set();
                });
                app::popup_hide();
            }
            WM_MOVE => app::popup_hide(),
            WM_DPICHANGED => {
                let r = &*(l.0 as *const RECT);
                app::with(|a| {
                    a.set.scale = loword(w.0 as isize) as f32 / 96.0;
                    a.set.stale = true;
                });
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_ACTIVATE => {
                // only peek: it may come while the menu is still being hidden
                app::peek(|a| a.repaint_set());
                // back from the settings of Windows, perhaps
                if loword(w.0 as isize) != 0 {
                    app::peek(|a| a.examine_again(0));
                }
                if loword(w.0 as isize) == 0 {
                    app::with(|a| a.grab_end());
                    // the menu may change the same text meanwhile
                    app::with(|a| {
                        if a.set.edit.as_ref().is_some_and(|e| e.0 != Txt::Find) {
                            a.set.edit = None;
                            a.repaint_set();
                        }
                    });
                }
                if loword(w.0 as isize) == 0 && app::with(|a| a.popup.from_settings) == Some(true) {
                    app::popup_hide();
                }
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                // the second click of a double one: something else lies there since the first
                if m == WM_LBUTTONDBLCLK && app::with(|a| a.moved_away()) == Some(true) {
                    return LRESULT(0);
                }
                let m = if m == WM_LBUTTONDBLCLK { WM_LBUTTONDOWN } else { m };
                match m {
                    WM_LBUTTONDOWN => {
                        if app::with(|a| a.popup.shown) == Some(true) {
                            app::popup_hide();
                            return LRESULT(0);
                        }
                        SetCapture(h);
                    }
                    WM_LBUTTONUP => {}
                    _ => app::watch_leave(h),
                }
                app::with(|a| {
                    let k = a.set.scale;
                    a.set_mouse(m, loword(l.0) as f32 / k, hiword(l.0) as f32 / k)
                });
                // afterwards: it sends WM_CAPTURECHANGED at once, which forgets what was pressed
                if m == WM_LBUTTONUP {
                    let _ = ReleaseCapture();
                }
            }
            WM_MOUSELEAVE_ => {
                app::with(|a| a.set_mouse(m, -1.0, -1.0));
            }
            WM_CAPTURECHANGED => {
                app::with(|a| {
                    a.set.down = None;
                    if a.set.carry.take().is_some() {
                        a.repaint_set();
                    }
                });
            }
            WM_GESTURENOTIFY | WM_GESTURE => {
                let Some(s) = ui::swipe(h, m, l) else { return DefWindowProcW(h, m, w, l) };
                app::with(|a| {
                    (a.set.down, a.set.carry) = (None, None);
                    a.set_scroll(-s.d / a.set.scale);
                });
            }
            WM_MOUSEWHEEL => {
                app::with(|a| {
                    let d = hiword(w.0 as isize) as f32 / 120.0;
                    if a.popup.shown { a.popup_wheel(d) } else { a.set_scroll(-d * 72.0) }
                });
            }
            // Alt+Shift+B comes this way
            WM_SYSKEYDOWN if app::with(|a| a.set.grab.is_some()) == Some(true) => {
                app::with(|a| a.set_key(VIRTUAL_KEY(w.0 as u16)));
            }
            // no menu bar here: Alt and a letter would only beep
            WM_SYSCHAR if w.0 != 0x20 => {}
            WM_KEYDOWN => {
                let vk = VIRTUAL_KEY(w.0 as u16);
                // held down, Enter does not press again and again
                if matches!(vk, VK_RETURN | VK_SPACE) && l.0 >> 30 & 1 != 0 {
                    return LRESULT(0);
                }
                app::with(|a| if a.popup.shown { a.popup_key(vk) } else { a.set_key(vk) });
            }
            WM_CHAR => {
                app::with(|a| if !a.popup.shown { a.set_char(w.0 as u16) });
            }
            WM_CLOSE => {
                let _ = DestroyWindow(h);
            }
            WM_DESTROY => {
                app::popup_hide();
                crate::say::gone_for_good(h);
                app::with(|a| {
                    a.grab_end();
                    a.set = Set::default();
                    // the sizes of the preview are not needed again
                    a.icons.drop_sizes();
                    // a picture chosen anew may have the name of the old one
                    a.icons.renew();
                    a.gfx.trim();
                    if !a.menu.shown {
                        a.menu.cells = Vec::new();
                    }
                });
                app::save();
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

// ---------------------------------------------------------------- doing

enum Pick {
    Picture,
    Icon,
    Program,
    Folder,
    Save(String),
    Json,
}
/// Windows' dialog for files. Runs its own message loop, so nothing of the state may be in use.
fn pick(owner: HWND, title: &str, what: Pick) -> Option<String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let d: IFileDialog = match what {
            Pick::Save(_) => CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?,
            _ => CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?,
        };
        let t = util::wide(title);
        let _ = d.SetTitle(PCWSTR(t.as_ptr()));
        let mut o = d.GetOptions().ok()? | FOS_FORCEFILESYSTEM;
        let set = |n: PCWSTR, s: PCWSTR| {
            let _ = d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: n, pszSpec: s }]);
        };
        match &what {
            Pick::Picture => set(w!("PNG, JPG, BMP, GIF, ICO"), w!("*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.ico;*.webp")),
            Pick::Icon => set(w!("ICO, PNG, JPG, EXE"), w!("*.ico;*.png;*.jpg;*.jpeg;*.bmp;*.exe")),
            // the shortcut itself, not what it leads to
            Pick::Program => o |= FOS_NODEREFERENCELINKS,
            Pick::Folder => o |= FOS_PICKFOLDERS,
            Pick::Json => set(w!("JSON"), w!("*.json")),
            Pick::Save(n) => {
                let n = util::wide(n);
                let _ = d.SetFileName(PCWSTR(n.as_ptr()));
                let _ = d.SetDefaultExtension(w!("json"));
                set(w!("JSON"), w!("*.json"));
            }
        }
        let _ = d.SetOptions(o);
        d.Show(Some(owner)).ok()?;
        d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok().map(util::take_pwstr)
    }
}
fn colour(owner: HWND, now: u32) -> Option<u32> {
    use windows::Win32::UI::Controls::Dialogs::*;
    static mut OWN: [COLORREF; 16] = [COLORREF(0xFFFFFF); 16];
    let swap = |c: u32| (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF);
    unsafe {
        let mut c = CHOOSECOLORW { lStructSize: size_of::<CHOOSECOLORW>() as u32, hwndOwner: owner, rgbResult: COLORREF(swap(now)), lpCustColors: &raw mut OWN as *mut COLORREF, Flags: CC_FULLOPEN | CC_RGBINIT, ..Default::default() };
        ChooseColorW(&mut c).as_bool().then(|| swap(c.rgbResult.0))
    }
}

/// A picture that was chosen and looked at: for the menu (or the button), the number of the choice,
/// which one, whether it can be read, and the one before.
struct Seen {
    menu: bool,
    n: u32,
    p: String,
    fine: bool,
    was: String,
}
static SEEN: std::sync::Mutex<Vec<Seen>> = std::sync::Mutex::new(Vec::new());
pub fn picture_chosen() {
    let v = std::mem::take(&mut *SEEN.lock().unwrap());
    for s in v {
        app::with(|a| a.picture_seen(s));
    }
}
impl App {
    /// Only the answer to the last choice counts, and only while the look is still the one of then.
    fn picture_seen(&mut self, s: Seen) {
        let to = if s.menu { &mut self.cfg.picture } else { &mut self.cfg.button_picture };
        if self.pictures_asked[s.menu as usize] != s.n || *to != s.was {
            return;
        }
        if s.fine {
            *to = s.p;
            self.changed();
        } else {
            self.set.note = tr("Dieses Bild lässt sich nicht lesen", "This picture cannot be read").into();
            self.set.at = 0.0;
        }
        self.repaint_set();
    }
    /// A picture still being looked at was meant for the look before this one.
    pub fn pictures_late(&mut self) {
        self.pictures_asked.iter_mut().for_each(|n| *n += 1);
    }
}
fn note(s: String) {
    app::with(|a| {
        a.set.note = s;
        a.set.at = 0.0;
        a.repaint_set();
    });
}


impl App {
    /// Changes the side bar that was shown before a dialog, whichever is shown now. Gone: nothing.
    fn at_bar(&mut self, bar: u32, x: Act) {
        if bar != 0 && !self.cfg.own_bar(bar) {
            return;
        }
        let now = std::mem::replace(&mut self.set.bar, bar);
        let open = std::mem::replace(&mut self.menu.shown, false);
        self.do_act(x);
        (self.set.bar, self.menu.shown) = (now, open);
    }
}

pub fn perform(d: Do) {
    // (a page without a side bar of its own shows the one they share)
    let Some((h, c, bar)) = app::with(|a| (a.set.h, a.cfg.clone(), if a.cfg.own_bar(a.set.bar) { a.set.bar } else { 0 })) else { return };
    let set = |f: &dyn Fn(&mut Config)| {
        app::with(|a| {
            f(&mut a.cfg);
            a.cfg.tidy();
            a.changed();
        });
    };
    match d {
        Do::Page(p) => {
            app::with(|a| {
                a.set.page = p;
                // (its name speaks the language of before)
                a.set.folds.retain(|f| !f.contains(" · "));
                a.set.find.clear();
                a.set.edit = None;
                a.set.at = 0.0;
                a.set.stale = true;
                a.repaint_set();
            });
        }
        Do::Fold(n) => {
            app::with(|a| {
                if !a.set.folds.remove(&n) {
                    a.set.folds.insert(n);
                }
                a.repaint_set();
            });
        }
        Do::ShellMenu(on) => {
            if !crate::shellmenu::set(on) {
                note(tr("Windows hat die Änderung nicht angenommen", "Windows did not accept the change").into());
            }
            app::with(|a| {
                a.examine_again(0);
                a.repaint_set();
            });
        }
        Do::Autostart(on) => {
            let ok = set_autostart(on);
            crate::early::fit();
            if !ok {
                note(tr("Windows hat die Änderung nicht angenommen", "Windows did not accept the change").into());
            }
            app::with(|a| {
                a.examine_again(0);
                a.repaint_set();
            });
        }
        Do::MenuPicture | Do::ButtonPicture => {
            if let Some(p) = pick(h, tr("Bild auswählen", "Choose a picture"), Pick::Picture) {
                // looked at on the side: it may be large, or far away
                let menu = d == Do::MenuPicture;
                let asked = app::with(|a| {
                    a.pictures_asked[menu as usize] += 1;
                    (a.main.0 as isize, a.pictures_asked[menu as usize], if menu { a.cfg.picture.clone() } else { a.cfg.button_picture.clone() })
                });
                let Some((main, n, was)) = asked else { return };
                util::spawn_com("chosen", move || {
                    let fine = crate::gfx::load_picture(&p, 64).is_some();
                    SEEN.lock().unwrap().push(Seen { menu, n, p, fine, was });
                    app::post(main, app::WM_CHOSEN, 0);
                });
            }
        }
        Do::Colour(w) => {
            let now = match w {
                Paint::Menu => c.color.unwrap_or(0x24476B),
                Paint::Accent => c.accent.unwrap_or_else(util::windows_accent),
                Paint::Button => c.button_color,
                Paint::Second => c.color2.unwrap_or(0x141217),
                Paint::Ink => c.ink.unwrap_or(0xF3CD86),
                Paint::Bar => c.side_color,
                Paint::Side(n) => c.bar(bar).get(n).and_then(|s| s.color).unwrap_or(c.side_color),
            };
            let whose = if let Paint::Side(n) = w { c.bar(bar).get(n).map(|s| s.target.clone()) } else { None };
            if let Some(n) = colour(h, now) {
                set(&|c| match w {
                    Paint::Menu => c.color = Some(n),
                    Paint::Accent => c.accent = Some(n),
                    Paint::Button => c.button_color = n,
                    Paint::Second => c.color2 = Some(n),
                    Paint::Ink => c.ink = Some(n),
                    Paint::Bar => c.side_color = n,
                    // the bar may have been put in another order meanwhile
                    Paint::Side(_) if bar != 0 && !c.own_bar(bar) => {}
                    Paint::Side(i) => if let Some(s) = c.bar_mut(bar).get_mut(i).filter(|s| Some(&s.target) == whose.as_ref()) { s.color = Some(n) },
                });
            }
        }
        Do::AddFile | Do::AddFolder => {
            let what = if d == Do::AddFile { Pick::Program } else { Pick::Folder };
            if let Some(p) = pick(h, tr("Zur Symbolleiste hinzufügen", "Add to the side bar"), what) {
                app::with(|a| a.at_bar(bar, Act::SideAdd(p)));
            }
        }
        Do::AddSite => {
            app::with(|a| {
                if let Some(u) = site(&a.set.site) {
                    a.set.site.clear();
                    a.set.edit = None;
                    // there already: that one is shown
                    match a.cfg.bar(a.set.bar).iter().position(|s| s.target.eq_ignore_ascii_case(&u)) {
                        Some(i) => a.open_entry(i),
                        None => {
                            a.do_act(Act::SideAdd(u));
                            // the last one there is room for moves the page as well
                            a.set.opened = Some(std::time::Instant::now());
                        }
                    }
                    a.repaint_set();
                }
            });
        }
        Do::AddSearchFolder => {
            if let Some(p) = pick(h, tr("Ordner für die Suche", "Folder to search"), Pick::Folder) {
                set(&|c| if !c.folders.contains(&p) { c.folders.push(p.clone()) });
            }
        }
        Do::PinIcon(a, target) => {
            if let Some(p) = pick(h, tr("Symbol auswählen", "Choose an icon"), Pick::Icon) {
                // the pins may have been put in another order meanwhile
                set(&|c| if let Some(x) = c.at_mut(a).filter(|x| x.target == target) { x.icon = p.clone() });
            }
        }
        Do::SideIcon(n, target, program) => {
            let (title, what) = if program { (tr("Programm auswählen", "Choose a program"), Pick::Program) } else { (tr("Symbol auswählen", "Choose an icon"), Pick::Icon) };
            if let Some(p) = pick(h, title, what) {
                app::with(|a| a.at_bar(bar, Act::SideSet(n, target, Rc::new(move |s| {
                    s.icon = p.clone();
                    s.glyph.clear();
                }))));
            }
        }
        Do::SideOpen(t) => {
            app::with(|a| {
                if !a.set.find.is_empty() {
                    if let Some(i) = a.cfg.bar(a.set.bar).iter().position(|s| s.target == t) {
                        a.open_entry(i);
                    }
                } else if a.set.open != t {
                    a.set.open = t;
                } else {
                    a.set.open.clear();
                }
                a.set.opened = Some(std::time::Instant::now());
                a.set.sign.clear();
                a.set.edit = None;
                a.repaint_set();
            });
        }
        Do::SideEdit(b, n) => {
            open(3);
            app::with(|a| {
                a.set.bar = b;
                let i = n.filter(|n| *n < a.cfg.bar(b).len());
                a.set.open = i.map(|i| a.cfg.bar(b)[i].target.clone()).unwrap_or_default();
                a.set.sign.clear();
                a.set.seek = i.map(|i| i as i32).or(Some(-1));
                a.repaint_set();
            });
        }
        Do::Grab(t) if t.is_empty() => {
            app::with(|a| a.grab_end());
        }
        Do::Grab(t) => {
            // asked for in the menu: the page is not open yet, or lies behind
            if app::with(|a| a.set.h.is_invalid() || a.set.page != 5 || !a.set.find.is_empty() || unsafe { GetForegroundWindow() } != a.set.h) == Some(true) {
                open(5);
            }
            app::with(|a| {
                a.set_hotkeys(false);
                a.set.grab = Some(t);
                a.repaint_set();
            });
        }
        Do::Export if app::with(|a| a.locked && !a.demo) == Some(true) => note(tr("Nicht gesichert: Deine Einstellungen konnten beim Start nicht gelesen werden, es wären nur die Vorgaben.", "Not saved: your settings could not be read at the start, it would only be the defaults.").into()),
        Do::Import | Do::Reset if app::with(|a| a.locked && !a.demo) == Some(true) => note(tr("Nichts geändert: Die Datei mit den Einstellungen war beim Start gesperrt, es würde nichts gespeichert. Bitte Gimbo Start neu starten.", "Nothing changed: the settings file was locked at the start, nothing would be saved. Please restart Gimbo Start.").into()),
        Do::Export => {
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let n = format!("Gimbo-Start-{}-{:04}-{:02}-{:02}.json", tr("Einstellungen", "Settings"), t.wYear, t.wMonth, t.wDay);
            if let Some(p) = pick(h, tr("Einstellungen sichern", "Back up settings"), Pick::Save(n)) {
                // as it is now: the menu could be used while the dialog was open
                let c = app::with(|a| a.cfg.clone()).unwrap_or(c);
                note(match write_backup(std::path::Path::new(&p), &c, &crate::designs::pictures()) {
                    Ok(out) if out.is_empty() => format!("{} {p}", tr("Gesichert:", "Saved:")),
                    Ok(out) => format!("{} {p}. {} {}.", tr("Gesichert:", "Saved:"), tr("Diese Bilder gingen nicht mit:", "These pictures could not go along:"), out.join(", ")),
                    Err(e) => format!("{} {e}", tr("Nicht gesichert:", "Not saved:")),
                });
            }
        }
        Do::Import => {
            if let Some(p) = pick(h, tr("Einstellungen wiederherstellen", "Restore settings"), Pick::Json) {
                let b = match std::fs::read(&p) {
                    Ok(b) => b,
                    Err(e) => return note(format!("{} {e}", tr("Die Datei lässt sich nicht lesen:", "The file cannot be read:"))),
                };
                match read_backup(&b) {
                    Some((mut new, whole)) => {
                        let (pics, newer) = backup_more(&b);
                        let missing = crate::designs::unpack_all(&mut new, pics, &crate::designs::pictures());
                        if !keep_before(&app::with(|a| a.cfg.clone()).unwrap_or(c)) {
                            return;
                        }
                        // its look may be that of the night: day or night is looked at anew
                        app::with(|a| a.usage.phase = "?".into());
                        set(&|c| *c = new.clone());
                        // the page left open was one of the settings before
                        app::with(|a| a.all_new());
                        let part = if newer { tr(" Die Sicherung ist von einer neueren Version: Was diese hier nicht kennt, fehlt.", " The backup is from a newer version: what this one does not know is missing.") } else if whole { "" } else { tr(" Einzelne Werte wurden nicht verstanden und stehen auf der Vorgabe.", " Some values were not understood and are back to their defaults.") };
                        let gone = if missing.is_empty() { String::new() } else { format!(" {} {}.", tr("Diese Bilder gibt es hier nicht:", "These pictures are not here:"), missing.join(", ")) };
                        note(format!("{}{part}{gone} {}", tr("Wiederhergestellt.", "Restored."), tr(KEPT.0, KEPT.1)));
                    }
                    None => note(tr("Das ist keine Sicherung von Gimbo Start", "This is not a backup of Gimbo Start").into()),
                }
            }
        }
        Do::Reset => {
            // the second half of a double click is no answer
            let least = std::time::Duration::from_millis(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() } as u64);
            let go = app::with(|a| {
                let go = a.set.sure.is_some_and(|t| t.elapsed() > least);
                a.set.sure.get_or_insert_with(std::time::Instant::now);
                go
            });
            if go == Some(true) {
                if !keep_before(&c) {
                    app::with(|a| a.set.sure = None);
                    return;
                }
                set(&|c| *c = Config { pins: std::mem::take(&mut c.pins), side: std::mem::take(&mut c.side), pages: std::mem::take(&mut c.pages), note: std::mem::take(&mut c.note), countdown: std::mem::take(&mut c.countdown), bangs: std::mem::take(&mut c.bangs), hotkeys: std::mem::take(&mut c.hotkeys), hidden: std::mem::take(&mut c.hidden), designs: std::mem::take(&mut c.designs), first_done: true, ..Default::default() });
                app::with(|a| {
                    a.set.sure = None;
                    a.usage.old_look = None;
                    a.fx.push(Fx::SaveUsage);
                });
                note(format!("{} {}", tr("Alle Einstellungen stehen wieder am Anfang.", "All settings are back to the start."), tr(KEPT.0, KEPT.1)));
            }
            app::with(|a| a.repaint_set());
        }
        Do::DesignSave(id) => {
            let Some(name) = c.design(id).map(|d| d.name.clone()) else { return };
            let file: String = name.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) { '-' } else { c }).collect();
            if let Some(p) = pick(h, tr("Design weitergeben", "Pass on a design"), Pick::Save(format!("Gimbo-Start-Design {}.json", file.trim_end_matches(['.', ' '])))) {
                // renamed or changed meanwhile: as it is now
                let Some(d) = app::with(|a| a.cfg.design(id).cloned()).flatten() else { return };
                note(match crate::designs::write(&d, std::path::Path::new(&p)) {
                    Ok(()) => format!("{} {p}", tr("Gespeichert, mit allen Bildern:", "Saved, with all its pictures:")),
                    Err(e) => format!("{} {e}", tr("Nicht gespeichert:", "Not saved:")),
                });
            }
        }
        Do::DesignOpen if c.designs.len() >= crate::designs::MAX => note(tr("Mehr Designs gehen nicht, erst eines entfernen", "No more designs are possible, remove one first").into()),
        Do::DesignOpen => {
            if let Some(p) = pick(h, tr("Design aus einer Datei", "Design from a file"), Pick::Json) {
                match crate::designs::read(std::path::Path::new(&p), &crate::designs::pictures()) {
                    Ok((name, look, whole)) => {
                        let id = app::with(|a| {
                            let id = a.cfg.keep_design(&name, look)?;
                            a.changed();
                            a.wear(id);
                            a.set.mine = id;
                            Some(id)
                        });
                        note(match (id.flatten(), whole) {
                            (None, _) => tr("Mehr Designs gehen nicht, erst eines entfernen", "No more designs are possible, remove one first").into(),
                            (_, true) => tr("Design geladen und angezogen. „Voriges Aussehen“ holt das alte zurück.", "Design loaded and put on. “Previous look” brings back the old one.").into(),
                            _ => tr("Design geladen. Ein Teil davon wurde nicht verstanden und steht auf der Vorgabe.", "Design loaded. A part of it was not understood and is as by default.").to_string(),
                        });
                    }
                    Err(e) => note(e),
                }
            }
        }
        Do::OpenHome => {
            let _ = std::fs::create_dir_all(util::home_dir());
            crate::launch::go(Go::Open(util::home_dir().to_string_lossy().into_owned()));
        }
        Do::Examine => {
            app::with(|a| a.examine(0));
        }
        Do::Mend(i) => {
            app::with(|a| {
                if let Some((_, x)) = a.set.checks.as_ref().and_then(|v| v.get(i)).and_then(|k| a.check_line(k).mend) {
                    a.do_act(x);
                }
            });
            app::with(|a| a.examine(900));
        }
        Do::FindBars => {
            app::with(|a| if let Some(b) = &a.bar { b.seek() });
        }
        Do::Taskbar(n, v) => {
            let (k, name, _) = tb(n);
            if util::reg_set_u32(HKEY_CURRENT_USER, k, name, v) {
                tell_taskbar();
            } else {
                note(tr("Windows hat die Änderung nicht angenommen", "Windows did not accept the change").into());
            }
            app::with(|a| {
                a.examine_again(1500);
                a.repaint_set();
            });
        }
        Do::AutoHide(on) => {
            use windows::Win32::UI::Shell::*;
            unsafe {
                SHAppBarMessage(ABM_SETSTATE, &mut APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: FindWindowW(w!("Shell_TrayWnd"), None).unwrap_or_default(), lParam: LPARAM(if on { ABS_AUTOHIDE } else { ABS_ALWAYSONTOP } as isize), ..Default::default() });
            }
            app::with(|a| a.repaint_set());
        }
        Do::Check => {
            app::with(|a| {
                update::check(&a.update, a.main, app::WM_UPDATE, false);
                a.repaint_set();
            });
        }
        Do::Install => {
            let staged = app::with(|a| {
                let s = a.update.lock().unwrap().status.clone();
                if let Status::Available(r) = s {
                    // seen in its own status: free it for loading
                    a.update.lock().unwrap().status = Status::Idle;
                    update::fetch(&a.update, r, a.main, app::WM_UPDATE, true);
                    a.repaint_set();
                    return false;
                }
                update::place_staged(&a.update)
            });
            if staged == Some(true) {
                restart();
            }
        }
        Do::Cancel => {
            app::with(|a| update::cancel(&a.update));
        }
        Do::ShowMenu => app::show(None, Default::default()),
        Do::Quit => {
            crate::early::ended();
            app::with(|a| a.fx.push(Fx::Quit));
        }
    }
}

fn c_names(c: &Config) -> String {
    c.designs.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join(" ")
}
/// `pics`: the folder whose pictures go along; empty for a backup that stays beside them. Names
/// those that could not.
fn write_backup(p: &std::path::Path, c: &Config, pics: &std::path::Path) -> Result<Vec<String>, String> {
    let (pics, out) = crate::designs::pack_all(c, pics);
    let b = serde_json::to_vec_pretty(&serde_json::json!({ "pictures": pics, "app": crate::cfg::KEEP, "version": env!("CARGO_PKG_VERSION"), "config": c })).map_err(|e| e.to_string())?;
    util::write_safe(p, &b).map_err(|e| e.to_string())?;
    Ok(out)
}
const KEPT: (&str, &str) = ("Der Stand davor liegt als Sicherung bei den Einstellungen.", "The state before is kept as a backup beside the settings.");
/// The state before a restore or reset, as a backup that can be restored itself. False: not
/// written, so nothing may be replaced.
fn keep_before(c: &Config) -> bool {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let r = keep_in(&util::home_dir(), &format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond), c);
    if let Err(e) = &r {
        note(format!("{} {e}", tr("Nichts geändert, der jetzige Stand ließ sich nicht sichern:", "Nothing changed, the present state could not be backed up:")));
    }
    r.is_ok()
}
fn keep_in(dir: &std::path::Path, stamp: &str, c: &Config) -> Result<(), String> {
    const NAME: &str = "config.vorher-";
    let new = dir.join(format!("{NAME}{stamp}.json"));
    let mut v: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(NAME) && e.path().extension().is_some_and(|x| x == "json")).map(|e| e.path()).collect();
    // going through the backups one by one costs none of them, those of older versions too
    let mut now = c.clone();
    now.tidy();
    if let Some(p) = v.iter().find(|p| std::fs::read(p).ok().and_then(|b| read_backup(&b)).is_some_and(|(x, whole)| whole && x == now)) {
        // the state before this step again: not the next one to go
        if new > *p && !new.exists() {
            let _ = std::fs::rename(p, &new);
        }
        return Ok(());
    }
    write_backup(&new, c, std::path::Path::new(""))?;
    // the last few are enough; the new one stays, whatever the clock said before
    v.retain(|p| *p != new);
    v.sort();
    for p in v.iter().rev().skip(4) {
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}
/// The settings in a backup, and whether all of it was understood.
pub fn read_backup(b: &[u8]) -> Option<(Config, bool)> {
    let v: serde_json::Value = serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)).ok()?;
    if v["app"] != crate::cfg::KEEP {
        return None;
    }
    let (mut c, whole): (Config, bool) = crate::cfg::read(v["config"].clone())?;
    c.tidy();
    Some((c, whole))
}

/// What else is in a backup: pictures, and whether a newer version wrote it.
fn backup_more(b: &[u8]) -> (std::collections::BTreeMap<String, crate::designs::Pic>, bool) {
    let mut v: serde_json::Value = serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b)).unwrap_or_default();
    let newer = v["version"].as_str().and_then(update::parse_version).is_some_and(|x| x > update::current());
    (serde_json::from_value(v["pictures"].take()).unwrap_or_default(), newer)
}

/// Windows' taskbar reads its settings again when told so.
fn tell_taskbar() {
    std::thread::spawn(|| unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("TraySettings").as_ptr() as isize), SMTO_ABORTIFHUNG, 500, None);
    });
}

impl App {
    /// Other settings took the place of all there was: nothing of before leads into them.
    fn all_new(&mut self) {
        (self.usage.page, self.usage.old_look, self.set.bar) = (0, None, 0);
        self.undo.clear();
        self.pictures_late();
        self.fx.push(Fx::SaveUsage);
    }
    /// Nobody would notice if the program started anew now, and nothing would be lost.
    pub fn quiet(&self, idle: u32) -> bool {
        !self.menu.shown && self.set.h.is_invalid() && idle > 120 && !self.notice.busy() && self.may_restart()
    }
    /// The place of an entry of the side bar may have changed: its name is no longer being typed.
    pub fn end_side_name(&mut self) {
        if matches!(self.set.edit, Some((Txt::Side(_), _))) {
            self.set.edit = None;
        }
    }
}

// ---------------------------------------------------------------- updates

/// Is it time to ask for a newer version? Once a day, but every hour while no answer came, and soon
/// when one is known already. (A time to come: the clock was wrong once.)
fn due(now: u64, checked: u64, answered: u64, known: bool) -> bool {
    now.abs_diff(checked) > if known { 900 } else if answered < checked { 3600 } else { 86_400 }
}
/// Every minute: is it time to look, is there a quiet moment to install?
pub fn update_tick() {
    let ready = app::with(|a| {
        let s = a.update.lock().unwrap().status.clone();
        let now = util::unix_now();
        // found before the PC was restarted: soon again
        let known = s == Status::Idle && update::parse_version(&a.usage.update_found).is_some_and(|v| v > update::current());
        match (a.cfg.updates, s) {
            // loaded for "automatic", which it no longer is: only a find, and looking goes on
            (Updates::Off | Updates::Notify, Status::Staged(r, _)) => {
                a.update.lock().unwrap().status = Status::Available(r);
                a.repaint_set();
            }
            (Updates::Off, _) => {}
            (Updates::Auto, Status::Available(r)) if r.signed => {
                a.update.lock().unwrap().status = Status::Idle;
                update::fetch(&a.update, r, a.main, app::WM_UPDATE, false);
            }
            (Updates::Auto, Status::Staged(..)) => return a.quiet(idle_secs()) && update::place_staged(&a.update),
            (_, Status::Idle | Status::Current | Status::Failed(_) | Status::Available(_)) if due(now, a.usage.update_checked, a.usage.update_answered, known) => {
                a.usage.update_checked = now;
                a.fx.push(Fx::SaveUsage);
                update::check(&a.update, a.main, app::WM_UPDATE, true);
            }
            _ => {}
        }
        false
    });
    if ready == Some(true) {
        restart();
    }
}
fn idle_secs() -> u32 {
    unsafe {
        let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let _ = GetLastInputInfo(&mut i);
        windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(i.dwTime) / 1000
    }
}
/// The updater reports news.
pub fn update_changed() {
    let placed = app::with(|a| {
        a.set.stale = true;
        a.repaint_set();
        let (placed, at, found) = {
            let s = a.update.lock().unwrap();
            let found = match &s.status {
                Status::Available(r) => Some(update::ver_text(r.version)),
                Status::Current => Some(String::new()),
                _ => None,
            };
            (s.status == Status::Placed, s.checked, found)
        };
        if let Some(f) = found.filter(|f| *f != a.usage.update_found) {
            a.usage.update_found = f;
            a.fx.push(Fx::SaveUsage);
        }
        // (not "later than": the clock may have been ahead)
        if at != 0 && at != a.usage.update_answered {
            a.usage.update_answered = at;
            a.fx.push(Fx::SaveUsage);
        }
        // the hint in the open menu comes and goes with it
        if a.menu.shown && (a.menu.update.w > 0.0) != (a.new_version().is_some() || a.usage.later.is_some()) {
            a.build();
            a.repaint_menu();
        }
        placed
    });
    if placed == Some(true) {
        restart();
    }
}
fn restart() {
    app::save();
    match std::process::Command::new(util::exe_path()).arg("--updated").arg(std::process::id().to_string()).spawn() {
        Ok(_) => {
            app::with(|a| a.fx.push(Fx::Quit));
        }
        Err(e) => {
            util::log(&format!("restart: {e}"));
            app::with(|a| {
                let back = update::take_back(&a.update);
                a.update.lock().unwrap().status = Status::Failed(if back { tr("Die neue Version ließ sich nicht starten, die bisherige bleibt", "The new version could not be started, the present one stays") } else { tr("Die neue Version ist da und läuft ab dem nächsten Start von Gimbo Start", "The new version is in place and runs from the next start of Gimbo Start") }.into());
                a.repaint_set();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn when_to_look_for_a_newer_version() {
        let t = 2_000_000_000;
        assert!(due(t, 0, 0, false));
        // answered: once a day
        assert!(!due(t + 80_000, t, t + 1, false) && due(t + 86_401, t, t + 1, false));
        // offline then: an hour later
        assert!(!due(t + 3_500, t, t - 90_000, false) && due(t + 3_700, t, t - 90_000, false));
        assert!(due(t + 901, t, t, true) && !due(t + 800, t, t, true));
        // the clock had been ahead
        assert!(due(t, t + 900_000, t + 900_001, false));
        assert_eq!((last_answer(0, t + 900_000, t), last_answer(0, t - 5, t), last_answer(t, t + 900_000, t)), (0, t - 5, t));
    }
    #[test]
    fn backup_only_of_this_program() {
        let mut c = Config { rows: 9, ..Default::default() };
        c.pin("C:\\a.lnk");
        let b = serde_json::to_vec(&serde_json::json!({ "app": crate::cfg::KEEP, "config": c })).unwrap();
        assert_eq!(read_backup(&b), Some((c, true)));
        let (c, whole) = read_backup(br#"{"app":"Gimbo Start","config":{"layout":"Morgen","rows":9}}"#).unwrap();
        assert!(c.rows == 9 && !whole);
        assert_eq!(read_backup(b"{}"), None);
        assert_eq!(read_backup(br#"{"app":"Gimbo Shot","config":{}}"#), None);
        assert_eq!(read_backup(b"kein json"), None);
        for (v, newer) in [(r#""99.0.0""#, true), (r#""1.0.0""#, false), ("7", false)] {
            let (pics, n) = backup_more(format!(r#"{{"version":{v},"pictures":{{"a.png":{{"kind":"png","data":"TQ=="}}}}}}"#).as_bytes());
            assert!(n == newer && pics.len() == 1, "{v}");
        }
        assert!(backup_more(b"kein json").0.is_empty());
        // a picture looked at late: only where the one from before still is
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Default::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        let seen = |menu, n, p: &str, was: &str| Seen { menu, n, p: p.into(), fine: p != "kaputt", was: was.into() };
        a.pictures_asked = [1, 2];
        a.picture_seen(seen(true, 1, "a", ""));
        assert!(a.cfg.picture.is_empty(), "another one was chosen after it");
        a.picture_seen(seen(true, 2, "b", ""));
        a.picture_seen(seen(false, 1, "k", ""));
        assert!(a.cfg.picture == "b" && a.cfg.button_picture == "k");
        a.picture_seen(seen(true, 2, "c", ""));
        assert_eq!(a.cfg.picture, "b");
        a.picture_seen(seen(true, 2, "kaputt", "b"));
        assert!(a.cfg.picture == "b" && !a.set.note.is_empty());
        // another design meanwhile, without a picture as before
        (a.cfg.picture, a.cfg.button_picture) = Default::default();
        a.keep_look(true);
        a.picture_seen(seen(true, 2, "d", ""));
        a.picture_seen(seen(false, 1, "d", ""));
        assert!(a.cfg.picture.is_empty() && a.cfg.button_picture.is_empty());
        // and all settings anew
        let n = a.pictures_asked[1];
        a.all_new();
        a.picture_seen(seen(true, n, "d", ""));
        assert!(a.cfg.picture.is_empty());
    }
    #[test]
    fn the_state_before_can_be_restored() {
        let d = std::env::temp_dir().join(format!("gimbo-start-kept-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..7 {
            keep_in(&d, &format!("20270101-00000{i}"), &Config { rows: 5 + i, ..Default::default() }).unwrap();
        }
        let mut v: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path()).collect();
        v.sort();
        assert_eq!(v.len(), 5);
        assert_eq!(read_backup(&std::fs::read(&v[4]).unwrap()).unwrap().0.rows, 11);
        // one that is there already: none goes, and it is the newest now
        let rows = |d: &std::path::Path| {
            let mut v: Vec<_> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
            v.sort();
            v.iter().map(|p| read_backup(&std::fs::read(p).unwrap()).unwrap().0.rows).collect::<Vec<_>>()
        };
        assert_eq!(rows(&d), [7, 8, 9, 10, 11]);
        keep_in(&d, "20270102-000000", &Config { rows: 7, ..Default::default() }).unwrap();
        assert_eq!(rows(&d), [8, 9, 10, 11, 7]);
        // the same from an older version, whose file has other names in it
        let old = std::fs::read_to_string(d.join("config.vorher-20270102-000000.json")).unwrap();
        assert!(old.contains("search_hidden"));
        std::fs::write(d.join("config.vorher-20270102-000000.json"), old.replace("\"search_hidden\": false", "\"find_hidden\": true")).unwrap();
        keep_in(&d, "20270103-000000", &Config { rows: 7, ..Default::default() }).unwrap();
        assert_eq!(rows(&d), [8, 9, 10, 11, 7]);
        // what a full disk left behind is no backup
        for i in 0..4 {
            std::fs::write(d.join(format!("config.vorher-20270104-00000{i}.json.gimbo-tmp")), "{").unwrap();
        }
        keep_in(&d, "20270105-000000", &Config { rows: 12, ..Default::default() }).unwrap();
        assert_eq!(rows(&d), [9, 10, 11, 7, 12]);
        for i in 0..4 {
            std::fs::remove_file(d.join(format!("config.vorher-20270104-00000{i}.json.gimbo-tmp"))).unwrap();
        }
        // a clock that was ahead: the new one stays all the same
        keep_in(&d, "20200101-000000", &Config { rows: 20, ..Default::default() }).unwrap();
        assert!(d.join("config.vorher-20200101-000000.json").exists() && std::fs::read_dir(&d).unwrap().count() == 5);
        std::fs::remove_dir_all(&d).unwrap();
        // no folder to write to
        std::fs::write(&d, "").unwrap();
        assert!(keep_in(&d, "x", &Config::default()).is_err());
        std::fs::remove_file(&d).unwrap();
    }
    #[test]
    fn a_name_being_typed_ends_when_places_change() {
        let (mut a, _) = window(720.0, 720.0);
        a.set.edit = Some((Txt::Side(1), Field::with("x")));
        a.end_side_name();
        assert!(a.set.edit.is_none());
        a.set.edit = Some((Txt::Find, Field::with("x")));
        a.end_side_name();
        assert!(a.set.edit.is_some());
    }
    fn window(w: f32, h: f32) -> (App, Surface) {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Config::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        (a.set.w, a.set.hgt, a.set.scale) = (w, h, 1.0);
        (a, Surface::new(w as i32, h as i32).unwrap())
    }
    #[test]
    fn a_shortcut_added_from_the_search_can_be_filled_in() {
        let (mut a, s) = window(720.0, 720.0);
        // (stands in both languages: other tests switch them meanwhile)
        a.set.find = "!yt".into();
        a.draw_set(&s);
        let old = a.cfg.bangs.len();
        for i in a.set.nav..a.set.hot.len() {
            if a.cfg.bangs.len() == old && matches!(a.set.hot[i].1, Hot::Act(_)) {
                a.set_run(i);
            }
        }
        assert!(a.cfg.bangs.len() == old + 1 && a.set.find.is_empty() && a.set.page == 4);
    }
    /// Everything there is to press has a name, on every page and with an entry open.
    #[test]
    fn everything_has_a_name() {
        let (mut a, s) = window(1064.0, 721.0);
        a.cfg.hidden = vec!["C:\\weg.lnk".into()];
        (a.cfg.hover_open, a.cfg.side_tone) = (true, SideTone::Custom);
        a.cfg.side[1].icon = "C:\\bild.png".into();
        for p in 0..pages().len() {
            for open in [None, Some(0), Some(1)] {
                a.set.page = p;
                a.set.open.clear();
                if let Some(i) = open {
                    a.open_entry(i);
                }
                a.draw_set(&s);
                a.set.at = 400.0;
                a.draw_set(&s);
                assert_eq!(a.set.names.len(), a.set.hot.len(), "{p}");
                for (i, n) in a.set.names.iter().enumerate() {
                    assert!(!n.name.trim().is_empty(), "{p} {open:?} {:?}", a.set.hot[i].0);
                }
            }
        }
    }
    #[test]
    fn an_entry_of_the_side_bar_in_the_settings() {
        let (mut a, s) = window(1064.0, 721.0);
        a.set.page = 3;
        a.draw_set(&s);
        // by the mouse: the first one below the second
        let was: Vec<String> = a.cfg.side.iter().map(|s| s.target.clone()).collect();
        a.open_entry(0);
        a.draw_set(&s);
        a.set.open.clear();
        a.draw_set(&s);
        let r = |a: &App, i: usize| a.set.entries.iter().find(|e| e.1 == i).unwrap().0;
        let (f, t) = (r(&a, 0), r(&a, 1));
        a.set_mouse(WM_LBUTTONDOWN, f.x + 60.0, f.y + 12.0);
        a.set_mouse(WM_MOUSEMOVE, f.x + 60.0, f.y + 30.0);
        a.set_mouse(WM_MOUSEMOVE, f.x + 60.0, t.bottom() - 3.0);
        a.set_mouse(WM_LBUTTONUP, f.x + 60.0, t.bottom() - 3.0);
        let now: Vec<String> = a.cfg.side.iter().map(|s| s.target.clone()).collect();
        assert_eq!([&now[0], &now[1], &now[2]], [&was[1], &was[0], &was[2]]);
        assert!(a.set.carry.is_none());
        assert_eq!(site("example.org/a").as_deref(), Some("https://example.org/a"));
        for (t, ok) in [("http://localhost:80", true), ("https://a.b", true), ("", false), ("wort", false), ("https://", false), ("http://nas:5000", true), ("http://[::1]:80/", true), ("https://?a", false), ("a b.de", false), ("file:///c:/x", false), ("javascript:alert(1)", false), (".de", false)] {
            assert_eq!(site(t).is_some(), ok, "{t}");
        }
    }
    #[test]
    fn styles_and_adding_in_the_settings() {
        let (mut a, s) = window(1064.0, 721.0);
        a.set.page = 3;
        // a ready style shows itself in every entry
        a.cfg.mono_icons = false;
        a.do_act(rail_act(RAILS[4]));
        assert!(a.cfg.mono_icons && rail_on(&a.cfg, RAILS[4]) && !rail_on(&a.cfg, RAILS[3]));
        // where something can be added is in sight
        a.set.hgt = 500.0;
        a.set.seek = Some(-1);
        a.draw_set(&s);
        a.draw_set(&s);
        a.set.hgt = 721.0;
        let add = a.set.hot.iter().find(|h| matches!(h.1, Hot::Act(Act::Do(Do::AddFile)))).unwrap().0;
        // (its row stands at 110, the button in the middle of it)
        assert!(add.y >= 110.0 && add.y < 180.0, "{add:?}");
        // found by the search of the settings: on its own page, and the second click of a double one is none
        a.set.find = "leiste".into();
        a.set.page = 0;
        a.set.sign = "musik".into();
        assert!(!a.moved_away());
        a.open_entry(1);
        assert!(a.set.find.is_empty() && a.set.sign.is_empty() && a.set.page == 3 && a.set.open == a.cfg.side[1].target);
        assert!(a.moved_away());
        a.set.opened = None;
        assert!(!a.moved_away());
        // a long address in one piece
        a.begin_edit(Txt::Site, "");
        let long = format!("https://a.b/{}", "x".repeat(900));
        a.set.edit.as_mut().unwrap().1.insert(&long);
        a.typed_in();
        assert_eq!(a.set.site, long);
        // only programs have the choice how they start, and it counts
        a.cfg.side[0] = crate::cfg::side("C:\\a.exe");
        let way = |a: &App| a.rows_of(3).into_iter().flat_map(|g| g.1).find_map(|r| match r.ctl { Ctl::Seg(v) if r.label == tr("Starten", "Start") => Some(v), _ => None });
        a.open_entry(0);
        let v = way(&a).unwrap();
        assert!(v[0].1 && !v[1].1);
        a.do_act(v[1].2.clone());
        assert!(a.cfg.side[0].admin && way(&a).unwrap()[1].1);
        a.cfg.side[0] = crate::cfg::side("known:downloads");
        assert!(way(&a).is_none());
        a.open_entry(0);
        assert!(way(&a).is_none());
        // Windows has no coloured picture of its settings
        let i = a.cfg.side.iter().position(|s| s.target == "known:settings").unwrap();
        for (i, there) in [(i, false), (0, true)] {
            a.open_entry(i);
            let own = a.rows_of(3).into_iter().flat_map(|g| g.1).any(|r| matches!(&r.ctl, Ctl::Buttons(v) if v.iter().any(|b| b.0 == "Original")));
            assert_eq!(own, there, "{:?}", a.cfg.side[i].target);
        }
    }
    #[test]
    fn a_design_just_kept_can_be_named() {
        for h in [480.0, 721.0] {
            let (mut a, s) = window(720.0, h);
            a.set.find = tr("merken", "keep the").into();
            a.draw_set(&s);
            let i = a.set.hot.iter().position(|h| matches!(h.1, Hot::Act(Act::DesignKeep))).unwrap();
            a.set.focus = Some(i);
            // the key that did it writes nothing
            a.set_key(VK_SPACE);
            a.set_char(32);
            a.draw_set(&s);
            a.draw_set(&s);
            let d = a.cfg.designs[0].clone();
            assert_eq!(a.set.edit.as_ref().unwrap().1.text(), d.name);
            assert!(a.set.find.is_empty() && a.set.page == 1);
            let i = a.set.hot.iter().position(|x| matches!(x.1, Hot::Text(Txt::Design(_), _))).unwrap();
            let r = a.set.hot[i].0;
            assert!(a.set.focus == Some(i) && r.y >= 0.0 && r.bottom() <= h, "{h}: {r:?} {:?}", a.set.focus);
            // typed over, a space among it, and no longer than it is kept
            for c in "Ein Name".encode_utf16().chain(std::iter::repeat_n(120, 60)) {
                a.set_char(c);
            }
            let t = a.set.edit.as_ref().unwrap().1.text();
            assert!(t.starts_with("Ein Name") && t.chars().count() == crate::designs::LONGEST && a.cfg.designs[0].name == t, "{t}");
        }
    }
    #[test]
    fn groups_and_designs_are_found() {
        let (mut a, _) = window(1064.0, 721.0);
        a.cfg.keep_design("Abendrot", crate::designs::Look::of(&a.cfg));
        let has = |a: &App, q: &str, t: &str| a.rows_found(q).iter().any(|g| g.0.ends_with(t));
        let test = tr("Selbsttest", "Self-test");
        assert!(has(&a, test, test), "{:?}", a.rows_of(7).iter().map(|g| &g.0).collect::<Vec<_>>());
        let own = tr("Eigene Designs", "Own designs");
        let v = a.rows_found(own);
        assert!(v.iter().any(|g| g.0.ends_with(own) && g.1.iter().any(|r| matches!(r.ctl, Ctl::Mine))));
        assert!(has(&a, "abendrot", own));
        assert!(a.rows_found("gibtesnicht").is_empty());
    }
    #[test]
    fn a_file_chosen_late_goes_where_it_was_asked_for() {
        let (mut a, _) = window(1064.0, 721.0);
        for (id, name) in [(5, "Arbeit"), (6, "Spiele")] {
            a.cfg.pages.push(crate::cfg::Page { id, name: name.into(), side: Some(Vec::new()), ..Default::default() });
        }
        a.set.bar = 6;
        a.menu.shown = true;
        a.at_bar(5, Act::SideAdd("C:\\a.exe".into()));
        assert!(a.cfg.bar(5).len() == 1 && a.cfg.bar(6).is_empty() && a.set.bar == 6 && a.menu.shown);
        // its number may go to another page: the settings do not go along
        let kept = a.cfg.pages.clone();
        a.cfg.pages.retain(|p| p.id != 6);
        a.changed();
        assert_eq!(a.set.bar, 0);
        a.cfg.pages = kept;
        // one layout has no pages
        a.set.bar = 6;
        a.cfg.layout = Layout::Compact;
        a.changed();
        assert_eq!(a.set.bar, 0);
        (a.cfg.layout, a.set.bar) = (Layout::Slim, 6);
        // other settings altogether: nothing of before leads into them
        a.undo.push(a.kept.clone());
        a.usage.old_look = Some(Default::default());
        a.all_new();
        assert!(a.undo.is_empty() && a.usage.old_look.is_none() && a.set.bar == 0);
        a.set.bar = 6;
        // gone meanwhile: not in the shared one either
        let n = a.cfg.side.len();
        a.cfg.pages.retain(|p| p.id != 5);
        a.at_bar(5, Act::SideAdd("C:\\b.exe".into()));
        assert!(a.cfg.side.len() == n && a.cfg.bar(6).is_empty());
        a.at_bar(0, Act::SideAdd("C:\\b.exe".into()));
        assert_eq!(a.cfg.side.len(), n + 1);
    }
    #[test]
    fn the_check_follows_what_is_switched() {
        let (mut a, _) = window(1064.0, 721.0);
        a.examine(0);
        *a.got_checks.lock().unwrap() = Some((a.asked_check.load(std::sync::atomic::Ordering::Relaxed), Vec::new()));
        a.checks_came();
        a.set.h = HWND(8 as *mut _);
        let asked = |a: &App| a.asked_check.load(std::sync::atomic::Ordering::Relaxed);
        let n = asked(&a);
        a.apply();
        assert_eq!(asked(&a), n, "nothing it is about");
        a.cfg.win_key = !a.cfg.win_key;
        a.apply();
        assert_eq!(asked(&a), n + 1);
        // an answer from before does not count
        *a.got_checks.lock().unwrap() = Some((n, crate::health::every()));
        a.checks_came();
        assert_eq!(a.set.checks, Some(Vec::new()));
        a.set.h = HWND::default();
    }
    #[test]
    fn a_low_window_keeps_its_places_apart() {
        for h in [430.0, 461.0, 720.0] {
            let (mut a, s) = window(720.0, h);
            a.draw_set(&s);
            let v = &a.set.hot[..a.set.nav];
            for (i, x) in v.iter().enumerate() {
                for y in &v[i + 1..] {
                    assert!(x.0.bottom() <= y.0.y + 0.1 || y.0.bottom() <= x.0.y + 0.1, "{h}: {:?} {:?}", x.0, y.0);
                }
            }
        }
    }
    #[test]
    fn the_focus_never_jumps_to_something_else() {
        let (mut a, s) = window(720.0, 720.0);
        a.set.page = 8;
        a.draw_set(&s);
        let i = a.set.hot.iter().position(|h| matches!(h.1, Hot::Act(Act::Do(Do::Check)))).unwrap();
        a.set.focus = Some(i);
        a.draw_set(&s);
        a.update.lock().unwrap().status = Status::Checking;
        a.draw_set(&s);
        let was = a.cfg.updates;
        a.set_key(VK_RETURN);
        assert!(a.set.focus.is_none() && a.cfg.updates == was);
    }
}
