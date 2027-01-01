//! Drawing with Direct2D on the processor into a bitmap in memory: no graphics driver is loaded,
//! which keeps the program small. One `Gfx` serves all windows of the thread. Units are DIPs.

use std::collections::HashMap;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::core::{Interface, PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::symbol::Img;
use crate::util;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub const fn rc(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn inset(&self, dx: f32, dy: f32) -> Rect {
        rc(self.x + dx, self.y + dy, self.w - 2.0 * dx, self.h - 2.0 * dy)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

/// RRGGBB with alpha.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Color(pub u32, pub f32);
pub const fn hex(v: u32) -> Color {
    Color(v, 1.0)
}
impl Color {
    pub fn a(self, a: f32) -> Color {
        Color(self.0, a)
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let f = |s: u32| {
            let (a, b) = ((self.0 >> s & 255) as f32, (o.0 >> s & 255) as f32);
            ((a + (b - a) * t + 0.5) as u32).min(255) << s
        };
        Color(f(16) | f(8) | f(0), self.1 + (o.1 - self.1) * t)
    }
    /// Relative luminance after WCAG.
    pub fn lum(self) -> f32 {
        let f = |s: u32| {
            let c = (self.0 >> s & 255) as f32 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0)
    }
    fn d2d(self) -> D2D1_COLOR_F {
        let f = |s: u32| (self.0 >> s & 255) as f32 / 255.0;
        D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: self.1 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Al {
    L,
    C,
    R,
}

/// Font: size in tenths of a DIP, weight, kind.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fnt {
    size: u16,
    weight: u16,
    glyph: bool,
    italic: bool,
    wrap: bool,
}
pub const fn f(size: f32) -> Fnt {
    Fnt { size: (size * 10.0) as u16, weight: 400, glyph: false, italic: false, wrap: false }
}
impl Fnt {
    pub const fn semi(self) -> Fnt {
        Fnt { weight: 600, ..self }
    }
    pub const fn italic(self) -> Fnt {
        Fnt { italic: true, ..self }
    }
    pub const fn wrap(self) -> Fnt {
        Fnt { wrap: true, ..self }
    }
}

/// A bitmap in memory that GDI and Direct2D both reach.
pub struct Surface {
    pub dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Surface {
    pub fn new(w: i32, h: i32) -> Option<Surface> {
        let (w, h) = (w.clamp(1, 16_000), h.clamp(1, 16_000));
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bmp.into());
            Some(Surface { dc, bmp, old, bits: bits as *mut u32, w, h })
        }
    }
    pub fn px(&mut self) -> &mut [u32] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }
    pub fn blit(&self, to: HDC) {
        unsafe {
            let _ = BitBlt(to, 0, 0, self.w, self.h, Some(self.dc), 0, 0, SRCCOPY);
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

pub struct Gfx {
    fac: ID2D1Factory,
    dw: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    fonts: HashMap<(Fnt, Al), IDWriteTextFormat>,
    /// picture, last drawn in frame, bytes
    pics: HashMap<u64, (ID2D1Bitmap, u32, usize)>,
    frame: u32,
    pub scale: f32,
    ui: PCWSTR,
    icons: PCWSTR,
    sharp: bool,
    /// what was drawn where, for the test that looks for overlaps
    #[cfg(test)]
    pub marks: std::cell::RefCell<crate::overlap::Marks>,
}

fn has_font(dw: &IDWriteFactory, name: PCWSTR) -> bool {
    unsafe {
        let mut c = None;
        if dw.GetSystemFontCollection(&mut c, false).is_err() {
            return false;
        }
        let (mut i, mut found) = (0u32, windows::core::BOOL(0));
        c.is_some_and(|c| c.FindFamilyName(name, &mut i, &mut found).is_ok() && found.as_bool())
    }
}

fn target(fac: &ID2D1Factory) -> Result<(ID2D1DCRenderTarget, ID2D1SolidColorBrush)> {
    unsafe {
        let p = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let rt = fac.CreateDCRenderTarget(&p)?;
        let brush = rt.CreateSolidColorBrush(&hex(0).d2d(), None)?;
        Ok((rt, brush))
    }
}

impl Gfx {
    pub fn new() -> Result<Gfx> {
        unsafe {
            let fac: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (rt, brush) = target(&fac)?;
            let ui = if has_font(&dw, w!("Segoe UI Variable Text")) { w!("Segoe UI Variable Text") } else { w!("Segoe UI") };
            let icons = if has_font(&dw, w!("Segoe Fluent Icons")) { w!("Segoe Fluent Icons") } else { w!("Segoe MDL2 Assets") };
            Ok(Gfx { fac, dw, rt, brush, fonts: HashMap::new(), pics: HashMap::new(), frame: 0, scale: 1.0, ui, icons, sharp: false, #[cfg(test)] marks: Default::default() })
        }
    }

    /// Starts a picture. `sharp`: subpixel text, only for windows without transparency.
    pub fn begin(&mut self, s: &Surface, scale: f32, sharp: bool) -> bool {
        unsafe {
            let r = RECT { left: 0, top: 0, right: s.w, bottom: s.h };
            if self.rt.BindDC(s.dc, &r).is_err() {
                self.renew();
                if let Err(e) = self.rt.BindDC(s.dc, &r) {
                    util::log(&format!("drawing: {e}"));
                    return false;
                }
            }
            self.scale = scale;
            self.sharp = sharp;
            self.frame += 1;
            #[cfg(test)]
            self.marks.borrow_mut().begin();
            self.rt.SetDpi(96.0 * scale, 96.0 * scale);
            self.rt.SetTextAntialiasMode(if sharp { D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE } else { D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE });
            self.rt.BeginDraw();
        }
        true
    }
    pub fn end(&mut self) -> bool {
        let r = unsafe { self.rt.EndDraw(None, None) };
        let ok = r.is_ok();
        if let Err(e) = r {
            util::log(&format!("drawing: {e}"));
            self.renew();
        }
        // pictures not used for a while go
        if self.frame % 64 == 0 {
            let f = self.frame;
            self.pics.retain(|_, p| f - p.1 < 128);
        }
        ok
    }
    /// The target is gone: a new one, the next picture is drawn with it.
    fn renew(&mut self) {
        if let Ok((rt, b)) = target(&self.fac) {
            self.rt = rt;
            self.brush = b;
        }
        self.pics.clear();
    }
    /// Frees the pictures (the menu closed).
    pub fn trim(&mut self) {
        self.pics.clear();
    }

    pub fn clear(&self, c: Color) {
        unsafe {
            let (k, a) = (c.d2d(), c.1);
            self.rt.Clear(Some(&D2D1_COLOR_F { r: k.r, g: k.g, b: k.b, a }));
        }
    }
    fn b(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c.d2d()) };
        &self.brush
    }
    /// Onto whole pixels.
    pub fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }
    pub fn px(&self) -> f32 {
        1.0 / self.scale
    }
    pub fn fill(&self, r: Rect, c: Color) {
        #[cfg(test)]
        if self.marks.borrow_mut().shape(r, c.1) {
            return;
        }
        unsafe { self.rt.FillRectangle(&r.d2d(), self.b(c)) }
    }
    pub fn round(&self, r: Rect, rad: f32, c: Color) {
        #[cfg(test)]
        if self.marks.borrow_mut().shape(r, c.1) {
            return;
        }
        let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        unsafe { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: rad, radiusY: rad }, self.b(c)) }
    }
    pub fn frame(&self, r: Rect, rad: f32, c: Color, w: f32) {
        #[cfg(test)]
        if self.marks.borrow_mut().shape(r, c.1) {
            return;
        }
        let i = r.inset(w / 2.0, w / 2.0);
        let rad = (rad - w / 2.0).min(i.w / 2.0).min(i.h / 2.0).max(0.0);
        unsafe { self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: i.d2d(), radiusX: rad, radiusY: rad }, self.b(c), w, None) }
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: Color) {
        #[cfg(test)]
        if self.marks.borrow_mut().shape(rc(x - r, y - r, 2.0 * r, 2.0 * r), c.1) {
            return;
        }
        unsafe { self.rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: r, radiusY: r }, self.b(c)) }
    }
    pub fn circle(&self, x: f32, y: f32, r: f32, c: Color, w: f32) {
        #[cfg(test)]
        if self.marks.borrow_mut().shape(rc(x - r - w / 2.0, y - r - w / 2.0, 2.0 * r + w, 2.0 * r + w), c.1) {
            return;
        }
        unsafe { self.rt.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: r, radiusY: r }, self.b(c), w, None) }
    }
    /// Part `p` (0..1) of a circle, from the top on.
    pub fn arc(&self, x: f32, y: f32, r: f32, p: f32, c: Color, w: f32) {
        if p >= 0.999 {
            return self.circle(x, y, r, c, w);
        }
        if p <= 0.004 {
            return;
        }
        #[cfg(test)]
        if self.marks.borrow_mut().shape(rc(x - r - w / 2.0, y - r - w / 2.0, 2.0 * r + w, 2.0 * r + w), c.1) {
            return;
        }
        let a = p * std::f32::consts::TAU;
        let draw = || unsafe {
            let g = self.fac.CreatePathGeometry()?;
            let s = g.Open()?;
            s.BeginFigure(Vector2 { X: x, Y: y - r }, D2D1_FIGURE_BEGIN_HOLLOW);
            s.AddArc(&D2D1_ARC_SEGMENT { point: Vector2 { X: x + r * a.sin(), Y: y - r * a.cos() }, size: D2D_SIZE_F { width: r, height: r }, rotationAngle: 0.0, sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE, arcSize: if p > 0.5 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL } });
            s.EndFigure(D2D1_FIGURE_END_OPEN);
            s.Close()?;
            self.rt.DrawGeometry(&g, self.b(c), w, None);
            Ok::<(), windows::core::Error>(())
        };
        let _ = draw();
    }
    /// From one colour at the top to another at the bottom.
    pub fn slope(&self, r: Rect, a: Color, b: Color) {
        unsafe {
            let stop = |position: f32, c: Color| D2D1_GRADIENT_STOP { position, color: c.d2d() };
            let Ok(v) = self.rt.CreateGradientStopCollection(&[stop(0.0, a), stop(1.0, b)], D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: r.x, Y: r.y }, endPoint: Vector2 { X: r.x + r.w * 0.35, Y: r.bottom() } };
            if let Ok(br) = self.rt.CreateLinearGradientBrush(&p, None, &v) {
                self.rt.FillRectangle(&r.d2d(), &br);
            }
        }
    }
    /// One pixel high.
    pub fn hair(&self, x: f32, y: f32, w: f32, c: Color) {
        self.fill(rc(x, self.snap(y), w, self.px()), c);
    }
    pub fn clip(&self, r: Rect) {
        #[cfg(test)]
        self.marks.borrow_mut().clips.push(r);
        unsafe { self.rt.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) }
    }
    pub fn unclip(&self) {
        #[cfg(test)]
        self.marks.borrow_mut().clips.pop();
        unsafe { self.rt.PopAxisAlignedClip() }
    }

    fn font(&mut self, k: Fnt, al: Al) -> Option<IDWriteTextFormat> {
        if let Some(x) = self.fonts.get(&(k, al)) {
            return Some(x.clone());
        }
        unsafe {
            let t = self
                .dw
                .CreateTextFormat(
                    if k.glyph { self.icons } else { self.ui },
                    None,
                    DWRITE_FONT_WEIGHT(k.weight as i32),
                    if k.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL },
                    DWRITE_FONT_STRETCH_NORMAL,
                    k.size as f32 / 10.0,
                    w!(""),
                )
                .ok()?;
            let _ = t.SetTextAlignment(match al {
                Al::L => DWRITE_TEXT_ALIGNMENT_LEADING,
                Al::C => DWRITE_TEXT_ALIGNMENT_CENTER,
                Al::R => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            if k.wrap {
                let _ = t.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                let _ = t.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            } else {
                let _ = t.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            }
            if !k.glyph {
                if let Ok(e) = self.dw.CreateEllipsisTrimmingSign(&t) {
                    let _ = t.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &e);
                }
            }
            self.fonts.insert((k, al), t.clone());
            Some(t)
        }
    }
    pub fn text(&mut self, s: &str, r: Rect, k: Fnt, c: Color, al: Al) {
        if r.w <= 0.0 || s.is_empty() {
            return;
        }
        #[cfg(test)]
        {
            let m = self.measure(s, k, if k.wrap { r.w } else { 10_000.0 });
            if self.marks.borrow_mut().text(s, r, m, k.wrap, al) {
                return;
            }
        }
        if let Some(t) = self.font(k, al) {
            let u: Vec<u16> = s.encode_utf16().collect();
            unsafe { self.rt.DrawText(&u, &t, &r.d2d(), self.b(c), D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) }
        }
    }
    /// A sign of Windows' icon font in the middle of the rectangle.
    pub fn glyph(&mut self, g: char, r: Rect, size: f32, c: Color) {
        #[cfg(test)]
        if self.marks.borrow_mut().sign(g, r, size) {
            return;
        }
        let k = Fnt { glyph: true, ..f(size) };
        if let Some(t) = self.font(k, Al::C) {
            let mut b = [0u16; 2];
            let u = g.encode_utf16(&mut b);
            // the icon font's signs fill their line box, so the box has to sit on whole pixels
            let r = rc(self.snap(r.x), self.snap(r.y), r.w, r.h);
            unsafe {
                // subpixel colour makes thin signs fringe
                self.rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                self.rt.DrawText(u, &t, &r.d2d(), self.b(c), D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
                if self.sharp {
                    self.rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
                }
            }
        }
    }
    /// Width and height of the text, wrapped at `max` for wrapping fonts.
    pub fn measure(&mut self, s: &str, k: Fnt, max: f32) -> (f32, f32) {
        let Some(t) = self.font(k, Al::L) else { return (0.0, 0.0) };
        let u: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            match self.dw.CreateTextLayout(&u, &t, max.max(1.0), 10_000.0) {
                Ok(l) if l.GetMetrics(&mut m).is_ok() => (m.widthIncludingTrailingWhitespace, m.height),
                _ => (0.0, 0.0),
            }
        }
    }
    pub fn width(&mut self, s: &str, k: Fnt) -> f32 {
        self.measure(s, k, 10_000.0).0
    }

    /// Makes room for `n` bytes: the previews of the settings are new pictures each time.
    fn room(&mut self, n: usize) {
        const MOST: usize = 32 << 20;
        let mut sum: usize = n + self.pics.values().map(|p| p.2).sum::<usize>();
        while sum > MOST {
            // what this picture uses stays
            let Some((id, size)) = self.pics.iter().filter(|p| p.1.1 != self.frame).min_by_key(|p| p.1.1).map(|(k, p)| (*k, p.2)) else { return };
            self.pics.remove(&id);
            sum -= size;
        }
    }

    /// Draws a picture. At its own size it lands on whole pixels, untouched.
    pub fn image(&mut self, i: &Img, r: Rect, alpha: f32) {
        if i.w == 0 || i.h == 0 || i.px.len() < (i.w * i.h) as usize {
            return;
        }
        #[cfg(test)]
        if self.marks.borrow_mut().picture(r) {
            return;
        }
        let f = self.frame;
        let bmp = match self.pics.get_mut(&i.id) {
            Some(p) => {
                p.1 = f;
                p.0.clone()
            }
            None => unsafe {
                let p = D2D1_BITMAP_PROPERTIES { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0 };
                let Ok(b) = self.rt.CreateBitmap(D2D_SIZE_U { width: i.w, height: i.h }, Some(i.px.as_ptr() as *const _), i.w * 4, &p) else { return };
                self.room(i.px.len() * 4);
                self.pics.insert(i.id, (b.clone(), f, i.px.len() * 4));
                b
            },
        };
        let (pw, ph) = (r.w * self.scale, r.h * self.scale);
        let same = (pw - i.w as f32).abs() < 1.0 && (ph - i.h as f32).abs() < 1.0;
        let d = if same { rc(self.snap(r.x), self.snap(r.y), i.w as f32 / self.scale, i.h as f32 / self.scale) } else { r };
        unsafe {
            self.rt.DrawBitmap(&bmp, Some(&d.d2d()), alpha, if same { D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR } else { D2D1_BITMAP_INTERPOLATION_MODE_LINEAR }, None);
        }
    }
    /// A picture cut to a rounded shape, filling it.
    pub fn image_round(&mut self, i: &Img, r: Rect, rad: f32, alpha: f32) {
        unsafe {
            let Ok(g) = self.fac.CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: rad, radiusY: rad }) else { return };
            let Ok(layer) = self.rt.CreateLayer(None) else { return };
            let g: ID2D1Geometry = match g.cast() {
                Ok(g) => g,
                Err(_) => return,
            };
            let p = D2D1_LAYER_PARAMETERS {
                contentBounds: r.d2d(),
                geometricMask: std::mem::ManuallyDrop::new(Some(g)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: windows_numerics::Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            self.rt.PushLayer(&p, &layer);
            // fill, keep the proportions
            let k = (r.w / i.w as f32).max(r.h / i.h as f32);
            let (w, h) = (i.w as f32 * k, i.h as f32 * k);
            self.image(i, rc(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h), alpha);
            self.rt.PopLayer();
            drop(std::mem::ManuallyDrop::into_inner(p.geometricMask));
        }
    }
}

