//! `--bilder <folder> <icons>`: the pictures of the README, drawn by the program itself. Names
//! and icons are invented or our own; nothing of the PC it runs on is shown.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;

use crate::app::{Act, App, User};
use crate::cfg::*;
use crate::keys::Hotkey;
use crate::gfx::{Al, Rect, Surface, f, hex, load_picture, rc, save_png};
use crate::menu::{Spot, View, What};
use crate::popup::Item;
use crate::symbol::{self, Style, over};
use crate::util::{self, tr};
use crate::{apps, menu, ui};

const Z: f32 = 2.0;

struct Scene {
    s: Surface,
    /// the same behind frosted glass
    soft: Vec<u32>,
}

fn wall(a: &mut App, w: f32, h: f32, kind: usize) -> Result<Scene, String> {
    let mut s = Surface::new((w * Z) as i32, (h * Z) as i32).ok_or("surface")?;
    let (base, spots): (u32, [(f32, f32, f32, u32); 4]) = [
        (0x1B2A41, [(0.15, 0.95, 0.75, 0xC8553D), (0.85, 0.15, 0.6, 0x2A9D8F), (0.6, 0.9, 0.5, 0xE9A03B), (0.35, 0.2, 0.45, 0x3D5A98)]),
        (0x2B2140, [(0.1, 0.2, 0.7, 0x7A4FA3), (0.9, 0.85, 0.7, 0xE0637A), (0.45, 1.0, 0.5, 0xF3A552), (0.75, 0.1, 0.5, 0x3B6FB5)]),
        (0x163A36, [(0.2, 0.1, 0.7, 0x2FA58C), (0.9, 0.9, 0.7, 0x2B6C9B), (0.3, 1.0, 0.5, 0xA7C957), (0.8, 0.2, 0.4, 0x1F6F78)]),
        (0xE7D8C3, [(0.1, 0.9, 0.7, 0xE9B384), (0.9, 0.2, 0.7, 0x9CC5C9), (0.6, 1.0, 0.5, 0xF2C894), (0.4, 0.1, 0.5, 0xD6A6A1)]),
    ][kind % 4];
    let (gw, gh) = (s.w as u32, s.h as u32);
    let back = symbol::Img::new(gw, gh, symbol::glow(gw, gh, base, &spots.map(|s| (s.0, s.1, s.2 * 1.35 * (h / 600.0).clamp(1.0, 1.2), s.3))));
    a.gfx.begin(&s, Z, false);
    a.gfx.image(&back, rc(0.0, 0.0, w, h), 1.0);
    // folds of a cloth, so the glass has something to blur
    for i in 0..9 {
        let x = w * (i as f32 / 8.0);
        a.gfx.circle(x - 80.0, h * 1.35, h * (0.55 + i as f32 * 0.06), hex(0xFFFFFF).a(0.05), 18.0);
    }
    a.gfx.end();
    let (pw, ph) = (s.w as usize, s.h as usize);
    let mut soft = s.px().to_vec();
    for _ in 0..3 {
        soft = blur(&soft, pw, ph, 26);
        soft = turn(&soft, pw, ph);
        soft = blur(&soft, ph, pw, 26);
        soft = turn(&soft, ph, pw);
    }
    Ok(Scene { s, soft })
}
fn turn(v: &[u32], w: usize, h: usize) -> Vec<u32> {
    let mut o = vec![0; v.len()];
    for y in 0..h {
        for x in 0..w {
            o[x * h + y] = v[y * w + x];
        }
    }
    o
}
fn blur(v: &[u32], w: usize, h: usize, r: usize) -> Vec<u32> {
    let mut o = vec![0; v.len()];
    for y in 0..h {
        let l = &v[y * w..(y + 1) * w];
        let mut sum = [0u32; 3];
        let add = |s: &mut [u32; 3], c: u32, on: bool| {
            for (i, s) in s.iter_mut().enumerate() {
                let k = c >> (i * 8) & 255;
                *s = if on { *s + k } else { *s - k };
            }
        };
        for i in 0..=2 * r {
            add(&mut sum, l[i.saturating_sub(r).min(w - 1)], true);
        }
        let n = 2 * r as u32 + 1;
        for x in 0..w {
            o[y * w + x] = 0xFF00_0000 | sum[2] / n << 16 | sum[1] / n << 8 | sum[0] / n;
            add(&mut sum, l[x.saturating_sub(r)], false);
            add(&mut sum, l[(x + r + 1).min(w - 1)], true);
        }
    }
    o
}

/// Coverage of a rounded rectangle, and the distance to it for the shadow.
fn dist(x: f32, y: f32, r: &Rect, rad: f32) -> f32 {
    let q = ((x - r.x - r.w / 2.0).abs() - r.w / 2.0 + rad, (y - r.y - r.h / 2.0).abs() - r.h / 2.0 + rad);
    q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - rad
}
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let c = |s: u32| ((a >> s & 255) as f32 * (1.0 - t) + (b >> s & 255) as f32 * t).round() as u32;
    0xFF00_0000 | c(16) << 16 | c(8) << 8 | c(0)
}

