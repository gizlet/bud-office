//! Music box renditions of three public domain melodies, synthesized at
//! start-up: Pachelbel's Canon in D, the Minuet in G from the Notebook for
//! Anna Magdalena Bach, and Beethoven's Ode to Joy. The notes are written
//! here and played on a small bell voice; Bud Office dedicates the
//! renditions to the public domain (CC0).

use std::f32::consts::TAU;

pub const RATE: u32 = 22050;

/// One note: MIDI pitch (0 is a rest) and length in beats.
type Note = (u8, f32);

pub struct Piece {
    pub bpm: f32,
    /// Voices played together; each is a list of notes in order.
    pub voices: Vec<(Vec<Note>, f32)>,
}

fn hz(midi: u8) -> f32 {
    440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0)
}

const D: [u8; 8] = [62, 57, 59, 54, 55, 50, 55, 57];

fn canon() -> Piece {
    // The ground: D A Bm F#m G D G A, two beats each.
    let chords: [[u8; 3]; 8] = [
        [62, 66, 69],
        [57, 61, 64],
        [59, 62, 66],
        [54, 57, 61],
        [55, 59, 62],
        [50, 54, 57],
        [55, 59, 62],
        [57, 61, 64],
    ];
    let mut bass = Vec::new();
    let mut arpeggio = Vec::new();
    let mut melody = Vec::new();
    let upper1 = [78, 76, 74, 73, 71, 69, 71, 73];
    let upper2 = [74, 73, 71, 69, 67, 66, 67, 64];
    for round in 0..6 {
        for (i, chord) in chords.iter().enumerate() {
            bass.push((D[i] - 12, 2.0));
            let pattern: &[usize] = if round % 2 == 0 { &[0, 1, 2, 1] } else { &[0, 2, 1, 2] };
            for &k in pattern {
                arpeggio.push((chord[k] + 12, 0.5));
            }
            match round {
                0 => melody.push((0, 2.0)),
                1 | 4 => melody.push((upper1[i], 2.0)),
                2 | 5 => melody.push((upper2[i], 2.0)),
                _ => {
                    melody.push((upper1[i], 1.0));
                    melody.push((upper2[i], 1.0));
                }
            }
        }
    }
    bass.push((38, 4.0));
    arpeggio.push((74, 4.0));
    melody.push((78, 4.0));
    Piece { bpm: 66.0, voices: vec![(bass, 0.55), (arpeggio, 0.32), (melody, 0.6)] }
}

fn minuet() -> Piece {
    let (g4, a4, b4, c5, d5, e5, fs5, g5, fs4) = (67, 69, 71, 72, 74, 76, 78, 79, 66);
    let first: Vec<Note> = vec![
        (d5, 1.0),
        (g4, 0.5),
        (a4, 0.5),
        (b4, 0.5),
        (c5, 0.5),
        (d5, 1.0),
        (g4, 1.0),
        (g4, 1.0),
        (e5, 1.0),
        (c5, 0.5),
        (d5, 0.5),
        (e5, 0.5),
        (fs5, 0.5),
        (g5, 1.0),
        (g4, 1.0),
        (g4, 1.0),
        (c5, 1.0),
        (d5, 0.5),
        (c5, 0.5),
        (b4, 0.5),
        (a4, 0.5),
        (b4, 1.0),
        (c5, 0.5),
        (b4, 0.5),
        (a4, 0.5),
        (g4, 0.5),
    ];
    let mut melody = Vec::new();
    melody.extend(first.iter().copied());
    melody.extend([(fs4, 1.0), (g4, 0.5), (a4, 0.5), (b4, 0.5), (g4, 0.5), (a4, 3.0)]);
    melody.extend(first.iter().copied());
    melody.extend([(a4, 1.0), (b4, 0.5), (a4, 0.5), (g4, 0.5), (fs4, 0.5), (g4, 3.0)]);
    // One bass note per bar.
    let bars: [u8; 16] = [55, 59, 60, 59, 57, 55, 50, 50, 55, 59, 60, 59, 57, 55, 50, 43];
    let bass = bars.iter().map(|&n| (n, 3.0)).collect();
    let melody = melody.into_iter().map(|(n, b)| (n + 12, b)).collect();
    Piece { bpm: 108.0, voices: vec![(bass, 0.5), (melody, 0.65)] }
}