/// A picture file (PNG, JPG, BMP, GIF, ICO …) as premultiplied BGRA, at most `max` pixels a side.
pub fn load_picture(path: &str, max: u32) -> Option<Img> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;
    let p = util::wide(&util::expand(path));
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let d = f.CreateDecoderFromFilename(PCWSTR(p.as_ptr()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let kind = d.GetContainerFormat().unwrap_or_default();
        // an icon file holds several sizes: the largest, with the most colours. Of others the first page
        let mut best: Option<((u32, u16), IWICBitmapFrameDecode)> = None;
        let icon = kind == GUID_ContainerFormatIco;
        let head = if icon { std::fs::read(util::expand(path)).unwrap_or_default() } else { Vec::new() };
        for i in 0..if icon { d.GetFrameCount().ok()?.min(64) } else { 1 } {
            let Ok(fr) = d.GetFrame(i) else { continue };
            let (mut w, mut h) = (0, 0);
            let _ = fr.GetSize(&mut w, &mut h);
            let at = 6 + 16 * i as usize + 6;
            let bits = head.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            if best.as_ref().is_none_or(|b| (w, bits) > b.0) {
                best = Some(((w, bits), fr));
            }
        }
        let fr = best?.1;
        let (mut w, mut h) = (0u32, 0u32);
        fr.GetSize(&mut w, &mut h).ok()?;
        // (a small file can unfold into more than any camera takes)
        if w == 0 || h == 0 || w as u64 * h as u64 > 250_000_000 {
            return None;
        }
        let turn = orientation(&fr);
        let mut src: IWICBitmapSource = fr.cast().ok()?;
        let whole = |s: &IWICBitmapSource| -> Option<IWICBitmapSource> {
            let c = f.CreateFormatConverter().ok()?;
            c.Initialize(s, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            c.cast().ok()
        };
        // transparency has to be worked in before shrinking, or its hidden colour gets into the
        // edges. A photo has none and shrinks much faster as it is
        if kind != GUID_ContainerFormatJpeg {
            src = whole(&src)?;
        }
        // an animation often begins with a picture smaller than all of it
        if kind == GUID_ContainerFormatGif {
            if let Some((cw, ch, x, y)) = canvas(&d, &fr).filter(|c| (c.0, c.1) != (w, h) && c.0 as u64 * c.1 as u64 <= 50_000_000 && c.2 + w <= c.0 && c.3 + h <= c.1) {
                let mut part = vec![0u32; (w * h) as usize];
                src.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(part.as_mut_ptr() as *mut u8, part.len() * 4)).ok()?;
                let mut all = vec![0u32; (cw * ch) as usize];
                for (i, row) in part.chunks(w as usize).enumerate() {
                    let at = ((y as usize + i) * cw as usize) + x as usize;
                    all[at..at + w as usize].copy_from_slice(row);
                }
                let b = std::slice::from_raw_parts(all.as_ptr() as *const u8, all.len() * 4);
                src = f.CreateBitmapFromMemory(cw, ch, &GUID_WICPixelFormat32bppPBGRA, cw * 4, b).ok()?.cast().ok()?;
                (w, h) = (cw, ch);
            }
        }
        if w.max(h) > max {
            let k = max as f64 / w.max(h) as f64;
            (w, h) = (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1));
            let s = f.CreateBitmapScaler().ok()?;
            s.Initialize(&src, w, h, WICBitmapInterpolationModeFant).ok()?;
            src = s.cast().ok()?;
        }
        let c = whole(&src)?;
        let mut px = vec![0u32; (w * h) as usize];
        c.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, px.len() * 4)).ok()?;
        Some(turned(Img::new(w, h, px), turn))
    }
}
/// How a camera was held: 1 = upright, up to 8 (EXIF). JPEG keeps it in one place, TIFF in another.
fn orientation(fr: &windows::Win32::Graphics::Imaging::IWICBitmapFrameDecode) -> u16 {
    let Ok(q) = (unsafe { fr.GetMetadataQueryReader() }) else { return 1 };
    told(&q, w!("/app1/ifd/{ushort=274}")).or_else(|| told(&q, w!("/ifd/{ushort=274}"))).unwrap_or(1)
}
fn told(q: &windows::Win32::Graphics::Imaging::IWICMetadataQueryReader, name: PCWSTR) -> Option<u16> {
    use windows::Win32::System::Com::StructuredStorage::*;
    unsafe {
        let mut v = PROPVARIANT::default();
        q.GetMetadataByName(name, &mut v).ok()?;
        PropVariantToUInt16(&v).ok()
    }
}
/// The size of a whole GIF, and where this picture of it lies.
fn canvas(d: &windows::Win32::Graphics::Imaging::IWICBitmapDecoder, fr: &windows::Win32::Graphics::Imaging::IWICBitmapFrameDecode) -> Option<(u32, u32, u32, u32)> {
    let (a, b) = unsafe { (d.GetMetadataQueryReader().ok()?, fr.GetMetadataQueryReader().ok()?) };
    let n = |q, name| told(q, name).map(u32::from);
    Some((n(&a, w!("/logscrdesc/Width"))?, n(&a, w!("/logscrdesc/Height"))?, n(&b, w!("/imgdesc/Left"))?, n(&b, w!("/imgdesc/Top"))?))
}
fn turned(i: Img, how: u16) -> Img {
    if !(2..=8).contains(&how) {
        return i;
    }
    let (w, h) = if how > 4 { (i.h, i.w) } else { (i.w, i.h) };
    let (r, b) = (i.w - 1, i.h - 1);
    let mut px = Vec::with_capacity(i.px.len());
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = match how {
                2 => (r - x, y),
                3 => (r - x, b - y),
                4 => (x, b - y),
                5 => (y, x),
                6 => (y, b - x),
                7 => (r - y, b - x),
                _ => (r - y, x),
            };
            px.push(i.px[(sy * i.w + sx) as usize]);
        }
    }
    Img::new(w, h, px)
}

