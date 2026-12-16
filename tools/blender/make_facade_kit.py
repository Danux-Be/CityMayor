"""Kit de pièces des immeubles procéduraux de CityMayor (Blender, sans interface).

    blender -b --factory-startup --python tools/blender/make_facade_kit.py -- crates/render/assets/buildings

Produit `kit.glb` : un maillage par pièce, de près seulement (au loin, le jeu
n'en pose aucune). Mêmes couches et même encodage que `make_catalog.py`.

Pièces de façade (`facade.*`), pour une travée de 3 m sur un étage de 3 m :
X le long du mur (vers la droite de qui regarde la façade), Y vers
l'extérieur (0 = nu du mur), Z depuis le plancher de l'étage ; la fenêtre
peinte est centrée en X = 0, appui à 0,85 m, linteau à 2,4 m.

Pièces au sol (`sol.*`) : X à droite, Y vers l'avant, Z depuis le sol ;
origine au centre de l'objet, sauf les garages et les perrons (Y = 0 contre
la façade ou au bord de l'allée).

Teintes de substitution : une face d'enduit à fenêtres teintée magenta prend
la façade de l'immeuble, une face d'enduit teintée cyan son mur plein.
Déterministe.
"""

import math
import os
import random
import sys

import bpy

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import make_catalog as cat  # noqa: E402
from make_catalog import (  # noqa: E402
    BRICK, CEDAR, CONCRETE, DOCK, GRAVEL, LAWN, PAINT, PAVING, PLASTER, PLASTER_W, SHINGLE, STONE, ZINC, W, DARK, STEEL, HEDGE,
)

ARGS = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT_DIR = os.path.abspath(ARGS[0] if ARGS else "buildings")

FACADE = (1.0, 0.0, 1.0)
BLIND = (0.0, 1.0, 1.0)
IRON = (0.13, 0.14, 0.16)
SILL = (0.93, 0.91, 0.86)
SOIL = (0.32, 0.23, 0.17)
WOOD = (0.55, 0.4, 0.28)
FLOWERS = [(0.86, 0.16, 0.18), (0.95, 0.78, 0.15), (0.92, 0.5, 0.7), (0.97, 0.96, 0.92), (0.55, 0.32, 0.75), (0.95, 0.45, 0.12)]
LEAVES = [HEDGE, (0.34, 0.5, 0.3), (0.48, 0.6, 0.32), (0.3, 0.44, 0.36)]

PIECES = []


def piece(name):
    m = cat.Model(name)
    PIECES.append(m)
    return m


# ------------------------------------------------------------- façades

def bar(m, x0, x1, y0, y1, z0, z1, layer=CONCRETE, tint=SILL):
    """Pavé saillant, dessous compris (vu d'en bas depuis la rue)."""
    m.box((x0, x1, y0, y1), z0, z1, layer, tint, far=False, bottom=True)


def rail(m, x0, x1, y, z, h=1.0, posts=0.12, sides=None):
    """Garde-corps de fer : main courante, lisse basse, barreaux."""
    bar(m, x0, x1, y - 0.03, y + 0.03, z + h - 0.05, z + h, PAINT, IRON)
    bar(m, x0, x1, y - 0.02, y + 0.02, z + 0.08, z + 0.13, PAINT, IRON)
    n = max(2, round((x1 - x0) / posts))
    for k in range(n + 1):
        x = x0 + (x1 - x0) * k / n
        x = min(max(x, x0 + 0.015), x1 - 0.015)
        m.wall((x - 0.015, y), (x + 0.015, y), z, z + h - 0.05, PAINT, IRON, out=(0, 1), far=False, snap=False)
    for x in sides or ():
        bar(m, x - 0.02, x + 0.02, 0.0, y, z + h - 0.05, z + h, PAINT, IRON)
        for k in range(1, max(2, round(y / posts))):
            yy = y * k / max(2, round(y / posts))
            m.wall((x, yy - 0.015), (x, yy + 0.015), z, z + h - 0.05, PAINT, IRON, out=(1, 0), far=False, snap=False)


