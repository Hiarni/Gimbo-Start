//! Icons of programs, files and folders, fetched on worker threads. The menu asks with `get`; what
//! is not there yet arrives later with a message to the window. Those of the programs are fetched
//! ahead (`ahead`), so the menu opens with them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};

use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::Interface;

use crate::apps;
use crate::symbol::Img;
use crate::util;

type Key = (String, u32);

#[derive(Default)]
struct Queue {
    todo: VecDeque<Key>,
    /// not to be seen yet: only when nothing else is to do
    ahead: VecDeque<Key>,
    workers: usize,
    idle: usize,
    done: Vec<(Key, Got)>,
    quit: bool,
}

enum Got {
    Icon(Img),
    Nothing,
    /// what the shortcut leads to is not there (yet): only an icon for the meantime
    Stand(Option<Img>),
    /// the same, fetched ahead: nobody needs one yet
    Later,
    /// the shortcut leads into the network: a matter for the other queue
    Far,
}

pub struct Icons {
    have: HashMap<Key, Option<Arc<Img>>>,
    asked: HashSet<Key>,
    /// those of them somebody waits for
    wanted: HashSet<Key>,
    /// may have changed: shown until the new one is there
    old: HashSet<Key>,
    /// could not be renewed: the network is away. Asked for again once the menu was closed
    kept: HashSet<Key>,
    /// sizes the menu is drawn with (see `noting`)
    sizes: HashSet<u32>,
    pub noting: bool,
    /// one queue for this PC, one for the network, which may keep a worker waiting
    q: [Arc<(Mutex<Queue>, Condvar)>; 2],
    hwnd: isize,
    msg: u32,
}

impl Icons {
    pub fn new(hwnd: HWND, msg: u32) -> Icons {
        Icons { have: HashMap::new(), asked: HashSet::new(), wanted: HashSet::new(), old: HashSet::new(), kept: HashSet::new(), sizes: HashSet::new(), noting: false, q: Default::default(), hwnd: hwnd.0 as isize, msg }
    }

    /// The icon at `px` pixels, or None while it is on its way (or there is none).
    pub fn get(&mut self, target: &str, px: u32) -> Option<Arc<Img>> {
        let k = (target.to_string(), px);
        if self.noting {
            self.sizes.insert(px);
        }
        if let Some(i) = self.have.get(&k).cloned() {
            if self.old.contains(&k) || self.asked.contains(&k) {
                self.ask(k, false);
            }
            return i;
        }
        if self.hwnd == 0 {
            // pictures of the README: the next larger size that was put in
            let best = self.have.iter().filter(|(k, _)| k.0 == target && k.1 >= px).min_by_key(|(k, _)| k.1);
            return best.and_then(|(_, i)| i.clone());
        }
        self.ask(k, false);
        None
    }

    fn ask(&mut self, k: Key, ahead: bool) {
        let n = far(&k.0) as usize;
        self.ask_in(k, ahead, n);
    }
    fn ask_in(&mut self, k: Key, ahead: bool, n: usize) {
        self.old.remove(&k);
        if !ahead {
            self.wanted.insert(k.clone());
        }
        let new = self.asked.insert(k.clone());
        let mut g = self.q[n].0.lock().unwrap();
        if ahead {
            if !new {
                return;
            }
            g.ahead.push_back(k);
        } else {
            if !new {
                // on its way, but wanted now
                let Some(i) = g.ahead.iter().position(|a| *a == k) else { return };
                g.ahead.remove(i);
            }
            g.todo.push_back(k);
        }
        // one is enough for what nobody waits for
        let more = g.workers == 0 || n == 0 && g.workers < WORKERS && g.idle < g.todo.len();
        g.workers += more as usize;
        drop(g);
        self.q[n].1.notify_one();
        if more {
            self.start(n);
        }
    }

