//! What a file found holds, shown beside the menu: picture, first lines, size, date. Read on a
//! thread of its own; the menu never waits for it.

use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{self, App, WM_PEEK};
use crate::cfg::Glass;
use crate::gfx::{Al, Surface, f, load_picture, rc};
use crate::menu::{Hit, What};
use crate::symbol::Img;
use crate::ui;
use crate::util::{self, tr};
use crate::widgets::size;

#[derive(Clone, Default)]
pub struct Data {
    pub path: String,
    pub picture: Option<Arc<Img>>,
    /// the picture is what the file shows, not its icon
    pub real: bool,
    pub text: String,
    pub facts: Vec<(&'static str, String)>,
}

#[derive(Default)]
pub struct Peek {
    pub h: HWND,
    /// the file chosen; empty = none
    pub want: String,
    pub shown: bool,
    /// the file wanted last, and what was read
    got: Arc<Mutex<(String, Option<Data>)>>,
    pub data: Option<Data>,
}

pub const W: f32 = 300.0;
const H: f32 = 400.0;

const PICTURES: &str = " png jpg jpeg jfif gif bmp ico tif tiff webp ";
const TEXTS: &str = " txt md log csv json xml ini cfg conf yml yaml toml html htm css js ts rs py cs cpp c h java lua sql ps1 bat cmd sh srt nfo reg tex ";

/// This much of a text is read.
const PART: usize = 6000;

fn ending(p: &str) -> String {
    Path::new(p).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The first part of a text file, whatever Windows program wrote it.
fn decode(b: &[u8]) -> Option<String> {
    let wide = |b: &[u8], le: bool| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect::<Vec<_>>());
    let s = match b {
        [0xFF, 0xFE, r @ ..] => wide(r, true),
        [0xFE, 0xFF, r @ ..] => wide(r, false),
        _ => {
            let r = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
            // not a text after all
            if r.contains(&0) {
                return None;
            }
            match std::str::from_utf8(r) {
                Ok(s) => s.to_string(),
                // only the last character is cut
                Err(e) if e.error_len().is_none() && b.len() >= PART => String::from_utf8_lossy(&r[..e.valid_up_to()]).into_owned(),
                // the old character set of this Windows
                Err(_) => unsafe {
                    use windows::Win32::Globalization::*;
                    let mut v = vec![0u16; r.len()];
                    let n = MultiByteToWideChar(CP_ACP, Default::default(), r, Some(&mut v));
                    String::from_utf16_lossy(&v[..n.max(0) as usize])
                },
            }
        }
    };
    let v: Vec<String> = s.lines().take(40).map(|l| l.replace('\t', "    ").chars().filter(|c| !c.is_control()).take(200).collect::<String>().trim_end().to_string()).collect();
    Some(v.join("\n").trim_end().to_string())
}

fn day(t: u64) -> String {
    use windows::Win32::Globalization::*;
    use windows::Win32::System::Time::*;
    use windows::core::PCWSTR;
    let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut st) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc).is_err() || SystemTimeToTzSpecificLocalTime(None, &utc, &mut st).is_err() {
            return String::new();
        }
        let (mut a, mut b) = ([0u16; 60], [0u16; 60]);
        GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, Some(&st), PCWSTR::null(), Some(&mut a), PCWSTR::null());
        GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&st), PCWSTR::null(), Some(&mut b));
        format!("{} {}", util::from_wide(&a), util::from_wide(&b))
    }
}

fn read(path: &str, px: u32) -> Data {
    let mut d = Data { path: path.into(), ..Default::default() };
    let icon = || crate::icons::load(path, 96).map(Arc::new);
    // the network may take its time, and a file of the cloud would be downloaded
    if util::is_remote(path) {
        return d;
    }
    let Ok(m) = std::fs::metadata(path) else { return d };
    let away = util::is_away(&m);
    if m.is_dir() {
        if !away {
            if let Ok(v) = std::fs::read_dir(path) {
                let n = v.take(1001).count();
                d.facts.push((tr("Inhalt", "Contents"), if n > 1000 { tr("mehr als 1000 Einträge", "more than 1000 items").into() } else { format!("{n} {}", if n == 1 { tr("Eintrag", "item") } else { tr("Einträge", "items") }) }));
            }
        }
    } else {
        d.facts.push((tr("Größe", "Size"), size(m.len())));
    }
    let t = day(m.last_write_time());
    if !t.is_empty() {
        d.facts.push((tr("Geändert", "Changed"), t));
    }
    if away {
        d.facts.push((tr("Liegt", "Stored"), tr("nur in der Cloud", "in the cloud only").into()));
    }
    let e = format!(" {} ", ending(path));
    if m.is_file() && !away {
        if PICTURES.contains(&e) && m.len() < 60 << 20 {
            d.picture = load_picture(path, px).map(Arc::new);
            d.real = d.picture.is_some();
        } else if TEXTS.contains(&e) {
            let mut b = Vec::new();
            if std::fs::File::open(path).and_then(|f| f.take(PART as u64).read_to_end(&mut b)).is_ok() {
                d.text = decode(&b).unwrap_or_default();
            }
        }
    }
    if d.picture.is_none() {
        d.picture = icon();
    }
    d
}