def facade_pieces():
    # Appui de fenêtre.
    m = piece("facade.appui")
    bar(m, -0.72, 0.72, 0.0, 0.13, 0.76, 0.85)
    # Appui et linteau en corniche (brique, brique claire).
    m = piece("facade.linteau")
    bar(m, -0.72, 0.72, 0.0, 0.13, 0.76, 0.85)
    bar(m, -0.82, 0.82, 0.0, 0.16, 2.42, 2.56)
    bar(m, -0.88, 0.88, 0.0, 0.2, 2.56, 2.62)
    # Encadrement de pierre (pierre de taille, villa) : jambages et fronton.
    m = piece("facade.encadrement")
    for s in (-1, 1):
        bar(m, s * 0.66 - 0.09, s * 0.66 + 0.09, 0.0, 0.08, 0.05, 2.5, STONE, SILL)
    bar(m, -0.85, 0.85, 0.0, 0.14, 2.5, 2.66, STONE, SILL)
    m.poly([(-0.9, 0.18, 2.66), (0.9, 0.18, 2.66), (0.0, 0.18, 2.92)], STONE, SILL, (0, 1, 0))
    m.poly([(-0.9, 0.0, 2.66), (-0.9, 0.18, 2.66), (0.0, 0.18, 2.92), (0.0, 0.0, 2.92)], STONE, SILL, (-0.3, 0, 1))
    m.poly([(0.9, 0.18, 2.66), (0.9, 0.0, 2.66), (0.0, 0.0, 2.92), (0.0, 0.18, 2.92)], STONE, SILL, (0.3, 0, 1))
    # Balconnet de fer devant une porte-fenêtre (dalle de pierre et consoles).
    m = piece("facade.balconnet")
    bar(m, -0.85, 0.85, 0.0, 0.55, 0.0, 0.14, STONE, SILL)
    for s in (-1, 1):
        bar(m, s * 0.7 - 0.06, s * 0.7 + 0.06, 0.0, 0.45, -0.35, 0.0, STONE, SILL)
    rail(m, -0.82, 0.82, 0.5, 0.14, 0.95, 0.18, sides=(-0.8, 0.8))
    # Balcon filant (étage noble, dernier étage) : toute la travée.
    m = piece("facade.filant")
    bar(m, -1.5, 1.5, 0.0, 0.55, 0.0, 0.16, STONE, SILL)
    bar(m, -0.1, 0.1, 0.0, 0.45, -0.4, 0.0, STONE, SILL)
    rail(m, -1.5, 1.5, 0.5, 0.16, 0.95, 0.16)
    # Balcon de béton à garde-corps plein (immeuble des années 60).
    m = piece("facade.balcon_beton")
    bar(m, -1.35, 1.35, 0.0, 1.2, -0.02, 0.14, CONCRETE, (0.9, 0.89, 0.86))
    for (a, b, o) in (((-1.35, 1.2), (1.35, 1.2), (0, 1)), ((-1.35, 0.0), (-1.35, 1.2), (-1, 0)), ((1.35, 0.0), (1.35, 1.2), (1, 0))):
        m.wall(a, b, 0.14, 1.05, CONCRETE, (0.86, 0.9, 0.93), out=o, far=False, snap=False)
        m.wall(a, b, 0.14, 1.05, CONCRETE, (0.8, 0.84, 0.86), out=(-o[0], -o[1]), far=False, snap=False)
    m.top((-1.35, 1.35, 1.14, 1.2), 1.05, CONCRETE, W, far=False)
    # Balcon vitré (moderne) : large, devant la grande baie.
    m = piece("facade.balcon_verre")
    bar(m, -1.8, 1.8, 0.0, 1.5, -0.04, 0.12, CONCRETE, (0.95, 0.95, 0.94))
    for (a, b, o) in (((-1.8, 1.5), (1.8, 1.5), (0, 1)), ((-1.8, 0.0), (-1.8, 1.5), (-1, 0)), ((1.8, 0.0), (1.8, 1.5), (1, 0))):
        m.wall(a, b, 0.12, 1.0, PAINT, (0.42, 0.55, 0.6), out=o, far=False, snap=False)
        m.wall(a, b, 0.12, 1.0, PAINT, (0.36, 0.47, 0.52), out=(-o[0], -o[1]), far=False, snap=False)
    rail_top = [((-1.8, 1.5), (1.8, 1.5)), ((-1.8, 0.0), (-1.8, 1.5)), ((1.8, 0.0), (1.8, 1.5))]
    for a, b in rail_top:
        x0, x1, y0, y1 = min(a[0], b[0]) - 0.03, max(a[0], b[0]) + 0.03, min(a[1], b[1]) - 0.03, max(a[1], b[1]) + 0.03
        bar(m, x0, x1, y0, y1, 1.0, 1.05, PAINT, STEEL)
    # Bow-window d'un étage : trois pans à fenêtres, socle et toit de zinc.
    m = piece("facade.bow")
    d, w, side = 0.5, 1.0, 1.4
    pts = [(-side, 0.0), (-w, d), (w, d), (side, 0.0)]
    for a, b in zip(pts, pts[1:]):
        o = (b[1] - a[1], -(b[0] - a[0]))
        m.wall(a, b, 0.0, 3.0, PLASTER_W, FACADE, out=(-o[0], -o[1]), far=False, snap=False)
    m.poly([(*p, 0.0) for p in reversed(pts)], PLASTER, BLIND, (0, 0, -1))
    m.poly([(-side - 0.08, 0.0, 3.0), (side + 0.08, 0.0, 3.0), (w + 0.08, d + 0.1, 3.0), (-w - 0.08, d + 0.1, 3.0)], ZINC, (0.8, 0.83, 0.88), (0, 0, 1))
    m.poly([(-side - 0.08, 0.0, 3.0), (-w - 0.08, d + 0.1, 3.0), (w + 0.08, d + 0.1, 3.0), (side + 0.08, 0.0, 3.0)], ZINC, (0.7, 0.72, 0.76), (0, 0, -1))
    # Socle du bow-window (sous le premier étage) : console pleine.
    m = piece("facade.bow_socle")
    m.poly([(-side, 0.0, 3.0), (-w, d, 3.0), (w, d, 3.0), (side, 0.0, 3.0)], PLASTER, BLIND, (0, 0, -1))
    for a, b in zip(pts, pts[1:]):
        o = (b[1] - a[1], -(b[0] - a[0]))
        m.poly([(a[0], a[1], 3.0), (b[0], b[1], 3.0), (b[0] * 0.3, b[1] * 0.3 - 0.0, 2.2), (a[0] * 0.3, a[1] * 0.3, 2.2)], PLASTER, BLIND, (-o[0], -o[1], -0.6))
    # Marquise de boutique sur 6 m de vitrine (dessous compris).
    for name, tint in (("rouge", (0.62, 0.13, 0.11)), ("vert", (0.16, 0.36, 0.24)), ("bleu", (0.16, 0.27, 0.45)), ("ocre", (0.78, 0.6, 0.3))):
        m = piece(f"facade.marquise_{name}")
        x0, x1, y1, z = -2.6, 2.6, 1.0, 3.55
        top = [(x0, 0.0, z), (x1, 0.0, z), (x1, y1, z - 0.55), (x0, y1, z - 0.55)]
        m.poly(top, PAINT, tint, (0, 0.4, 1))
        m.poly([(a, b, c - 0.02) for a, b, c in top], PAINT, tuple(t * 0.65 for t in tint), (0, -0.4, -1))
        m.wall((x0, y1), (x1, y1), z - 0.85, z - 0.55, PAINT, tint, out=(0, 1), far=False, snap=False)
        for x, s in ((x0, -1), (x1, 1)):
            m.poly([(x, 0.0, z), (x, y1, z - 0.55), (x, y1, z - 0.85)], PAINT, tint, (s, 0, 0))
    # Escalier de secours : palier de fer et volée vers l'étage du dessus.
    m = piece("facade.secours")
    bar(m, -1.45, 1.45, 0.0, 1.0, -0.06, 0.0, PAINT, IRON)
    rail(m, -1.45, 1.45, 1.0, 0.0, 1.0, 0.3, sides=(-1.45, 1.45))
    steps = 7
    for k in range(steps):
        x = -1.2 + 2.2 * k / steps
        bar(m, x, x + 2.2 / steps, 0.25, 0.85, 0.0 + 3.0 * (k + 1) / steps - 0.04, 3.0 * (k + 1) / steps, PAINT, IRON)
    for y in (0.25, 0.85):
        m.poly([(-1.2, y, 0.0), (1.0, y, 2.95), (1.0, y, 3.05), (-1.2, y, 0.1)], PAINT, IRON, (0, 1, 0))
        m.poly([(-1.2, y, 0.1), (1.0, y, 3.05), (1.0, y, 2.95), (-1.2, y, 0.0)], PAINT, IRON, (0, -1, 0))
    # Porte de garage dans un rez-de-chaussée : tablier, encadrement, seuil.
    m = piece("facade.garage")
    m.face([(1.3, 0.03, 0.0), (-1.3, 0.03, 0.0), (-1.3, 0.03, 2.3), (1.3, 0.03, 2.3)],
           [(0.6 / 8, 0.35 / 8), (3.4 / 8, 0.35 / 8), (3.4 / 8, 3.9 / 8), (0.6 / 8, 3.9 / 8)], DOCK, (0.86, 0.86, 0.84), (0, 1, 0), False)
    for s in (-1, 1):
        bar(m, s * 1.38 - 0.08, s * 1.38 + 0.08, 0.0, 0.1, 0.0, 2.45, CONCRETE, SILL)
    bar(m, -1.46, 1.46, 0.0, 0.12, 2.3, 2.45, CONCRETE, SILL)