    /// Fetches icons before they are asked for. Not over the network: that is not to be woken up for it.
    pub fn ahead<'a>(&mut self, targets: impl Iterator<Item = &'a str>, px: u32) {
        if self.hwnd == 0 {
            return;
        }
        self.sizes.insert(px);
        for t in targets {
            let k = (t.to_string(), px);
            if (!self.have.contains_key(&k) || self.old.contains(&k)) && !util::is_remote(&util::expand(t)) {
                self.ask(k, true);
            }
        }
    }

    /// There is none: asked for, and nothing came.
    pub fn missing(&self, target: &str, px: u32) -> bool {
        self.have.get(&(target.to_string(), px)).is_some_and(|i| i.is_none())
    }

    /// Puts a ready picture in (the README pictures).
    pub fn put(&mut self, target: &str, px: u32, i: Img) {
        self.have.insert((target.to_string(), px), Some(Arc::new(i)));
    }

    /// Takes over what the worker finished; true when something came that somebody waits for.
    pub fn collect(&mut self) -> bool {
        let done: Vec<_> = self.q.iter().flat_map(|q| std::mem::take(&mut q.0.lock().unwrap().done)).collect();
        self.take(done)
    }
    fn take(&mut self, done: Vec<(Key, Got)>) -> bool {
        let mut any = false;
        for (k, i) in done {
            self.asked.remove(&k);
            let wanted = self.wanted.remove(&k);
            match i {
                Got::Icon(i) => {
                    self.have.insert(k, Some(Arc::new(i)));
                }
                Got::Far => {
                    self.ask_in(k, false, 1);
                    continue;
                }
                Got::Stand(i) if wanted => {
                    if !self.have.get(&k).is_some_and(|i| i.is_some()) {
                        self.have.insert(k.clone(), i.map(Arc::new));
                    }
                    self.kept.insert(k);
                }
                Got::Later if wanted => {
                    self.ask(k, false);
                    continue;
                }
                Got::Nothing if wanted => {
                    // a computer that is off says nothing about the icon
                    if self.have.get(&k).is_some_and(|i| i.is_some()) && far(&k.0) {
                        self.kept.insert(k);
                    } else {
                        self.have.insert(k, None);
                    }
                }
                // nobody asked: looked for again when somebody does, and what is there stays until then
                _ => {
                    if self.have.contains_key(&k) {
                        self.kept.insert(k);
                    }
                }
            }
            any |= wanted;
        }
        any
    }

    /// The programs changed, and with them maybe their icons: fetched again when next asked for, and
    /// shown as they were until then.
    pub fn renew(&mut self) {
        self.old = self.have.keys().cloned().collect();
    }
    #[cfg(test)]
    pub fn is_old(&self, target: &str, px: u32) -> bool {
        self.old.contains(&(target.to_string(), px))
    }
    /// What had none may have one by now.
    pub fn again(&mut self) {
        self.have.retain(|_, i| i.is_some());
    }
    /// The menu gets another size.
    pub fn new_sizes(&mut self) {
        self.sizes.clear();
        for q in &self.q {
            for k in q.0.lock().unwrap().ahead.drain(..) {
                self.asked.remove(&k);
                if self.have.contains_key(&k) {
                    self.old.insert(k);
                }
            }
        }
    }
    /// Drops the sizes only the preview in the settings needed.
    pub fn drop_sizes(&mut self) {
        let s = &self.sizes;
        self.have.retain(|k, _| s.contains(&k.1));
        self.old.retain(|k| s.contains(&k.1));
    }
    /// Keeps the icons in use, drops those of files found by the search. What had none is asked
    /// again next time: the network may be there by then.
    pub fn trim(&mut self, keep: impl Fn(&str) -> bool) {
        self.have.retain(|k, i| i.is_some() && keep(&k.0));
        self.old.extend(self.kept.drain());
        let have = &self.have;
        self.old.retain(|k| have.contains_key(k));
    }

    fn start(&mut self, n: usize) {
        let (q, h, msg) = (self.q[n].clone(), self.hwnd, self.msg);
        util::spawn_com("icons", move || {
            loop {
                let (k, ahead) = {
                    let mut g = q.0.lock().unwrap();
                    loop {
                        if g.quit {
                            return;
                        }
                        if let Some(k) = g.todo.pop_front() {
                            break (k, false);
                        }
                        // the others were only there for the crowd
                        if g.workers > 1 {
                            g.workers -= 1;
                            return;
                        }
                        if let Some(k) = g.ahead.pop_front() {
                            break (k, true);
                        }
                        g.idle += 1;
                        g = q.1.wait(g).unwrap();
                        g.idle -= 1;
                    }
                };
                let i = fetch(&k.0, k.1, ahead, n == 1);
                let tell = {
                    let mut g = q.0.lock().unwrap();
                    g.done.push((k, i));
                    // one message for all that wait, not one per icon
                    g.done.len() == 1 || g.todo.is_empty() && g.ahead.is_empty()
                };
                if tell {
                    unsafe {
                        let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(0), LPARAM(0));
                    }
                }
            }
        });
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        for q in &self.q {
            q.0.lock().unwrap().quit = true;
            q.1.notify_all();
        }
    }
}

