"""Bâtiments de services de CityMayor (Blender, sans interface).

    blender -b --factory-startup --python tools/blender/make_services.py -- crates/render/assets/buildings
    (ajouter `--apercu dossier` pour rendre une image de contrôle par bâtiment,
    `--seul genre,genre` pour ne produire que quelques bâtiments)

Produit `services.glb`. Mêmes outils, couches et repère que `make_catalog.py`.
Formes originales ; la liste des services suit l'étude `docs/CS2_BATIMENTS.md`.

Nom d'un maillage : `service.genre.largeur.profondeur.sol` (+ `.loin`, `.arbres`)
  genre               clé de `sim_core::ServiceKind`
  largeur, profondeur emprise, en cases de 8 m
"""

import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import make_catalog as cat  # noqa: E402
from service_kit import *  # noqa: E402,F403


# --------------------------------------------------------- éducation

def elementary_school():
    m, x, y = service("elementary_school", 6, 5, "l")
    # Deux ailes basses colorées autour d'une cour, préau et jeux.
    a = (-x + 2, -x + 12, y + 3, -5)
    b = (-x + 12, x - 3, y + 3, y + 13)
    m.block(a, 1, "brique", roof="gable_y", lobby=MSHOP, rise=2.6, back=BRICK_W)
    m.block(b, 2, "brique", roof="gable", rise=2.8)
    h = (-x + 8, -x + 14, y + 11, y + 17)
    m.block(h, 2, "enduit", tint=(1.0, 0.86, 0.5), units=False)
    m.box((h[0] + 2, h[1] - 2, h[2] + 2, h[3] - 2), 6.6, 8.6, PLASTER, (1, 0.97, 0.9), ZINC)
    m.hip((h[0] + 2, h[1] - 2, h[2] + 2, h[3] - 2), 8.6, 1.6, ZINC)
    # Cour : sol souple, marelle, jeux.
    c = (-x + 13, x - 2, y + 14.5, -5)
    m.ground(c, ASPHALT, (1, 0.95, 0.9))
    m.top((c[0] + 1, c[0] + 8, c[2] + 1, c[2] + 7), -0.1, PAINT, (0.72, 0.3, 0.2), False)
    for k in range(5):
        m.top((c[0] + 11, c[0] + 12, c[2] + 1 + k * 1.1, c[2] + 2 + k * 1.1), -0.1, PAINT, [RED, YELLOW, BLUE, GREEN, ORANGE][k], False)
    playset(m, c[0] + 4.5, c[2] + 4)
    m.box((c[0] + 1, c[1] - 1, c[2] - 1.5, c[2] + 2.0), 3.0, 3.25, PAINT, (0.9, 0.6, 0.2), ZINC, far=True, bottom=True)
    for k in range(6):
        m.cyl(c[0] + 2 + k * (c[1] - c[0] - 4) / 5, c[2] + 1.7, 0.1, -0.8, 3.0, PAINT, YELLOW, 6, far=False, cap=False)
    m.entrance(-x + 7, -5, 5.5, 3.2, 2.2, RED, CAP)
    m.flag(x - 4, -3, BLUE)
    m.wire([(-x + 13, -2), (x - 1, -2), (x - 1, y + 1), (-x + 1, y + 1)], 1.6, (0.2, 0.4, 0.3))
    m.vehicle(x - 9, -3.4, "bus", YELLOW, "x", BLACK)
    m.trees += [(-x + 2.5, -2.2), (-x + 11, -2.2), (x - 3, -8), (x - 3, y + 4.5 + 10)]
    for k in range(3):
        m.bench(c[0] + 3 + 5 * k, -6.2)


def high_school():
    m, x, y = service("high_school", 8, 6, "l")
    front = (-x + 3, x - 18, -18, -6)
    m.block(front, 2, "brique_claire", lobby=MSHOP)
    e = (-x + 18, -x + 28, -18.5, -4.5)
    m.block(e, 4, "rideau", units=False, roof="flat")
    m.entrance(-x + 23, -4.5, 8, 3.4, 2.4, DARK, CAP, 1.6, 2)
    wing = (-x + 3, -x + 14, y + 3, -18)
    m.block(wing, 3, "brique_claire")
    gym = (x - 30, x - 4, y + 3, y + 20)
    m.hall(gym, 8, BRICK, (0.95, 0.88, 0.84), "vault", 3.0)
    m.walls((gym[0] - 0.03, gym[1] + 0.03, gym[2] - 0.03, gym[3] + 0.03), 5.0, 7.0, CURTAIN, far=False)
    lib = (x - 17, x - 4, -17, -7)
    m.block(lib, 1, "lames", roof="shed", rise=2.0)
    m.ground((-x + 15, x - 31, y + 4, -19.5), PAVING)
    for k in range(3):
        m.bed((-x + 17 + 5 * k, -x + 20 + 5 * k, y + 10, y + 13))
        m.bench(-x + 18.5 + 5 * k, y + 8.5)
    m.court((x - 30, x - 5, -27, -19.5), (0.16, 0.33, 0.42))
    for s in (x - 29, x - 6):
        hoop(m, s, -23.2, 1 if s < x - 15 else -1)
    for k, c in enumerate((RED, WHITE, BLUE)):
        m.flag(-x + 30.5 + k * 2.4, -3, c)
    m.trees_row(-x + 3, -x + 17, -3, 4)
    m.trees_row(x - 17, x - 2, -3.5, 4)


def college():
    m, x, y = service("college", 8, 7, "p")
    # Cloître de brique autour d'un jardin, tour d'horloge en façade.
    for r in ((-x + 3, x - 3, -17, -5), (-x + 3, x - 3, y + 3, y + 14)):
        m.block(r, 3, "brique", roof="gable", rise=3.4, roof_layer=SLATE)
    for r in ((-x + 3, -x + 14, y + 14, -17), (x - 14, x - 3, y + 14, -17)):
        m.block(r, 2, "brique", roof="gable_y", rise=3.2, roof_layer=SLATE)
    t = (-4, 4, -17.5, -3.5)
    m.plinth(t)
    m.walls(t, 0, 13, ASHLAR)
    m.flat(t, 13, 0.8, units=False)
    u = (-3, 3, -14, -8)
    m.walls(u, 13.0, 20, ASHLAR, tint=(1, 0.96, 0.9))
    m.box((-3.3, 3.3, -14.3, -7.7), 20, 20.5, CONCRETE, CREAM, bottom=True)
    m.hip((-3, 3, -14, -8), 20.5, 5.0, SLATE)
    clock(m, 0, -7.9, 17.4, 1.5)
    m.entrance(0, -3.5, 6, 3.6, 1.5, (0.3, 0.2, 0.14), CAP, 1.5, 2)
    for s in (-1, 1):
        for c in (1, 2):
            gx = s * (x - 8 * c - 1)
            m.box((gx - 2, gx + 2, -5, -4.6), -1, 9.5, BRICK, W)
            m.poly([(gx - 2.3, -4.6, 9.5), (gx + 2.3, -4.6, 9.5), (gx, -4.6, 12.2)], BRICK, W, (0, 1, 0))
            for q in (-1, 1):
                m.poly([(gx + q * 2.3, -4.5, 9.4), (gx, -4.5, 12.3), (gx, -8, 12.3), (gx + q * 2.3, -8, 9.4)], SLATE, W, (q, 0, 1))
            m.window(gx, -4.56, 1.2, 1.6, 2.0)
            m.window(gx, -4.56, 4.2, 1.6, 2.0)
            m.window(gx, -4.56, 7.2, 1.6, 2.0)
    m.lawn((-x + 15, x - 15, y + 15, -18))
    m.path(-1.5, 1.5, y + 14, -17)
    m.path(-x + 14, x - 14, -29.5, -26.5)
    fountain(m, 0, -28, 2.6)
    m.trees += [(-9, -22), (9, -22), (-9, -35), (9, -35)]
    for s in (-1, 1):
        m.bed((s * (x - 9) - 5, s * (x - 9) + 5, -3.6, -2))
        m.trees += [(s * (x - 2.5), -2.4)]


def university():
    m, x, y = service("university", 12, 9, "l")
    # Grande bibliothèque à coupole, ailes, laboratoires modernes derrière.
    c = (-13, 13, -34, -12)
    m.podium((-17, 17, -37, -9), 1.0)
    m.steps(-9, 9, -9, 1.0, 7)
    m.block(c, 3, "pierre_taille", 1.0, units=False)
    m.portico(-9, 9, -12, 3.2, 1.0, 8.2, 8)
    m.lathe(0, -23, [(8, 10.6), (8, 14)], ASHLAR, W, 24, 10, False)
    m.lathe(0, -23, [(8.5, 14), (8.5, 14.6), (8.0, 14.6)], CONCRETE, CREAM, 24, 10, False)
    m.dome(0, -23, 8, 14.6, ZINC, (0.62, 0.86, 0.76), 28, 0.85)
    m.lathe(0, -23, [(1.3, 21.2), (1.2, 23.4), (0.0, 25.0)], CONCRETE, CREAM, 10, 5, False)
    for s in (-1, 1):
        w = (min(s * 17, s * (x - 4)), max(s * 17, s * (x - 4)), -30, -16)
        m.block(w, 3, "pierre_taille", roof="hip", rise=3.6, roof_layer=SLATE)
        n = (min(s * (x - 18), s * (x - 4)), max(s * (x - 18), s * (x - 4)), y + 4, -30)
        m.block(n, 4, "brique_claire" if s < 0 else "rideau")
    lab = (-22, 22, y + 4, y + 18)
    m.block(lab, 4, "lames", lobby=None)
    for k in range(3):
        m.solar(-18 + 13 * k, -9 + 13 * k, y + 6, y + 10, 12.2, 13.8)
    m.box((-x + 18, -22, y + 8, y + 12), 4.4, 7.6, CURTAIN, W, FLAT, bottom=True)
    m.ground((-26, 26, -9, 0), PAVING)
    m.ground((-22, 22, y + 19, -38), PAVING)
    m.lawn((-18, -4, y + 22, -40))
    m.lawn((4, 18, y + 22, -40))
    fountain(m, 0, -47, 2.4)
    m.badge(0, -8.55, 10.3, 1.5, CAP)
    for s in (-1, 1):
        m.flag(s * 14, -5, (BLUE, RED)[s > 0])
        m.bed((s * 20 - 4, s * 20 + 4, -6, -3.5))
        m.trees_row(s * 28 if s > 0 else -x + 3, x - 3 if s > 0 else -28, -4, 4)
        m.trees_row(s * 28 if s > 0 else -x + 3, x - 3 if s > 0 else -28, -11, 4)
        m.trees += [(s * 7, -43), (s * 15, -43), (s * 11, -50)]
        for k in range(3):
            m.lamp(s * 11, -2.5 - 3 * k)


# ------------------------------------------------------------- santé

def medical_clinic():
    m, x, y = service("medical_clinic", 4, 4, "a")
    r = (-x + 2, x - 9, y + 3, -8)
    m.block(r, 1, "enduit", lobby=MSHOP, tint=WHITE)
    s = (x - 9, x - 2, y + 6, -11)
    m.block(s, 0, "enduit", lobby=CURTAIN, tint=WHITE, units=False)
    m.walls((r[0] - 0.05, r[1] + 0.05, r[2] - 0.05, r[3] + 0.05), 4.6, 5.2, PAINT, tint=(0.05, 0.45, 0.3), far=False)
    m.entrance(-x + 9, -8, 6, 3.3, 2.2, (0.05, 0.4, 0.28), CROSS)
    xs = m.stalls(x - 14, x - 1, -6)
    m.vehicle(xs[1], -3.5, "van", WHITE, band=RED)
    m.vehicle(xs[3], -3.5, "car", BLUE)
    m.bed((-x + 1.5, -x + 5, -6, -1))
    m.totem(-x + 13.5, -1.6, CROSS, 3.4, (0.05, 0.4, 0.28))
    m.trees += [(-x + 1.8, -0.9 - 2), (x - 2, y + 3)]


def hospital():
    m, x, y = service("hospital", 9, 7, "a")
    base = (-x + 4, x - 4, y + 6, -16)
    m.block(base, 1, "enduit", lobby=CURTAIN, tint=WHITE, units=False)
    t1 = (-x + 8, x - 22, y + 10, y + 24)
    t2 = (x - 22, x - 8, y + 8, -19)
    for k, t in enumerate((t1, t2)):
        fl = 8 if k == 0 else 6
        m.walls(t, 7.5, 7.5 + 3 * fl, HOTEL, tint=WHITE, base=7.5)
        m.flat(t, 7.5 + 3 * fl, 0.8, units=k == 0)
        for z in range(2, fl, 2):
            m.walls((t[0] - 0.06, t[1] + 0.06, t[2] - 0.06, t[3] + 0.06), 7.35 + 3 * z, 7.75 + 3 * z, PAINT, tint=(0.1, 0.46, 0.42), far=False)
    core = (x - 25, x - 18, y + 14, y + 26)
    m.walls(core, 7.5, 36, CURTAIN, base=7.5)
    m.flat(core, 36, 0.5, units=False)
    m.badge(x - 21.5, y + 26.15, 32.6, 2.6, CROSS)
    m.helipad((t2[0] + t2[1]) / 2, (t2[2] + t2[3]) / 2 - 2, 6.2, 25.5, mark=RED)
    # Urgences : grand auvent et ambulances.
    em = (-x + 5, -x + 25, -16, -9)
    m.box(em, 4.2, 5.0, PAINT, RED, FLAT, bottom=True)
    for k in range(4):
        m.cyl(em[0] + 1 + 6 * k, -9.6, 0.22, -1, 4.2, PAINT, WHITE, 8, cap=False)
    m.badge(em[0] + 10, -8.95, 5.0, 1.7, CROSS)
    for k in range(3):
        m.vehicle(em[0] + 4 + 5.5 * k, -11.8, "van", WHITE, band=RED)
    m.entrance(8, -16, 9, 3.6, 4.5, WHITE, None, 1.4, 3)
    m.badge(8, -15.9, 5.2, 1.8, CROSS)
    xs = m.stalls(2, x - 3, -6.2)
    for k in (0, 2, 3, 6, 8):
        if k < len(xs):
            m.vehicle(xs[k], -3.7, "car", [BLUE, WHITE, RED, DARK, STEEL][k % 5])
    m.bed((-x + 1, -x + 3.4, -15, -2))
    m.bed((-2.5, 0.5, -6, -2))
    m.trees_row(-x + 4, x - 4, y + 3, 9)
    m.trees += [(-x + 2, -1.5), (-1, -8.5)]
    for k in range(4):
        m.lamp(4 + 8 * k, -7.5)


def cemetery():
    m, x, y = service("cemetery", 8, 7, "l")
    ch = (-5, 5, y + 4, y + 18)
    m.plinth(ch)
    m.walls(ch, 0, 6, STONE, tint=(0.95, 0.92, 0.86))
    m.gable(ch, 6, 5, SLATE, W, STONE, (0.95, 0.92, 0.86), "y")
    t = (-2, 2, y + 18, y + 22)
    m.plinth(t)
    m.walls(t, 0, 11, STONE, tint=(0.95, 0.92, 0.86))
    m.hip(t, 11, 4.5, SLATE, over=0.3)
    m.door(0, y + 22, 0, (0.5, 0.35, 0.25))
    for s in (-1, 1):
        for k in range(4):
            q = y + 5.5 + 3 * k
            m.wall((s * 5.03, q), (s * 5.03, q + 1.1), 2, 4.6, PAINT, (0.16, 0.2, 0.3), out=(s, 0), far=False)
            m.box((min(s * 5, s * 5.7), max(s * 5, s * 5.7), q - 1.2, q - 0.6), -1, 4.8, STONE, (0.88, 0.85, 0.8), far=False)
    m.path(-2, 2, y + 22, 0, GRAVEL)
    m.path(-x + 3, x - 3, -26.5, -23.5, GRAVEL)
    m.path(-x + 3, -x + 5, y + 4, -4, GRAVEL)
    m.path(x - 5, x - 3, y + 4, -4, GRAVEL)
    for s in (-1, 1):
        for row in range(9):
            if row == 4:
                continue
            for col in range(6):
                if m.rng.random() < 0.12:
                    continue
                px, py = s * (5.2 + 3.6 * col), -6 - 4.4 * row
                if py < y + 24 and abs(px) < 8:
                    continue
                g = m.rng.uniform(0.6, 0.85)
                m.box((px - 0.45, px + 0.45, py - 0.12, py + 0.12), -0.8, m.rng.uniform(0.5, 1.0), CONCRETE, (g, g, g * 0.98), far=False)
                if m.rng.random() < 0.6:
                    m.box((px - 0.5, px + 0.5, py + 0.12, py + 1.9), -0.8, -0.02, CONCRETE, (g * 0.95, g * 0.95, g * 0.92), far=False)
                if m.rng.random() < 0.3:
                    m.box((px - 0.25, px + 0.25, py + 0.3, py + 0.6), -0.1, 0.25, LAWN, m.rng.choice([RED, YELLOW, (0.7, 0.4, 0.6)]), far=False)
    for s in (-1, 1):
        m.box((min(s * 2.4, s * (x - 0.5)), max(s * 2.4, s * (x - 0.5)), -1.2, -0.7), -1, 1.4, STONE, W)
        m.box((s * (x - 0.75) - 0.25, s * (x - 0.75) + 0.25, y + 0.5, -0.7), -1, 1.4, STONE, W)
        m.box((s * 2.7 - 0.5, s * 2.7 + 0.5, -1.5, -0.4), -1, 3.0, STONE, (0.95, 0.92, 0.88))
        m.trees_row(min(s * 4, s * (x - 4)), max(s * 4, s * (x - 4)), -3, 4)
        m.trees += [(s * 9, y + 8), (s * 18, y + 6), (s * (x - 2), -18), (s * (x - 2), -34), (s * 3.4, -20), (s * 3.4, -32)]
    m.pipe((-2.2, -1, 2.9), (2.2, -1, 2.9), 0.06, tint=DARK)
    m.box((-x + 0.5, x - 0.5, y + 0.5, y + 1), -1, 1.4, STONE, W)


def crematorium():
    m, x, y = service("crematorium", 5, 4, "l")
    r = (-x + 4, x - 8, y + 4, -10)
    m.block(r, 0, "moderne", lobby=CURTAIN, units=False, roof="flat", back=STONE)
    m.hall((x - 16, x - 4, y + 3, -14), 6.5, STONE, (0.92, 0.9, 0.86), skylights=False, base=False)
    m.box((x - 9, x - 7, y + 6, y + 8), 6, 12, STONE, (0.85, 0.83, 0.8), CONCRETE)
    m.box((r[0] - 1.5, r[1] + 0.6, -10, -6.5), 4.5, 4.9, CEDAR, W, ZINC, bottom=True)
    for k in range(5):
        m.box((r[0] - 1 + 5.4 * k, r[0] - 0.6 + 5.4 * k, -7.1, -6.8), -1, 4.5, CEDAR, (0.8, 0.65, 0.5))
    m.path(-x + 4, x - 9, -10, -5, PAVING)
    m.path(-2, 2, -5, 0)
    m.box((x - 8, x - 2, -9, -3), -1, 0.1, CONCRETE, W)
    m.top((x - 7.7, x - 2.3, -8.7, -3.3), 0.11, PAINT, WATER)
    m.trees += [(-x + 2.5, -3), (-x + 6, -2.6), (-x + 11, -3), (-x + 2, y + 5), (x - 2, y + 5), (x - 4, -1.6), (-x + 2, -12)]
    m.vehicle(-x + 14.5, -2.6, "van", BLACK, "x")
    m.hedge(-x + 0.6, -x + 1.4, y + 1, -1, 1.2)
    m.hedge(x - 1.4, x - 0.6, y + 1, -1, 1.2)


# ----------------------------------------------------------- pompiers

def engine(m, cx, y):
    m.vehicle(cx, y, "truck", RED, "y", WHITE)
    for s in (-0.5, 0.5):
        m.pipe((cx + s, y - 3.6, 3.2), (cx + s, y + 2.4, 3.2), 0.06, tint=(0.8, 0.8, 0.8), n=4)
    for k in range(7):
        m.pipe((cx - 0.5, y - 3.4 + 0.9 * k, 3.2), (cx + 0.5, y - 3.4 + 0.9 * k, 3.2), 0.04, tint=(0.8, 0.8, 0.8), n=3)


def fire_house():
    m, x, y = service("fire_house", 3, 4, "b")
    r = (-x + 1.5, x - 1.5, y + 4, -9.5)
    m.block(r, 1, "brique", lobby=None, z0=0.0, roof="none")
    m.walls((r[0] - 0.02, r[1] + 0.02, r[2], r[3] + 0.02), 0, 5, BRICK)
    m.walls(r, 5, 8, BRICK_W, base=5)
    m.flat(r, 8, 0.8, cap=BRICK)
    m.box((r[0] - 0.1, r[1] + 0.1, r[3], r[3] + 0.15), 4.8, 5.1, CONCRETE, CREAM, far=False, bottom=True)
    for s in (-1, 1):
        m.bay_door(s * 4.6, r[3] + 0.05, 4.4, 4.2)
    m.badge(0, r[3] + 0.1, 5.4, 1.4, FLAME)
    t = (x - 5, x - 1.5, y + 4, y + 8)
    m.walls(t, 8, 14, BRICK)
    m.hip(t, 14, 2.0, SLATE, over=0.5)
    engine(m, -4.6, -4.8)
    m.stripes((2.4, 6.8, -9, -0.5), 1, -0.1, (0.8, 0.66, 0.1))
    m.flag(x - 2.5, -2, RED, 8)


def fire_station():
    m, x, y = service("fire_station", 6, 5, "b")
    g = (-x + 3, x - 14, y + 8, -12)
    m.plinth(g)
    m.walls(g, 0, 6, BRICK, tint=(0.95, 0.85, 0.82))
    m.walls(g, 6, 9, CURTAIN, base=6)
    m.flat(g, 9, 0.7)
    n = 5
    for k in range(n):
        c = g[0] + (g[1] - g[0]) * (k + 0.5) / n
        m.bay_door(c, g[3], 4.6, 4.8)
        m.box((c - 3.1, c - 2.8, g[3], g[3] + 0.35), -0.5, 5.8, CONCRETE, WHITE, far=False)
    m.box((g[0] - 0.3, g[1] + 0.3, g[3], g[3] + 1.2), 5.4, 5.8, PAINT, RED, bottom=True)
    o = (x - 14, x - 3, y + 6, -8)
    m.block(o, 3, "beton")
    m.entrance(x - 8.5, -8, 5, 3.2, 2, RED, FLAME, 1.6)
    t = (x - 18, x - 14, y + 4, y + 8)
    m.plinth(t)
    m.walls(t, 0, 20, BRICK, tint=(0.95, 0.85, 0.82))
    m.flat(t, 20, 0.8, units=False)
    for z in (4, 8, 12, 16):
        m.window((t[0] + t[1]) / 2, t[3] + 0.03, z, 1.6, 1.8)
    m.badge((t[0] + t[1]) / 2, t[3] + 0.1, 18, 1.6, FLAME)
    for k in (0, 2, 3):
        engine(m, g[0] + (g[1] - g[0]) * (k + 0.5) / n, -6.4)
    m.stripes((g[0], g[1], -1.2, -0.8), 14, -0.1, YELLOW)
    m.vehicle(x - 5, -4, "car", RED, "x", WHITE)
    m.flag(x - 2, -2, RED)
    m.ground((-x + 1, x - 15, y + 1, y + 7), ASPHALT)
    m.trees += [(x - 2, y + 3), (x - 6, y + 3), (-x + 1.2, -2)]


def helicopter(m, x, y, z, col):
    m.lathe(x, y, [(0.2, z + 0.6), (1.0, z + 1.0), (1.15, z + 1.6), (0.8, z + 2.3), (0.2, z + 2.6)], PAINT, col, 10, 5)
    m.hcyl(x - 1.4, x + 2.2, y, z + 1.6, 0.95, PAINT, col, 10, far=False)
    m.hcyl(x + 1.8, x + 2.5, y, z + 1.55, 0.75, PAINT, (0.1, 0.13, 0.16), 8, far=False)
    m.pipe((x - 1.2, y, z + 1.9), (x - 5.2, y, z + 2.2), 0.24, tint=col)
    m.box((x - 5.5, x - 4.9, y - 0.06, y + 0.06), z + 1.8, z + 3.3, PAINT, col, far=False)
    m.pipe((x, y, z + 2.5), (x, y, z + 3.0), 0.1, tint=DARK)
    for a in range(4):
        c, s = math.cos(a * math.pi / 2 + 0.5), math.sin(a * math.pi / 2 + 0.5)
        m.poly([(x - s * 0.15, y + c * 0.15, z + 3.0), (x + s * 0.15, y - c * 0.15, z + 3.0), (x + 4.8 * c + s * 0.15, y + 4.8 * s - c * 0.15, z + 2.9), (x + 4.8 * c - s * 0.15, y + 4.8 * s + c * 0.15, z + 2.9)], PAINT, DARK, (0, 0, 1), False)
    for s in (-0.9, 0.9):
        m.pipe((x - 1.6, y + s, z + 0.15), (x + 1.8, y + s, z + 0.15), 0.07, tint=DARK, n=4)
        for q in (-0.9, 0.9):
            m.pipe((x + q, y + s, z + 0.15), (x + q, y + s * 0.5, z + 1.0), 0.06, tint=DARK, n=4)


