//! What all windows share: colours, frames, the text field.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::cfg::{Config, Corner, Glass, Mode, Motion};
use crate::gfx::{Al, Color, Fnt, Gfx, Rect, hex, rc};
use crate::util;

// ---------------------------------------------------------------- colours

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    pub dark: bool,
    pub base: Color,
    /// of the colours in the ground the one that is harder to read on
    pub hard: Color,
    pub side: Color,
    pub card: Color,
    pub text: Color,
    pub text2: Color,
    pub line: Color,
    pub hover: Color,
    pub press: Color,
    pub field: Color,
    pub seg: Color,
    pub accent: Color,
    /// accent as text on `base`
    pub link: Color,
    pub on_accent: Color,
    pub danger: Color,
    /// one of the contrast themes of Windows is on: its colours, nothing see-through
    pub high: bool,
}

/// WCAG contrast of two colours.
pub fn contrast(a: Color, b: Color) -> f32 {
    let (x, y) = (a.lum() + 0.05, b.lum() + 0.05);
    x.max(y) / x.min(y)
}
/// Moves `c` towards white or black until it is readable on `on`.
pub fn readable(c: Color, on: Color, want: f32) -> Color {
    let to = if on.lum() < 0.18 { hex(0xFFFFFF) } else { hex(0) };
    (0..=20).map(|i| c.mix(to, i as f32 / 20.0)).find(|k| contrast(*k, on) >= want).unwrap_or(to)
}

impl Theme {
    pub fn of(mode: Mode, accent: u32) -> Theme {
        let light = util::light_apps();
        let mode = if mode == Mode::Auto { if light { Mode::Light } else { Mode::Dark } } else { mode };
        let c = |l: u32, w: u32, d: u32| {
            hex(match mode {
                Mode::Light => l,
                Mode::Warm => w,
                _ => d,
            })
        };
        let dark = mode == Mode::Dark;
        let base = c(0xECEEF1, 0xF5ECDF, 0x1E1F24);
        let accent = hex(accent);
        let ink = if dark { hex(0xFFFFFF) } else { c(0x1A1B1E, 0x2C2219, 0) };
        Theme {
            dark,
            base,
            hard: base,
            side: c(0xE2E5EA, 0xEEE2D1, 0x18191D),
            card: c(0xFFFFFF, 0xFFFCF6, 0x292B31),
            text: c(0x1A1B1E, 0x2C2219, 0xF6F7F9),
            text2: c(0x4A4E57, 0x5A4A3A, 0xB9BDC7),
            line: ink.a(if dark { 0.12 } else { 0.13 }),
            hover: ink.a(if dark { 0.09 } else { 0.07 }),
            press: ink.a(if dark { 0.15 } else { 0.12 }),
            field: c(0xFFFFFF, 0xFFFCF6, 0x101115),
            seg: c(0xDCE0E7, 0xEADBC5, 0x3C3F48),
            accent,
            link: readable(accent, base, 4.5),
            on_accent: if contrast(accent, hex(0xFFFFFF)) >= 3.0 { hex(0xFFFFFF) } else { hex(0x101115) },
            danger: c(0xB3261E, 0xA8321F, 0xFF8A80),
            high: false,
        }
    }
    /// The colours of a contrast theme: ground, text, choice, text on the choice, link.
    fn contrast_of(c: [Color; 5]) -> Theme {
        let [base, text, accent, on_accent, link] = c;
        Theme {
            dark: base.lum() < 0.18,
            base,
            hard: base,
            side: base,
            card: base,
            text,
            // grey on grey is what these themes are there to prevent
            text2: text,
            line: text.a(0.6),
            hover: text.a(0.16),
            press: text.a(0.28),
            field: base,
            seg: base.mix(text, 0.25),
            accent,
            link: readable(link, base, 4.5),
            on_accent,
            danger: text,
            high: true,
        }
    }
    pub fn from(c: &Config) -> Theme {
        if high_contrast() {
            use windows::Win32::Graphics::Gdi::*;
            let c = [COLOR_WINDOW, COLOR_WINDOWTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT];
            return Theme::contrast_of(if CONTRAST.load(Relaxed) == 2 { [0x000000, 0xFFFFFF, 0x1AEBFF, 0x000000, 0xFFFF00].map(hex) } else { c.map(|c| hex(bgr(hex(unsafe { GetSysColor(c) })) & 0xFF_FFFF)) });
        }
        Theme::of(c.mode, c.accent.unwrap_or_else(util::windows_accent))
    }
    /// For the menu: with its own colour, the text follows what is readable on it.
    pub fn menu(c: &Config) -> Theme {
        let t = Theme::from(c);
        if t.high {
            return t;
        }
        let Some(own) = c.color else {
            let ink = c.ink.map(hex).filter(|k| contrast(*k, t.base) >= 4.5).unwrap_or(t.text);
            return Theme { text: ink, text2: if ink == t.text { t.text2 } else { readable(t.base.mix(ink, 0.72), t.base, 4.5) }, ..t };
        };
        let own = hex(own);
        // with two colours, the ink has to be readable on both
        let two = [own, c.color2.map_or(own, hex)];
        let least = |k: Color| two.iter().map(|g| contrast(k, *g)).fold(f32::MAX, f32::min);
        let (white, black) = (hex(0xFFFFFF), hex(0x101115));
        let dark = if c.color2.is_some() { least(white) >= least(black) } else { contrast(own, white) >= 3.4 };
        let ink = if dark { white } else { black };
        // an own colour of the text only as far as it can be read
        let ink = c.ink.map(hex).filter(|k| least(*k) >= 4.5).unwrap_or(ink);
        let hard = two[(contrast(ink, two[1]) < contrast(ink, two[0])) as usize];
        Theme {
            dark,
            base: own,
            hard,
            side: own.mix(hex(0), 0.12),
            card: own.mix(ink, 0.08),
            text: ink,
            text2: readable(own.mix(ink, 0.72), hard, 4.5),
            line: ink.a(0.16),
            hover: ink.a(0.11),
            press: ink.a(0.18),
            field: own.mix(if dark { hex(0) } else { hex(0xFFFFFF) }, 0.45),
            seg: own.mix(ink, 0.2),
            link: readable(t.accent, hard, 4.5),
            danger: if dark { hex(0xFF9A90) } else { hex(0x9A1B14) },
            ..t
        }
    }
}