/// The key for an icon somebody chose: of a picture itself, not of its kind of file.
pub fn own(file: &str) -> String {
    let e = file.rsplit('.').next().unwrap_or_default().to_lowercase();
    if ["png", "jpg", "jpeg", "bmp"].contains(&e.as_str()) { format!("{PICTURE}{file}") } else { file.into() }
}
/// Does the key lead into the network?
fn far(key: &str) -> bool {
    util::is_remote(&util::expand(key.strip_prefix(PICTURE).unwrap_or(key)))
}
/// `net`: on the thread that may wait for the network.
fn fetch(target: &str, px: u32, ahead: bool, net: bool) -> Got {
    match leads(target, net) {
        Leads::On => load(target, px).map_or(Got::Nothing, Got::Icon),
        _ if ahead => Got::Later,
        Leads::Nowhere => Got::Stand(load(target, px)),
        Leads::Far => Got::Far,
    }
}
#[derive(PartialEq, Debug)]
enum Leads {
    On,
    Nowhere,
    Far,
}
/// Is there what a shortcut leads to? (Without it the shell gives the icon of an empty sheet.)
fn leads(target: &str, net: bool) -> Leads {
    if !target.to_ascii_lowercase().ends_with(".lnk") {
        return Leads::On;
    }
    // (those that lead to no file, but into the shell, are asked as usual)
    let Some(t) = apps::resolve(target) else { return Leads::On };
    let t = util::expand(&t);
    if !net && util::is_remote(&t) {
        return Leads::Far;
    }
    match std::fs::metadata(&t) {
        Err(e) if e.kind() != std::io::ErrorKind::PermissionDenied => Leads::Nowhere,
        _ => Leads::On,
    }
}
const PICTURE: &str = "picture|";
/// Most of the time goes into waiting for the shell: several at once take a third of it.
const WORKERS: usize = 4;

pub fn load(target: &str, px: u32) -> Option<Img> {
    if let Some(p) = target.strip_prefix(PICTURE) {
        let i = crate::gfx::load_picture(p, 512)?;
        // on a square: whatever its shape, all of it is seen
        let n = i.w.max(i.h);
        let (x, y) = (((n - i.w) / 2) as usize, ((n - i.h) / 2) as usize);
        let mut q = vec![0u32; (n * n) as usize];
        for (l, line) in i.px.chunks_exact(i.w as usize).enumerate() {
            let at = (y + l) * n as usize + x;
            q[at..at + line.len()].copy_from_slice(line);
        }
        return Some(crate::symbol::from_picture(&Img::new(n, n, q), 0, px));
    }
    unsafe {
        let i = apps::item(&apps::shell_name(target)).ok()?;
        let f: IShellItemImageFactory = i.cast().ok()?;
        let b = f.GetImage(SIZE { cx: px as i32, cy: px as i32 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let r = from_hbitmap(b);
        let _ = DeleteObject(b.into());
        let r = r?;
        Some(if r.w == px && r.h == px { r } else { crate::symbol::from_picture(&r, 0, px) })
    }
}

/// 32-bit bitmap to premultiplied pixels, whichever way round it is stored.
unsafe fn from_hbitmap(b: HBITMAP) -> Option<Img> {
    unsafe {
        let mut m = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as *mut _)) == 0 {
            return None;
        }
        let (w, h) = (m.bmWidth, m.bmHeight.abs());
        if w <= 0 || h <= 0 || w > 1024 || h > 1024 {
            return None;
        }
        let mut px = vec![0u32; (w * h) as usize];
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 {
            return None;
        }
        fix_alpha(&mut px);
        Some(Img::new(w as u32, h as u32, px))
    }
}

