//! The symbol on the start button, drawn from distances to lines so it is sharp at every size.
//! `t` runs from 0 (at rest) over 1 (mouse over) to 2 (menu open) and may lie in between.

use serde::{Deserialize, Serialize};

/// Premultiplied BGRA picture.
#[derive(Clone, Default)]
pub struct Img {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u32>,
    pub id: u64,
}

pub fn next_id() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Img {
    pub fn new(w: u32, h: u32, px: Vec<u32>) -> Img {
        Img { w, h, px, id: next_id() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Arrows,
    Diamond,
    Tiles,
    Dots,
    Ring,
    Bars,
    Image,
    Split,
    Chevrons,
    Triangle,
    Circle,
    Menu,
    Plus,
    Hex,
    Spark,
    Orbit,
    Layers,
    Levels,
    Blocks,
}

/// Soft light in several colours: (x, y, radius) as parts of width, height, height. Free of steps.
pub fn glow(w: u32, h: u32, base: u32, spots: &[(f32, f32, f32, u32)]) -> Vec<u32> {
    let ch = |c: u32| [(c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32];
    let mut seed = 0x9E37_79B9u32;
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut c = ch(base);
            for (sx, sy, r, k) in spots {
                let d = (x as f32 - sx * w as f32).hypot(y as f32 - sy * h as f32) / (r * h as f32);
                if d < 1.0 {
                    let t = (1.0 - d * d).powi(2) * 0.85;
                    let k = ch(*k);
                    for i in 0..3 {
                        c[i] += (k[i] - c[i]) * t;
                    }
                }
            }
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let n = (seed & 0xFFFF) as f32 / 65536.0;
            out.push(c.iter().fold(0xFF, |a, v| a << 8 | (v + n).min(255.0) as u32));
        }
    }
    out
}

impl Style {
    pub const ALL_DEMO: [Style; 4] = [Style::Arrows, Style::Diamond, Style::Dots, Style::Tiles];
}
pub const STYLES: [Style; 19] = [
    Style::Arrows,
    Style::Diamond,
    Style::Tiles,
    Style::Dots,
    Style::Ring,
    Style::Bars,
    Style::Split,
    Style::Chevrons,
    Style::Triangle,
    Style::Circle,
    Style::Menu,
    Style::Plus,
    Style::Hex,
    Style::Spark,
    Style::Orbit,
    Style::Layers,
    Style::Levels,
    Style::Blocks,
    Style::Image,
];
/// The gold of the logo.
pub const GOLD: u32 = 0xF0BB62;

type P = (f32, f32);

fn seg(p: P, a: P, b: P) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = dx * dx + dy * dy;
    let t = if l > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}
