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
    /// A music box rendition made at start-up from a public domain melody.
    MusicBox(usize),
    /// A bundled CC0 recording under `assets/music`.
    File(&'static str),
    /// Every other track in turn.
    Shuffle,
}

pub struct Track {
    pub id: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
    pub source: Source,
}

pub const MUSIC: [Track; 9] = [
    Track { id: "off", zh: "关闭", en: "Off", source: Source::Silence },
    Track { id: "box-canon", zh: "八音盒 · 卡农", en: "Music box · Canon in D", source: Source::MusicBox(0) },
    Track {
        id: "box-minuet",
        zh: "八音盒 · G 大调小步舞曲",
        en: "Music box · Minuet in G",
        source: Source::MusicBox(1),
    },
    Track { id: "box-joy", zh: "八音盒 · 欢乐颂", en: "Music box · Ode to Joy", source: Source::MusicBox(2) },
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