impl App {
    /// The file chosen in the search, as far as it is to be shown.
    pub fn peek_target(&self) -> String {
        if !self.cfg.peek || !self.menu.shown {
            return String::new();
        }
        match self.active_cell().map(|c| &c.what) {
            Some(What::Hit(Hit::File(p, _))) => p.clone(),
            _ => String::new(),
        }
    }
    /// After painting the menu: another file is chosen.
    pub fn peek_check(&mut self) {
        let w = self.peek_target();
        if w != self.peek.want {
            self.peek.want = w;
            app::post(self.main.0 as isize, WM_PEEK, 0);
        }
    }
    pub fn peek_load(&mut self) {
        let (path, slot, h) = (self.peek.want.clone(), self.peek.got.clone(), self.main.0 as isize);
        if path.is_empty() || self.peek.data.as_ref().is_some_and(|d| d.path == path) {
            return;
        }
        let px = ((W - 32.0) * self.menu.scale) as u32;
        slot.lock().unwrap().0 = path.clone();
        util::spawn_com("peek", move || {
            // someone running through the list wants only the last one
            std::thread::sleep(std::time::Duration::from_millis(90));
            if slot.lock().unwrap().0 != path {
                return;
            }
            let d = read(&path, px);
            let mut g = slot.lock().unwrap();
            // meanwhile another one may be wanted, and be here already
            if g.0 != path {
                return;
            }
            g.1 = Some(d);
            drop(g);
            app::post(h, WM_PEEK, 1);
        });
    }
    /// Takes over what was read; true when it is still wanted.
    fn peek_take(&mut self) -> bool {
        let d = self.peek.got.lock().unwrap().1.take();
        match d {
            Some(d) if d.path == self.peek.want => {
                self.peek.data = Some(d);
                true
            }
            _ => false,
        }
    }
    pub fn draw_peek(&mut self, s: &Surface) {
        let t = self.mtheme;
        let k = self.menu.scale;
        let (w, h) = (s.w as f32 / k, s.h as f32 / k);
        let Some(d) = self.peek.data.clone() else { return };
        if !self.gfx.begin(s, k, false) {
            return;
        }
        self.gfx.clear(t.base);
        let p = Path::new(&d.path);
        let name = p.file_name().map_or(d.path.clone(), |n| n.to_string_lossy().into_owned());
        let dir = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let foot = d.facts.len() as f32 * 20.0 + 12.0;
        let nh = self.gfx.measure(&name, f(13.5).semi().wrap(), w - 32.0).1.min(38.0);
        let top = h - foot - nh - 28.0;
        let area = rc(16.0, 16.0, w - 32.0, top - 26.0);
        if !d.text.is_empty() {
            self.gfx.round(area, 6.0, t.text.a(0.05));
            self.gfx.clip(area.inset(10.0, 8.0));
            let k = f(10.5).wrap();
            let th = self.gfx.measure(&d.text, k, 2000.0).1;
            self.gfx.text(&d.text, rc(area.x + 10.0, area.y + 8.0, 2000.0, th + 1.0), k, t.text2, Al::L);
            self.gfx.unclip();
        } else if let Some(i) = &d.picture {
            // never larger than it is
            let (iw, ih) = (i.w as f32 / k, i.h as f32 / k);
            let z = (area.w / iw).min(area.h / ih).min(1.0);
            let r = rc(area.x + (area.w - iw * z) / 2.0, area.y + (area.h - ih * z) / 2.0, iw * z, ih * z);
            self.gfx.image_round(i, r, if d.real { 6.0 } else { 0.0 }, 1.0);
        }
        self.gfx.text(&name, rc(16.0, top, w - 32.0, nh + 1.0), f(13.5).semi().wrap(), t.text, Al::L);
        self.gfx.text(&dir, rc(16.0, top + nh + 1.0, w - 32.0, 18.0), f(11.5), t.text2, Al::L);
        for (i, (a, b)) in d.facts.iter().enumerate() {
            let y = h - foot + i as f32 * 20.0;
            self.gfx.text(a, rc(16.0, y, 80.0, 20.0), f(11.5), t.text2, Al::L);
            self.gfx.text(b, rc(92.0, y, w - 108.0, 20.0), f(11.5), t.text, Al::L);
        }
        self.gfx.end();
    }
    fn paint_peek(&mut self, dc: HDC) {
        let k = self.menu.scale;
        let Some(s) = Surface::new((W * k).round() as i32, (self.peek_h() * k).round() as i32) else { return };
        self.draw_peek(&s);
        s.blit(dc);
    }
    pub fn peek_h(&self) -> f32 {
        H.min(self.menu.hgt)
    }
}