fn rbox(p: P, c: P, half: P, r: f32) -> f32 {
    let q = ((p.0 - c.0).abs() - half.0 + r, (p.1 - c.1).abs() - half.1 + r);
    q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - r
}
/// Turned around `c` by `a` (radians).
fn turned(p: P, c: P, a: f32) -> P {
    let (s, k) = a.sin_cos();
    let (x, y) = (p.0 - c.0, p.1 - c.1);
    (c.0 + x * k + y * s, c.1 - x * s + y * k)
}
/// An angle "^" with its tip `rise` above `at` (below when negative).
fn angle(p: P, at: P, half: f32, rise: f32) -> f32 {
    let tip = (at.0, at.1 - rise);
    seg(p, tip, (at.0 - half, at.1 + rise)).min(seg(p, tip, (at.0 + half, at.1 + rise)))
}
/// How much of a pixel lies inside, from 4 × 4 places in it.
fn part(p: P, inside: impl Fn(P) -> bool) -> f32 {
    (0..16).filter(|i| inside((p.0 - 0.375 + (i % 4) as f32 * 0.25, p.1 - 0.375 + (i / 4) as f32 * 0.25))).count() as f32 / 16.0
}
fn mixp(a: P, b: P, t: f32) -> P {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// Coverage 0..1 of every pixel in a square of `n` pixels.
pub fn coverage(style: Style, t: f32, n: u32) -> Vec<f32> {
    let s = n as f32;
    let c = s / 2.0;
    let mut out = vec![0f32; (n * n) as usize];
    let t = t.clamp(0.0, 2.0);
    let hover = 1.0 - (t - 1.0).abs();
    let open = (t - 1.0).max(0.0);
    let mut put = |f: &dyn Fn(P) -> f32| {
        for y in 0..n {
            for x in 0..n {
                let o = &mut out[(y * n + x) as usize];
                *o = o.max(f((x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0));
            }
        }
    };
    match style {
        Style::Arrows => {
            // up at rest, both halves as a diamond, down when open
            let half = s * 0.40;
            let w = (s * 0.075).max(0.9);
            let (up, down) = ((2.0 - t).min(1.0), t.min(1.0));
            let lift = half * 0.5;
            // each half sits in the middle when alone and at its place in the diamond together
            let yu = c + lift * (1.0 - down);
            let yd = c - lift * (1.0 - up);
            if up > 0.0 {
                put(&|p| {
                    let tip = (c, yu - half);
                    let a = mixp(tip, (c - half, yu), up);
                    let b = mixp(tip, (c + half, yu), up);
                    (w + 0.5 - seg(p, tip, a).min(seg(p, tip, b))) * up.min(1.0)
                });
            }
            if down > 0.0 {
                put(&|p| {
                    let tip = (c, yd + half);
                    let a = mixp(tip, (c - half, yd), down);
                    let b = mixp(tip, (c + half, yd), down);
                    (w + 0.5 - seg(p, tip, a).min(seg(p, tip, b))) * down.min(1.0)
                });
            }
        }
        Style::Diamond => {
            let half = s * (0.36 + 0.04 * hover);
            let core = s * (0.10 + 0.09 * hover + 0.16 * open);
            let w = (s * 0.07).max(0.9);
            put(&|p| {
                let d = ((p.0 - c).abs() + (p.1 - c).abs()) * std::f32::consts::FRAC_1_SQRT_2;
                let ring = w * 0.5 + 0.5 - (d - half * 0.78).abs() + w * 0.4;
                ring.max(core * 0.8 + 0.5 - d)
            });
        }
        Style::Tiles => {
            let gap = (s * (0.05 + 0.03 * hover)).max(0.5);
            let q = (s * 0.42 - gap) / 2.0;
            let r = s * (0.03 + 0.05 * hover + 0.12 * open);
            for (i, j) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                put(&|p| 0.5 - rbox(p, (c + i * (gap + q), c + j * (gap + q)), (q, q), r.min(q)));
            }
        }
        Style::Dots => {
            let r = s * (0.085 + 0.015 * hover);
            let step = s * (0.29 + 0.02 * hover - 0.03 * open);
            for i in -1..=1 {
                for j in -1..=1 {
                    let grow = if (i == 0) != (j == 0) || i == 0 { 1.0 } else { 1.0 - 0.5 * open };
                    put(&|p| r * grow + 0.5 - (p.0 - c - i as f32 * step).hypot(p.1 - c - j as f32 * step));
                }
            }
        }
        Style::Ring => {
            let r = s * (0.34 + 0.03 * hover);
            let w = (s * 0.075).max(0.9);
            let core = s * (0.07 + 0.05 * hover + 0.10 * open);
            put(&|p| {
                let d = (p.0 - c).hypot(p.1 - c);
                (w + 0.5 - (d - r).abs()).max(core + 0.5 - d)
            });
        }
        Style::Bars => {
            let w = (s * 0.07).max(0.9);
            let half = s * 0.36;
            let step = s * 0.25 * (1.0 - 0.0 * open);
            for (i, len) in [(-1.0f32, 1.0f32), (0.0, 0.66 + 0.34 * hover.max(open)), (1.0, 0.82 + 0.18 * hover.max(open))] {
                put(&|p| w + 0.5 - seg(p, (c - half, c + i * step), (c - half + 2.0 * half * len, c + i * step)));
            }
        }
        Style::Split => {
            // the logo: the half that counts is full, the other one pale
            let half = s * (0.40 + 0.04 * hover);
            let gap = s * (0.05 + 0.02 * hover);
            put(&|p| {
                let (dx, dy) = ((p.0 - c).abs(), (p.1 - c).abs());
                let d = ((dx + dy - half) * std::f32::consts::FRAC_1_SQRT_2).max(gap - dy);
                (0.5 - d).clamp(0.0, 1.0) * if p.1 < c { 1.0 - 0.5 * open } else { 0.5 + 0.5 * t.min(1.0) }
            });
        }
        Style::Chevrons => {
            let w = (s * 0.07).max(0.9);
            let rise = s * 0.10 * (1.0 - 2.0 * open);
            let off = s * (0.15 + 0.035 * hover);
            put(&|p| w + 0.5 - angle(p, (c, c - off), s * 0.34, rise).min(angle(p, (c, c + off), s * 0.34, rise)));
        }
        Style::Triangle => {
            let k = s * (0.36 + 0.05 * hover);
            put(&|p| {
                part(p, |p| {
                    let q = turned(p, (c, c), open * std::f32::consts::PI);
                    let y = q.1 - c + k * 0.8;
                    y > 0.0 && y < k * 1.6 && (q.0 - c).abs() < y * 0.66
                })
            });
        }
        Style::Circle => {
            let w = (s * 0.055).max(0.8);
            let r = s * (0.37 + 0.04 * hover);
            put(&|p| {
                let ring = ((p.0 - c).hypot(p.1 - c) - r).abs();
                w + 0.5 - ring.min(angle(p, (c, c), s * 0.16, s * 0.075 * (1.0 - 2.0 * open)))
            });
        }
        Style::Menu => {
            let w = (s * 0.06).max(0.9);
            let half = s * 0.35;
            let off = s * (0.25 - 0.05 * hover) * (1.0 - open);
            let a = open * std::f32::consts::FRAC_PI_4;
            put(&|p| {
                let line = |y: f32, a: f32| {
                    let q = turned(p, (c, y), a);
                    seg(q, (c - half, y), (c + half, y))
                };
                let mid = half * (1.0 - open);
                let m = if mid > 0.2 { seg(p, (c - mid, c), (c + mid, c)) } else { s };
                w + 0.5 - line(c - off, a).min(line(c + off, -a)).min(m)
            });
        }
        Style::Plus => {
            let w = (s * 0.07).max(0.9);
            let half = s * (0.31 + 0.06 * hover);
            put(&|p| {
                let q = turned(p, (c, c), open * std::f32::consts::FRAC_PI_4);
                w + 0.5 - seg(q, (c - half, c), (c + half, c)).min(seg(q, (c, c - half), (c, c + half)))
            });
        }
        Style::Hex => {
            let w = (s * 0.055).max(0.8);
            let r = s * (0.34 + 0.03 * hover);
            let core = s * (0.09 * t.min(1.0) + 0.09 * open);
            put(&|p| {
                let (x, y) = ((p.0 - c).abs(), (p.1 - c).abs());
                let d = x.max(x * 0.5 + y * 0.866) - r;
                (w + 0.5 - d.abs()).max(if core > 0.0 { core + 0.5 - (p.0 - c).hypot(p.1 - c) } else { 0.0 })
            });
        }
        Style::Spark => {
            let r = s * (0.44 + 0.05 * hover);
            put(&|p| {
                part(p, |p| {
                    let q = turned(p, (c, c), open * std::f32::consts::FRAC_PI_4);
                    ((q.0 - c).abs() / r).powf(0.58) + ((q.1 - c).abs() / r).powf(0.58) < 1.0
                })
            });
        }
        Style::Orbit => {
            let w = (s * 0.055).max(0.8);
            let (r, core) = (s * 0.32, s * (0.13 + 0.02 * hover));
            // the planet travels from the top over the right to the bottom
            let a = (t - 1.0) * std::f32::consts::FRAC_PI_2;
            let at = (c + r * a.cos(), c + r * a.sin());
            put(&|p| {
                let d = (p.0 - at.0).hypot(p.1 - at.1);
                let ring = w + 0.5 - ((p.0 - c).hypot(p.1 - c) - r).abs();
                // a narrow gap sets the planet apart
                (core + 0.5 - d).max(ring.min(d - core - s * 0.05))
            });
        }
        Style::Layers => {
            let w = (s * 0.045).max(0.7);
            let up = s * 0.03 * hover;
            for (k, flip) in [(1.0 - open, 1.0), (open, -1.0)] {
                if k > 0.0 {
                    put(&|p| {
                        let q = (p.0, c + (p.1 - c) * flip);
                        let top = ((q.0 - c).abs() * 0.5 + (q.1 - (c - s * 0.18 - up)).abs() - s * 0.20) * 0.894;
                        let low = angle(q, (c, c + s * 0.10), s * 0.38, -s * 0.095).min(angle(q, (c, c + s * 0.27 + up), s * 0.38, -s * 0.095));
                        (0.5 - top).max(w + 0.5 - low).clamp(0.0, 1.0) * k
                    });
                }
            }
        }
        Style::Levels => {
            let w = (s * 0.055).max(0.9);
            const H: [[f32; 3]; 4] = [[0.28, 0.55, 0.72], [0.56, 0.74, 0.40], [0.42, 0.58, 0.58], [0.72, 0.80, 0.28]];
            for (i, h) in H.iter().enumerate() {
                let v = if t < 1.0 { h[0] + (h[1] - h[0]) * t } else { h[1] + (h[2] - h[1]) * open };
                let x = c + (i as f32 - 1.5) * s * 0.22;
                put(&|p| w + 0.5 - seg(p, (x, s * 0.84), (x, s * (0.86 - v))));
            }
        }
        Style::Blocks => {
            let q = s * (0.155 + 0.01 * hover);
            let off = s * (0.20 + 0.02 * hover);
            for (i, j) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                put(&|p| 0.5 - rbox(p, (c + i * off, c + j * off), (q, q), s * 0.03));
            }
            let w = (s * 0.055).max(0.8);
            put(&|p| w + 0.5 - angle(p, (c + off, c - off), s * 0.14, s * 0.065 * (1.0 - 2.0 * open)));
        }
        Style::Image => {}
    }
    out
}

