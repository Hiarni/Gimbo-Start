//! Looks for things drawn over each other: every text, sign, picture and area of a window is
//! written down while it is drawn. Two of them lie apart or one inside the other, never across.

use crate::gfx::{Al, Rect, rc};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Text,
    Sign,
    Picture,
    Shape,
}
#[derive(Clone, Debug)]
pub struct Mark {
    pub what: What,
    pub r: Rect,
    /// before something cut it off
    pub whole: Rect,
    pub name: String,
}
#[derive(Default)]
pub struct Marks {
    pub on: bool,
    pub all: Vec<Mark>,
    pub clips: Vec<Rect>,
    /// a label floating over the rest follows: it may cover what it likes
    pub over: bool,
    /// texts that do not fit
    pub cut: Vec<String>,
}
fn both(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    rc(x, y, a.right().min(b.right()) - x, a.bottom().min(b.bottom()) - y)
}
fn inside(a: Rect, b: Rect) -> bool {
    const T: f32 = 1.1;
    a.x >= b.x - T && a.y >= b.y - T && a.right() <= b.right() + T && a.bottom() <= b.bottom() + T
}

/// The knob of a slider on its line, a dot at the corner of an icon.
fn meant(a: &Mark, b: &Mark) -> bool {
    let (l, k) = (a.whole, b.whole);
    let line = l.h == 4.0 && (k.w - k.h).abs() < 0.1 && k.w < 20.0 && (l.y + 2.0 - k.y - k.h / 2.0).abs() < 0.1;
    let dot = b.what == What::Shape && k.w == k.h && k.w <= 8.1 && matches!(a.what, What::Picture | What::Sign) && k.x + 4.0 > l.x + l.w / 2.0;
    line || dot
}

impl Marks {
    pub fn begin(&mut self) {
        self.all.clear();
        self.cut.clear();
        self.clips.clear();
        self.over = false;
    }
    fn push(&mut self, what: What, r: Rect, name: String) {
        if !self.on || self.over {
            return;
        }
        let whole = r;
        let r = self.clips.iter().fold(r, |r, c| both(r, *c));
        if r.w > 0.5 && r.h > 0.5 {
            self.all.push(Mark { what, r, whole, name });
        }
    }
    pub fn text(&mut self, s: &str, r: Rect, (w, h): (f32, f32), wrap: bool, al: Al) -> bool {
        if !self.on {
            return false;
        }
        if !wrap && w > r.w + 0.6 || wrap && h > r.h + 2.0 {
            self.cut.push(format!("{s:?} {w:.0}x{h:.0} in {:.0}x{:.0}", r.w, r.h));
        }
        let (w, h) = (w.min(r.w), if wrap { h.min(r.h) } else { h });
        let x = match al {
            Al::L => r.x,
            Al::C => r.x + (r.w - w) / 2.0,
            Al::R => r.right() - w,
        };
        let y = if wrap { r.y } else { r.y + (r.h - h) / 2.0 };
        // (the line is higher than its letters)
        self.push(What::Text, rc(x, y + 2.5, w, h - 5.0), format!("{s:.40}"));
        self.on
    }
    pub fn sign(&mut self, g: char, r: Rect, size: f32) -> bool {
        self.push(What::Sign, rc(r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0, size, size).inset(size * 0.08, size * 0.08), format!("{:X}", g as u32));
        self.on
    }
    pub fn picture(&mut self, r: Rect) -> bool {
        self.push(What::Picture, r, String::new());
        self.on
    }
    pub fn shape(&mut self, r: Rect, alpha: f32) -> bool {
        if alpha > 0.0 {
            self.push(What::Shape, r, String::new());
        }
        self.on
    }
    pub fn clashes(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (i, a) in self.all.iter().enumerate() {
            for b in &self.all[i + 1..] {
                let c = both(a.r, b.r);
                if c.w < 1.0 || c.h < 0.9 || meant(a, b) || meant(b, a) {
                    continue;
                }
                let solid = |m: &Mark| matches!(m.what, What::Text | What::Sign);
                // a text never lies on another one or on a sign; everything else may lie inside
                if solid(a) && solid(b) || !inside(a.r, b.r) && !inside(b.r, a.r) {
                    let s = |m: &Mark| format!("{:?} {} [{:.1} {:.1} {:.1} {:.1}]", m.what, m.name, m.r.x, m.r.y, m.r.right(), m.r.bottom());
                    out.push(format!("{} X {}", s(a), s(b)));
                }
            }
        }
        out
    }
}