impl Scene {
    /// Lays a window on the picture: shadow, glass, contents, border.
    fn put(&mut self, win: &mut Surface, x: f32, y: f32, rad: f32, border: u32, glass: Glass) {
        let r = rc((x * Z).round(), (y * Z).round(), win.w as f32, win.h as f32);
        let (w, h) = (self.s.w, self.s.h);
        let px = win.px().to_vec();
        let (ww, wh) = (win.w, win.h);
        let soft = &self.soft;
        let out = self.s.px();
        let sh = rc(r.x, r.y + 14.0, r.w, r.h);
        for yy in 0..h {
            for xx in 0..w {
                let i = (yy * w + xx) as usize;
                let (fx, fy) = (xx as f32 + 0.5, yy as f32 + 0.5);
                let d = dist(fx, fy, &r, rad * Z);
                if d > 80.0 {
                    continue;
                }
                let k = (1.0 - dist(fx, fy, &sh, rad * Z).max(0.0) / 60.0).clamp(0.0, 1.0);
                let mut c = mix(out[i], 0xFF000000, k * k * 0.42);
                if d < 1.0 {
                    let (ix, iy) = (xx - r.x as i32, yy - r.y as i32);
                    if ix >= 0 && iy >= 0 && ix < ww && iy < wh {
                        let back = if glass == Glass::Acrylic { soft[i] } else { out[i] };
                        let mut n = over(back, px[(iy * ww + ix) as usize]) | 0xFF00_0000;
                        if d > -2.0 {
                            n = mix(n, border, 0.55);
                        }
                        c = mix(c, n, (0.5 - d).clamp(0.0, 1.0));
                    }
                }
                out[i] = c;
            }
        }
    }
    fn save(mut self, p: &Path) -> Result<(), String> {
        let (w, h) = (self.s.w as u32, self.s.h as u32);
        // round the picture itself
        let r = rc(0.0, 0.0, w as f32, h as f32);
        let v = self.s.px();
        for y in 0..h {
            for x in 0..w {
                let a = (0.5 - dist(x as f32 + 0.5, y as f32 + 0.5, &r, 14.0 * Z)).clamp(0.0, 1.0);
                if a < 1.0 {
                    let i = (y * w + x) as usize;
                    v[i] = symbol::premul(v[i] & 0xFFFFFF, a);
                }
            }
        }
        save_png(p, w, h, v).map_err(|e| format!("{}: {e}", p.display()))
    }
    /// Taskbar with the own start symbol; returns nothing, only paints.
    fn bar(&mut self, a: &mut App, style: Style, t: f32, w: f32, h: f32) {
        let mut b = Surface::new((w * Z) as i32, (44.0 * Z) as i32).unwrap();
        a.gfx.begin(&b, Z, false);
        let light = !a.mtheme.dark;
        a.gfx.clear(if light { hex(0xF1F3F6).a(0.82) } else { hex(0x1A1B20).a(0.80) });
        let ink = if light { 0x1B1B1B } else { 0xFFFFFF };
        let n = 7;
        let x0 = w / 2.0 - (n as f32 * 44.0) / 2.0;
        a.gfx.round(rc(x0 + 4.0, 4.0, 36.0, 36.0), 5.0, hex(ink).a(0.10));
        let i = symbol::render(style, t, (23.0 * Z) as u32, if style == Style::Split { symbol::GOLD } else { ink });
        a.gfx.image(&i, rc(x0 + 10.5, 10.5, 23.0, 23.0), 1.0);
        for (k, p) in a.cfg.all_pins().cloned().collect::<Vec<_>>().into_iter().take(n - 1).enumerate() {
            let th = a.mtheme;
            a.draw_icon(&p.target, rc(x0 + 44.0 * (k + 1) as f32, 0.0, 44.0, 44.0), 24.0, &th);
        }
        a.gfx.text("10:24", rc(w - 80.0, 4.0, 64.0, 18.0), f(11.5), hex(ink), Al::R);
        a.gfx.text(tr("16.03.2027", "3/16/2027"), rc(w - 100.0, 21.0, 84.0, 18.0), f(11.5), hex(ink), Al::R);
        a.gfx.end();
        let top = ((h - 44.0) * Z) as i32;
        let (sw, src) = (self.s.w, b.px().to_vec());
        let soft = &self.soft;
        let out = self.s.px();
        for (k, c) in src.iter().enumerate() {
            let i = (top * sw) as usize + k;
            out[i] = over(soft[i], *c) | 0xFF00_0000;
        }
    }
}

fn demo(icons: &Path) -> Result<App, String> {
    let mut a = App::new(HWND::default(), Loaded { cfg: Config::default(), locked: true, fresh: false }).map_err(|e| e.to_string())?;
    a.demo = true;
    a.ready = true;
    a.usage = Usage::default();
    a.user = User { name: "Alex".into(), ..Default::default() };
    let mut v: Vec<PathBuf> = std::fs::read_dir(icons).map_err(|e| format!("{}: {e}", icons.display()))?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "png")).collect();
    v.sort();
    for p in &v {
        let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let target = format!("demo!{name}");
        for px in [24, 48, 64, 72] {
            if let Some(i) = load_picture(&p.to_string_lossy(), px) {
                a.icons.put(&target, px, i);
            }
        }
        a.apps.push(apps::App { key: util::fold(&name), name, target: target.clone(), folder: String::new(), aumid: String::new(), also: Vec::new() });
        a.cfg.pin(&target);
    }
    if a.apps.len() < 12 {
        return Err(format!("{}: PNG?", icons.display()));
    }
    a.apps.sort_by(|x, y| x.key.cmp(&y.key));
    a.cfg.accent = Some(0xF3A552);
    a.cfg.mode = Mode::Dark;
    a.cfg.side = ["known:downloads", "known:pictures", "known:documents", "-", "known:explorer", "known:terminal", "known:control", "known:settings"].map(side).to_vec();
    Ok(a)
}

impl App {
    fn demo_menu(&mut self, limit: f32) -> Result<Surface, String> {
        self.mtheme = ui::Theme::menu(&self.cfg);
        self.theme = ui::Theme::from(&self.cfg);
        self.picture_of_menu(Z, limit).ok_or("menu".into())
    }
    /// As if GitHub had one.
    pub fn new_version_there(&mut self) {
        let r = crate::update::Release { version: { let v = crate::update::current(); (v.0, v.1 + 1, 0) }, zip_name: String::new(), zip_url: String::new(), size: 0, sha256: None, signed: true, news: Vec::new() };
        self.update.lock().unwrap().status = crate::update::Status::Available(r);
    }
    fn find_cell(&self, f: impl Fn(&menu::Cell) -> bool) -> Option<Spot> {
        self.menu.cells.iter().position(f).map(Spot::Cell)
    }
    fn border(&self) -> u32 {
        0xFF00_0000 | self.mtheme.base.mix(self.mtheme.text, 0.25).0
    }
}

/// `only`: names of the pictures wanted, empty = all. Both languages at the same time.
pub fn run(dir: &Path, icons: &Path, only: &str) -> Result<(), String> {
    let me = util::exe_path();
    if only.contains("de:") || only.contains("en:") {
        return draw(dir, icons, only.starts_with("de:"), &only[3..]);
    }
    let kids: Vec<_> = ["de:", "en:"].iter().map(|l| std::process::Command::new(&me).arg("--bilder").arg(dir).arg(icons).arg(format!("{l}{only}")).spawn()).collect();
    for k in kids {
        if !k.map_err(|e| e.to_string())?.wait().is_ok_and(|s| s.success()) {
            return Err("--bilder".into());
        }
    }
    Ok(())
}

