"""Musique originale de la bande-annonce de CityMayor (`make_trailer.sh`) :
96 BPM, do majeur, progression I–V–vi–IV. Nappe, arpège, basse, batterie,
mélodie ; tout est synthétisé ici, sans échantillon ni emprunt."""

import sys

import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, sosfilt

SR = 44_100
BPM = 96
BEAT = 60 / BPM
BAR = 4 * BEAT
BARS = 28
LENGTH = BARS * BAR + 3.0  # 73 s avec la queue de réverbération
OUT = sys.argv[1] if len(sys.argv) > 1 else "trailer_music.wav"
rng = np.random.default_rng(7)


def hz(midi):
    return 440.0 * 2 ** ((midi - 69) / 12)


# Accords (MIDI) : do, sol, la mineur, fa.
CHORDS = [[60, 64, 67], [55, 59, 62], [57, 60, 64], [53, 57, 60]]
ROOTS = [36, 43, 45, 41]

left = np.zeros(int(LENGTH * SR) + SR)
right = np.zeros_like(left)


def add(sig, start, pan=0.0, gain=1.0):
    i = int(start * SR)
    n = min(len(sig), len(left) - i)
    if n <= 0:
        return
    l, r = np.cos((pan + 1) * np.pi / 4), np.sin((pan + 1) * np.pi / 4)
    left[i:i + n] += sig[:n] * gain * l
    right[i:i + n] += sig[:n] * gain * r


def env(n, a, d, s, rel, sus_len):
    t = np.arange(n) / SR
    e = np.where(t < a, t / max(a, 1e-4), 1.0)
    e = np.where((t >= a) & (t < a + d), 1 - (1 - s) * (t - a) / max(d, 1e-4), e)
    e = np.where((t >= a + d) & (t < sus_len), s, e)
    e = np.where(t >= sus_len, s * np.exp(-(t - sus_len) / max(rel, 1e-4)), e)
    return e


def saw(f, n, detune=0.0):
    t = np.arange(n) / SR
    out = np.zeros(n)
    for d in (-detune, 0.0, detune):
        ph = (t * f * (1 + d) + rng.random()) % 1.0
        out += 2 * ph - 1
    return out / 3


def lowpass(x, cutoff, order=2):
    sos = butter(order, cutoff / (SR / 2), output="sos")
    return sosfilt(sos, x)


def pad(chord, dur):
    n = int((dur + 1.5) * SR)
    sig = sum(saw(hz(m), n, 0.004) for m in chord) / len(chord)
    sig = lowpass(sig, 1_400)
    return sig * env(n, 0.8, 0.5, 0.8, 1.2, dur)


def pluck(midi, dur=0.6):
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = hz(midi)
    sig = np.sin(2 * np.pi * f * t) + 0.35 * np.sin(4 * np.pi * f * t) + 0.12 * np.sin(6 * np.pi * f * t)
    return sig * np.exp(-t * 6.0) * np.minimum(1, t / 0.004)


def bass(midi, dur):
    n = int(dur * SR)
    t = np.arange(n) / SR
    f = hz(midi)
    sig = np.sin(2 * np.pi * f * t) + 0.3 * lowpass(saw(f, n), 600)
    return sig * env(n, 0.01, 0.1, 0.8, 0.08, dur * 0.9)


def kick():
    n = int(0.45 * SR)
    t = np.arange(n) / SR
    f = 45 + 110 * np.exp(-t * 28)
    return np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t * 7)


def snare():
    n = int(0.3 * SR)
    t = np.arange(n) / SR
    noise = lowpass(rng.standard_normal(n), 6_000) * np.exp(-t * 16)
    tone = np.sin(2 * np.pi * 190 * t) * np.exp(-t * 22)
    return 0.6 * noise + 0.5 * tone


def hat():
    n = int(0.08 * SR)
    t = np.arange(n) / SR
    x = rng.standard_normal(n)
    sos = butter(2, 7_000 / (SR / 2), btype="high", output="sos")
    return sosfilt(sos, x) * np.exp(-t * 60)


