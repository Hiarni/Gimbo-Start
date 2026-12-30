//! Settings (config.json) and usage counters (state.json).

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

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

choice!(Layout { Slim, Columns, Grid, Tiles, Compact } Slim);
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
choice!(Engine { DuckDuckGo, Google, Bing, Startpage, Ecosia } DuckDuckGo);

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Pin {
    /// a path, or the app id of a packaged app ("Family!App")
    pub target: String,
    /// own name; empty = the app's
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Group {
    pub name: String,
    pub items: Vec<Pin>,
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
    pub corner: Corner,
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

    pub pins: Vec<Group>,
    pub side: Vec<Side>,

    pub find_files: bool,
    pub find_settings: bool,
    pub find_web: bool,
    pub engine: Engine,
    pub folders: Vec<String>,

    pub button: bool,
    pub button_style: Style,
    pub button_picture: String,
    pub button_size: Size,
    pub button_tone: Tone,
    pub button_color: u32,
    pub button_all: bool,

    pub win_key: bool,
    pub ctrl_esc: bool,
    pub shift_native: bool,
    pub quiet_fullscreen: bool,
    pub middle: Middle,
    pub power: PowerDo,

    pub lang: Lang,
    pub updates: Updates,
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
            corner: Corner::Round,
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
            pins: Vec::new(),
            side: ["known:documents", "known:downloads", "known:pictures", "-", "known:explorer", "known:terminal", "known:control", "known:settings"].map(side).to_vec(),
            find_files: true,
            find_settings: true,
            find_web: true,
            engine: Engine::DuckDuckGo,
            folders: ["desktop", "documents", "downloads", "pictures", "music", "videos"].map(|k| format!("known:{k}")).to_vec(),
            button: true,
            button_style: Style::Arrows,
            button_picture: String::new(),
            button_size: Size::Medium,
            button_tone: Tone::Auto,
            button_color: 0xF3A552,
            button_all: true,
            win_key: true,
            ctrl_esc: true,
            shift_native: true,
            quiet_fullscreen: false,
            middle: Middle::Settings,
            power: PowerDo::Menu,
            lang: Lang::Auto,
            updates: Updates::Notify,
            first_done: false,
        }
    }
}

impl Config {
    /// Values out of a hand-edited or damaged file back into what the menu can draw.
    pub fn tidy(&mut self) {
        self.opacity = self.opacity.clamp(10, 100);
        self.picture_strength = self.picture_strength.clamp(5, 100);
        self.scale = self.scale.clamp(80, 200);
        self.icon = self.icon.clamp(16, 48);
        self.rows = self.rows.clamp(6, 24);
        self.columns = self.columns.clamp(3, 10);
        self.gap = self.gap.min(60);
        for g in &mut self.pins {
            g.items.retain(|p| !p.target.is_empty());
        }
        self.side.retain(|p| !p.target.is_empty());
        self.side.truncate(40);
    }

