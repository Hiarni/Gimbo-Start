//! The small menus: right mouse button, power, folders, choices in the settings. One window
//! for all. It never takes the focus; the window that opened it passes the keys on.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{Act, App, Fx};
use crate::cfg::Glass;
use crate::gfx::{Al, Rect, Surface, f, rc};
use crate::launch::Go;
use crate::menu::WM_MOUSELEAVE_;
use crate::ui::{self, Theme};
use crate::util::tr;

#[derive(Clone)]
pub struct Item {
    pub glyph: char,
    /// a file whose icon is shown in place of the sign
    pub icon: String,
    /// an entry of the side bar, drawn as it looks there
    pub side: Option<crate::cfg::Side>,
    /// a place on the screen, drawn in small
    pub room: Option<crate::scene::Room>,
    pub label: String,
    pub act: Act,
    /// a line above
    pub sep: bool,
    pub on: Option<bool>,
    /// a dot at the end: something new behind it
    pub dot: bool,
}
impl Item {
    pub fn new(glyph: char, label: &str, act: Act) -> Item {
        Item { glyph, icon: String::new(), side: None, room: None, label: label.into(), act, sep: false, on: None, dot: false }
    }
    pub fn line(mut self) -> Item {
        self.sep = true;
        self
    }
    pub fn check(mut self, on: bool) -> Item {
        self.on = Some(on);
        self
    }
}

#[derive(Default)]
pub struct Popup {
    pub h: HWND,
    pub shown: bool,
    /// chosen with the space bar: its character is still to come
    pub space: bool,
    pub items: Vec<Item>,
    pub title: String,
    pub active: Option<usize>,
    pub at: f32,
    pub w: f32,
    pub hgt: f32,
    pub full: f32,
    pub scale: f32,
    pub surface: Option<Surface>,
    /// what it belongs to, on the screen
    pub anchor: RECT,
    /// opened at the pointer, not beside something
    pub at_point: bool,
    /// folders walked into
    pub path: Vec<PathBuf>,
    pub down: bool,
    pub theme: Option<Theme>,
    pub from_settings: bool,
    /// a folder is being read; answers to older questions are ignored
    pub asked: u32,
    /// counts the lists shown
    pub filled: u32,
    /// text, view and page of the menu when a folder was asked for
    pub during: (String, crate::menu::View, u32),
}

/// A folder that was read: which question it answers, the way there, what is in it (path, is it
/// a folder, name) and how many more there are.
pub struct Folder {
    turn: u32,
    dir: PathBuf,
    way: Vec<PathBuf>,
    items: std::io::Result<(Vec<(PathBuf, bool, String)>, usize)>,
}

const ROW: f32 = 32.0;
const PAD: f32 = 5.0;
const SEP: f32 = 9.0;

