//! The scenes and music the user can choose, with their names.

pub struct Choice {
    pub id: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
}

pub const SCENES: [Choice; 3] = [
    Choice { id: "office", zh: "写字楼", en: "Office tower" },
    Choice { id: "cafe", zh: "雨夜咖啡馆", en: "Rainy café" },
    Choice { id: "space", zh: "太空站", en: "Space station" },
];

/// Where a track's sound comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Silence,
    /// A bundled CC0 recording under `assets/music`.
    File(&'static str),
    /// Randomly select a bundled recording.
    Shuffle,
}

pub struct Track {
    pub id: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
    pub source: Source,
}

pub const DEFAULT_MUSIC: &str = MUSIC[1].id;

pub const MUSIC: [Track; 8] = [
    Track { id: "off", zh: "关闭", en: "Off", source: Source::Silence },
    Track {
        id: "coffee-house",
        zh: "咖啡馆爵士",
        en: "Coffee House Bump",
        source: Source::File("coffee-house-bump.ogg"),
    },
    Track {
        id: "first-light",
        zh: "初光微粒",
        en: "First Light Particles",
        source: Source::File("first-light-particles.ogg"),
    },
    Track {
        id: "goldberg-aria",
        zh: "哥德堡变奏曲 · 咏叹调",
        en: "Goldberg Variations · Aria",
        source: Source::File("goldberg-aria.ogg"),
    },
    Track {
        id: "lovely-piano",
        zh: "可爱钢琴曲",
        en: "Lovely Piano Song",
        source: Source::File("lovely-piano-song.ogg"),
    },
    Track { id: "painting-room", zh: "画室", en: "Painting Room", source: Source::File("painting-room.ogg") },
    Track {
        id: "martini-sunset", zh: "马提尼日落", en: "Martini Sunset", source: Source::File("martini-sunset.ogg")
    },
    Track { id: "shuffle", zh: "随机播放", en: "Shuffle", source: Source::Shuffle },
];

pub fn scene_index(id: &str) -> usize {
    SCENES.iter().position(|s| s.id == id).unwrap_or(0)
}

pub fn track_index(id: &str) -> usize {
    MUSIC.iter().position(|t| t.id == id).unwrap_or(1)
}