    pub fn is_pinned(&self, target: &str) -> bool {
        self.pins.iter().any(|g| g.items.iter().any(|p| p.target.eq_ignore_ascii_case(target)))
    }
    pub fn pin(&mut self, target: &str) {
        if self.is_pinned(target) {
            return;
        }
        if self.pins.is_empty() {
            self.pins.push(Group::default());
        }
        self.pins[0].items.push(Pin { target: target.into(), name: String::new() });
    }
    pub fn unpin(&mut self, target: &str) {
        for g in &mut self.pins {
            g.items.retain(|p| !p.target.eq_ignore_ascii_case(target));
        }
        self.drop_empty();
    }
    fn drop_empty(&mut self) {
        self.pins.retain(|g| !g.items.is_empty());
    }
    /// Takes the pin at (group, index) out and puts it before (group, index) of the list as it was.
    pub fn move_pin(&mut self, from: (usize, usize), mut to: (usize, usize)) -> bool {
        if self.pins.get(from.0).is_none_or(|g| from.1 >= g.items.len()) || to.0 >= self.pins.len() {
            return false;
        }
        if from == to || (from.0 == to.0 && from.1 + 1 == to.1) {
            return false;
        }
        let p = self.pins[from.0].items.remove(from.1);
        if from.0 == to.0 && from.1 < to.1 {
            to.1 -= 1;
        }
        let g = &mut self.pins[to.0].items;
        let at = to.1.min(g.len());
        g.insert(at, p);
        self.drop_empty();
        true
    }
    /// Moves a pin into a group of its own at the end.
    pub fn pin_to_new_group(&mut self, at: (usize, usize), name: &str) {
        if self.pins.get(at.0).is_some_and(|g| at.1 < g.items.len()) {
            let p = self.pins[at.0].items.remove(at.1);
            self.pins.push(Group { name: name.into(), items: vec![p] });
            self.drop_empty();
        }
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

fn parse(b: &[u8]) -> Option<Config> {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let mut c: Config = serde_json::from_slice(b).ok()?;
    c.tidy();
    Some(c)
}

pub fn load() -> Loaded {
    load_from(&path())
}

pub fn load_from(p: &std::path::Path) -> Loaded {
    let bak = p.with_extension("bak.json");
    let mut err = None;
    for i in 0..5 {
        match std::fs::read(p) {
            Ok(b) => {
                if let Some(cfg) = parse(&b) {
                    return Loaded { cfg, locked: false, fresh: false };
                }
                // damaged: kept beside, the last good one takes its place
                util::log("config.json damaged, using the last good copy");
                let _ = std::fs::copy(p, p.with_extension("bad.json"));
                if let Some(cfg) = std::fs::read(&bak).ok().and_then(|b| parse(&b)) {
                    return Loaded { cfg, locked: false, fresh: false };
                }
                return Loaded { cfg: Config::default(), locked: false, fresh: true };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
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
    pub update_checked: u64,
    pub update_skip: String,
    /// could not be read: not to be overwritten
    #[serde(skip)]
    pub locked: bool,
}

const NEW_FOR: u64 = 3 * 86_400;

impl Usage {
    pub fn load() -> Usage {
        Usage::load_from(&util::home_dir().join("state.json"))
    }
    fn load_from(p: &std::path::Path) -> Usage {
        for i in 0..4 {
            match std::fs::read(p) {
                Ok(b) => return serde_json::from_slice(&b).unwrap_or_default(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Usage::default(),
                Err(e) if i == 3 => util::log(&format!("state.json cannot be read: {e}")),
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(60 << i)),
            }
        }
        Usage { locked: true, ..Default::default() }
    }
    pub fn save(&self) {
        if self.locked {
            return;
        }
        if let Ok(b) = serde_json::to_vec(self) {
            if let Err(e) = util::write_safe(&util::home_dir().join("state.json"), &b) {
                util::log(&format!("state.json not saved: {e}"));
            }
        }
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
            let weeks = now.saturating_sub(*t) as f32 / 604_800.0;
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
        self.seen.get(&t).is_some_and(|s| *s > 0 && now.saturating_sub(*s) < NEW_FOR) && !self.used.contains_key(&t)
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
    fn with(names: &[&[&str]]) -> Config {
        Config { pins: names.iter().map(|g| Group { name: String::new(), items: g.iter().map(|t| Pin { target: t.to_string(), name: String::new() }).collect() }).collect(), ..Default::default() }
    }
    fn flat(c: &Config) -> String {
        c.pins.iter().map(|g| g.items.iter().map(|p| p.target.as_str()).collect::<String>()).collect::<Vec<_>>().join("|")
    }

    #[test]
    fn moving_pins() {
        for (from, to, want) in [((0, 0), (0, 3), "bca|xy"), ((0, 2), (0, 0), "cab|xy"), ((0, 1), (1, 0), "ac|bxy"), ((1, 1), (0, 1), "aybc|x"), ((0, 0), (0, 1), "abc|xy")] {
            let mut c = with(&[&["a", "b", "c"], &["x", "y"]]);
            c.move_pin(from, to);
            assert_eq!(flat(&c), want, "{from:?} {to:?}");
        }
        let mut c = with(&[&["a"], &["x"]]);
        assert!(!c.move_pin((5, 0), (0, 0)));
        c.move_pin((0, 0), (1, 1));
        assert_eq!(flat(&c), "xa");
    }
    #[test]
    fn round_trip_and_unknown_fields() {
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
}