// ---------------------------------------------------------------- windows

pub fn loword(v: isize) -> i32 {
    (v & 0xFFFF) as i16 as i32
}
pub fn hiword(v: isize) -> i32 {
    (v >> 16 & 0xFFFF) as i16 as i32
}

pub fn register(class: PCWSTR, f: WNDPROC, shadow: bool) {
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let c = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: if shadow { CS_DROPSHADOW } else { Default::default() } | CS_DBLCLKS,
            lpfnWndProc: f,
            hInstance: inst.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: LoadIconW(Some(inst.into()), PCWSTR(1 as *const u16)).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&c);
    }
}

fn attr<T>(h: HWND, a: i32, v: T) {
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWINDOWATTRIBUTE(a), &v as *const T as *const _, size_of::<T>() as u32);
    }
}

/// Glass, corners and border by Windows' own window manager; nothing undocumented.
pub fn dress(h: HWND, t: &Theme, glass: Glass, corner: Corner) {
    unsafe {
        attr(h, DWMWA_USE_IMMERSIVE_DARK_MODE.0, t.dark as i32);
        attr(h, DWMWA_WINDOW_CORNER_PREFERENCE.0, match corner {
            Corner::Round => DWMWCP_ROUND,
            Corner::Small => DWMWCP_ROUNDSMALL,
            Corner::Square => DWMWCP_DONOTROUND,
        });
        let b = t.base.mix(t.text, if t.dark { 0.20 } else { 0.22 });
        attr(h, DWMWA_BORDER_COLOR.0, bgr(b));
        let m = if glass == Glass::Acrylic { -1 } else { 0 };
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: m, cxRightWidth: m, cyTopHeight: m, cyBottomHeight: m });
        attr(h, DWMWA_SYSTEMBACKDROP_TYPE.0, if glass == Glass::Acrylic { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE });
        // an empty region: transparency per pixel without blur
        let r = CreateRectRgn(0, 0, -1, -1);
        let _ = DwmEnableBlurBehindWindow(h, &DWM_BLURBEHIND { dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION, fEnable: (glass == Glass::Clear).into(), hRgnBlur: r, fTransitionOnMaximized: false.into() });
        let _ = DeleteObject(r.into());
        attr(h, DWMWA_TRANSITIONS_FORCEDISABLED.0, 1i32);
    }
}
pub fn bgr(c: Color) -> u32 {
    (c.0 & 0xFF) << 16 | (c.0 & 0xFF00) | (c.0 >> 16 & 0xFF)
}
/// Title bar in the colour of the page.
pub fn dress_frame(h: HWND, t: &Theme, title: Color) {
    attr(h, DWMWA_USE_IMMERSIVE_DARK_MODE.0, t.dark as i32);
    attr(h, DWMWA_CAPTION_COLOR.0, bgr(title));
    attr(h, DWMWA_TEXT_COLOR.0, bgr(t.text));
}