def fire_helicopter_depot():
    m, x, y = service("fire_helicopter_depot", 6, 6, "b")
    h = (-x + 3, x - 14, y + 3, y + 19)
    m.hall(h, 7, SANDWICH, (0.95, 0.96, 0.97), "vault_y", 3.4, stripe=RED)
    for s in (0.27, 0.73):
        m.bay_door(h[0] + (h[1] - h[0]) * s, h[3], 11, 6, (0.75, 0.2, 0.16))
    o = (x - 14, x - 3, y + 4, y + 18)
    m.block(o, 2, "bureaux")
    m.box((x - 12, x - 6, y + 8, y + 14), 6, 9, CURTAIN, W, FLAT)
    m.flat((x - 12.5, x - 5.5, y + 7.5, y + 14.5), 9.0, 0.3, units=False)
    m.entrance(x - 8.5, y + 18, 5, 3.2, 2, RED, FLAME, 1.5)
    for k, c in enumerate((-11.5, 11.5)):
        m.helipad(c, -15, 8, -0.12)
        if k == 0:
            helicopter(m, c, -15, -0.1, RED)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8), (4, -0.8)], 2.2)
    m.wire([(-4, -0.8), (-x + 0.6, -0.8)], 2.2)
    m.barrier(-4, -1.2, 7.5)
    for c in (-20, -2, 2, 20):
        m.lamp(c, -5, 6)
    engine(m, x - 5, -14)


def firewatch_tower():
    m, x, y = service("firewatch_tower", 2, 2, "l")
    m.lattice(0, -8, 5.0, 2.6, -0.8, 18, 6, (0.5, 0.42, 0.34), 0.16)
    m.box((-2.6, 2.6, -10.6, -5.4), 18, 18.3, CEDAR, (0.75, 0.6, 0.45), bottom=True)
    m.wire([(-2.5, -10.5), (2.5, -10.5), (2.5, -5.5), (-2.5, -5.5), (-2.5, -10.5)], 1, (0.4, 0.3, 0.2))
    c = (-1.8, 1.8, -9.8, -6.2)
    m.box(c, 18.3, 19.3, CEDAR, (0.85, 0.7, 0.55))
    m.walls(c, 19.3, 20.7, CURTAIN, base=19.3)
    m.hip(c, 20.7, 1.4, SHINGLE, over=0.7)
    for k in range(12):
        z0, s = 1.5 * k, 1 if k % 2 else -1
        m.poly([(-1.2 * s, -8.5, z0), (-1.2 * s, -7.5, z0), (1.2 * s, -7.5, z0 + 1.5), (1.2 * s, -8.5, z0 + 1.5)], CEDAR, (0.7, 0.55, 0.42), (-s, 0, 2), False)
        m.poly([(-1.2 * s, -8.5, z0 - 0.06), (-1.2 * s, -7.5, z0 - 0.06), (1.2 * s, -7.5, z0 + 1.44), (1.2 * s, -8.5, z0 + 1.44)], CEDAR, (0.5, 0.4, 0.3), (s, 0, -2), False)
    m.box((3.5, 7, -14, -10.5), -1, 2.8, CEDAR, (0.8, 0.65, 0.5))
    m.gable((3.5, 7, -14, -10.5), 2.8, 1.2, SHINGLE, W, CEDAR, (0.8, 0.65, 0.5), "x")
    m.path(-1, 1, -5, 0, GRAVEL)
    m.trees += [(-6, -13), (-6.2, -3.5), (6, -3)]


def emergency_shelter():
    m, x, y = service("emergency_shelter", 4, 4, "l")
    # Abri semi-enterré : voûte de béton, talus, sas.
    r = (-x + 4, x - 4, y + 5, -10)
    m.plinth(r)
    m.walls(r, 0, 2.5, CONCRETE, tint=(0.8, 0.8, 0.77))
    m.vault(r, 2.5, 4.5, CONCRETE, (0.84, 0.84, 0.8), CONCRETE, (0.78, 0.78, 0.75), "y", 10)
    for k in range(5):
        yy = r[2] + 0.5 + k * (r[3] - r[2] - 1) / 4
        mid, half = 0, (r[1] - r[0]) / 2 + 0.35
        arc = [(mid + half * math.cos(math.pi * j / 10), 2.5 + 4.85 * math.sin(math.pi * j / 10)) for j in range(11)]
        for a, b in zip(arc, arc[1:]):
            m.poly([(a[0], yy - 0.4, a[1]), (a[0], yy + 0.4, a[1]), (b[0], yy + 0.4, b[1]), (b[0], yy - 0.4, b[1])], CONCRETE, (0.7, 0.7, 0.67), (a[0] + b[0], 0, a[1] + b[1] - 5), False)
            for s in (-0.4, 0.4):
                q = [(a[0], yy + s, a[1]), (b[0], yy + s, b[1]), (b[0] * 0.93, yy + s, b[1] - 0.4), (a[0] * 0.93, yy + s, a[1] - 0.4)]
                m.poly(q, CONCRETE, (0.66, 0.66, 0.63), (0, s, 0), False)
        for s in (-1, 1):
            m.box((s * half - 0.35, s * half + 0.35, yy - 0.4, yy + 0.4), -1, 2.6, CONCRETE, (0.7, 0.7, 0.67), far=False)
    for s in (-1, 1):
        e = s * (x - 4)
        m.poly([(e, r[2], 2.0), (e, r[3], 2.0), (e + s * 3, r[3], -0.4), (e + s * 3, r[2], -0.4)], LAWN, GRASS, (s, 0, 1))
        m.poly([(e, r[3], 2.0), (e + s * 3, r[3], -0.4), (e, r[3], -0.4)], LAWN, GRASS, (0, 1, 0))
        m.poly([(e, r[2], 2.0), (e + s * 3, r[2], -0.4), (e, r[2], -0.4)], LAWN, GRASS, (0, -1, 0))
    v = (-3.5, 3.5, -10, -6)
    m.box(v, -1, 4, CONCRETE, (0.86, 0.85, 0.82), FLAT)
    m.bay_door(0, -6, 3.2, 2.8, ORANGE)
    m.badge(0, -5.9, 3.2, 1.3, SHELTER)
    m.path(-4, 4, -6, 0, CONCRETE)
    m.totem(6.5, -1.5, SHELTER, 3.0, ORANGE)
    for q in (-5, 5):
        m.cyl(q, y + 3, 0.5, -1, 2.2, PAINT, STEEL, 10, far=False, cone=0.4)
    m.trees += [(-x + 2, -3), (x - 2, -3), (-x + 2, y + 2.5), (x - 2, y + 2.5)]


# ------------------------------------------------------------- police

def police_station():
    m, x, y = service("police_station", 4, 4, "a")
    r = (-x + 2, x - 2, y + 9, -8)
    m.block(r, 2, "beton", lobby=MSHOP, tint=None)
    m.walls((r[0] - 0.05, r[1] + 0.05, r[2] - 0.05, r[3] + 0.05), 4.7, 5.3, PAINT, tint=NAVY, far=False)
    m.entrance(0, -8, 6, 3.4, 2.4, NAVY, SHIELD, 1.7, 2)
    for s in (-1, 1):
        m.box((s * 8 - 0.5, s * 8 + 0.5, -8, -7.4), -1, 10.4, PAINT, NAVY)
    m.cyl(x - 5, r[2] + 3, 0.1, 10.5, 18, PAINT, RED, 5, far=False)
    for z in (13, 15.5):
        m.box((x - 5.8, x - 4.2, r[2] + 2.95, r[2] + 3.05), z, z + 0.1, PAINT, WHITE, far=False)
    xs = m.stalls(-x + 1.5, x - 1.5, -5.6)
    for k in (0, 1, 3, 8):
        m.vehicle(xs[k], -3.1, "car", WHITE, band=BLUE)
    xs = m.stalls(-x + 2, x - 2, y + 1.5, 4.8)
    for k in (1, 2, 6):
        m.vehicle(xs[k], y + 3.9, "van" if k == 6 else "car", WHITE if k != 2 else NAVY, band=BLUE)
    m.flag(-x + 4, -6.8, BLUE, 8)


def police_headquarters():
    m, x, y = service("police_headquarters", 7, 6, "p")
    b = (-x + 3, x - 3, y + 12, -10)
    m.block(b, 1, "beton", lobby=CURTAIN, units=False)
    t = (-x + 6, 6, y + 14, -14)
    m.walls(t, 7.5, 7.5 + 24, FINS, tint=(0.7, 0.78, 0.9), base=7.5)
    m.flat(t, 31.5, 0.8)
    s = (8, x - 6, y + 14, -13)
    m.walls(s, 7.5, 7.5 + 9, CGRID, base=7.5)
    m.flat(s, 16.5, 0.7)
    m.helipad(17, -24, 6, 16.6)
    m.walls((t[0] - 0.05, t[1] + 0.05, t[2] - 0.05, t[3] + 0.05), 29.6, 31.4, PAINT, tint=NAVY)
    m.badge(-9, t[3] + 0.4, 27, 3.0, SHIELD)
    m.entrance(0, -10, 12, 3.6, 4, NAVY, SHIELD, 2.0, 3)
    for k, c in enumerate((BLUE, WHITE, RED)):
        m.flag(-x + 6 + 2.6 * k, -4, c, 10)
    for k in range(9):
        m.box((-11 + 2.4 * k - 0.2, -11 + 2.4 * k + 0.2, -1.4, -1.0), -0.8, 0.7, CONCRETE, (0.7, 0.7, 0.68), far=False)
    for q in (-1, 1):
        m.bed((q * 18 - 4, q * 18 + 4, -7, -4))
    m.ground((-x + 1, x - 1, y + 1, y + 11), ASPHALT)
    xs = m.stalls(-x + 2, x - 2, y + 1.5)
    for k in (1, 2, 3, 6, 9, 12, 15):
        m.vehicle(xs[k], y + 4, "van" if k % 6 == 0 else "car", WHITE if k % 3 else NAVY, band=BLUE)
    m.trees_row(10, x - 2, -2.2, 3)
    for k in range(3):
        m.cyl(-x + 9 + 3 * k, -24, 0.08, 31.6, 37 - k, PAINT, RED, 5, far=False)


def prison():
    m, x, y = service("prison", 12, 9, "b")
    wall = (0.82, 0.81, 0.78)
    q = (-x + 5, x - 5, y + 5, -12)
    for a, b in (((q[0], q[3]), (q[1], q[3])), ((q[0], q[2]), (q[1], q[2])), ((q[0], q[2]), (q[0], q[3])), ((q[1], q[2]), (q[1], q[3]))):
        r = (min(a[0], b[0]) - 0.3, max(a[0], b[0]) + 0.3, min(a[1], b[1]) - 0.3, max(a[1], b[1]) + 0.3)
        m.box(r, -1, 5.5, CONCRETE, wall)
        m.pipe((a[0], a[1], 5.9), (b[0], b[1], 5.9), 0.3, tint=(0.55, 0.56, 0.58), n=5)
    for cx in (q[0], q[1]):
        for cy in (q[2], q[3]):
            m.lathe(cx, cy, [(1.6, -1), (1.4, 8)], CONCRETE, wall, 12, 6, False)
            m.lathe(cx, cy, [(2.4, 8), (2.4, 9)], CONCRETE, W, 8, 6, False)
            m.lathe(cx, cy, [(2.3, 9), (2.3, 10.6)], PAINT, (0.12, 0.16, 0.18), 8, 6, False)
            m.lathe(cx, cy, [(2.9, 10.6), (0.0, 12)], ZINC, W, 8, 6)
            m.poly([(cx + 2.9 * math.cos(k * math.pi / 4), cy + 2.9 * math.sin(k * math.pi / 4), 10.6) for k in range(8)], PAINT, (0.6, 0.6, 0.6), (0, 0, -1), False)
            m.poly([(cx + 2.4 * math.cos(k * math.pi / 4), cy + 2.4 * math.sin(k * math.pi / 4), 8) for k in range(8)], PAINT, (0.6, 0.6, 0.6), (0, 0, -1), False)
    # Quartiers cellulaires en croix autour d'un pavillon central.
    c = (0, (q[2] + q[3]) / 2 - 4)
    wings = ((c[0] - 34, c[0] - 6, c[1] - 6, c[1] + 6), (c[0] + 6, c[0] + 34, c[1] - 6, c[1] + 6), (c[0] - 6, c[0] + 6, c[1] + 6, q[3] - 8), (c[0] - 6, c[0] + 6, q[2] + 4, c[1] - 6))
    for k, w in enumerate(wings):
        m.block(w, 3, "prefab", roof="gable" if k < 2 else "gable_y", rise=2.2, roof_layer=ZINC, tint=(0.95, 0.94, 0.9))
        # Barreaux devant les fenêtres.
        if k < 2:
            for z in (3.0, 6.0):
                for s in (w[2] - 0.12, w[3] + 0.12):
                    m.pipe((w[0], s, z - 1.0), (w[1], s, z - 1.0), 0.06, tint=DARK, n=3)
    m.lathe(*c, [(8.5, -1), (8.5, 12)], CONCRETE, (0.9, 0.88, 0.84), 16, 8, False)
    m.lathe(*c, [(8.6, 8.5), (8.6, 11)], CURTAIN, W, 16, 8, False)
    m.lathe(*c, [(9.2, 12), (3, 14.6), (3, 16.2), (0, 17.4)], ZINC, W, 16, 8)
    # Cours de promenade.
    for s in (-1, 1):
        p = (min(s * 9, s * 36), max(s * 9, s * 36), q[2] + 4, c[1] - 9)
        m.court(p, (0.3, 0.36, 0.32))
        hoop(m, s * 11, (p[2] + p[3]) / 2, s)
        m.wire([(p[0], p[2]), (p[1], p[2]), (p[1], p[3]), (p[0], p[3]), (p[0], p[2])], 3.5)
    g = (-9, 9, -12.5, -5)
    m.block(g, 2, "beton")
    m.bay_door(-4.5, -5, 4.5, 4.2, NAVY)
    m.entrance(4, -5, 4, 3.2, 2, NAVY, SHIELD, 1.5)
    adm = (16, 34, -26, -15)
    m.block(adm, 2, "bureaux")
    xs = m.stalls(12, x - 4, -7.5)
    for k in (0, 1, 4, 7, 9):
        m.vehicle(xs[k], -5, "car", [BLUE, WHITE, STEEL, RED][k % 4])
    m.vehicle(-20, -6, "bus", WHITE, "x", NAVY)
    for s in (-1, 1):
        for k in range(3):
            m.lamp(s * (20 + 9 * k) if s < 0 else 14 + 11 * k, -10.2, 9)
    m.wire([(-x + 1, -1), (-x + 1, y + 1), (x - 1, y + 1), (x - 1, -1)], 3.2)


# ----------------------------------------------------- administration

def city_hall():
    m, x, y = service("city_hall", 7, 6, "p")
    m.podium((-x + 4, x - 4, y + 4, -14), 1.3)
    m.steps(-9, 9, -14, 1.3, 8)
    b = (-x + 6, x - 6, y + 6, -17)
    m.block(b, 4, "pierre_taille", 1.3, roof="none")
    m.mansard((b[0] - 0.2, b[1] + 0.2, b[2], b[3] + 0.2), 13.3, 4, SLATE, W, 1.6, 8)
    c = (-9, 9, y + 8, -15)
    m.block(c, 4, "pierre_taille", 1.3, units=False, roof="flat", parapet=0.8)
    m.portico(-8, 8, -15, 1.8, 1.3, 8.4, 6)
    for s in (-1, 1):
        p = (s * (x - 9) - 3.5, s * (x - 9) + 3.5, -20, -15.6)
        m.block(p, 4, "pierre_taille", 1.3, roof="none")
        m.hip(p, 13.3, 5, SLATE, over=0.3)
    # Beffroi.
    t = (-4, 4, -26, -18)
    m.walls(t, 13.3, 26, ASHLAR, base=13.3)
    m.box((-4.5, 4.5, -26.5, -17.5), 26, 26.8, CONCRETE, CREAM, bottom=True)
    clock(m, 0, -17.95, 23, 1.6)
    l = (-3, 3, -25, -19)
    for sx in (-1, 1):
        for sy in (l[2], l[3]):
            m.box((sx * 2.6 - 0.5, sx * 2.6 + 0.5, sy - 0.1, sy + 0.9 if sy < -22 else sy + 0.1), 26.8, 31, ASHLAR, W)
    m.box((-3.4, 3.4, -25.4, -18.6), 31, 31.6, CONCRETE, CREAM, bottom=True)
    m.hip((-3.1, 3.1, -25.1, -18.9), 31.6, 6.5, ZINC, (0.6, 0.85, 0.75), over=0.2)
    m.pipe((0, -22, 38), (0, -22, 42), 0.07, tint=YELLOW)
    m.badge(0, -13.1 + 0.2, 10.8, 1.2, TEMPLE)
    fountain(m, -13, -6, 2.6)
    fountain(m, 13, -6, 2.6)
    for s in (-1, 1):
        for k, c2 in enumerate((BLUE, YELLOW)):
            m.flag(s * (10.5 + 0) + k * 0.01 + s * 2.2 * k, -12, c2, 10)
        m.bed((s * 23 - 3, s * 23 + 3, -9, -3))
        m.trees += [(s * (x - 2), -3), (s * (x - 2), -11), (s * 19, -2.5)]
        for k in range(3):
            m.lamp(s * 7, -2 - 3.2 * k)


def welfare_office():
    m, x, y = service("welfare_office", 4, 3, "p")
    r = (-x + 2, x - 2, y + 3, -5)
    m.block(r, 3, "immeuble", lobby=CURTAIN, tint=(0.98, 0.92, 0.82))
    v = (-x + 5, -x + 12, -12, -4.2)
    m.walls(v, 0, 15, FINS, tint=(0.95, 0.75, 0.5))
    m.flat(v, 15, 0.5, units=False)
    m.entrance(4, -5, 8, 3.4, 2.2, ORANGE, SHELTER, 1.5, 2)
    m.bed((-x + 1.5, -x + 4.5, -3.4, -1.2))
    for k in range(3):
        m.bench(2 + 3 * k, -1.2)
    m.trees += [(x - 2, -2), (-x + 7, -1.8)]


def central_bank():
    m, x, y = service("central_bank", 5, 5, "p")
    b = (-x + 4, x - 4, y + 4, -11)
    m.podium((-x + 2.5, x - 2.5, y + 2.5, -7.5), 1.6)
    m.steps(-11, 11, -7.5, 1.6, 8)
    m.plinth(b)
    m.walls(b, 1.6, 14, ASHLAR, base=1.6)
    m.portico(b[0], b[1], -11, 3.0, 1.6, 10.0, 8, pediment=0)
    m.gable((b[0] - 0.2, b[1] + 0.2, -14, -7.8), 12.7, 3.6, ZINC, W, CONCRETE, (0.95, 0.92, 0.85), "y", 0.4)
    m.box((b[0] - 0.4, b[1] + 0.4, b[2] - 0.4, b[3]), 14, 15, CONCRETE, (0.95, 0.92, 0.85), bottom=True)
    u = (-10, 10, y + 8, -18)
    m.walls(u, 15, 21, ASHLAR, base=15)
    m.flat(u, 21, 0.8, units=False)
    m.hip((-8, 8, y + 10, -20), 21.4, 2.6, CURTAIN, (0.8, 0.9, 0.95), over=0)
    m.badge(0, -7.3, 13.2, 1.6, TEMPLE)
    m.door(0, -10.9, 1.6, (0.5, 0.4, 0.25))
    for s in (-1, 1):
        m.box((s * 13.4 - 1.2, s * 13.4 + 1.2, -7.4, -4.6), -1, 1.4, CONCRETE, (0.9, 0.87, 0.8))
        m.lathe(s * 13.4, -6, [(0.9, 1.4), (0.5, 1.8), (1.1, 2.8), (0.9, 3.0)], CONCRETE, CREAM, 12, 5)
        m.bed((s * 16 - 2.4, s * 16 + 2.4, -4, -1.6))
        m.flag(s * 11.5, -2.5, GREEN, 10)
        m.trees += [(s * (x - 1.6), -6)]


# ---------------------------------------------------- poste, télécoms

def post_office():
    m, x, y = service("post_office", 4, 3, "p")
    r = (-x + 2, x - 6, y + 6, -4)
    m.block(r, 1, "brique_claire", lobby=WSHOP, roof="hip", rise=3.2, roof_layer=TILES)
    w = (x - 6, x - 1.5, y + 6, -6)
    m.hall(w, 4, BRICK, (0.95, 0.9, 0.86), skylights=False)
    m.bay_door(x - 3.7, -6, 3.2, 3, YELLOW)
    m.entrance(-x + 12, -4, 5, 3.2, 1.6, (0.75, 0.5, 0.05), MAIL, 1.5)
    for k in range(2):
        m.box((-x + 3 + 1.1 * k, -x + 3.7 + 1.1 * k, -2.6, -2.0), -0.4, 1.0, PAINT, YELLOW, far=False)
    m.vehicle(x - 3.7, -3.0, "van", YELLOW, band=NAVY)
    m.vehicle(-x + 5, y + 3, "van", YELLOW, "x", NAVY)
    m.vehicle(-x + 13, y + 3, "van", YELLOW, "x", NAVY)
    m.ground((-x + 1, x - 1, y + 0.5, y + 5.6), ASPHALT)
    m.trees += [(-x + 1.4, -1.8)]


def post_sorting():
    m, x, y = service("post_sorting", 8, 6, "a")
    h = (-x + 4, x - 14, y + 5, -18)
    m.hall(h, 9, SANDWICH, (0.96, 0.94, 0.86), "flat", stripe=(0.85, 0.6, 0.05))
    n = 6
    for k in range(n):
        c = h[0] + 4.2 + (h[1] - h[0] - 8.4) * k / (n - 1)
        m.bay_door(c, h[3], 3.4, 3.6, (0.8, 0.8, 0.8))
        m.box((c - 2.1, c + 2.1, h[3], h[3] + 1.6), 4.1, 4.3, PAINT, YELLOW, far=False, bottom=True)
        if k in (0, 2, 3, 5):
            m.vehicle(c, h[3] + 5.0, "truck", YELLOW if k % 2 else WHITE, "y", NAVY)
    o = (x - 14, x - 4, y + 8, -10)
    m.block(o, 3, "bureaux")
    m.entrance(x - 9, -10, 5, 3.2, 2, (0.75, 0.5, 0.05), MAIL, 1.8)
    m.badge((h[0] + h[1]) / 2, h[3] + 0.1, 6, 2.4, MAIL)
    xs = m.stalls(x - 24, x - 3, -6)
    for k in (0, 1, 2, 5, 6):
        m.vehicle(xs[k], -3.4, "van" if k < 3 else "car", YELLOW if k < 3 else BLUE, band=NAVY if k < 3 else None)
    for k in range(3):
        m.solar(h[0] + 4 + 12 * k, h[0] + 13 + 12 * k, y + 8, y + 14, 9.2, 11)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -10)], 2.2)
    m.barrier(-x + 3, -1.4, 8)
    m.booth(-x + 14, -2.6, YELLOW)
    m.trees_row(-x + 3, x - 3, y + 2.4, 8)