# --------------------------------------------------------------- entrées

def entrances():
    # Porche : deux marches, deux poteaux, toit à deux pans de tuiles.
    # Bardeaux dans les deux cas (teintés en tuile) : les tuiles du jeu
    # restent la marque des toits, identiques de près et de loin.
    for name, roof, rtint in (("tuiles", SHINGLE, (0.95, 0.55, 0.42)), ("bardeaux", SHINGLE, W)):
        m = piece(f"sol.porche_{name}")
        m.box((-1.3, 1.3, 0.0, 1.7), -1.0, 0.3, CONCRETE, (0.82, 0.81, 0.78), far=False)
        m.box((-1.0, 1.0, 1.7, 2.1), -1.0, 0.15, CONCRETE, (0.82, 0.81, 0.78), far=False)
        for x in (-1.15, 1.15):
            m.box((x - 0.08, x + 0.08, 1.45, 1.61), 0.3, 2.75, PAINT, (0.95, 0.94, 0.9), far=False)
        m.gable((-1.4, 1.4, 0.0, 1.8), 2.75, 0.75, roof, rtint, PLASTER, BLIND, axis="y", over=0.2, far=False)
        m.top((-1.4, 1.4, 0.0, 1.8), 2.75, PAINT, (0.9, 0.9, 0.88), far=False, up=-1)
    # Perron : trois marches et rampe de fer, devant une porte surélevée.
    m = piece("sol.perron")
    for k in range(3):
        m.box((-0.95, 0.95, 0.0, 1.5 - 0.4 * k), -1.0, 0.18 * (k + 1), STONE, SILL, far=False)
    for x in (-0.95, 0.95):
        m.poly([(x, 1.5, 0.95), (x, 0.0, 1.5), (x, 0.0, 1.56), (x, 1.5, 1.01)], PAINT, IRON, (1 if x > 0 else -1, 0, 0))
        bar(m, x - 0.02, x + 0.02, 1.42, 1.48, 0.18, 0.98, PAINT, IRON)
    # Garage indépendant (3,2 × 6 m), toit plat ou à un pan ; Y = 0 : porte.
    for name, layer, tint in (("brique", BRICK, W), ("enduit", PLASTER, BLIND), ("bois", CEDAR, W)):
        m = piece(f"sol.garage_{name}")
        r = (-1.6, 1.6, -6.0, 0.0)
        m.walls(r, -1.0, 2.6, layer, tint=tint, far=False)
        m.face([(1.25, 0.03, 0.0), (-1.25, 0.03, 0.0), (-1.25, 0.03, 2.2), (1.25, 0.03, 2.2)],
               [(0.6 / 8, 0.35 / 8), (3.4 / 8, 0.35 / 8), (3.4 / 8, 3.9 / 8), (0.6 / 8, 3.9 / 8)], DOCK, (0.88, 0.88, 0.86), (0, 1, 0), False)
        if name == "bois":
            m.shed((-1.7, 1.7, -6.1, 0.3), 2.6, 3.1, SHINGLE, W, CEDAR, W, far=False)
        else:
            m.box((-1.7, 1.7, -6.1, 0.15), 2.6, 2.85, CONCRETE, (0.88, 0.87, 0.84), top=GRAVEL, far=False)
        m.box((-1.4, 1.4, 0.0, 3.0), -1.0, 0.03, CONCRETE, (0.8, 0.8, 0.78), far=False)