impl App {
    /// `r`: in the coordinates of the menu (or the settings window when that is the owner).
    pub fn open_popup(&mut self, items: Vec<Item>, r: Rect, title: &str) {
        self.popup.path.clear();
        self.popup.asked += 1;
        self.anchor_popup(r, self.menu.h, self.menu.scale, false);
        self.fill_popup(items, title);
    }
    pub fn open_choice(&mut self, items: Vec<Item>, r: Rect) {
        self.popup.path.clear();
        self.popup.asked += 1;
        self.anchor_popup(r, self.set.h, self.set.scale, true);
        self.fill_popup(items, "");
    }
    fn anchor_popup(&mut self, r: Rect, owner: HWND, scale: f32, settings: bool) {
        let mut o = POINT::default();
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(owner, &mut o);
        }
        let p = &mut self.popup;
        let k = |v: f32| (v * scale).round() as i32;
        p.anchor = RECT { left: o.x + k(r.x), top: o.y + k(r.y), right: o.x + k(r.right()), bottom: o.y + k(r.bottom()) };
        p.at_point = r.w == 0.0;
        p.scale = scale;
        p.from_settings = settings;
        p.theme = Some(if settings { self.theme } else { self.mtheme });
    }

    /// Other choices in the same window: a folder still being read does not take their place.
    pub fn next_choice(&mut self, items: Vec<Item>, title: &str) {
        self.popup.asked += 1;
        self.popup.path.clear();
        self.fill_popup(items, title);
    }
    pub fn fill_popup(&mut self, items: Vec<Item>, title: &str) {
        let mut w = self.gfx.width(title, f(12.0).semi()) + 34.0;
        for i in &items {
            w = w.max(self.gfx.width(&i.label, f(13.0)) + 74.0);
        }
        let p = &mut self.popup;
        p.filled += 1;
        p.title = title.into();
        p.full = items.len() as f32 * ROW + items.iter().skip(1).filter(|i| i.sep).count() as f32 * SEP + 2.0 * PAD + if title.is_empty() { 0.0 } else { 28.0 };
        p.items = items;
        p.w = w.ceil().clamp(170.0, 380.0);
        p.at = 0.0;
        p.active = None;
        p.down = false;
        p.surface = None;
        self.menu.down = None;
        self.fx.push(Fx::PopupShow);
    }

    /// Reads a folder on another thread; the menu opens when the answer is there.
    pub fn folder_popup(&mut self, dir: PathBuf, r: Rect) {
        self.anchor_popup(r, self.menu.h, self.menu.scale, false);
        self.read_folder(dir, Vec::new());
    }
    /// `way`: the folders walked through before this one.
    pub fn read_folder(&mut self, dir: PathBuf, way: Vec<PathBuf>) {
        self.popup.asked += 1;
        self.popup.during = (self.menu.q.text(), self.menu.view, self.menu.page);
        let (turn, slot, h) = (self.popup.asked, self.folder.clone(), self.main.0 as isize);
        crate::util::spawn_com("folder", move || {
            let items = list(&dir).map(|(v, more)| {
                let v = v.into_iter().map(|(p, is_dir)| {
                    let n = if is_dir { None } else { crate::apps::item(&p.to_string_lossy()).ok().map(|i| crate::apps::display_name(&i)).filter(|n| !n.is_empty()) };
                    let n = n.unwrap_or_else(|| name(&p));
                    (p, is_dir, n)
                });
                (v.collect(), more)
            });
            {
                // a slow answer never takes the place of a later one
                let mut s = slot.lock().unwrap();
                if s.as_ref().is_none_or(|f| f.turn < turn) {
                    *s = Some(Folder { turn, dir, way, items });
                }
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), crate::app::WM_FOLDER, WPARAM(0), LPARAM(0));
            }
        });
    }
    pub fn folder_ready(&mut self) {
        let Some(Folder { turn, dir, way, items: got }) = self.folder.lock().unwrap().take() else { return };
        // typed on or gone elsewhere meanwhile: nobody waits for it any more
        let same = self.popup.during == (self.menu.q.text(), self.menu.view, self.menu.page);
        if turn != self.popup.asked || !same || !(self.menu.shown || self.popup.shown) {
            return;
        }
        let mut items = Vec::new();
        self.popup.path = way;
        if let Some(up) = self.popup.path.last() {
            items.push(Item::new('\u{E72B}', &name(up), Act::Back));
        }
        items.push(Item::new('\u{E838}', tr("Ordner öffnen", "Open folder"), Act::Go(Go::Open(dir.to_string_lossy().into_owned()))));
        let line = match &got {
            Ok((v, _)) if v.is_empty() => Some(tr("Der Ordner ist leer", "The folder is empty").to_string()),
            Ok((_, 0)) => None,
            Ok((_, n)) => Some(format!("{n} {}", tr("weitere im Ordner", "more in the folder"))),
            Err(e) => {
                crate::util::log(&format!("{}: {e}", dir.display()));
                Some(tr("Der Ordner ist nicht erreichbar", "The folder cannot be reached").to_string())
            }
        };
        let more = got.as_ref().is_ok_and(|g| g.1 > 0);
        for (i, (p, is_dir, label)) in got.map(|g| g.0).unwrap_or_default().into_iter().enumerate() {
            let s = p.to_string_lossy().into_owned();
            let mut it = Item::new('\u{E8B7}', &label, if is_dir { Act::Drill(p) } else { Act::Go(Go::Open(s.clone())) });
            it.icon = s;
            it.sep = i == 0;
            items.push(it);
        }
        if let Some(l) = line {
            let to = if more { Act::Go(Go::Open(dir.to_string_lossy().into_owned())) } else { Act::Nothing };
            items.push(Item::new(if more { '\u{E838}' } else { ' ' }, &l, to).line());
        }
        self.popup.path.push(dir.clone());
        self.fill_popup(items, &name(&dir));
    }

    /// Where the window goes: beside its anchor, turned over where the screen ends.
    pub fn popup_place(&mut self) -> RECT {
        let p = &mut self.popup;
        let m = unsafe { windows::Win32::Graphics::Gdi::MonitorFromPoint(POINT { x: p.anchor.left, y: p.anchor.top }, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST) };
        let (_, work) = ui::monitor_info(m);
        let k = p.scale;
        p.hgt = p.full.min((work.bottom - work.top) as f32 / k - 16.0).min(620.0);
        let (w, h) = ((p.w * k).round() as i32, (p.hgt * k).round() as i32);
        let a = p.anchor;
        let gap = (4.0 * k) as i32;
        let (x, y) = if p.at_point {
            (if a.left + w > work.right { a.left - w } else { a.left }, if a.top + h > work.bottom { a.top - h } else { a.top })
        } else if p.from_settings {
            // a choice drops down from its field
            (a.right - w, if a.bottom + gap + h > work.bottom { a.top - gap - h } else { a.bottom + gap })
        } else {
            (if a.right + gap + w > work.right { a.left - gap - w } else { a.right + gap }, if a.top + h > work.bottom { a.bottom - h } else { a.top })
        };
        let (x, y) = (x.min(work.right - w).max(work.left), y.min(work.bottom - h).max(work.top));
        RECT { left: x, top: y, right: x + w, bottom: y + h }
    }

    pub fn popup_rects(&self) -> Vec<Rect> {
        let mut y = PAD - self.popup.at + if self.popup.title.is_empty() { 0.0 } else { 28.0 };
        self.popup
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                if it.sep && i > 0 {
                    y += SEP;
                }
                y += ROW;
                rc(PAD, y - ROW, self.popup.w - 2.0 * PAD, ROW)
            })
            .collect()
    }
    fn popup_hit(&self, x: f32, y: f32) -> Option<usize> {
        if y < self.popup_top() || !(0.0..self.popup.hgt).contains(&y) {
            return None;
        }
        self.popup_rects().iter().position(|r| r.has(x, y)).filter(|i| !matches!(self.popup.items[*i].act, Act::Nothing))
    }
    fn popup_top(&self) -> f32 {
        if self.popup.title.is_empty() { 0.0 } else { PAD + 28.0 }
    }

    pub fn repaint_popup(&self) {
        crate::say::fresh(crate::say::Win::Popup);
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.popup.h), None, false);
        }
    }

    /// Chooses a line and brings it into view.
    pub fn popup_choose(&mut self, i: usize) {
        self.popup.active = Some(i);
        let (Some(r), top) = (self.popup_rects().get(i).copied(), self.popup_top()) else { return };
        if r.y < top + PAD {
            self.popup.at -= top + PAD - r.y;
        } else if r.bottom() > self.popup.hgt - PAD {
            self.popup.at += r.bottom() - self.popup.hgt + PAD;
        }
        self.popup.at = self.popup.at.max(0.0);
    }

    /// The key that brought a question must not answer it while it is held.
    pub fn popup_down(&mut self, vk: VIRTUAL_KEY, held: bool) {
        if !(held && matches!(vk, VK_RETURN | VK_SPACE)) {
            self.popup_key(vk);
        }
    }
    pub fn popup_key(&mut self, vk: VIRTUAL_KEY) {
        let n = self.popup.items.len();
        let ok = |s: &App, i: usize| !matches!(s.popup.items[i].act, Act::Nothing);
        match vk {
            VK_ESCAPE => self.fx.push(Fx::PopupHide),
            VK_DOWN | VK_UP | VK_TAB if n > 0 => {
                let back = vk == VK_UP || (vk == VK_TAB && ui::key_down(VK_SHIFT));
                let mut i = match self.popup.active {
                    None => if back { n - 1 } else { 0 },
                    Some(i) => (i + if back { n - 1 } else { 1 }) % n,
                };
                for _ in 0..n {
                    if ok(self, i) {
                        break;
                    }
                    i = (i + if back { n - 1 } else { 1 }) % n;
                }
                self.popup_choose(i);
            }
            VK_RETURN | VK_SPACE => {
                if let Some(i) = self.popup.active {
                    self.popup.space = vk == VK_SPACE;
                    self.popup_act(i);
                }
            }
            VK_RIGHT => {
                if let Some(i) = self.popup.active.filter(|i| matches!(self.popup.items[*i].act, Act::Drill(_))) {
                    self.popup_act(i);
                }
            }
            VK_LEFT => {
                if self.popup.path.len() > 1 { self.do_act(Act::Back) } else { self.fx.push(Fx::PopupHide) }
            }
            _ => {}
        }
        self.repaint_popup();
    }

    pub fn popup_act(&mut self, i: usize) {
        let Some(it) = self.popup.items.get(i).cloned() else { return };
        // (these show the next choices in the same window)
        let stays = matches!(it.act, Act::Drill(_) | Act::Back | Act::PowerMenu | Act::DesignMenu | Act::SceneKeep(_) | Act::RoomMenu(_) | Act::RoomScreen(..) | Act::LaterWhat | Act::LaterWhen(_) | Act::LaterAsk | Act::DeleteLink(_)) || matches!(it.act, Act::Power(p, _) if self.asks_first(p)) || matches!(it.act, Act::LaterNow) && self.later_asks();
        if !stays {
            self.fx.push(Fx::PopupHide);
        }
        self.do_act(it.act);
    }

    pub fn popup_mouse(&mut self, msg: u32, x: f32, y: f32) {
        match msg {
            WM_MOUSEMOVE => {
                let s = self.popup_hit(x, y);
                if s != self.popup.active {
                    self.popup.active = s;
                    self.repaint_popup();
                }
            }
            WM_LBUTTONDOWN => self.popup.down = true,
            // the button that opened it may be released over it
            WM_LBUTTONUP | WM_RBUTTONUP if self.popup.down || msg == WM_RBUTTONUP => {
                self.popup.down = false;
                if msg == WM_LBUTTONUP {
                    if let Some(i) = self.popup_hit(x, y) {
                        self.popup_act(i);
                    }
                }
            }
            WM_MOUSELEAVE_ => {
                self.popup.active = None;
                self.repaint_popup();
            }
            _ => {}
        }
    }
    pub fn popup_wheel(&mut self, delta: f32) {
        let max = (self.popup.full - self.popup.hgt).max(0.0);
        self.popup.at = (self.popup.at - delta * 72.0).clamp(0.0, max);
        self.repaint_popup();
    }

    pub fn draw_popup(&mut self, s: &Surface) {
        let t = self.popup.theme.unwrap_or(self.theme);
        let glass = if self.demo { Glass::Solid } else { ui::glass_now(Glass::Acrylic) };
        if !self.gfx.begin(s, self.popup.scale, glass == Glass::Solid) {
            return;
        }
        let ground = t.base.mix(t.card, 0.6);
        self.gfx.clear(ground.a(if glass == Glass::Solid { 1.0 } else { 0.82 }));
        let rects = self.popup_rects();
        let top = self.popup_top();
        self.gfx.clip(rc(0.0, top, self.popup.w, self.popup.hgt - top));
        for (i, r) in rects.iter().enumerate() {
            if r.bottom() < 0.0 || r.y > self.popup.hgt {
                continue;
            }
            let it = self.popup.items[i].clone();
            if it.sep && i > 0 {
                self.gfx.hair(r.x + 8.0, r.y - SEP / 2.0, r.w - 16.0, t.line);
            }
            if self.popup.active == Some(i) {
                self.gfx.round(*r, 5.0, t.hover);
            }
            let ir = rc(r.x + 6.0, r.y, 24.0, r.h);
            if let Some(e) = &it.side {
                self.draw_side(e, ir, 16.0, 1.0, &t);
            } else if let Some(p) = &it.room {
                let b = rc(ir.x + 2.0, ir.y + (ir.h - 14.0) / 2.0, 20.0, 14.0);
                let c = if it.on == Some(true) { t.link } else { t.text2 };
                self.gfx.frame(b, 2.0, c.a(0.7), 1.0);
                let part = |v: i32, n: f32| (v.clamp(0, 10_000) as f32 / 10_000.0) * n;
                let (x, y) = (part(p.x, 16.0), part(p.y, 10.0));
                self.gfx.round(rc(b.x + 2.0 + x, b.y + 2.0 + y, (part(p.x + p.w, 16.0) - x).max(2.0), (part(p.y + p.h, 10.0) - y).max(2.0)), 0.5, c);
            } else if it.icon.is_empty() {
                let g = if it.on == Some(true) { '\u{E73E}' } else { it.glyph };
                self.gfx.glyph(g, ir, 14.0, if it.on == Some(true) { t.link } else { t.text2 });
            } else {
                self.draw_icon(&it.icon, ir, 16.0, &t);
            }
            let drill = matches!(it.act, Act::Drill(_));
            self.gfx.text(&it.label, rc(r.x + 38.0, r.y, r.w - 38.0 - if drill { 26.0 } else if it.dot { 20.0 } else { 8.0 }, r.h), f(13.0), if matches!(it.act, Act::Nothing) { t.text2 } else { t.text }, Al::L);
            if it.dot {
                self.gfx.dot(r.right() - 11.0, r.y + r.h / 2.0, 3.5, t.link);
            }
            if drill {
                self.gfx.glyph('\u{E76C}', rc(r.right() - 26.0, r.y, 22.0, r.h), 9.0, t.text2);
            }
        }
        self.gfx.unclip();
        if !self.popup.title.is_empty() {
            let s = self.popup.title.clone();
            self.gfx.text(&s, rc(PAD + 10.0, PAD, self.popup.w - 2.0 * PAD - 20.0, 26.0), f(12.0).semi(), t.text2, Al::L);
        }
        if self.popup.full > self.popup.hgt + 0.5 {
            let h = self.popup.hgt - top - 8.0;
            let th = (h * self.popup.hgt / self.popup.full).max(24.0);
            let y = top + 4.0 + (h - th) * self.popup.at / (self.popup.full - self.popup.hgt);
            self.gfx.round(rc(self.popup.w - 5.0, y, 3.0, th), 1.5, t.text.a(0.3));
        }
        self.gfx.end();
    }
}

