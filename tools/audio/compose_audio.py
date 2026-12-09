"""Musique et ambiances de CityMayor, entièrement synthétisées ici (aucun
échantillon, aucun emprunt) : `python3 compose_audio.py DOSSIER` écrit des
WAV que `make_audio.sh` encode en Ogg Vorbis dans `crates/render/assets/audio`.

Musique : quatre morceaux calmes (piano électrique, cordes pincées,
nappes, cloches, basse, batterie feutrée), chacun dans sa tonalité, son
tempo et sa progression ; la mélodie est tirée au sort (graine fixe) sur
les notes des accords, en phrases répétées puis variées.

Ambiances : boucles sans couture de 40 s (ville, oiseaux, nuit, vent, eau),
mélangées en jeu selon la caméra, l'heure et la saison."""

import os
import sys

import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, fftconvolve, sosfilt

SR = 44_100
OUT = sys.argv[1] if len(sys.argv) > 1 else "audio_out"
os.makedirs(OUT, exist_ok=True)


def hz(midi):
    return 440.0 * 2 ** ((midi - 69) / 12)


def lowpass(x, f, order=2):
    return sosfilt(butter(order, f, "low", fs=SR, output="sos"), x)


def highpass(x, f, order=2):
    return sosfilt(butter(order, f, "high", fs=SR, output="sos"), x)


def bandpass(x, lo, hi, order=2):
    return sosfilt(butter(order, [lo, hi], "band", fs=SR, output="sos"), x)


class Mix:
    """Bus stéréo avec envoi de réverbération."""

    def __init__(self, seconds):
        n = int(seconds * SR)
        self.dry = np.zeros((2, n))
        self.wet = np.zeros((2, n))

    def add(self, sig, start, pan=0.0, gain=1.0, reverb=0.25):
        i = int(start * SR)
        n = min(len(sig), self.dry.shape[1] - i)
        if n <= 0 or i < 0:
            return
        l, r = np.cos((pan + 1) * np.pi / 4), np.sin((pan + 1) * np.pi / 4)
        s = sig[:n] * gain
        self.dry[0, i:i + n] += s * l
        self.dry[1, i:i + n] += s * r
        self.wet[0, i:i + n] += s * l * reverb
        self.wet[1, i:i + n] += s * r * reverb

    def render(self, rng, room=2.6):
        m = int(room * SR)
        t = np.arange(m) / SR
        out = self.dry.copy()
        for ch in range(2):
            ir = rng.standard_normal(m) * np.exp(-t * 6.9 / room)
            ir = lowpass(ir, 5_500) * 0.12
            ir[: int(0.012 * SR)] = 0.0  # pré-délai
            out[ch] += fftconvolve(self.wet[ch], ir)[: out.shape[1]]
        return out


def adsr(n, a, rel, total):
    t = np.arange(n) / SR
    e = np.minimum(t / max(a, 1e-4), 1.0)
    return e * np.clip((total - t) / max(rel, 1e-4), 0.0, 1.0)


# ------------------------------------------------------------- instruments


def epiano(f, dur, vel=1.0):
    n = int((dur + 1.8) * SR)
    t = np.arange(n) / SR
    s = np.zeros(n)
    for k, (amp, dec) in enumerate([(1.0, 1.1), (0.45, 2.0), (0.18, 3.2), (0.08, 4.5)], start=1):
        s += amp * np.sin(2 * np.pi * f * k * t + 0.3 * k) * np.exp(-t * dec)
    # Attaque du marteau et léger trémolo.
    s += 0.25 * np.sin(2 * np.pi * f * 7.1 * t) * np.exp(-t * 40)
    s *= 1 + 0.06 * np.sin(2 * np.pi * 4.6 * t)
    return s * adsr(n, 0.004, 0.35, dur + 1.5) * vel * 0.32


def pluck(f, dur, vel=1.0, bright=1.0):
    n = int((dur + 1.2) * SR)
    t = np.arange(n) / SR
    s = np.zeros(n)
    for k in range(1, 9):
        if f * k > 9_000:
            break
        s += np.sin(2 * np.pi * f * k * t) / k ** (1.3 / bright) * np.exp(-t * (1.6 + k * 1.1))
    return s * adsr(n, 0.002, 0.2, dur + 1.0) * vel * 0.3