pub fn premul(rgb: u32, a: f32) -> u32 {
    let a = a.clamp(0.0, 1.0);
    let f = |s: u32| ((rgb >> s & 255) as f32 * a + 0.5) as u32;
    ((a * 255.0 + 0.5) as u32) << 24 | f(16) << 16 | f(8) << 8 | f(0)
}

pub fn render(style: Style, t: f32, n: u32, rgb: u32) -> Img {
    Img::new(n, n, coverage(style, t, n).into_iter().map(|a| premul(rgb, a)).collect())
}

/// The program's own logo: a diamond in two halves, gold on a black tile (as in assets/GimboStart.ico).
pub fn logo(n: u32) -> Img {
    let s = n as f32;
    let c = s / 2.0;
    let mix = |a: u32, b: u32, t: f32| [16, 8, 0].iter().fold(0, |o, i| o << 8 | ((a >> i & 255) as f32 * (1.0 - t) + (b >> i & 255) as f32 * t) as u32);
    let mut px = Vec::with_capacity((n * n) as usize);
    for y in 0..n {
        for x in 0..n {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let t = (p.0 + p.1) / (2.0 * s);
            let tile = premul(mix(0x423C42, 0x1C1A22, t), 0.5 - rbox(p, (c, c), (c, c), s * 0.22));
            // inside the diamond and beyond the gap in its middle
            let (dx, dy) = ((p.0 - c).abs(), (p.1 - c).abs());
            let d = ((dx + dy - s * 0.36) * std::f32::consts::FRAC_1_SQRT_2).max(s * 0.045 - dy);
            let a = (0.5 - d).clamp(0.0, 1.0) * if p.1 < c { 1.0 } else { 0.5 };
            px.push(over(tile, premul(mix(0xFAD482, 0xE4A242, t), a)));
        }
    }
    Img::new(n, n, px)
}

