//! The rooms: painted backdrops (`assets/scenes/ID.png`, 640×480, one pixel
//! per screen pixel) and the furniture placed on them (`assets/props`).
//! Below the painting the floor's last strip repeats, so an office with
//! more desks grows downward and the camera scrolls over it. The room
//! darkens with the local time of day, and working laptops light it.

use crate::catalog::SCENES;
use crate::gfx::*;
use raylib_sys::{self as ffi, Color, Rectangle, Texture2D, Vector2};
use std::ffi::CString;

/// Where the painted floor's repeating strip starts, and its height.
const STRIP_Y: i32 = 440;
const STRIP_H: i32 = 40;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prop {
    Desk,
    Chair,
    Plant,
    Sofa,
    LampTable,
    Whiteboard,
}

const PROPS: [(Prop, &str); 6] = [
    (Prop::Desk, "desk"),
    (Prop::Chair, "chair"),
    (Prop::Plant, "plant"),
    (Prop::Sofa, "sofa"),
    (Prop::LampTable, "lamp-table"),
    (Prop::Whiteboard, "whiteboard"),
];

fn load(path: std::path::PathBuf) -> Option<Texture2D> {
    let c = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    let texture = unsafe { ffi::LoadTexture(c.as_ptr()) };
    if texture.id == 0 {
        eprintln!("bud-office: missing {}", path.display());
        return None;
    }
    unsafe { ffi::SetTextureFilter(texture, ffi::TextureFilter::TEXTURE_FILTER_POINT as i32) };
    Some(texture)
}

pub struct Art {
    rooms: Vec<Option<Texture2D>>,
    props: Vec<Option<Texture2D>>,
}

impl Art {
    pub fn load() -> Art {
        let dir = crate::audio::assets_dir();
        let rooms = SCENES
            .iter()
            .map(|s| {
                let path = dir.join("scenes").join(format!("{}.png", s.id));
                if path.exists() {
                    load(path)
                } else {
                    None
                }
            })
            .collect();
        let props = PROPS.iter().map(|(_, name)| load(dir.join("props").join(format!("{name}.png")))).collect();
        Art { rooms, props }
    }

    fn room(&self, scene: usize) -> Option<Texture2D> {
        self.rooms.get(scene).copied().flatten().or_else(|| self.rooms.first().copied().flatten())
    }

    /// The prop's size in pixels.
    pub fn size(&self, prop: Prop) -> (i32, i32) {
        let i = PROPS.iter().position(|(p, _)| *p == prop).unwrap_or(0);
        self.props[i].map(|t| (t.width, t.height)).unwrap_or((40, 40))
    }

    /// Draws a prop with its top-left at (x, y).
    pub fn prop(&self, prop: Prop, x: i32, y: i32, tint: Color) {
        let i = PROPS.iter().position(|(p, _)| *p == prop).unwrap_or(0);
        match self.props[i] {
            Some(t) => unsafe { ffi::DrawTexture(t, x, y, tint) },
            None => rect(x, y, 40, 30, rgb(0x8d5f37)),
        }
    }

    /// The room for `scene`, scrolled up by `cam`, covering `world_h` pixels.
    pub fn draw_room(&self, scene: usize, cam: i32, world_h: i32) {
        let Some(room) = self.room(scene) else {
            vgradient(0, 0, W, H, rgb(0xeadfc8), rgb(0xc99a69));
            return;
        };
        unsafe {
            ffi::DrawTexture(room, 0, -cam, rgb(0xffffff));
            let mut y = room.height;
            while y < world_h {
                let source = Rectangle { x: 0.0, y: STRIP_Y as f32, width: room.width as f32, height: STRIP_H as f32 };
                ffi::DrawTextureRec(room, source, Vector2 { x: 0.0, y: (y - cam) as f32 }, rgb(0xffffff));
                y += STRIP_H;
            }
        }
    }
}

/// How dark the room is, 0 (day) to 1 (night).
pub fn darkness(hour: f32) -> f32 {
    if (7.0..17.5).contains(&hour) {
        0.0
    } else if (17.5..19.5).contains(&hour) {
        (hour - 17.5) / 2.0
    } else if (5.5..7.0).contains(&hour) {
        1.0 - (hour - 5.5) / 1.5
    } else {
        1.0
    }
}

/// Night over the room, with the given glows (working laptops) cutting
/// through it. Drawn after the furniture and characters.
pub fn draw_light(hour: f32, lights: &[(f32, f32, Color)]) {
    let dark = darkness(hour);
    if dark > 0.01 {
        rect(0, 0, W, H, fade(rgb(0x10143a), dark * 0.55));
    }
    for &(x, y, color) in lights {
        glow(x, y, 22.0 + dark * 14.0, fade(color, 0.18 + dark * 0.4));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn night_and_day() {
        assert_eq!(super::darkness(12.0), 0.0);
        assert_eq!(super::darkness(23.0), 1.0);
        assert!((super::darkness(18.5) - 0.5).abs() < 1e-6);
    }
}