def telecom_tower():
    m, x, y = service("telecom_tower", 4, 4, "p")
    c = (0, -18)
    b = (-x + 4, x - 4, y + 4, -9)
    m.block(b, 1, "rideau", lobby=CURTAIN, units=False)
    m.lathe(*c, [(4.2, -1), (3.0, 14), (2.3, 40), (2.2, 58)], PLASTER, (0.9, 0.89, 0.87), 24, 8, False)
    m.lathe(*c, [(2.2, 50), (6.0, 53), (6.6, 54)], PLASTER, (0.92, 0.91, 0.9), 24, 10, False)
    m.lathe(*c, [(6.6, 54), (6.9, 57.5)], CURTAIN, W, 24, 10, False)
    m.lathe(*c, [(7.2, 57.5), (7.2, 58.2), (5.0, 59.6), (5.0, 62), (4.4, 62.6)], PAINT, WHITE, 24, 10)
    m.lathe(*c, [(3.3, 44), (3.9, 44.6), (3.9, 46), (2.3, 47)], PAINT, RED, 20, 8, False)
    m.lathe(*c, [(1.0, 62.6), (0.7, 72), (0.3, 80), (0.0, 86)], PAINT, WHITE, 10, 5, False)
    for k in range(3):
        m.lathe(*c, [(0.86 - 0.12 * k, 65 + 6 * k), (0.8 - 0.12 * k, 67 + 6 * k)], PAINT, RED, 10, 5, False)
    for a in range(6):
        t = a * math.pi / 3
        px, py = c[0] + 3.0 * math.cos(t), c[1] + 3.0 * math.sin(t)
        for z in (38, 41):
            m.lathe(px, py, [(0.2, z), (0.8, z + 0.5), (0.8, z + 0.9), (0.2, z + 1.2)], PAINT, WHITE, 8, 0)
    m.entrance(0, -9, 7, 3.4, 2.4, (0.1, 0.4, 0.4), WAVES, 1.6, 2)
    for k in range(3):
        m.lathe(-x + 7 + 4 * k, y + 8, [(0.15, 7.6), (0.15, 8.6), (1.4, 9.6)], PAINT, WHITE, 14, 6, False)
        m.poly([(-x + 7 + 4 * k + 1.4 * math.cos(a), y + 8 + 1.4 * math.sin(a), 9.5) for a in [k2 * math.pi / 7 for k2 in range(14)]], PAINT, (0.8, 0.8, 0.8), (0, 0, 1), False)
    m.bed((-x + 2, -x + 8, -5, -2))
    m.bed((x - 8, x - 2, -5, -2))
    m.trees += [(-x + 1.8, -8), (x - 1.8, -8), (-x + 2, y + 2), (x - 2, y + 2)]


def radio_mast():
    m, x, y = service("radio_mast", 2, 2, "g")
    for k in range(6):
        m.lattice(0, -9, 1.6, 1.6 if k < 5 else 0.9, -0.6 + 7.1 * k, 6.5 + 7.1 * k, 4, RED if k % 2 else WHITE, 0.08)
    m.pipe((0, -9, 42), (0, -9, 46), 0.08, tint=RED, far=True)
    for a in range(3):
        t = math.pi / 2 + a * 2 * math.pi / 3
        ex, ey = 6.6 * math.cos(t), -9 + 6.4 * math.sin(t)
        ey = max(ey, -15.4)
        m.box((ex - 0.6, ex + 0.6, ey - 0.6, ey + 0.6), -1, 0.4, CONCRETE, W, far=False)
        for z in (20, 34):
            m.pipe((ex, ey, 0.4), (0, -9, z), 0.035, tint=(0.3, 0.3, 0.32), n=3, far=True)
    for z, a in ((24, 0.6), (30, 2.2), (30, 4.4), (37, 5.2)):
        px, py = 1.2 * math.cos(a), -9 + 1.2 * math.sin(a)
        m.pipe((px, py, z), (px + 0.6 * math.cos(a), py + 0.6 * math.sin(a), z), 0.75, PAINT, WHITE, 10)
        m.poly([Vector((px + 0.6 * math.cos(a), py + 0.6 * math.sin(a), z)) + Vector((-math.sin(a), math.cos(a), 0)) * 0.75 * math.cos(b) + Vector((0, 0, 1)) * 0.75 * math.sin(b) for b in [k * math.pi / 5 for k in range(10)]], PAINT, (0.85, 0.85, 0.85), (math.cos(a), math.sin(a), 0), False)
    b = (3, 7, -6, -2.5)
    m.box(b, -1, 2.8, SANDWICH, W, TIN)
    m.door(5, -2.5, 0, (0.6, 0.65, 0.7))
    m.badge(3.6, -2.45, 1.4, 0.7, WAVES)
    m.wire([(-7.4, -1), (-7.4, -15.4), (7.4, -15.4), (7.4, -1), (2, -1)], 2)


# ------------------------------------------------------------ énergie

def coal_plant(kind, w, d, units, cooling):
    m, x, y = service(kind, w, d, "b")
    # Chaufferies hautes, salle des machines, cheminées, parc à charbon.
    bw = 16
    hall = (-x + 5, -x + 5 + bw * units + 4, -30, -14)
    m.hall(hall, 13, INDUS, (0.9, 0.92, 0.95), "gable", 2.4)
    for k in range(units):
        bx = -x + 7 + bw * k
        r = (bx, bx + 12, -46, -30)
        m.plinth(r)
        m.walls(r, 0, 26, SANDWICH, tint=(0.78, 0.82, 0.86))
        m.walls((r[0] - 0.05, r[1] + 0.05, r[2] - 0.05, r[3] + 0.05), 9, 10.2, PAINT, tint=(0.3, 0.42, 0.55))
        m.walls((r[0] - 0.05, r[1] + 0.05, r[2] - 0.05, r[3] + 0.05), 19, 20.2, PAINT, tint=(0.3, 0.42, 0.55))
        m.flat(r, 26, 0.6)
        m.box((r[0] + 3, r[1] - 3, r[2] + 4, r[3] - 4), 26, 31, SANDWICH, (0.7, 0.74, 0.78), TIN)
        for z in (6, 12.5, 16, 23):
            if z > 14:
                m.box((r[0] - 1.2, r[1] + 1.2, r[3], r[3] + 1.2), z, z + 0.12, PAINT, STEEL, far=False, bottom=True)
            m.box((r[0] - 1.2, r[0], r[2], r[3]), z, z + 0.12, PAINT, STEEL, far=False, bottom=True)
            m.pipe((r[0] - 1.2, r[2], z + 1.1), (r[0] - 1.2, r[3], z + 1.1), 0.05, tint=YELLOW, n=3)
        # Filtre et conduit vers la cheminée.
        f = (bx + 1, bx + 11, y + 10, -48)
        m.box(f, 4, 12, SANDWICH, (0.72, 0.75, 0.78), TIN, bottom=True)
        for sx in (f[0] + 0.5, f[1] - 0.5):
            for sy in (f[2] + 0.5, f[3] - 0.5):
                m.box((sx - 0.25, sx + 0.25, sy - 0.25, sy + 0.25), -1, 4, PAINT, STEEL)
        for q in range(3):
            hx = f[0] + 1.8 + 3.2 * q
            m.lathe(hx, (f[2] + f[3]) / 2, [(0.3, 1.6), (1.4, 4)], PAINT, STEEL, 8, 4, False)
        m.box((bx + 4, bx + 8, -48.5, -45.5), 8, 11, PAINT, STEEL, far=True, bottom=True)
        m.stack(bx + 6, y + 5.5, 1.9, 56 if units > 1 else 44)
    # Parc à charbon et convoyeur.
    px = hall[1] + (x - hall[1]) * 0.5
    rad = min(9.0, (x - hall[1]) * 0.36)
    for dx, dy, rr in ((0, -42, 1.0), (rad * 0.4, -52, 0.8), (-rad * 0.3, -33, 0.75)):
        if -42 + (dy + 42) - rad * rr > y + 2:
            m.lathe(px + dx, dy, [(rad * rr, -0.6), (rad * rr * 0.5, rad * rr * 0.42), (0, rad * rr * 0.62)], GRAVEL, (0.1, 0.1, 0.11), 14, 7)
    tw = (hall[1] + 1, hall[1] + 5, -28, -24)
    m.box(tw, -1, 18, SANDWICH, (0.7, 0.74, 0.78), TIN)
    a, b = Vector((px, -36, 3)), Vector((tw[1] - 1, -27, 17))
    m.pipe(a, b, 1.1, SANDWICH, (0.75, 0.78, 0.8), 6, True)
    m.pipe((tw[0], -27, 17.0), (hall[1] - bw + 8, -36, 27.5), 1.1, SANDWICH, (0.75, 0.78, 0.8), 6, True)
    for k in range(2):
        p = a.lerp(b, 0.3 + 0.35 * k)
        m.lattice(p.x, p.y, 1.6, 1.0, -0.8, p.z - 1, 3, STEEL, 0.08)
    if cooling:
        for k in range(cooling):
            m.cooling(x - 17, y + 18 + 30 * k, 13.5, 40)
    o = (x - 20, x - 5, -14, -5)
    m.block(o, 2, "bureaux")
    m.entrance(x - 12.5, -5, 5, 3.2, 1.6, DARK, BOLT, 1.5)
    for k in range(units + 1):
        m.transformer(hall[0] + 6 + 11 * k, -9.5)
    m.gantry(hall[0] + 2, hall[0] + 2 + 11 * units + 5, -5.5, 9, 3 * units)
    m.wire([(-x + 0.6, -1), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -1), (hall[1] + 12, -1)], 2.4)
    m.wire([(hall[1] + 3, -1), (-x + 0.6, -1)], 2.4)
    m.barrier(hall[1] + 3, -1.5, 8)
    m.vehicle(hall[1] + 6.5, -8, "truck", ORANGE, "y")


def gas_plant():
    m, x, y = service("gas_plant", 9, 7, "b")
    for k in range(2):
        bx = -x + 5 + 24 * k
        h = (bx, bx + 18, -24, -12)
        m.hall(h, 11, SANDWICH, (0.85, 0.9, 0.95), "flat", stripe=(0.1, 0.35, 0.55))
        # Filtre d'admission surélevé.
        m.box((bx + 2, bx + 8, -12, -8), 6, 12, ZINC, (0.85, 0.88, 0.9), TIN, bottom=True)
        for sx in (bx + 2.4, bx + 7.6):
            m.box((sx - 0.2, sx + 0.2, -8.6, -8.2), -1, 6, PAINT, STEEL)
        # Chaudière de récupération : gradins et cheminée.
        for j, (z, yy) in enumerate(((8, -30), (13, -36), (19, -42))):
            m.box((bx + 5, bx + 13, yy - 6, yy), -1 if j else -1, z, SANDWICH, (0.78, 0.81, 0.84), TIN)
            m.walls((bx + 4.95, bx + 13.05, yy - 6.05, yy + 0.05), z - 1.2, z - 0.8, PAINT, tint=STEEL, far=False)
            m.pipe((bx + 5, yy - 3, z + 0.6), (bx + 13, yy - 3, z + 0.6), 0.5, tint=STEEL, n=8)
        m.stack(bx + 9, y + 5, 1.7, 36, 2, (0.75, 0.78, 0.8))
        m.box((bx + 7.4, bx + 10.6, y + 5, -47), 8, 14, SANDWICH, (0.7, 0.74, 0.78), TIN, bottom=True)
        for q in range(3):
            m.pipe((bx + 13, -28 - 5 * q, 4), (bx + 18, -28 - 5 * q, 4), 0.35, tint=YELLOW)
        m.transformer(bx + 13.5, -8.4)
    for k in range(3):
        m.lathe(x - 8, y + 9 + 12 * k, [(0.4, 0.2), (3.2, 1.2), (4.6, 3.6), (4.8, 5), (4.6, 6.4), (3.2, 8.8), (0.0, 10)], PAINT, WHITE, 20, 8)
        for a in range(6):
            t = a * math.pi / 3
            m.pipe((x - 8 + 4.6 * math.cos(t), y + 9 + 12 * k + 4.6 * math.sin(t), -0.8), (x - 8 + 4.6 * math.cos(t), y + 9 + 12 * k + 4.6 * math.sin(t), 5), 0.18, tint=STEEL)
    for s in range(4):
        m.pipe((-x + 24, -50 + 1.2 * s, 5), (x - 13, -50 + 1.2 * s, 5), 0.25, tint=[YELLOW, STEEL, WHITE, STEEL][s])
    for q in range(5):
        m.box((-x + 26 + 7 * q, -x + 26.3 + 7 * q, -50.4, -46), -1, 4.6, PAINT, STEEL, far=False)
    o = (x - 18, x - 4, -13, -5)
    m.block(o, 2, "bureaux")
    m.entrance(x - 11, -5, 5, 3.2, 1.6, DARK, BOLT, 1.5)
    m.gantry(-x + 4, x - 22, -4, 9, 5)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8)], 2.4)


def nuclear_plant():
    m, x, y = service("nuclear_plant", 14, 12, "b")
    for k, cx in enumerate((-30, 30)):
        m.cooling(cx, y + 20, 18, 58)
    for cx in (-18, 18):
        # Enceinte de confinement.
        m.lathe(cx, -40, [(8.5, -1), (8.5, 22)], PLASTER, (0.93, 0.92, 0.89), 32, 10, False)
        m.lathe(cx, -40, [(8.9, 20.8), (8.9, 22)], PLASTER, (0.85, 0.84, 0.81), 32, 10, False)
        m.dome(cx, -40, 8.9, 22, PLASTER, (0.95, 0.94, 0.91), 32, 0.7)
        for a in range(8):
            t = a * math.pi / 4
            m.box((cx + 8.6 * math.cos(t) - 0.5, cx + 8.6 * math.cos(t) + 0.5, -40 + 8.6 * math.sin(t) - 0.5, -40 + 8.6 * math.sin(t) + 0.5), -1, 20.8, CONCRETE, (0.88, 0.87, 0.84), far=False)
        for r, h in (((cx - 15, cx - 8, -48, -34), 14), ((cx + 8, cx + 15, -46, -36), 11)):
            m.plinth(r)
            m.walls(r, 0, h, CONCRETE, tint=(0.86, 0.85, 0.82))
            m.flat(r, h, 0.6)
        m.stack(cx - 13, -50, 0.8, 34, 2)
        for q in (-1, 1):
            m.pipe((cx + 2 * q, -32, 9), (cx + 2 * q, -27, 9), 0.7, tint=WHITE, n=8, far=True)
    t = (-38, 38, -29, -13)
    m.hall(t, 15, SANDWICH, (0.86, 0.9, 0.94), "gable", 2.6, stripe=(0.15, 0.4, 0.55))
    for k in range(6):
        m.bay_door(-32 + 12.8 * k, -13, 4, 5, (0.55, 0.62, 0.68))
    for k in range(5):
        m.transformer(-30 + 15 * k, -8.6, 1.2)
    m.gantry(-36, -2, -4.5, 11, 7)
    m.gantry(2, 36, -4.5, 11, 7)
    o = (-x + 4, -x + 14, -34, -14)
    m.block(o, 4, "beton")
    a = (x - 14, x - 4, -30, -12)
    m.block(a, 2, "bureaux")
    m.entrance(x - 9, -12, 5, 3.2, 2, DARK, BOLT, 1.6)
    for k in range(3):
        m.tank(-x + 8, -44 - 10 * k, 3.6, 9)
        m.tank(x - 8, -44 - 10 * k, 3.6, 9)
    m.basin(0, y + 14, 8, 1.2, False)
    m.box((-6, 6, y + 24, y + 30), -1, 6, SANDWICH, (0.8, 0.84, 0.88), TIN)
    for cx in (-1, 1):
        m.pipe((cx * 4, y + 24, 1.2), (cx * 14, y + 21, 1.2), 0.8, tint=(0.35, 0.5, 0.6), n=8, far=True)
    q = [(-x + 1, -1.2), (-x + 1, y + 1), (x - 1, y + 1), (x - 1, -1.2)]
    m.wire(q, 2.8, step=4)
    m.wire([(p[0] * 0.965, p[1] if p[1] > -2 else p[1] + 2.2) for p in q], 2.8, step=4)
    m.booth(x - 18, -3)
    m.barrier(x - 16, -2, 8)
    for c in (-44, -20, 20, 44):
        m.lamp(c, -11.5, 9)


def geothermal_plant():
    m, x, y = service("geothermal_plant", 7, 6, "g")
    h = (-x + 5, 4, -30, -14)
    m.hall(h, 9, SANDWICH, (0.8, 0.9, 0.86), "vault", 3.0, stripe=GREEN)
    m.bay_door(-12, -14, 4.5, 5, GREEN)
    ct = (8, x - 5, -32, -18)
    m.box(ct, -1, 6, CONCRETE, (0.8, 0.8, 0.77), TIN)
    m.walls((ct[0] - 0.05, ct[1] + 0.05, ct[2] - 0.05, ct[3] + 0.05), 0.5, 3, PAINT, tint=(0.2, 0.22, 0.24), far=False)
    for k in range(3):
        m.lathe(ct[0] + 2.6 + 4.9 * k, -25, [(2.2, 6), (1.8, 7.6), (2.1, 9)], PAINT, (0.85, 0.86, 0.86), 16, 8)
        m.cyl(ct[0] + 2.6 + 4.9 * k, -25, 1.7, 9.0, 9.05, PAINT, DARK, 14, far=False)
    for k, (wx, wy) in enumerate(((-x + 8, y + 8), (-6, y + 6), (12, y + 7))):
        m.box((wx - 2, wx + 2, wy - 2, wy + 2), -1, 0.2, CONCRETE, W, far=False)
        m.lathe(wx, wy, [(0.5, 0.2), (0.5, 1.4), (0.8, 1.5), (0.8, 1.8), (0.35, 1.9), (0.35, 3.2)], PAINT, RED, 10, 5)
        # Conduites à lyres de dilatation.
        p = [(wx, wy, 1.0), (wx, wy + 4, 1.0), (wx, wy + 4, 4.0), (wx, wy + 6.5, 4.0), (wx, wy + 6.5, 1.0), (wx, -36, 1.0)]
        for a, b in zip(p, p[1:]):
            m.pipe(a, b, 0.4, tint=(0.82, 0.84, 0.85), n=8, far=True)
    m.pipe((-x + 6, -36, 1.0), (16, -36, 1.0), 0.6, tint=(0.82, 0.84, 0.85), n=8, far=True)
    m.pipe((-10, -36, 1.0), (-10, -30, 5), 0.6, tint=(0.82, 0.84, 0.85), n=8, far=True)
    m.pipe((12, -36, 1.0), (12, -32, 3), 0.6, tint=(0.82, 0.84, 0.85), n=8)
    o = (8, x - 6, -13, -5)
    m.block(o, 1, "moderne", roof="shed", rise=1.8)
    m.entrance(14, -5, 4, 3.0, 1.6, GREEN, BOLT, 1.4)
    m.transformer(-x + 10, -8)
    m.transformer(-x + 17, -8)
    m.gantry(-x + 5, -x + 22, -3.6, 8)
    m.trees_row(-4, 6, -3, 2)
    m.trees += [(x - 2, -2.5), (x - 2, -15), (-x + 2, -2)]
    m.wire([(-x + 0.6, -1), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -1)], 2)


def solar_station():
    m, x, y = service("solar_station", 8, 8, "l")
    for row in range(7):
        yy = -15 - 6.6 * row
        for s in (-1, 1):
            x0, x1 = (3, x - 3) if s > 0 else (-x + 3, -3)
            m.solar(x0, x1, yy - 1.8, yy + 1.8, 0.7, 3.1)
            m.poly([(x0, yy - 1.8, 3.06), (x1, yy - 1.8, 3.06), (x1, yy + 1.8, 0.66), (x0, yy + 1.8, 0.66)], PAINT, (0.5, 0.52, 0.54), (0, -0.4, -1), False)
            m.poly([(x0, yy - 1.8, 3.1), (x1, yy - 1.8, 3.1), (x1, yy + 1.8, 0.7), (x0, yy + 1.8, 0.7)], SOLAR, W, (0, 0.4, 1), "only")
            n = 6
            for k in range(n):
                px = x0 + 1 + (x1 - x0 - 2) * k / (n - 1)
                m.box((px - 0.08, px + 0.08, yy - 1.1, yy - 0.9), -0.9, 2.5, PAINT, STEEL, far=False)
                m.box((px - 0.08, px + 0.08, yy + 0.9, yy + 1.1), -0.9, 1.2, PAINT, STEEL, far=False)
    m.path(-1.8, 1.8, y + 3, 0, GRAVEL)
    for k in range(2):
        m.box((-x + 4 + 7 * k, -x + 9 + 7 * k, -8.5, -5.5), -0.8, 2.8, SANDWICH, W, TIN)
    m.badge(-x + 6.5, -5.4, 1.1, 1.2, BOLT)
    m.transformer(x - 8, -7)
    m.transformer(x - 14, -7)
    m.gantry(x - 18, x - 4, -3, 7)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8), (3, -0.8)], 2, step=4)
    m.wire([(-3, -0.8), (-x + 0.6, -0.8)], 2, step=4)


def wind_turbine():
    m, x, y = service("wind_turbine", 2, 2, "l")
    c = (0, -8)
    H = 58
    m.lathe(*c, [(3.4, -1), (3.4, 0.1)], CONCRETE, W, 16, 6)
    m.lathe(*c, [(1.9, 0.1), (1.5, 25), (1.05, H)], PAINT, WHITE, 20, 6)
    m.lathe(*c, [(1.93, 2), (1.9, 3)], PAINT, (0.3, 0.6, 0.35), 20, 6, False)
    m.box((-1.4, 1.4, c[1] - 4.2, c[1] + 2.0), H, H + 2.8, PAINT, WHITE, bottom=True)
    hub = Vector((0, c[1] + 3.0, H + 1.4))
    m.pipe((0, c[1] + 2, H + 1.4), hub, 1.1, PAINT, (0.85, 0.86, 0.87), 12, True)
    ring = [Vector((1.1 * math.cos(k * math.pi / 6), 0, 1.1 * math.sin(k * math.pi / 6))) for k in range(12)]
    for k in range(12):
        m.poly([hub + ring[k], hub + ring[(k + 1) % 12], hub + Vector((0, 1.2, 0))], PAINT, (0.85, 0.86, 0.87), (ring[k] + Vector((0, 0.6, 0))), False)
    for b in range(3):
        t = math.pi / 2 + b * 2 * math.pi / 3 + 0.35
        u, v = Vector((math.cos(t), 0, math.sin(t))), Vector((-math.sin(t), 0, math.cos(t)))
        o = hub + Vector((0, 0.2, 0))
        secs = [(0.8, 0.45, 0.45, 0.4), (5, 1.5, 0.7, 0.32), (14, 1.0, 0.5, 0.22), (24, 0.5, 0.3, 0.12), (28, 0.1, 0.1, 0.05)]
        for (r0, a0, c0, d0), (r1, a1, c1, d1) in zip(secs, secs[1:]):
            q = lambda r, e, d: o + u * r + v * e + Vector((0, d, 0))
            for d, s in ((1, 1), (-1, -1)):
                m.poly([q(r0, -c0, 0), q(r0, a0 * 0.3, s * d0), q(r1, a1 * 0.3, s * d1), q(r1, -c1, 0)], PAINT, WHITE, (0, s, 0))
                m.poly([q(r0, a0 * 0.3, s * d0), q(r0, a0, 0), q(r1, a1, 0), q(r1, a1 * 0.3, s * d1)], PAINT, WHITE, (0, s, 0))
    m.box((-1.1, 1.1, c[1] + 1.7, c[1] + 2.1), 0, 2.4, PAINT, (0.4, 0.45, 0.5), far=False)
    m.box((4, 6.8, -5.5, -3), -0.8, 2.2, SANDWICH, (0.6, 0.72, 0.62), TIN)
    m.badge(5.4, -2.9, 0.8, 0.9, BOLT)
    m.path(-1.2, 1.2, -4.6, 0, GRAVEL)