def bell(f, dur, vel=1.0):
    n = int((dur + 3.0) * SR)
    t = np.arange(n) / SR
    index = 2.2 * np.exp(-t / 0.5)
    s = np.sin(2 * np.pi * f * t + index * np.sin(2 * np.pi * f * 3.5 * t)) * np.exp(-t * 1.2)
    return s * adsr(n, 0.003, 0.5, dur + 2.5) * vel * 0.18


def pad(freqs, dur, rng, cutoff=1_400.0):
    n = int((dur + 1.5) * SR)
    t = np.arange(n) / SR
    s = np.zeros(n)
    for f in freqs:
        for d in (-0.004, 0.0, 0.0045):
            ph = (t * f * (1 + d) + rng.random()) % 1.0
            s += 2 * ph - 1
    s = lowpass(s / (3 * len(freqs)), cutoff)
    return s * adsr(n, min(1.2, dur * 0.4), 1.2, dur + 1.2) * 0.22


def bass(f, dur, vel=1.0):
    n = int((dur + 0.3) * SR)
    t = np.arange(n) / SR
    s = np.sin(2 * np.pi * f * t) + 0.25 * np.sin(4 * np.pi * f * t) + 0.08 * np.sin(6 * np.pi * f * t)
    return s * adsr(n, 0.01, 0.12, dur) * np.exp(-t * 0.6) * vel * 0.42


def kick(rng):
    n = int(0.35 * SR)
    t = np.arange(n) / SR
    f = 48 + 70 * np.exp(-t * 30)
    return np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t * 11) * 0.55


def shaker(rng):
    n = int(0.09 * SR)
    t = np.arange(n) / SR
    return lowpass(highpass(rng.standard_normal(n), 5_000), 11_000) * np.exp(-t * 60) * np.minimum(t / 0.01, 1) * 0.045


def rim(rng):
    n = int(0.12 * SR)
    t = np.arange(n) / SR
    s = bandpass(rng.standard_normal(n), 1_500, 4_000) * np.exp(-t * 45) * 0.16
    s += np.sin(2 * np.pi * 820 * t) * np.exp(-t * 60) * 0.12
    return s


# --------------------------------------------------------------- musique


MAJOR = [0, 2, 4, 5, 7, 9, 11]
DORIAN = [0, 2, 3, 5, 7, 9, 10]

RHYTHMS = [
    [(0, 1.5), (1.5, 0.5), (2, 1), (3, 1)],
    [(0, 1), (1, 1), (2, 2)],
    [(0.5, 0.5), (1, 1), (2, 0.5), (2.5, 1.5)],
    [(0, 2), (2, 1), (3, 0.5), (3.5, 0.5)],
    [(0, 0.5), (0.5, 0.5), (1, 1.5), (3, 1)],
    [(0, 3), (3, 1)],
]


def scale_notes(tonic, mode, lo, hi):
    return [m for m in range(lo, hi + 1) if (m - tonic) % 12 in mode]


def nearest(pool, target):
    return min(pool, key=lambda m: abs(m - target))


def make_phrase(rng, chords, tonic, mode, lo, hi, start_note):
    """Deux mesures de mélodie : notes de l'accord sur les temps forts,
    notes de passage par degrés conjoints ailleurs."""
    notes = []
    current = start_note
    pool = scale_notes(tonic, mode, lo, hi)
    for bar, chord in enumerate(chords):
        rhythm = RHYTHMS[rng.integers(len(RHYTHMS))]
        tones = [m for m in pool if (m - chord[0]) % 12 in [(c - chord[0]) % 12 for c in chord]]
        for beat, length in rhythm:
            strong = beat in (0, 2)
            if strong:
                current = nearest(tones, current + rng.integers(-4, 5))
            else:
                i = pool.index(nearest(pool, current))
                i = int(np.clip(i + rng.choice([-2, -1, 1, 1, 2]), 0, len(pool) - 1))
                current = pool[i]
            notes.append((bar * 4 + beat, length, current))
    return notes