const MANY: usize = 300;

fn name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned())
}

/// Folders first, both by name; hidden and system files stay out. The number: what is left out.
fn list(dir: &Path) -> std::io::Result<(Vec<(PathBuf, bool)>, usize)> {
    use std::os::windows::fs::MetadataExt;
    let mut v: Vec<(bool, String, PathBuf)> = std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            // (a linked folder is one too)
            let a = m.file_attributes();
            (a & 0x6 == 0).then(|| (a & 0x10 == 0, crate::util::fold(&e.file_name().to_string_lossy()), e.path()))
        })
        .collect();
    v.sort();
    let more = v.len().saturating_sub(MANY);
    Ok((v.into_iter().take(MANY).map(|(file, _, p)| (p, !file)).collect(), more))
}

#[cfg(test)]
mod tests {
    #[test]
    fn folders_come_first() {
        let d = std::env::temp_dir().join(format!("gimbo-start-list-{}", std::process::id()));
        std::fs::create_dir_all(d.join("zz")).unwrap();
        std::fs::write(d.join("Ä.txt"), "").unwrap();
        std::fs::write(d.join("b.txt"), "").unwrap();
        let (v, more) = super::list(&d).unwrap();
        assert_eq!(more, 0);
        let v: Vec<_> = v.into_iter().map(|(p, dir)| (super::name(&p), dir)).collect();
        assert_eq!(v, [("zz".into(), true), ("Ä.txt".into(), false), ("b.txt".into(), false)]);
        for i in 0..302 {
            std::fs::write(d.join(format!("x{i}")), "").unwrap();
        }
        let (v, more) = super::list(&d).unwrap();
        assert_eq!((v.len(), more), (300, 5));
        let _ = std::fs::remove_dir_all(&d);
        assert!(super::list(&d).is_err());
    }
    #[test]
    fn an_answer_nobody_waits_for_any_more() {
        use super::*;
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Default::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.menu.shown = true;
        a.popup.asked = 3;
        let say = |a: &mut App, turn, way: &[&str]| {
            *a.folder.lock().unwrap() = Some(Folder { turn, dir: "B".into(), way: way.iter().map(PathBuf::from).collect(), items: Err(std::io::ErrorKind::NotFound.into()) });
            a.folder_ready();
            std::mem::take(&mut a.fx).iter().any(|f| matches!(f, Fx::PopupShow))
        };
        assert!(!say(&mut a, 2, &[]));
        // other choices came up in its place
        a.power_choices();
        a.fx.clear();
        assert!(!say(&mut a, 3, &[]) && a.popup.items.iter().any(|i| matches!(i.act, Act::Power(..))));
        a.popup.asked = 3;
        a.menu.q.insert("x");
        assert!(!say(&mut a, 3, &[]));
        a.menu.q.clear();
        assert!(say(&mut a, 3, &["A"]));
        // the way back is there, and nobody claims the folder were empty
        assert_eq!(a.popup.path, [PathBuf::from("A"), "B".into()]);
        assert!(a.popup.items.iter().any(|i| matches!(i.act, Act::Back)) && a.popup.items.last().unwrap().label != tr("Der Ordner ist leer", "The folder is empty"));
    }
}