/// Transparency switched off in Windows, or a contrast theme: draw solid.
pub fn glass_now(g: Glass) -> Glass {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    let on = util::reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency").unwrap_or(1) != 0;
    if g == Glass::Acrylic && !on || high_contrast() { Glass::Solid } else { g }
}

/// 0 = as Windows says; the pictures of the README set it themselves (1 off, 2 on).
pub static CONTRAST: AtomicU8 = AtomicU8::new(0);
pub fn high_contrast() -> bool {
    match CONTRAST.load(Relaxed) {
        0 => unsafe {
            let mut h = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, h.cbSize, Some(&mut h as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() && h.dwFlags.contains(HCF_HIGHCONTRASTON)
        },
        n => n == 2,
    }
}

/// The colour behind everything in a contrast theme, 0xRRGGBB.
pub fn contrast_ground() -> u32 {
    if CONTRAST.load(Relaxed) == 2 {
        return 0;
    }
    let c = unsafe { GetSysColor(COLOR_WINDOW) };
    (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16 & 0xFF)
}

/// A finger sliding over a window: where it is, and how far it went since the last message.
/// Up and down belongs to scrolling; a finger that starts sideways drags like a mouse, a short tap
/// is a click and a long one the right button, all of which Windows does by itself.
pub struct Swipe {
    pub x: i32,
    pub y: i32,
    pub d: f32,
    pub begin: bool,
}
pub unsafe fn swipe(h: HWND, m: u32, l: LPARAM) -> Option<Swipe> {
    use windows::Win32::UI::Input::Touch::*;
    thread_local!(static LAST: std::cell::Cell<i32> = const { std::cell::Cell::new(0) });
    unsafe {
        if m == WM_GESTURENOTIFY {
            // 2: one finger up and down, 0x10: runs out softly; 4: one finger sideways, not wanted
            let _ = SetGestureConfig(h, 0, &[GESTURECONFIG { dwID: GID_PAN, dwWant: 1 | 2 | 0x10, dwBlock: 4 | 8 }], size_of::<GESTURECONFIG>() as u32);
            return None;
        }
        let g = HGESTUREINFO(l.0 as *mut _);
        let mut i = GESTUREINFO { cbSize: size_of::<GESTUREINFO>() as u32, ..Default::default() };
        if GetGestureInfo(g, &mut i).is_err() || i.dwID != GID_PAN.0 {
            return None;
        }
        let _ = CloseGestureInfoHandle(g);
        let y = i.ptsLocation.y as i32;
        let begin = i.dwFlags & 1 != 0;
        let d = if begin { 0 } else { y - LAST.get() };
        LAST.set(y);
        let mut p = POINT { x: i.ptsLocation.x as i32, y };
        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut p);
        Some(Swipe { x: p.x, y: p.y, d: d as f32, begin })
    }
}

pub fn motion(m: Motion) -> bool {
    match m {
        Motion::On => true,
        Motion::Off => false,
        Motion::Auto => animations(),
    }
}
/// Does Windows itself move things softly?
pub fn animations() -> bool {
    unsafe {
        let mut on = windows::core::BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        on.as_bool()
    }
}

pub fn key_down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}
pub fn mods() -> Mods {
    Mods { ctrl: key_down(VK_CONTROL), shift: key_down(VK_SHIFT), alt: key_down(VK_MENU) }
}

