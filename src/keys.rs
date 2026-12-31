//! Own shortcuts that start a program from anywhere, without opening the menu.

use serde::{Deserialize, Serialize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::app::App;
use crate::util::{german, tr};

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkey {
    pub target: String,
    /// "Ctrl+Alt+B"
    pub keys: String,
}
pub const MAX: usize = 40;
/// the first number given to Windows
const FIRST: i32 = 100;

const CTRL: u32 = MOD_CONTROL.0;
const ALT: u32 = MOD_ALT.0;
const SHIFT: u32 = MOD_SHIFT.0;

/// Keys that may end a shortcut, besides letters, digits and F1 to F24.
const NAMED: &[(u16, &str, &str)] = &[
    (0x25, "Left", "Links"),
    (0x26, "Up", "Oben"),
    (0x27, "Right", "Rechts"),
    (0x28, "Down", "Unten"),
    (0x21, "PageUp", "Bild auf"),
    (0x22, "PageDown", "Bild ab"),
    (0x24, "Home", "Pos1"),
    (0x23, "End", "Ende"),
    (0x2D, "Insert", "Einfg"),
];

fn name(vk: u16) -> Option<String> {
    Some(match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => NAMED.iter().find(|n| n.0 == vk)?.1.to_string(),
    })
}

/// "Ctrl+Alt+B" for the settings file.
pub fn text(mods: u32, vk: u16) -> Option<String> {
    let mut v = Vec::new();
    for (m, n) in [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")] {
        if mods & m != 0 {
            v.push(n.to_string());
        }
    }
    v.push(name(vk)?);
    Some(v.join("+"))
}
/// The way back; None for whatever is no shortcut of ours.
pub fn parse(s: &str) -> Option<(u32, u16)> {
    let (mut mods, mut key) = (0, None);
    for p in s.split('+').map(str::trim) {
        match p.to_ascii_lowercase().as_str() {
            "ctrl" => mods |= CTRL,
            "alt" => mods |= ALT,
            "shift" => mods |= SHIFT,
            l if key.is_none() => key = Some((0x21..0x88u16).find(|k| name(*k).is_some_and(|n| n.eq_ignore_ascii_case(l)))?),
            _ => return None,
        }
    }
    key.filter(|_| enough(mods)).map(|k| (mods, k))
}
/// As it is shown: "Strg + Alt + B".
pub fn shown(s: &str) -> String {
    let one = |p: &str| {
        let own = match p {
            "Ctrl" => Some("Strg"),
            "Shift" => Some("Umschalt"),
            _ => NAMED.iter().find(|n| n.1 == p).map(|n| n.2),
        };
        own.filter(|_| german()).unwrap_or(p).to_string()
    };
    s.split('+').map(one).collect::<Vec<_>>().join(" + ")
}
/// One key alone with Ctrl belongs to the programs (Ctrl+C), with Alt to their menus.
fn enough(mods: u32) -> bool {
    mods.count_ones() >= 2
}

/// Would these keys write something? Ctrl+Alt is AltGr: @ and € must stay.
fn writes(mods: u32, vk: u16) -> bool {
    if mods & (CTRL | ALT) != CTRL | ALT {
        return false;
    }
    unsafe {
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None));
        let mut st = [0u8; 256];
        (st[VK_CONTROL.0 as usize], st[VK_MENU.0 as usize]) = (0x80, 0x80);
        if mods & SHIFT != 0 {
            st[VK_SHIFT.0 as usize] = 0x80;
        }
        let mut b = [0u16; 8];
        // 4: leaves the state of the keyboard alone; below 0: an accent waiting for its letter
        let n = ToUnicodeEx(vk as u32, MapVirtualKeyExW(vk as u32, MAPVK_VK_TO_VSC, Some(layout)), &st, &mut b, 4, Some(layout));
        n < 0 || n > 0 && b[0] >= 32
    }
}

pub enum Try {
    /// only Ctrl, Alt or Shift so far
    More,
    No(String),
    Yes(String),
}

impl crate::cfg::Config {
    pub fn give_hotkey(&mut self, target: &str, keys: String) {
        match self.hotkeys.iter_mut().find(|h| h.target.eq_ignore_ascii_case(target)) {
            Some(h) => h.keys = keys,
            None => self.hotkeys.push(Hotkey { target: target.into(), keys }),
        }
    }
}
impl App {
    pub fn hotkey_of(&self, target: &str) -> Option<&str> {
        self.cfg.hotkeys.iter().find(|h| h.target.eq_ignore_ascii_case(target)).map(|h| h.keys.as_str())
    }

    /// Tells Windows which keys are wanted now. One that another program has is tried again
    /// with the next change.
    pub fn set_hotkeys(&mut self, on: bool) {
        let want: Vec<Option<(u32, u16)>> = if on { self.cfg.hotkeys.iter().take(MAX).map(|h| parse(&h.keys)).collect() } else { Vec::new() };
        if want.len() == self.hot.len() && want.iter().zip(&self.hot).all(|(w, h)| *w == h.0 && h.1) {
            return;
        }
        let main = Some(self.main);
        unsafe {
            for i in 0..self.hot.len() {
                if self.hot[i].1 {
                    let _ = UnregisterHotKey(main, FIRST + i as i32);
                }
            }
            self.hot = want.into_iter().enumerate().map(|(i, w)| (w, w.is_some_and(|(m, k)| RegisterHotKey(main, FIRST + i as i32, HOT_KEY_MODIFIERS(m) | MOD_NOREPEAT, k as u32).is_ok()))).collect();
        }
    }
    pub fn hotkey_pressed(&mut self, id: usize) {
        if let Some(h) = id.checked_sub(FIRST as usize).and_then(|i| self.cfg.hotkeys.get(i)).cloned() {
            self.launch(&h.target, false);
        }
    }