def compose(name, *, tonic, mode, bpm, progression, lead, seed, bars_per_section=8, drums=True, bells=False, seconds=None):
    rng = np.random.default_rng(seed)
    beat = 60 / bpm
    bar = 4 * beat
    # intro, A, B, A, pont (sans batterie), A, fin
    plan = ["intro", "A", "B", "A2", "bridge", "A", "outro"]
    total_bars = bars_per_section * len(plan)
    length = total_bars * bar + 6.0
    mix = Mix(length)
    chords = [[tonic + iv + 12 * o for iv, o in zip(c, (0, 0, 0))] for c in progression]

    # Mélodies : une phrase A (répétée), une phrase B.
    def section_melody(chord_seq, start):
        melody = []
        for k in range(0, len(chord_seq), 2):
            pair = chord_seq[k:k + 2]
            melody.append(make_phrase(rng, pair, tonic, mode, tonic - 3, tonic + 12, start))
            start = melody[-1][-1][2]
        return melody

    seq = [chords[i % len(chords)] for i in range(bars_per_section)]
    phrase_a = section_melody(seq, tonic + 4)
    phrase_b = section_melody(seq[::-1] if len(chords) > 2 else seq, tonic + 7)
    # La dernière note de A se pose sur la tonique.
    if phrase_a:
        last = phrase_a[-1][-1]
        phrase_a[-1][-1] = (last[0], 2.0, nearest(scale_notes(tonic, mode, tonic - 3, tonic + 12), tonic))

    t0 = 0.0
    for section in plan:
        for b in range(bars_per_section):
            chord = seq[b]
            start = t0 + b * bar
            fade = 1.0
            if section == "intro":
                fade = 0.35 + 0.65 * b / bars_per_section
            if section == "outro":
                fade = 1.0 - b / bars_per_section * 0.85
            # Nappe tenue (ouverte) et basse.
            voicing = [hz(chord[0] - 12), hz(chord[1]), hz(chord[2]), hz(chord[0] + 12)]
            mix.add(pad(voicing, bar, rng), start, pan=0.0, gain=fade * (1.2 if section == "bridge" else 0.8), reverb=0.5)
            if section not in ("intro",):
                pattern = [(0, 1.5), (1.5, 0.5), (2, 2)] if section != "bridge" else [(0, 4)]
                for bt, ln in pattern:
                    root = chord[0] - 24 if bt != 1.5 else chord[2] - 24
                    mix.add(bass(hz(root), ln * beat * 0.95), start + bt * beat, gain=fade, reverb=0.05)
            # Accompagnement : arpège en croches ou accords.
            if lead == "piano":
                for k, bt in enumerate([0, 1.5, 2.5, 3]):
                    note = chord[[0, 1, 2, 1][k]] + (12 if k == 2 else 0)
                    mix.add(epiano(hz(note), beat * 0.9, 0.55), start + bt * beat, pan=-0.25, gain=fade, reverb=0.3)
            else:
                arp = [chord[0], chord[1], chord[2], chord[0] + 12, chord[2], chord[1], chord[2], chord[1] + 12]
                for k, note in enumerate(arp):
                    mix.add(pluck(hz(note), beat * 0.5, 0.5 + 0.2 * (k % 2 == 0)), start + k * beat / 2, pan=0.3, gain=fade, reverb=0.25)
            # Batterie feutrée.
            if drums and section in ("A", "B", "A2"):
                for bt in (0, 2.5):
                    mix.add(kick(rng), start + bt * beat, gain=0.9, reverb=0.03)
                mix.add(rim(rng), start + 1 * beat, pan=0.15, reverb=0.2)
                mix.add(rim(rng), start + 3 * beat, pan=0.15, reverb=0.2)
                for k in range(8):
                    jitter = rng.normal(0, 0.006)
                    mix.add(shaker(rng), start + k * beat / 2 + jitter, pan=-0.4, gain=0.7 + 0.4 * (k % 2), reverb=0.1)
        # Mélodie.
        melody = {"A": phrase_a, "A2": phrase_a, "B": phrase_b, "bridge": phrase_b if bells else [], "outro": phrase_a[:1]}.get(section, [])
        for p, phrase in enumerate(melody):
            for beat_at, ln, note in phrase:
                at = t0 + (p * 2 * 4 + beat_at) * beat + rng.normal(0, 0.008)
                vel = 0.75 + 0.25 * rng.random()
                if section == "A2":
                    note += 12 if rng.random() < 0.25 else 0
                if section == "bridge" or (bells and section == "B"):
                    mix.add(bell(hz(note + 12), ln * beat, vel), at, pan=0.2, gain=0.9, reverb=0.55)
                elif lead == "piano":
                    mix.add(epiano(hz(note + 12), ln * beat, vel), at, pan=0.1, gain=1.1, reverb=0.35)
                else:
                    mix.add(pluck(hz(note + 12), ln * beat, vel, bright=1.4), at, pan=-0.1, gain=1.25, reverb=0.3)
        t0 += bars_per_section * bar

    out = mix.render(rng)
    n_end = int(t0 * SR + 5.0 * SR)
    out = out[:, :n_end]
    # Fin en fondu, normalisation douce.
    fade_n = int(4.0 * SR)
    out[:, -fade_n:] *= np.linspace(1, 0, fade_n) ** 2
    out = np.tanh(out / np.max(np.abs(out)) * 1.2) * 0.72
    write(name, out)