def transformer_station():
    m, x, y = service("transformer_station", 4, 3, "g")
    for k in range(3):
        m.transformer(-x + 6 + 8 * k, -9.5, 1.25)
        if k:
            m.box((-x + 2 + 8 * k - 0.2, -x + 2 + 8 * k + 0.2, -13, -5.5), -1, 4.5, CONCRETE, (0.85, 0.84, 0.82))
    m.gantry(-x + 3, x - 3, -16, 10, 6)
    m.gantry(-x + 3, x - 3, y + 3.5, 10, 6)
    for k in range(6):
        px = -x + 3 + (2 * x - 6) * (k + 1) / 7
        m.pipe((px, -16, 8.4), (px, y + 3.5, 8.4), 0.04, tint=DARK, n=3)
        m.pipe((px, -16, 8.4), (-x + 6 + 8 * (k // 2) + (k % 2) * 1.0, -9.5, 4.6), 0.04, tint=DARK, n=3)
        m.lathe(px, y + 6, [(0.2, -0.8), (0.2, 2), (0.3, 2.2), (0.14, 2.8), (0.28, 3.1), (0.1, 3.8)], PAINT, (0.45, 0.26, 0.18), 8, 0, False)
    b = (x - 8, x - 2, -6.5, -2.5)
    m.box(b, -1, 3.4, BRICK, (0.92, 0.86, 0.82), FLAT)
    m.flat(b, 3.4, 0.3, units=False)
    m.door(x - 6.5, -2.5, 0, (0.6, 0.65, 0.7))
    m.badge(x - 3.8, -2.4, 1.4, 1.1, BOLT)
    m.wire([(-x + 0.6, -1), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -1), (4, -1)], 2.2)
    m.wire([(0, -1), (-x + 0.6, -1)], 2.2)


def battery_storage():
    m, x, y = service("battery_storage", 4, 3, "g")
    # Deux rangées de conteneurs de batteries, onduleurs, poste et clôture.
    for row, cy in enumerate((-8.5, -16.5)):
        for k in range(4):
            cx = -x + 4.5 + 6.6 * k
            b = (cx - 2.9, cx + 2.9, cy - 1.3, cy + 1.3)
            m.box(b, -0.6, 2.9, SANDWICH, (0.93, 0.94, 0.95), TIN, (0.85, 0.86, 0.88))
            m.box((cx - 2.2, cx + 2.2, cy - 1.36, cy - 1.3), 0.6, 2.2, PAINT, (0.3, 0.33, 0.36), far=False)
            for v in range(3):
                m.box((cx - 1.8 + 1.4 * v, cx - 0.8 + 1.4 * v, cy - 0.6, cy + 0.6), 2.9, 3.3, PAINT, DARK, far=False, bottom=True)
            if row == 0:
                m.box((cx - 0.6, cx + 0.6, cy + 1.6, cy + 2.6), -0.6, 1.6, PAINT, (0.2, 0.42, 0.3), far=False)
    m.transformer(x - 5, -20.5, 1.0)
    b = (x - 8, x - 2, -4.5, -1.8)
    m.box(b, -1, 3.0, CONCRETE, (0.88, 0.87, 0.85), FLAT)
    m.door(x - 4.5, -1.8, 0, (0.6, 0.65, 0.7))
    m.badge(x - 6.6, -1.7, 1.6, 0.9, BOLT)
    m.wire([(-x + 0.6, -1), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -1), (x - 8.5, -1)], 2.2)
    m.wire([(-x + 4, -1), (-x + 0.6, -1)], 2.2)
    m.path(-x + 4, x - 8.5, -4.5, 0, GRAVEL)


def power_pylon():
    """Pylône haute tension en treillis, centré sur l'origine, ligne selon X
    (lu à part par le jeu : pas un service)."""
    m = Service("pylon.high_voltage")
    cat.MODELS.append(m)
    m.lattice(0, 0, 4.6, 1.3, -0.8, 24, 9, STEEL, 0.13)
    m.lattice(0, 0, 1.3, 0.5, 24, 31, 3, STEEL, 0.1)
    for z, half in ((18.0, 6.5), (24.0, 5.0)):
        for s in (-1, 1):
            m.pipe((0, -0.6, z), (0, s * half, z), 0.1, tint=STEEL, n=4, far=True)
            m.pipe((0, 0.6, z), (0, s * half, z), 0.1, tint=STEEL, n=4, far=True)
            m.pipe((0, s * 0.8, z - 2.2), (0, s * half, z), 0.06, tint=STEEL, n=3)
            m.cyl(0, s * (half - 0.3), 0.18, z - 2.0, z, PAINT, (0.35, 0.5, 0.42), 6, far=False)
    m.pipe((0, -2.5, 31), (0, 2.5, 31), 0.07, tint=STEEL, n=3, far=True)


def bus_flag(m, x, y, z, size=0.62, icon=None, frame=NAVY):
    """Plaque « bus » en drapeau au sommet d'un poteau, lisible des deux sens
    de la rue (faces selon ±X), pictogramme de la planche des services."""
    icon = BUS if icon is None else icon
    u, v = (icon % 4) / 4, (icon // 4) / 4
    e = 0.004
    y0, y1 = y + 0.08, y + 0.08 + size
    m.box((x - 0.04, x + 0.04, y0 - 0.04, y1 + 0.04), z - 0.04, z + size + 0.04, PAINT, frame, far=False, bottom=True)
    for s in (-1, 1):
        a, b = (y0, y1) if s > 0 else (y1, y0)
        m.face([(x + s * 0.045, a, z), (x + s * 0.045, b, z), (x + s * 0.045, b, z + size), (x + s * 0.045, a, z + size)],
               [(u + e, v + e), (u + 0.25 - e, v + e), (u + 0.25 - e, v + 0.25 - e), (u + e, v + 0.25 - e)], SERVICE, W, (s, 0, 0), False)


def glass_shelter(m, dx=0.0):
    """Abribus : dalle, verrière (fond et joues), toit en débord, banc,
    panneau publicitaire, bandeau du nom ; décalé de `dx` le long de la rue.
    Renvoie (x0, x1, y0, y1, h)."""
    x0, x1, y0, y1, h = -2.4 + dx, 2.4 + dx, 0.55, 2.05, 2.45
    glass = (0.72, 0.84, 0.88)
    frame = (0.22, 0.24, 0.27)
    m.box((x0 - 0.3, x1 + 0.3, 0.3, y1 + 0.25), -0.2, 0.02, PAVING, (0.86, 0.85, 0.82), far=False)
    # Montants.
    for px in (x0, x0 + (x1 - x0) / 3, x0 + 2 * (x1 - x0) / 3, x1):
        m.box((px - 0.05, px + 0.05, y1 - 0.1, y1), 0.0, h, PAINT, frame, far=False)
    for px in (x0, x1):
        m.box((px - 0.05, px + 0.05, y0, y0 + 0.1), 0.0, h, PAINT, frame, far=False)
    # Fond vitré, et deux joues vitrées (vides en bas, pour passer).
    m.wall((x1, y1 - 0.05), (x0, y1 - 0.05), 0.12, h - 0.08, PAINT, glass, out=(0, 1), far=True, snap=False)
    m.wall((x0, y1 - 0.05), (x1, y1 - 0.05), 0.12, h - 0.08, PAINT, glass, out=(0, -1), far=False, snap=False)
    for px, out in ((x0, -1), (x1, 1)):
        m.wall((px, y0 + 0.1), (px, y1 - 0.1), 0.5, h - 0.08, PAINT, glass, out=(out, 0), far=True, snap=False)
        m.wall((px, y1 - 0.1), (px, y0 + 0.1), 0.5, h - 0.08, PAINT, glass, out=(-out, 0), far=False, snap=False)
    # Lisses hautes et basses.
    m.box((x0, x1, y1 - 0.1, y1), 0.06, 0.14, PAINT, frame, far=False)
    m.box((x0, x1, y1 - 0.1, y1), h - 0.12, h, PAINT, frame, far=False)
    # Toit : plaque légèrement inclinée vers le fond, débord côté rue.
    roof = [(x0 - 0.25, y0 - 0.35, h + 0.12), (x1 + 0.25, y0 - 0.35, h + 0.12), (x1 + 0.25, y1 + 0.15, h), (x0 - 0.25, y1 + 0.15, h)]
    m.poly(roof, ZINC, (0.82, 0.84, 0.86), (0, 0, 1))
    m.poly([(a, b, c - 0.08) for a, b, c in roof], PAINT, (0.88, 0.89, 0.9), (0, 0, -1), False)
    m.box((x0 - 0.25, x1 + 0.25, y0 - 0.4, y0 - 0.3), h + 0.02, h + 0.22, PAINT, frame, far=False, bottom=True)
    # Banc contre le fond.
    m.box((x0 + 0.5, x1 - 1.4, y1 - 0.55, y1 - 0.15), 0.42, 0.48, CEDAR, (0.8, 0.62, 0.45), far=False)
    for px in (x0 + 0.7, x1 - 1.6):
        m.box((px - 0.04, px + 0.04, y1 - 0.5, y1 - 0.2), 0.0, 0.42, PAINT, frame, far=False)
    # Panneau publicitaire lumineux, à l'extrémité aval.
    m.box((x1 - 1.15, x1 - 0.15, y1 - 0.32, y1 - 0.12), 0.1, 2.05, PAINT, frame, far=False)
    m.box((x1 - 1.08, x1 - 0.22, y1 - 0.34, y1 - 0.32), 0.25, 1.95, SIGNS, (0.98, 0.96, 0.9), far=False)
    m.box((x0 + 0.3, x0 + 1.9, y0 - 0.33, y0 - 0.27), h - 0.25, h - 0.02, PAINT, NAVY, far=False, bottom=True)
    return x0, x1, y0, y1, h


def bus_stop_props():
    """Mobilier d'un arrêt de bus (lu à part par le jeu : pas un service).

    Repère : X le long de la rue (sens des bus), Y vers le trottoir depuis la
    bordure de la chaussée (Y = 0), sol du trottoir à Z = 0."""
    # Poteau d'arrêt : mât, plaque en drapeau, horaires, poubelle.
    m = Service("stop.bus_pole")
    cat.MODELS.append(m)
    m.cyl(0, 0.45, 0.05, -0.3, 3.0, PAINT, (0.32, 0.34, 0.37), 8, far=False)
    bus_flag(m, 0, 0.45, 2.3)
    m.box((-0.2, 0.2, 0.39, 0.42), 1.2, 1.75, PAINT, (0.94, 0.94, 0.9), far=False, bottom=True)
    m.box((-0.17, 0.17, 0.375, 0.39), 1.25, 1.7, SIGNS, (0.9, 0.92, 0.95), far=False)
    m.cyl(0.55, 0.65, 0.2, 0.0, 0.85, PAINT, (0.18, 0.36, 0.26), 10, far=False)
    m.cyl(0.55, 0.65, 0.22, 0.85, 0.9, PAINT, DARK, 10, far=False)

    # Abribus, le poteau et sa plaque.
    m = Service("stop.bus_shelter")
    cat.MODELS.append(m)
    x0, x1, y0, y1, h = glass_shelter(m)
    m.cyl(x1 + 0.9, 0.45, 0.05, -0.3, 3.0, PAINT, (0.32, 0.34, 0.37), 8, far=False)
    bus_flag(m, x1 + 0.9, 0.45, 2.3)

    # Station de taxis : mât à plaque « voiture » jaune et lanterne TAXI,
    # banc, et l'emplacement des taxis peint en jaune sur la chaussée
    # (Y < 0 ; la chaussée est 0,15 m sous le trottoir, sa peinture 3 cm
    # au-dessus : le marquage la dépasse), en amont du mât.
    m = Service("stop.taxi_stand")
    cat.MODELS.append(m)
    yellow, dark = (0.98, 0.78, 0.1), (0.12, 0.12, 0.13)
    m.cyl(0, 0.45, 0.05, -0.3, 3.2, PAINT, (0.32, 0.34, 0.37), 8, far=False)
    bus_flag(m, 0, 0.45, 2.2, icon=CAR, frame=yellow)
    # Lanterne « TAXI » au sommet : boîte jaune, bandeau sombre.
    m.box((-0.28, 0.28, 0.35, 0.55), 3.2, 3.42, SIGNS, yellow, far=False, bottom=True)
    m.box((-0.29, 0.29, 0.34, 0.56), 3.26, 3.32, PAINT, dark, far=False)
    # Banc et poubelle.
    m.box((-2.6, -1.0, 1.05, 1.45), 0.42, 0.48, CEDAR, (0.8, 0.62, 0.45), far=False)
    for px in (-2.4, -1.2):
        m.box((px - 0.04, px + 0.04, 1.1, 1.4), 0.0, 0.42, PAINT, (0.22, 0.24, 0.27), far=False)
    m.cyl(0.6, 0.7, 0.2, 0.0, 0.85, PAINT, (0.18, 0.36, 0.26), 10, far=False)
    # Emplacement : cadre jaune, croix de Saint-André en pointillé.
    road, mark = -0.12, -0.095
    x0, x1, y0, y1, w = -9.5, 1.5, -2.45, -0.25, 0.12
    for a, b, c, d in ((x0, x1, y0, y0 + w), (x0, x1, y1 - w, y1), (x0, x0 + w, y0, y1), (x1 - w, x1, y0, y1)):
        m.box((a, b, c, d), road, mark, PAINT, yellow, far=False)
    for k in range(7):
        xa = x0 + 0.6 + k * 1.5
        m.box((xa, xa + 0.7, y0 + 0.9, y0 + 0.9 + w), road, mark, PAINT, yellow, far=False)

    # Arrêt de tram : la rame (25 m) s'arrête l'avant 4 m après le mât ; le
    # quai la longe. Abribus au milieu, totem à plaque « tram » (cadre vert),
    # distributeur de titres, bande d'éveil blanche le long de la bordure.
    m = Service("stop.tram_stop")
    cat.MODELS.append(m)
    green = (0.1, 0.5, 0.38)
    glass_shelter(m, dx=-8.0)
    m.box((-0.16, 0.16, 0.3, 0.62), 0.0, 3.3, PAINT, (0.2, 0.22, 0.25), far=False)
    bus_flag(m, 0, 0.46, 2.55, size=0.7, icon=TRAIN, frame=green)
    m.box((-0.18, 0.18, 0.28, 0.64), 3.3, 3.42, PAINT, green, far=False, bottom=True)
    m.box((-3.4, -2.8, 1.55, 1.95), 0.0, 1.6, PAINT, green, far=False)
    m.box((-3.35, -2.85, 1.53, 1.56), 0.9, 1.45, SIGNS, (0.9, 0.92, 0.95), far=False)
    m.box((-21.5, 3.5, 0.12, 0.52), 0.0, 0.018, PAVING, (0.97, 0.97, 0.95), far=False)


# --------------------------------------------------------------- eau

def water_tower():
    m, x, y = service("water_tower", 2, 2, "l")
    c = (0, -8.5)
    m.lathe(*c, [(2.6, -1), (2.2, 6), (2.0, 18)], PLASTER, (0.93, 0.92, 0.9), 20, 8, False)
    m.lathe(*c, [(2.0, 17), (6.2, 22.5), (6.8, 24), (6.8, 28)], PLASTER, (0.96, 0.95, 0.93), 28, 10, False)
    m.lathe(*c, [(6.85, 25), (6.85, 26.2)], PAINT, (0.12, 0.42, 0.62), 28, 10, False)
    m.lathe(*c, [(7.0, 28), (7.0, 28.5), (0.0, 31)], PLASTER, (0.9, 0.9, 0.88), 28, 10)
    for k in range(12):
        t = k * math.pi / 6
        m.pipe((6.9 * math.cos(t), c[1] + 6.9 * math.sin(t), 28.5), (6.9 * math.cos(t), c[1] + 6.9 * math.sin(t), 29.5), 0.04, tint=STEEL, n=3)
    m.door(0, -5.95, 0, (0.4, 0.5, 0.58))
    m.badge(0, -5.9, 3.2, 1.2, DROP)
    m.box((4, 7, -14, -11), -1, 2.6, CONCRETE, (0.85, 0.85, 0.83), FLAT)
    m.path(-1, 1, -6, 0, GRAVEL)
    m.trees += [(-6, -3), (6, -3), (-6, -13.5)]


def groundwater_pump():
    m, x, y = service("groundwater_pump", 3, 3, "l")
    b = (-x + 3, x - 8, y + 4, -9)
    m.block(b, 1, "brique", roof="hip", rise=2.4, roof_layer=SLATE)
    m.door(-x + 6, -9, 0, (0.3, 0.45, 0.6))
    m.badge(-x + 9.5, -8.9, 2.8, 1.2, DROP)
    for k in range(3):
        wx, wy = x - 4.5, -6 - 6 * k
        m.lathe(wx, wy, [(1.6, -1), (1.6, 0.5)], CONCRETE, W, 16, 6)
        m.lathe(wx, wy, [(0.5, 0.5), (0.5, 2.0), (0.7, 2.1), (0.7, 2.4), (0.0, 2.8)], PAINT, (0.1, 0.35, 0.55), 10, 5)
        m.pipe((wx, wy, 1.3), (x - 8, wy, 1.3), 0.28, tint=(0.1, 0.35, 0.55), n=8)
    m.pipe((x - 7.6, -5, 1.3), (x - 7.6, y + 5, 1.3), 0.35, tint=(0.1, 0.35, 0.55), n=8, far=True)
    m.path(-x + 4, -x + 8, -9, 0, GRAVEL)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8), (-2, -0.8)], 1.8, (0.2, 0.4, 0.3))
    m.trees += [(-x + 2, -3), (-x + 2, y + 2.5), (-1, -3)]


def water_pumping_station():
    m, x, y = service("water_pumping_station", 4, 3, "b")
    h = (-x + 3, x - 7, y + 5, -6)
    m.hall(h, 6, WORKS, W, "gable", 2.4, base=False, roof_layer=SLATE)
    m.bay_door(0 - 4, -6, 3.4, 3.8, (0.15, 0.4, 0.55))
    m.badge(4.5, -5.9, 4.2, 1.4, DROP)
    for k in range(4):
        px = -x + 5 + 4.2 * k
        m.pipe((px, y + 5, 1.2), (px, y + 1, 1.2), 0.55, tint=(0.12, 0.42, 0.62), n=10, far=True)
        m.pipe((px, y + 1, 1.2), (px, y + 0.6, -0.8), 0.55, tint=(0.12, 0.42, 0.62), n=10)
        m.cyl(px, y + 3, 0.35, 1.2, 2.4, PAINT, RED, 8, far=False)
    m.tank(x - 3.8, -9, 2.6, 7, WHITE, 0.4, (0.12, 0.42, 0.62))
    m.tank(x - 3.8, -16, 2.6, 7, WHITE, 0.4, (0.12, 0.42, 0.62))
    m.vehicle(x - 5, -3, "van", WHITE, "x", (0.12, 0.42, 0.62))
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.4), (x - 0.6, y + 0.4), (x - 0.6, -0.8)], 2)


def wastewater_plant():
    m, x, y = service("wastewater_plant", 9, 7, "l")
    m.ground((-x + 2, x - 2, -14, -1), ASPHALT)
    m.ground((-3, 3, y + 3, -14), ASPHALT)
    for s in (-1, 1):
        m.basin(s * 19, -26, 10, 1.4)
        m.basin(s * 24, y + 9, 7, 1.4)
    # Bassins d'aération rectangulaires.
    for k in range(4):
        r = (-15 + 7.6 * k, -8.4 + 7.6 * k, y + 3, y + 16)
        m.box(r, -1, 1.5, CONCRETE, (0.84, 0.83, 0.8))
        m.top((r[0] + 0.4, r[1] - 0.4, r[2] + 0.4, r[3] - 0.4), 1.52, PAINT, (0.3, 0.32, 0.22) if k % 2 else (0.36, 0.37, 0.28))
        for q in range(3):
            m.box((r[0] - 0.1, r[1] + 0.1, r[2] + 2.5 + 4 * q, r[2] + 2.9 + 4 * q), 1.55, 1.9, PAINT, STEEL, far=False)
            m.cyl((r[0] + r[1]) / 2, r[2] + 4.7 + 4 * q - (2 if q == 2 else 0), 0.8, 1.5, 2.2, PAINT, (0.2, 0.4, 0.55), 8, far=False, cone=0.4)
    for s in (-1, 1):
        # Digesteurs ovoïdes.
        m.lathe(s * 7.5, -27, [(1.5, -1), (3.4, 2), (4.4, 6), (4.0, 10), (2.2, 13.6), (0.9, 14.6), (0.9, 15.6)], ZINC, (0.95, 0.97, 1.0), 20, 8)
    m.box((-7.5, 7.5, -27.5, -26.5), 14.6, 14.9, PAINT, STEEL, bottom=True)
    for e in (-0.5, 0.5):
        m.pipe((-7.5, -27 + e, 15.9), (7.5, -27 + e, 15.9), 0.05, tint=YELLOW, n=3)
    m.lathe(0, -36, [(4, -1), (4, 2.2), (3.2, 4.4), (1.6, 5.6), (0, 6)], PAINT, (0.9, 0.91, 0.9), 20, 8)
    o = (-x + 5, -x + 23, -14, -5)
    m.block(o, 2, "enduit", tint=WHITE)
    m.entrance(-x + 14, -5, 5, 3.2, 1.6, (0.1, 0.4, 0.55), DROP, 1.5)
    h = (x - 24, x - 5, -14, -5)
    m.hall(h, 6, SANDWICH, (0.85, 0.92, 0.95), stripe=(0.1, 0.4, 0.55))
    m.bay_door(x - 19, -5, 4, 4, (0.1, 0.4, 0.55))
    m.bay_door(x - 11, -5, 4, 4, (0.1, 0.4, 0.55))
    for s in (-1, 1):
        m.pipe((s * 9.5, -33, 0.9), (s * 9.5, -18, 0.9), 0.4, tint=(0.1, 0.4, 0.55), n=8)
        m.pipe((s * 9.5, -33, 0.9), (s * 24, y + 16, 0.9), 0.4, tint=(0.1, 0.4, 0.55), n=8)
    m.vehicle(0, -6, "truck", (0.1, 0.4, 0.55), "y")
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8), (6, -0.8)], 2, (0.2, 0.4, 0.3), 4)
    m.wire([(-6, -0.8), (-x + 0.6, -0.8)], 2, (0.2, 0.4, 0.3), 4)
    m.trees += [(-x + 2.4, -18), (-x + 2.4, -34), (x - 2.4, -18), (x - 2.4, -34), (-x + 2.4, -5), (x - 2.4, -5)]


def sewage_outlet():
    m, x, y = service("sewage_outlet", 3, 2, "b")
    b = (-x + 2, 2, y + 6, -4)
    m.block(b, 1, "brique", roof="gable", rise=1.6, roof_layer=ZINC)
    m.door(-x + 5, -4, 0, (0.4, 0.45, 0.42))
    m.badge(-x + 9, -3.9, 1.2, 1.2, DROP)
    m.box((4, x - 1.5, y + 0.5, -3), -1, 1.4, CONCRETE, (0.8, 0.79, 0.76))
    m.top((4.4, x - 1.9, y + 0.9, -3.4), 1.42, PAINT, (0.28, 0.3, 0.2))
    for k in range(2):
        m.pipe((-x + 5 + 5 * k, y + 6, 1.0), (-x + 5 + 5 * k, y - 0.0, 0.6), 0.8, CONCRETE, (0.8, 0.8, 0.78), 12, True)
    m.box((-x + 2, 2, y + 0.3, y + 0.9), -1.2, 2.2, CONCRETE, (0.78, 0.77, 0.74))
    m.pipe((2, -9, 0.9), (4, -9, 0.9), 0.5, tint=(0.35, 0.4, 0.36), n=8)
    m.wire([(x - 0.6, -0.8), (x - 0.6, y + 0.5), (3, y + 0.5)], 1.8)


# ------------------------------------------------------------ déchets

def landfill():
    m, x, y = service("landfill", 8, 8, "g")
    m.ground((-x + 2, x - 2, -14, -1), ASPHALT, (0.9, 0.88, 0.85))
    def mound(r, h, cover):
        x0, x1, y0, y1 = r
        n = 10
        grid = []
        for j in range(n + 1):
            row = []
            for i in range(n + 1):
                u, v = i / n, j / n
                e = min(u, 1 - u, v, 1 - v) * 4
                z = h * min(1.0, e) ** 0.8
                if 0 < i < n and 0 < j < n:
                    z += m.rng.uniform(-0.5, 0.5)
                row.append((x0 + (x1 - x0) * u, y0 + (y1 - y0) * v, z - 0.5 if 0 < i < n and 0 < j < n else -0.5))
            grid.append(row)
        for j in range(n):
            for i in range(n):
                q = [grid[j][i], grid[j][i + 1], grid[j + 1][i + 1], grid[j + 1][i]]
                lay, col = cover(i / n, j / n)
                m.poly(q[:3], lay, col, (0, 0, 1), False)
                m.poly([q[0], q[2], q[3]], lay, col, (0, 0, 1), False)
        s = n // 5
        for j in range(0, n, s):
            for i in range(0, n, s):
                q = [grid[j][i], grid[j][i + s], grid[j + s][i + s], grid[j + s][i]]
                lay, col = cover(i / n, j / n)
                m.poly(q[:3], lay, col, (0, 0, 1), "only")
                m.poly([q[0], q[2], q[3]], lay, col, (0, 0, 1), "only")
    mound((-x + 3, 2, y + 3, -18), 9, lambda u, v: (LAWN, GRASS))
    waste = [(0.55, 0.5, 0.44), (0.46, 0.43, 0.4), (0.62, 0.56, 0.48), (0.5, 0.52, 0.5)]
    mound((5, x - 3, y + 12, -20), 5, lambda u, v: (GRAVEL, m.rng.choice(waste)))
    for _ in range(90):
        px, py = m.rng.uniform(8, x - 6), m.rng.uniform(y + 16, -24)
        s = m.rng.uniform(0.25, 0.7)
        z = 3.2 + m.rng.uniform(0, 1)
        m.box((px - s, px + s, py - s, py + s), z - 1.5, z + s * 0.6, PAINT, m.rng.choice([(0.8, 0.8, 0.8), BLUE, (0.6, 0.2, 0.15), (0.2, 0.2, 0.2), (0.7, 0.6, 0.3), (0.3, 0.45, 0.35)]), far=False)
    # Évents de biogaz et engins.
    for k in range(4):
        px, py = -x + 8 + 6 * (k % 2) * 1.4, y + 14 + 14 * (k // 2)
        m.cyl(px, py, 0.18, 4, 10.4, PAINT, STEEL, 6, far=False, cone=0.3)
    m.vehicle(16, -22, "truck", ORANGE, "x")
    m.vehicle(20, y + 8, "truck", YELLOW, "x")
    o = (-x + 4, -x + 14, -11, -5)
    m.block(o, 1, "bureaux", units=False)
    m.badge(-x + 9, -4.6, 1.4, 1.2, CYCLE)
    m.box((4, 8, -12, -2.5), -0.8, 0.05, PAINT, (0.5, 0.5, 0.5), far=False)
    m.booth(10, -7)
    m.wire([(-x + 0.6, -1), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -1), (10, -1)], 2.2, step=4)
    m.wire([(2, -1), (-x + 0.6, -1)], 2.2, step=4)
    m.barrier(2.2, -1.6, 7)