/// Writes a PNG (straight alpha), for the pictures in the README and tests.
pub fn save_png(path: &std::path::Path, w: u32, h: u32, px: &[u32]) -> Result<()> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;
    let p = util::wide_os(path.as_os_str());
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(PCWSTR(p.as_ptr()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
        let fr = fr.unwrap();
        fr.Initialize(None)?;
        fr.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        fr.SetPixelFormat(&mut fmt)?;
        let straight: Vec<u8> = px
            .iter()
            .flat_map(|c| {
                let a = c >> 24;
                let f = |s: u32| if a == 0 { 0 } else { ((c >> s & 255) * 255 / a).min(255) as u8 };
                [f(0), f(8), f(16), a as u8]
            })
            .collect();
        fr.WritePixels(h, w * 4, &straight)?;
        fr.Commit()?;
        e.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;

    fn jpeg(p: &std::path::Path, w: u32, h: u32, bgr: &[u8]) -> Result<()> {
        let n = util::wide_os(p.as_os_str());
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let s = f.CreateStream()?;
            s.InitializeFromFilename(PCWSTR(n.as_ptr()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
            let e = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
            e.Initialize(&s, WICBitmapEncoderNoCache)?;
            let mut fr = None;
            e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
            let fr = fr.unwrap();
            fr.Initialize(None)?;
            fr.SetSize(w, h)?;
            fr.SetPixelFormat(&mut GUID_WICPixelFormat24bppBGR.clone())?;
            fr.WritePixels(h, w * 3, bgr)?;
            fr.Commit()?;
            e.Commit()
        }
    }
    #[test]
    fn photos_stand_upright() {
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
            let p = std::env::temp_dir().join(format!("gimbo-start-{}.jpg", std::process::id()));
            // red on the left, blue on the right; the camera was held on its side
            let px: Vec<u8> = (0..32 * 64).flat_map(|i| if i % 64 < 32 { [0, 0, 255] } else { [255, 0, 0] }).collect();
            jpeg(&p, 64, 32, &px).unwrap();
            let b = std::fs::read(&p).unwrap();
            let exif = b"\xFF\xE1\x00\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
            std::fs::write(&p, [&b[..2], exif, &b[2..]].concat()).unwrap();
            let i = load_picture(&p.to_string_lossy(), 32).unwrap();
            assert_eq!((i.w, i.h), (16, 32));
            let (top, low) = (i.px[8 + 16 * 4], i.px[8 + 16 * 28]);
            assert!(top >> 16 & 255 > 200 && top & 255 < 60 && low & 255 > 200 && low >> 16 & 255 < 60, "{top:x} {low:x}");
            std::fs::remove_file(&p).unwrap();
        })
        .join()
        .unwrap();
    }
    #[test]
    fn a_small_file_that_unfolds_into_gigabytes_is_refused() {
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
            let p = std::env::temp_dir().join(format!("gimbo-start-gross-{}.bmp", std::process::id()));
            // one bit each, 60,000 x 60,000 as its head says
            let mut b = Vec::from(*b"BM");
            for n in [62u32, 0, 62, 40, 60_000, 60_000, 1 | 1 << 16, 0, 0, 0, 0, 2, 0, 0, 0xFF_FFFF] {
                b.extend(n.to_le_bytes());
            }
            b.resize(4096, 0);
            std::fs::write(&p, &b).unwrap();
            let at = std::time::Instant::now();
            assert!(load_picture(&p.to_string_lossy(), 32).is_none() && at.elapsed().as_millis() < 500);
            // the same with a size that is fine
            (b[18..22].copy_from_slice(&64u32.to_le_bytes()), b[22..26].copy_from_slice(&64u32.to_le_bytes()));
            std::fs::write(&p, &b).unwrap();
            assert!(load_picture(&p.to_string_lossy(), 32).is_some());
            std::fs::remove_file(&p).unwrap();
        })
        .join()
        .unwrap();
    }
    #[test]
    fn scans_stand_upright_and_animations_are_whole() {
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
            let p = |e: &str| std::env::temp_dir().join(format!("gimbo-start-form-{}.{e}", std::process::id()));
            // a TIFF of two by one pixels, red and blue, to be turned
            let mut b = Vec::from(*b"II*\0\x08\0\0\0");
            let tags: [(u16, u16, u32, u32); 10] = [(256, 3, 1, 2), (257, 3, 1, 1), (258, 3, 3, 134), (259, 3, 1, 1), (262, 3, 1, 2), (273, 4, 1, 140), (274, 3, 1, 6), (277, 3, 1, 3), (278, 3, 1, 1), (279, 4, 1, 6)];
            b.extend((tags.len() as u16).to_le_bytes());
            for (t, k, n, v) in tags {
                b.extend([t.to_le_bytes(), k.to_le_bytes()].concat());
                b.extend([n.to_le_bytes(), v.to_le_bytes()].concat());
            }
            b.extend([0; 4]);
            assert_eq!(b.len(), 134);
            b.extend([8, 0, 8, 0, 8, 0, 255, 0, 0, 0, 0, 255]);
            std::fs::write(p("tif"), &b).unwrap();
            let i = load_picture(&p("tif").to_string_lossy(), 32).unwrap();
            assert_eq!((i.w, i.h, i.px.clone()), (1, 2, vec![0xFFFF0000, 0xFF0000FF]));
            // a GIF of four by four, its first picture two by two in the middle
            let g = [&b"GIF89a\x04\0\x04\0\x80\0\0\0\0\0\xFF\0\0\x2C\x01\0\x01\0\x02\0\x02\0\0\x02\x03\x4C\x98\x14\0\x3B"[..]].concat();
            std::fs::write(p("gif"), &g).unwrap();
            let i = load_picture(&p("gif").to_string_lossy(), 32).unwrap();
            let want: Vec<u32> = (0..16).map(|n| if [5, 6, 9, 10].contains(&n) { 0xFFFF0000 } else { 0 }).collect();
            assert_eq!((i.w, i.h, i.px.clone()), (4, 4, want));
            for e in ["tif", "gif"] {
                std::fs::remove_file(p(e)).unwrap();
            }
        })
        .join()
        .unwrap();
    }
    #[test]
    fn all_ways_to_hold_a_camera() {
        // the same letter seen in every way: upright it is 1 2 / 3 4 / 5 6
        let want = [1, 2, 3, 4, 5, 6];
        for (how, w, h, px) in [(1, 2, 3, [1, 2, 3, 4, 5, 6]), (2, 2, 3, [2, 1, 4, 3, 6, 5]), (3, 2, 3, [6, 5, 4, 3, 2, 1]), (4, 2, 3, [5, 6, 3, 4, 1, 2]), (5, 3, 2, [1, 3, 5, 2, 4, 6]), (6, 3, 2, [2, 4, 6, 1, 3, 5]), (7, 3, 2, [6, 4, 2, 5, 3, 1]), (8, 3, 2, [5, 3, 1, 6, 4, 2])] {
            let i = turned(Img::new(w, h, px.to_vec()), how);
            assert_eq!((i.w, i.h, i.px.as_slice()), (2, 3, &want[..]), "{how}");
        }
    }
    #[test]
    fn transparent_edges_carry_no_hidden_colour() {
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
            let p = std::env::temp_dir().join(format!("gimbo-start-{}.png", std::process::id()));
            save_png(&p, 9, 9, &(0..81).map(|i| if i % 9 < 5 { 0 } else { 0xFF000000 }).collect::<Vec<u32>>()).unwrap();
            let i = load_picture(&p.to_string_lossy(), 4).unwrap();
            assert!(i.px.iter().all(|c| c & 0xFFFFFF == 0) && i.px.iter().any(|c| *c != 0));
            std::fs::remove_file(&p).unwrap();
        })
        .join()
        .unwrap();
    }
    #[test]
    fn pictures_no_longer_shown_give_their_memory_back() {
        let mut g = Gfx::new().unwrap();
        let s = Surface::new(64, 64).unwrap();
        for _ in 0..60 {
            assert!(g.begin(&s, 1.0, false));
            g.image(&Img::new(500, 1000, vec![0; 500_000]), rc(0.0, 0.0, 64.0, 64.0), 1.0);
            assert!(g.end());
        }
        assert!(g.pics.values().map(|p| p.2).sum::<usize>() <= 32 << 20 && !g.pics.is_empty());
    }
}