def write(name, stereo):
    data = (np.clip(stereo.T, -1, 1) * 32_000).astype(np.int16)
    wavfile.write(os.path.join(OUT, f"{name}.wav"), SR, data)
    print(name, f"{stereo.shape[1] / SR:.1f} s")


# -------------------------------------------------------------- ambiances

LOOP_S = 40.0
XFADE_S = 3.0


def seamless(stereo):
    """Boucle sans couture : la queue (après LOOP_S) se fond dans le début."""
    n = int(LOOP_S * SR)
    x = int(XFADE_S * SR)
    out = stereo[:, :n].copy()
    ramp = np.sin(np.linspace(0, np.pi / 2, x)) ** 2
    out[:, :x] = stereo[:, :x] * ramp + stereo[:, n:n + x] * (1 - ramp)
    return out


def slow_noise(rng, n, rate_hz):
    """Courbe lisse aléatoire (0..1) qui varie à `rate_hz`."""
    k = max(int(n / SR * rate_hz) + 3, 4)
    pts = rng.random(k)
    return np.interp(np.arange(n), np.linspace(0, n, k), pts)


def ambience_wind(rng):
    n = int((LOOP_S + XFADE_S) * SR)
    out = np.zeros((2, n))
    for ch in range(2):
        noise = rng.standard_normal(n)
        gust = slow_noise(rng, n, 0.25) ** 1.5
        low = lowpass(noise, 380) * (0.3 + 0.9 * gust)
        whistle = bandpass(rng.standard_normal(n), 700, 1_300) * gust ** 3 * 0.25
        out[ch] = low + whistle
    return seamless(out / np.max(np.abs(out)) * 0.55)


def ambience_water(rng):
    n = int((LOOP_S + XFADE_S) * SR)
    out = np.zeros((2, n))
    for ch in range(2):
        base = lowpass(rng.standard_normal(n), 500) * 0.25
        out[ch] += base * (0.6 + 0.4 * slow_noise(rng, n, 0.4))
    # Clapotis : bouffées de bruit filtré, enveloppe en cloche.
    t_at = 0.0
    while t_at < LOOP_S + XFADE_S - 1:
        t_at += rng.uniform(0.25, 0.9)
        length = rng.uniform(0.25, 0.7)
        m = int(length * SR)
        env = np.sin(np.linspace(0, np.pi, m)) ** 2
        f = rng.uniform(500, 1_400)
        burst = bandpass(rng.standard_normal(m), f, f * 2.4) * env * rng.uniform(0.15, 0.4)
        i = int(t_at * SR)
        pan = rng.uniform(-0.8, 0.8)
        j = min(m, n - i)
        out[0, i:i + j] += burst[:j] * (1 - pan) / 2
        out[1, i:i + j] += burst[:j] * (1 + pan) / 2
    return seamless(out / np.max(np.abs(out)) * 0.55)