def incineration_plant():
    m, x, y = service("incineration_plant", 8, 7, "b")
    t = (-x + 4, x - 16, -26, -12)
    m.hall(t, 11, SANDWICH, (0.82, 0.88, 0.82), "flat", stripe=GREEN)
    for k in range(5):
        m.bay_door(t[0] + 5 + 8.2 * k, -12, 4.2, 5.6, (0.25, 0.4, 0.3))
    f = (-x + 6, x - 18, -44, -26)
    m.plinth(f)
    # Murs jusqu'au creux de la vague ; pignons et côté haut au-dessus.
    m.walls(f, 0, 19.6, SANDWICH, tint=(0.75, 0.8, 0.82))
    m.wall((f[0], f[2]), (f[0], f[3]), 19.6, 23.2, SANDWICH, (0.75, 0.8, 0.82), out=(-1, 0))
    # Toiture en vague.
    n = 10
    pts = [(f[0] - 0.5 + (f[1] - f[0] + 1) * k / n, 22 + 3.0 * math.sin(math.pi * k / n * 1.5) + 1.0) for k in range(n + 1)]
    for a, b in zip(pts, pts[1:]):
        m.poly([(a[0], f[2] - 0.5, a[1]), (b[0], f[2] - 0.5, b[1]), (b[0], f[3] + 1.5, b[1]), (a[0], f[3] + 1.5, a[1])], ZINC, W, (0, 0, 1))
        m.poly([(a[0], f[2] - 0.5, a[1] - 0.3), (b[0], f[2] - 0.5, b[1] - 0.3), (b[0], f[3] + 1.5, b[1] - 0.3), (a[0], f[3] + 1.5, a[1] - 0.3)], PAINT, (0.8, 0.8, 0.8), (0, 0, -1), False)
        for yy, s in ((f[2], -1), (f[3], 1)):
            m.poly([(a[0], yy, 19.6), (b[0], yy, 19.6), (b[0], yy, b[1]), (a[0], yy, a[1])], SANDWICH, (0.75, 0.8, 0.82), (0, s, 0))
            m.poly([(a[0], yy + s * (1.5 if s > 0 else 0.5), a[1] - 0.3), (b[0], yy + s * (1.5 if s > 0 else 0.5), b[1] - 0.3), (b[0], yy + s * (1.5 if s > 0 else 0.5), b[1]), (a[0], yy + s * (1.5 if s > 0 else 0.5), a[1])], PAINT, GREEN, (0, s, 0), False)
    for k in range(3):
        m.wall((f[0] + 4 + 12 * k, f[3] + 0.06), (f[0] + 10 + 12 * k, f[3] + 0.06), 12, 20, CURTAIN, out=(0, 1), far=False)
    s = (x - 17, x - 5, y + 6, -26)
    m.box(s, 4, 16, SANDWICH, (0.7, 0.74, 0.78), TIN, bottom=True)
    for px in (s[0] + 0.6, s[1] - 0.6):
        for py in (s[2] + 0.6, (s[2] + s[3]) / 2, s[3] - 0.6):
            m.box((px - 0.3, px + 0.3, py - 0.3, py + 0.3), -1, 4, PAINT, STEEL)
    for k in range(4):
        m.lathe(s[0] + 3 + 6 * (k % 2), s[2] + 7 + 10 * (k // 2), [(0.3, 1.4), (1.8, 4)], PAINT, STEEL, 10, 5, False)
    m.pipe((x - 11, s[2] + 1, 12), (x - 11, y + 4, 12), 1.2, tint=STEEL, n=8, far=True)
    m.stack(x - 11, y + 4, 1.7, 52, 3)
    for k in range(2):
        m.tank(x - 8, -8 - 8 * k, 2.6, 8, (0.9, 0.9, 0.88))
    m.box((-x + 4.5, -x + 12, y + 3, -45), -1, 9, SANDWICH, (0.8, 0.84, 0.82), TIN)
    m.badge(-6, -11.9, 7.6, 2.4, CYCLE)
    for k in (0, 2, 3):
        m.vehicle(t[0] + 5 + 8.2 * k, -6.4, "truck", GREEN, "y", WHITE)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8)], 2.2, step=4)
    m.trees_row(-x + 14, x - 20, y + 3, 5)


def recycling_center():
    m, x, y = service("recycling_center", 8, 6, "a")
    h = (-x + 4, 8, y + 4, -22)
    m.hall(h, 9, SANDWICH, (0.86, 0.94, 0.86), "gable", 2.6, stripe=GREEN)
    for k in range(3):
        m.bay_door(h[0] + 7 + 10.5 * k, -22, 5, 5.5, (0.3, 0.5, 0.35))
    m.badge(-9, -21.8, 6.6, 1.9, CYCLE)
    o = (-x + 4, -x + 16, -15, -7)
    m.block(o, 2, "moderne", roof="flat")
    m.entrance(-x + 10, -7, 4.5, 3.2, 1.6, GREEN, CYCLE, 1.4)
    # Cases de tri : casiers de béton et tas colorés.
    cols = [(0.75, 0.72, 0.66), (0.2, 0.42, 0.25), (0.55, 0.57, 0.6), (0.2, 0.35, 0.55), (0.6, 0.42, 0.28)]
    for k in range(5):
        yy = y + 4 + 7.2 * k
        m.box((x - 14, x - 4, yy, yy + 0.4), -1, 2.6, CONCRETE, (0.8, 0.79, 0.76))
        m.lathe(x - 8.5, yy + 3.6, [(3.0, -0.5), (1.6, 1.4), (0, 2.1)], GRAVEL, cols[k], 10, 5)
        for _ in range(8):
            px, py, s = x - 8.5 + m.rng.uniform(-2, 2), yy + 3.6 + m.rng.uniform(-2, 2), m.rng.uniform(0.2, 0.5)
            m.box((px - s, px + s, py - s, py + s), -0.5, 1.2, PAINT, tuple(min(1, c * m.rng.uniform(0.8, 1.3)) for c in cols[k]), far=False)
    m.box((x - 4.2, x - 3.8, y + 4, y + 33), -1, 2.6, CONCRETE, (0.8, 0.79, 0.76))
    m.box((x - 14, x - 4, y + 40, y + 40.4), -1, 2.6, CONCRETE, (0.8, 0.79, 0.76))
    for k in range(6):
        c = [GREEN, YELLOW, BLUE, RED, STEEL, ORANGE][k]
        m.box((-3 + 3.6 * k, -0.2 + 3.6 * k, -11, -5.5), -0.4, 1.6, ZINC, c, far=True)
        m.top((-2.8 + 3.6 * k, -0.4 + 3.6 * k, -10.8, -5.7), 1.62, GRAVEL, (0.45, 0.42, 0.4), False)
    for k in range(6):
        m.box((10.5, 12.5, y + 5 + 2.4 * k, y + 7 + 2.4 * k), -0.5, 1.6 if k % 2 else 3.2, PAINT, [(0.75, 0.72, 0.66), (0.5, 0.6, 0.7)][k % 2], far=False)
    m.vehicle(14, -18, "truck", GREEN, "y", WHITE)
    m.vehicle(-10, -11, "truck", WHITE, "x", GREEN)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8), (-2, -0.8)], 2, (0.2, 0.4, 0.3), 4)
    m.barrier(-11, -1.4, 8)
    m.trees += [(-x + 2, -3), (-x + 8, -3), (x - 2, -2.6)]


# --------------------------------------------------------- transports

def bus_depot():
    m, x, y = service("bus_depot", 7, 6, "a")
    h = (-x + 3, x - 16, y + 3, y + 20)
    m.hall(h, 7.5, SANDWICH, (0.88, 0.92, 0.97), "gable", 2.4, stripe=(0.1, 0.3, 0.6))
    for k in range(6):
        m.bay_door(h[0] + 3.2 + 5.7 * k, h[3], 4.2, 4.6, (0.2, 0.38, 0.6))
    o = (x - 16, x - 3, y + 5, y + 20)
    m.block(o, 2, "bureaux")
    m.entrance(x - 9.5, y + 20, 5, 3.2, 2, NAVY, BUS, 1.6)
    for k in range(9):
        c = -x + 6 + 4.2 * k
        m.top((c - 2.1, c - 1.98, -21, -8), -0.1, PAINT, WHITE, False)
        if k not in (3, 7):
            m.vehicle(c, -14.5, "bus", [(0.85, 0.87, 0.9), (0.2, 0.4, 0.68)][k % 2], "y", (0.1, 0.3, 0.6) if k % 2 == 0 else WHITE)
    w = (x - 12, x - 4, -20, -8)
    for px in (w[0], w[1]):
        m.box((px - 0.2, px + 0.2, w[2], w[3]), -1, 4.6, PAINT, (0.1, 0.4, 0.6))
    m.box((w[0] - 0.4, w[1] + 0.4, w[2], w[3]), 4.6, 5.0, PAINT, (0.1, 0.4, 0.6), TIN, bottom=True)
    m.badge(x - 8, -7.9, 3.4, 1.1, DROP)
    for k in range(3):
        m.box((-x + 4 + 1.8 * k, -x + 5 + 1.8 * k, -4.5, -3.5), -0.3, 1.7, PAINT, [RED, GREEN, YELLOW][k], far=False)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8), (4, -0.8)], 2.2, step=4)
    m.barrier(-4, -1.4, 7.5)
    for c in (-18, 0, 18):
        m.lamp(c, -6, 7)


def bus_station():
    m, x, y = service("bus_station", 6, 5, "a")
    hall = (-x + 3, x - 3, y + 3, y + 13)
    m.block(hall, 1, "rideau", lobby=CURTAIN)
    m.box((hall[0] - 1, hall[1] + 1, hall[2], hall[3] + 3), 4.4, 4.7, PAINT, WHITE, far=True, bottom=True)
    m.badge(0, hall[3] + 0.5, 5.2, 2.0, BUS)
    for k in range(3):
        yy = -22 + 7.4 * k
        p = (-x + 4, x - 4, yy, yy + 2.6)
        m.box(p, -1, 0.05, PAVING, W)
        # Quai couvert : ailes inclinées sur poteaux.
        for c in range(6):
            px = p[0] + 2 + (p[1] - p[0] - 4) * c / 5
            m.cyl(px, yy + 1.3, 0.14, 0, 3.4, PAINT, DARK, 8, far=False, cap=False)
        for s in (-1, 1):
            q = [(p[0] + 0.5, yy + 1.3, 3.2), (p[1] - 0.5, yy + 1.3, 3.2), (p[1] - 0.5, yy + 1.3 + s * 1.9, 3.8), (p[0] + 0.5, yy + 1.3 + s * 1.9, 3.8)]
            m.poly(q, ZINC, W, (0, -s * 0.3, 1))
            m.poly([(a, b, c - 0.1) for a, b, c in q], CEDAR, W, (0, s * 0.3, -1), False)
        for c in range(3):
            m.bench(p[0] + 7 + 13 * c, yy + 1.3)
        m.stripes((p[0], p[1], yy + 2.45, yy + 2.6), 20, 0.06, YELLOW)
    m.vehicle(-8, -17, "bus", (0.2, 0.4, 0.68), "x", WHITE)
    m.vehicle(9, -9.6, "bus", (0.85, 0.87, 0.9), "x", (0.1, 0.3, 0.6))
    m.vehicle(-10, -2.1, "bus", (0.2, 0.4, 0.68), "x", WHITE)
    m.totem(x - 2, -2, BUS, 4.2, NAVY)
    m.stripes((-2, 2, -24, -3), 14, -0.1, WHITE, "y")
    m.trees += [(-x + 1.6, -3), (-x + 1.6, -12), (x - 1.6, -12)]


def taxi_depot():
    m, x, y = service("taxi_depot", 4, 4, "a")
    h = (-x + 2, x - 11, y + 3, y + 14)
    m.hall(h, 5.5, BRICK, (0.95, 0.88, 0.84), "flat")
    for k in range(3):
        m.bay_door(h[0] + 3.4 + 6.0 * k, h[3], 4, 3.8, (0.85, 0.65, 0.1))
    o = (x - 11, x - 2, y + 3, y + 15)
    m.block(o, 2, "enduit", tint=(1, 0.93, 0.75))
    m.entrance(x - 6.5, y + 15, 4.5, 3.2, 1.8, (0.75, 0.55, 0.05), CAR, 1.5)
    for row, yy in ((0, -13), (1, -5.6)):
        xs = m.stalls(-x + 2, x - 4 if row else x - 2, yy - 2.5)
        for k, c in enumerate(xs):
            if (k * 7 + row * 3) % 4:
                m.vehicle(c, yy, "car", YELLOW, band=BLACK)
                m.box((c - 0.25, c + 0.25, yy - 0.3, yy - 0.05), 1.3, 1.52, LAMP, W, far=False)
    m.totem(x - 2, -1.6, CAR, 3.6, (0.75, 0.55, 0.05))
    m.trees += [(-x + 1.4, -1.6)]


def rails(m, x0, x1, yy, z=-0.1):
    m.ground((x0, x1, yy - 1.4, yy + 1.4), GRAVEL, (0.6, 0.56, 0.52))
    for s in (-0.72, 0.72):
        m.box((x0, x1, yy + s - 0.05, yy + s + 0.05), z - 0.3, z + 0.14, PAINT, (0.45, 0.4, 0.37), far=False)
    n = int((x1 - x0) / 1.6)
    for k in range(n):
        c = x0 + (x1 - x0) * (k + 0.5) / n
        m.top((c - 0.13, c + 0.13, yy - 1.2, yy + 1.2), z + 0.02, CEDAR, (0.4, 0.34, 0.3), False)


def tram(m, x, y, n, col):
    for k in range(n):
        c = x + (k - (n - 1) / 2) * 9.6
        m.box((c - 4.6, c + 4.6, y - 1.25, y + 1.25), 0.2, 3.3, PAINT, WHITE, ttint=(0.6, 0.62, 0.64), far=False, bottom=True)
        m.walls((c - 4.62, c + 4.62, y - 1.28, y + 1.28), 1.3, 2.7, PAINT, tint=(0.09, 0.11, 0.13), far=False)
        m.walls((c - 4.63, c + 4.63, y - 1.29, y + 1.29), 0.3, 1.0, PAINT, tint=col, far=False)
        m.box((c - 2, c + 2, y - 0.8, y + 0.8), 3.3, 3.6, PAINT, (0.5, 0.52, 0.54), far=False)
        if k:
            m.box((c - 5.0, c - 4.6, y - 1.05, y + 1.05), 0.4, 3.1, PAINT, DARK, far=False)


def tram_depot():
    m, x, y = service("tram_depot", 8, 7, "b")
    h = (-x + 4, x - 18, y + 4, y + 30)
    m.hall(h, 8.5, WORKS, W, "flat", base=False, skylights=False)
    n = 3
    d = (h[3] - h[2]) / n
    for k in range(n):
        q = (h[0], h[1], h[2] + d * k, h[2] + d * (k + 1))
        m.gable(q, 8.6, 2.6, ZINC, W, BRICK, W, "x", 0.15)
        m.box((h[0] + 4, h[1] - 4, q[2] + d / 2 - 0.9, q[2] + d / 2 + 0.9), 11.0, 11.8, PAINT, (0.6, 0.72, 0.78), far=False)
    o = (x - 18, x - 4, y + 6, y + 24)
    m.block(o, 2, "brique", lobby=MSHOP)
    m.entrance(x - 11, y + 24, 5, 3.2, 2, (0.1, 0.3, 0.25), TRAIN, 1.6)
    for k in range(5):
        c = h[0] + 5 + 8.2 * k
        m.bay_door(c, h[3], 4.4, 5.2, (0.12, 0.35, 0.28))
        # Voies vers la cour.
        m.ground((c - 1.4, c + 1.4, -18, h[3]), GRAVEL, (0.6, 0.56, 0.52))
        for s in (-0.72, 0.72):
            m.box((c + s - 0.05, c + s + 0.05, -18, h[3]), -0.4, 0.04, PAINT, (0.45, 0.4, 0.37), far=False)
    for k in range(2):
        rails(m, -x + 2, x - 2, -14 + 6 * k)
        tram(m, -6 + 10 * k, -14 + 6 * k, 3, GREEN if k else (0.1, 0.35, 0.55))
    for c in (-24, -8, 8, 24):
        m.cyl(c, -11, 0.14, -0.8, 6.2, PAINT, DARK, 6, far=False)
        m.pipe((c, -14.6, 5.6), (c, -7.4, 5.6), 0.06, tint=DARK, n=4)
    for yy in (-14, -8):
        m.pipe((-x + 2, yy, 5.4), (x - 2, yy, 5.4), 0.025, tint=BLACK, n=3)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8), (6, -0.8)], 2.2, step=4)
    m.trees_row(-x + 3, -8, -3.6, 4)
    m.trees_row(10, x - 3, -3.6, 3)


def subway_station():
    m, x, y = service("subway_station", 3, 2, "p")
    # Édicule de verre cintré et trémie d'escalier.
    r = (-4.2, 4.2, y + 2, -2.5)
    m.box((r[0] - 0.4, r[0], r[2], r[3]), -1, 1.0, CONCRETE, (0.4, 0.42, 0.45))
    m.box((r[1], r[1] + 0.4, r[2], r[3]), -1, 1.0, CONCRETE, (0.4, 0.42, 0.45))
    m.box((r[0], r[1], r[2] - 0.4, r[2]), -1, 4.6, CONCRETE, (0.4, 0.42, 0.45))
    m.top((r[0], r[1], r[2], r[3] - 5), -0.1, PAINT, (0.05, 0.05, 0.06))
    for k in range(10):
        m.box((r[0] + 0.3, -0.5, r[3] - 5 + 0.5 * k, r[3] - 4.5 + 0.5 * k), -0.12, -0.08 + 0.0, CONCRETE, (0.35 + 0.05 * k,) * 3, far=False)
        m.box((0.5, r[1] - 0.3, r[3] - 5 + 0.5 * k, r[3] - 4.5 + 0.5 * k), -0.12, -0.06, PAINT, (0.25 + 0.04 * k,) * 3, far=False)
    n, half, z0 = 10, 4.6, 1.0
    arc = [(half * math.cos(math.pi * k / n), z0 + 4.0 * math.sin(math.pi * k / n)) for k in range(n + 1)]
    for a, b in zip(arc, arc[1:]):
        for s in (1, -1):
            m.poly([(a[0], r[2] - 0.4, a[1]), (b[0], r[2] - 0.4, b[1]), (b[0], r[3] + 1.2, b[1]), (a[0], r[3] + 1.2, a[1])], PAINT, (0.3, 0.42, 0.47) if s > 0 else (0.2, 0.28, 0.32), (s * (a[0] + b[0]), 0, s * (a[1] + b[1] - 2)), True if s > 0 else False)
    for q in range(6):
        yy = r[2] - 0.4 + (r[3] + 1.6 - r[2]) * q / 5
        for a, b in zip(arc, arc[1:]):
            m.pipe((a[0], yy, a[1] + 0.03), (b[0], yy, b[1] + 0.03), 0.09, tint=WHITE, n=4)
    for a in arc[::2]:
        m.pipe((a[0], r[2] - 0.4, a[1] + 0.05), (a[0], r[3] + 1.2, a[1] + 0.05), 0.05, tint=WHITE, n=4)
    m.badge(0, r[3] + 1.4, 3.1, 1.4, TRAIN)
    m.totem(x - 2, -1.8, TRAIN, 4.2, NAVY)
    e = (-x + 1.5, -x + 4.5, -8, -5)
    m.box(e, -1, 3.4, CONCRETE, (0.5, 0.52, 0.55), FLAT)
    m.walls((e[0] - 0.02, e[1] + 0.02, e[2] - 0.02, e[3] + 0.02), 0.3, 2.8, CURTAIN, far=False)
    for k in range(2):
        m.bench(x - 3.5, -6 - 4 * k, "y")
    m.bed((-x + 1.2, -x + 4.8, y + 1.5, y + 4))
    m.trees += [(x - 2.2, y + 2.5), (-x + 2.2, -2.2)]


def train_station():
    m, x, y = service("train_station", 10, 5, "p")
    c = (-13, 13, -22, -9)
    m.block(c, 3, "pierre_taille", lobby=None, roof="none")
    m.mansard((c[0] - 0.2, c[1] + 0.2, c[2], c[3] + 0.2), 9, 3.6, SLATE, W, 1.4, 0)
    # Grande verrière en arc sur la façade.
    for s in (-1, 1):
        t = (s * 13 - 3.2, s * 13 + 3.2, -23, -8)
        m.block(t, 4, "pierre_taille", roof="none")
        m.hip(t, 12, 4.4, SLATE, over=0.3)
        w = (min(s * 16.2, s * (x - 5)), max(s * 16.2, s * (x - 5)), -21, -11)
        m.block(w, 2, "pierre_taille", roof="hip", rise=2.6, roof_layer=SLATE)
        m.awning(w[0], w[1], -11, 3.9, (0.2, 0.32, 0.28), 2.2)
    f = (-8, 8, -10, -8.4)
    m.box((f[0] - 1, f[1] + 1, f[2], f[3]), -1, 13, ASHLAR, W, ZINC)
    n = 12
    arc = [(6.2 * math.cos(math.pi * k / n), 4.5 + 6.2 * math.sin(math.pi * k / n)) for k in range(n + 1)]
    m.poly([(a, f[3] + 0.04, b) for a, b in arc] + [(-6.2, f[3] + 0.04, 0.2), (6.2, f[3] + 0.04, 0.2)], PAINT, (0.1, 0.14, 0.17), (0, 1, 0))
    for a, b in zip(arc, arc[1:]):
        m.pipe((a[0], f[3] + 0.1, a[1]), (b[0], f[3] + 0.1, b[1]), 0.28, CONCRETE, CREAM, 4)
    for k in range(-4, 5):
        h = 4.5 + math.sqrt(max(0, 6.2 ** 2 - (1.4 * k) ** 2))
        m.box((1.4 * k - 0.06, 1.4 * k + 0.06, f[3], f[3] + 0.12), 0, h, PAINT, DARK, far=False)
    for z in (3.2, 5.8, 8.2):
        hw = 6.2 if z < 4.5 else math.sqrt(6.2 ** 2 - (z - 4.5) ** 2)
        m.box((-hw, hw, f[3], f[3] + 0.12), z, z + 0.14, PAINT, DARK, far=False)
    m.box((-4, 4, f[2], f[3] + 0.1), 13, 16.4, ASHLAR, W, ZINC)
    clock(m, 0, f[3] + 0.15, 14.7, 1.3)
    m.gable((-4.3, 4.3, f[2], f[3] + 0.3), 16.4, 1.6, ZINC, W, CONCRETE, CREAM, "y", 0.2)
    for k in range(3):
        m.door(-2.4 + 2.4 * k, f[3] + 0.12, 0, (0.6, 0.7, 0.75))
    # Halle des quais : les deux voies à quai du jeu, à 31 m de la façade et
    # 8,5 m l'une de l'autre (`sim_core::rail`).
    for yy in (-26.75, -35.25):
        rails(m, -x + 1, x - 1, yy)
    for p in ((-x + 3, x - 3, -33.25, -28.85), (-x + 3, x - 3, -24.65, -22.75)):
        m.box(p, -1, 0.65, PAVING, W)
        m.stripes((p[0], p[1], p[2], p[2] + 0.2), 50, 0.67, YELLOW)
    m.vault((-x + 8, x - 8, y + 1.6, -22), 6, 7, CURTAIN, (0.75, 0.82, 0.86), CURTAIN, W, "x", 12)
    for k in range(9):
        px = -x + 8 + (2 * x - 16) * k / 8
        mid, half = (y + 1.6 - 22) / 2, (-22 - y - 1.6) / 2
        a2 = [(mid + half * 1.01 * math.cos(math.pi * j / 12), 6 + 7.15 * math.sin(math.pi * j / 12)) for j in range(13)]
        for a, b in zip(a2, a2[1:]):
            m.pipe((px, *a), (px, *b), 0.16, tint=(0.2, 0.3, 0.28), n=4)
        for e in (y + 1.6, -22):
            m.box((px - 0.25, px + 0.25, e - 0.25, e + 0.25), -1, 6.2, PAINT, (0.2, 0.3, 0.28))
    m.badge(0, f[3] + 0.2, 11.1, 1.5, TRAIN)
    for s in (-1, 1):
        m.bed((s * 27 - 5, s * 27 + 5, -6, -3))
        m.trees += [(s * 18, -4), (s * (x - 3), -4), (s * 10.5, -4)]
        for k in range(2):
            m.lamp(s * 7, -2 - 3 * k)
    for k in range(3):
        m.vehicle(20 + 5.2 * k, -1.5, "car", YELLOW, "x", BLACK)