/// Icons come without alpha, with straight or with premultiplied alpha.
fn fix_alpha(px: &mut [u32]) {
    if px.iter().all(|c| c >> 24 == 0) {
        px.iter_mut().for_each(|c| *c |= 0xFF00_0000);
        return;
    }
    let straight = px.iter().any(|c| {
        let a = c >> 24;
        (c >> 16 & 255) > a || (c >> 8 & 255) > a || (c & 255) > a
    });
    if straight {
        for c in px {
            *c = crate::symbol::premul(*c & 0xFF_FFFF, (*c >> 24) as f32 / 255.0);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn alpha_kinds() {
        let mut v = [0x00112233u32, 0x00445566];
        super::fix_alpha(&mut v);
        assert_eq!(v, [0xFF112233, 0xFF445566]);
        let mut v = [0x80FFFFFFu32];
        super::fix_alpha(&mut v);
        assert_eq!(v, [0x80808080]);
        let mut v = [0x80404040u32, 0];
        super::fix_alpha(&mut v);
        assert_eq!(v, [0x80404040, 0]);
    }
    #[test]
    fn icon_of_explorer() {
        std::thread::spawn(|| unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
            let i = super::load(r"C:\Windows\explorer.exe", 24).unwrap();
            assert_eq!((i.w, i.h), (24, 24));
            assert!(i.px.iter().any(|c| c >> 24 > 128));
        })
        .join()
        .unwrap();
    }
    /// Waits until all that was asked for is there.
    fn all(i: &mut super::Icons) {
        let t = std::time::Instant::now();
        while !i.asked.is_empty() {
            assert!(t.elapsed().as_secs() < 60);
            std::thread::sleep(std::time::Duration::from_millis(5));
            i.collect();
        }
    }
    #[test]
    fn several_at_once_ahead_and_renewed() {
        use super::*;
        // (a window that is not there: the message goes nowhere)
        let mut i = Icons::new(HWND(1 as *mut _), 0);
        let exe = |n: &str| format!(r"C:\Windows\{n}.exe");
        let names = ["explorer", "regedit", "notepad", "hh", "write", "winhlp32"].map(exe);
        i.ahead(names.iter().map(|n| n.as_str()), 24);
        assert!(i.q[0].0.lock().unwrap().workers == 1);
        // wanted now: in front of the others, by more than one, each of them once
        for n in &names[2..] {
            i.get(n, 24);
        }
        assert!(i.asked.len() == 6 && i.q[0].0.lock().unwrap().workers <= WORKERS);
        all(&mut i);
        assert!(names.iter().all(|n| i.have.contains_key(&(n.clone(), 24))));
        let first = i.get(&names[0], 24).unwrap();
        // renewed: the old one is shown meanwhile, and it is asked for once
        i.renew();
        assert!(Arc::ptr_eq(&i.get(&names[0], 24).unwrap(), &first) && i.asked.len() == 1);
        i.get(&names[0], 24);
        assert_eq!(i.asked.len(), 1);
        all(&mut i);
        assert!(!Arc::ptr_eq(&i.get(&names[0], 24).unwrap(), &first) && i.asked.is_empty());
        // one worker is left, and it still works
        let t = std::time::Instant::now();
        while i.q[0].0.lock().unwrap().workers > 1 {
            assert!(t.elapsed().as_secs() < 20);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        i.get(&names[0], 32);
        all(&mut i);
        assert!(i.get(&names[0], 32).is_some());
        // the settings close: what the menu uses stays
        i.drop_sizes();
        assert!(i.have.contains_key(&(names[0].clone(), 24)) && !i.have.contains_key(&(names[0].clone(), 32)));
        i.noting = true;
        i.get(&names[0], 32);
        i.noting = false;
        all(&mut i);
        i.drop_sizes();
        assert!(i.have.contains_key(&(names[0].clone(), 32)));
        // another size from now on: that of before goes
        i.new_sizes();
        i.noting = true;
        i.get(&names[0], 32);
        i.noting = false;
        i.drop_sizes();
        assert!(i.have.keys().all(|k| k.1 == 32));
    }
    #[test]
    fn what_was_fetched_ahead_in_vain_is_no_answer() {
        use super::*;
        let img = || Got::Icon(Img::new(1, 1, vec![0]));
        let mut i = Icons::new(HWND(1 as *mut _), 0);
        let nix = r"C:\gibt es nicht\x.exe";
        i.ahead([nix].into_iter(), 24);
        all(&mut i);
        assert!(!i.have.contains_key(&(nix.into(), 24)) && !i.missing(nix, 24));
        // asked for by somebody, it is one
        assert!(i.get(nix, 24).is_none());
        all(&mut i);
        assert!(i.missing(nix, 24));
        i.again();
        assert!(!i.missing(nix, 24));
        // only what somebody waits for is worth drawing
        let k = |n: &str| (n.to_string(), 24);
        assert!(!i.take(vec![(k("a"), img())]) && i.have.contains_key(&k("a")));
        i.wanted.insert(k("b"));
        assert!(i.take(vec![(k("b"), img())]));
        // wanted while it was fetched ahead and found nothing yet: fetched properly
        i.wanted.insert(k(nix));
        assert!(!i.take(vec![(k(nix), Got::Later)]) && i.asked.contains(&k(nix)));
        all(&mut i);
        assert!(i.missing(nix, 24));
    }
    /// A shortcut whose target is not there yet: its icon is one for the meantime, and never takes the
    /// place of a right one.
    #[test]
    fn a_shortcut_that_leads_nowhere_yet() {
        std::thread::spawn(|| {
            use super::*;
            use windows::Win32::System::Com::*;
            use windows::core::PCWSTR;
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
            let d = std::env::temp_dir().join(format!("gimbo-start-leads-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            let link = |name: &str, to: &str| {
                let p = d.join(name).to_string_lossy().into_owned();
                unsafe {
                    let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                    l.SetPath(PCWSTR(util::wide(to).as_ptr())).unwrap();
                    l.cast::<IPersistFile>().unwrap().Save(PCWSTR(util::wide(&p).as_ptr()), true).unwrap();
                }
                p
            };
            let (on, no) = (link("a.lnk", r"C:\Windows\explorer.exe"), link("b.lnk", r"C:\gibt es nicht\x.exe"));
            assert_eq!((leads(&on, false), leads(&no, false), leads("Fam!App", false)), (Leads::On, Leads::Nowhere, Leads::On));
            assert!(matches!(fetch(&no, 24, true, false), Got::Later) && matches!(fetch(&no, 24, false, false), Got::Stand(_)));
            let mut i = Icons::new(HWND(1 as *mut _), 0);
            let k = (no.clone(), 24);
            i.get(&no, 24);
            all(&mut i);
            i.trim(|_| true);
            assert!(i.old.contains(&k) || !i.have.contains_key(&k));
            let good = Arc::new(Img::new(1, 1, vec![0]));
            i.have.insert(k.clone(), Some(good.clone()));
            i.renew();
            i.get(&no, 24);
            all(&mut i);
            assert!(Arc::ptr_eq(i.have[&k].as_ref().unwrap(), &good) && !i.old.contains(&k));
            i.trim(|_| true);
            assert!(i.old.contains(&k));
            let _ = std::fs::remove_dir_all(&d);
        })
        .join()
        .unwrap();
    }
    #[test]
    fn a_shortcut_into_the_network_waits_there() {
        use super::*;
        let mut i = Icons::new(HWND(1 as *mut _), 0);
        // (nobody fetches: what waits stays as it is)
        i.q.iter().for_each(|q| q.0.lock().unwrap().workers = WORKERS);
        let k = (r"C:\a.lnk".to_string(), 24);
        i.get(&k.0, 24);
        i.q[0].0.lock().unwrap().todo.clear();
        assert!(!i.take(vec![(k.clone(), Got::Far)]));
        assert!(i.asked.contains(&k) && i.wanted.contains(&k) && i.q[0].0.lock().unwrap().todo.is_empty());
        assert_eq!(i.q[1].0.lock().unwrap().todo, [k]);
    }
    #[test]
    fn another_size_drops_what_waits_for_the_old_one() {
        use super::*;
        let mut i = Icons::new(HWND(1 as *mut _), 0);
        let names: Vec<String> = (0..50).map(|n| format!(r"C:\gibt es nicht\{n}.exe")).collect();
        // (nobody fetches: what waits stays as it is)
        i.q[0].0.lock().unwrap().workers = WORKERS;
        i.ahead(names.iter().map(|n| n.as_str()), 24);
        i.get(&names[3], 24);
        i.new_sizes();
        assert_eq!(i.asked.iter().collect::<Vec<_>>(), [&(names[3].clone(), 24)]);
        i.ahead(names.iter().map(|n| n.as_str()), 32);
        assert!(i.q[0].0.lock().unwrap().ahead.iter().all(|k| k.1 == 32) && i.asked.len() == 51);
    }
    #[test]
    fn a_computer_that_is_off_keeps_its_icon() {
        use super::*;
        for (n, stays) in [(r"\\gibt-es-nicht\x\a.exe", true), (r"picture|\\gibt-es-nicht\x\a.png", true), (r"C:\gibt es nicht\a.exe", false)] {
            let mut i = Icons::new(HWND(1 as *mut _), 0);
            let k = (n.to_string(), 24);
            i.have.insert(k.clone(), Some(Arc::new(Img::new(1, 1, vec![0]))));
            i.wanted.insert(k.clone());
            i.take(vec![(k.clone(), Got::Nothing)]);
            assert!(i.have[&k].is_some() == stays && i.old.is_empty());
            i.trim(|_| true);
            // tried again next time
            assert!(i.old.contains(&k) == stays && i.have.contains_key(&k) == stays);
        }
    }
    #[test]
    fn a_missing_icon_is_asked_for_again() {
        use super::*;
        let mut i = Icons::new(HWND::default(), 0);
        i.have.insert(("a".into(), 32), None);
        i.have.insert(("b".into(), 32), Some(Arc::new(Img::new(1, 1, vec![0]))));
        assert!(i.missing("a", 32) && !i.missing("b", 32) && !i.missing("c", 32));
        i.trim(|_| true);
        assert!(!i.have.contains_key(&("a".into(), 32)) && i.have.contains_key(&("b".into(), 32)));
    }
    #[test]
    fn an_own_picture_shows_itself() {
        std::thread::spawn(|| {
            unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED).unwrap() };
            let p = std::env::temp_dir().join(format!("gimbo-start-icon-{}.png", std::process::id()));
            // three times as high as wide: all of it, not a third
            crate::gfx::save_png(&p, 20, 60, &(0..1200).map(|i| if i < 600 { 0xFFFF0000 } else { 0xFF0000FF }).collect::<Vec<u32>>()).unwrap();
            let i = super::load(&super::own(&p.to_string_lossy()), 30).unwrap();
            assert_eq!((i.w, i.h, i.px[15 + 30 * 3], i.px[15 + 30 * 26], i.px[30 * 15]), (30, 30, 0xFFFF0000, 0xFF0000FF, 0));
            std::fs::remove_file(&p).unwrap();
        })
        .join()
        .unwrap();
        assert_eq!(super::own(r"C:\a.ico"), r"C:\a.ico");
    }
}