def lead(midi, dur):
    n = int((dur + 0.4) * SR)
    t = np.arange(n) / SR
    f = hz(midi) * (1 + 0.004 * np.sin(2 * np.pi * 5.5 * t) * np.minimum(1, t / 0.3))
    ph = np.cumsum(f) / SR
    sig = np.sin(2 * np.pi * ph) + 0.25 * np.sin(4 * np.pi * ph) + 0.1 * (2 * (ph % 1) - 1)
    return lowpass(sig, 3_500) * env(n, 0.03, 0.15, 0.75, 0.25, dur)


# Sections (mesures) : intro 0–3, arpège 4–7, groove 8–15, sommet 16–23,
# fin 24–27 (nappe et arpège qui s'éteignent).
KICK, KS, HAT = kick(), snare(), hat()
ARP = [0, 1, 2, 1, 2, 0, 1, 2]  # indices dans l'accord, en croches
MELODY = [  # (temps depuis le début de la mesure, note, durée en temps), par accord
    [(0, 76, 1.5), (1.5, 74, 0.5), (2, 72, 1), (3, 74, 1)],
    [(0, 74, 1.5), (1.5, 71, 0.5), (2, 67, 2)],
    [(0, 72, 1), (1, 76, 1), (2, 79, 1.5), (3.5, 77, 0.5)],
    [(0, 77, 1.5), (1.5, 76, 0.5), (2, 72, 1), (3, 69, 1)],
]

for bar in range(BARS):
    c = bar % 4
    t0 = bar * BAR
    fade = 1.0 if bar < 24 else max(0.0, 1 - (bar - 23) / 5)
    add(pad(CHORDS[c], BAR), t0, 0.0, 0.22 * (min(1, (bar + 1) / 3) if bar < 3 else fade))
    if bar >= 4:
        for k in range(8):
            midi = CHORDS[c][ARP[k]] + 12
            add(pluck(midi), t0 + k * BEAT / 2, -0.35 if k % 2 else 0.35, 0.16 * fade)
    if 8 <= bar < 24:
        for beat in range(4):
            add(bass(ROOTS[c], BEAT * 0.95), t0 + beat * BEAT, 0.0, 0.32)
            add(KICK, t0 + beat * BEAT, 0.0, 0.55)
            if beat in (1, 3):
                add(KS, t0 + beat * BEAT, 0.1, 0.32)
            for h in range(2):
                add(HAT, t0 + beat * BEAT + h * BEAT / 2, -0.3, 0.12 if h else 0.07)
    if 16 <= bar < 24:
        for at, midi, d in MELODY[c]:
            add(lead(midi, d * BEAT), t0 + at * BEAT, 0.15, 0.2)
# Final : accord de do tenu et coup de grosse caisse.
add(pad([48, 60, 64, 67], 4.0), 24 * BAR, 0.0, 0.16)
add(KICK, 24 * BAR, 0.0, 0.6)

# Réverbération : quelques échos amortis, croisés entre les canaux.
for delay, g in ((0.031, 0.35), (0.047, 0.3), (0.071, 0.25), (0.113, 0.2), (0.163, 0.15)):
    d = int(delay * SR)
    left[d:] += lowpass(right[:-d], 4_000) * g * 0.5
    right[d:] += lowpass(left[:-d], 4_000) * g * 0.5

mix = np.stack([left, right], axis=1)
mix = np.tanh(mix * 1.3)
mix /= np.abs(mix).max() / 0.89
end = int(LENGTH * SR)
mix = mix[:end]
mix[-int(2.5 * SR):] *= np.linspace(1, 0, int(2.5 * SR))[:, None]
wavfile.write(OUT, SR, (mix * 32_767).astype(np.int16))
print(f"{OUT} : {len(mix) / SR:.1f} s")