def chirp_call(rng):
    """Un chant d'oiseau : suite de sifflements glissés."""
    kind = rng.integers(3)
    notes = []
    base = rng.uniform(2_400, 4_800)
    count = rng.integers(2, 7)
    t = 0.0
    for _ in range(count):
        length = rng.uniform(0.05, 0.16) if kind != 2 else rng.uniform(0.18, 0.35)
        f0 = base * rng.uniform(0.85, 1.2)
        f1 = f0 * (rng.uniform(1.2, 1.6) if kind == 0 else rng.uniform(0.6, 0.9))
        m = int(length * SR)
        f = np.linspace(f0, f1, m)
        if kind == 1:
            f += 220 * np.sin(2 * np.pi * 38 * np.arange(m) / SR)
        sig = np.sin(2 * np.pi * np.cumsum(f) / SR) * np.sin(np.linspace(0, np.pi, m)) ** 1.5
        notes.append((t, sig))
        t += length + rng.uniform(0.02, 0.12)
    total = np.zeros(int((t + 0.1) * SR))
    for at, sig in notes:
        i = int(at * SR)
        total[i:i + len(sig)] += sig
    return total


def ambience_birds(rng):
    n = int((LOOP_S + XFADE_S) * SR)
    out = np.zeros((2, n))
    # Feuillage : bruissement doux.
    for ch in range(2):
        out[ch] += lowpass(highpass(rng.standard_normal(n), 1_500), 6_000) * (0.006 + 0.018 * slow_noise(rng, n, 0.3) ** 2)
    birds = [(rng.uniform(-0.9, 0.9), rng.uniform(0.35, 1.0)) for _ in range(5)]
    t_at = 0.3
    while t_at < LOOP_S + XFADE_S - 2:
        pan, dist = birds[rng.integers(len(birds))]
        call = chirp_call(rng)
        call = lowpass(call, 9_000 - 5_000 * (1 - dist)) * 0.22 * dist
        i = int(t_at * SR)
        j = min(len(call), n - i)
        out[0, i:i + j] += call[:j] * (1 - pan) / 2
        out[1, i:i + j] += call[:j] * (1 + pan) / 2
        t_at += rng.uniform(0.4, 2.2)
    mix = Mix(LOOP_S + XFADE_S)
    mix.dry = out
    mix.wet = out * 0.35
    out = mix.render(rng, room=1.4)
    return seamless(out / np.max(np.abs(out)) * 0.5)


def ambience_night(rng):
    n = int((LOOP_S + XFADE_S) * SR)
    out = np.zeros((2, n))
    for ch in range(2):
        out[ch] += lowpass(rng.standard_normal(n), 300) * 0.06 * (0.5 + slow_noise(rng, n, 0.2))
    # Grillons : trains d'impulsions vers 4,5 kHz.
    for _ in range(7):
        pan = rng.uniform(-0.9, 0.9)
        f = rng.uniform(3_900, 5_200)
        dist = rng.uniform(0.3, 1.0)
        rate = rng.uniform(14, 22)
        t_at = rng.uniform(0, 1.5)
        while t_at < LOOP_S + XFADE_S - 1:
            pulses = rng.integers(3, 7)
            m = int(pulses / rate * SR)
            tt = np.arange(m) / SR
            gate = (np.sin(2 * np.pi * rate * tt) > 0.3).astype(float)
            gate = lowpass(gate, 300)
            sig = np.sin(2 * np.pi * f * tt) * gate * 0.07 * dist
            i = int(t_at * SR)
            j = min(m, n - i)
            out[0, i:i + j] += sig[:j] * (1 - pan) / 2
            out[1, i:i + j] += sig[:j] * (1 + pan) / 2
            t_at += pulses / rate + rng.uniform(0.25, 1.2)
    # Une chouette de loin en loin.
    for at in (7.5, 26.0):
        m = int(1.4 * SR)
        tt = np.arange(m) / SR
        hoot = np.zeros(m)
        for k, (s0, ln) in enumerate([(0.0, 0.35), (0.55, 0.6)]):
            a, b = int(s0 * SR), int((s0 + ln) * SR)
            seg = tt[: b - a]
            hoot[a:b] += np.sin(2 * np.pi * (390 - 25 * k) * seg) * np.sin(np.linspace(0, np.pi, b - a)) ** 2
        hoot = lowpass(hoot, 1_200) * 0.12
        i = int(at * SR)
        out[0, i:i + m] += hoot * 0.7
        out[1, i:i + m] += hoot * 0.3
    mix = Mix(LOOP_S + XFADE_S)
    mix.dry = out
    mix.wet = out * 0.4
    out = mix.render(rng, room=2.0)
    return seamless(out / np.max(np.abs(out)) * 0.45)


