//! Ready-made designs, and pictures behind the menu with their effects.

use crate::cfg::*;
use crate::symbol::{Img, premul};
use crate::ui::{Theme, contrast};
use crate::util::{self, tr};

type Setup = fn(&mut Config);

/// Every design starts from the standard look, so none leaves traces of the one before.
pub fn designs() -> [(&'static str, Setup); 11] {
    fn pic(c: &mut Config, e: Effect, strength: u32) {
        (c.wallpaper, c.effect, c.picture_strength) = (true, e, strength);
        (c.mode, c.glass) = (Mode::Dark, Glass::Solid);
    }
    fn two(c: &mut Config, a: u32, b: u32, accent: u32) {
        (c.color, c.color2, c.accent, c.glass) = (Some(a), Some(b), Some(accent), Glass::Solid);
    }
    [
        (tr("Standard", "Standard"), |_| {}),
        (tr("Bild, Milchglas", "Picture, frosted"), |c| pic(c, Effect::Blur, 70)),
        (tr("Bild, dunkler Rand", "Picture, dark edge"), |c| pic(c, Effect::Vignette, 60)),
        (tr("Bild, Graustufen", "Picture, greyscale"), |c| pic(c, Effect::Gray, 60)),
        (tr("Bild, abgedunkelt", "Picture, dimmed"), |c| pic(c, Effect::Dim, 80)),
        (tr("Bild, violett", "Picture, violet"), |c| {
            pic(c, Effect::Blur, 35);
            c.color = Some(0x4A1F6B);
            c.accent = Some(0xD79BF0);
        }),
        ("Gold", |c| {
            two(c, 0x2C2A30, 0x141217, 0xD9A24D);
            c.ink = Some(0xF3CD86);
        }),
        (tr("Nordlicht", "Northern lights"), |c| two(c, 0x0F4A4A, 0x271A4F, 0x5FE0B0)),
        (tr("Papier", "Paper"), |c| {
            two(c, 0xF5ECDC, 0xEADBC2, 0xB5651D);
            c.ink = Some(0x33291A);
        }),
        (tr("Mitternacht", "Midnight"), |c| two(c, 0x16224A, 0x080A14, 0x7AA2FF)),
        ("Retro", |c| {
            two(c, RETRO, RETRO, 0x1B3FA0);
            c.corner = Corner::Square;
        }),
    ]
}
const RETRO: u32 = 0xC3C7CB;
/// Light and dark edges like windows had once.
pub fn is_retro(c: &Config) -> bool {
    c.color == Some(RETRO) && c.corner == Corner::Square
}
pub fn design(n: usize) -> Option<Config> {
    let mut c = Config::default();
    designs().get(n)?.1(&mut c);
    Some(c)
}

/// The file of Windows' wallpaper as it is shown, and when it was last changed.
pub fn wallpaper() -> Option<(String, u64)> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    let copy = util::expand(r"%APPDATA%\Microsoft\Windows\Themes\TranscodedWallpaper");
    let of = |p: String| {
        let m = std::fs::metadata(&p).ok().filter(|m| m.is_file())?;
        let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        Some((p, t))
    };
    // no wallpaper but a plain colour: the copy of the last one is still there
    let set = util::reg_str(HKEY_CURRENT_USER, r"Control Panel\Desktop", "WallPaper").filter(|s| !s.trim().is_empty())?;
    of(copy).or_else(|| if util::is_remote(&set) { None } else { of(set) })
}

/// Reads a picture with its effect, no larger than needed.
pub fn read(path: &str, e: Effect) -> Option<Img> {
    crate::gfx::load_picture(path, if e == Effect::Blur { 220 } else { 1200 }).map(|i| apply(i, e))
}