# ---------------------------------------------------------------- jardin

def blob(m, x, y, rx, ry, h, tint, n=7, z=0.0):
    """Arbuste : un dôme à facettes (deux couronnes et un sommet)."""
    rings = [(0.0, 0.75), (h * 0.45, 1.0), (h * 0.85, 0.62)]
    pts = [[(x + rx * s * math.cos(2 * math.pi * (k + 0.5 * j) / n), y + ry * s * math.sin(2 * math.pi * (k + 0.5 * j) / n), z + hh)
            for k in range(n)] for j, (hh, s) in enumerate(rings)]
    for j in range(len(pts) - 1):
        shade = tuple(min(1.0, c * (0.82 + 0.12 * j)) for c in tint)
        for k in range(n):
            a, b, c, d = pts[j][k], pts[j][(k + 1) % n], pts[j + 1][(k + 1) % n], pts[j + 1][k]
            mid = ((a[0] + b[0]) / 2 - x, (a[1] + b[1]) / 2 - y, 0.3)
            m.poly([a, b, c, d], LAWN, shade, mid)
    top = (x, y, z + h)
    for k in range(n):
        a, b = pts[-1][k], pts[-1][(k + 1) % n]
        m.poly([a, b, top], LAWN, tuple(min(1.0, c * 1.08) for c in tint), ((a[0] + b[0]) / 2 - x, (a[1] + b[1]) / 2 - y, 1.0))