def ambience_city(rng):
    n = int((LOOP_S + XFADE_S) * SR)
    out = np.zeros((2, n))
    # Rumeur lointaine : bruit brun et grondement grave.
    for ch in range(2):
        brown = np.cumsum(rng.standard_normal(n))
        brown = highpass(brown - np.mean(brown), 30)
        brown /= np.max(np.abs(brown))
        out[ch] += lowpass(brown, 700) * 0.35 * (0.7 + 0.3 * slow_noise(rng, n, 0.15))
        out[ch] += bandpass(rng.standard_normal(n), 200, 1_600) * 0.02
    # Voitures qui passent : souffle de pneus et moteur, panoramique.
    t_at = 0.5
    while t_at < LOOP_S + XFADE_S - 4:
        length = rng.uniform(2.5, 5.0)
        m = int(length * SR)
        tt = np.linspace(-1, 1, m)
        env = 1 / (1 + (tt * 3.2) ** 2)
        direction = rng.choice([-1, 1])
        pan = np.clip(tt * direction * 1.1, -1, 1)
        tyre = bandpass(rng.standard_normal(m), 300, 2_400) * 0.6
        rpm = rng.uniform(55, 95) * (1.06 - 0.12 * (tt > 0))
        engine = np.sin(2 * np.pi * np.cumsum(rpm) / SR) + 0.5 * np.sin(4 * np.pi * np.cumsum(rpm) / SR)
        car = (tyre + 0.35 * lowpass(engine, 400)) * env * rng.uniform(0.2, 0.5)
        i = int(t_at * SR)
        j = min(m, n - i)
        out[0, i:i + j] += car[:j] * (1 - pan[:j]) / 2
        out[1, i:i + j] += car[:j] * (1 + pan[:j]) / 2
        t_at += rng.uniform(0.6, 2.4)
    # Rares bruits de ville : klaxon lointain, frein de bus.
    for at in rng.uniform(3, LOOP_S - 3, 2):
        m = int(0.4 * SR)
        tt = np.arange(m) / SR
        horn = (np.sign(np.sin(2 * np.pi * 410 * tt)) + np.sign(np.sin(2 * np.pi * 517 * tt))) * adsr(m, 0.01, 0.08, 0.4)
        horn = lowpass(horn, 1_600) * 0.035
        i = int(at * SR)
        pan = rng.uniform(-0.7, 0.7)
        out[0, i:i + m] += horn * (1 - pan) / 2
        out[1, i:i + m] += horn * (1 + pan) / 2
    mix = Mix(LOOP_S + XFADE_S)
    mix.dry = out
    mix.wet = out * 0.3
    out = mix.render(rng, room=1.8)
    return seamless(out / np.max(np.abs(out)) * 0.55)


if __name__ == "__main__":
    # Tonalités : do = 48, sol = 43, la = 45, ré = 50 (accords en MIDI relatif).
    I, ii, iii, IV, V, vi = [0, 4, 7], [2, 5, 9], [4, 7, 11], [5, 9, 12], [7, 11, 14], [9, 12, 16]
    compose("music_morning_avenue", tonic=60, mode=MAJOR, bpm=92, progression=[I, iii, IV, V], lead="piano", seed=11)
    compose("music_green_belt", tonic=55, mode=MAJOR, bpm=104, progression=[I, V, vi, IV], lead="pluck", seed=23)
    compose("music_harbour_lights", tonic=57, mode=MAJOR, bpm=78, progression=[IV, I, V, vi], lead="piano", seed=37, bells=True)
    i_d, IV_d, VII_d, v_d = [0, 3, 7], [5, 9, 12], [10, 14, 17], [7, 10, 14]
    compose("music_night_shift", tonic=50, mode=DORIAN, bpm=72, progression=[i_d, IV_d, i_d, VII_d], lead="pluck", seed=41, drums=False, bells=True)

    rng = np.random.default_rng(5)
    write("ambience_city", ambience_city(rng))
    write("ambience_birds", ambience_birds(rng))
    write("ambience_night", ambience_night(rng))
    write("ambience_wind", ambience_wind(rng))
    write("ambience_water", ambience_water(rng))
