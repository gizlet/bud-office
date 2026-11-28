#!/usr/bin/env python3
"""Synthesizes Bud Office's sound effects as 16-bit mono WAV files.

Usage: python3 sfx/generate.py [--preview] [OUTPUT_DIR]

OUTPUT_DIR defaults to assets/sfx. --preview also writes preview-all.wav,
every effect in order, for listening.
"""

import math
import random
import struct
import sys
import wave
from pathlib import Path

RATE = 44100

VOWELS = {
    "a": (850, 1400, 2800),
    "o": (520, 900, 2600),
    "u": (350, 750, 2500),
    "e": (560, 1500, 2600),
    "i": (300, 2400, 3200),
}


def frames(seconds):
    return int(RATE * seconds)


def hz(midi):
    return 440.0 * 2 ** ((midi - 69) / 12)


def mix(base, layer, at=0.0, gain=1.0):
    start = frames(at)
    needed = start + len(layer)
    if needed > len(base):
        base.extend([0.0] * (needed - len(base)))
    for index, sample in enumerate(layer):
        base[start + index] += sample * gain
    return base


def envelope(index, count, attack, decay, release=0.008):
    elapsed = index / RATE
    remaining = (count - index) / RATE
    level = min(1.0, elapsed / attack) if attack else 1.0
    if decay:
        level *= math.exp(-elapsed / decay)
    return level * min(1.0, remaining / release)


def oscillate(shape, phase):
    if shape == "sine":
        return math.sin(phase)
    if shape == "triangle":
        return 2 / math.pi * math.asin(math.sin(phase))
    if shape == "square":
        return math.tanh(3 * math.sin(phase)) * 0.7
    if shape == "pulse":
        return 0.75 if (phase / (2 * math.pi)) % 1 < 0.25 else -0.25
    raise ValueError(shape)


def tone(freq, seconds, shape="sine", attack=0.004, decay=None, glide_to=None, vibrato=0.0):
    count = frames(seconds)
    phase = 0.0
    out = []
    for index in range(count):
        progress = index / count
        pitch = freq * (glide_to / freq) ** progress if glide_to else freq
        if vibrato:
            pitch *= 1 + vibrato * progress * math.sin(2 * math.pi * 6 * index / RATE)
        phase += 2 * math.pi * pitch / RATE
        out.append(oscillate(shape, phase) * envelope(index, count, attack, decay))
    return out


def bell(freq, seconds=0.6, decay=0.3):
    out = []
    for ratio, gain, speed in ((1.0, 1.0, 1.0), (2.0, 0.4, 0.6), (3.01, 0.22, 0.4), (4.17, 0.1, 0.25)):
        mix(out, tone(freq * ratio, seconds, attack=0.002, decay=decay * speed), gain=gain)
    return out


def noise(seconds, cutoff, decay, seed=1):
    generator = random.Random(seed)
    count = frames(seconds)
    smoothing = 1 - math.exp(-2 * math.pi * cutoff / RATE)
    state = 0.0
    out = []
    for index in range(count):
        state += smoothing * (generator.uniform(-1, 1) - state)
        out.append(state * envelope(index, count, 0.001, decay))
    return out


def pop(low, high, seconds=0.07):
    out = tone(low, seconds, attack=0.001, decay=seconds / 2, glide_to=high)
    return mix(out, noise(0.012, 5000, 0.003, seed=low), gain=0.6)


def syllable(vowels, seconds, pitch, pitch_end, brightness):
    count = frames(seconds)
    phase = 0.0
    out = []
    weights = []
    for index in range(count):
        progress = index / count
        position = progress * (len(vowels) - 1)
        lower = int(position)
        upper = min(lower + 1, len(vowels) - 1)
        blend = position - lower
        f0 = pitch * (pitch_end / pitch) ** progress
        f0 *= 1 + 0.012 * math.sin(2 * math.pi * 5.5 * index / RATE)
        phase += 2 * math.pi * f0 / RATE
        if index % 64 == 0:
            formants = [
                (VOWELS[vowels[lower]][slot] * (1 - blend) + VOWELS[vowels[upper]][slot] * blend) * brightness
                for slot in range(3)
            ]
            weights = []
            harmonic = 1
            while harmonic * f0 < 6500:
                frequency = harmonic * f0
                weights.append(sum(
                    gain * math.exp(-(((frequency - center) / width) ** 2))
                    for center, gain, width in zip(formants, (1.0, 0.7, 0.25), (130, 180, 260))
                ) + 0.02)
                harmonic += 1
        sample = sum(weight * math.sin((number + 1) * phase) for number, weight in enumerate(weights))
        out.append(sample * envelope(index, count, 0.018, None, release=0.05))
    return out


def speak(parts, shift=1.0, brightness=1.2):
    out = []
    at = 0.0
    for vowels, seconds, start, end, consonant in parts:
        lead = 0.0
        if consonant == "h":
            mix(out, noise(0.06, 2500, 0.03, seed=7), at, gain=0.25)
            lead = 0.035
        elif consonant == "z":
            mix(out, noise(0.07, 7000, 0.04, seed=9), at, gain=0.2)
            lead = 0.05
        mix(out, syllable(vowels, seconds, start * shift, end * shift, brightness * (0.92 + 0.08 * shift)), at + lead)
        at += lead + seconds * 0.82
    return out


def ui_move():
    return tone(hz(88), 0.05, "triangle", attack=0.001, decay=0.02)


def ui_select():
    out = tone(hz(84), 0.06, "triangle", attack=0.001, decay=0.03)
    return mix(out, tone(hz(91), 0.09, "triangle", attack=0.001, decay=0.04), 0.05)