def tuft(m, x, y, r, h, tint, z=0.0):
    """Touffe de fleurs : une pyramide à quatre pans."""
    base = [(x + r * math.cos(math.pi * (k / 2 + 0.25)), y + r * math.sin(math.pi * (k / 2 + 0.25)), z) for k in range(4)]
    for k in range(4):
        a, b = base[k], base[(k + 1) % 4]
        m.poly([a, b, (x, y, z + h)], LAWN if tint in LEAVES else PAINT, tint, ((a[0] + b[0]) / 2 - x, (a[1] + b[1]) / 2 - y, 0.6))


def garden():
    rng = random.Random(7)
    # Arbustes isolés, trois tailles.
    for i, (r, h) in enumerate(((0.55, 0.8), (0.8, 1.2), (1.1, 1.7))):
        for j, tint in enumerate(LEAVES[:3]):
            m = piece(f"sol.arbuste_{i}{j}")
            blob(m, 0.0, 0.0, r, r * 0.9, h, tint)
    # Massif de fleurs : bordure de pierre, terre, touffes de couleurs.
    for i in range(3):
        m = piece(f"sol.massif_{i}")
        x0, x1, y0, y1 = -1.4, 1.4, -0.5, 0.5
        m.box((x0, x1, y0, y1), -0.6, 0.12, STONE, (0.86, 0.84, 0.8), top=PAINT, ttint=SOIL, far=False)
        palette = rng.sample(FLOWERS, 3)
        for k in range(9):
            x = x0 + 0.3 + (x1 - x0 - 0.6) * (k % 5) / 4 + rng.uniform(-0.08, 0.08)
            y = (-0.2 if k < 5 else 0.18) + rng.uniform(-0.05, 0.05)
            col = palette[k % 3]
            tuft(m, x, y, 0.22, 0.38, LEAVES[1] if k % 4 == 3 else col, 0.12)
    # Bac à fleurs (cour pavée).
    m = piece("sol.bac")
    m.box((-0.6, 0.6, -0.3, 0.3), 0.0, 0.5, CONCRETE, (0.7, 0.68, 0.64), top=PAINT, ttint=SOIL, far=False)
    for k, col in enumerate(rng.sample(FLOWERS, 3)):
        tuft(m, -0.35 + 0.35 * k, 0.0, 0.2, 0.32, col, 0.5)
    # Abri de jardin en bois.
    m = piece("sol.abri")
    m.walls((-1.1, 1.1, -1.3, 1.3), -0.5, 2.0, CEDAR, tint=W, far=False)
    m.face([(0.4, 1.33, 0.0), (-0.4, 1.33, 0.0), (-0.4, 1.33, 1.85), (0.4, 1.33, 1.85)], [(0, 0), (1, 0), (1, 1), (0, 1)], cat.DOOR, WOOD, (0, 1, 0), False)
    m.gable((-1.1, 1.1, -1.3, 1.3), 2.0, 0.8, SHINGLE, W, CEDAR, W, axis="y", over=0.2, far=False)
    # Banc.
    m = piece("sol.banc")
    bar(m, -0.9, 0.9, -0.2, 0.2, 0.42, 0.47, CEDAR, WOOD)
    bar(m, -0.9, 0.9, -0.24, -0.2, 0.5, 0.85, CEDAR, WOOD)
    for x in (-0.75, 0.75):
        bar(m, x - 0.04, x + 0.04, -0.2, 0.2, 0.0, 0.42, PAINT, IRON)
    # Pas japonais : six dalles irrégulières sur 4 m.
    m = piece("sol.dalles")
    for k in range(6):
        x = rng.uniform(-0.08, 0.08)
        y = -2.0 + 0.35 + k * 0.66
        w = rng.uniform(0.25, 0.32)
        m.box((x - w, x + w, y - 0.22, y + 0.22), -0.1, 0.03, PAVING, (0.85, 0.84, 0.8), far=False)
    # Bordure basse de buis (1 m).
    m = piece("sol.buis")
    m.box((-0.5, 0.5, -0.22, 0.22), -0.3, 0.5, LAWN, LEAVES[3], far=False)
    # Arbres d'alignement (rues plantées) : grille de pied, tronc, houppier
    # en deux dômes, fermé dessous (vu depuis le trottoir).
    for i, tint in enumerate(LEAVES[1:4]):
        m = piece(f"sol.arbre_rue_{i}")
        m.box((-0.7, 0.7, -0.7, 0.7), -0.05, 0.03, PAINT, IRON, far=False)
        bar(m, -0.11, 0.11, -0.11, 0.11, 0.0, 2.9, CEDAR, (0.36, 0.27, 0.2))
        blob(m, 0.0, 0.0, 1.7, 1.7, 3.0, tint, n=9, z=2.2)
        blob(m, 0.25, -0.2, 1.1, 1.1, 2.2, tuple(min(1.0, c * 1.1) for c in tint), n=7, z=3.6)
        under = [(1.7 * 0.75 * math.cos(2 * math.pi * k / 9), 1.7 * 0.75 * math.sin(2 * math.pi * k / 9), 2.2) for k in range(9)]
        m.poly(list(reversed(under)), LAWN, tuple(c * 0.7 for c in tint), (0.0, 0.0, -1.0))


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    facade_pieces()
    entrances()
    garden()
    names = [m.name for m in PIECES]
    assert len(set(names)) == len(names), "noms en double"
    for m in PIECES:
        obj = cat.to_object(m, False)
        print("pièce", m.name, len(obj.data.vertices))
    print("total", len(PIECES))
    os.makedirs(OUT_DIR, exist_ok=True)
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.export_scene.gltf(
        filepath=os.path.join(OUT_DIR, "kit.glb"), export_format="GLB", use_selection=True, export_yup=True,
        export_normals=True, export_texcoords=True, export_vertex_color="ACTIVE", export_active_vertex_color_when_no_material=True,
        export_materials="NONE", export_animations=False, export_skins=False, export_morph=False,
    )


if __name__ == "__main__":
    main()