pub fn dpi_scale(m: HMONITOR) -> f32 {
    let (mut x, mut y) = (96, 96);
    unsafe {
        let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(m, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    x.max(48) as f32 / 96.0
}
pub fn monitor_info(m: HMONITOR) -> (RECT, RECT) {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(m, &mut i);
    }
    (i.rcMonitor, i.rcWork)
}

// ---------------------------------------------------------------- text field

#[derive(Default, Clone)]
pub struct Field {
    t: Vec<char>,
    caret: usize,
    anchor: usize,
    /// high half of a sign beyond 16 bits, waiting for the low one
    half: Option<u16>,
    /// for addresses
    pub long: bool,
    /// no more signs than this; 0: as usual
    pub most: usize,
}

impl Field {
    pub fn with(s: &str) -> Field {
        let t: Vec<char> = s.chars().collect();
        Field { caret: t.len(), anchor: 0, t, half: None, long: false, most: 0 }
    }
    pub fn text(&self) -> String {
        self.t.iter().collect()
    }
    pub fn is_empty(&self) -> bool {
        self.t.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Field::default();
    }
    fn sel(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn insert(&mut self, s: &str) {
        let (a, b) = self.sel();
        let new: Vec<char> = s.chars().filter(|c| !c.is_control()).take(if self.most > 0 { self.most } else if self.long { 2000 } else { 300 }.saturating_sub(self.t.len() - (b - a))).collect();
        self.caret = a + new.len();
        self.anchor = self.caret;
        self.t.splice(a..b, new);
    }
    /// WM_CHAR. True when the text changed.
    pub fn char(&mut self, u: u16) -> bool {
        let c = match (self.half.take(), u) {
            (_, 0xD800..=0xDBFF) => {
                self.half = Some(u);
                return false;
            }
            (Some(h), 0xDC00..=0xDFFF) => char::decode_utf16([h, u]).next().and_then(|r| r.ok()),
            _ => char::from_u32(u as u32),
        };
        match c {
            Some(c) if !c.is_control() => {
                self.insert(c.encode_utf8(&mut [0; 4]));
                true
            }
            _ => false,
        }
    }
    fn word_left(&self) -> usize {
        let mut i = self.caret;
        while i > 0 && self.t[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !self.t[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    }
    fn word_right(&self) -> usize {
        let mut i = self.caret;
        while i < self.t.len() && !self.t[i].is_whitespace() {
            i += 1;
        }
        while i < self.t.len() && self.t[i].is_whitespace() {
            i += 1;
        }
        i
    }
    /// WM_KEYDOWN: None = not a key of the field, Some(changed).
    pub fn key(&mut self, vk: VIRTUAL_KEY, m: &Mods) -> Option<bool> {
        let go = |s: &mut Field, to: usize| {
            s.caret = to;
            if !m.shift {
                s.anchor = to;
            }
            Some(false)
        };
        let (a, b) = self.sel();
        match vk {
            VK_LEFT if a != b && !m.shift => go(self, a),
            VK_RIGHT if a != b && !m.shift => go(self, b),
            VK_LEFT => go(self, if m.ctrl { self.word_left() } else { self.caret.saturating_sub(1) }),
            VK_RIGHT => go(self, if m.ctrl { self.word_right() } else { (self.caret + 1).min(self.t.len()) }),
            VK_HOME => go(self, 0),
            VK_END => go(self, self.t.len()),
            VK_BACK | VK_DELETE => {
                if a == b {
                    self.anchor = match (vk, m.ctrl) {
                        (VK_BACK, true) => self.word_left(),
                        (VK_BACK, false) => self.caret.saturating_sub(1),
                        (_, true) => self.word_right(),
                        _ => (self.caret + 1).min(self.t.len()),
                    };
                }
                let n = self.t.len();
                self.insert("");
                Some(self.t.len() != n)
            }
            VK_A if m.ctrl && !m.alt => {
                self.anchor = 0;
                self.caret = self.t.len();
                Some(false)
            }
            VK_C | VK_X if m.ctrl && !m.alt => {
                if a == b {
                    return Some(false);
                }
                crate::launch::copy(&self.t[a..b].iter().collect::<String>());
                if vk == VK_X {
                    self.insert("");
                }
                Some(vk == VK_X)
            }
            VK_V if m.ctrl && !m.alt => {
                Some(self.paste(crate::launch::paste().as_deref()))
            }
            _ => None,
        }
    }
    /// The first line with something in it. Without one nothing changes: what is marked stays.
    fn paste(&mut self, s: Option<&str>) -> bool {
        let l = s.and_then(|s| s.lines().find(|l| !l.trim().is_empty()));
        l.map(|l| self.insert(l)).is_some()
    }
    pub fn at_end(&self) -> bool {
        self.caret == self.t.len() && self.anchor == self.caret
    }
    /// Mouse click at `x` inside the text rectangle.
    pub fn click(&mut self, g: &mut Gfx, r: Rect, k: Fnt, x: f32) {
        let off = self.offset(g, r, k);
        let mut best = (f32::MAX, 0);
        for i in 0..=self.t.len() {
            let w = g.width(&self.t[..i].iter().collect::<String>(), k) - off;
            let d = (r.x + w - x).abs();
            if d < best.0 {
                best = (d, i);
            }
        }
        self.caret = best.1;
        self.anchor = best.1;
    }
    fn offset(&self, g: &mut Gfx, r: Rect, k: Fnt) -> f32 {
        let c = g.width(&self.t[..self.caret].iter().collect::<String>(), k);
        (c - r.w + 4.0).max(0.0)
    }
    pub fn draw(&self, g: &mut Gfx, r: Rect, k: Fnt, t: &Theme, caret: bool) {
        let off = self.offset(g, r, k);
        let s = self.text();
        g.clip(rc(r.x - 1.0, r.y, r.w + 2.0, r.h));
        let (a, b) = self.sel();
        let h = k_height(k);
        let top = r.y + (r.h - h) / 2.0;
        if a != b {
            let x0 = g.width(&self.t[..a].iter().collect::<String>(), k);
            let x1 = g.width(&self.t[..b].iter().collect::<String>(), k);
            g.round(rc(r.x + x0 - off, top, x1 - x0, h), 2.0, t.accent.a(0.45));
        }
        let w = g.width(&s, k);
        g.text(&s, rc(r.x - off, r.y, w + 40.0, r.h), k, t.text, Al::L);
        if caret {
            let x = g.width(&self.t[..self.caret].iter().collect::<String>(), k) - off;
            g.fill(rc(g.snap(r.x + x), top, g.px().max(1.0), h), t.text);
        }
        g.unclip();
    }
}
fn k_height(_: Fnt) -> f32 {
    18.0
}

#[cfg(test)]
mod tests {
    use super::*;
    const N: Mods = Mods { ctrl: false, shift: false, alt: false };
    #[test]
    fn editing() {
        let mut f = Field::default();
        f.insert("hallo welt");
        f.key(VK_BACK, &Mods { ctrl: true, ..N });
        assert_eq!(f.text(), "hallo ");
        f.key(VK_HOME, &N);
        f.key(VK_DELETE, &N);
        assert_eq!(f.text(), "allo ");
        f.key(VK_A, &Mods { ctrl: true, ..N });
        assert!(f.char('x' as u16));
        assert_eq!(f.text(), "x");
        // a sign of two halves
        assert!(!f.char(0xD83C) && f.char(0xDF89));
        assert_eq!(f.text(), "x🎉");
        f.key(VK_LEFT, &N);
        f.key(VK_BACK, &N);
        f.key(VK_BACK, &N);
        assert_eq!(f.text(), "🎉");
        assert!(!f.char(8));
        f.insert(&"a".repeat(1000));
        assert_eq!(f.text().chars().count(), 300);
    }
    #[test]
    fn readable_in_every_design() {
        for m in [Mode::Light, Mode::Warm, Mode::Dark] {
            for a in [0xFFFFFF, 0x000000, 0x0078D4, 0xFFD800, 0xF3A552, 0x7F7F7F] {
                let t = Theme::of(m, a);
                assert!(contrast(t.text, t.base) > 7.0 && contrast(t.text2, t.base) > 4.5, "{m:?}");
                assert!(contrast(t.link, t.base) >= 4.5 && contrast(t.on_accent, t.accent) >= 3.0, "{m:?} {a:x}");
                assert!(contrast(t.danger, t.card) >= 4.5, "{m:?}");
            }
        }
        for own in [0x000000, 0xFFFFFF, 0x808080, 0xC0C0C0, 0x2050A0, 0xFFE000, 0xFF0000] {
            let t = Theme::menu(&Config { color: Some(own), ..Default::default() });
            assert!(contrast(t.text, t.base) >= 3.4 && contrast(t.text2, t.base) >= 3.4, "{own:x} {}", contrast(t.text2, t.base));
        }
    }
    #[test]
    fn pasting_nothing_changes_nothing() {
        let mut f = Field::with("abc");
        assert!(!f.paste(None) && !f.paste(Some("\r\n \r\n")) && f.text() == "abc");
        assert!(f.paste(Some("\r\nx\r\ny")) && f.text() == "x");
    }
}

#[cfg(test)]
mod contrast_tests {
    use super::*;
    #[test]
    fn contrast_themes_are_readable() {
        // the four Windows brings: Aquatic, Desert, Dusk, Night sky
        for c in [[0x202020, 0xFFFFFF, 0x8EE3F0, 0x263B50, 0x75E9FC], [0xFFFAEF, 0x3D3D3D, 0x903909, 0xFFF5E3, 0x1C5E75], [0x2D3236, 0xFFFFFF, 0xA1BFDE, 0x212D3B, 0x70EBDE], [0x000000, 0xFFFFFF, 0xD6B4FD, 0x2B2B2B, 0x8080FF]] {
            let t = Theme::contrast_of(c.map(hex));
            for k in [t.text, t.text2, t.danger, t.link] {
                assert!(contrast(k, t.base) >= 4.5 && contrast(k, t.card) >= 4.5);
            }
            // also on what is chosen
            for a in [0.16, 0.28] {
                assert!(contrast(t.text, t.base.mix(t.text, a)) >= 4.5);
            }
            assert!(contrast(t.accent, t.base) >= 3.0 && contrast(t.on_accent, t.accent) >= 4.5 && t.high);
        }
    }
}
