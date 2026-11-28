//! Small drawing helpers over raylib for the 640×480 canvas.

use raylib_sys::{self as ffi, Color, Rectangle, Vector2};

/// The canvas everything is drawn on, scaled up by whole pixels.
pub const W: i32 = 640;
pub const H: i32 = 480;

pub const fn rgb(hex: u32) -> Color {
    Color { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8, a: 255 }
}

pub const fn rgba(hex: u32, a: u8) -> Color {
    Color { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8, a }
}

pub fn fade(color: Color, alpha: f32) -> Color {
    Color { a: (color.a as f32 * alpha.clamp(0.0, 1.0)) as u8, ..color }
}

/// Blends `a` towards `b` by `t` (0 to 1).
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }
}

/// Multiplies the colour channels by `k` (darkening below 1).
pub fn shade(c: Color, k: f32) -> Color {
    let s = |x: u8| (x as f32 * k).clamp(0.0, 255.0) as u8;
    Color { r: s(c.r), g: s(c.g), b: s(c.b), a: c.a }
}

pub fn rect(x: i32, y: i32, w: i32, h: i32, color: Color) {
    if w > 0 && h > 0 {
        unsafe { ffi::DrawRectangle(x, y, w, h, color) };
    }
}

pub fn frame(x: i32, y: i32, w: i32, h: i32, color: Color) {
    rect(x, y, w, 1, color);
    rect(x, y + h - 1, w, 1, color);
    rect(x, y + 1, 1, h - 2, color);
    rect(x + w - 1, y + 1, 1, h - 2, color);
}

/// A rectangle with rounded corners of radius `r`.
pub fn rounded(x: i32, y: i32, w: i32, h: i32, r: i32, color: Color) {
    if w <= 0 || h <= 0 {
        return;
    }
    let roundness = (2.0 * r as f32 / w.min(h) as f32).min(1.0);
    let rec = Rectangle { x: x as f32, y: y as f32, width: w as f32, height: h as f32 };
    unsafe { ffi::DrawRectangleRounded(rec, roundness, 8, color) };
}

/// A rectangle with its corners cut by one pixel.
pub fn pill(x: i32, y: i32, w: i32, h: i32, color: Color) {
    rect(x + 1, y, w - 2, h, color);
    rect(x, y + 1, 1, h - 2, color);
    rect(x + w - 1, y + 1, 1, h - 2, color);
}

pub fn px(x: i32, y: i32, color: Color) {
    unsafe { ffi::DrawPixel(x, y, color) };
}

pub fn vgradient(x: i32, y: i32, w: i32, h: i32, top: Color, bottom: Color) {
    if w > 0 && h > 0 {
        unsafe { ffi::DrawRectangleGradientV(x, y, w, h, top, bottom) };
    }
}

pub fn disc(x: f32, y: f32, r: f32, color: Color) {
    unsafe { ffi::DrawCircleV(Vector2 { x, y }, r, color) };
}

/// The canvas keeps its alpha at 1 while translucent shapes blend into it,
/// so it shows the same on the panel and in captures.
pub fn canvas_blend() {
    const SRC_ALPHA: i32 = 0x0302;
    const ONE_MINUS_SRC_ALPHA: i32 = 0x0303;
    const ONE: i32 = 1;
    const FUNC_ADD: i32 = 0x8006;
    unsafe {
        ffi::rlSetBlendFactorsSeparate(SRC_ALPHA, ONE_MINUS_SRC_ALPHA, ONE, ONE_MINUS_SRC_ALPHA, FUNC_ADD, FUNC_ADD);
        ffi::BeginBlendMode(ffi::BlendMode::BLEND_CUSTOM_SEPARATE as i32);
    }
}

/// A soft light: brightest in the middle, gone at `r`. Drawn additively.
pub fn glow(x: f32, y: f32, r: f32, color: Color) {
    unsafe {
        ffi::BeginBlendMode(ffi::BlendMode::BLEND_ADDITIVE as i32);
        ffi::DrawCircleGradient(Vector2 { x, y }, r, color, Color { a: 0, ..color });
        ffi::EndBlendMode();
    }
    canvas_blend();
}

pub fn line(x1: f32, y1: f32, x2: f32, y2: f32, color: Color) {
    unsafe { ffi::DrawLineEx(Vector2 { x: x1, y: y1 }, Vector2 { x: x2, y: y2 }, 1.0, color) };
}

pub fn triangle(a: (f32, f32), b: (f32, f32), c: (f32, f32), color: Color) {
    // raylib culls triangles that are not counter-clockwise on screen (a
    // negative cross product, as y grows downwards); accept either order.
    let cross = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let (b, c) = if cross < 0.0 { (b, c) } else { (c, b) };
    unsafe {
        ffi::DrawTriangle(Vector2 { x: a.0, y: a.1 }, Vector2 { x: b.0, y: b.1 }, Vector2 { x: c.0, y: c.1 }, color)
    };
}

/// A tick mark, 7×5, with its top-left at (x, y).
pub fn check(x: i32, y: i32, color: Color) {
    for (dx, dy) in [(0, 2), (1, 3), (2, 4), (3, 3), (4, 2), (5, 1), (6, 0)] {
        rect(x + dx, y + dy, 1, 1, color);
        rect(x + dx, y + dy + 1, 1, 1, color);
    }
}

/// A small deterministic noise in 0..1 for an integer position.
pub fn hash01(a: i32, b: i32) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E3779B1) ^ (b as u32).wrapping_mul(0x85EBCA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// The local time of day in hours (0 to 24), from the system time zone.
pub fn local_hours() -> f32 {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return 12.0;
        }
        tm.tm_hour as f32 + tm.tm_min as f32 / 60.0 + tm.tm_sec as f32 / 3600.0
    }
}
