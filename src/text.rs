//! rayui text on the fixed-resolution office canvas.

use raylib_sys::Color;
use rayui::{paint::Painter, platform::fonts::Fonts, theme::Theme};
use std::{borrow::Cow, collections::HashSet};

pub use rayui::platform::fonts::Weight;

const GLYPHS: &str = include_str!(concat!(env!("OUT_DIR"), "/glyphs.txt"));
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

    pub fn s(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Lang::Zh => zh,
            Lang::En => en,
        }
    }
}

pub struct Text {
    painter: Painter,
    glyphs: HashSet<char>,
}

impl Text {
    pub fn new() -> Self {
        let mut painter = Painter::new(Fonts::new([GLYPHS]), Theme::default());
        painter.scale = 1.0;
        painter.dpi = 1.0;
        Self { painter, glyphs: (' '..='~').chain(GLYPHS.chars()).collect() }
    }

    pub fn begin_frame(&mut self) {
        self.painter.begin_frame();
    }

    pub fn ensure(&mut self, text: &str) {
        let text = self.prepare(text);
        self.painter.fonts.ensure(&text);
    }

    fn prepare<'a>(&mut self, text: &'a str) -> Cow<'a, str> {
        if text.is_ascii() {
            return Cow::Borrowed(text);
        }
        let mut overflow = false;
        for ch in text.chars().filter(|ch| !ch.is_ascii() && !ch.is_control()) {
            if self.glyphs.len() < MAX_GLYPHS {
                self.glyphs.insert(ch);
            } else if !self.glyphs.contains(&ch) {
                overflow = true;
            }
        }
        if overflow {
            Cow::Owned(
                text.chars().map(|ch| if ch.is_control() || self.glyphs.contains(&ch) { ch } else { '?' }).collect(),
            )
        } else {
            Cow::Borrowed(text)
        }
    }

    pub fn width(&mut self, text: &str, size: f32, weight: Weight) -> f32 {
        let line = self.prepare(text.lines().next().unwrap_or(""));
        self.painter.measure(&line, size, weight)
    }

    pub fn draw(&mut self, text: &str, x: f32, y: f32, size: f32, weight: Weight, color: Color) -> f32 {
        let line = self.prepare(text.lines().next().unwrap_or(""));
        self.painter.text(&line, x, y, size, weight, color)
    }

    pub fn center(&mut self, text: &str, cx: f32, y: f32, size: f32, weight: Weight, color: Color) -> f32 {
        let width = self.width(text, size, weight);
        self.draw(text, cx - width / 2.0, y, size, weight, color)
    }

    pub fn right(&mut self, text: &str, right: f32, y: f32, size: f32, weight: Weight, color: Color) -> f32 {
        let width = self.width(text, size, weight);
        self.draw(text, right - width, y, size, weight, color)
    }

    pub fn shadowed(&mut self, text: &str, x: f32, y: f32, size: f32, weight: Weight, color: Color) {
        let shadow = Color { r: 20, g: 14, b: 24, a: (color.a as f32 * 0.6) as u8 };
        self.draw(text, x + 1.0, y + 1.0, size, weight, shadow);
        self.draw(text, x, y, size, weight, color);
    }

    pub fn fit(&mut self, text: &str, max: f32, size: f32, weight: Weight) -> String {
        let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
        let line = self.prepare(line);
        self.painter.fit(&line, max, size, weight)
    }

    pub fn wrap(&mut self, text: &str, max: f32, size: f32, weight: Weight, limit: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let paragraph = self.prepare(paragraph);
            lines.extend(self.painter.wrap(&paragraph, max, size, weight));
            if lines.len() > limit {
                lines.truncate(limit);
                if let Some(last) = lines.last_mut() {
                    *last = self.painter.fit(&format!("{last}…"), max, size, weight);
                }
                break;
            }
        }
        lines
    }
}