def ui_back():
    return tone(hz(79), 0.1, "triangle", attack=0.001, decay=0.05, glide_to=hz(72))


def agent_start():
    out = pop(300, 900)
    return mix(out, bell(hz(88), 0.4, 0.12), 0.06, gain=0.35)


def typing():
    out = []
    for number, at in enumerate((0.0, 0.065, 0.12, 0.2)):
        mix(out, noise(0.02, 4500, 0.004, seed=number + 3), at, gain=1.0)
        mix(out, tone(1900 + 140 * number, 0.015, attack=0.0005, decay=0.004), at, gain=0.25)
    return out


def subagent_spawn():
    out = pop(500, 1200)
    mix(out, pop(700, 1700), 0.09)
    return mix(out, bell(hz(96), 0.5, 0.15), 0.16, gain=0.3)


def task_done():
    out = []
    for step, midi in enumerate((84, 88, 91, 96)):
        mix(out, bell(hz(midi), 0.9, 0.35), step * 0.08, gain=0.8 if midi < 96 else 1.0)
    for step, midi in enumerate((100, 103, 108)):
        mix(out, bell(hz(midi), 0.4, 0.08), 0.34 + step * 0.05, gain=0.2)
    return out


def done_phrase(shift):
    out = speak([
        ("uo", 0.17, 330, 300, None),
        ("ao", 0.2, 360, 430, "h"),
        ("e", 0.28, 520, 610, None),
    ], shift=shift)
    mix(out, bell(hz(96), 0.5, 0.15), len(out) / RATE - 0.12, gain=0.18)
    return mix(out, bell(hz(103), 0.4, 0.1), len(out) / RATE - 0.08, gain=0.12)


def need_you():
    out = []
    for at in (0.0, 0.15):
        mix(out, noise(0.06, 900, 0.025, seed=11), at, gain=1.6)
        mix(out, tone(170, 0.08, attack=0.001, decay=0.03, glide_to=120), at, gain=0.8)
    return mix(out, tone(hz(79), 0.2, "square", attack=0.01, decay=0.2, glide_to=hz(86)), 0.36, gain=0.35)


def need_you_voice():
    return speak([
        ("ai", 0.2, 380, 350, "z"),
        ("ua", 0.3, 360, 580, None),
    ], shift=1.1)


def turn_failed():
    out = []
    at = 0.0
    for midi, seconds in ((67, 0.2), (66, 0.2), (65, 0.2)):
        mix(out, tone(hz(midi), seconds, "square", attack=0.02), at, gain=0.5)
        at += seconds
    return mix(out, tone(hz(64), 0.7, "square", attack=0.02, decay=0.5, vibrato=0.03), at, gain=0.5)


def status_unknown():
    out = speak([("ue", 0.32, 260, 340, None)], shift=1.0, brightness=1.0)
    return mix(out, tone(hz(76), 0.12, "triangle", attack=0.002, decay=0.05, glide_to=hz(71)), 0.3, gain=0.3)


def paired():
    out = []
    for step, midi in enumerate((72, 76, 79, 84)):
        mix(out, tone(hz(midi), 0.09, "pulse", attack=0.002), step * 0.085, gain=0.5)
    for midi in (84, 88, 91):
        mix(out, tone(hz(midi), 0.45, "pulse", attack=0.002, decay=0.25), 0.36, gain=0.3)
    return mix(out, bell(hz(96), 0.8, 0.3), 0.36, gain=0.35)


def idle_yawn():
    return speak([("aou", 0.75, 440, 230, "h")], shift=1.0, brightness=1.1)


SOUNDS = {
    "ui-move": (ui_move, 0.3),
    "ui-select": (ui_select, 0.4),
    "ui-back": (ui_back, 0.35),
    "agent-start": (agent_start, 0.55),
    "typing": (typing, 0.25),
    "subagent-spawn": (subagent_spawn, 0.55),
    "task-done": (task_done, 0.8),
    "task-done-voice-high": (lambda: done_phrase(1.18), 0.65),
    "task-done-voice-low": (lambda: done_phrase(0.78), 0.75),
    "need-you": (need_you, 0.75),
    "need-you-voice": (need_you_voice, 0.75),
    "turn-failed": (turn_failed, 0.38),
    "status-unknown": (status_unknown, 0.55),
    "paired": (paired, 0.8),
    "idle-yawn": (idle_yawn, 0.5),
}


def write(path, samples, peak):
    samples = samples + [0.0] * frames(0.05)
    scale = peak / (max(abs(sample) for sample in samples) or 1.0)
    data = b"".join(struct.pack("<h", round(max(-1.0, min(1.0, sample * scale)) * 32767)) for sample in samples)
    with wave.open(str(path), "wb") as output:
        output.setnchannels(1)
        output.setsampwidth(2)
        output.setframerate(RATE)
        output.writeframes(data)


def main():
    args = sys.argv[1:]
    preview = "--preview" in args
    args = [arg for arg in args if arg != "--preview"]
    root = Path(__file__).resolve().parent.parent
    output_dir = Path(args[0]) if args else root / "assets" / "sfx"
    output_dir.mkdir(parents=True, exist_ok=True)
    reel = []
    for name, (build, peak) in SOUNDS.items():
        samples = build()
        write(output_dir / f"{name}.wav", samples, peak)
        top = max(abs(sample) for sample in samples) or 1.0
        reel.extend(sample * peak / top for sample in samples)
        reel.extend([0.0] * frames(0.45))
        print(f"{name}.wav  {len(samples) / RATE:.2f}s")
    if preview:
        write(output_dir / "preview-all.wav", reel, 0.8)


if __name__ == "__main__":
    main()
