//! Sound effects and background music. A device without audio stays silent.
//!
//! Short effects are loaded from bundled Ogg Vorbis files. Music streams
//! from disk and ducks under important cues.

use crate::catalog::{Source, MUSIC};
use raylib_sys::{self as ffi, Music, Sound};
use std::ffi::CString;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sfx {
    Move,
    Select,
    Back,
    Start,
    Typing,
    Spawn,
    Done,
    DoneVoiceA,
    DoneVoiceB,
    NeedYou,
    NeedYouVoice,
    Failed,
    Unknown,
    Paired,
    Yawn,
}

const FILES: [(Sfx, &str, usize); 15] = [
    (Sfx::Move, "ui-move", 2),
    (Sfx::Select, "ui-select", 2),
    (Sfx::Back, "ui-back", 2),
    (Sfx::Start, "agent-start", 2),
    (Sfx::Typing, "typing", 2),
    (Sfx::Spawn, "subagent-spawn", 2),
    (Sfx::Done, "task-done", 2),
    (Sfx::DoneVoiceA, "task-done-voice-a", 2),
    (Sfx::DoneVoiceB, "task-done-voice-b", 2),
    (Sfx::NeedYou, "need-you", 2),
    (Sfx::NeedYouVoice, "need-you-voice", 2),
    (Sfx::Failed, "turn-failed", 2),
    (Sfx::Unknown, "status-unknown", 2),
    (Sfx::Paired, "paired", 1),
    (Sfx::Yawn, "idle-yawn", 2),
];

/// Where the app's files are: `BUD_OFFICE_ASSETS`, or `assets` in the
/// working directory (the app's folder on a handheld, the repository on a
/// computer).
pub fn assets_dir() -> std::path::PathBuf {
    std::env::var_os("BUD_OFFICE_ASSETS").map(Into::into).unwrap_or_else(|| "assets".into())
}

pub struct Audio {
    on: bool,
    sounds: Vec<(Sfx, Vec<Sound>)>,
    next: usize,
    pub sfx_volume: f32,
    pub music_volume: f32,
    duck: f32,
    duck_until: f64,
    last_typing: f64,
    track: usize,
    playing: Option<Music>,
    gap: f64,
    shuffle_seed: u64,
}

impl Audio {
    pub fn new(on: bool) -> Audio {
        let mut audio = Audio {
            on,
            sounds: Vec::new(),
            next: 0,
            sfx_volume: 0.8,
            music_volume: 0.45,
            duck: 1.0,
            duck_until: 0.0,
            last_typing: f64::NEG_INFINITY,
            track: 0,
            playing: None,
            gap: 0.0,
            shuffle_seed: 0x2545F4914F6CDD1D,
        };
        if !on {
            return audio;
        }
        let dir = assets_dir().join("sfx");
        for (sfx, name, voices) in FILES {
            let path = CString::new(dir.join(format!("{name}.ogg")).to_string_lossy().as_bytes()).unwrap();
            let first = unsafe { ffi::LoadSound(path.as_ptr()) };
            if first.frameCount == 0 {
                eprintln!("bud-office: could not load sound {name}.ogg");
                continue;
            }
            let mut set = vec![first];
            for _ in 1..voices {
                set.push(unsafe { ffi::LoadSoundAlias(first) });
            }
            audio.sounds.push((sfx, set));
        }
        audio
    }

    pub fn play(&mut self, sfx: Sfx, volume: f32, now: f64) {
        if !self.on || self.sfx_volume <= 0.0 {
            return;
        }
        if sfx == Sfx::Typing {
            if now - self.last_typing < 0.7 {
                return;
            }
            self.last_typing = now;
        }
        let Some((_, set)) = self.sounds.iter().find(|(s, _)| *s == sfx) else { return };
        self.next = self.next.wrapping_add(1);
        let sound = set[self.next % set.len()];
        if matches!(
            sfx,
            Sfx::DoneVoiceA
                | Sfx::DoneVoiceB
                | Sfx::Done
                | Sfx::NeedYou
                | Sfx::NeedYouVoice
                | Sfx::Failed
                | Sfx::Paired
        ) {
            let duration = f64::from(sound.frameCount) / f64::from(sound.stream.sampleRate);
            self.duck_until = self.duck_until.max(now + duration);
        }
        unsafe {
            ffi::SetSoundVolume(sound, (volume * self.sfx_volume).clamp(0.0, 1.0));
            ffi::PlaySound(sound);
        }
    }

    fn stop_music(&mut self) {
        if let Some(music) = self.playing.take() {
            unsafe {
                ffi::StopMusicStream(music);
                ffi::UnloadMusicStream(music);
            }
        }
    }

    fn random(&mut self) -> u64 {
        self.shuffle_seed ^= self.shuffle_seed << 13;
        self.shuffle_seed ^= self.shuffle_seed >> 7;
        self.shuffle_seed ^= self.shuffle_seed << 17;
        self.shuffle_seed
    }

    /// Chooses the track (an index into `MUSIC`); playing starts in `update`.
    pub fn set_track(&mut self, track: usize) {
        if track == self.track && self.playing.is_some() {
            return;
        }
        self.stop_music();
        self.track = track.min(MUSIC.len() - 1);
        self.gap = 0.0;
    }

    fn start(&mut self, name: &str, looping: bool, volume: f32) -> bool {
        let path = CString::new(assets_dir().join("music").join(name).to_string_lossy().as_bytes()).unwrap();
        let mut music = unsafe { ffi::LoadMusicStream(path.as_ptr()) };
        if music.frameCount == 0 {
            return false;
        }
        music.looping = looping;
        unsafe {
            ffi::SetMusicVolume(music, volume);
            ffi::PlayMusicStream(music);
        }
        self.playing = Some(music);
        true
    }

    /// Keeps the music going and sets its volume; call once a frame.
    pub fn update(&mut self, now: f64, dt: f32) {
        if !self.on {
            return;
        }
        let target = if now < self.duck_until { 0.3 } else { 1.0 };
        self.duck += (target - self.duck) * (dt * 8.0).min(1.0);
        let volume = (self.music_volume * self.duck).clamp(0.0, 1.0);
        if let Some(music) = self.playing {
            unsafe {
                ffi::UpdateMusicStream(music);
                ffi::SetMusicVolume(music, volume);
                if !ffi::IsMusicStreamPlaying(music) {
                    self.stop_music();
                    self.gap = 1.5;
                }
            }
            return;
        }
        self.gap -= dt as f64;
        if self.gap > 0.0 {
            return;
        }
        let source = MUSIC[self.track].source;
        let shuffle = source == Source::Shuffle;
        let choice = if shuffle {
            let playable: Vec<_> = MUSIC.iter().filter(|track| matches!(track.source, Source::File(_))).collect();
            playable[(self.random() % playable.len() as u64) as usize].source
        } else {
            source
        };
        if let Source::File(name) = choice {
            if !self.start(name, !shuffle, volume) {
                self.gap = 1.0;
            }
        }
    }
}