fn joy() -> Piece {
    let (c, d, e, f, g, g3) = (72, 74, 76, 77, 79, 67);
    let a: Vec<Note> = vec![(e, 1.0), (e, 1.0), (f, 1.0), (g, 1.0), (g, 1.0), (f, 1.0), (e, 1.0), (d, 1.0)];
    let b: Vec<Note> = vec![(c, 1.0), (c, 1.0), (d, 1.0), (e, 1.0)];
    let mut melody = Vec::new();
    melody.extend(a.iter().copied());
    melody.extend(b.iter().copied());
    melody.extend([(e, 1.5), (d, 0.5), (d, 2.0)]);
    melody.extend(a.iter().copied());
    melody.extend(b.iter().copied());
    melody.extend([(d, 1.5), (c, 0.5), (c, 2.0)]);
    melody.extend([(d, 1.0), (d, 1.0), (e, 1.0), (c, 1.0)]);
    melody.extend([(d, 1.0), (e, 0.5), (f, 0.5), (e, 1.0), (c, 1.0)]);
    melody.extend([(d, 1.0), (e, 0.5), (f, 0.5), (e, 1.0), (d, 1.0)]);
    melody.extend([(c, 1.0), (d, 1.0), (g3, 2.0)]);
    melody.extend(a.iter().copied());
    melody.extend(b.iter().copied());
    melody.extend([(d, 1.5), (c, 0.5), (c, 2.0)]);
    // C and G chords under each bar.
    let roots: [u8; 16] = [48, 55, 48, 55, 48, 55, 48, 48, 55, 48, 55, 55, 48, 55, 48, 48];
    let mut harmony = Vec::new();
    for root in roots {
        // Root, major third and fifth: C E G or G B D.
        harmony.extend([(root, 1.0), (root + 16, 1.0), (root + 19, 1.0), (root + 16, 1.0)]);
    }
    Piece { bpm: 100.0, voices: vec![(harmony, 0.35), (melody, 0.65)] }
}

pub fn piece(index: usize) -> Piece {
    match index {
        0 => canon(),
        1 => minuet(),
        _ => joy(),
    }
}

/// One bell note: a struck tine with a little shimmer, fading out.
fn bell(out: &mut [f32], start: usize, freq: f32, gain: f32) {
    let length = (RATE as f32 * 2.2) as usize;
    let end = (start + length).min(out.len());
    let partials = [(1.0, 1.0, 2.2), (2.0, 0.28, 4.5), (3.01, 0.12, 7.0), (5.43, 0.05, 11.0)];
    for (i, sample) in out[start..end].iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let attack = (t * 400.0).min(1.0);
        let mut v = 0.0;
        for (ratio, level, decay) in partials {
            v += (TAU * freq * ratio * t).sin() * level * (-t * decay).exp();
        }
        *sample += v * gain * attack;
    }
}

/// The piece as 16-bit mono samples at `RATE`, ending with a short tail.
pub fn render(piece: &Piece) -> Vec<i16> {
    let beat = 60.0 / piece.bpm;
    let beats: f32 = piece.voices.iter().map(|(v, _)| v.iter().map(|n| n.1).sum::<f32>()).fold(0.0, f32::max);
    let total = ((beats * beat + 2.5) * RATE as f32) as usize;
    let mut out = vec![0.0f32; total];
    for (voice, gain) in &piece.voices {
        let mut at = 0.0;
        for &(note, length) in voice {
            if note > 0 {
                // A hint of human timing keeps the box from sounding mechanical.
                let jitter = ((note as f32 * 12.9898 + at * 78.233).sin() * 43758.545).fract() * 0.012;
                let start = ((at * beat + jitter.abs()) * RATE as f32) as usize;
                bell(&mut out, start.min(total - 1), hz(note), *gain);
            }
            at += length;
        }
    }
    let peak = out.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-6);
    let scale = 0.8 / peak;
    out.iter().map(|s| (s * scale * 32767.0) as i16).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders_each_piece_without_clipping() {
        for i in 0..3 {
            let piece = super::piece(i);
            let samples = super::render(&piece);
            let seconds = samples.len() as f32 / super::RATE as f32;
            assert!((20.0..200.0).contains(&seconds), "piece {i}: {seconds} s");
            let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!(peak > 20000 && peak < 32767, "piece {i}: peak {peak}");
        }
    }
}
