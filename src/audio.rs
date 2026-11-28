//! Sound effects and background music. A device without audio stays silent.
//!
//! Effects are the WAV files `sfx/generate.py` synthesizes. Characters'
//! voices are one recording played at each character's own pitch. Music is a
//! bundled CC0 recording streamed from `assets/music`, or a music box piece
//! rendered at start-up in the background; it ducks under voices.

use crate::catalog::{Source, MUSIC};
use crate::musicbox;
use raylib_sys::{self as ffi, Music, Sound, Wave};
use std::ffi::CString;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sfx {
    Move,
    Select,
    Back,
    Start,
    Typing,
    Spawn,
    Done,
    DoneVoice,
    NeedYou,
    NeedYouVoice,
    Failed,
    Unknown,
    Paired,
    Yawn,
}

const FILES: [(Sfx, &str, usize); 14] = [
    (Sfx::Move, "ui-move", 2),
    (Sfx::Select, "ui-select", 2),
    (Sfx::Back, "ui-back", 2),
    (Sfx::Start, "agent-start", 2),
    (Sfx::Typing, "typing", 2),
    (Sfx::Spawn, "subagent-spawn", 2),
    (Sfx::Done, "task-done", 2),
    (Sfx::DoneVoice, "task-done-voice-high", 3),
    (Sfx::NeedYou, "need-you", 2),
    (Sfx::NeedYouVoice, "need-you-voice", 3),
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

enum Playing {
    Nothing,
    Stream(Music),
    Box(usize),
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
    rendered: Arc<Mutex<Vec<Option<Vec<i16>>>>>,
    boxes: Vec<Option<Sound>>,
    track: usize,
    playing: Playing,
    /// Seconds to wait before the music box plays its piece again.
    gap: f64,
    shuffle_seed: u64,
}

impl Audio {
    pub fn new(on: bool) -> Audio {
        let rendered = Arc::new(Mutex::new(vec![None, None, None]));
        let mut audio = Audio {
            on,
            sounds: Vec::new(),
            next: 0,
            sfx_volume: 0.8,
            music_volume: 0.45,
            duck: 1.0,
            duck_until: 0.0,
            last_typing: f64::NEG_INFINITY,
            rendered: rendered.clone(),
            boxes: vec![None, None, None],
            track: 0,
            playing: Playing::Nothing,
            gap: 0.0,
            shuffle_seed: 0x2545F4914F6CDD1D,
        };
        if !on {
            return audio;
        }
        let dir = assets_dir().join("sfx");
        for (sfx, name, voices) in FILES {
            let path = CString::new(dir.join(format!("{name}.wav")).to_string_lossy().as_bytes()).unwrap();
            let first = unsafe { ffi::LoadSound(path.as_ptr()) };
            if first.frameCount == 0 {
                eprintln!("bud-office: missing sound {name}.wav");
                continue;
            }
            let mut set = vec![first];
            for _ in 1..voices {
                set.push(unsafe { ffi::LoadSoundAlias(first) });
            }
            audio.sounds.push((sfx, set));
        }
        let _ = std::thread::Builder::new().name("musicbox".into()).spawn(move || {
            for i in 0..3 {
                let samples = musicbox::render(&musicbox::piece(i));
                rendered.lock().unwrap()[i] = Some(samples);
            }
        });
        audio
    }

    /// Plays an effect; `pitch` 1 is as recorded.
    pub fn play(&mut self, sfx: Sfx, pitch: f32, volume: f32, now: f64) {
        if !self.on || self.sfx_volume <= 0.0 {
            return;
        }
        if sfx == Sfx::Typing {
            if now - self.last_typing < 0.7 {
                return;
            }
            self.last_typing = now;
        }
        if matches!(sfx, Sfx::DoneVoice | Sfx::NeedYouVoice | Sfx::Done | Sfx::NeedYou | Sfx::Failed | Sfx::Paired) {
            self.duck_until = now + 1.8;
        }
        let Some((_, set)) = self.sounds.iter().find(|(s, _)| *s == sfx) else { return };
        self.next = self.next.wrapping_add(1);
        let sound = set[self.next % set.len()];
        unsafe {
            ffi::SetSoundPitch(sound, pitch);
            ffi::SetSoundVolume(sound, (volume * self.sfx_volume).clamp(0.0, 1.0));
            ffi::PlaySound(sound);
        }
    }

    fn stop_music(&mut self) {
        match std::mem::replace(&mut self.playing, Playing::Nothing) {
            Playing::Stream(music) => unsafe {
                ffi::StopMusicStream(music);
                ffi::UnloadMusicStream(music);
            },
            Playing::Box(i) => {
                if let Some(sound) = self.boxes[i] {
                    unsafe { ffi::StopSound(sound) };
                }
            }
            Playing::Nothing => {}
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
        if track == self.track && !matches!(self.playing, Playing::Nothing) {
            return;
        }
        self.stop_music();
        self.track = track.min(MUSIC.len() - 1);
        self.gap = 0.0;
    }

    fn start(&mut self, source: Source, looping: bool) -> bool {
        match source {
            Source::File(name) => {
                let path = CString::new(assets_dir().join("music").join(name).to_string_lossy().as_bytes()).unwrap();
                let mut music = unsafe { ffi::LoadMusicStream(path.as_ptr()) };
                if music.frameCount == 0 {
                    return false;
                }
                music.looping = looping;
                unsafe { ffi::PlayMusicStream(music) };
                self.playing = Playing::Stream(music);
                true
            }
            Source::MusicBox(i) => {
                if self.boxes[i].is_none() {
                    let Some(mut samples) = self.rendered.lock().unwrap()[i].take() else { return false };
                    let wave = Wave {
                        frameCount: samples.len() as u32,
                        sampleRate: musicbox::RATE,
                        sampleSize: 16,
                        channels: 1,
                        data: samples.as_mut_ptr() as _,
                    };
                    // raylib copies the samples into its own buffer.
                    self.boxes[i] = Some(unsafe { ffi::LoadSoundFromWave(wave) });
                }
                let sound = self.boxes[i].unwrap();
                unsafe { ffi::PlaySound(sound) };
                self.playing = Playing::Box(i);
                true
            }
            Source::Silence | Source::Shuffle => false,
        }
    }

    /// Keeps the music going and sets its volume; call once a frame.
    pub fn update(&mut self, now: f64, dt: f32) {
        if !self.on {
            return;
        }
        let target = if now < self.duck_until { 0.3 } else { 1.0 };
        self.duck += (target - self.duck) * (dt * 4.0).min(1.0);
        let volume = (self.music_volume * self.duck).clamp(0.0, 1.0);
        let source = MUSIC[self.track].source;
        let shuffle = source == Source::Shuffle;
        match self.playing {
            Playing::Stream(music) => unsafe {
                ffi::UpdateMusicStream(music);
                ffi::SetMusicVolume(music, volume);
                if !ffi::IsMusicStreamPlaying(music) {
                    self.stop_music();
                    self.gap = 1.5;
                }
            },
            Playing::Box(i) => {
                let sound = self.boxes[i].unwrap();
                unsafe { ffi::SetSoundVolume(sound, volume) };
                if !unsafe { ffi::IsSoundPlaying(sound) } {
                    self.playing = Playing::Nothing;
                    self.gap = 3.0;
                }
            }
            Playing::Nothing => {
                if source == Source::Silence {
                    return;
                }
                self.gap -= dt as f64;
                if self.gap > 0.0 {
                    return;
                }
                let choice = if shuffle {
                    let playable: Vec<usize> = (0..MUSIC.len())
                        .filter(|i| matches!(MUSIC[*i].source, Source::File(_) | Source::MusicBox(_)))
                        .collect();
                    MUSIC[playable[(self.random() % playable.len() as u64) as usize]].source
                } else {
                    source
                };
                if !self.start(choice, !shuffle) {
                    // Not rendered yet, or the file is missing: try again soon.
                    self.gap = 1.0;
                }
            }
        }
    }
}