def parking_hall():
    m, x, y = service("parking_hall", 5, 4, "a")
    r = (-x + 2, x - 2, y + 2, -4)
    lv = 5
    for k in range(lv):
        z = 3.0 * (k + 1)
        m.box(r, z - 0.3, z, CONCRETE, (0.82, 0.81, 0.78), ASPHALT, W, bottom=True)
        for a, b, o in (((r[0], r[3]), (r[1], r[3]), (0, 1)), ((r[0], r[2]), (r[1], r[2]), (0, -1)), ((r[0], r[2]), (r[0], r[3]), (-1, 0)), ((r[1], r[2]), (r[1], r[3]), (1, 0))):
            m.wall(a, b, z - 0.3, z + 0.95, CONCRETE, (0.9, 0.89, 0.86), out=o, snap=False)
            m.wall(a, b, z, z + 0.95, CONCRETE, (0.7, 0.69, 0.67), out=(-o[0], -o[1]), far=False, snap=False)
    i = (r[0] + 2.5, r[1] - 2.5, r[2] + 2.5, r[3] - 2.5)
    m.walls(i, -1, 3.0 * lv, PAINT, tint=(0.16, 0.17, 0.18))
    nx = 7
    for k in range(nx):
        px = r[0] + 0.3 + (r[1] - r[0] - 0.6) * k / (nx - 1)
        for py in (r[2] + 0.3, r[3] - 0.3):
            m.box((px - 0.25, px + 0.25, py - 0.25, py + 0.25), -1, 3.0 * lv, CONCRETE, (0.85, 0.84, 0.81))
    # Lames verticales colorées.
    for k in range(34):
        px = r[0] + 10 + (r[1] - r[0] - 10.5) * k / 33
        m.box((px - 0.06, px + 0.06, r[3] + 0.05, r[3] + 0.4), 3.2, 15.6, PAINT, [(0.1, 0.4, 0.55), (0.2, 0.55, 0.6), (0.85, 0.86, 0.84)][k % 3], far=False)
    s = (r[0], r[0] + 5, r[3] - 3, r[3] + 0.8)
    m.walls(s, 0, 18.5, CURTAIN)
    m.flat(s, 18.5, 0.4, units=False)
    xs = m.stalls(r[0] + 8, r[1] - 3, r[2] + 1.5 - 0.0)
    for k, c in enumerate(xs):
        z = 15.0
        m.top((c - 1.3, c - 1.2, r[3] - 6, r[3] - 1), z + 0.03, PAINT, WHITE, False)
        if k % 3 != 1:
            col = [RED, BLUE, WHITE, DARK, STEEL][k % 5]
            m.box((c - 0.9, c + 0.9, r[3] - 5.6, r[3] - 1.3), z + 0.3, z + 0.95, PAINT, col, far=False)
            m.box((c - 0.8, c + 0.8, r[3] - 4.9, r[3] - 2.4), z + 0.95, z + 1.45, PAINT, (0.09, 0.11, 0.13), ttint=col, far=False)
    for px in (6, 13):
        m.box((px - 2, px + 2, r[3] - 0.1, r[3] + 0.15), 0, 2.5, PAINT, (0.04, 0.04, 0.05), far=False)
    m.barrier(3.6, -2.6, 3.6)
    m.barrier(10.6, -2.6, 3.6)
    m.badge(r[0] + 2.5, r[3] + 0.95, 14.6, 2.4, CAR)
    m.bed((-x + 1.5, -x + 7, -2.6, -1.2))


def automated_parking():
    m, x, y = service("automated_parking", 2, 3, "b")
    r = (-x + 1, x - 1, y + 3, -5)
    m.plinth(r)
    m.walls(r, 0, 4.5, CONCRETE, tint=(0.5, 0.52, 0.55))
    m.walls(r, 4.5, 28, SANDWICH, tint=(0.86, 0.9, 0.93))
    for k in range(7):
        z = 5.5 + 3.1 * k
        for s in (-1, 1):
            m.box((s * 3.3 - 2.6, s * 3.3 + 2.6, r[3], r[3] + 0.12), z, z + 2.3, PAINT, (0.1, 0.13, 0.15), far=False)
            if (k * 3 + (s > 0)) % 4:
                col = m.rng.choice([RED, BLUE, WHITE, STEEL, YELLOW])
                m.box((s * 3.3 - 0.9, s * 3.3 + 0.9, r[3] + 0.12, r[3] + 0.2), z + 0.3, z + 0.9, PAINT, col, far=False)
                m.box((s * 3.3 - 0.7, s * 3.3 + 0.7, r[3] + 0.12, r[3] + 0.18), z + 0.9, z + 1.4, PAINT, (0.5, 0.6, 0.66), far=False)
    m.box((-0.5, 0.5, r[3], r[3] + 0.4), 4.5, 29, PAINT, (0.1, 0.4, 0.55))
    m.flat(r, 28, 0.6)
    m.bay_door(0, -5, 5, 3.2, (0.1, 0.4, 0.55))
    m.badge(0, -4.5, 25.5, 2.4, CAR)
    m.stripes((-2.5, 2.5, -4.8, -0.4), 1, -0.1, (0.75, 0.62, 0.1))
    m.lathe(0, -2.4, [(2.2, -0.5), (2.2, -0.06)], PAINT, (0.4, 0.42, 0.44), 20, 8)


# ------------------------------------------------------------ voirie

def road_maintenance():
    m, x, y = service("road_maintenance", 5, 4, "a")
    h = (-x + 2, x - 14, y + 3, y + 14)
    m.hall(h, 6.5, SANDWICH, (0.95, 0.85, 0.7), "gable", 2.0, stripe=ORANGE)
    for k in range(4):
        m.bay_door(h[0] + 3.2 + 5.8 * k, h[3], 4.2, 4.6, (0.75, 0.4, 0.1))
    m.badge(-6, h[3] + 0.1, 5.1, 1.2, CONE)
    o = (x - 13, x - 8, y + 4, y + 14)
    m.block(o, 2, "bureaux")
    # Dôme à sel.
    m.lathe(x - 6, -8.5, [(4.6, -1), (4.6, 1.6)], CONCRETE, W, 20, 8, False)
    m.lathe(x - 6, -8.5, [(4.8, 1.6), (3.6, 4.2), (1.6, 6.2), (0.0, 7.0)], SHINGLE, (0.7, 0.72, 0.75), 20, 8)
    m.box((x - 7.8, x - 4.2, -5, -3.6), -0.5, 3, PAINT, DARK, far=False)
    for k in range(3):
        m.vehicle(-x + 5 + 5 * k, -8, "truck", ORANGE, "y", WHITE)
    for k in range(4):
        m.lathe(-x + 20 + 1.6 * k, -3, [(0.5, -0.4), (0.14, 0.8)], PAINT, ORANGE, 8, 4)
    for k in range(3):
        m.lathe(x - 4, y + 4 + 3.4 * k, [(1.5, -0.5), (0.8, 0.8), (0, 1.2)], GRAVEL, [(0.5, 0.5, 0.5), (0.8, 0.7, 0.5), (0.2, 0.2, 0.2)][k], 10, 5)
    m.wire([(-x + 0.6, -0.8), (-x + 0.6, y + 0.8), (x - 0.6, y + 0.8), (x - 0.6, -0.8)], 2)
    m.trees += [(-x + 2, -2)]


def park_maintenance():
    m, x, y = service("park_maintenance", 4, 4, "g")
    h = (-x + 2, 3, y + 3, y + 13)
    m.hall(h, 5, CEDAR, W, "gable", 2.4, base=True, roof_layer=SHINGLE)
    for k in range(3):
        m.bay_door(h[0] + 2.9 + 5.4 * k, h[3], 3.8, 3.6, GREEN)
    m.badge(-5, h[3] + 0.1, 3.95, 1.0, TREE)
    # Serre.
    g = (6, x - 2, y + 3, -10)
    m.box(g, -1, 0.8, BRICK, (0.92, 0.86, 0.82))
    m.walls(g, 0.8, 3, CURTAIN, tint=(0.85, 0.95, 0.9), base=0.8)
    m.gable(g, 3, 2.4, CURTAIN, (0.85, 0.95, 0.9), CURTAIN, (0.85, 0.95, 0.9), "y", 0.1)
    for k in range(4):
        m.bed((-x + 2 + 3.2 * k, -x + 4.6 + 3.2 * k, -9, -4.5))
    m.vehicle(1, -8.5, "van", GREEN, "y", WHITE)
    m.lathe(8, -5, [(1.6, -0.5), (0.8, 0.8), (0, 1.2)], GRAVEL, (0.36, 0.27, 0.2), 10, 5)
    m.lathe(11.5, -5, [(1.5, -0.5), (0.8, 0.7), (0, 1.1)], GRAVEL, (0.6, 0.45, 0.3), 10, 5)
    m.trees += [(-x + 2, -2), (-x + 6, -2), (-x + 10, -2), (x - 2, -2)]
    m.hedge(-x + 0.4, -x + 1.2, y + 1, -1)


# -------------------------------------------------------------- parcs

def playset(m, x, y):
    """Structure de jeux : tour, toboggan, balançoire."""
    for sx in (-1, 1):
        for sy in (-1, 1):
            m.box((x + sx * 0.9 - 0.08, x + sx * 0.9 + 0.08, y + sy * 0.9 - 0.08, y + sy * 0.9 + 0.08), -0.5, 3.4, PAINT, YELLOW, far=False)
    m.box((x - 1, x + 1, y - 1, y + 1), 1.4, 1.5, CEDAR, (0.8, 0.6, 0.4), far=False, bottom=True)
    m.hip((x - 1, x + 1, y - 1, y + 1), 3.4, 1.1, PAINT, RED, over=0.2)
    for s in (1, -1):
        m.poly([(x + 1, y - 0.35, 1.5), (x + 1, y + 0.35, 1.5), (x + 3.4, y + 0.35, -0.05), (x + 3.4, y - 0.35, -0.05)], PAINT, BLUE, (0.5 * s, 0, s), False)
    for e in (-0.35, 0.35):
        m.pipe((x + 1, y + e, 1.75), (x + 3.4, y + e, 0.2), 0.06, tint=BLUE, n=4)
    for k in range(5):
        m.pipe((x - 1.0 - 0.15 * (4 - k), y - 0.4, 0.1 + 0.3 * k), (x - 1.0 - 0.15 * (4 - k), y + 0.4, 0.1 + 0.3 * k), 0.04, tint=RED, n=4)


def swing(m, x, y):
    for sx in (-2, 2):
        for sy in (-0.9, 0.9):
            m.pipe((x + sx, y + sy, -0.4), (x + sx, y, 2.6), 0.07, tint=RED, n=5)
    m.pipe((x - 2, y, 2.6), (x + 2, y, 2.6), 0.07, tint=RED, n=5)
    for s in (-0.9, 0.9):
        for e in (-0.25, 0.25):
            m.pipe((x + s + e, y, 2.6), (x + s + e, y, 0.45), 0.02, tint=DARK, n=3)
        m.box((x + s - 0.3, x + s + 0.3, y - 0.14, y + 0.14), 0.38, 0.45, PAINT, BLACK, far=False, bottom=True)


def hoop(m, x, y, s):
    """Panier de basket, tourné vers +X si s > 0."""
    m.pipe((x - s * 0.8, y, -0.5), (x - s * 0.8, y, 3.2), 0.1, tint=DARK)
    m.pipe((x - s * 0.8, y, 3.2), (x, y, 3.4), 0.07, tint=DARK)
    m.box((x - 0.04, x + 0.04, y - 0.9, y + 0.9), 2.9, 4.0, PAINT, WHITE, far=False, bottom=True)
    ring = [(x + s * 0.3 + 0.25 * math.cos(k * math.pi / 4), y + 0.25 * math.sin(k * math.pi / 4), 3.05) for k in range(8)]
    for a, b in zip(ring, ring[1:] + ring[:1]):
        m.pipe(a, b, 0.025, tint=ORANGE, n=3)


def clock(m, x, y, z, r):
    ring = lambda rad, dy: [(x + rad * math.cos(2 * math.pi * k / 20), y + dy, z + rad * math.sin(2 * math.pi * k / 20)) for k in range(20)]
    m.poly(ring(r, 0.06), PAINT, DARK, (0, 1, 0), False)
    m.poly(ring(r * 0.88, 0.09), PAINT, (0.96, 0.95, 0.9), (0, 1, 0), False)
    for k in range(12):
        a = k * math.pi / 6
        p, q = (x + r * 0.7 * math.cos(a), z + r * 0.7 * math.sin(a)), (x + r * 0.82 * math.cos(a), z + r * 0.82 * math.sin(a))
        m.pipe((p[0], y + 0.1, p[1]), (q[0], y + 0.1, q[1]), 0.04, tint=BLACK, n=3)
    for a, l in ((2.2, 0.5), (0.9, 0.72)):
        m.pipe((x, y + 0.11, z), (x + r * l * math.cos(a), y + 0.11, z + r * l * math.sin(a)), 0.05, tint=BLACK, n=3)


def fountain(m, x, y, r):
    m.lathe(x, y, [(r, -0.8), (r, 0.5), (r + 0.1, 0.55), (r + 0.1, 0.65), (r - 0.3, 0.65)], CONCRETE, (0.88, 0.86, 0.82), 20, 8, False)
    for n, far in ((20, False), (8, "only")):
        m.poly([(x + (r - 0.25) * math.cos(2 * math.pi * k / n), y + (r - 0.25) * math.sin(2 * math.pi * k / n), 0.45) for k in range(n)], PAINT, (0.2, 0.52, 0.6), (0, 0, 1), far)
    m.lathe(x, y, [(0.5, 0.3), (0.25, 0.8), (0.25, 1.3), (1.1, 1.7), (1.15, 1.85), (0.9, 1.8)], CONCRETE, (0.88, 0.86, 0.82), 14, 5)
    m.lathe(x, y, [(0.12, 1.8), (0.1, 2.5), (0.0, 3.1)], PAINT, (0.85, 0.92, 0.95), 8, 4, False)


def gazebo(m, x, y, r):
    m.lathe(x, y, [(r, -0.8), (r, 0.5)], CONCRETE, (0.88, 0.86, 0.82), 8, 8)
    for k in range(8):
        a = k * math.pi / 4
        px, py = x + (r - 0.3) * math.cos(a), y + (r - 0.3) * math.sin(a)
        m.box((px - 0.1, px + 0.1, py - 0.1, py + 0.1), 0.5, 3.4, PAINT, WHITE, far=False)
        b = a + math.pi / 4
        q = (x + (r - 0.3) * math.cos(b), y + (r - 0.3) * math.sin(b))
        if k != 1:
            for z in (0.75, 1.3):
                m.pipe((px, py, z), (*q, z), 0.05, tint=WHITE, n=4)
        m.pipe((px, py, 3.4), (*q, 3.4), 0.12, tint=WHITE, n=4)
    m.lathe(x, y, [(r + 0.4, 3.4), (r * 0.5, 4.7), (0.5, 5.2), (0.5, 5.6), (0.0, 6.2)], ZINC, (0.6, 0.82, 0.74), 8, 8)
    m.poly([(x + (r + 0.4) * math.cos(k * math.pi / 4), y + (r + 0.4) * math.sin(k * math.pi / 4), 3.4) for k in range(8)], CEDAR, W, (0, 0, -1), False)


def small_park():
    m, x, y = service("small_park", 3, 3, "l")
    m.path(-1.5, 1.5, y + 1, 0)
    m.path(-x + 1, x - 1, -13.5, -10.5)
    m.lathe(0, -12, [(4.6, -0.5), (4.6, -0.1)], PAVING, W, 20, 8)
    fountain(m, 0, -12, 2.2)
    for sx in (-1, 1):
        for sy in (-6, -18):
            m.bed((sx * 3.6 - 1.2, sx * 3.6 + 1.2, sy - 1.2, sy + 1.2))
            m.trees += [(sx * 8.5, sy), (sx * 5.8, sy + (3.2 if sy < -10 else -0)), (sx * 9.5, sy - 4)]
        m.bench(sx * 2.4, -8.5, "y")
        m.bench(sx * 2.4, -15.5, "y")
        m.lamp(sx * 2.4, -2)
        m.lamp(sx * 2.4, y + 3)
        m.hedge(min(sx * 2, sx * (x - 0.5)), max(sx * 2, sx * (x - 0.5)), -0.9, -0.3, 0.9)


def city_park():
    m, x, y = service("city_park", 6, 6, "l")
    # Étang, kiosque, allées, parterres.
    n = 24
    pond = [((13 + 2.0 * math.sin(3 * t)) * math.cos(t) * 0.9 - 6, -32 + (9 + 1.5 * math.cos(2 * t)) * math.sin(t)) for t in [2 * math.pi * k / n for k in range(n)]]
    m.poly([(px, py, -0.02) for px, py in pond], PAINT, (0.16, 0.42, 0.46), (0, 0, 1))
    for a, b in zip(pond, pond[1:] + pond[:1]):
        m.pipe((*a, -0.05), (*b, -0.05), 0.28, STONE, (0.8, 0.78, 0.74), 4)
    m.path(-2, 2, -20, 0)
    m.path(-x + 2, x - 2, -20, -17)
    m.path(x - 10, x - 7, y + 2, -17)
    m.path(-x + 2, -x + 5, y + 2, -17)
    m.path(-x + 5, x - 10, y + 2, y + 4.5)
    gazebo(m, x - 8.5, -27, 3.2)
    m.lathe(0, -10, [(5, -0.5), (5, -0.09)], PAVING, W, 24, 8)
    fountain(m, 0, -10, 2.8)
    m.box((-18, -8, -34.5, -33), 0.35, 0.55, CEDAR, (0.8, 0.62, 0.45), far=False, bottom=True)
    for sx in (-1, 1):
        for k in range(3):
            m.bed((sx * 11 - 5, sx * 11 + 5, -5 - 4.2 * k, -3.4 - 4.2 * k))
        m.bench(sx * 5.8, -10, "y")
        for k in range(4):
            m.lamp(sx * 2.8, -2 - 5 * k if k < 2 else -15)
            m.trees += [(sx * (x - 2.5), -4 - 5 * k), (sx * (x - 2.2), -28 - 5 * k)]
        m.trees += [(sx * 18.5, -4), (sx * 18, -14), (sx * 7, y + 6.5), (sx * 12, y + 6.5)]
    m.trees += [(11, -23), (10.5, -33), (11, -40), (-1, -22.5), (-12, -22), (2, y + 7)]
    for k in range(3):
        m.bench(-12 + 6 * k, -21.2)


def playground():
    m, x, y = service("playground", 3, 3, "l")
    m.lathe(0, -12, [(8.5, -0.5), (8.5, -0.1)], PAINT, (0.7, 0.34, 0.22), 24, 10)
    m.lathe(3, -13, [(3.6, -0.4), (3.6, -0.07)], PAINT, (0.16, 0.4, 0.55), 20, 8)
    playset(m, -3, -14)
    swing(m, 2.5, -8)
    m.lathe(4.5, -14.5, [(1.4, 0.35), (1.4, 0.5)], PAINT, YELLOW, 14, 6)
    for a in range(4):
        m.pipe((4.5 + math.cos(a * math.pi / 2), -14.5 + math.sin(a * math.pi / 2), 0.5), (4.5 + math.cos(a * math.pi / 2), -14.5 + math.sin(a * math.pi / 2), 1.2), 0.04, tint=RED, n=4)
    # Bac à sable, cheval à ressort.
    m.box((-7, -3, -8.5, -5), -0.5, 0.15, CEDAR, (0.8, 0.62, 0.45), far=False)
    m.top((-6.8, -3.2, -8.3, -5.2), 0.17, GRAVEL, (1.0, 0.88, 0.62), False)
    m.pipe((-1, -6, -0.1), (-1, -6, 0.5), 0.12, tint=DARK)
    m.box((-1.6, -0.4, -6.2, -5.8), 0.5, 0.9, PAINT, GREEN, far=False, bottom=True)
    m.path(-1.5, 1.5, -4, 0)
    m.wire([(1.8, -0.8), (x - 0.8, -0.8), (x - 0.8, y + 0.8), (-x + 0.8, y + 0.8), (-x + 0.8, -0.8), (-1.8, -0.8)], 1.1, (0.2, 0.45, 0.3), 2.4)
    for s in (-1, 1):
        m.bench(s * 5, -2.2)
        m.trees += [(s * 10, -3), (s * 10, y + 3), (s * 10, -14 if s < 0 else -20)]


def dog_park():
    m, x, y = service("dog_park", 4, 3, "l")
    m.path(-1.2, 1.2, -5, 0, GRAVEL)
    m.lathe(0, -8, [(3.6, -0.5), (3.6, -0.1)], GRAVEL, W, 18, 8)
    # Agility : haies, tunnel, passerelle.
    for k in range(4):
        hx = -12 + 3 * k
        for s in (-0.8, 0.8):
            m.box((hx + s - 0.06, hx + s + 0.06, -15.06, -14.94), -0.4, 1.0, PAINT, WHITE, far=False)
        m.pipe((hx - 0.8, -15, 0.5), (hx + 0.8, -15, 0.5), 0.05, tint=[RED, BLUE, YELLOW, GREEN][k], n=4)
    m.hcyl(3, 8, -17, 0.4, 0.6, PAINT, BLUE, 12, far=True)
    m.box((4.5, 8.5, -11.4, -10.6), 0.8, 0.9, CEDAR, (0.8, 0.5, 0.3), far=False, bottom=True)
    for s, e in ((4.5, 2.0), (8.5, 11)):
        for q in (1, -1):
            m.poly([(s, -11.4, 0.9), (s, -10.6, 0.9), (e, -10.6, -0.1), (e, -11.4, -0.1)], CEDAR, (0.8, 0.5, 0.3), (q * (0.4 if e > s else -0.4), 0, q), False)
    for k in range(5):
        m.box((-10 + 0.9 * k, -9.9 + 0.9 * k, -19.05, -18.95), -0.4, 1.0, PAINT, RED if k % 2 else WHITE, far=False)
    m.lathe(-8, -8, [(0.9, -0.4), (0.9, 0.35)], CONCRETE, W, 12, 5)
    m.box((-0.5, 0.5, -8.3, -7.7), -0.4, 1.0, PAINT, GREEN, far=False)
    m.sign(0, -7.68, 0.1, 0.8, 12)
    m.wire([(1.5, -0.8), (x - 0.8, -0.8), (x - 0.8, y + 0.8), (-x + 0.8, y + 0.8), (-x + 0.8, -0.8), (-1.5, -0.8)], 1.3, (0.25, 0.28, 0.3), 2.6)
    for s in (-1, 1):
        m.bench(s * 4, -4)
        m.trees += [(s * 13, -4), (s * 13.5, y + 3), (s * 8, -3.4)]