pub fn apply(mut i: Img, e: Effect) -> Img {
    match e {
        Effect::Plain | Effect::Vignette => {}
        Effect::Blur => {
            let r = (i.w.max(i.h) / 28).max(1) as usize;
            for _ in 0..2 {
                i.px = smear(&i.px, i.w as usize, i.h as usize, r);
                i.px = smear(&i.px, i.h as usize, i.w as usize, r);
            }
        }
        Effect::Gray => i.px.iter_mut().for_each(|c| {
            let l = ((*c >> 16 & 255) * 54 + (*c >> 8 & 255) * 183 + (*c & 255) * 19) >> 8;
            *c = *c & 0xFF00_0000 | l << 16 | l << 8 | l;
        }),
        Effect::Dim => i.px.iter_mut().for_each(|c| {
            let f = |s: u32| ((*c >> s & 255) * 115 >> 8) << s;
            *c = *c & 0xFF00_0000 | f(16) | f(8) | f(0);
        }),
    }
    Img::new(i.w, i.h, i.px)
}

/// Averages every line over 2r+1 pixels and turns the picture on its side; twice is a blur.
fn smear(v: &[u32], w: usize, h: usize, r: usize) -> Vec<u32> {
    let mut o = vec![0; v.len()];
    let n = 2 * r as u32 + 1;
    let at = |l: &[u32], i: isize| l[i.clamp(0, w as isize - 1) as usize];
    for y in 0..h {
        let l = &v[y * w..(y + 1) * w];
        let mut sum = [0u32; 4];
        for i in -(r as isize)..=r as isize {
            let c = at(l, i);
            sum.iter_mut().enumerate().for_each(|(k, s)| *s += c >> (k * 8) & 255);
        }
        for x in 0..w {
            o[x * h + y] = sum.iter().enumerate().fold(0, |a, (k, s)| a | (s / n) << (k * 8));
            let (gone, new) = (at(l, x as isize - r as isize), at(l, x as isize + r as isize + 1));
            sum.iter_mut().enumerate().for_each(|(k, s)| *s = *s + (new >> (k * 8) & 255) - (gone >> (k * 8) & 255));
        }
    }
    o
}

/// How dark and how bright a picture gets, leaving out single spots.
pub fn range(i: &Img) -> (u8, u8) {
    let mut n = [0usize; 256];
    i.px.iter().for_each(|c| n[(((*c >> 16 & 255) * 54 + (*c >> 8 & 255) * 183 + (*c & 255) * 19) >> 8).min(255) as usize] += 1);
    let part = i.px.len() / 25;
    let end = |back: bool| {
        let mut sum = 0;
        let at = |k: &usize| { sum += n[*k]; sum > part };
        if back { (0..256).rev().find(at) } else { (0..256).find(at) }.unwrap_or(0) as u8
    };
    (end(false), end(true))
}
/// How strong a picture may be so that the text on it can still be read.
pub fn most(t: &Theme, (low, high): (u8, u8)) -> f32 {
    let grey = |v: u8| crate::gfx::hex(v as u32 * 0x010101);
    let bad = if t.dark { grey(high) } else { grey(low) };
    (1..=20).rev().map(|i| i as f32 / 20.0).find(|k| contrast(t.text, t.base.mix(bad, *k)) >= 4.5).unwrap_or(0.05)
}

/// A design in small, for choosing it.
pub fn sample(n: usize, w: u32, h: u32) -> Option<Img> {
    design(n).map(|c| sample_of(&c, None, w, h))
}
/// `pic`: the design's own picture, if it has been read.
pub fn sample_of(c: &Config, pic: Option<&Img>, w: u32, h: u32) -> Img {
    let t = Theme::menu(c);
    let mix = |a: u32, b: u32, k: f32| crate::gfx::hex(a).mix(crate::gfx::hex(b), k).0 & 0xFF_FFFF | 0xFF00_0000;
    let pic = pic.filter(|p| !c.wallpaper && p.w > 0 && p.h > 0);
    if !c.wallpaper && pic.is_none() {
        let b = c.color2.unwrap_or(t.base.0);
        return Img::new(w, h, (0..w * h).map(|i| mix(t.base.0, b, (i / w) as f32 / h as f32)).collect());
    }
    let v = if let Some(p) = pic {
        // filling it, as behind the menu
        let k = (p.w as f32 / w as f32).min(p.h as f32 / h as f32);
        let (x0, y0) = ((p.w as f32 - w as f32 * k) / 2.0, (p.h as f32 - h as f32 * k) / 2.0);
        (0..w * h).map(|i| p.px[((y0 + ((i / w) as f32 + 0.5) * k) as u32).min(p.h - 1) as usize * p.w as usize + ((x0 + ((i % w) as f32 + 0.5) * k) as u32).min(p.w - 1) as usize] | 0xFF00_0000).collect()
    } else { crate::symbol::glow(w, h, 0x27507A, &[(0.15, 0.95, 0.8, 0xE8834A), (0.9, 0.15, 0.8, 0x35B3A2), (0.75, 1.0, 0.6, 0xF2C04E), (0.35, 0.1, 0.5, 0x5B7BD0)]) };
    let mut i = apply(Img::new(w, h, v), c.effect);
    let k = (c.picture_strength as f32 / 100.0).min(most(&t, range(&i)));
    i.px.iter_mut().for_each(|p| *p = mix(t.base.0, *p, k));
    if c.effect == Effect::Vignette {
        let v = vignette(t.base.0);
        for y in 0..h {
            for x in 0..w {
                let o = &mut i.px[(y * w + x) as usize];
                *o = crate::symbol::over(*o, v.px[(y * v.h / h * v.w + x * v.w / w) as usize]) | 0xFF00_0000;
            }
        }
    }
    Img::new(w, h, i.px)
}

