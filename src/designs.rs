//! Own designs: how everything looks, kept under a name and passed on as a file. And two designs
//! that take turns, by the hour or with Windows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::app::{Act, App, Fx};
use crate::cfg::*;
use crate::popup::Item;
use crate::symbol::Style;
use crate::util::{self, tr};

macro_rules! look {
    ($($f:ident: $t:ty),+ $(,)?) => {
        /// All that makes up a look. What belongs to the screen (place, size) is not part of it.
        #[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
        #[serde(default)]
        pub struct Look { $(pub $f: $t),+ }
        impl Look {
            pub fn of(c: &Config) -> Look { Look { $($f: c.$f.clone()),+ } }
            pub fn put(&self, c: &mut Config) { $(c.$f = self.$f.clone();)+ }
        }
    };
}
look! {
    mode: Mode, glass: Glass, opacity: u32, color: Option<u32>, color2: Option<u32>, ink: Option<u32>, accent: Option<u32>,
    corner: Corner, wallpaper: bool, effect: Effect, picture: String, picture_strength: u32,
    layout: Layout, icon: u32, rows: u32, columns: u32, row_gap: u32, width: u32,
    mono_icons: bool, side_form: Form, side_tone: SideTone, side_color: u32, side_size: u32, side_gap: u32, side_names: bool,
    button_style: Style, button_picture: String, button_size: Size, button_tone: Tone, button_color: u32,
}
impl Default for Look {
    fn default() -> Self {
        Look::of(&Config::default())
    }
}
impl Look {
    /// The settings with this look and everything else as at the beginning.
    pub fn config(&self) -> Config {
        let mut c = Config::default();
        self.put(&mut c);
        c
    }
    /// Values out of a strange file back into what can be drawn.
    fn tidy(&mut self) {
        let mut c = self.config();
        c.tidy();
        for v in [&mut c.color, &mut c.color2, &mut c.ink, &mut c.accent] {
            *v = v.map(|x| x & 0xFF_FFFF);
        }
        (c.side_color, c.button_color) = (c.side_color & 0xFF_FFFF, c.button_color & 0xFF_FFFF);
        *self = Look::of(&c);
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Design {
    pub id: u32,
    pub name: String,
    pub look: Look,
}
pub const MAX: usize = 24;
/// Numbers from here on are own designs, those below the ready ones.
pub const OWN: u32 = 1000;
pub const LONGEST: usize = 40;

fn neat(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(LONGEST).collect();
    s.trim().into()
}

impl Config {
    /// (part of `tidy`)
    pub fn tidy_designs(&mut self) {
        let mut ids = Vec::new();
        self.designs.retain(|d| d.id >= OWN && !ids.contains(&d.id) && ids.len() < MAX && { ids.push(d.id); true });
        for d in &mut self.designs {
            d.look.tidy();
            d.name = neat(&d.name);
            if d.name.is_empty() {
                d.name = "Design".into();
            }
        }
        self.day_from = self.day_from.clamp(DAY.0, DAY.1);
        self.night_from = self.night_from.clamp(NIGHT.0, NIGHT.1);
        // one of the two is gone: nothing takes turns any more
        let d = Config::default();
        for (n, usual) in [(&mut self.day, d.day), (&mut self.night, d.night)] {
            if if *n < OWN { *n as usize >= crate::looks::designs().len() } else { !ids.contains(n) } {
                *n = usual;
                self.day_night = DayNight::Off;
            }
        }
    }
    pub fn design(&self, id: u32) -> Option<&Design> {
        self.designs.iter().find(|d| d.id == id)
    }
    /// Keeps a look under a new name; None when there is no room.
    pub fn keep_design(&mut self, name: &str, look: Look) -> Option<u32> {
        if self.designs.len() >= MAX {
            return None;
        }
        let id = self.designs.iter().map(|d| d.id).max().unwrap_or(OWN - 1).max(OWN - 1).checked_add(1)?;
        let name = Some(neat(name)).filter(|n| !n.is_empty()).unwrap_or_else(|| tr("Mein Design", "My design").into());
        let free = |n: &str| !self.designs.iter().any(|d| d.name.eq_ignore_ascii_case(n));
        // (the number has to fit in as well)
        let more = |i: u32| {
            let n = format!(" {i}");
            name.chars().take(LONGEST - n.len()).collect::<String>().trim_end().to_string() + &n
        };
        let name = if free(&name) { name } else { (2..).map(more).find(|n| free(n))? };
        self.designs.push(Design { id, name, look });
        Some(id)
    }
    pub fn wears(&self, l: &Look) -> bool {
        Look::of(self) == *l
    }
}

// ---------------------------------------------------------------- day and night

/// The first and the last hour there is to choose, in minutes of the day.
pub const DAY: (u32, u32) = (4 * 60, 12 * 60);
pub const NIGHT: (u32, u32) = (15 * 60, 23 * 60 + 30);

pub fn is_day(c: &Config, minute: u32, windows_light: bool) -> bool {
    match c.day_night {
        DayNight::Windows => windows_light,
        _ => (c.day_from..c.night_from).contains(&minute),
    }
}
pub fn design_name(c: &Config, n: u32) -> String {
    match c.design(n) {
        Some(d) => d.name.clone(),
        None => crate::looks::designs().get(n as usize).map_or("", |d| d.0).into(),
    }
}

impl App {
    /// Puts on an own design, all of it.
    pub fn wear(&mut self, id: u32) {
        let Some(l) = self.cfg.design(id).map(|d| d.look.clone()) else { return };
        self.set.mine = id;
        if self.cfg.wears(&l) {
            return;
        }
        self.keep_look(true);
        l.put(&mut self.cfg);
        self.changed();
    }
    /// The look of now can be brought back. Clicking through designs keeps the one before the first.
    pub fn keep_look(&mut self, whole: bool) {
        if whole {
            self.pictures_late();
        }
        let (colours, all) = self.known_look();
        let old = self.usage.old_look.take();
        self.usage.old_look = Some(match old {
            // up to now only colours changed: the rest is as it is now
            Some(o) if colours && whole && !o.1 => (self.with_colours_of(&o.0), true),
            Some(o) if all || colours && (!o.1 || self.with_colours_of(&o.0) == o.0) => o,
            _ => (Look::of(&self.cfg), whole),
        });
        self.fx.push(Fx::SaveUsage);
    }
    fn with_colours_of(&self, l: &Look) -> Look {
        let mut c = self.cfg.clone();
        c.look_like(&l.config());
        Look::of(&c)
    }
    /// Are the colours of now those of some design, and is all of the look?
    fn known_look(&self) -> (bool, bool) {
        let own = self.cfg.designs.iter().any(|d| self.cfg.wears(&d.look));
        let ready = own || (0..crate::looks::designs().len()).filter_map(crate::looks::design).any(|d| self.cfg.wears(&self.with_colours_of(&Look::of(&d))));
        (ready, own || ready && self.cfg.designs.iter().any(|d| self.with_colours_of(&d.look) == d.look))
    }
    /// Changes between day and night. What is changed by hand stays until the next change.
    pub fn day_tick(&mut self, minute: u32, windows_light: bool) {
        if self.locked && !self.demo {
            return;
        }
        let c = &self.cfg;
        if c.day_night == DayNight::Off {
            if !self.usage.phase.is_empty() {
                self.usage.phase.clear();
                self.fx.push(Fx::SaveUsage);
            }
            return;
        }
        let day = is_day(c, minute, windows_light);
        let n = if day { c.day } else { c.night };
        // a ready one has colours only: then both bring nothing else, or the rest of the own one
        // would stay after its time
        let whole = c.day >= OWN && c.night >= OWN;
        // not before somebody's eyes: the open menu keeps its look
        let key = format!("{}{n}{}", if day { "day " } else { "night " }, if whole { " all" } else { "" });
        if key == self.usage.phase || self.menu.shown {
            return;
        }
        // just switched on: what was made by hand until now is nowhere else
        let begins = self.usage.phase.is_empty();
        self.usage.phase = key;
        self.fx.push(Fx::SaveUsage);
        // a question that waits for the second click meant the look of before
        self.set.drop = None;
        let c = &self.cfg;
        let Some(new) = c.design(n).map(|d| d.look.config()).or_else(|| crate::looks::design(n as usize)) else { return };
        let mut next = self.cfg.clone();
        if whole {
            Look::of(&new).put(&mut next);
        } else {
            next.look_like(&new);
        }
        if next != self.cfg {
            // (one made by hand since then is nowhere else either)
            let (colours, all) = self.known_look();
            if begins || !(if whole { all } else { colours }) {
                self.keep_look(whole);
            }
            self.cfg = next;
            self.changed();
        }
    }
    pub fn day_now(&mut self) {
        let light = self.cfg.day_night == DayNight::Windows && util::light_apps();
        self.day_tick(crate::search::minute_of_day(), light);
    }

    /// The own designs to choose from in the menu.
    pub fn design_items(&self) -> Vec<Item> {
        let mut v: Vec<Item> = self.cfg.designs.iter().map(|d| Item::new('\u{E790}', &d.name, Act::Wear(d.id)).check(self.cfg.wears(&d.look))).collect();
        v.push(Item::new('\u{E70F}', tr("Verwalten …", "Manage …"), Act::Settings(1)).line());
        v
    }
    /// The one shown in the settings: chosen last, else the one put on.
    pub fn design_open(&self) -> Option<&Design> {
        self.cfg.design(self.set.mine).or_else(|| self.cfg.designs.iter().find(|d| self.cfg.wears(&d.look)))
    }
    pub fn design_keep(&mut self) {
        if let Some(id) = self.cfg.keep_design("", Look::of(&self.cfg)) {
            self.changed();
            self.name_design(id);
        }
    }
    /// Asks first as well: what it was is gone then.
    pub fn design_over(&mut self, id: u32) {
        if !self.design_sure(id, true) {
            return;
        }
        let now = Look::of(&self.cfg);
        if let Some(d) = self.cfg.designs.iter_mut().find(|d| d.id == id) {
            d.look = now;
            self.changed();
        }
    }
    /// The second click is the yes; `over`: to be written over, not removed.
    fn design_sure(&mut self, id: u32, over: bool) -> bool {
        let least = std::time::Duration::from_millis(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() } as u64);
        match self.set.drop {
            Some((d, t, o)) if d == id && o == over => {
                // (the second half of a double click is no answer)
                let yes = t.elapsed() > least;
                if yes {
                    self.set.drop = None;
                }
                yes
            }
            _ => {
                self.set.drop = Some((id, std::time::Instant::now(), over));
                false
            }
        }
    }
    /// Asks first: it is nowhere else.
    pub fn design_drop(&mut self, id: u32) {
        if !self.design_sure(id, false) {
            return;
        }
        let was = self.cfg.day_night;
        self.cfg.designs.retain(|d| d.id != id);
        self.cfg.tidy();
        self.changed();
        if was != self.cfg.day_night {
            self.set_note(tr("Der Wechsel zwischen Tag und Nacht ist aus: Dieses Design gehörte dazu.", "Changing between day and night is off: this design was part of it."));
        }
    }

    /// Own pictures of the designs in small, read once on a worker while the settings are open.
    pub fn want_thumbs(&mut self) {
        let mut v: Vec<String> = Vec::new();
        for p in self.cfg.designs.iter().filter(|d| !d.look.wallpaper && !d.look.picture.is_empty()).map(|d| &d.look.picture) {
            if !self.set.thumbs.contains_key(p) && !v.contains(p) {
                v.push(p.clone());
            }
        }
        if v.is_empty() {
            return;
        }
        for p in &v {
            let i = if self.demo { crate::gfx::load_picture(p, 200).map(Arc::new) } else { None };
            self.set.thumbs.insert(p.clone(), i);
        }
        if self.demo {
            return;
        }
        let (slot, h) = (self.got_thumbs.clone(), self.main.0 as isize);
        util::spawn_com("pictures", move || {
            for p in v {
                let i = crate::gfx::load_picture(&p, 200);
                slot.lock().unwrap().push((p, i));
                crate::app::post(h, crate::app::WM_ICONS, 0);
            }
        });
    }
    pub fn thumbs_came(&mut self) {
        let v = std::mem::take(&mut *self.got_thumbs.lock().unwrap());
        if !v.is_empty() {
            self.set.thumbs.extend(v.into_iter().map(|(p, i)| (p, i.map(Arc::new))));
            self.repaint_set();
        }
    }
}

// ---------------------------------------------------------------- as a file

/// The folder for pictures that came with a design.
pub fn pictures() -> PathBuf {
    util::home_dir().join("Bilder")
}
/// Every place of a picture in the settings.
fn places(c: &mut Config) -> Vec<&mut String> {
    let mut v = vec![&mut c.picture, &mut c.button_picture];
    for d in &mut c.designs {
        v.extend([&mut d.look.picture, &mut d.look.button_picture]);
    }
    v
}
/// The pictures that lie only beside the settings, for a backup: by the names of their files.
/// And the names of those that could not go along.
pub fn pack_all(c: &Config, dir: &Path) -> (BTreeMap<String, Pic>, Vec<String>) {
    pack_most(c, dir, BIGGEST as usize * 6)
}
fn pack_most(c: &Config, dir: &Path, mut left: usize) -> (BTreeMap<String, Pic>, Vec<String>) {
    let (mut out, mut lost) = (BTreeMap::new(), Vec::new());
    for p in places(&mut c.clone()) {
        let f = Path::new(p.as_str());
        let Some(n) = f.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| f.parent() == Some(dir) && !out.contains_key(n) && !lost.contains(n)) else { continue };
        match pack(p).inspect_err(|e| util::log(&format!("not in the backup: {e}"))) {
            Ok(Some(x)) if x.data.len() <= left => {
                left -= x.data.len();
                out.insert(n, x);
            }
            Ok(None) => {}
            _ => lost.push(n),
        }
    }
    (out, lost)
}
/// Lays them down again and leads the settings there. Names what is missing on this PC.
pub fn unpack_all(c: &mut Config, v: BTreeMap<String, Pic>, dir: &Path) -> Vec<String> {
    let new: BTreeMap<String, String> = v.into_iter().filter_map(|(n, p)| Some((n, unpack(Some(p), dir)?))).collect();
    let mut missing = Vec::new();
    for p in places(c) {
        let n = Path::new(p.as_str()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(to) = new.get(&n) {
            *p = to.clone();
        } else if !p.is_empty() && !util::is_remote(p) && !Path::new(&util::expand(p)).exists() && !missing.contains(&n) {
            missing.push(n);
        }
    }
    missing
}
/// Removes the pictures of designs that are gone. Only files of ours, and only when every file with
/// settings could be asked.
pub fn sweep(home: &Path, dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let ours = |p: &Path| p.file_stem().is_some_and(|s| s.len() == 20 && s.to_string_lossy().bytes().all(|b| b.is_ascii_hexdigit())) && p.extension().is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)));
    let day = std::time::Duration::from_secs(86_400);
    let v: Vec<PathBuf> = rd.flatten().filter(|e| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > day))).map(|e| e.path()).filter(|p| ours(p)).collect();
    if v.is_empty() {
        return;
    }
    let mut all = String::new();
    let Ok(rd) = std::fs::read_dir(home) else { return };
    for e in rd {
        let Ok(e) = e else { return };
        if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
            let Ok(s) = std::fs::read(e.path()) else { return };
            all += &String::from_utf8_lossy(&s).to_lowercase();
        }
    }
    for p in v.iter().filter(|p| !all.contains(&p.file_name().unwrap_or_default().to_string_lossy().to_lowercase())) {
        let _ = std::fs::remove_file(p);
    }
}