fn draw(dir: &Path, icons: &Path, german: bool, only: &str) -> Result<(), String> {
    unsafe {
        let _ = windows::Win32::System::Ole::OleInitialize(None);
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // the pictures look the same whatever theme this PC has
    ui::CONTRAST.store(1, std::sync::atomic::Ordering::Relaxed);
    let want = |n: &str| only.is_empty() || only.split(',').any(|o| n.starts_with(o));
    {
        let name = |n: &str| dir.join(format!("{n}{}.png", if german { "" } else { ".en" }));
        let fresh = || -> Result<App, String> {
            let mut a = demo(icons)?;
            util::set_german(german);
            a.cfg.lang = if german { Lang::De } else { Lang::En };
            // any picture as it looks with a new version waiting
            if only.contains("+update") {
                a.new_version_there();
            }
            Ok(a)
        };
        let radius = |a: &App| if a.cfg.corner == Corner::Square { 0.0 } else { 8.0 };

        // the default, with a menu of the right mouse button; once more with a new version
        for (n, new) in [("menue", false), ("hinweis", true)].into_iter().filter(|n| want(n.0)) {
        let mut a = fresh()?;
        if new {
            a.new_version_there();
        }
        a.cfg.pins[0].items.truncate(12);
        a.demo_menu(700.0)?;
        a.menu.active = a.find_cell(|c| matches!(&c.what, What::App(..))).map(|s| if let Spot::Cell(i) = s { Spot::Cell(i + 7) } else { s });
        let first = a.menu.active;
        if new {
            // its name shows under the pointer
            a.menu.active = Some(Spot::Update);
        }
        let mut m = Surface::new((a.menu.w * Z).round() as i32, (a.menu.hgt * Z).round() as i32).ok_or("surface")?;
        a.draw_menu(&m, false);
        a.menu.active = first;
        let (w, h) = (960.0, 600.0);
        let mut s = wall(&mut a, w, h, 0)?;
        s.bar(&mut a, Style::Arrows, 2.0, w, h);
        let x = w / 2.0 - 132.0 - a.menu.w / 2.0;
        let y = h - 44.0 - 10.0 - a.menu.hgt;
        s.put(&mut m, x, y, radius(&a), a.border(), a.cfg.glass);
        let r = a.spot_rect(a.menu.active.unwrap());
        let mut items = vec![
            Item::new('\u{E8E5}', tr("Öffnen", "Open"), Act::Back),
            Item::new('\u{E7EF}', tr("Als Administrator", "As administrator"), Act::Back),
            Item::new('\u{E838}', tr("Im Ordner zeigen", "Show in folder"), Act::Back),
            Item::new('\u{E77A}', tr("Lösen", "Unpin"), Act::Back).line(),
            Item::new('\u{E8AC}', tr("Umbenennen", "Rename"), Act::Back),
            Item::new('\u{E8F4}', tr("In neue Gruppe", "Into a new group"), Act::Back),
            Item::new('\u{E8A9}', tr("In die Symbolleiste", "Add to side bar"), Act::Back),
            Item::new('\u{E713}', tr("Gimbo Start einstellen", "Gimbo Start settings"), Act::Back).line(),
        ];
        items.last_mut().unwrap().dot = new;
        let label = a.menu.cells.iter().filter(|c| matches!(c.what, What::App(..))).nth(7).map(|c| c.label.clone()).unwrap_or_default();
        a.open_popup(items, r, &label);
        a.popup.scale = Z;
        a.popup.hgt = a.popup.full;
        a.popup.theme = Some(a.mtheme);
        a.popup.active = Some(if new { 7 } else { 4 });
        let mut p = Surface::new((a.popup.w * Z).round() as i32, (a.popup.hgt * Z).round() as i32).ok_or("surface")?;
        a.draw_popup(&p);
        s.put(&mut p, x + a.menu.w - 4.0, (y + r.y).min(h - 60.0 - a.popup.hgt), 8.0, a.border(), Glass::Solid);
        a.popup.shown = false;
        s.save(&name(n))?;
        }

        // shutting down later: the choices, what the menu says then, and the window a minute before
        if want("spaeter") {
            use crate::later::{Later, When, clock};
            let (w, h) = (1330.0, 640.0);
            let mut a = fresh()?;
            let mut s = wall(&mut a, w, h, 0)?;
            s.bar(&mut a, Style::Arrows, 2.0, w, h);
            a.cfg.pins[0].items.truncate(12);
            let mut x = 20.0;
            for i in 0..2 {
                if i == 1 {
                    a.cfg.layout = Layout::Columns;
                    a.cfg.pins[0].items.truncate(9);
                    (a.cfg.rows, a.cfg.width) = (9, 90);
                    a.usage.later = Some(Later::new(PowerDo::Shutdown, When::In(24), clock()));
                }
                let mut m = a.demo_menu(520.0)?;
                a.menu.active = Some(if i == 0 { Spot::Power } else { Spot::Update });
                a.draw_menu(&m, false);
                let y = h - 54.0 - a.menu.hgt;
                s.put(&mut m, x, y, radius(&a), a.border(), a.cfg.glass);
                x += a.menu.w + 12.0;
                let r = a.spot_rect(a.menu.active.unwrap());
                let (v, title) = if i == 0 { (a.later_times(PowerDo::Shutdown, 1250), menu::power_name(PowerDo::Shutdown).to_string()) } else { (a.later_ask(), a.later_label()) };
                a.open_popup(v, r, &title);
                (a.popup.scale, a.popup.hgt, a.popup.theme, a.popup.active) = (Z, a.popup.full, Some(a.mtheme), Some(if i == 0 { 1 } else { 0 }));
                let mut p = Surface::new((a.popup.w * Z).round() as i32, (a.popup.hgt * Z).round() as i32).ok_or("surface")?;
                a.draw_popup(&p);
                s.put(&mut p, x, (h - 54.0 - a.popup.hgt).min(if i == 0 { h } else { y + r.y - 8.0 }), 8.0, a.border(), Glass::Solid);
                x += if i == 0 { a.popup.w + 34.0 } else { 0.0 };
                a.popup.shown = false;
            }
            let mut n = a.notice_picture(Z, 42, None).ok_or("notice")?;
            s.put(&mut n, w - 372.0 - 12.0, 24.0, 8.0, a.border(), Glass::Solid);
            s.save(&name("spaeter"))?;
        }

        // a group as a place to work: the places of its programs, and what a start makes of it
        if want("arbeitsumgebung") {
            use crate::scene::zones;
            let mut a = fresh()?;
            let rest = a.cfg.pins[0].items.split_off(5);
            a.cfg.pins[0].name = tr("Büro", "Office").into();
            for (p, z) in a.cfg.pins[0].items.iter_mut().zip([1, 4, 6]) {
                p.room = Some(zones()[z].1.clone());
            }
            a.cfg.pins.push(Group { name: tr("Abends", "Evening").into(), items: rest.into_iter().take(4).collect(), ..Default::default() });
            let (w, h) = (1000.0, 620.0);
            let mut s = wall(&mut a, w, h, 0)?;
            s.bar(&mut a, Style::Arrows, 2.0, w, h);
            let mut m = a.demo_menu(520.0)?;
            let g = a.menu.cells.iter().position(|c| c.what == What::Group(0)).ok_or("group")?;
            a.menu.active = Some(Spot::Cell(g));
            a.draw_menu(&m, false);
            let (mut x, y) = (20.0, h - 54.0 - a.menu.hgt);
            s.put(&mut m, x, y, radius(&a), a.border(), a.cfg.glass);
            x += a.menu.w - 40.0;
            let r = a.spot_rect(Spot::Cell(g));
            for i in 0..2 {
                if i == 0 {
                    a.context(Some(Spot::Cell(g)), r);
                } else {
                    a.room_menu(crate::cfg::at(0, 0));
                }
                let on = if i == 0 { 0 } else { 1 };
                (a.popup.scale, a.popup.hgt, a.popup.theme, a.popup.active) = (Z, a.popup.full, Some(a.mtheme), Some(on));
                let mut p = Surface::new((a.popup.w * Z).round() as i32, (a.popup.hgt * Z).round() as i32).ok_or("surface")?;
                a.draw_popup(&p);
                s.put(&mut p, x, (h - 60.0 - a.popup.hgt).min(y + r.y + 6.0), 8.0, a.border(), Glass::Solid);
                x += a.popup.w + 14.0;
            }
            a.popup.shown = false;
            s.save(&name("arbeitsumgebung"))?;
        }

        // deleting an entry of the list: the menu, and the question that follows
        if want("loeschen") {
            let mut a = fresh()?;
            a.menu.view = menu::View::All;
            a.demo_menu(540.0)?;
            let nth = |a: &App, n: usize| a.menu.cells.iter().enumerate().filter(|c| matches!(c.1.what, What::App(..))).nth(n).map(|c| c.0);
            let i = nth(&a, 4).ok_or("cell")?;
            a.menu.active = Some(Spot::Cell(i));
            let mut m = Surface::new((a.menu.w * Z).round() as i32, (a.menu.hgt * Z).round() as i32).ok_or("surface")?;
            a.draw_menu(&m, false);
            let (w, h) = (1040.0, 600.0);
            let mut s = wall(&mut a, w, h, 0)?;
            s.bar(&mut a, Style::Arrows, 2.0, w, h);
            let (mut x, y) = (40.0, h - 54.0 - a.menu.hgt);
            s.put(&mut m, x, y, radius(&a), a.border(), a.cfg.glass);
            let r = a.spot_rect(Spot::Cell(i));
            let label = a.menu.cells[i].label.clone();
            let items = vec![
                Item::new('\u{E8E5}', tr("Öffnen", "Open"), Act::Back),
                Item::new('\u{E7EF}', tr("Als Administrator", "As administrator"), Act::Back),
                Item::new('\u{E838}', tr("Im Ordner zeigen", "Show in folder"), Act::Back),
                Item::new('\u{E718}', tr("Anheften", "Pin"), Act::Back).line(),
                Item::new('\u{ED1A}', tr("Aus Liste und Suche ausblenden", "Hide from list and search"), Act::Back),
                Item::new('\u{ECC9}', tr("Aus dem Startmenü löschen …", "Delete from Start menu …"), Act::Back),
                Item::new('\u{E74D}', tr("Deinstallieren …", "Uninstall …"), Act::Back).line(),
            ];
            let (title, sure) = a.delete_choice(vec!["demo".into()], false);
            x += a.menu.w - 4.0;
            for (items, title, on) in [(items, label.as_str(), 5), (sure, title, 0)] {
                a.open_popup(items, r, title);
                (a.popup.scale, a.popup.hgt, a.popup.theme, a.popup.active) = (Z, a.popup.full, Some(a.mtheme), Some(on));
                let mut p = Surface::new((a.popup.w * Z).round() as i32, (a.popup.hgt * Z).round() as i32).ok_or("surface")?;
                a.draw_popup(&p);
                s.put(&mut p, x, y + r.y, 8.0, a.border(), Glass::Solid);
                x += a.popup.w + 14.0;
            }
            a.popup.shown = false;
            s.save(&name("loeschen"))?;
        }

        // the other layouts, each in its own colours
        type Setup = fn(&mut Config);
        let list: [(&str, usize, f32, Setup); 4] = [
            ("spalten", 1, 620.0, |c| {
                c.layout = Layout::Columns;
                c.color = Some(0x3A2A4C);
                c.pins[0].items.truncate(12);
            }),
            ("raster", 3, 700.0, |c| {
                c.layout = Layout::Grid;
                c.mode = Mode::Light;
                c.accent = Some(0x2B6C9B);
                c.opacity = 72;
                c.icon = 36;
            }),
            ("kacheln", 2, 660.0, |c| {
                c.layout = Layout::Tiles;
                c.columns = 4;
                let rest = c.pins[0].items.split_off(8);
                c.pins[0].name = tr("Täglich", "Every day").into();
                c.pins.push(Group { name: tr("Werkzeuge", "Tools").into(), items: rest, ..Default::default() });
            }),
            ("suchleiste", 0, 560.0, |c| {
                c.layout = Layout::Compact;
                c.mode = Mode::Warm;
                c.opacity = 82;
                c.rows = 8;
            }),
        ];
        for (n, wp, h, set) in list.into_iter().filter(|l| want(l.0)) {
            let mut a = fresh()?;
            set(&mut a.cfg);
            let mut m = a.demo_menu(h - 90.0)?;
            let w = 960.0;
            let mut s = wall(&mut a, w, h, wp)?;
            s.bar(&mut a, Style::ALL_DEMO[wp % 4], 2.0, w, h);
            let y = if a.cfg.layout == Layout::Compact { (h - 44.0 - a.menu.hgt) / 2.0 } else { h - 54.0 - a.menu.hgt };
            s.put(&mut m, (w - a.menu.w) / 2.0, y, radius(&a), a.border(), a.cfg.glass);
            s.save(&name(n))?;
        }

        // the layout "Hub"
        if want("zentrale") {
            let mut a = fresh()?;
            a.cfg.layout = Layout::Hub;
            a.cfg.icon = 36;
            a.cfg.columns = 6;
            a.cfg.note = tr("Milch, Batterien, Paket abholen", "Milk, batteries, collect parcel").into();
            a.cfg.color = Some(0x16233A);
            a.cfg.opacity = 70;
            let mut m = a.demo_menu(760.0)?;
            let (w, h) = (960.0, a.menu.hgt + 90.0);
            let mut s = wall(&mut a, w, h, 1)?;
            s.bar(&mut a, Style::Split, 2.0, w, h);
            s.put(&mut m, (w - a.menu.w) / 2.0, h - 54.0 - a.menu.hgt, 8.0, a.border(), a.cfg.glass);
            s.save(&name("zentrale"))?;
        }

        // small displays above the list
        if want("anzeigen") {
            let mut a = fresh()?;
            a.cfg.widgets = Widget::ALL.to_vec();
            a.cfg.note = tr("Milch, Batterien, Paket abholen", "Milk, batteries, collect parcel").into();
            a.cfg.countdown = tr("1.4. Urlaub", "4/1 Holiday").into();
            a.cfg.pins[0].items.truncate(9);
            a.cfg.rows = 9;
            let mut m = a.demo_menu(1000.0)?;
            let mut b = fresh()?;
            b.cfg.layout = Layout::Tiles;
            b.cfg.columns = 5;
            b.cfg.widgets = vec![Widget::Clock, Widget::System, Widget::Drives, Widget::Calendar];
            b.cfg.pins[0].items.truncate(15);
            b.cfg.accent = Some(0x5FCE9A);
            let mut n = b.demo_menu(720.0)?;
            let (w, h) = (1240.0, a.menu.hgt + 60.0);
            let mut s = wall(&mut a, w, h, 2)?;
            s.put(&mut m, 40.0, 30.0, 8.0, a.border(), a.cfg.glass);
            s.put(&mut n, w - 40.0 - b.menu.w, 30.0, 8.0, b.border(), b.cfg.glass);
            s.save(&name("anzeigen"))?;
        }

        // pages and an open folder
        if want("seiten") {
            let mut a = fresh()?;
            a.cfg.layout = Layout::Grid;
            a.cfg.icon = 36;
            a.cfg.look_like(&crate::looks::design(9).unwrap());
            let work = a.cfg.add_page(tr("Arbeit", "Work")).unwrap();
            a.cfg.add_page(tr("Spielen", "Games"));
            a.cfg.add_page(tr("Medien", "Media"));
            let g = &mut a.cfg.pins[0];
            g.pages = vec![work];
            let rest = g.items.split_off(11);
            let inside = g.items.split_off(7);
            g.items.insert(3, Pin { name: tr("Büro", "Office").into(), items: inside, ..Default::default() });
            a.cfg.pins.push(Group { name: tr("Projekte", "Projects").into(), items: rest, pages: vec![work], ..Default::default() });
            (a.menu.page, a.menu.stack) = (work, Some(at(0, 3)));
            let mut m = a.demo_menu(720.0)?;
            let (w, h) = (960.0, a.menu.hgt + 90.0);
            let mut s = wall(&mut a, w, h, 0)?;
            s.bar(&mut a, Style::Hex, 2.0, w, h);
            s.put(&mut m, (w - a.menu.w) / 2.0, h - 54.0 - a.menu.hgt, 8.0, a.border(), a.cfg.glass);
            s.save(&name("seiten"))?;
        }

        // two pages, each with a side bar of its own
        if want("seitenleiste") {
            let (w, h) = (960.0, 600.0);
            let mut a = fresh()?;
            let mut s = wall(&mut a, w, h, 0)?;
            s.bar(&mut a, Style::Arrows, 2.0, w, h);
            a.cfg.look_like(&crate::looks::design(7).unwrap());
            (a.cfg.side_form, a.cfg.side_tone, a.cfg.rows) = (Form::Tint, SideTone::Colourful, 11);
            let work = a.cfg.add_page(tr("Arbeit", "Work")).unwrap();
            let play = a.cfg.add_page(tr("Spiele", "Games")).unwrap();
            let g = &mut a.cfg.pins[0];
            let rest = g.items.split_off(9);
            g.pages = vec![work];
            a.cfg.pins.push(Group { items: rest.into_iter().take(9).collect(), pages: vec![play], ..Default::default() });
            let own = |v: &[&str]| Some(v.iter().map(|t| side(t)).collect::<Vec<_>>());
            a.cfg.pages[0].side = own(&["known:documents", "known:downloads", "known:network", "-", "known:explorer", "known:terminal", "known:settings"]);
            let mut v = own(&["known:videos", "known:music", "known:pictures", "-"]).unwrap();
            for (glyph, name) in [("\u{E7FC}", "Controller"), ("\u{E95F}", "Headset"), ("\u{E93E}", "Stream")] {
                v.push(Side { target: format!("demo!{name}"), name: name.into(), glyph: glyph.into(), ..Default::default() });
            }
            a.cfg.pages[1].side = Some(v);
            let mut x = 60.0;
            for p in [work, play] {
                a.menu.page = p;
                let mut m = a.demo_menu(700.0)?;
                s.put(&mut m, x, h - 54.0 - a.menu.hgt, 8.0, a.border(), a.cfg.glass);
                x = w - 60.0 - a.menu.w;
            }
            s.save(&name("seitenleiste"))?;
        }

        // ready designs side by side
        if want("designs") {
            let (w, h, z) = (1240.0, 380.0, 0.56);
            let mut a = fresh()?;
            let mut s = wall(&mut a, w, h, 3)?;
            let mut x = 24.0;
            for n in [1, 3, 5, 6, 8, 10] {
                let mut a = fresh()?;
                a.cfg.pins[0].items.truncate(9);
                a.cfg.rows = 13;
                a.cfg.look_like(&crate::looks::design(n).unwrap());
                if n < 6 {
                    a.cfg.widgets = vec![Widget::Clock, Widget::System];
                }
                if a.cfg.wallpaper {
                    let v = symbol::glow(400, 620, 0x27507A, &[(0.15, 0.95, 0.8, 0xE8834A), (0.9, 0.15, 0.8, 0x35B3A2), (0.75, 1.0, 0.6, 0xF2C04E), (0.35, 0.1, 0.5, 0x5B7BD0)]);
                    let i = crate::looks::apply(symbol::Img::new(400, 620, v), a.cfg.effect);
                    a.texture_range = crate::looks::range(&i);
                    a.texture = Some(std::sync::Arc::new(i));
                }
                a.mtheme = ui::Theme::menu(&a.cfg);
                let mut m = a.picture_of_menu(Z * z, 560.0).ok_or("menu")?;
                let mw = a.menu.w * z;
                s.put(&mut m, x, (h - a.menu.hgt * z) / 2.0 - 6.0, radius(&a) * z, a.border(), a.cfg.glass);
                x += mw + (w - 48.0 - 6.0 * mw) / 5.0;
            }
            s.save(&name("designs"))?;
        }

        // searching
        if want("suche") {
        let mut a = fresh()?;
        a.cfg.pins[0].items.truncate(12);
        a.menu.q.insert("au");
        a.cfg.find_files = false;
        a.cfg.rows = 11;
        let mut m = a.demo_menu(640.0)?;
        a.menu.active = a.find_cell(|c| matches!(c.what, What::Hit(_)));
        a.draw_menu(&m, false);
        let (w, h) = (960.0, 560.0);
        let mut s = wall(&mut a, w, h, 2)?;
        s.bar(&mut a, Style::Arrows, 2.0, w, h);
        s.put(&mut m, (w - a.menu.w) / 2.0, h - 54.0 - a.menu.hgt, 8.0, a.border(), a.cfg.glass);
        s.save(&name("suche"))?;
        }

        // what else the search finds: open windows, units, programs to install
        if want("finden") {
            let mut a = fresh()?;
            let (w, h) = (1240.0, 460.0);
            let mut s = wall(&mut a, w, h, 1)?;
            for (i, q) in ["gallery", "5 km in mi", "krita"].into_iter().enumerate() {
                let mut a = fresh()?;
                a.cfg.accent = Some([0xF3A552, 0x5FCE9A, 0x6AA9F0][i]);
                a.cfg.rows = 9;
                a.cfg.side.clear();
                a.cfg.find_files = false;
                a.cfg.find_install = true;
                if i == 0 {
                    let icon = |n: &str| format!("demo!{n}");
                    a.windows = [(tr("Gimbo Gallery – Sommer am See", "Gimbo Gallery – Summer at the lake"), "Gimbo Gallery"), (tr("Gimbo Gallery – Reise 2026", "Gimbo Gallery – Trip 2026"), "Gimbo Gallery")]
                        .into_iter()
                        .map(|(t, n)| crate::opened::Window { h: 1, pid: 1, title: t.into(), icon: icon(n), key: util::fold(t), name: util::fold(n), tail: String::new() })
                        .collect();
                }
                if i == 2 {
                    a.store.put(q, vec![crate::winget::Pack { name: "Krita".into(), id: "KDE.Krita".into() }]);
                }
                a.menu.q.insert(q);
                let mut m = a.demo_menu(h - 60.0)?;
                a.menu.active = a.find_cell(|c| matches!(c.what, What::Hit(_)));
                a.draw_menu(&m, false);
                let gap = (w - 3.0 * a.menu.w) / 4.0;
                s.put(&mut m, gap + i as f32 * (a.menu.w + gap), (h - a.menu.hgt) / 2.0, 8.0, a.border(), a.cfg.glass);
            }
            s.save(&name("finden"))?;
        }

        // the side bar with more in it than there is room for
        if want("leiste") {
            let mut a = fresh()?;
            a.cfg.pins[0].items.truncate(18);
            a.cfg.rows = 7;
            a.cfg.icon = 36;
            a.cfg.layout = Layout::Grid;
            a.cfg.side = ["downloads", "pictures", "documents", "music", "videos", "desktop", "explorer", "terminal", "network", "computer", "control", "settings"].map(|n| side(&format!("known:{n}"))).to_vec();
            let mut m = a.demo_menu(700.0)?;
            let more = a.find_cell(|c| matches!(c.what, What::Rest(_))).ok_or("rest")?;
            a.menu.active = Some(more);
            a.draw_menu(&m, false);
            let (w, h) = (960.0, a.menu.hgt + 100.0);
            let mut s = wall(&mut a, w, h, 2)?;
            s.bar(&mut a, Style::Hex, 2.0, w, h);
            let (x, y) = (w / 2.0 - 100.0 - a.menu.w / 2.0, h - 54.0 - a.menu.hgt);
            s.put(&mut m, x, y, 8.0, a.border(), a.cfg.glass);
            let Spot::Cell(i) = more else { return Err("rest".into()) };
            a.act_cell(i, false);
            a.popup.scale = Z;
            a.popup.hgt = a.popup.full;
            let mut p = Surface::new((a.popup.w * Z).round() as i32, (a.popup.hgt * Z).round() as i32).ok_or("surface")?;
            a.draw_popup(&p);
            let r = a.spot_rect(more);
            s.put(&mut p, x + a.menu.w - 4.0, (y + r.y).min(h - 60.0 - a.popup.hgt), 8.0, a.border(), Glass::Solid);
            s.save(&name("leiste"))?;
        }

        // the side bar in five ways, the last one put together by hand
        if want("stile") {
            let mut a = fresh()?;
            let (w, h) = (1240.0, 500.0);
            let mut s = wall(&mut a, w, h, 0)?;
            let z = 0.62;
            let mut x = 20.0;
            for i in 0..5 {
                let mut a = fresh()?;
                a.cfg.pins[0].items.truncate(13);
                a.cfg.rows = 13;
                (a.cfg.side_form, a.cfg.side_tone) = [(Form::Plain, SideTone::Accent), (Form::Plain, SideTone::Colourful), (Form::Tint, SideTone::Colourful), (Form::Tile, SideTone::Colourful), (Form::Circle, SideTone::Colourful)][i];
                a.cfg.color = Some([0x1E1F24, 0x16233A, 0x24202E, 0x14231F, 0x2A1E22][i]);
                a.cfg.side_place = [SidePlace::End, SidePlace::Middle, SidePlace::End, SidePlace::Start, SidePlace::End][i];
                if i == 4 {
                    let one = |t: &str, name: &str, g: char, c: u32, f: Form| Side { target: format!("known:{t}"), name: name.into(), glyph: g.into(), color: Some(c), form: Some(f), ..Default::default() };
                    a.cfg.side_names = true;
                    a.cfg.side = vec![
                        one("documents", tr("Arbeit", "Work"), '\u{E943}', 0x4CC2FF, Form::Tile),
                        one("pictures", tr("Reise", "Trips"), '\u{E709}', 0xFFD257, Form::Circle),
                        one("music", tr("Musik", "Music"), '\u{E7F6}', 0xFF7A90, Form::Circle),
                        side("-"),
                        one("downloads", tr("Neues", "New"), '\u{EB51}', 0x6CCB5F, Form::Tint),
                        one("network", tr("Zuhause", "Home"), '\u{E80F}', 0xF5A550, Form::Tint),
                        side("-"),
                        side("known:settings"),
                    ];
                }
                a.mtheme = ui::Theme::menu(&a.cfg);
                let mut m = a.picture_of_menu(Z * z, 660.0).ok_or("menu")?;
                s.put(&mut m, x, (h - a.menu.hgt * z) / 2.0, radius(&a) * z, a.border(), a.cfg.glass);
                x += a.menu.w * z + 16.0;
            }
            s.save(&name("stile"))?;
        }

        // the same menu with as little in it as wanted
        if want("teile") {
            let mut a = fresh()?;
            let (w, h) = (1290.0, 560.0);
            let mut s = wall(&mut a, w, h, 0)?;
            let mut x = 34.0;
            for i in 0..3 {
                let mut a = fresh()?;
                a.cfg.rows = 9;
                a.cfg.pins[0].items.truncate(if i == 0 { 10 } else { 9 });
                match i {
                    0 => {
                        (a.cfg.all_button, a.cfg.power_button, a.cfg.side_bar) = (false, false, false);
                        a.cfg.search_box = SearchBox::Typing;
                    }
                    1 => {
                        (a.cfg.all_button, a.cfg.row_gap, a.cfg.width) = (false, 8, 115);
                    }
                    _ => {
                        a.cfg.layout = Layout::Grid;
                        a.cfg.pins[0].items = a.apps.iter().take(15).map(|p| Pin { target: p.target.clone(), ..Default::default() }).collect();
                        (a.cfg.columns, a.cfg.icon) = (5, 32);
                        a.cfg.width = 90;
                        (a.cfg.all_button, a.cfg.power_button, a.cfg.show_user, a.cfg.side_bar) = (false, false, false, false);
                    }
                }
                let mut m = a.demo_menu(520.0)?;
                s.put(&mut m, x, (h - a.menu.hgt) / 2.0, radius(&a), a.border(), a.cfg.glass);
                x += a.menu.w + 30.0;
            }
            s.save(&name("teile"))?;
        }

        // choosing the sign of an entry
        if want("sammlung") {
            let mut a = fresh()?;
            (a.cfg.side_form, a.cfg.side_tone) = (Form::Tint, SideTone::Colourful);
            a.cfg.pins[0].items.truncate(12);
            let e = &mut a.cfg.side[2];
            (e.name, e.glyph, e.color, e.form) = (tr("Projekte", "Projects").into(), "\u{E943}".into(), Some(0x4CC2FF), Some(Form::Tile));
            a.mtheme = ui::Theme::menu(&a.cfg);
            a.theme = ui::Theme::from(&a.cfg);
            a.open_entry(2);
            // (once to know where it is, once more there)
            a.picture_of_page(3, 1064.0, 900.0, Z).ok_or("page")?;
            let mut s = a.picture_again().ok_or("page")?;
            let (w, h) = (s.w as u32, s.h as u32);
            save_png(&name("sammlung"), w, h, s.px()).map_err(|e| e.to_string())?;
        }

        // an entry that always starts as administrator
        if want("adminstart") {
            let mut a = fresh()?;
            a.cfg.pins[0].items.truncate(12);
            let i = a.cfg.side.iter().position(|s| s.target == "known:terminal").ok_or("terminal")?;
            a.cfg.side[i].admin = true;
            a.theme = ui::Theme::from(&a.cfg);
            a.open_entry(i);
            a.picture_of_page(3, 1064.0, 721.0, Z).ok_or("page")?;
            let mut s = a.picture_again().ok_or("page")?;
            let (w, h) = (s.w as u32, s.h as u32);
            save_png(&name("adminstart"), w, h, s.px()).map_err(|e| e.to_string())?;
        }

        // further down in the settings
        for (n, page, label) in [("knoepfe", 0, ("Knopf „Alle Programme“", "Button “All programs”")), ("ausgeblendet", 0, ("Häufig verwendete zeigen", "Show most used")), ("treffer", 4, ("Höchstens so viele Programme", "At most this many programs")), ("einaus", 5, ("Mausrad ändert die Lautstärke", "The wheel changes the volume"))] {
            if want(n) {
                let mut a = fresh()?;
                a.cfg.pins[0].items.truncate(12);
                a.cfg.hidden = a.apps.iter().rev().take(2).map(|p| p.target.clone()).collect();
                (a.cfg.wheel_volume, a.cfg.hover_open, a.cfg.power_ask) = (true, true, true);
                a.cfg.power_hide = vec![PowerDo::Hibernate, PowerDo::SignOut];
                a.mtheme = ui::Theme::menu(&a.cfg);
                a.theme = ui::Theme::from(&a.cfg);
                a.picture_of_page(page, 1064.0, 721.0, Z).ok_or("page")?;
                // (the language is known only now)
                a.scroll_to(tr(label.0, label.1)).ok_or(label.0)?;
                let mut s = a.picture_again().ok_or("page")?;
                let (w, h) = (s.w as u32, s.h as u32);
                save_png(&name(n), w, h, s.px()).map_err(|e| e.to_string())?;
            }
        }

        // own designs, and two that take turns
        if want("eigene") {
            use crate::designs::Look;
            let mut a = fresh()?;
            a.cfg.pins[0].items.truncate(12);
            a.cfg.rows = 9;
            let plain = a.cfg.clone();
            for (n, ready, l, s) in [(tr("Arbeit", "Work"), 8, Layout::Columns, Style::Tiles), (tr("Abend", "Evening"), 5, Layout::Slim, Style::Spark), (tr("Spielen", "Gaming"), 7, Layout::Grid, Style::Hex)] {
                let mut c = plain.clone();
                c.look_like(&crate::looks::design(ready).ok_or("design")?);
                (c.layout, c.button_style, c.mode) = (l, s, if ready == 8 { Mode::Light } else { Mode::Dark });
                a.cfg.keep_design(n, Look::of(&c));
            }
            let ids: Vec<u32> = a.cfg.designs.iter().map(|d| d.id).collect();
            (a.cfg.day_night, a.cfg.day, a.cfg.night) = (DayNight::Hours, ids[0], ids[1]);
            a.cfg.designs[0].look.clone().put(&mut a.cfg);
            a.mtheme = ui::Theme::menu(&a.cfg);
            a.theme = ui::Theme::from(&a.cfg);
            a.picture_of_page(1, 1064.0, 721.0, Z).ok_or("page")?;
            a.scroll_to(&format!("{}: {}", tr("Jetziges Aussehen merken", "Keep the present look"), tr("Merken", "Keep"))).ok_or("row")?;
            let mut s = a.picture_again().ok_or("page")?;
            let (w, h) = (s.w as u32, s.h as u32);
            save_png(&name("eigene"), w, h, s.px()).map_err(|e| e.to_string())?;
        }

        // with one of the contrast themes of Windows
        if want("kontrast") {
            ui::CONTRAST.store(2, std::sync::atomic::Ordering::Relaxed);
            let mut a = fresh()?;
            a.cfg.pins[0].items.truncate(12);
            let mut m = a.demo_menu(700.0)?;
            a.menu.active = a.find_cell(|c| matches!(&c.what, What::App(..))).map(|s| if let Spot::Cell(i) = s { Spot::Cell(i + 2) } else { s });
            a.draw_menu(&m, false);
            let mut p = a.picture_of_page(0, 740.0, 560.0, Z).ok_or("page")?;
            let (w, h) = (1240.0, 620.0);
            let mut s = wall(&mut a, w, h, 0)?;
            s.put(&mut p, w - 780.0, 30.0, 8.0, a.border(), Glass::Solid);
            s.put(&mut m, 40.0 + (380.0 - a.menu.w) / 2.0, (h - a.menu.hgt) / 2.0, 8.0, a.border(), Glass::Solid);
            s.save(&name("kontrast"))?;
            ui::CONTRAST.store(1, std::sync::atomic::Ordering::Relaxed);
        }

        // settings: every page, for checking; the README uses some
        for i in (0..crate::settings::pages().len()).filter(|i| want(&format!("einstellungen-{}", i + 1))) {
            let mut a = fresh()?;
            a.cfg.pins[0].items.truncate(12);
            a.mtheme = ui::Theme::menu(&a.cfg);
            a.theme = ui::Theme::from(&a.cfg);
            a.menu.view = View::Home;
            a.cfg.hotkeys = vec![Hotkey { target: a.cfg.pins[0].items[4].target.clone(), keys: "Ctrl+Alt+G".into() }, Hotkey { target: a.cfg.pins[0].items[1].target.clone(), keys: "Ctrl+Shift+M".into() }];
            let mut s = a.picture_of_page(i, 1064.0, 721.0, Z).ok_or("page")?;
            let (w, h) = (s.w as u32, s.h as u32);
            save_png(&name(&format!("einstellungen-{}", i + 1)), w, h, s.px()).map_err(|e| e.to_string())?;
        }

        // what the check in the settings says
        if want("selbsttest") {
            use crate::health::{Check, Entry, Key, Saves};
            let mut a = fresh()?;
            a.theme = ui::Theme::from(&a.cfg);
            let old = a.cfg.pins[0].items[6].target.clone();
            a.set.checks = Some(vec![Check::Key(Key::Good), Check::Button(Some((2, 2))), Check::Start(crate::settings::Auto::On, true), Check::Saves(Saves::Good), Check::Programs(214, true), Check::Pins(vec![old], 0), Check::Folders(Some((3, Vec::new(), 0))), Check::Explorer(Entry::Off), Check::Glass(true, true)]);
            let (w, h) = (1064.0, 760.0);
            let mut s = a.picture_of_page(7, w, h, Z).ok_or("page")?;
            // (down to the end, without the group below)
            a.set.at = (a.set.full - h - 96.0).max(0.0);
            a.draw_set(&s);
            let (w, h) = (s.w as u32, s.h as u32);
            save_png(&name("selbsttest"), w, h, s.px()).map_err(|e| e.to_string())?;
        }

        // the symbols of the start button in their three states
        if want("symbole") {
        let mut a = fresh()?;
        let (w, h) = (1240.0, 300.0);
        let mut s = wall(&mut a, w, h, 0)?;
        let styles: Vec<Style> = symbol::STYLES.into_iter().filter(|s| *s != Style::Image).collect();
        let cols = styles.len().div_ceil(2);
        let step = (w - 60.0) / cols as f32;
        let mut p = Surface::new(((w - 60.0) * Z) as i32, (236.0 * Z) as i32).ok_or("surface")?;
        a.gfx.begin(&p, Z, false);
        a.gfx.clear(hex(0x1A1B20).a(0.8));
        for (n, st) in styles.iter().enumerate() {
            let (i, y) = (n % cols, (n / cols) as f32 * 106.0);
            for (k, t) in [0.0, 1.0, 2.0].into_iter().enumerate() {
                let r = rc(i as f32 * step + step / 2.0 - 60.0 + k as f32 * 40.0, y + 24.0, 40.0, 40.0);
                if k > 0 {
                    a.gfx.round(r.inset(2.0, 2.0), 5.0, hex(0xFFFFFF).a(if k == 1 { 0.10 } else { 0.06 }));
                }
                let im = symbol::render(*st, t, (24.0 * Z) as u32, if *st == Style::Split { symbol::GOLD } else if n % 2 == 0 { 0xFFFFFF } else { 0xF3A552 });
                a.gfx.image(&im, rc(r.x + 8.0, r.y + 8.0, 24.0, 24.0), 1.0);
            }
            a.gfx.text(crate::settings::style_name(*st), rc(i as f32 * step, y + 76.0, step, 22.0), f(12.5), hex(0xFFFFFF).a(0.85), Al::C);
        }
        a.gfx.end();
        s.put(&mut p, 30.0, 30.0, 10.0, 0xFF50535C, Glass::Acrylic);
        s.save(&name("symbole"))?;
        }
    }
    Ok(())
}