/// WM_PEEK: another file was chosen (0), or one was read (1).
pub fn came(read: bool) {
    let Some((want, new)) = app::with(|a| (!a.peek.want.is_empty(), read && a.peek_take())) else { return };
    if !want {
        return hide();
    }
    if !read {
        app::with(|a| a.peek_load());
    } else if new {
        show();
    }
}

fn show() {
    let Some((h, m, k, hh, t, corner, was)) = app::with(|a| {
        let was = std::mem::replace(&mut a.peek.shown, true);
        (a.peek.h, a.menu.h, a.menu.scale, a.peek_h(), a.mtheme, a.cfg.corner, was)
    }) else {
        return;
    };
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(m, &mut r);
        let (_, work) = ui::monitor_info(MonitorFromWindow(m, MONITOR_DEFAULTTONEAREST));
        let (w, hh, gap) = ((W * k).round() as i32, (hh * k).round() as i32, (8.0 * k) as i32);
        let x = if r.right + gap + w <= work.right {
            r.right + gap
        } else if r.left - gap - w >= work.left {
            r.left - gap - w
        } else {
            // no room beside the menu
            return hide();
        };
        if !was {
            ui::dress(h, &t, Glass::Solid, corner);
        }
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), x, r.bottom - hh, w, hh, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(h), None, false);
    }
}
pub fn hide() {
    // (nothing queued may run now: the menu is still there)
    let h = app::peek(|a| {
        a.peek.data = None;
        std::mem::take(&mut a.peek.shown).then_some(a.peek.h)
    });
    if let Some(Some(h)) = h {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

pub unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                app::with(|a| a.paint_peek(dc));
                let _ = EndPaint(h, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_NCCALCSIZE if w.0 != 0 => {}
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONUP => {
                app::with(|a| a.peek_open());
            }
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(None, IDC_HAND).ok());
                return LRESULT(1);
            }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn texts_of_every_kind() {
        assert_eq!(decode(b"a\tb\r\nc\0"), None);
        assert_eq!(decode(b"a\tb\r\nc  \r\n\r\n").as_deref(), Some("a    b\nc"));
        assert_eq!(decode("\u{FEFF}für".as_bytes()).as_deref(), Some("für"));
        assert_eq!(decode(b"f\xFCr alle da").as_deref(), Some("für alle da"));
        assert_eq!(decode(&[0xFF, 0xFE, b'x', 0, b'y', 0, b'z']).as_deref(), Some("xy"));
        // cut in the middle of a character
        let long = format!("{}ü", "a\n".repeat(PART / 2 - 1) + "b");
        assert!(decode(&long.as_bytes()[..PART]).unwrap().starts_with("a\na"));
        assert_eq!(decode(b"Stra\xDFe").as_deref(), Some("Straße"));
        assert_eq!(decode(b"").as_deref(), Some(""));
    }
    #[test]
    fn reads_files_and_folders() {
        let dir = std::env::temp_dir().join(format!("gimbo-start-peek-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("eins.TXT");
        std::fs::write(&p, "Hallo\nWelt").unwrap();
        let d = read(&p.to_string_lossy(), 200);
        assert_eq!((d.text.as_str(), d.facts.len()), ("Hallo\nWelt", 2));
        let d = read(&dir.to_string_lossy(), 200);
        assert!(d.facts[0].1.starts_with("1 ") && d.text.is_empty());
        let gone = read(&dir.join("nix.txt").to_string_lossy(), 200);
        assert!(gone.facts.is_empty() && gone.picture.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn old_texts_keep_their_signs() {
        // only where Windows uses the western set
        if unsafe { windows::Win32::Globalization::GetACP() } == 1252 {
            assert_eq!(decode(b"5 \x80 \x84x\x93").as_deref(), Some("5 \u{20ac} \u{201e}x\u{201c}"));
        }
    }
}
