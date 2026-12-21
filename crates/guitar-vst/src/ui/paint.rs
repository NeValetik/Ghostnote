//! Drawing helpers on top of tiny-skia: everything is in window units and scaled once here.

use ab_glyph::{Font, FontVec, Glyph, PxScale, ScaleFont, point};
use tiny_skia::*;

#[derive(Clone, Copy, PartialEq)]
pub struct Ink(pub u8, pub u8, pub u8, pub f32);

impl Ink {
    pub const fn hex(v: u32) -> Self {
        Self((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.0)
    }

    pub const fn alpha(self, a: f32) -> Self {
        Self(self.0, self.1, self.2, a)
    }

    pub fn mix(self, other: Self, t: f32) -> Self {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
        Self(m(self.0, other.0), m(self.1, other.1), m(self.2, other.2), self.3 + (other.3 - self.3) * t)
    }

    pub fn color(self) -> Color {
        Color::from_rgba8(self.0, self.1, self.2, (self.3.clamp(0.0, 1.0) * 255.0) as u8)
    }
}

/// The app's own greys and lavender accent (see `ui/src/styles.css`).
pub mod theme {
    use super::Ink;
    pub const BG: Ink = Ink::hex(0x0f0f0f);
    pub const PANEL: Ink = Ink::hex(0x1b1b1b);
    pub const RAISED: Ink = Ink::hex(0x252525);
    pub const TRACK: Ink = Ink::hex(0x3c3c3c);
    pub const LINE: Ink = Ink(255, 255, 255, 0.08);
    pub const TEXT_HI: Ink = Ink::hex(0xeeeeee);
    pub const TEXT: Ink = Ink::hex(0xc7c7c7);
    pub const TEXT_SUB: Ink = Ink::hex(0x949494);
    pub const TEXT_DIM: Ink = Ink::hex(0x686868);
    pub const ACCENT: Ink = Ink::hex(0x9a8cec);
    pub const ACCENT_HI: Ink = Ink::hex(0xb8aef5);
}

pub struct Fonts {
    pub regular: FontVec,
    pub bold: FontVec,
}

impl Fonts {
    /// Segoe UI, the font Windows itself uses, or Arial if it is missing.
    #[cfg(windows)]
    pub fn system() -> Option<Self> {
        let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts");
        let load = |names: &[&str]| {
            names.iter().find_map(|n| FontVec::try_from_vec(std::fs::read(dir.join(n)).ok()?).ok())
        };
        Some(Self { regular: load(&["segoeui.ttf", "arial.ttf"])?, bold: load(&["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf", "arial.ttf"])? })
    }

    #[cfg(not(windows))]
    pub fn system() -> Option<Self> {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Canvas<'a> {
    pub pm: &'a mut Pixmap,
    pub scale: f32,
    pub fonts: &'a Fonts,
}

pub fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w * 0.5).min(h * 0.5);
    // Distance of the control points that makes a cubic follow a quarter circle.
    let k = r * 0.5523;
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    p.close();
    p.finish()
}

fn solid(ink: Ink) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(ink.color());
    p.anti_alias = true;
    p
}

