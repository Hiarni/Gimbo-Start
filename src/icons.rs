//! Icons of programs, files and folders, fetched on one worker thread. The menu asks with
//! `get`; what is not there yet arrives later with a message to the window.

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
    done: Vec<(Key, Option<Img>)>,
    quit: bool,
}

pub struct Icons {
    have: HashMap<Key, Option<Arc<Img>>>,
    asked: HashSet<Key>,
    /// one worker for this PC, one for the network, which may keep it waiting
    q: [Arc<(Mutex<Queue>, Condvar)>; 2],
    started: [bool; 2],
    hwnd: isize,
    msg: u32,
}

impl Icons {
    pub fn new(hwnd: HWND, msg: u32) -> Icons {
        Icons { have: HashMap::new(), asked: HashSet::new(), q: Default::default(), started: [false; 2], hwnd: hwnd.0 as isize, msg }
    }

    /// The icon at `px` pixels, or None while it is on its way (or there is none).
    pub fn get(&mut self, target: &str, px: u32) -> Option<Arc<Img>> {
        let k = (target.to_string(), px);
        if let Some(i) = self.have.get(&k) {
            return i.clone();
        }
        if self.hwnd == 0 {
            // pictures of the README: the next larger size that was put in
            let best = self.have.iter().filter(|(k, _)| k.0 == target && k.1 >= px).min_by_key(|(k, _)| k.1);
            return best.and_then(|(_, i)| i.clone());
        }
        if self.asked.insert(k.clone()) {
            let n = util::is_remote(&util::expand(target)) as usize;
            self.start(n);
            self.q[n].0.lock().unwrap().todo.push_back(k);
            self.q[n].1.notify_one();
        }
        None
    }

    /// Puts a ready picture in (the README pictures).
    pub fn put(&mut self, target: &str, px: u32, i: Img) {
        self.have.insert((target.to_string(), px), Some(Arc::new(i)));
    }

    /// Takes over what the worker finished; true when something came.
    pub fn collect(&mut self) -> bool {
        let done: Vec<_> = self.q.iter().flat_map(|q| std::mem::take(&mut q.0.lock().unwrap().done)).collect();
        let any = !done.is_empty();
        for (k, i) in done {
            self.asked.remove(&k);
            self.have.insert(k, i.map(Arc::new));
        }
        any
    }

    /// Forgets all icons (apps changed, another scaling).
    pub fn reset(&mut self) {
        self.have.clear();
        self.asked.clear();
        for q in &self.q {
            q.0.lock().unwrap().todo.clear();
        }
    }
    /// Keeps the icons in use, drops those of files found by the search. What had none is asked
    /// again next time: the network may be there by then.
    pub fn trim(&mut self, keep: impl Fn(&str) -> bool) {
        self.have.retain(|k, i| i.is_some() && keep(&k.0));
    }

    fn start(&mut self, n: usize) {
        if std::mem::replace(&mut self.started[n], true) {
            return;
        }
        let (q, h, msg) = (self.q[n].clone(), self.hwnd, self.msg);
        util::spawn_com("icons", move || {
            loop {
                let k = {
                    let mut g = q.0.lock().unwrap();
                    loop {
                        if g.quit {
                            return;
                        }
                        match g.todo.pop_front() {
                            Some(k) => break k,
                            None => g = q.1.wait(g).unwrap(),
                        }
                    }
                };
                let i = load(&k.0, k.1);
                let tell = {
                    let mut g = q.0.lock().unwrap();
                    g.done.push((k, i));
                    // one message for all that wait, not one per icon
                    g.done.len() == 1 || g.todo.is_empty()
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

pub fn load(target: &str, px: u32) -> Option<Img> {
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
    #[test]
    fn a_missing_icon_is_asked_for_again() {
        use super::*;
        let mut i = Icons::new(HWND::default(), 0);
        i.have.insert(("a".into(), 32), None);
        i.have.insert(("b".into(), 32), Some(Arc::new(Img::new(1, 1, vec![0]))));
        i.trim(|_| true);
        assert!(!i.have.contains_key(&("a".into(), 32)) && i.have.contains_key(&("b".into(), 32)));
    }
}
