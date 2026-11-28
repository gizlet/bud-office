//! The characters: twelve office workers drawn for Bud Office, one front
//! view each at 64 pixels tall (`assets/chars/NN.png`). They share one face
//! and body, so their motion is made the same way for all of them: a still
//! is moved, flipped and squashed a pixel or two per frame.

use raylib_sys::{self as ffi, Color, Rectangle, Texture2D, Vector2};
use std::ffi::CString;

/// The box a character is placed in; sprites are centred in it.
pub const FRAME_W: i32 = 34;
pub const FRAME_H: i32 = 64;
pub const COUNT: usize = 12;

/// Each character's voice, as a pitch for the shared voice recording.
pub const PITCH: [f32; COUNT] = [1.22, 0.86, 1.14, 0.8, 1.06, 0.92, 1.18, 0.84, 1.1, 0.9, 1.26, 0.96];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Anim {
    FrontIdle,
    FrontWalk,
    FrontSit,
    FrontType,
    LeftWalk,
    RightWalk,
    BackWalk,
    Dance,
    Alert,
}

/// How a frame is posed: offset, mirroring and a vertical squash in pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub dx: i32,
    pub dy: i32,
    pub flip: bool,
    pub squash: i32,
}

pub fn pose(anim: Anim, frame: usize) -> Pose {
    let f = frame % 4;
    let p = |dx, dy, flip, squash| Pose { dx, dy, flip, squash };
    match anim {
        Anim::FrontIdle | Anim::FrontSit => p(0, [0, 0, 1, 1][f], false, [0, 0, 1, 1][f]),
        Anim::FrontType => p(0, [0, 1, 0, 1][f], false, 0),
        Anim::FrontWalk | Anim::BackWalk => p([0, 1, 0, -1][f], [0, -1, 0, -1][f], f >= 2, 0),
        Anim::LeftWalk => p(0, [0, -1, 0, -1][f], true, 0),
        Anim::RightWalk => p(0, [0, -1, 0, -1][f], false, 0),
        Anim::Dance => p([-1, 0, 1, 0][f], [-2, -5, -2, 0][f], f % 2 == 1, [0, 0, 0, 2][f]),
        Anim::Alert => p(0, [0, -6, -8, -3][f], false, [2, 0, 0, 0][f]),
    }
}

pub struct Sprites {
    sheets: Vec<Option<Texture2D>>,
}

impl Sprites {
    pub fn load() -> Sprites {
        let dir = crate::audio::assets_dir().join("chars");
        let sheets = (0..COUNT)
            .map(|i| {
                let path = CString::new(dir.join(format!("{i:02}.png")).to_string_lossy().as_bytes()).unwrap();
                let texture = unsafe { ffi::LoadTexture(path.as_ptr()) };
                if texture.id == 0 {
                    eprintln!("bud-office: missing character {i:02}.png");
                    None
                } else {
                    Some(texture)
                }
            })
            .collect();
        Sprites { sheets }
    }

    fn draw_posed(&self, sprite: usize, pose: Pose, x: i32, y: i32, scale: i32, tint: Color) {
        let Some(Some(tex)) = self.sheets.get(sprite % COUNT) else {
            crate::gfx::rect(x + 8 * scale, y + 6 * scale, 18 * scale, 56 * scale, tint);
            return;
        };
        let (w, h) = (tex.width, tex.height);
        let source =
            Rectangle { x: 0.0, y: 0.0, width: if pose.flip { -(w as f32) } else { w as f32 }, height: h as f32 };
        let left = x + (FRAME_W - w) / 2 * scale + pose.dx * scale;
        let top = y + (FRAME_H - h + pose.dy + pose.squash) * scale;
        let dest = Rectangle {
            x: left as f32,
            y: top as f32,
            width: (w * scale) as f32,
            height: ((h - pose.squash) * scale) as f32,
        };
        unsafe { ffi::DrawTexturePro(*tex, source, dest, Vector2 { x: 0.0, y: 0.0 }, 0.0, tint) };
    }

    /// Draws frame `frame` of `anim` in the box whose top-left is (x, y).
    pub fn draw(&self, sprite: usize, anim: Anim, frame: usize, x: i32, y: i32, tint: Color) {
        self.draw_posed(sprite, pose(anim, frame), x, y, 1, tint);
    }

    /// The same at a whole-number `scale`, for portraits.
    pub fn draw_scaled(&self, sprite: usize, anim: Anim, frame: usize, x: i32, y: i32, scale: i32) {
        self.draw_posed(sprite, pose(anim, frame), x, y, scale, crate::gfx::rgb(0xffffff));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poses_stay_near_the_box_and_every_character_exists() {
        for anim in [Anim::FrontIdle, Anim::FrontType, Anim::FrontWalk, Anim::LeftWalk, Anim::Dance, Anim::Alert] {
            for f in 0..4 {
                let p = pose(anim, f);
                assert!(p.dx.abs() <= 2 && (-8..=2).contains(&p.dy) && (0..=2).contains(&p.squash), "{anim:?} {f}");
            }
        }
        for i in 0..COUNT {
            let path = std::path::Path::new("assets/chars").join(format!("{i:02}.png"));
            assert!(path.exists(), "{}", path.display());
        }
    }
}