/// Clear in the middle, `rgb` towards the edges; stretched over the menu.
pub fn vignette(rgb: u32) -> Img {
    const N: u32 = 64;
    let mut px = Vec::with_capacity((N * N) as usize);
    for y in 0..N {
        for x in 0..N {
            let f = |v: u32| (v as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let d = (f(x).powi(4) + f(y).powi(4)).powf(0.25);
            let k = ((d - 0.35) / 0.65).clamp(0.0, 1.0);
            px.push(premul(rgb, k * k * (3.0 - 2.0 * k) * 0.85));
        }
    }
    Img::new(N, N, px)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_design_can_be_read() {
        for (i, (n, _)) in designs().iter().enumerate() {
            let c = design(i).unwrap();
            let t = crate::ui::Theme::menu(&c);
            for g in [c.color, c.color2].into_iter().flatten().map(crate::gfx::hex) {
                assert!(crate::ui::contrast(t.text, g) >= 4.5 && crate::ui::contrast(t.text2, g) >= 4.0, "{n}: {} {}", crate::ui::contrast(t.text, g), crate::ui::contrast(t.text2, g));
            }
            let mut mine = Config { rows: 9, note: "x".into(), ..Default::default() };
            mine.look_like(&c);
            assert_eq!((mine.rows, mine.note.as_str(), mine.color), (9, "x", c.color));
        }
        assert!(design(99).is_none() && sample(99, 9, 9).is_none());
        for n in 0..designs().len() {
            assert_eq!(sample(n, 40, 30).unwrap().px.len(), 1200);
        }
    }
    #[test]
    fn text_stays_readable_on_any_picture() {
        let c = design(1).unwrap();
        let t = Theme::menu(&c);
        let white = Img::new(10, 10, vec![0xFFFF_FFFF; 100]);
        let k = most(&t, range(&white));
        assert!(k < 0.6 && contrast(t.text, t.base.mix(crate::gfx::hex(0xFFFFFF), k)) >= 4.5);
        let night = Img::new(10, 10, (0..100).map(|i| if i < 3 { 0xFFFF_FFFF } else { 0xFF10_1010 }).collect());
        assert_eq!((range(&night), most(&t, range(&night))), ((16, 16), 1.0));
    }
    #[test]
    fn effects_keep_the_size() {
        let i = Img::new(5, 3, (0..15).map(|v| 0xFF00_0000 | v * 0x0F0A05).collect());
        for e in Effect::ALL {
            let o = apply(i.clone(), *e);
            assert_eq!((o.w, o.h, o.px.len()), (5, 3, 15));
            assert!(o.px.iter().all(|c| c >> 24 == 255), "{e:?}");
        }
        let even = apply(Img::new(9, 4, vec![0xFF40_80C0; 36]), Effect::Blur);
        assert!(even.px.iter().all(|c| *c == 0xFF40_80C0));
        let g = apply(i, Effect::Gray).px[14];
        assert!(g & 255 == g >> 8 & 255 && g & 255 == g >> 16 & 255);
    }
}