    /// Keys pressed for `target`: can they be its shortcut?
    pub fn try_hotkey(&self, target: &str, mods: u32, vk: u16) -> Try {
        // the keys that are held, both the general ones and left and right
        if matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C | 0x14) {
            return Try::More;
        }
        let Some(t) = text(mods, vk) else {
            return Try::No(tr("Diese Taste geht nicht. Buchstaben, Ziffern, F-Tasten und Pfeile gehen.", "This key cannot be used. Letters, digits, F keys and arrows can.").into());
        };
        if !enough(mods) {
            return Try::No(tr("Bitte zwei von Strg, Alt und Umschalt dazu halten: Mit nur einer nimmst du den Programmen ihre eigenen Kürzel weg.", "Please hold two of Ctrl, Alt and Shift with it: with only one you would take the programs’ own shortcuts away.").into());
        }
        if writes(mods, vk) {
            return Try::No(format!("{}: {}", shown(&t), tr("Damit schreibt deine Tastatur ein Zeichen (AltGr). Bitte andere Tasten nehmen.", "Your keyboard writes a character with these (AltGr). Please choose others.")));
        }
        if let Some(h) = self.cfg.hotkeys.iter().find(|h| h.keys == t && !h.target.eq_ignore_ascii_case(target)) {
            return Try::No(format!("{}: {} {}", shown(&t), tr("Das startet schon", "This already starts"), self.app_name(&h.target)));
        }
        Try::Yes(t)
    }
    /// Is it free in Windows? Asked while our own are switched off.
    /// No room for one more; one that is there may still be changed.
    pub fn hotkeys_full(&self, target: &str) -> bool {
        self.cfg.hotkeys.len() >= MAX && self.hotkey_of(target).is_none()
    }
    pub fn hotkey_free(&self, keys: &str) -> bool {
        const TEST: i32 = FIRST - 1;
        parse(keys).is_some_and(|(m, k)| unsafe {
            let ok = RegisterHotKey(Some(self.main), TEST, HOT_KEY_MODIFIERS(m), k as u32).is_ok();
            if ok {
                let _ = UnregisterHotKey(Some(self.main), TEST);
            }
            ok
        })
    }
}

/// Ctrl, Alt and Shift as they are held now.
pub fn held() -> u32 {
    let m = crate::ui::mods();
    [(m.ctrl, CTRL), (m.alt, ALT), (m.shift, SHIFT)].iter().filter(|x| x.0).map(|x| x.1).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HWND;
    #[test]
    fn there_and_back() {
        for vk in 0..=255u16 {
            for m in [CTRL | ALT, CTRL | SHIFT, ALT | SHIFT, CTRL | ALT | SHIFT] {
                if let Some(t) = text(m, vk) {
                    assert_eq!(parse(&t), Some((m, vk)), "{t}");
                }
            }
        }
        assert_eq!(text(CTRL | ALT, 0x42).unwrap(), "Ctrl+Alt+B");
        // nothing that would take Ctrl+C or a single letter from everybody
        for s in ["", "B", "Ctrl+C", "Alt+F4", "Ctrl+Alt", "Ctrl+Alt+", "Ctrl+Alt+B+C", "Ctrl+Alt+Escape", "Win+E", "Ctrl+Alt+F25", "Ctrl+Ctrl+B"] {
            assert_eq!(parse(s), None, "{s}");
        }
        for k in [0x1B, 0x08, 0x0D, 0x20, 0x2E, 0x09] {
            assert_eq!(name(k), None);
        }
    }
    #[test]
    fn only_with_two_and_only_once() {
        let mut a = App::new(HWND::default(), crate::cfg::Loaded { cfg: Default::default(), locked: true, fresh: false }).unwrap();
        a.demo = true;
        let yes = |a: &App, t: &str, m, k| match a.try_hotkey(t, m, k) {
            Try::Yes(s) => Some(s),
            _ => None,
        };
        assert!(matches!(a.try_hotkey("x", CTRL | ALT, 0x12), Try::More));
        assert_eq!(yes(&a, "x", CTRL, 0x42), None);
        assert_eq!(yes(&a, "x", CTRL | SHIFT, 0x1B), None);
        let k = yes(&a, "x", CTRL | SHIFT, 0x42).unwrap();
        a.cfg.give_hotkey("x", k.clone());
        a.cfg.give_hotkey("X", k.clone());
        assert_eq!((a.cfg.hotkeys.len(), a.hotkey_of("X")), (1, Some("Ctrl+Shift+B")));
        // the same again for itself is fine, for another one not
        assert!(yes(&a, "x", CTRL | SHIFT, 0x42).is_some() && yes(&a, "y", CTRL | SHIFT, 0x42).is_none());
        a.hotkey_pressed(FIRST as usize);
        assert!(a.fx.iter().any(|x| matches!(x, crate::app::Fx::Go(crate::launch::Go::Open(t)) if t == "x")));
        a.fx.clear();
        a.hotkey_pressed(FIRST as usize + 1);
        a.hotkey_pressed(3);
        assert!(a.fx.is_empty());
    }
}