mod tests {
    use crate::app::App;
    use crate::cfg::{at, *};
    use super::Marks;
    use crate::gfx::{Al, Surface, rc};
    use crate::menu::{Spot, View};
    use crate::ui::Field;
    use crate::{apps, util};
    use windows::Win32::Foundation::HWND;

    fn start() -> App {
        let mut a = App::new(HWND::default(), Loaded { cfg: Config::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        a.gfx.marks.borrow_mut().on = true;
        a
    }
    fn full(l: Layout) -> App {
        let mut a = start();
        let app = |n: &str, d: &str| apps::App { target: format!("{n}.lnk"), name: n.into(), key: util::fold(n), folder: d.into(), aumid: String::new(), also: Vec::new() };
        a.apps = (0..30).map(|i| app(&format!("Demo {i}"), if i % 7 == 3 { "Ordner" } else { "" })).collect();
        a.apps.push(app("Demo mit einem wirklich sehr langen Namen, der nirgends ganz hineinpasst", ""));
        a.ready = true;
        a.cfg.layout = l;
        for i in 0..18 {
            a.cfg.pin(&a.apps[i].target.clone());
        }
        a.cfg.pin(&a.apps[30].target.clone());
        a.cfg.into_folder(at(0, 5), at(0, 2), "Ordner");
        a.cfg.into_folder(at(0, 6), at(0, 2), "Ordner");
        a.windows = vec![crate::opened::window(11, 1, "Ein langer Titel eines offenen Fensters zum Prüfen - Demo 1".into(), "n.exe".into(), r"C:\demo 1.exe")];
        a
    }
    fn look(a: &mut App, what: &str, out: &mut Vec<String>) {
        let k = a.menu.scale;
        let s = Surface::new((a.menu.w * k).ceil() as i32, (a.menu.hgt * k).ceil() as i32).unwrap();
        a.draw_menu(&s, false);
        assert!(!a.gfx.marks.borrow().all.is_empty(), "{what}: nothing was written down");
        out.extend(a.gfx.marks.borrow().clashes().into_iter().map(|c| format!("{what}: {c}")));
    }
    fn report(name: &str, mut v: Vec<String>) {
        if let Some(d) = std::env::var_os("GIMBO_START_CLASHES") {
            std::fs::write(std::path::Path::new(&d).join(format!("{name}.txt")), v.join("\n")).unwrap();
        }
        let n = v.len();
        v.truncate(6);
        assert!(v.is_empty(), "{n} overlaps\n{}", v.join("\n"));
    }

    /// All of these at the same time: each on a thread and with a menu of its own.
    fn all_at_once<T: Copy + Send + Sync>(v: &[T], f: impl Fn(T) -> Vec<String> + Copy + Send + Sync) -> Vec<String> {
        std::thread::scope(|s| {
            let v: Vec<_> = v.iter().map(|x| s.spawn(move || f(*x))).collect();
            v.into_iter().flat_map(|t| t.join().unwrap()).collect()
        })
    }

    #[test]
    fn two_things_across_are_noticed() {
        let mut m = Marks { on: true, ..Default::default() };
        m.text("one", rc(0.0, 0.0, 100.0, 20.0), (60.0, 16.0), false, Al::L);
        m.text("two", rc(40.0, 0.0, 100.0, 20.0), (60.0, 16.0), false, Al::L);
        assert_eq!(m.clashes().len(), 1);
        // a bar over the end of a row, but not beside it or a text inside
        for (x, n) in [(96.0, 1), (101.0, 0)] {
            m.begin();
            m.shape(rc(0.0, 0.0, 100.0, 32.0), 1.0);
            m.shape(rc(x, 0.0, 5.0, 200.0), 1.0);
            m.text("one", rc(8.0, 6.0, 80.0, 20.0), (60.0, 16.0), false, Al::L);
            assert_eq!(m.clashes().len(), n, "{x}");
        }
    }

    #[test]
    fn nothing_lies_across_in_the_menu() {
        let v: Vec<(Layout, u32)> = Layout::ALL.iter().flat_map(|l| [(*l, 0), (*l, 4)]).collect();
        let out = all_at_once(&v, |(l, from)| {
            let mut out = Vec::new();
            for bits in from..from + 4 {
                let on = |b: u32| bits >> b & 1 == 1;
                let mut a = full(l);
                (a.menu.limit, a.menu.scale) = (if on(0) { 480.0 } else { 900.0 }, if on(1) { 1.5 } else { 1.0 });
                a.cfg.search_pos = if on(1) { SearchPos::Top } else { SearchPos::Bottom };
                a.cfg.side_names = on(1);
                (a.cfg.width, a.cfg.row_gap, a.cfg.icon, a.cfg.columns) = [(100, 0, 24, 6), (90, 0, 16, 4), (180, 20, 48, 8), (100, 0, 36, 5)][(bits >> 1) as usize];
                if on(0) {
                    a.cfg.side.extend((0..14).map(|i| side(&format!("C:\\Werkzeug {i}.exe"))));
                }
                if on(2) {
                    a.cfg.widgets = Widget::ALL.to_vec();
                    a.cfg.hub = Widget::ALL.to_vec();
                    a.cfg.note = "Eine längere Notiz, die in einer Zeile keinen Platz mehr hat und umbricht".into();
                    a.cfg.countdown = "24.12. Ein Fest mit langem Namen, der gekürzt wird".into();
                    a.menu.roots = vec!["C:\\".into(), "D:\\".into(), "E:\\".into()];
                    a.cfg.add_page("Arbeit");
                    a.cfg.add_page("Ein ziemlich langer Name");
                    a.cfg.most_used = true;
                    for i in 20..26 {
                        let t = a.apps[i].target.clone();
                        a.usage.hit(&t, util::unix_now());
                    }
                    a.new_version_there();
                    if on(0) {
                        // the longest there is takes its place
                        a.usage.later = Some(crate::later::Later::new(crate::cfg::PowerDo::Shutdown, crate::later::When::In(1439), crate::later::clock()));
                    }
                }
                for scene in 0..6 {
                    a.menu.view = if scene == 1 { View::All } else { View::Home };
                    a.menu.stack = (scene == 2).then_some(at(0, 2));
                    a.menu.q = if scene >= 3 { Field::with(["demo", "12*3", "ton"][scene - 3]) } else { Field::default() };
                    a.menu.active = None;
                    for p in &mut a.menu.panes {
                        p.at = 0.0;
                    }
                    a.build();
                    let what = format!("{l:?} {bits:03b} {scene}");
                    // every kind of entry once below the pointer, at the top and further down
                    for at in [0.0, 137.0] {
                        for p in &mut a.menu.panes {
                            p.at = f32::min(at, p.max());
                        }
                        a.menu.mouse = (-50.0, -50.0);
                        let mut kinds = Vec::new();
                        for i in 0..a.menu.cells.len() {
                            let c = &a.menu.cells[i];
                            let k = (c.kind, c.pane, std::mem::discriminant(&c.what), c.new, c.label.len() > 30);
                            let r = a.spot_rect(Spot::Cell(i));
                            let p = a.menu.panes[c.pane].r;
                            if kinds.contains(&k) || r.y < p.y || r.bottom() > p.bottom() {
                                continue;
                            }
                            kinds.push(k);
                            a.menu.active = Some(Spot::Cell(i));
                            look(&mut a, &format!("{what} {at} {k:?}"), &mut out);
                        }
                        // the pointer on the scroll bars: they are wider then
                        for p in 0..3 {
                            let r = a.menu.panes[p].r;
                            if r.w > 0.0 {
                                a.menu.mouse = (r.right() - 3.0, r.y + r.h / 3.0);
                                look(&mut a, &format!("{what} {at} bar {p}"), &mut out);
                            }
                        }
                        // a name and a note being written
                        for i in (0..a.menu.cells.len()).filter(|_| at == 0.0 && scene < 3) {
                            let c = &a.menu.cells[i];
                            if !matches!(c.what, crate::menu::What::Group(_) | crate::menu::What::Widget(Widget::Note)) {
                                continue;
                            }
                            a.menu.rename = Some((c.what.clone(), Field::with("Ein neuer Name, der ziemlich lang geworden ist")));
                            look(&mut a, &format!("{what} rename {i}"), &mut out);
                            a.menu.rename = None;
                        }
                        for s in [Spot::Power, Spot::All, Spot::User, Spot::More, Spot::Update] {
                            if a.spot_rect(s).w > 0.0 {
                                a.menu.active = Some(s);
                                look(&mut a, &format!("{what} {s:?}"), &mut out);
                            }
                        }
                    }
                }
            }
            out
        });
        report("menu", out);
    }

    /// The scroll bar can be pulled and turned, also where it stands beside its list.
    #[test]
    fn every_scroll_bar_moves_its_list() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        for l in Layout::ALL.iter().copied() {
            let mut a = full(l);
            a.menu.limit = 480.0;
            a.menu.view = View::All;
            if l == Layout::Tiles {
                a.cfg.columns = 3;
            }
            a.build();
            for p in 0..2 {
                let Some((track, thumb)) = a.bar_rect(p) else {
                    assert!(p == 1, "{l:?}");
                    continue;
                };
                let (x, y) = (track.x + 5.0, thumb.y + 4.0);
                a.menu_wheel(-1.0, x, y);
                assert!(a.menu.panes[p].at > 0.0, "{l:?} {p} wheel");
                a.menu_wheel(9.0, x, y);
                assert!(a.menu.panes[p].at == 0.0, "{l:?} {p}");
                a.menu_mouse(WM_LBUTTONDOWN, x, y);
                a.menu_mouse(WM_MOUSEMOVE, x, y + 500.0);
                assert!((a.menu.panes[p].at - a.menu.panes[p].max()).abs() < 0.5, "{l:?} {p} pulled");
                a.menu_mouse(WM_LBUTTONUP, x, y + 500.0);
                assert!(a.menu.bar.is_none() && !a.fx.iter().any(|f| matches!(f, crate::app::Fx::Go(_))), "{l:?} {p}");
            }
            assert!(l != Layout::Tiles || a.menu.panes[1].max() > 0.0, "the tiles scroll too");
        }
    }

    #[test]
    fn nothing_lies_across_in_the_settings() {
        let out = all_at_once(&[(1064.0f32, 721.0f32, 1.0f32), (720.0, 460.0, 1.5), (1500.0, 900.0, 1.25)], |(w, h, scale)| {
            let mut out = Vec::new();
            let mut a = start();
            (a.set.w, a.set.hgt, a.set.scale) = (w, h, scale);
            let s = Surface::new((w * scale) as i32, (h * scale) as i32).unwrap();
            a.cfg.hidden = vec!["C:\\weg.lnk".into()];
            (a.cfg.hover_open, a.cfg.side_tone) = (true, SideTone::Custom);
            a.cfg.side[1].icon = "C:\\ein sehr langer Name für ein Bild, das irgendwo auf der Platte liegt.png".into();
            a.cfg.side.push(side("C:\\Programme\\Ein Programm mit einem wirklich langen Namen.exe"));
            a.cfg.add_page("Ein ziemlich langer Name");
            a.cfg.widgets = Widget::ALL.to_vec();
            a.new_version_there();
            (a.cfg.day_night, a.cfg.day) = (DayNight::Hours, crate::designs::OWN);
            for n in ["Ein Design mit einem langen Namen, der nicht passt", "Zwei"] {
                a.cfg.keep_design(n, crate::designs::Look::of(&a.cfg));
            }
            a.cfg.row_gap = 3;
            (a.set.mine, a.set.drop) = (crate::designs::OWN, Some((crate::designs::OWN, std::time::Instant::now(), false)));
            a.usage.old_look = Some((Default::default(), true));
            let last = a.cfg.side.len() - 1;
            let own = a.cfg.pages[0].id;
            a.cfg.pages[0].side = Some(a.cfg.side[..2].to_vec());
            a.set.checks = Some(crate::health::every());
            for page in 0..12 {
                // the last ones are what the search finds
                a.set.find = if page > 8 { ["a", "menü menu", "symbol icon"][page - 9] } else { "" }.into();
                for open in [None, Some(0), Some(last)] {
                    if open.is_some() && page != 3 {
                        continue;
                    }
                    a.set.page = page.min(8);
                    a.set.open.clear();
                    a.set.bar = if open.is_none() { own } else { 0 };
                    if let Some(i) = open {
                        a.open_entry(i);
                    }
                    a.set.at = 0.0;
                    loop {
                        a.draw_set(&s);
                        let what = format!("{w} {page} {open:?} {}", a.set.at);
                        out.extend(a.gfx.marks.borrow().clashes().into_iter().map(|c| format!("{what}: {c}")));
                        // only the headline of a version may be shortened, it opens to its full text; and an
                        // own design's name on its card, which stands whole in the field below
                        out.extend(a.gfx.marks.borrow().cut.iter().filter(|c| page != 8 && !((page == 1 || page > 8) && c.contains("Ein Design mit einem") && c.contains(" in 112x"))).map(|c| format!("{what}: cut {c}")));
                        let max = (a.set.full - h).max(0.0);
                        if a.set.at >= max {
                            break;
                        }
                        a.set.at = (a.set.at + h - 120.0).min(max);
                    }
                }
            }
            out
        });
        report("settings", out);
    }
    /// How long things take: only by hand, in a release build, `-- --ignored how_fast --nocapture`.
    #[test]
    #[ignore]
    fn how_fast() {
        let time = |n: &str, rounds: u32, f: &mut dyn FnMut()| {
            let t = std::time::Instant::now();
            f();
            let first = t.elapsed();
            let t = std::time::Instant::now();
            (0..rounds).for_each(|_| f());
            println!("{n:<26} first {:>9.1} µs, then {:>9.1} µs", first.as_secs_f64() * 1e6, t.elapsed().as_secs_f64() * 1e6 / rounds as f64);
        };
        time("new app", 3, &mut || drop(start()));
        let app = |i: usize| {
            let n = format!("{} {i}", ["Visual Studio", "Editor", "Musik Player", "Rechner", "Kalender", "Foto Bearbeitung", "Systemsteuerung"][i % 7]);
            apps::App { target: format!("{n}.lnk"), key: util::fold(&n), name: n, folder: if i % 9 == 3 { format!("Ordner {}", i % 5) } else { String::new() }, aumid: String::new(), also: Vec::new() }
        };
        for &l in Layout::ALL.iter() {
            let mut a = full(l);
            a.apps = (0..400).map(app).collect();
            a.menu.scale = 1.5;
            a.menu.limit = 900.0;
            time(&format!("{l:?} build"), 50, &mut || a.build());
            let s = Surface::new((a.menu.w * 1.5).ceil() as i32, (a.menu.hgt * 1.5).ceil() as i32).unwrap();
            time(&format!("{l:?} draw"), 50, &mut || a.draw_menu(&s, false));
            a.menu.view = View::All;
            a.build();
            time(&format!("{l:?} all: build"), 50, &mut || a.build());
            time(&format!("{l:?} all: draw"), 50, &mut || a.draw_menu(&s, false));
            a.menu.view = View::Home;
            for q in ["e", "editor 12", "zzzz"] {
                a.menu.q = crate::ui::Field::with(q);
                time(&format!("{l:?} type {q}"), 20, &mut || a.typed());
            }
        }
        let mut a = full(Layout::Slim);
        (a.set.w, a.set.hgt, a.set.scale) = (1000.0, 700.0, 1.5);
        let s = Surface::new(1500, 1050).unwrap();
        for p in 0..9 {
            a.set.page = p;
            time(&format!("settings {p}"), 10, &mut || a.draw_set(&s));
        }
        a.finder.files.lock().unwrap().list = (0..150_000)
            .map(|i| {
                let n = format!("{} {} {i}.{}", ["Rechnung", "Urlaub am Meer", "IMG", "setup", "Protokoll der Sitzung"][i % 5], i / 7, ["pdf", "jpg", "docx"][i % 3]);
                crate::search::File { path: format!(r"C:\Users\x\Documents\Ordner {}\{n}", i % 90).into(), key: util::fold(&n), dir: false, size: 1, changed: i as u64 * 7919 % 100_003 }
            })
            .collect();
        for q in ["e", "re", "rechnung 12", "sitzung", "zzzz"] {
            time(&format!("files {q}"), 20, &mut || drop(a.finder.best(q, None, 12)));
        }
        let t = serde_json::to_vec(&a.cfg).unwrap();
        time("config read", 50, &mut || drop(serde_json::from_slice::<crate::cfg::Config>(&t).unwrap()));
        time("windows open", 20, &mut || drop(crate::opened::list()));
        time("programs of Windows", 1, &mut || drop(apps::scan()));
    }
    #[test]
    fn nothing_lies_across_in_the_small_menus() {
        let mut out = Vec::new();
        let mut a = full(Layout::Slim);
        a.build();
        for (n, p) in a.cfg.pins[0].items.iter_mut().enumerate().filter(|p| !p.1.is_folder()) {
            p.room = Some(crate::scene::zones()[n % 11].1.clone());
        }
        let n = a.menu.cells.len();
        for i in 0..n + 2 {
            if i < n {
                a.context(Some(Spot::Cell(i)), a.spot_rect(Spot::Cell(i)));
            } else {
                // the places to choose from, and what was kept
                let g = a.cfg.pins[0].items.iter().position(|p| !p.is_folder()).unwrap();
                a.room_menu(crate::cfg::at(0, g));
                if i > n {
                    let v = a.cfg.pins[0].items.iter().filter(|p| !p.is_folder()).enumerate().map(|(n, p)| (p.target.clone(), p.room.clone().filter(|_| n % 2 == 0))).collect();
                    *a.got_rooms.lock().unwrap() = Some(crate::scene::Kept::new(a.popup.asked, 0, v));
                    a.popup.shown = true;
                    a.rooms_came();
                    a.popup.shown = false;
                    assert!(a.popup.items.len() > 1);
                }
            }
            for low in [false, true] {
                a.popup.scale = 1.0;
                a.popup.hgt = if low { 200.0 } else { a.popup.full };
                a.popup.at = if low { 40.0 } else { 0.0 };
                a.popup.active = Some(1);
                let s = Surface::new(a.popup.w as i32, a.popup.hgt as i32).unwrap();
                a.draw_popup(&s);
                out.extend(a.gfx.marks.borrow().clashes().into_iter().map(|c| format!("{i} {low}: {c}")));
            }
        }
        a.usage.later = Some(crate::later::Later::new(crate::cfg::PowerDo::Hibernate, crate::later::When::In(1), crate::later::clock()));
        for hot in [None, Some(0), Some(2), Some(9)] {
            a.notice.failed = (hot == Some(9)).then(|| (crate::cfg::PowerDo::Hibernate, util::tr("Der PC war gesperrt.", "The PC was locked.").into()));
            let s = a.notice_picture(1.0, 60, hot).unwrap();
            a.draw_notice(&s);
            out.extend(a.gfx.marks.borrow().clashes().into_iter().map(|c| format!("notice: {c}")));
            out.extend(a.gfx.marks.borrow().cut.iter().map(|c| format!("notice: cut {c}")));
        }
        report("popup", out);
    }
}