/// Premultiplied source over premultiplied destination.
pub fn over(dst: u32, src: u32) -> u32 {
    let ia = 255 - (src >> 24);
    let f = |s: u32| {
        let v = (dst >> s & 255) * ia + 127;
        ((v + (v >> 8)) >> 8) + (src >> s & 255)
    };
    f(24).min(255) << 24 | f(16).min(255) << 16 | f(8).min(255) << 8 | f(0).min(255)
}

/// A picture of three states below each other (rest, mouse over, open) or of one state only.
pub fn frames(img: &Img) -> u32 {
    // three square cells or close to it: 19 × 56 as well as 48 × 144
    if img.w > 0 && img.h as f32 / img.w as f32 > 2.4 { 3 } else { 1 }
}

/// The longer side of one state.
pub fn cell(img: &Img) -> u32 {
    img.w.max(img.h.div_ceil(frames(img)))
}

/// The state's cell, scaled to fit into `n` pixels (averaging the source, so shrinking stays smooth).
pub fn from_picture(img: &Img, state: u32, n: u32) -> Img {
    let k = frames(img);
    if img.w == 0 || img.h == 0 || n == 0 {
        return Img::default();
    }
    // whole rows: one in between belongs to this state or to the next one, not to both
    let row = |s: u32| (img.h as f32 * s as f32 / k as f32).round();
    let state = state.min(k - 1);
    let top = row(state);
    let (cw, ch) = (img.w as f32, row(state + 1) - top);
    // all states in the same size and at the same place
    let most = cell(img) as f32;
    let scale = n as f32 / most;
    let (ox, oy) = ((n as f32 - cw * scale) / 2.0, (n as f32 - img.h.div_ceil(k) as f32 * scale) / 2.0);
    // at its own size every pixel stays what it is
    let (ox, oy) = if most == n as f32 { (ox.floor(), oy.floor()) } else { (ox, oy) };
    let mut px = vec![0u32; (n * n) as usize];
    for y in 0..n {
        for x in 0..n {
            let (x0, x1) = ((x as f32 - ox) / scale, (x as f32 + 1.0 - ox) / scale);
            let (y0, y1) = ((y as f32 - oy) / scale, (y as f32 + 1.0 - oy) / scale);
            if x1 <= 0.0 || y1 <= 0.0 || x0 >= cw || y0 >= ch {
                continue;
            }
            let area = (x1 - x0) * (y1 - y0);
            let mut sum = [0f32; 4];
            let (sy0, sy1) = ((top + y0.max(0.0)) as u32, ((top + y1.min(ch)).ceil() as u32).min(img.h));
            for sy in sy0..sy1 {
                let hy = (sy as f32 + 1.0).min(top + y1) - (sy as f32).max(top + y0);
                for sx in x0.max(0.0) as u32..(x1.min(cw).ceil() as u32).min(img.w) {
                    let hx = (sx as f32 + 1.0).min(x1) - (sx as f32).max(x0);
                    let w = hx.max(0.0) * hy.max(0.0);
                    let c = img.px[(sy * img.w + sx) as usize];
                    for (i, s) in sum.iter_mut().enumerate() {
                        *s += (c >> (i * 8) & 255) as f32 * w;
                    }
                }
            }
            let f = |i: usize| ((sum[i] / area + 0.5) as u32).min(255) << (i * 8);
            px[(y * n + x) as usize] = f(0) | f(1) | f(2) | f(3);
        }
    }
    Img::new(n, n, px)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn half(v: &[f32], n: usize, lower: bool) -> f32 {
        v.iter().enumerate().filter(|(i, _)| (i / n >= n / 2) == lower).map(|(_, a)| a).sum()
    }
    #[test]
    fn arrows_point_up_then_down() {
        // the tip of the up arrow: the top row that is hit is narrow and in the middle
        for (t, first_is_tip) in [(0.0, true), (2.0, false)] {
            let v = coverage(Style::Arrows, t, 40);
            let rows: Vec<usize> = (0..40).filter(|y| v[y * 40..y * 40 + 40].iter().any(|a| *a > 0.5)).collect();
            let width = |y: usize| {
                let r = &v[y * 40..y * 40 + 40];
                r.iter().rposition(|a| *a > 0.5).unwrap() - r.iter().position(|a| *a > 0.5).unwrap()
            };
            let (a, b) = (width(rows[0]), width(*rows.last().unwrap()));
            assert_eq!(a < b, first_is_tip, "{t}: {a} {b}");
        }
        let d = coverage(Style::Arrows, 1.0, 40);
        assert!((half(&d, 40, true) - half(&d, 40, false)).abs() < 1.0);
    }
    #[test]
    fn every_style_draws_in_every_state() {
        for st in STYLES.into_iter().filter(|s| *s != Style::Image) {
            for t in [0.0, 0.4, 1.0, 1.5, 2.0] {
                for n in [12, 16, 24, 48] {
                    let v = coverage(st, t, n);
                    let s: f32 = v.iter().sum();
                    assert!(s > (n * n) as f32 * 0.05 && s < (n * n) as f32 * 0.9, "{st:?} {t} {n}: {s}");
                }
            }
        }
    }
    #[test]
    fn logo_is_gold_on_black() {
        for n in [24, 36, 48] {
            let i = logo(n);
            let at = |x: u32, y: u32| i.px[(y * n + x) as usize];
            assert_eq!(at(0, 0) >> 24, 0, "{n}: round corners");
            let (up, gap, down) = (at(n / 2, n / 3), at(n / 2, n / 2), at(n / 2, n * 2 / 3));
            assert!(up >> 16 & 255 > 200 && gap >> 16 & 255 < 110, "{n}: {up:x} {gap:x}");
            assert!((down >> 16 & 255) < (up >> 16 & 255) && (down >> 16 & 255) > (gap >> 16 & 255), "{n}: {down:x}");
        }
    }
    #[test]
    fn strip_of_three() {
        let mut px = vec![0xFFFF0000u32; 19 * 19];
        px.extend(vec![0xFF00FF00u32; 19 * 18]);
        px.extend(vec![0xFF0000FFu32; 19 * 19]);
        let i = Img::new(19, 56, px);
        assert_eq!(frames(&i), 3);
        let mid = |s| from_picture(&i, s, 20).px[10 * 20 + 10];
        assert_eq!((mid(0), mid(1), mid(2)), (0xFFFF0000, 0xFF00FF00, 0xFF0000FF));
        assert_eq!(frames(&Img::new(64, 64, vec![0; 4096])), 1);
    }
    #[test]
    fn no_state_shows_a_row_of_the_next_one() {
        for (w, h) in [(19u32, 56u32), (18, 56), (19, 55), (48, 144)] {
            // each pixel in the colour of the state it belongs to
            let px = (0..h).flat_map(|y| vec![[0xFFFF0000u32, 0xFF00FF00, 0xFF0000FF][(0..3).rev().find(|s| y >= (h as f32 * *s as f32 / 3.0).round() as u32).unwrap()]; w as usize]).collect();
            let i = Img::new(w, h, px);
            for n in [19, 24, 40] {
                for s in 0..3u32 {
                    let p = from_picture(&i, s, n).px;
                    let other = |c: &u32| [0, 1, 2].into_iter().filter(|o| *o != s).any(|o| c >> (16 - 8 * o) & 255 > 0);
                    assert!(p.iter().filter(|c| **c >> 24 > 0).count() > (n * n) as usize / 2 && !p.iter().any(other), "{w}x{h} {n} {s}");
                }
            }
        }
    }
    #[test]
    fn blending() {
        assert_eq!(over(0xFF102030, 0), 0xFF102030);
        assert_eq!(over(0xFF102030, 0xFFFFFFFF), 0xFFFFFFFF);
        assert_eq!(over(0, 0x80404040), 0x80404040);
    }
    #[test]
    fn a_picture_of_the_right_size_stays_sharp() {
        let line = |y: u32| if y % 2 == 0 { 0xFF000000 } else { 0xFFFFFFFF };
        for (w, h, n) in [(24, 21, 24), (19, 56, 19), (18, 56, 19)] {
            let i = Img::new(w, h, (0..h).flat_map(|y| vec![line(y); w as usize]).collect());
            for state in 0..3 {
                assert!(from_picture(&i, state, n).px.iter().all(|c| [0, 0xFF000000, 0xFFFFFFFF].contains(c)), "{w}x{h} {state}");
            }
        }
    }
}