def skate_park():
    m, x, y = service("skate_park", 4, 3, "b")
    m.ground((-x + 1, x - 1, y + 1, -3), CONCRETE, (0.88, 0.87, 0.85))
    def quarter(x0, x1, yb, s, h):
        n = 6
        pts = [(yb - s * 1.2 * h * (1 - k / n), h * (1 - math.sqrt(max(0.0, 1 - (k / n) ** 2))) - 0.1) for k in range(n + 1)]
        for a, b in zip(pts, pts[1:]):
            m.poly([(x0, *a), (x1, *a), (x1, *b), (x0, *b)], CONCRETE, (0.8, 0.8, 0.8), (0, -s, 1))
        m.box((x0, x1, min(yb, yb + s), max(yb, yb + s)), -0.8, h - 0.1, CONCRETE, (0.76, 0.76, 0.76))
        m.pipe((x0, yb, h - 0.08), (x1, yb, h - 0.08), 0.06, tint=STEEL, n=5)
        for xx, o in ((x0, -1), (x1, 1)):
            m.poly([(xx, *p) for p in pts] + [(xx, yb, -0.4), (xx, pts[0][0], -0.4)], CONCRETE, (0.7, 0.7, 0.7), (o, 0, 0), False)
        for q in (x0 + 0.3, x1 - 0.3):
            m.pipe((q, yb + s * 0.9, h), (q, yb + s * 0.9, h + 1), 0.04, tint=STEEL, n=3)
        m.pipe((x0 + 0.3, yb + s * 0.9, h + 1), (x1 - 0.3, yb + s * 0.9, h + 1), 0.04, tint=STEEL, n=3)
    quarter(-x + 2, -2, y + 3, -1, 2.2)
    quarter(1, x - 2, y + 3, -1, 1.6)
    # Table, rampes et bloc.
    m.box((-4, 2, -14, -10), -0.5, 0.9, CONCRETE, (0.6, 0.68, 0.72))
    for s, e in ((-4, -7), (2, 5)):
        m.poly([(s, -14, 0.9), (s, -10, 0.9), (e, -10, -0.1), (e, -14, -0.1)], CONCRETE, (0.72, 0.76, 0.78), (-1 if e < s else 1, 0, 2))
        for yy, o in ((-14, -1), (-10, 1)):
            m.poly([(s, yy, 0.9), (e, yy, -0.1), (s, yy, -0.1)], CONCRETE, (0.66, 0.7, 0.72), (0, o, 0), False)
    m.pipe((6, -8, 0.5), (12, -8, 0.5), 0.06, tint=RED, n=5)
    for q in (6.5, 9, 11.5):
        m.pipe((q, -8, -0.3), (q, -8, 0.5), 0.05, tint=RED, n=4)
    m.box((-13, -8, -9, -7.8), -0.5, 0.5, CONCRETE, (0.8, 0.5, 0.35), far=False)
    for k in range(7):
        m.top((-x + 2.5 + 4 * k, -x + 4.5 + 4 * k, -6 - (k % 3), -5 - (k % 3)), -0.1, PAINT, [RED, YELLOW, BLUE, (0.5, 0.2, 0.5), GREEN, ORANGE, (0.1, 0.5, 0.5)][k], False)
    m.lawn((-x + 1, x - 1, -3, -0.4))
    for s in (-1, 1):
        m.lamp(s * 13, -4, 6)
        m.trees += [(s * 8, -1.7), (s * 13.5, -1.7)]
        m.bench(s * 4, -2.4)