impl Canvas<'_> {
    fn at(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    pub fn fill(&mut self, path: &Path, ink: Ink) {
        self.pm.fill_path(path, &solid(ink), FillRule::Winding, self.at(), None);
    }

    pub fn fill_with(&mut self, path: &Path, shader: Shader<'static>, clip: Option<&Mask>) {
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        self.pm.fill_path(path, &paint, FillRule::Winding, self.at(), clip);
    }

    pub fn stroke(&mut self, path: &Path, width: f32, ink: Ink) {
        self.stroke_clipped(path, width, ink, None);
    }

    pub fn stroke_clipped(&mut self, path: &Path, width: f32, ink: Ink, clip: Option<&Mask>) {
        let s = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        self.pm.stroke_path(path, &solid(ink), &s, self.at(), clip);
    }

    /// A clip mask of `path`, for painting inside it.
    pub fn mask(&self, path: &Path) -> Option<Mask> {
        let mut m = Mask::new(self.pm.width(), self.pm.height())?;
        m.fill_path(path, FillRule::Winding, true, self.at());
        Some(m)
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, ink: Ink) {
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            self.pm.fill_rect(r, &solid(ink), self.at(), None);
        }
    }

    pub fn round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, ink: Ink) {
        if let Some(p) = rounded(x, y, w, h, r) {
            self.fill(&p, ink);
        }
    }

    pub fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, ink: Ink) {
        if let Some(p) = rounded(x, y, w, h, r) {
            self.stroke(&p, width, ink);
        }
    }

    pub fn circle(&mut self, x: f32, y: f32, r: f32, ink: Ink) {
        if let Some(p) = PathBuilder::from_circle(x, y, r) {
            self.fill(&p, ink);
        }
    }

    pub fn ring(&mut self, x: f32, y: f32, r: f32, width: f32, ink: Ink) {
        if let Some(p) = PathBuilder::from_circle(x, y, r) {
            self.stroke(&p, width, ink);
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, ink: Ink) {
        let mut p = PathBuilder::new();
        p.move_to(x0, y0);
        p.line_to(x1, y1);
        if let Some(p) = p.finish() {
            self.stroke(&p, width, ink);
        }
    }

    /// Arc from angle `a0` to `a1` (radians, clockwise from the right).
    pub fn arc(&mut self, x: f32, y: f32, r: f32, a0: f32, a1: f32, width: f32, ink: Ink) {
        let steps = (((a1 - a0).abs() * r * 0.5) as usize).clamp(2, 64);
        let mut p = PathBuilder::new();
        for i in 0..=steps {
            let a = a0 + (a1 - a0) * i as f32 / steps as f32;
            let (px, py) = (x + r * a.cos(), y + r * a.sin());
            if i == 0 { p.move_to(px, py) } else { p.line_to(px, py) }
        }
        if let Some(p) = p.finish() {
            self.stroke(&p, width, ink);
        }
    }

    /// Text whose middle is at `y`. Returns its width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, align: Align, ink: Ink, text: &str) -> f32 {
        let font = if bold { &self.fonts.bold } else { &self.fonts.regular };
        // Segoe's em is smaller than its line height; this makes `size` match CSS pixels.
        let em = font.units_per_em().unwrap_or(2048.0);
        let px = size * self.scale * font.height_unscaled() / em;
        let scaled = font.as_scaled(PxScale::from(px));
        let mut width = 0.0;
        let mut last = None;
        let mut glyphs: Vec<Glyph> = Vec::with_capacity(text.len());
        for c in text.chars() {
            let id = scaled.glyph_id(c);
            if let Some(prev) = last {
                width += scaled.kern(prev, id);
            }
            glyphs.push(id.with_scale_and_position(px, point(width, 0.0)));
            width += scaled.h_advance(id);
            last = Some(id);
        }
        let left = x * self.scale
            - match align {
                Align::Left => 0.0,
                Align::Center => width * 0.5,
                Align::Right => width,
            };
        // Centre on the capitals rather than on the line box, which looks lower than it is.
        let base = (y * self.scale + size * self.scale * 0.355).round();
        let (w, h) = (self.pm.width() as i32, self.pm.height() as i32);
        let data = self.pm.pixels_mut();
        for mut g in glyphs {
            g.position.x += left;
            g.position.y = base;
            let Some(outline) = font.outline_glyph(g) else { continue };
            let b = outline.px_bounds();
            outline.draw(|gx, gy, cover| {
                let (px, py) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                if px < 0 || py < 0 || px >= w || py >= h {
                    return;
                }
                let dst = &mut data[(py * w + px) as usize];
                let a = (cover * ink.3).clamp(0.0, 1.0);
                let over = |s: u8, d: u8| (s as f32 * a + d as f32 * (1.0 - a) + 0.5) as u8;
                let alpha = over(255, dst.alpha());
                let (r, g, b) = (over(ink.0, dst.red()), over(ink.1, dst.green()), over(ink.2, dst.blue()));
                if let Some(c) = PremultipliedColorU8::from_rgba(r.min(alpha), g.min(alpha), b.min(alpha), alpha) {
                    *dst = c;
                }
            });
        }
        width / self.scale
    }
}

pub fn linear(x0: f32, y0: f32, x1: f32, y1: f32, stops: &[(f32, Ink)]) -> Shader<'static> {
    let stops = stops.iter().map(|(p, c)| GradientStop::new(*p, c.color())).collect();
    LinearGradient::new(Point::from_xy(x0, y0), Point::from_xy(x1, y1), stops, SpreadMode::Pad, Transform::identity())
        .unwrap_or(Shader::SolidColor(Color::BLACK))
}

pub fn radial(x: f32, y: f32, r: f32, stops: &[(f32, Ink)], squash: f32) -> Shader<'static> {
    let stops = stops.iter().map(|(p, c)| GradientStop::new(*p, c.color())).collect();
    let c = Point::from_xy(x, y);
    // `squash` flattens the circle vertically into an ellipse around its centre.
    let t = Transform::from_row(1.0, 0.0, 0.0, squash, 0.0, y - y * squash);
    RadialGradient::new(c, c, r, stops, SpreadMode::Pad, t).unwrap_or(Shader::SolidColor(Color::BLACK))
}
