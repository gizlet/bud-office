//! Interface text, drawn smooth at the screen's own resolution: Latin in
//! Lato (SIL Open Font License), Chinese, Japanese and Korean in Droid Sans
//! Fallback (Apache 2.0), shifted onto Lato's baseline. Only the office scene
//! is pixel art; words stay sharp.
//!
//! raylib needs an atlas's characters up front. Atlases start with ASCII and
//! every character in this program's source (collected by build.rs); text
//! that brings new characters, such as a prompt, adds them and the atlases
//! are rebuilt before the next frame.

use raylib_sys::{self as ffi, Color, Font, GlyphInfo, Rectangle, Vector2};
use std::collections::BTreeSet;
use std::ffi::CString;

const GLYPHS: &str = include_str!(concat!(env!("OUT_DIR"), "/glyphs.txt"));
const CJK_START: i32 = 0x2E80;
const PADDING: i32 = 2;
/// Characters beyond this many are left out of the atlases.
const MAX_GLYPHS: usize = 5000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub fn from_env() -> Lang {
        match std::env::var("GIZLET_LANG") {
            Ok(v) if v.starts_with("en") => Lang::En,
            _ => Lang::Zh,
        }
    }

    /// Picks the string for this language.
    pub fn s(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Lang::Zh => zh,
            Lang::En => en,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weight {
    Regular,
    Bold,
}

/// Sizes in 640×480 screen pixels that have their own atlas.
const FACES: [(Weight, f32); 7] = [
    (Weight::Regular, 12.0),
    (Weight::Regular, 14.0),
    (Weight::Regular, 17.0),
    (Weight::Bold, 12.0),
    (Weight::Bold, 15.0),
    (Weight::Bold, 20.0),
    (Weight::Bold, 34.0),
];

/// The baseline as a fraction of the pixel height raylib scales a face to,
/// from the `hhea` table: ascender / (ascender - descender).
fn baseline(font: &[u8]) -> f32 {
    let u16_at = |o: usize| font.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let u32_at = |o: usize| font.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let tables = u16_at(4).unwrap_or(0) as usize;
    for i in 0..tables {
        let entry = 12 + i * 16;
        if font.get(entry..entry + 4) == Some(b"hhea") {
            let Some(offset) = u32_at(entry + 8) else { break };
            let ascender = u16_at(offset as usize + 4).unwrap_or(0) as i16 as f32;
            let descender = u16_at(offset as usize + 6).unwrap_or(0) as i16 as f32;
            if ascender - descender > 0.0 {
                return ascender / (ascender - descender);
            }
        }
    }
    0.8
}

fn glyphs(font: &[u8], px: i32, codepoints: &[i32]) -> Vec<GlyphInfo> {
    if codepoints.is_empty() {
        return Vec::new();
    }
    let mut count = 0;
    unsafe {
        let ptr = ffi::LoadFontData(
            font.as_ptr(),
            font.len() as i32,
            px,
            codepoints.as_ptr(),
            codepoints.len() as i32,
            ffi::FontType::FONT_DEFAULT as i32,
            &mut count,
        );
        if ptr.is_null() {
            return Vec::new();
        }
        let out = std::slice::from_raw_parts(ptr, count.max(0) as usize).to_vec();
        // The glyph images now belong to `out`; only the array is freed.
        ffi::MemFree(ptr.cast());
        out
    }
}

fn build(latin: &[u8], cjk: &[u8], px: i32, codepoints: &BTreeSet<i32>) -> Font {
    let (lat, wide): (Vec<i32>, Vec<i32>) = codepoints.iter().partition(|&&c| c < CJK_START);
    let mut all = glyphs(latin, px, &lat);
    // Lato lacks a few symbols (★, ●); Droid draws those.
    let missing: Vec<i32> = all.iter().filter(|g| g.image.width == 0 && g.value > 32).map(|g| g.value).collect();
    all.retain(|g| !missing.contains(&g.value));
    let shift = ((baseline(latin) - baseline(cjk)) * px as f32).round() as i32;
    let mut from_cjk = wide;
    from_cjk.extend(missing);
    for mut g in glyphs(cjk, px, &from_cjk) {
        g.offsetY += shift;
        all.push(g);
    }
    unsafe {
        let size = std::mem::size_of::<GlyphInfo>() * all.len().max(1);
        let array = ffi::MemAlloc(size as u32) as *mut GlyphInfo;
        std::ptr::copy_nonoverlapping(all.as_ptr(), array, all.len());
        let mut recs: *mut Rectangle = std::ptr::null_mut();
        let atlas = ffi::GenImageFontAtlas(array, &mut recs, all.len() as i32, px, PADDING, 0);
        let texture = ffi::LoadTextureFromImage(atlas);
        ffi::UnloadImage(atlas);
        ffi::SetTextureFilter(texture, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
        Font { baseSize: px, glyphCount: all.len() as i32, glyphPadding: PADDING, texture, recs, glyphs: array }
    }
}

pub struct Text {
    regular: Vec<u8>,
    bold: Vec<u8>,
    cjk: Vec<u8>,
    /// Screen pixels per 640×480 pixel; atlases are rasterized at this scale.
    zoom: f32,
    faces: Vec<(Weight, f32, Font)>,
    have: BTreeSet<i32>,
    want: BTreeSet<i32>,
}

impl Text {
    pub fn new(regular: Vec<u8>, bold: Vec<u8>, cjk: Vec<u8>, zoom: f32) -> Text {
        let mut want: BTreeSet<i32> = (32..127).collect();
        want.extend(GLYPHS.chars().map(|c| c as i32));
        let mut text = Text { regular, bold, cjk, zoom, faces: Vec::new(), have: BTreeSet::new(), want };
        text.rebuild();
        text
    }

    fn rebuild(&mut self) {
        // Text queued this frame still uses the old atlases: draw it first.
        unsafe { ffi::rlDrawRenderBatchActive() };
        for (_, _, font) in self.faces.drain(..) {
            unsafe { ffi::UnloadFont(font) };
        }
        for (weight, size) in FACES {
            let latin = match weight {
                Weight::Regular => &self.regular,
                Weight::Bold => &self.bold,
            };
            let px = (size * self.zoom).round() as i32;
            self.faces.push((weight, size, build(latin, &self.cjk, px, &self.want)));
        }
        self.have = self.want.clone();
    }

    /// The screen zoom changed (a resized desktop window).
    pub fn set_zoom(&mut self, zoom: f32) {
        if (zoom - self.zoom).abs() > 0.01 {
            self.zoom = zoom;
            self.rebuild();
        }
    }

    /// Adds characters that arrived since the last frame to the atlases.
    pub fn end_frame(&mut self) {
        if self.want.len() != self.have.len() {
            self.rebuild();
        }
    }

    fn note(&mut self, s: &str) {
        for c in s.chars() {
            let cp = c as i32;
            if cp >= 32 && !self.have.contains(&cp) && self.want.len() < MAX_GLYPHS {
                self.want.insert(cp);
            }
        }
    }

    fn pick(&self, weight: Weight, size: f32) -> Font {
        let mut best = None;
        for (w, px, font) in &self.faces {
            if *w == weight {
                best = Some(*font);
                if *px >= size - 0.5 {
                    break;
                }
            }
        }
        best.expect("fonts")
    }

    pub fn width(&mut self, s: &str, size: f32, weight: Weight) -> f32 {
        self.note(s);
        let text = CString::new(s.replace('\0', "")).unwrap_or_default();
        unsafe { ffi::MeasureTextEx(self.pick(weight, size), text.as_ptr(), size, 0.0).x }
    }

    /// Draws one line with its top-left at (x, y); returns its width.
    pub fn draw(&mut self, s: &str, x: f32, y: f32, size: f32, weight: Weight, color: Color) -> f32 {
        let line = s.lines().next().unwrap_or("");
        let width = self.width(line, size, weight);
        let text = CString::new(line.replace('\0', "")).unwrap_or_default();
        // Snap to device pixels so small text does not blur.
        let snap = |v: f32| (v * self.zoom).round() / self.zoom;
        let font = self.pick(weight, size);
        unsafe { ffi::DrawTextEx(font, text.as_ptr(), Vector2 { x: snap(x), y: snap(y) }, size, 0.0, color) };
        width
    }

    pub fn center(&mut self, s: &str, cx: f32, y: f32, size: f32, weight: Weight, color: Color) -> f32 {
        let w = self.width(s, size, weight);
        self.draw(s, cx - w / 2.0, y, size, weight, color)
    }

    pub fn right(&mut self, s: &str, right: f32, y: f32, size: f32, weight: Weight, color: Color) -> f32 {
        let w = self.width(s, size, weight);
        self.draw(s, right - w, y, size, weight, color)
    }

    /// Text with a soft dark shadow, for words over the scene.
    pub fn shadowed(&mut self, s: &str, x: f32, y: f32, size: f32, weight: Weight, color: Color) -> f32 {
        let shadow = Color { r: 20, g: 14, b: 24, a: (color.a as f32 * 0.6) as u8 };
        self.draw(s, x + 1.0, y + 1.0, size, weight, shadow);
        self.draw(s, x, y, size, weight, color)
    }

    /// `s` cut to fit `max` pixels, ending with "…" when cut.
    pub fn fit(&mut self, s: &str, max: f32, size: f32, weight: Weight) -> String {
        let line = s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        if self.width(line, size, weight) <= max {
            return line.to_string();
        }
        let chars: Vec<char> = line.chars().collect();
        let (mut lo, mut hi) = (0, chars.len());
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let candidate: String = chars[..mid].iter().collect::<String>() + "…";
            if self.width(&candidate, size, weight) <= max {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        chars[..lo].iter().collect::<String>().trim_end().to_string() + "…"
    }

    /// `s` broken into at most `lines` lines of at most `max` pixels, the
    /// last ending with "…" if the text goes on. Latin breaks at spaces,
    /// Chinese anywhere.
    pub fn wrap(&mut self, s: &str, max: f32, size: f32, weight: Weight, lines: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut more = false;
        'paragraphs: for paragraph in s.lines().map(str::trim).filter(|p| !p.is_empty()) {
            let mut rest: Vec<char> = paragraph.chars().collect();
            while !rest.is_empty() {
                if out.len() == lines {
                    more = true;
                    break 'paragraphs;
                }
                // The longest prefix that fits.
                let (mut lo, mut hi) = (1, rest.len());
                while lo < hi {
                    let mid = (lo + hi + 1) / 2;
                    let candidate: String = rest[..mid].iter().collect();
                    if self.width(&candidate, size, weight) <= max {
                        lo = mid;
                    } else {
                        hi = mid - 1;
                    }
                }
                let mut take = lo;
                if take < rest.len() && rest[take].is_ascii_alphanumeric() {
                    if let Some(space) = rest[..take].iter().rposition(|c| *c == ' ') {
                        if space > 0 {
                            take = space;
                        }
                    }
                }
                out.push(rest[..take].iter().collect::<String>().trim().to_string());
                rest = rest[take..].iter().copied().skip_while(|c| *c == ' ').collect();
            }
        }
        if more {
            if let Some(last) = out.last_mut() {
                *last = self.fit(&format!("{last}  ……"), max, size, weight);
            }
        }
        out
    }
}