def sports_park():
    m, x, y = service("sports_park", 8, 7, "l")
    f = (-x + 4, x - 14, y + 4, -22)
    n = 8
    for k in range(n):
        a = f[0] + (f[1] - f[0]) * k / n
        m.top((a, a + (f[1] - f[0]) / n, f[2], f[3]), -0.12, LAWN, (0.58, 0.82, 0.5) if k % 2 else (0.48, 0.7, 0.42))
    e = 0.12
    cx, cy = (f[0] + f[1]) / 2, (f[2] + f[3]) / 2
    for q in ((f[0], f[1], f[2], f[2] + e), (f[0], f[1], f[3] - e, f[3]), (f[0], f[0] + e, f[2], f[3]), (f[1] - e, f[1], f[2], f[3]), (cx - e / 2, cx + e / 2, f[2], f[3])):
        m.top(q, -0.1, PAINT, WHITE, False)
    ring = [(cx + 4.5 * math.cos(k * math.pi / 12), cy + 4.5 * math.sin(k * math.pi / 12)) for k in range(25)]
    for a, b in zip(ring, ring[1:]):
        m.pipe((*a, -0.1), (*b, -0.1), 0.05, tint=WHITE, n=3)
    for s, gx in ((1, f[0]), (-1, f[1])):
        for q in ((gx, gx + s * 7, cy - 8, cy - 8 + e), (gx, gx + s * 7, cy + 8 - e, cy + 8), (gx + s * 7, gx + s * (7 - e), cy - 8, cy + 8)):
            m.top((min(q[0], q[1]), max(q[0], q[1]), q[2], q[3]), -0.1, PAINT, WHITE, False)
        for yy in (cy - 3, cy + 3):
            m.pipe((gx, yy, -0.4), (gx, yy, 2.4), 0.07, tint=WHITE, n=5)
            m.pipe((gx, yy, 2.4), (gx - s * 1.4, yy, -0.1), 0.04, tint=WHITE, n=3)
        m.pipe((gx, cy - 3, 2.4), (gx, cy + 3, 2.4), 0.07, tint=WHITE, n=5)
    # Tribune couverte.
    t = (cx - 14, cx + 14, -21, -15)
    for k in range(5):
        m.box((t[0], t[1], -20.5 + 1.0 * k, -15), -0.8, 0.5 + 0.55 * k, CONCRETE, (0.8, 0.79, 0.77), far=k in (0, 4))
        for q in range(14):
            m.box((t[0] + 0.3 + 2 * q, t[0] + 1.9 + 2 * q, -20.1 + 1.0 * k, -19.7 + 1.0 * k), 0.5 + 0.55 * k, 0.85 + 0.55 * k, PAINT, BLUE if (q // 5) % 2 else WHITE, far=False)
    m.box((t[0], t[1], -15.2, -15), -0.8, 6.0, BRICK, (0.95, 0.88, 0.84))
    q = [(t[0] - 0.5, -14.5, 6.0), (t[1] + 0.5, -14.5, 6.0), (t[1] + 0.5, -21.5, 7.2), (t[0] - 0.5, -21.5, 7.2)]
    m.poly(q, ZINC, W, (0, 0.2, 1))
    m.poly([(a, b, c - 0.15) for a, b, c in q], PAINT, (0.85, 0.85, 0.84), (0, -0.2, -1), False)
    for k in range(5):
        px = t[0] + 0.5 + (t[1] - t[0] - 1) * k / 4
        m.pipe((px, -15.3, 4), (px, -21, 6.95), 0.1, tint=DARK, n=4)
    # Courts et vestiaires.
    for k, col in enumerate(((0.13, 0.36, 0.3), (0.55, 0.26, 0.16))):
        c = (x - 11.5, x - 2.5, y + 4 + 19 * k, y + 21 + 19 * k)
        m.court(c, col)
        my = (c[2] + c[3]) / 2
        if k == 0:
            m.box((c[0] + 0.3, c[1] - 0.3, my - 0.04, my + 0.04), -0.1, 0.95, PAINT, (0.85, 0.86, 0.85), far=False)
            m.top((c[0] + 4.4, c[0] + 4.55, c[2] + 4, c[3] - 4), -0.085, PAINT, WHITE, False)
        else:
            m.top((c[0], c[1], my - 0.06, my + 0.06), -0.085, PAINT, WHITE, False)
            for yy, s in ((c[2] + 0.8, 1), (c[3] - 0.8, -1)):
                mid = (c[0] + c[1]) / 2
                m.pipe((mid, yy - s * 0.5, -0.5), (mid, yy - s * 0.5, 3.4), 0.1, tint=DARK)
                m.box((mid - 0.9, mid + 0.9, yy - 0.04, yy + 0.04), 2.9, 4.0, PAINT, WHITE, far=False, bottom=True)
        m.wire([(c[0] - 0.6, c[2] - 0.6), (c[1] + 0.6, c[2] - 0.6), (c[1] + 0.6, c[3] + 0.6), (c[0] - 0.6, c[3] + 0.6)], 3, (0.2, 0.4, 0.3))
    v = (-x + 4, -x + 18, -12, -5)
    m.block(v, 1, "brique", roof="flat")
    m.entrance(-x + 11, -5, 4.5, 3.0, 1.6, GREEN, TREE, 1.3)
    for px in (f[0] + 2, f[1] - 2):
        for py in (f[2] - 1.2, f[3] + 1.2):
            m.lattice(px, py, 0.9, 0.5, -0.6, 15, 6, STEEL, 0.06)
            m.box((px - 1.4, px + 1.4, py - 0.2, py + 0.2), 14.6, 16.2, LAMP, W, PAINT, DARK, far=False, bottom=True)
    m.path(-x + 18, x - 14, -13.5, -11, PAVING)
    m.path(-1.5, 1.5, -11, 0)
    m.trees_row(-x + 20, x - 2, -4, 7)
    m.trees_row(-x + 2, x - 2, y + 1.8, 8)


def quay(m, x, y, depth=8.0):
    """Arrière à quai : bord de pierre, mur qui plonge jusqu'à l'eau (le
    jeu le pose au-dessus du fleuve), bandeau jaune, bittes d'amarrage."""
    m.box((-x, x, y, y + 1.2), -depth, 0.15, ASHLAR, (0.78, 0.76, 0.72), far=True)
    m.top((-x + 0.5, x - 0.5, y + 0.25, y + 0.5), 0.16, PAINT, YELLOW, False)
    n = int(2 * x / 8)
    for k in range(n + 1):
        bx = -x + 2 + (2 * x - 4) * k / n
        m.cyl(bx, y + 0.6, 0.22, 0.15, 0.75, PAINT, (0.16, 0.17, 0.18), 8, far=False)
        m.cyl(bx, y + 0.6, 0.3, 0.75, 0.85, PAINT, (0.16, 0.17, 0.18), 8, far=False)


def ferry_port():
    m, x, y = service("ferry_port", 8, 5, "p")
    # Parvis : dépose des bus et taxis, places, abri.
    m.ground((-x + 1, x - 1, -11, -0.5), ASPHALT)
    m.parking(-x + 2, -x + 20, -0.6, 5.0)
    for k in range(3):
        m.vehicle(-x + 4.2 + 5.6 * k, -3.2, "car", [WHITE, (0.6, 0.12, 0.1), (0.2, 0.3, 0.5)][k])
    m.vehicle(10, -8.4, "bus", (0.12, 0.35, 0.6), "x")
    m.path(-x + 1, x - 1, -12.5, -11)
    # Gare maritime : halle vitrée sous une voûte, sur deux niveaux.
    t = (-x + 4, 12, -27, -12.5)
    m.plinth(t)
    m.walls(t, 0, 8.5, CURTAIN, tint=(0.78, 0.88, 0.92))
    m.box((t[0] - 0.1, t[1] + 0.1, t[2] - 0.1, t[3] + 0.1), 4.2, 4.6, CONCRETE, (0.9, 0.9, 0.88), far=False, bottom=True)
    m.vault((t[0] - 0.6, t[1] + 0.6, t[2] - 1.2, t[3] + 1.2), 8.5, 3.2, ZINC, (0.82, 0.86, 0.9), CURTAIN, (0.78, 0.88, 0.92), "x", 10)
    m.entrance(-6, t[3], 9, 3.6, 2.4, NAVY, WAVES, 1.8, 3)
    for k in range(5):
        m.box((t[0] + 2 + 7.2 * k - 0.15, t[0] + 2 + 7.2 * k + 0.15, t[3], t[3] + 0.2), 0, 8.5, PAINT, (0.9, 0.9, 0.9), far=False)
    # Billetterie et tour de l'horloge.
    b = (12, x - 3, -24, -14)
    m.block(b, 1, "enduit", roof="flat", tint=(0.96, 0.93, 0.86))
    m.box((x - 9, x - 4, -19, -14), 0, 15, PLASTER, (0.96, 0.93, 0.86))
    m.hip((x - 9, x - 4, -19, -14), 15, 2.4, ZINC)
    clock(m, x - 6.5, -13.9, 12.8, 1.2)
    m.totem(x - 2, -9.5, WAVES, 4.4, NAVY)
    # Passerelle couverte de la halle au quai.
    g = (-3, 3, y + 1.2, t[2])
    m.box((g[0], g[1], g[2], g[3]), 4.2, 4.5, CONCRETE, (0.88, 0.88, 0.86), bottom=True)
    m.walls(g, 4.5, 6.8, CURTAIN, tint=(0.78, 0.88, 0.92), far=False)
    m.top(g, 6.8, ZINC, (0.82, 0.86, 0.9))
    for py in (g[2] + 1, (g[2] + g[3]) / 2):
        for px in (g[0] + 0.5, g[1] - 0.5):
            m.cyl(px, py, 0.25, -1, 4.2, CONCRETE, (0.8, 0.8, 0.78), 8, far=False)
    # Terre-plein du quai : pavés, lampadaires, bancs.
    m.ground((-x + 1, x - 1, y + 1.2, t[2]), PAVING, (0.9, 0.88, 0.84))
    for k in range(4):
        lx = -x + 6 + (2 * x - 12) * k / 3
        m.lamp(lx, y + 6)
        m.bench(lx + 3, y + 4.5)
    quay(m, x, y)
    for k, c in enumerate((NAVY, WHITE, (0.1, 0.45, 0.5))):
        m.flag(-x + 3 + 2.4 * k, -11.5, c, 10)
    m.trees_row(-x + 2, -x + 18, -13.5, 3)


def marina():
    m, x, y = service("marina", 6, 4, "p")
    # Capitainerie en bois, vigie vitrée.
    c = (-x + 2, -x + 16, -17, -4)
    m.block(c, 2, "bardage", roof="gable", rise=2.4)
    v = (-x + 4, -x + 9, -12, -7)
    m.walls(v, 7.6, 10.2, CURTAIN, tint=(0.75, 0.86, 0.9))
    m.hip((v[0] - 0.4, v[1] + 0.4, v[2] - 0.4, v[3] + 0.4), 10.2, 1.4, ZINC)
    m.awning(c[0] + 1, c[1] - 1, -4, 3.0, (0.12, 0.3, 0.55), 1.6)
    m.flag(-x + 18, -3.5, (0.1, 0.3, 0.6), 11)
    m.flag(-x + 20, -3.5, WHITE, 11)
    # Parking et voitures avec remorques.
    m.ground((-x + 17, x - 1, -15, -0.5), ASPHALT)
    m.parking(-x + 18, x - 2, -0.6, 5.0)
    for k, col in enumerate((WHITE, (0.3, 0.32, 0.36), (0.55, 0.1, 0.1))):
        m.vehicle(-x + 20.2 + 5.4 * k, -3.2, "car", col)
    # Aire de carénage : coques sur ber.
    m.ground((-x + 1, x - 1, -24, -15), GRAVEL, (0.8, 0.78, 0.74))
    for k in range(4):
        hx = -x + 7 + k * 10.5
        m.box((hx - 0.8, hx + 0.8, -22.5, -16.5), -0.1, 1.0, PAINT, (0.25, 0.26, 0.28), far=False)
        hull = [(hx - 1.4, -22.9, 1.0), (hx + 1.4, -22.9, 1.0), (hx + 1.4, -16.1, 1.0), (hx - 1.4, -16.1, 1.0)]
        m.box((hx - 1.4, hx + 1.4, -22.9, -16.1), 1.0, 2.6, PAINT, [WHITE, (0.2, 0.3, 0.55), WHITE, (0.6, 0.15, 0.12)][k], far=False)
        m.box((hx - 0.9, hx + 0.9, -21.5, -18.5), 2.6, 3.4, PAINT, (0.9, 0.9, 0.88), far=False)
    # Cale de mise à l'eau au milieu du quai.
    m.ground((-x + 1, x - 1, y + 1.2, -24), PAVING, (0.88, 0.87, 0.84))
    quay(m, x, y, 6.0)
    # Elle descend vers l'arrière, sans dépasser la parcelle (le jeu pose
    # l'arrière au bord de l'eau).
    s = (6, 12, y + 0.1, y + 7)
    m.poly([(s[0], s[3], 0.17), (s[1], s[3], 0.17), (s[1], s[2], -2.5), (s[0], s[2], -2.5)], CONCRETE, (0.7, 0.7, 0.68), (0, 1, 1))
    # Pompe à carburant, grue à potence.
    m.box((-x + 3, -x + 5, y + 2, y + 3.5), 0, 2.4, PAINT, (0.9, 0.2, 0.15))
    # (La potence s'arrête au bord du quai : le modèle reste sur sa parcelle.)
    m.pipe((x - 6, y + 4.0, 0), (x - 6, y + 4.0, 6.0), 0.18, tint=YELLOW, n=6)
    m.pipe((x - 6, y + 4.0, 6.0), (x - 6, y - 0.4, 6.0), 0.14, tint=YELLOW, n=6)
    m.pipe((x - 6, y - 0.4, 6.0), (x - 6, y - 0.4, 3.0), 0.02, tint=DARK, n=3)
    for k in range(3):
        m.bench(-x + 22 + 5 * k, y + 3, "x")
    m.trees += [(-x + 2.2, -2.2), (x - 2.2, -17.5)]


def ferry_pier_props():
    """Embarcadère (lu à part par le jeu : pas un service).

    Repère : ponton flottant, X le long de la rive, Y vers la rive depuis le
    bord où accoste le ferry (Y = 0), pont du ponton à Z = 0 ; le jeu pose la
    passerelle de la rive au ponton."""
    m = Service("stop.ferry_pier")
    cat.MODELS.append(m)
    wood, float_tint = (0.62, 0.48, 0.34), (0.3, 0.32, 0.34)
    m.box((-9, 9, 0, 4.2), -0.9, -0.35, PAINT, float_tint, far=True, bottom=True)
    m.box((-9, 9, 0, 4.2), -0.35, 0.0, CEDAR, wood, far=True)
    m.top((-8.8, 8.8, 0.1, 0.3), 0.01, PAINT, YELLOW, False)
    glass_shelter(m, dx=-3.0)
    # Mât à drapeau « vague », bouée, bittes, garde-corps côté rive.
    m.box((3.6, 3.9, 1.2, 1.5), 0.0, 3.3, PAINT, (0.2, 0.22, 0.25), far=False)
    bus_flag(m, 3.75, 1.35, 2.55, size=0.7, icon=WAVES, frame=(0.1, 0.45, 0.5))
    m.box((6.0, 6.2, 3.4, 3.6), 0.0, 1.4, PAINT, (0.9, 0.9, 0.88), far=False)
    m.cyl(6.1, 3.45, 0.32, 0.9, 0.95, PAINT, ORANGE, 8, far=False)
    for bx in (-8.0, 8.0):
        m.cyl(bx, 0.5, 0.18, 0.0, 0.5, PAINT, (0.16, 0.17, 0.18), 8, far=False)
    for px in (-8.8, -4.6, 0.4, 2.6, 8.8):
        m.box((px - 0.04, px + 0.04, 4.1, 4.2), 0.0, 1.05, PAINT, (0.85, 0.86, 0.86), far=False)
    m.box((-8.8, -2.2, 4.1, 4.2), 1.0, 1.08, PAINT, (0.85, 0.86, 0.86), far=False)
    m.box((2.2, 8.8, 4.1, 4.2), 1.0, 1.08, PAINT, (0.85, 0.86, 0.86), far=False)


# ------------------------------------------------------------ aéroports
#
# Repère du jeu (`sim_core::air`) : la piste suit la rue, à l'arrière de la
# parcelle ; son axe est à `f` mètres du milieu de la parcelle vers l'avant,
# soit y = f - profondeur / 2 ici (façade en y = 0). Les avions sont dessinés
# par le jeu (`render/src/planes.rs`) ; les postes de stationnement et les
# voies de circulation ci-dessous sont les mêmes que les siens.

RUNWAY_TINT = (0.62, 0.63, 0.64)
TAXI_TINT = (0.7, 0.7, 0.7)
APRON_TINT = (0.86, 0.86, 0.84)
MOWN = (0.66, 0.8, 0.55)
MARK_YELLOW = (0.95, 0.75, 0.12)


def runway(m, half, y, hw, numbers=True, grass=False):
    """Piste le long de X, centrée en x = 0 : revêtement, bandes de seuil,
    axe, bords ; en herbe, des balises blanches."""
    if grass:
        m.ground((-half, half, y - hw, y + hw), LAWN, MOWN, -0.11)
        for k in range(int(2 * half / 30) + 1):
            x = -half + 30 * k
            for s in (-1, 1):
                m.box((x - 0.6, x + 0.6, y + s * hw - 0.3, y + s * hw + 0.3), -0.2, 0.25, PAINT, WHITE, far=False)
        for s in (-1, 1):
            m.top((s * half - s * 6 - 0.8, s * half - s * 6 + 0.8, y - hw + 1, y + hw - 1), -0.1, PAINT, WHITE, False)
        return
    m.ground((-half, half, y - hw, y + hw), ASPHALT, RUNWAY_TINT, -0.11)
    # Axe en tirets, bords.
    m.stripes((-half + 70, half - 70, y - 0.45, y + 0.45), int((2 * half - 140) / 50), -0.1, WHITE)
    for s in (-1, 1):
        m.top((-half + 4, half - 4, y + s * (hw - 1.2) - 0.45, y + s * (hw - 1.2) + 0.45), -0.1, PAINT, WHITE, False)
    # Seuils : bandes « piano », zone de toucher.
    bars = max(4, int(hw / 2.2))
    for end in (-1, 1):
        x0 = end * (half - 6)
        for k in range(bars):
            for side in (-1, 1):
                yy = y + side * (1.5 + (hw - 4) * (k + 0.5) / bars)
                m.top((min(x0, x0 - end * 30), max(x0, x0 - end * 30), yy - 0.9, yy + 0.9), -0.1, PAINT, WHITE, False)
        if numbers:
            for d in (150, 300):
                xa = end * (half - d)
                for side in (-1, 1):
                    m.top((min(xa, xa - end * 45), max(xa, xa - end * 45), y + side * hw * 0.45 - 2.5, y + side * hw * 0.45 + 2.5), -0.1, PAINT, WHITE, False)
    # Feux de bord, bas.
    for k in range(int(2 * half / 60) + 1):
        x = -half + 60 * k
        for s in (-1, 1):
            m.box((x - 0.3, x + 0.3, y + s * (hw + 1.5) - 0.3, y + s * (hw + 1.5) + 0.3), -0.2, 0.35, LAMP, W, far=False)


def taxiway(m, r, along="x"):
    """Voie de circulation, axe jaune."""
    m.ground(r, ASPHALT, TAXI_TINT, -0.115)
    x0, x1, y0, y1 = r
    if along == "x":
        c = (y0 + y1) / 2
        m.top((x0 + 2, x1 - 2, c - 0.25, c + 0.25), -0.105, PAINT, MARK_YELLOW, False)
    else:
        c = (x0 + x1) / 2
        m.top((c - 0.25, c + 0.25, y0 + 2, y1 - 2), -0.105, PAINT, MARK_YELLOW, False)


def stands(m, xs, y_nose, depth, width):
    """Postes de stationnement : ligne d'entrée jaune, cadre."""
    for x in xs:
        m.top((x - 0.3, x + 0.3, y_nose - depth, y_nose), -0.1, PAINT, MARK_YELLOW, False)
        m.top((x - width / 2, x + width / 2, y_nose - 0.3, y_nose + 0.3), -0.1, PAINT, MARK_YELLOW, False)
        for s in (-1, 1):
            m.top((x + s * width / 2 - 0.2, x + s * width / 2 + 0.2, y_nose - depth, y_nose), -0.1, PAINT, WHITE, False)


def control_tower(m, x, y, h, r=3.2):
    """Tour de contrôle : fût, vigie vitrée en débord, toit, antennes."""
    m.cyl(x, y, r, 0, h, CONCRETE, (0.88, 0.88, 0.86), 12)
    m.cyl(x, y, r * 1.9, h, h + 0.8, PAINT, (0.9, 0.9, 0.9), 12)
    m.cyl(x, y, r * 1.8, h + 0.8, h + 4.2, CURTAIN, (0.6, 0.78, 0.86), 12)
    m.cyl(x, y, r * 2.05, h + 4.2, h + 4.9, PAINT, (0.25, 0.27, 0.3), 12)
    m.cyl(x, y, 0.12, h + 4.9, h + 9.0, PAINT, WHITE, 5, far=False)
    m.box((x - 0.9, x + 0.9, y - 0.12, y + 0.12), h + 7.8, h + 8.0, PAINT, WHITE, far=False, bottom=True)


def hangar(m, r, h, door=(0.82, 0.84, 0.86), roof=(0.72, 0.75, 0.78), facing=1):
    """Hangar à voûte, grande porte vers l'avion (`facing` : +1 vers la
    rue, -1 vers les pistes)."""
    x0, x1, y0, y1 = r
    m.walls(r, 0, h, SANDWICH, tint=(0.9, 0.9, 0.88))
    m.vault(r, h, (x1 - x0) * 0.12, ZINC, roof, SANDWICH, (0.9, 0.9, 0.88), axis="y")
    y = y1 if facing > 0 else y0
    m.box((x0 + 2, x1 - 2, y - 0.05 * facing, y + 0.15 * facing) if facing > 0 else (x0 + 2, x1 - 2, y - 0.15, y + 0.05), 0, h - 1.0, PAINT, door, far=False)
    for k in range(1, 6):
        xx = x0 + 2 + (x1 - x0 - 4) * k / 6
        yy = y + 0.2 * facing
        m.box((xx - 0.12, xx + 0.12, min(yy, yy + 0.1 * facing), max(yy, yy + 0.1 * facing)), 0, h - 1.0, PAINT, (0.6, 0.62, 0.64), far=False)


def windsock(m, x, y):
    m.cyl(x, y, 0.1, 0, 6.5, PAINT, (0.9, 0.9, 0.9), 5, far=False)
    for k in range(4):
        x0 = x + 0.1 + 0.9 * k
        r0, r1 = 0.55 - 0.08 * k, 0.47 - 0.08 * k
        m.box((x0, x0 + 0.9, y - r0, y + r0), 6.0 - r0, 6.0 + r0 - 0.04 * k, PAINT, ORANGE if k % 2 == 0 else WHITE, far=False)


def terminal(m, r, h, canopy=True, roof_rise=2.4):
    """Aérogare : façades vitrées, auvent de dépose, toit en vague."""
    x0, x1, y0, y1 = r
    m.walls(r, 0, h, CURTAIN, tint=(0.72, 0.84, 0.9))
    m.box((x0 - 0.2, x1 + 0.2, y0 - 0.2, y1 + 0.2), h * 0.48, h * 0.48 + 0.7, CONCRETE, (0.92, 0.92, 0.9), far=False)
    m.vault((x0 - 2.5, x1 + 2.5, y0 - 2.5, y1 + 2.5), h, roof_rise, ZINC, (0.86, 0.88, 0.9), CURTAIN, (0.72, 0.84, 0.9), "x", 10)
    if canopy:
        m.box((x0 + 6, x1 - 6, y1, y1 + 7), 4.6, 5.1, PAINT, (0.9, 0.9, 0.92), bottom=True)
        n = max(2, int((x1 - x0 - 12) / 12))
        for k in range(n + 1):
            xx = x0 + 6 + (x1 - x0 - 12) * k / n
            m.cyl(xx, y1 + 6.4, 0.18, 0, 4.6, PAINT, (0.85, 0.86, 0.88), 6, far=False)


def jet_bridge(m, x, y_terminal, y_plane, z=4.2):
    """Passerelle télescopique du terminal à la porte avant de l'avion."""
    m.box((x - 1.5, x + 1.5, y_plane, y_terminal), z, z + 2.8, SANDWICH, (0.78, 0.8, 0.82), bottom=True)
    m.box((x - 0.5, x + 0.5, y_plane + 1.5, y_plane + 2.5), -0.3, z, PAINT, (0.5, 0.52, 0.55), far=False)
    m.box((x - 1.6, x + 1.6, y_plane - 2.2, y_plane), z - 0.1, z + 3.0, SANDWICH, (0.7, 0.72, 0.75), bottom=True)


def airfield():
    m, x, y = service("airfield", 40, 12, "g")
    m.lawn((-x, x, y, 0))
    runway(m, 130, -70, 9, grass=True)
    # Voie en herbe tondue vers les hangars, aire en béton.
    m.ground((-96, -84, -61, -46), LAWN, MOWN, -0.115)
    m.ground((54, 66, -61, -52), LAWN, MOWN, -0.115)
    m.ground((-140, 66, -60, -52), LAWN, MOWN, -0.115)
    m.ground((-150, -40, -46, -32), CONCRETE, APRON_TINT, -0.12)
    stands(m, [-130, -112], -40, 7, 11)
    hangar(m, (-150, -114, -31, -6), 7.5, facing=-1)
    hangar(m, (-106, -72, -31, -6), 7.5, facing=-1)
    # Club-house en bois, terrasse, manche à air, parking.
    c = (-56, -24, -26, -8)
    m.block(c, 1, "bardage", roof="gable", rise=2.6)
    m.box((-56, -24, -32, -26), 0, 0.35, CEDAR, (0.78, 0.62, 0.44), far=False)
    m.walls((-30, -24, -14, -8), 3.2, 6.0, CURTAIN, tint=(0.7, 0.82, 0.9))
    m.top((-31, -23, -15, -7), 6.0, PAINT, (0.3, 0.32, 0.35))
    windsock(m, -10, -40)
    m.ground((-16, 150, -24, -1), ASPHALT)
    m.parking(-12, 60, -1.2, 5.0)
    for k, col in enumerate((WHITE, (0.55, 0.1, 0.1), (0.2, 0.3, 0.5), (0.3, 0.32, 0.34))):
        m.vehicle(-9.8 + 5.2 * k, -3.6, "car", col)
    m.flag(64, -6, (0.1, 0.42, 0.5), 9)
    m.trees_row(70, 150, -14, 6)
    m.trees += [(-157, -3), (155, -40), (155, -88)]


def regional_airport():
    m, x, y = service("regional_airport", 72, 20, "g")
    m.lawn((-x, x, y, 0))
    runway(m, 250, -120, 15)
    taxiway(m, (-250, 250, -96, -80))
    for xx in (-238, 238):
        taxiway(m, (xx - 8, xx + 8, -110, -80), "y")
    # Aire de stationnement, postes nez vers l'aérogare.
    m.ground((-130, 130, -78, -40), CONCRETE, APRON_TINT, -0.12)
    stands(m, [-93, -31, 31, 93], -42, 28, 30)
    terminal(m, (-115, 115, -36, -12), 11.0)
    for k in range(9):
        m.lamp(-120 + 30 * k, -40.5, 14)
    control_tower(m, 165, -48, 26)
    hangar(m, (190, 260, -76, -36), 14, facing=-1)
    m.ground((190, 270, -80, -76), CONCRETE, APRON_TINT, -0.12)
    # Parking, voie de dépose, bus.
    m.ground((-282, -125, -34, -2), ASPHALT)
    m.parking(-278, -130, -2, 5.0)
    m.parking(-278, -130, -18, 5.0)
    m.ground((-125, 125, -12, -1), ASPHALT)
    m.vehicle(-60, -6, "bus", (0.12, 0.35, 0.6), "x")
    for k, col in enumerate((WHITE, (0.6, 0.12, 0.1), (0.2, 0.3, 0.5), (0.85, 0.75, 0.2), (0.3, 0.32, 0.34))):
        m.vehicle(-270 + 6 * k, -5.0, "car", col)
    for k, col in enumerate(((0.1, 0.42, 0.5), WHITE, (0.04, 0.1, 0.24))):
        m.flag(130 + 3 * k, -6, col, 12)
    m.trees_row(-282, -130, -26, 10)
    m.trees_row(140, 280, -8, 9)


def international_airport():
    m, x, y = service("international_airport", 110, 40, "g")
    m.lawn((-x, x, y, 0))
    runway(m, 400, -290, 22)
    runway(m, 400, -215, 22)
    taxiway(m, (-400, 400, -264, -242))
    taxiway(m, (-400, 400, -189, -167))
    for xx in (-385, 385):
        taxiway(m, (xx - 11, xx + 11, -276, -167), "y")
    for xx in (-200, 200):
        taxiway(m, (xx - 11, xx + 11, -200, -150), "y")
    # Aire de stationnement : huit postes au contact.
    m.ground((-320, 320, -168, -60), CONCRETE, APRON_TINT, -0.12)
    xs = [-262, -187, -112, -37, 37, 112, 187, 262]
    stands(m, xs, -70, 62, 62)
    terminal(m, (-330, 330, -58, -14), 18.0, roof_rise=4.0)
    for xx in xs:
        jet_bridge(m, xx + 4.6, -58, -74.5)
    for k in range(13):
        m.lamp(-300 + 50 * k, -66, 18)
    control_tower(m, 372, -120, 48, 4.2)
    # Fret et maintenance : deux hangars.
    hangar(m, (-432, -350, -150, -70), 22, facing=-1)
    m.ground((-436, -340, -168, -150), CONCRETE, APRON_TINT, -0.12)
    hangar(m, (-432, -350, -60, -10), 16, facing=1)
    # Silo à voitures, voie de dépose surélevée.
    p = (340, 432, -54, -8)
    for k in range(4):
        m.box((p[0], p[1], p[2], p[3]), 3.2 * k, 3.2 * k + 0.45, CONCRETE, (0.84, 0.84, 0.82))
        m.walls((p[0] + 0.1, p[1] - 0.1, p[2] + 0.1, p[3] - 0.1), 3.2 * k + 0.45, 3.2 * k + 1.5, CONCRETE, tint=(0.78, 0.78, 0.76), far=False)
    m.box((p[0], p[1], p[2], p[3]), 12.8, 13.25, CONCRETE, (0.84, 0.84, 0.82))
    m.ground((-330, 330, -14, -1), ASPHALT)
    m.box((-300, 300, -14, -8), 6.0, 6.8, CONCRETE, (0.88, 0.88, 0.86), bottom=True)
    for k in range(11):
        m.cyl(-300 + 60 * k, -11, 0.6, 0, 6.0, CONCRETE, (0.84, 0.84, 0.82), 8)
    m.vehicle(-120, -4, "bus", (0.12, 0.35, 0.6), "x")
    m.vehicle(80, -4, "bus", (0.85, 0.4, 0.1), "x")
    for k, col in enumerate(((0.1, 0.42, 0.5), WHITE, (0.04, 0.1, 0.24), WHITE, (0.1, 0.42, 0.5))):
        m.flag(-20 + 10 * k, -3, col, 16)
    m.trees_row(-330, -120, -3, 12)
    m.trees_row(120, 330, -3, 12)


# ---------------------------------------------------------- catalogue

# -- fret (lot T8) ------------------------------------------------------------------

# Couleurs des conteneurs (sans marque).
BOXES = [(0.62, 0.14, 0.08), (0.1, 0.27, 0.55), (0.12, 0.4, 0.2), (0.8, 0.5, 0.08), (0.45, 0.46, 0.48),
         (0.7, 0.7, 0.68), (0.42, 0.12, 0.1), (0.05, 0.42, 0.45), (0.15, 0.17, 0.35), (0.78, 0.33, 0.1)]
CRANE = (0.78, 0.22, 0.12)


def boxes(m, x0, y0, heights, length, seed, along="x"):
    """Rangées de piles de conteneurs (40 pieds si `length` = 12,2) : une
    rangée par entrée de `heights` (hauteurs des piles successives)."""
    w, h = 2.44, 2.59
    for r, row in enumerate(heights):
        for k, n in enumerate(row):
            for z in range(n):
                c = BOXES[(seed + r * 7 + k * 3 + z * 5 + (r * k) // 2) % len(BOXES)]
                if along == "x":
                    a = (x0 + k * (length + 0.4), x0 + k * (length + 0.4) + length, y0 - r * (w + 0.3) - w, y0 - r * (w + 0.3))
                else:
                    a = (x0 + r * (w + 0.3), x0 + r * (w + 0.3) + w, y0 - k * (length + 0.4) - length, y0 - k * (length + 0.4))
                m.box(a, z * h, (z + 1) * h - 0.05, PAINT, c, far=z == n - 1)


def rmg_crane(m, x, y0, y1, h=17.0, half=5.5):
    """Portique sur rails (le long de x) qui enjambe les voies : deux paires
    de jambes, poutres, chariot et palonnier."""
    for yy in (y0, y1):
        for dx in (-half, half):
            m.box((x + dx - 0.5, x + dx + 0.5, yy - 0.5, yy + 0.5), 0, h, PAINT, CRANE, far=True)
        m.box((x - half - 0.8, x + half + 0.8, yy - 0.9, yy + 0.9), -0.1, 0.9, PAINT, (0.3, 0.3, 0.32), far=False)
        m.box((x - half - 0.5, x + half + 0.5, yy - 0.6, yy + 0.6), h - 1.0, h, PAINT, CRANE)
    for dx in (-half * 0.55, half * 0.55):
        m.box((x + dx - 0.6, x + dx + 0.6, min(y0, y1) - 1.5, max(y0, y1) + 1.5), h, h + 1.6, PAINT, CRANE)
    ty = y0 + (y1 - y0) * 0.35
    m.box((x - 2.2, x + 2.2, ty - 1.6, ty + 1.6), h + 1.6, h + 3.4, PAINT, (0.9, 0.9, 0.88))
    for dx in (-1.0, 1.0):
        m.pipe((x + dx, ty, h + 1.6), (x + dx, ty, 6.6), 0.04, PAINT, (0.2, 0.2, 0.2), 3)
    m.box((x - 6.2, x + 6.2, ty - 1.25, ty + 1.25), 6.0, 6.6, PAINT, YELLOW, far=False)
    m.box((x - 6.1, x + 6.1, ty - 1.22, ty + 1.22), 3.4, 6.0, PAINT, BOXES[1], far=False)


def sts_crane(m, x, y_land, y_sea, reach=36.0, back=12.0, h=30.0, half=8.0):
    """Grue de quai (portique à flèche) : portail sur rails le long du quai,
    cadre en A, flèche au-dessus de l'eau, contre-flèche, cabine des
    machines, chariot et palonnier."""
    for yy in (y_land, y_sea):
        for dx in (-half, half):
            m.box((x + dx - 0.7, x + dx + 0.7, yy - 0.7, yy + 0.7), 0, h, PAINT, CRANE)
            m.box((x + dx - 1.6, x + dx + 1.6, yy - 1.2, yy + 1.2), -0.1, 1.2, PAINT, (0.3, 0.3, 0.32), far=False)
        m.box((x - half - 0.7, x + half + 0.7, yy - 0.8, yy + 0.8), 12.0, 13.6, PAINT, CRANE)
        m.box((x - half - 0.7, x + half + 0.7, yy - 0.8, yy + 0.8), h - 1.6, h, PAINT, CRANE)
    for dx in (-half, half):
        m.box((x + dx - 0.6, x + dx + 0.6, y_sea - 0.6, y_land + 0.6), h - 1.6, h, PAINT, CRANE)
        m.pipe((x + dx, y_land, 13.6), (x + dx, y_sea, h - 1.6), 0.35, PAINT, CRANE, 4)
    # Flèche et contre-flèche : deux poutres, de l'arrière au large.
    yb, yf, zb = y_land + back, y_sea - reach, h + 6.0
    for dx in (-2.4, 2.4):
        m.box((x + dx - 0.7, x + dx + 0.7, yf, yb), zb, zb + 2.2, PAINT, CRANE)
    for k in range(int((yb - yf) / 6)):
        yy = yf + 3 + 6 * k
        m.box((x - 2.4, x + 2.4, yy - 0.25, yy + 0.25), zb + 1.8, zb + 2.2, PAINT, CRANE, far=False)
    # Cadre en A et haubans.
    apex = (x, y_land - 2.0, h + 22.0)
    for dx in (-half * 0.6, half * 0.6):
        m.pipe((x + dx, y_land + 1.0, h), apex, 0.5, PAINT, CRANE, 4)
        m.pipe((x + dx, y_sea, h), apex, 0.5, PAINT, CRANE, 4)
    for target in ((x, yf + 4.0, zb + 2.2), (x, yf + (y_sea - yf) * 0.5, zb + 2.2), (x, yb - 1.0, zb + 2.2)):
        for dx in (-1.6, 1.6):
            m.pipe((apex[0] + dx * 0.3, apex[1], apex[2]), (target[0] + dx, target[1], target[2]), 0.1, PAINT, (0.25, 0.25, 0.26), 3)
    # Cabine des machines à l'arrière, cabine de conduite sous la flèche.
    m.box((x - 4.0, x + 4.0, yb - 9.0, yb - 1.0), zb + 2.2, zb + 6.0, PAINT, (0.92, 0.92, 0.9))
    ty = y_sea - 14.0
    m.box((x - 1.6, x + 1.6, ty - 1.8, ty + 1.8), zb - 3.2, zb, PAINT, (0.92, 0.92, 0.9))
    m.box((x - 1.62, x + 1.62, ty - 1.82, ty - 0.6), zb - 2.6, zb - 0.6, PAINT, (0.1, 0.13, 0.16), far=False)
    m.box((x - 3.0, x + 3.0, ty + 3.0, ty + 7.0), zb - 0.8, zb, PAINT, (0.3, 0.3, 0.32), far=False)
    for dx in (-1.2, 1.2):
        m.pipe((x + dx, ty + 5.0, zb - 0.8), (x + dx, ty + 5.0, 14.0), 0.04, PAINT, (0.2, 0.2, 0.2), 3)
    m.box((x - 6.2, x + 6.2, ty + 3.8, ty + 6.2), 13.4, 14.0, PAINT, YELLOW, far=False)
    m.box((x - 6.1, x + 6.1, ty + 3.8, ty + 6.2), 10.8, 13.4, PAINT, BOXES[3], far=False)


def cargo_station():
    m, x, y = service("cargo_station", 14, 6, "p")
    # Entrée des camions, guérite, bureaux.
    m.ground((-x + 1, x - 1, -24, -0.5), CONCRETE, (0.78, 0.77, 0.74))
    m.block((-x + 3, -x + 21, -14, -3), 2, "bureaux", roof="flat", tint=(0.9, 0.9, 0.88))
    m.booth(-x + 26, -3)
    m.barrier(-x + 30, -2.5)
    for k in range(3):
        m.vehicle(-x + 34 + 9.5 * k, -6.5, "truck", [(0.85, 0.85, 0.84), BOXES[1], BOXES[0]][k], "x")
    # Parc à conteneurs devant les voies, et derrière.
    boxes(m, -x + 24, -10.5, [[2, 3, 1, 2, 3, 2], [3, 1, 2, 3, 2, 1], [1, 2, 2, 1, 3, 2]], 12.2, 3)
    boxes(m, -x + 3, -40.0, [[1, 2, 1, 2, 1, 1, 2, 1]], 12.2, 11)
    # Voies de chargement (les voies à quai du jeu), portique qui les enjambe.
    for yy in (-26.75, -35.25):
        rails(m, -x + 1, x - 1, yy)
    m.ground((-x + 1, x - 1, -47.5, -38.0), CONCRETE, (0.74, 0.73, 0.7))
    rmg_crane(m, 8.0, -21.0, -40.5)
    for k in range(4):
        m.lamp(-x + 8 + (2 * x - 16) * k / 3, -1.5, 9.0)
    m.wire([(-x + 0.5, -0.4), (-x + 22, -0.4)], 2.0)
    m.wire([(-x + 32, -0.4), (x - 0.5, -0.4)], 2.0)


def cargo_port():
    m, x, y = service("cargo_port", 12, 6, "p")
    m.ground((-x + 1, x - 1, y + 1.2, -0.5), CONCRETE, (0.76, 0.75, 0.72))
    # Bureaux et portail des camions.
    m.block((-x + 3, -x + 19, -13, -3), 3, "bureaux", roof="flat", tint=(0.92, 0.92, 0.9))
    m.booth(-x + 24, -3)
    m.barrier(-x + 28, -2.5)
    for k in range(2):
        m.vehicle(-x + 33 + 10 * k, -5.5, "truck", [BOXES[2], (0.85, 0.85, 0.84)][k], "x")
    # Parc à conteneurs, empilé sur trois ou quatre hauteurs.
    boxes(m, -x + 3, -16.0, [[3, 4, 2, 3, 4, 3, 2], [2, 3, 4, 4, 2, 3, 3], [4, 2, 3, 2, 3, 4, 2], [1, 3, 2, 3, 2, 1, 3]], 12.2, 5)
    # Grues de quai sur rails, au bord de l'eau.
    for yy in (y + 2.0, y + 18.0):
        m.box((-x + 1, x - 1, yy - 0.15, yy + 0.15), -0.12, 0.05, PAINT, (0.4, 0.38, 0.36), far=False)
    sts_crane(m, -18.0, y + 18.0, y + 2.0)
    sts_crane(m, 20.0, y + 18.0, y + 2.0)
    # Chariot cavalier près du quai.
    for dx in (-1.6, 1.6):
        for dy in (-3.0, 3.0):
            m.box((27.0 + dx - 0.25, 27.0 + dx + 0.25, -24 + dy - 0.25, -24 + dy + 0.25), 0, 12.0, PAINT, YELLOW, far=False)
    m.box((25.0, 29.0, -27.5, -20.5), 11.0, 12.8, PAINT, YELLOW)
    quay(m, x, y)
    for k in range(4):
        m.lamp(-x + 6 + (2 * x - 12) * k / 3, -1.5, 9.0)


def air_cargo_terminal():
    m, x, y = service("air_cargo_terminal", 14, 7, "p")
    m.ground((-x + 1, x - 1, -9, -0.5), ASPHALT)
    # Entrepôt : quais des camions côté rue, portes vers les pistes.
    hall_r = (-x + 3, 30, -38, -10)
    m.hall(hall_r, 13.0, SANDWICH, (0.88, 0.89, 0.9), roof="flat", stripe=(0.05, 0.42, 0.45))
    for k in range(7):
        cx = -x + 9 + 10.5 * k
        m.bay_door(cx, -10, 3.6, 4.2, (0.75, 0.76, 0.78))
        if k % 2 == 0:
            m.vehicle(cx, -5.0, "truck", [(0.85, 0.85, 0.84), BOXES[7], BOXES[1], (0.85, 0.85, 0.84)][k // 2], "y")
    for k in range(4):
        m.bay_door(-x + 12 + 18 * k, -38, 6.0, 7.0, (0.7, 0.72, 0.74), out=-1)
    # Bureaux vitrés et tour de contrôle du trafic de piste.
    b = (32, x - 3, -30, -10)
    m.block(b, 3, "rideau", roof="flat")
    m.flag(x - 5, -7, (0.05, 0.42, 0.45), 11)
    m.flag(x - 8, -7, WHITE, 11)
    # Aire côté pistes : conteneurs aériens, chariots, tracteur, élévateur.
    m.ground((-x + 1, x - 1, y + 0.5, -39), CONCRETE, (0.72, 0.72, 0.7))
    m.stripes((-x + 2, x - 2, -40.4, -40.1), 30, -0.1, YELLOW)
    for r in range(2):
        for k in range(9):
            cx = -x + 6 + 5.0 * k
            cy = -44.0 - r * 5.5
            m.box((cx - 1.2, cx + 1.2, cy - 0.9, cy + 0.9), 0.3, 0.45, PAINT, (0.25, 0.26, 0.28), far=False)
            if (k + r) % 3 != 2:
                m.box((cx - 1.0, cx + 1.0, cy - 0.78, cy + 0.78), 0.45, 2.05, PAINT, (0.72, 0.74, 0.76))
    m.vehicle(-x + 52, -46.0, "van", YELLOW, "x")
    lx, ly = 20.0, -48.0
    m.box((lx - 4.0, lx + 4.0, ly - 2.0, ly + 2.0), 0.3, 1.2, PAINT, YELLOW)
    m.box((lx - 3.6, lx + 3.6, ly - 1.8, ly + 1.8), 3.4, 3.7, PAINT, (0.3, 0.3, 0.32))
    for dx in (-3.0, 3.0):
        m.pipe((lx + dx, ly, 1.2), (lx + dx * 0.6, ly, 3.4), 0.12, PAINT, (0.3, 0.3, 0.32), 4)
    m.box((lx + 4.0, lx + 6.0, ly - 1.0, ly + 1.0), 0.3, 2.6, PAINT, YELLOW)
    for k in range(3):
        m.lamp(-x + 10 + 30 * k, -52.0, 12.0)


BUILDERS = [
    elementary_school, high_school, college, university,
    medical_clinic, hospital, cemetery, crematorium,
    fire_house, fire_station, fire_helicopter_depot, firewatch_tower, emergency_shelter,
    police_station, police_headquarters, prison,
    city_hall, welfare_office, central_bank,
    post_office, post_sorting, telecom_tower, radio_mast,
    lambda: coal_plant("small_coal_plant", 7, 8, 1, 0), lambda: coal_plant("coal_plant", 12, 9, 2, 1),
    gas_plant, nuclear_plant, geothermal_plant, solar_station, wind_turbine, transformer_station, battery_storage, power_pylon, bus_stop_props,
    water_tower, groundwater_pump, water_pumping_station, wastewater_plant, sewage_outlet,
    landfill, incineration_plant, recycling_center,
    bus_depot, bus_station, taxi_depot, tram_depot, subway_station, train_station, parking_hall, automated_parking,
    road_maintenance, park_maintenance,
    small_park, city_park, playground, dog_park, skate_park, sports_park,
    ferry_port, marina, ferry_pier_props,
    airfield, regional_airport, international_airport,
    cargo_station, cargo_port, air_cargo_terminal,
]


def build_services():
    only = cat.ARGS[cat.ARGS.index("--seul") + 1].split(",") if "--seul" in cat.ARGS else None
    for build in BUILDERS:
        build()
    if only:
        cat.MODELS[:] = [m for m in cat.MODELS if m.name.split(".")[1] in only]


if __name__ == "__main__":
    cat.main(build_services, "services.glb")