const KIND: &str = "Gimbo Start Design";
const BIGGEST: u64 = 12 << 20;
const KINDS: [&str; 7] = ["png", "jpg", "jpeg", "bmp", "gif", "ico", "webp"];

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct File {
    app: String,
    version: String,
    name: String,
    look: serde_json::Value,
    picture: Option<Pic>,
    button_picture: Option<Pic>,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Pic {
    kind: String,
    data: String,
}

fn pack(path: &str) -> Result<Option<Pic>, String> {
    if path.is_empty() {
        return Ok(None);
    }
    let p = util::expand(path);
    let p = Path::new(&p);
    let kind = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let bad = |e: String| format!("{} ({e})", p.file_name().unwrap_or_default().to_string_lossy());
    if !KINDS.contains(&kind.as_str()) {
        return Err(bad(tr("diese Art Bild geht nicht mit", "this kind of picture cannot be passed on").into()));
    }
    if std::fs::metadata(p).map_err(|e| bad(e.to_string()))?.len() > BIGGEST {
        return Err(bad(tr("größer als 12 MB", "larger than 12 MB").into()));
    }
    Ok(Some(Pic { kind, data: util::to_b64(&std::fs::read(p).map_err(|e| bad(e.to_string()))?) }))
}
/// A design with its pictures. Where they lie on this PC is nobody's business.
pub fn write(d: &Design, to: &Path) -> Result<(), String> {
    let mut look = d.look.clone();
    let wanted = look.button_style == Style::Image;
    let (a, b) = (std::mem::take(&mut look.picture), std::mem::take(&mut look.button_picture));
    let f = File {
        app: KIND.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        name: d.name.clone(),
        look: serde_json::to_value(&look).map_err(|e| e.to_string())?,
        picture: if look.wallpaper { None } else { pack(&a)? },
        button_picture: if wanted { pack(&b)? } else { None },
    };
    util::write_safe(to, &serde_json::to_vec_pretty(&f).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
/// Lays a picture of a design down beside the settings. Empty: it is none.
fn unpack(p: Option<Pic>, dir: &Path) -> Option<String> {
    let p = p?;
    let kind = KINDS.iter().find(|k| **k == p.kind)?;
    let b = util::from_b64(&p.data).filter(|b| !b.is_empty() && b.len() as u64 <= BIGGEST)?;
    let name: String = crate::update::sha256(&b)?.iter().take(10).map(|x| format!("{x:02x}")).collect();
    let to = dir.join(format!("{name}.{kind}"));
    let new = !to.exists();
    if new {
        util::write_safe(&to, &b).ok()?;
    } else if let Ok(f) = std::fs::File::options().write(true).open(&to) {
        // as good as new: nobody clears it away before the settings that lead to it are written
        let _ = f.set_modified(std::time::SystemTime::now());
    }
    let s = to.to_string_lossy().into_owned();
    if crate::gfx::load_picture(&s, 64).is_none() {
        if new {
            let _ = std::fs::remove_file(&to);
        }
        return None;
    }
    Some(s)
}
/// Name and look out of a file, and whether all of it was understood.
pub fn read(from: &Path, dir: &Path) -> Result<(String, Look, bool), String> {
    let none = || tr("Das ist kein Design von Gimbo Start", "This is not a design of Gimbo Start").to_string();
    if std::fs::metadata(from).map_err(|e| e.to_string())?.len() > BIGGEST * 3 {
        return Err(none());
    }
    let b = std::fs::read(from).map_err(|e| e.to_string())?;
    let f: File = serde_json::from_slice(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)).map_err(|_| none())?;
    if f.app != KIND {
        return Err(none());
    }
    // only what there is: mending takes its time with every name it does not know
    let (mut raw, known) = (f.look, serde_json::to_value(Look::default()).unwrap_or_default());
    if let Some(o) = raw.as_object_mut() {
        o.retain(|k, _| known.get(k).is_some());
    }
    let (mut look, mut whole): (Look, bool) = crate::cfg::read(raw).ok_or_else(none)?;
    look.tidy();
    // paths of somebody else's PC lead nowhere, or to where they should not
    look.picture.clear();
    look.button_picture.clear();
    let had = (f.picture.is_some(), f.button_picture.is_some());
    look.picture = unpack(f.picture, dir).unwrap_or_default();
    look.button_picture = unpack(f.button_picture, dir).unwrap_or_default();
    whole &= had == (!look.picture.is_empty(), !look.button_picture.is_empty());
    if look.button_style == Style::Image && look.button_picture.is_empty() {
        look.button_style = Config::default().button_style;
    }
    Ok((neat(&f.name), look, whole))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::Loaded;
    use windows::Win32::Foundation::HWND;

    fn app() -> App {
        let mut a = App::new(HWND::default(), Loaded { cfg: Config::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a
    }
    #[test]
    fn pictures_survive_as_text() {
        for n in 0..70usize {
            let b: Vec<u8> = (0..n).map(|i| (i * 37 + n) as u8).collect();
            assert_eq!(util::from_b64(&util::to_b64(&b)), Some(b));
        }
        assert_eq!(util::to_b64(b"Ma"), "TWE=");
    }
    #[test]
    fn kept_put_on_and_taken_back() {
        let mut a = app();
        a.cfg.layout = Layout::Grid;
        a.cfg.button_style = Style::Ring;
        a.cfg.note = "bleibt".into();
        a.design_keep();
        a.design_keep();
        let (one, two) = (a.cfg.designs[0].clone(), a.cfg.designs[1].clone());
        assert!(one.id == OWN && two.id == OWN + 1 && one.name != two.name, "{one:?}");
        // another look by hand, then the kept one
        (a.cfg.layout, a.cfg.color, a.cfg.note) = (Layout::Hub, Some(0x123456), "neu".into());
        let before = a.cfg.clone();
        a.wear(one.id);
        assert!(a.cfg.layout == Layout::Grid && a.cfg.color.is_none() && a.cfg.button_style == Style::Ring && a.cfg.note == "neu");
        // a ready one on top is clicking through: what comes back is the look before both
        a.do_act(Act::Design(Some(6)));
        assert_eq!(a.cfg.layout, Layout::Grid);
        a.do_act(Act::Design(None));
        assert!(a.cfg == before && a.usage.old_look.is_none());
        // renewed, asked first as well
        let kept = a.cfg.designs.clone();
        a.design_drop(two.id);
        a.design_over(two.id);
        a.design_over(two.id);
        assert!(a.cfg.designs == kept);
        a.set.drop.as_mut().unwrap().1 -= std::time::Duration::from_secs(5);
        a.design_over(two.id);
        assert!(a.cfg.wears(&a.cfg.design(two.id).unwrap().look) && !a.cfg.wears(&one.look));
        // asks first; the second half of a double click does not count
        a.design_drop(one.id);
        a.design_drop(one.id);
        assert_eq!(a.cfg.designs.len(), 2);
        a.set.drop.as_mut().unwrap().1 -= std::time::Duration::from_secs(5);
        a.design_drop(two.id);
        assert!(a.cfg.designs.len() == 2 && a.set.drop.unwrap().0 == two.id, "asked about another one");
        a.set.drop.as_mut().unwrap().1 -= std::time::Duration::from_secs(5);
        a.design_drop(two.id);
        assert!(a.cfg.designs.len() == 1 && a.set.drop.is_none());
    }
    #[test]
    fn a_layout_changed_between_designs_is_not_lost() {
        let mut a = app();
        a.design_keep();
        a.do_act(Act::Design(Some(6)));
        a.cfg.layout = Layout::Tiles;
        a.wear(OWN);
        assert_eq!(a.cfg.layout, Layout::Slim);
        a.do_act(Act::Design(None));
        assert!(a.cfg.layout == Layout::Tiles && a.cfg.color.is_none());
    }
    #[test]
    fn a_layout_made_by_hand_after_a_design_comes_back() {
        let mut a = app();
        // two own ones with the colours of the beginning, which are those of a ready one too
        for l in [Layout::Grid, Layout::Hub] {
            a.cfg.layout = l;
            a.design_keep();
        }
        a.cfg.layout = Layout::Columns;
        a.fx.clear();
        a.wear(OWN);
        assert!(a.fx.iter().any(|f| matches!(f, crate::app::Fx::SaveUsage)), "kept over a new start");
        (a.cfg.layout, a.cfg.icon, a.cfg.button_style) = (Layout::Tiles, 32, Style::Ring);
        a.wear(OWN + 1);
        a.do_act(Act::Design(None));
        assert!(a.cfg.layout == Layout::Tiles && a.cfg.icon == 32 && a.cfg.button_style == Style::Ring);
        // clicking through keeps the first
        a.wear(OWN);
        a.do_act(Act::Design(Some(6)));
        a.wear(OWN + 1);
        // and a new start of the program does not forget it
        a.usage = serde_json::from_str(&serde_json::to_string(&a.usage).unwrap()).unwrap();
        a.do_act(Act::Design(None));
        assert_eq!(a.cfg.layout, Layout::Tiles);
    }
    #[test]
    fn day_and_night_with_own_designs_and_what_was_made_by_hand() {
        let mut a = app();
        a.cfg.layout = Layout::Grid;
        a.design_keep();
        a.cfg.layout = Layout::Hub;
        a.cfg.color = Some(0x445566);
        a.design_keep();
        a.cfg.layout = Layout::Slim;
        (a.cfg.day_night, a.cfg.day, a.cfg.night) = (DayNight::Hours, OWN, 9);
        a.day_tick(600, false);
        assert_eq!(a.cfg.layout, Layout::Slim);
        // now both are own ones: all of it counts, and at once
        a.cfg.night = OWN + 1;
        a.day_tick(601, false);
        assert_eq!(a.cfg.layout, Layout::Grid);
        // changed by hand by day: the evening does not take it away for good
        (a.cfg.layout, a.cfg.color) = (Layout::Tiles, Some(0x112233));
        a.set.drop = Some((OWN, std::time::Instant::now(), true));
        a.day_tick(1300, false);
        assert!(a.cfg.layout == Layout::Hub && a.set.drop.is_none());
        a.do_act(Act::Design(None));
        assert!(a.cfg.layout == Layout::Tiles && a.cfg.color == Some(0x112233));
    }
    #[test]
    fn pictures_travel_in_a_backup() {
        std::thread::spawn(|| {
            unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED).unwrap() };
            let d = std::env::temp_dir().join(format!("gimbo-bilder-{}", std::process::id()));
            let (here, there) = (d.join("a/Bilder"), d.join("b/Bilder"));
            [&here, &there].iter().for_each(|p| std::fs::create_dir_all(p).unwrap());
            let png = util::to_b64(include_bytes!("../docs/icon.png"));
            let mut c = Config::default();
            c.picture = unpack(Some(Pic { kind: "png".into(), data: png }), &here).unwrap();
            c.designs.push(Design { id: OWN, name: "x".into(), look: Look { button_picture: c.picture.clone(), picture: r"C:\gibt es nicht\y.png".into(), ..Default::default() } });
            let (v, lost) = pack_all(&c, &here);
            assert!(v.len() == 1 && lost.is_empty() && pack_all(&c, Path::new("")).0.is_empty());
            // what finds no room or cannot be read is named, once
            let name = Path::new(&c.picture).file_name().unwrap().to_string_lossy().into_owned();
            let (none, lost) = pack_most(&c, &here, 10);
            assert!(none.is_empty() && lost == [name]);
            let gone = Config { picture: here.join("weg.png").to_string_lossy().into(), ..Default::default() };
            assert_eq!(pack_all(&gone, &here).1, ["weg.png"]);
            let v: BTreeMap<String, Pic> = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
            assert_eq!(unpack_all(&mut c, v, &there), ["y.png"]);
            assert!(Path::new(&c.picture).parent() == Some(there.as_path()) && Path::new(&c.picture).exists() && c.designs[0].look.button_picture == c.picture);
            // only what nothing leads to any more goes, and only after a day
            let f = PathBuf::from(&c.picture);
            let other = there.join("0123456789abcdef0123.png");
            let mine = there.join("urlaub.png");
            [&other, &mine].iter().for_each(|p| std::fs::write(p, b"x").unwrap());
            let (home, old) = (d.join("b"), std::time::SystemTime::now() - std::time::Duration::from_secs(200_000));
            std::fs::write(home.join("config.json"), serde_json::to_vec(&c).unwrap()).unwrap();
            sweep(&home, &there);
            assert!(other.exists(), "too new");
            for p in [&f, &other, &mine] {
                std::fs::File::options().write(true).open(p).unwrap().set_modified(old).unwrap();
            }
            // used once more: as good as new, though nothing leads there yet
            std::fs::write(home.join("config.json"), "{}").unwrap();
            assert_eq!(unpack(Some(Pic { kind: "png".into(), data: util::to_b64(include_bytes!("../docs/icon.png")) }), &there).map(PathBuf::from).as_ref(), Some(&f));
            assert!(f.metadata().unwrap().modified().unwrap().elapsed().unwrap().as_secs() < 60);
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(old).unwrap();
            std::fs::write(home.join("config.json"), serde_json::to_vec(&c).unwrap()).unwrap();
            // or only an older or newer state of the settings
            for n in ["config.bak.json", "config.newer.json"] {
                std::fs::write(home.join("config.json"), "{}").unwrap();
                std::fs::write(home.join(n), serde_json::to_vec(&c).unwrap()).unwrap();
                sweep(&home, &there);
                assert!(f.exists(), "{n}");
                std::fs::remove_file(home.join(n)).unwrap();
            }
            std::fs::write(home.join("config.json"), serde_json::to_vec(&c).unwrap()).unwrap();
            [&other].iter().for_each(|p| std::fs::write(p, b"x").unwrap());
            std::fs::File::options().write(true).open(&other).unwrap().set_modified(old).unwrap();
            std::fs::create_dir(home.join("kaputt.json")).unwrap();
            sweep(&home, &there);
            assert!(other.exists(), "not every file could be asked");
            std::fs::remove_dir(home.join("kaputt.json")).unwrap();
            sweep(&home, &there);
            assert!(!other.exists() && f.exists() && mine.exists());
            let _ = std::fs::remove_dir_all(&d);
        })
        .join()
        .unwrap();
    }
    #[test]
    fn what_was_made_by_hand_comes_back_from_day_and_night() {
        let mut a = app();
        a.cfg.color = Some(0x112233);
        a.cfg.day_night = DayNight::Hours;
        a.day_tick(600, false);
        assert_eq!(a.cfg.color, Some(0xF5ECDC));
        // the change in the evening is none of it
        a.day_tick(1300, false);
        a.cfg.day_night = DayNight::Off;
        a.do_act(Act::Design(None));
        assert_eq!(a.cfg.color, Some(0x112233));
        // a backup of the evening, put back by day: nothing to keep, but the day counts
        a.cfg.day_night = DayNight::Hours;
        a.cfg.look_like(&crate::looks::design(9).unwrap());
        a.usage.phase = "?".into();
        a.day_tick(600, false);
        assert!(a.cfg.color == Some(0xF5ECDC) && a.usage.old_look.is_none());
    }
    #[test]
    fn day_and_night_take_turns() {
        let mut a = app();
        a.day_tick(600, true);
        assert!(a.cfg == Config::default() && a.usage.phase.is_empty());
        a.cfg.day_night = DayNight::Hours;
        a.day_tick(7 * 60, false);
        assert_eq!(a.cfg.color, Some(0xF5ECDC));
        // changed by hand: stays for the day
        a.cfg.color = Some(0x112233);
        a.day_tick(18 * 60 + 59, false);
        assert_eq!(a.cfg.color, Some(0x112233));
        // not while the menu is open, but right after
        a.menu.shown = true;
        a.day_tick(19 * 60, false);
        assert_eq!(a.cfg.color, Some(0x112233));
        a.menu.shown = false;
        for m in [19 * 60, 1439, 0, 6 * 60 + 59] {
            a.day_tick(m, false);
            assert_eq!(a.cfg.color, Some(0x16224A), "{m}");
        }
        // one own design among them: colours only, nothing of it is left behind
        a.cfg.layout = Layout::Hub;
        a.design_keep();
        a.cfg.layout = Layout::Slim;
        (a.cfg.night, a.cfg.day) = (OWN, 8);
        a.day_tick(1200, false);
        assert!(a.cfg.layout == Layout::Slim && a.cfg.color == Some(0x16224A));
        // two of them: all of it
        a.cfg.color = None;
        a.design_keep();
        a.cfg.day = OWN + 1;
        a.day_tick(600, false);
        assert!(a.cfg.layout == Layout::Slim && a.cfg.color.is_none());
        a.day_tick(1200, false);
        assert!(a.cfg.layout == Layout::Hub && a.cfg.color == Some(0x16224A));
        // as Windows is
        a.cfg.day_night = DayNight::Windows;
        a.day_tick(1200, true);
        assert_eq!(a.cfg.layout, Layout::Slim);
        // one of the two is removed: no more turns, and nothing changes by itself
        a.cfg.designs.remove(0);
        a.cfg.tidy();
        a.day_tick(1200, false);
        assert!(a.cfg.day_night == DayNight::Off && a.cfg.night == 9 && a.cfg.layout == Layout::Slim && a.usage.phase.is_empty());
    }
    #[test]
    fn passed_on_with_its_pictures_and_without_their_place() {
        let dir = std::env::temp_dir().join(format!("gimbo-start-design-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        unsafe {
            let _ = windows::Win32::System::Ole::OleInitialize(None);
        }
        let pic = dir.join("Geheimer Ort.png");
        crate::gfx::save_png(&pic, 3, 2, &[0xFF11_2233; 6]).unwrap();
        let look = Look { picture: pic.to_string_lossy().into(), button_picture: pic.to_string_lossy().into(), button_style: Style::Image, layout: Layout::Hub, color: Some(0x010203), ..Default::default() };
        let d = Design { id: OWN, name: "Meins".into(), look };
        let f = dir.join("d.json");
        write(&d, &f).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(!text.contains("Geheimer Ort") && !text.contains("gimbo-start-design"), "{text}");
        let to = dir.join("Bilder");
        let (n, l, whole) = read(&f, &to).unwrap();
        assert!(n == "Meins" && whole && l.layout == Layout::Hub && l.color == Some(0x010203) && l.button_style == Style::Image);
        assert!(l.picture.starts_with(&*to.to_string_lossy()) && crate::gfx::load_picture(&l.picture, 9).unwrap().w == 3);
        // the same picture is there once
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1);
        // a file somebody wrote by hand: no path of it counts, no program comes as a picture
        let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
        v["look"]["picture"] = "\\\\fremd\\freigabe\\x.png".into();
        v["look"]["opacity"] = 5000.into();
        v["look"]["layout"] = "gibtsnicht".into();
        v["picture"]["kind"] = "exe".into();
        v["button_picture"]["data"] = "AAAA".into();
        v["name"] = "\u{7}  ".into();
        std::fs::write(&f, v.to_string()).unwrap();
        let (n, l, whole) = read(&f, &to).unwrap();
        assert!(n.is_empty() && !whole && l.picture.is_empty() && l.button_picture.is_empty() && l.opacity == 100 && l.button_style != Style::Image && l.layout == Layout::Slim, "{l:?}");
        assert_eq!(std::fs::read_dir(&to).unwrap().count(), 1);
        // a picture that is gone is said, not left out
        std::fs::remove_file(&pic).unwrap();
        assert!(write(&d, &f).is_err());
        for bad in ["", "{}", "[]", r#"{"app":"Gimbo Start","config":{}}"#, r#"{"app":"Gimbo Start Design"}"#] {
            std::fs::write(&f, bad).unwrap();
            assert!(read(&f, &to).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn names_it_does_not_know_cost_no_time() {
        let dir = std::env::temp_dir().join(format!("gimbo-start-viele-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut look = serde_json::json!({ "rows": "kaputt" });
        for i in 0..100_000 {
            look[format!("x{i}")] = 1.into();
        }
        let p = dir.join("d.json");
        std::fs::write(&p, serde_json::to_vec(&serde_json::json!({ "app": KIND, "name": "Voll", "look": look })).unwrap()).unwrap();
        let at = std::time::Instant::now();
        let r = read(&p, &dir);
        assert!(r.is_ok() && at.elapsed().as_secs() < 2, "{:?}", at.elapsed());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn the_number_of_a_second_one_fits_in() {
        let mut c = Config::default();
        let long = "ä".repeat(LONGEST);
        for _ in 0..3 {
            c.keep_design(&long, Look::default());
        }
        let v: Vec<&str> = c.designs.iter().map(|d| d.name.as_str()).collect();
        assert!(v[0] == long && v[1].ends_with("ä 2") && v[2].ends_with("ä 3") && v.iter().all(|n| n.chars().count() == LONGEST), "{v:?}");
    }
    #[test]
    fn no_more_than_there_is_room_for() {
        let mut c = Config::default();
        for _ in 0..MAX + 3 {
            c.keep_design("x", Look::default());
        }
        assert_eq!(c.designs.len(), MAX);
        c.designs[3].id = 5;
        c.designs[4].id = c.designs[5].id;
        c.designs[6].name = "a".repeat(200);
        c.tidy();
        assert!(c.designs.len() == MAX - 2 && c.designs.iter().all(|d| d.id >= OWN && d.name.len() <= LONGEST));
        let mut d = c.clone();
        d.tidy();
        assert!(c == d);
    }
}
