"""Hélicoptères de CityMayor (Blender, lot A6a), modélisés ici.

    blender -b --factory-startup --python tools/blender/make_helicopters.py -- crates/render/assets/helicopters

Un bimoteur léger de secours (silhouette générique : cabine vitrée bombée,
capot moteur sur le toit, poutre de queue fine, rotor de queue caréné dans
la dérive, patins), en trois livrées inventées, sans marque :

  helico_sante     blanc, bande rouge et filet jaune, treuil
  helico_police    bleu nuit dessous, blanc dessus, filet bleu clair, phare
  helico_pompiers  rouge, filet blanc, saumon de dérive jaune, crochet

Plus les pièces qui bougent, chacune dans son fichier :

  helico_rotor     rotor principal (quatre pales), origine au moyeu
  helico_queue     pales du rotor de queue, origine au centre du carénage
  helico_seau      seau à eau sous élingue, origine au crochet

Produit : glTF binaire, couleur par coin, sans texture ni matériau, comme
`make_planes.py`. Mètres, Z vers le haut (Y une fois en glTF), nez vers +X,
gauche vers +Y ; origine du fuselage au sol, sous le mât. Les faces
regardent vers l'extérieur (le jeu élimine l'envers) ; ce qui est mince est
doublé. Déterministe. Les cotes du moyeu, du rotor de queue et du crochet
sont reprises dans `crates/render/src/helicopters.rs`.
"""

import math
import os
import sys

import bpy
from mathutils import Vector

try:
    HERE = os.path.dirname(os.path.abspath(__file__))
except NameError:
    HERE = os.path.join(os.getcwd(), "tools", "blender")
sys.path.insert(0, HERE)
from prop_kit import Prop, export, lerp, smooth, vertex_color_material  # noqa: E402

ARGS = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT_DIR = os.path.abspath(ARGS[0] if ARGS else "helicopters")

# Cotes partagées avec le jeu.
HUB = (0.0, 0.0, 3.32)
ROTOR_R = 5.1
TAIL = (-7.05, 0.0, 2.02)
TAIL_R = 0.5
HOOK = (0.15, 0.0, 0.42)

GLASS = (0.05, 0.08, 0.11)
GLASS_EDGE = (0.02, 0.025, 0.03)
FRAME = (0.12, 0.12, 0.13)
METAL = (0.55, 0.57, 0.6)
DARK = (0.09, 0.09, 0.1)
GRILLE = (0.16, 0.17, 0.18)
SKID = (0.2, 0.21, 0.22)
BLADE = (0.14, 0.14, 0.15)
BLADE_TIP = (0.88, 0.78, 0.15)
NAV_RED = (0.95, 0.05, 0.05)
NAV_GREEN = (0.05, 0.85, 0.25)
BEACON = (0.95, 0.15, 0.08)
WHITE_LIGHT = (0.98, 0.98, 0.95)

LIVERIES = {
    "sante": dict(body=(0.95, 0.95, 0.94), lower=(0.78, 0.07, 0.07), line=(0.98, 0.78, 0.05),
                  deck=(0.9, 0.9, 0.89), tail_tip=(0.78, 0.07, 0.07)),
    "police": dict(body=(0.95, 0.96, 0.97), lower=(0.05, 0.1, 0.27), line=(0.35, 0.62, 0.9),
                   deck=(0.88, 0.9, 0.92), tail_tip=(0.05, 0.1, 0.27)),
    "pompiers": dict(body=(0.76, 0.06, 0.05), lower=(0.62, 0.04, 0.04), line=(0.96, 0.96, 0.94),
                     deck=(0.7, 0.06, 0.05), tail_tip=(0.98, 0.76, 0.05)),
}


# -- fuselage : loft de sections en super-ellipse -------------------------------------

# (x, demi-largeur, bas, haut, exposant du bas, exposant du haut), du nez à
# la queue. Exposant 2 : ellipse ; plus grand : plus carré.
STATIONS = [
    (3.02, 0.04, 1.12, 1.18, 2.0, 2.0),
    (2.96, 0.24, 0.98, 1.36, 2.0, 2.0),
    (2.86, 0.4, 0.88, 1.56, 2.1, 2.0),
    (2.7, 0.53, 0.79, 1.78, 2.2, 2.1),
    (2.5, 0.63, 0.72, 1.97, 2.4, 2.2),
    (2.25, 0.7, 0.67, 2.12, 2.6, 2.3),
    (1.95, 0.75, 0.63, 2.23, 2.8, 2.45),
    (1.62, 0.78, 0.61, 2.3, 3.0, 2.6),
    (1.3, 0.79, 0.6, 2.34, 3.1, 2.7),
    (1.0, 0.8, 0.6, 2.36, 3.2, 2.8),
    (0.6, 0.8, 0.6, 2.37, 3.2, 2.8),
    (0.2, 0.8, 0.6, 2.37, 3.2, 2.8),
    (-0.2, 0.8, 0.6, 2.37, 3.2, 2.8),
    (-0.6, 0.8, 0.61, 2.37, 3.2, 2.8),
    (-1.0, 0.79, 0.63, 2.36, 3.1, 2.8),
    (-1.4, 0.77, 0.68, 2.34, 3.0, 2.7),
    (-1.75, 0.72, 0.78, 2.3, 2.8, 2.6),
    (-2.05, 0.62, 0.95, 2.24, 2.6, 2.5),
    (-2.35, 0.48, 1.18, 2.16, 2.4, 2.4),
    (-2.7, 0.35, 1.42, 2.08, 2.2, 2.2),
    (-3.1, 0.27, 1.58, 2.03, 2.1, 2.1),
    (-3.6, 0.23, 1.66, 2.02, 2.0, 2.0),
    (-4.4, 0.2, 1.72, 2.03, 2.0, 2.0),
    (-5.2, 0.18, 1.77, 2.05, 2.0, 2.0),
    (-6.0, 0.165, 1.81, 2.08, 2.0, 2.0),
    (-6.55, 0.16, 1.84, 2.1, 2.0, 2.0),
]
RING = 36


def superellipse(theta, w, zb, zt, nb, nt):
    """Point d'une section : `theta` 0 à droite (−Y), π/2 en haut."""
    c, s = math.cos(theta), math.sin(theta)
    zc, h = (zb + zt) / 2, (zt - zb) / 2
    n = nt if s >= 0 else nb
    y = -w * math.copysign(abs(c) ** (2 / n), c)
    z = zc + h * math.copysign(abs(s) ** (2 / n), s)
    return y, z


def section(st):
    x, w, zb, zt, nb, nt = st
    return [(x, *superellipse(2 * math.pi * k / RING, w, zb, zt, nb, nt)) for k in range(RING)]


def station(x):
    """Section interpolée à `x` : (demi-largeur, bas, haut, exposants)."""
    if x >= STATIONS[0][0]:
        return STATIONS[0][1:]
    for a, b in zip(STATIONS, STATIONS[1:]):
        if b[0] <= x <= a[0]:
            t = (a[0] - x) / (a[0] - b[0])
            return tuple(lerp(a[k], b[k], t) for k in range(1, 6))
    return STATIONS[-1][1:]


def on_surface(x, theta, out=0.0):
    """Point du fuselage, poussé de `out` hors de la peau."""
    w, zb, zt, nb, nt = station(x)
    y, z = superellipse(theta, w, zb, zt, nb, nt)
    # Normale approchée : dérivée de la courbe de section.
    e = 1e-3
    y1, z1 = superellipse(theta + e, w, zb, zt, nb, nt)
    ty, tz = y1 - y, z1 - z
    n = Vector((0, tz, -ty))
    if n.length < 1e-9:
        n = Vector((0, y, z - (zb + zt) / 2))
    n.normalize()
    # Le flanc droit est à −Y : la normale doit s'éloigner du centre.
    if n.dot(Vector((0, y, z - (zb + zt) / 2))) < 0:
        n = -n
    return Vector((x, y, z)) + n * out


def theta_at(x, z):
    """Angle du flanc droit (−Y) où la peau passe à la hauteur z."""
    w, zb, zt, nb, nt = station(x)
    z = min(max(z, zb + 1e-4), zt - 1e-4)
    lo, hi = -math.pi / 2, math.pi / 2
    for _ in range(40):
        mid = (lo + hi) / 2
        if superellipse(mid, w, zb, zt, nb, nt)[1] < z:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2


def span(x0, x1, step=0.08):
    n = max(1, math.ceil(abs(x0 - x1) / step))
    return [lerp(x0, x1, k / n) for k in range(n + 1)]


def patch(p, xs, lo, hi, color, out, n=1):
    """Pièce posée sur la peau : pour chaque x (du nez vers la queue),
    de l'angle `lo(x)` à `hi(x)` (croissant). Au moins deux pas par pas du
    fuselage : les cordes de la pièce restent hors de la peau."""
    widest = max(hi(x) - lo(x) for x in xs)
    n = max(n, math.ceil(widest / (math.pi / RING)))
    rows = [[on_surface(x, lerp(lo(x), hi(x), k / n), out) for k in range(n + 1)] for x in xs]
    p.grid(rows, color, flip=True)


def side_patch(p, x0, x1, zlo, zhi, color, out, sides=(1, -1), n=4):
    """Pièce du flanc entre deux hauteurs (`zlo`, `zhi` : nombres ou
    fonctions de x)."""
    flo = zlo if callable(zlo) else (lambda x, v=zlo: v)
    fhi = zhi if callable(zhi) else (lambda x, v=zhi: v)
    xs = span(x0, x1)
    for side in sides:
        if side < 0:
            patch(p, xs, lambda x: theta_at(x, flo(x)), lambda x: theta_at(x, fhi(x)), color, out, n)
        else:
            patch(p, xs, lambda x: math.pi - theta_at(x, fhi(x)), lambda x: math.pi - theta_at(x, flo(x)), color, out, n)


NOSE = 2.84


def band(x):
    """Haut du bas coloré : droit le long de la cabine, relevé au nez."""
    return lerp(1.0, 1.22, smooth((x - 2.1) / 0.72))


def build_fuselage(p, liv):
    rows = [section(st) for st in STATIONS]
    p.grid(rows, liv["body"], closed=True, flip=True)
    p.poly(rows[0], liv["lower"])
    p.poly(rows[-1][::-1], liv["body"])
    # Livrée : ventre (d'un flanc à l'autre par le dessous) et filet ; ils
    # remontent vers le nez, sous le pare-brise.
    # Cône de nez entier dans la couleur du bas.
    patch(p, span(3.0, NOSE, 0.03), lambda x: -math.pi / 2, lambda x: 3 * math.pi / 2, liv["lower"], 0.004)
    belly = [x for x in span(NOSE, -2.55) if station(x)[1] < band(x)]
    patch(p, belly, lambda x: math.pi - theta_at(x, band(x)), lambda x: 2 * math.pi + theta_at(x, band(x)), liv["lower"], 0.004)
    line = [x for x in span(NOSE, -2.35) if station(x)[1] < band(x) + 0.1]
    side_patch(p, line[0], line[-1], lambda x: max(band(x), station(x)[1] + 0.01), lambda x: band(x) + 0.1, liv["line"], 0.006)
    # Pare-brise : deux vitres bombées de part et d'autre du montant central.
    xs = span(NOSE - 0.01, 1.3, 0.06)
    low = lambda x: lerp(band(x) + 0.13, 1.52, smooth((NOSE - x) / 1.5))
    patch(p, xs, lambda x: theta_at(x, low(x)), lambda x: math.pi / 2 - 0.05, GLASS, 0.009, 8)
    patch(p, xs, lambda x: math.pi / 2 + 0.05, lambda x: math.pi - theta_at(x, low(x)), GLASS, 0.009, 8)
    # Vitres de menton, dans le bas coloré.
    side_patch(p, 2.68, 2.15, lambda x: station(x)[1] + 0.13, lambda x: band(x) - 0.05, GLASS, 0.009)
    # Vitres des portes : pilote (bord avant incliné) et porte coulissante.
    side_patch(p, 1.18, 0.36, 1.46, lambda x: lerp(2.04, 2.08, (1.18 - x) / 0.82), GLASS, 0.009)
    side_patch(p, 0.02, -1.18, 1.46, 2.06, GLASS, 0.009)
    # Joints des portes : montants et seuils (fines bandes sombres).
    for x in (1.26, 0.25, 0.13, -1.3):
        side_patch(p, x + 0.012, x - 0.012, 0.74, 2.14, FRAME, 0.011, n=6)
    side_patch(p, 1.26, -1.3, 2.13, 2.155, FRAME, 0.011, n=1)
    side_patch(p, 1.26, -1.3, 0.735, 0.76, FRAME, 0.011, n=1)
    # Rail de la porte coulissante, poignées.
    side_patch(p, 0.1, -1.75, 2.18, 2.205, METAL, 0.013, n=1)
    for x in (0.42, -1.12):
        side_patch(p, x, x - 0.14, 1.33, 1.36, DARK, 0.013, n=1)
    return rows


# -- capot moteur, mât, prises d'air -----------------------------------------------

DECK = [
    # (x, demi-largeur, bas, haut)
    (1.05, 0.02, 2.33, 2.36),
    (0.95, 0.3, 2.3, 2.6),
    (0.75, 0.48, 2.3, 2.82),
    (0.45, 0.56, 2.3, 2.93),
    (0.0, 0.6, 2.3, 2.98),
    (-0.6, 0.6, 2.3, 2.98),
    (-1.3, 0.58, 2.3, 2.95),
    (-1.9, 0.5, 2.26, 2.86),
    (-2.4, 0.38, 2.12, 2.66),
    (-2.9, 0.27, 1.98, 2.38),
    (-3.4, 0.2, 1.92, 2.16),
    (-3.75, 0.12, 1.92, 2.04),
]


def build_deck(p, liv):
    rows = []
    for x, w, zb, zt in DECK:
        ring = []
        for k in range(RING // 2 + 1):
            th = math.pi * k / (RING // 2)
            y, z = superellipse(th, w, zb - (zt - zb), zt, 2.0, 3.2)
            ring.append((x, y, max(z, zb)))
        rows.append(ring)
    p.grid(rows, liv["deck"], flip=True)
    p.poly(rows[-1][::-1], liv["deck"])
    # Prises d'air (de part et d'autre, derrière le mât) et grilles.
    for side in (1, -1):
        for x0, x1 in ((-0.35, -0.95), (-1.05, -1.65)):
            # Grille en léger relief sur le flanc du capot, cadre clair.
            y0 = min(deck_side(x0, 2.6, 1, 0).y, deck_side(x1, 2.6, 1, 0).y)
            a, b = side * (y0 - 0.03), side * (y0 + 0.02)
            p.box(x1, x0, min(a, b), max(a, b), 2.42, 2.74, liv["deck"], bottom=True)
            for k in range(4):
                z = 2.46 + k * 0.07
                c, d = side * (y0 + 0.021), side * (y0 + 0.03)
                p.box(x1 + 0.04, x0 - 0.04, min(c, d), max(c, d), z, z + 0.045, GRILLE)
        # Tuyères : deux petits tubes vers l'arrière, en haut.
        a = Vector((-2.15, side * 0.3, 2.74))
        p.tube([a, a + Vector((-0.38, side * 0.08, 0.1))], 0.12, DARK, n=10, cap=True)
    # Mât et moyeu fixe.
    p.cyl(HUB[0], 0, 2.95, HUB[2] - 0.12, 0.2, METAL, n=14)
    p.cyl(HUB[0], 0, 2.95, 3.05, 0.34, liv["deck"], n=16)


def deck_side(x, z, side, out):
    for a, b in zip(DECK, DECK[1:]):
        if b[0] <= x <= a[0]:
            t = (a[0] - x) / (a[0] - b[0])
            w = lerp(a[1], b[1], t)
            zb, zt = lerp(a[2], b[2], t), lerp(a[3], b[3], t)
            best = None
            for k in range(91):
                th = math.radians(k)
                y, zz = superellipse(th, w, zb - (zt - zb), zt, 2.0, 3.2)
                if best is None or abs(zz - z) < abs(best[1] - z):
                    best = (abs(y), zz)
            return Vector((x, side * (best[0] + out), best[1]))
    raise ValueError(x)


# -- queue : carénage du rotor, dérive, stabilisateur ---------------------------------

def airfoil(chord, thick, n=8):
    """Profil symétrique : points (c, t) du bord d'attaque au bord de fuite, puis retour."""
    up = []
    for k in range(n + 1):
        c = (1 - math.cos(math.pi * k / n)) / 2
        t = 5 * thick * (0.2969 * math.sqrt(c) - 0.126 * c - 0.3516 * c * c + 0.2843 * c ** 3 - 0.1036 * c ** 4)
        up.append((c * chord, t * chord))
    low = [(c, -t) for c, t in up[-2:0:-1]]
    return up + low


def build_tail(p, liv):
    cx, _, cz = TAIL
    # Carénage : anneau épais (tore aplati en Y), percé.
    n = 28
    rows = []
    for i in range(n + 1):
        a = 2 * math.pi * i / n
        ring = []
        # Profil de la paroi en coupe (r, y) : intérieur, lèvre, extérieur.
        for r, y in ((TAIL_R, -0.13), (TAIL_R + 0.03, -0.17), (TAIL_R + 0.2, -0.15), (TAIL_R + 0.24, 0.0),
                     (TAIL_R + 0.2, 0.15), (TAIL_R + 0.03, 0.17), (TAIL_R, 0.13), (TAIL_R - 0.01, 0.0)):
            ring.append((cx + r * math.cos(a), y, cz + r * math.sin(a)))
        rows.append(ring)

    def duct(i, j, c):
        return liv["body"] if j in (2, 3, 4) else DARK
    p.grid(rows, duct, closed=True)
    # Dérive au-dessus du carénage, en flèche, saumon coloré.
    prof = airfoil(1.0, 0.11)
    sections = [(-6.55, 1.95, 1.5, 0.12), (-6.85, 2.75, 1.25, 0.12), (-7.35, 3.35, 0.95, 0.11), (-7.75, 3.62, 0.7, 0.1)]
    rows = []
    for xl, z, chord, th in sections:
        rows.append([(xl - c * chord, t * chord * th / 0.11, z) for c, t in prof])

    def fin_color(i, j, c):
        return liv["tail_tip"] if c.z > 3.3 else liv["body"]
    p.grid(rows, fin_color, closed=True)
    p.poly(rows[-1][::-1], liv["tail_tip"])
    # Quille sous le carénage.
    rows = []
    for xl, z, chord in ((-6.7, 1.55, 1.3), (-7.0, 1.2, 0.9), (-7.3, 1.05, 0.5)):
        rows.append([(xl - c * chord, t * chord * 0.9, z) for c, t in prof])
    p.grid(rows[::-1], liv["body"], closed=True)
    p.poly(rows[-1], liv["body"])
    # Stabilisateur horizontal à plaques d'extrémité.
    for side in (1, -1):
        rows = []
        for yy, chord in ((0.15, 0.78), (1.05, 0.66)):
            rows.append([(-5.05 - c * chord, side * yy, 2.0 + t * chord) for c, t in prof])
        p.grid(rows if side > 0 else rows[::-1], liv["body"], closed=True)
        p.poly(rows[-1] if side > 0 else rows[-1][::-1], liv["body"])
        ep = []
        for zz, chord in ((1.8, 0.5), (2.28, 0.42)):
            ep.append([(-5.13 - c * chord, side * (1.06 + t * chord * 0.7), zz) for c, t in prof])
        p.grid(ep if side < 0 else ep[::-1], liv["tail_tip"], closed=True)
        p.poly(ep[-1] if side < 0 else ep[-1][::-1], liv["tail_tip"])
        p.poly(ep[0][::-1] if side < 0 else ep[0], liv["tail_tip"])
    # Moyeu et bras du rotor de queue (fixes).
    hub = [(cx, -0.06 + 0.12 * k / 1, cz) for k in range(2)]
    p.tube(hub, 0.09, METAL, n=10, cap=True)
    for a in (math.radians(20), math.radians(140), math.radians(260)):
        p.tube([(cx, 0.05, cz), (cx + TAIL_R * math.cos(a), 0.05, cz + TAIL_R * math.sin(a))], 0.025, DARK, n=4)


# -- patins ----------------------------------------------------------------------------

def build_skids(p):
    for side in (1, -1):
        y = side * 1.02
        # Patin : tube relevé à l'avant, embout arrière.
        path = [(-1.95, y, 0.06), (-1.2, y, 0.05), (0.0, y, 0.05), (1.2, y, 0.05), (1.62, y, 0.09),
                (1.86, y, 0.2), (1.98, y, 0.36)]
        p.tube(path, 0.05, SKID, n=10, cap=True)
        # Marche sous la porte.
        p.box(0.25, 0.85, y - side * 0.12 - 0.11, y - side * 0.12 + 0.11, 0.42, 0.46, DARK, bottom=True)
    # Traverses arquées, de patin à patin, sous le plancher.
    for x in (0.95, -1.05):
        path = []
        for k in range(11):
            t = k / 10
            yy = lerp(-1.02, 1.02, t)
            zz = 0.05 + 0.5 * math.sin(math.pi * t) ** 0.6
            path.append((x, yy, zz))
        p.tube(path, 0.045, SKID, n=8)


# -- détails ---------------------------------------------------------------------------

def light(p, c, color, r=0.06):
    p.ellipsoid(c, r, r, r, color, lat=3, lon=8)


def build_details(p, liv, kind):
    light(p, (-5.4, 1.12, 2.03), NAV_GREEN)
    light(p, (-5.4, -1.12, 2.03), NAV_RED)
    light(p, (-7.78, 0.0, 3.66), WHITE_LIGHT, 0.05)
    # Gyrophare sur le capot, feu à éclats sous le ventre.
    light(p, (-1.6, 0.0, 2.95), BEACON, 0.07)
    light(p, (-0.4, 0.0, 0.56), BEACON, 0.07)
    # Antennes.
    p.strut((-2.6, 0.0, 2.55), (-2.85, 0.0, 2.95), 0.012, DARK, n=4)
    p.strut((-0.9, 0.0, 0.6), (-1.1, 0.0, 0.32), 0.01, DARK, n=4)
    # Coupe-câbles au-dessus du pare-brise et sous le nez.
    p.strut((1.45, 0.0, 2.36), (1.2, 0.0, 2.62), 0.02, METAL, n=4)
    p.strut((2.62, 0.0, 0.72), (2.4, 0.0, 0.48), 0.02, METAL, n=4)
    # Essuie-glace.
    for side in (1, -1):
        p.strut((2.2, side * 0.25, 1.68), (2.05, side * 0.45, 1.98), 0.01, DARK, n=3)
    # Rétroviseur / sonde Pitot.
    p.strut((2.75, 0.2, 1.36), (3.05, 0.2, 1.36), 0.012, METAL, n=4)
    if kind == "sante":
        # Treuil au-dessus de la porte droite.
        a = Vector((-0.1, -0.86, 2.3))
        p.tube([a, a + Vector((0.0, -0.45, 0.02))], 0.05, METAL, n=8)
        p.box(-0.35, 0.15, -1.36, -1.2, 2.18, 2.42, liv["deck"], bottom=True)
        # Feu d'atterrissage orientable.
        light(p, (1.9, -0.2, 0.62), WHITE_LIGHT, 0.08)
    elif kind == "police":
        # Boule caméra sous le nez, phare de recherche sur le patin droit.
        p.strut((2.3, 0.0, 0.7), (2.3, 0.0, 0.58), 0.05, METAL, n=8)
        p.ellipsoid((2.3, 0.0, 0.42), 0.17, 0.17, 0.17, (0.12, 0.13, 0.15), lat=5, lon=12)
        p.poly([(2.47, -0.09, 0.36), (2.47, 0.09, 0.36), (2.47, 0.09, 0.5), (2.47, -0.09, 0.5)][::-1], GLASS)
        p.tube([(1.0, -1.02, 0.38), (1.4, -1.02, 0.38)], 0.12, METAL, n=12, cap=True)
        light(p, (1.4, -1.02, 0.38), WHITE_LIGHT, 0.1)
        p.strut((1.15, -1.02, 0.1), (1.15, -1.02, 0.3), 0.02, METAL, n=4)
    else:
        # Crochet sous le ventre, phare.
        p.box(HOOK[0] - 0.12, HOOK[0] + 0.12, -0.1, 0.1, HOOK[2], 0.6, METAL, bottom=True)
        light(p, (1.9, 0.0, 0.62), WHITE_LIGHT, 0.08)


def make_body(kind):
    liv = LIVERIES[kind]
    p = Prop()
    build_fuselage(p, liv)
    build_deck(p, liv)
    build_tail(p, liv)
    build_skids(p)
    build_details(p, liv, kind)
    return p


# -- pièces mobiles --------------------------------------------------------------------

def make_rotor():
    """Rotor principal : moyeu, quatre pales vrillées à extrémité en flèche.
    Origine au moyeu ; les pales tombent un peu (au repos, à l'écran)."""
    p = Prop()
    p.cyl(0, 0, -0.12, 0.12, 0.2, METAL, n=14)
    p.ellipsoid((0, 0, 0.12), 0.2, 0.2, 0.1, METAL, lat=3, lon=14, z_from=0.0)
    prof = airfoil(1.0, 0.12, n=5)
    for k in range(4):
        a = math.pi / 4 + k * math.pi / 2
        d = Vector((math.cos(a), math.sin(a), 0))
        t = Vector((-math.sin(a), math.cos(a), 0))
        # Bras et pied de pale.
        p.tube([d * 0.15, d * 0.62], 0.06, METAL, n=8)
        rows = []
        spans = [(0.6, 0.22, 0.0), (0.9, 0.3, -1.0), (2.5, 0.3, -4.0), (4.2, 0.3, -6.5), (4.85, 0.3, -7.5), (ROTOR_R, 0.18, -8.0)]
        for r, chord, twist in spans:
            droop = -0.04 * (r / ROTOR_R) ** 2
            sweep = 0.12 if r > 4.9 else 0.0
            tw = math.radians(twist * 0.6)
            ring = []
            for c, th in prof:
                cc = (c - 0.25) * chord
                # Bord d'attaque vers −t (sens de rotation trigonométrique vu du dessus).
                off = -t * cc * math.cos(tw) + Vector((0, 0, th * chord + cc * math.sin(tw)))
                ring.append(d * r - t * sweep + off + Vector((0, 0, droop)))
            rows.append(ring)

        def col(i, j, c, rr=[s[0] for s in spans]):
            return BLADE_TIP if i == len(rr) - 2 else BLADE
        p.grid(rows, col, closed=True, flip=True)
        p.poly(rows[-1][::-1], BLADE_TIP)
        p.poly(rows[0], BLADE)
    return p


def make_tail_rotor():
    """Dix pales fines dans le carénage, origine au centre, axe Y."""
    p = Prop()
    for k in range(10):
        a = 2 * math.pi * k / 10 + 0.17 * (k % 3)
        d = Vector((math.cos(a), 0, math.sin(a)))
        t = Vector((-math.sin(a), 0, math.cos(a)))
        q = [d * 0.08 - t * 0.05 + Vector((0, 0.03, 0)), d * (TAIL_R - 0.03) - t * 0.04 + Vector((0, 0.02, 0)),
             d * (TAIL_R - 0.03) + t * 0.04 - Vector((0, 0.02, 0)), d * 0.08 + t * 0.05 - Vector((0, 0.03, 0))]
        p.twin(q, DARK)
    p.tube([(0, -0.09, 0), (0, 0.09, 0)], 0.08, METAL, n=10, cap=True)
    return p


def make_bucket():
    """Seau à eau souple sous son élingue, origine au crochet."""
    p = Prop()
    length = 9.0
    top = -length
    # Élingue.
    p.strut((0, 0, 0), (0, 0, top + 0.6), 0.025, DARK, n=4)
    # Suspentes vers le cerclage.
    for k in range(8):
        a = 2 * math.pi * k / 8
        p.strut((0, 0, top + 0.6), (0.62 * math.cos(a), 0.62 * math.sin(a), top - 0.2), 0.012, DARK, n=3)
    # Seau : cône tronqué orange, fond gris, cerclage.
    rows = []
    for z, r in ((top - 0.2, 0.62), (top - 0.45, 0.66), (top - 1.15, 0.6), (top - 1.4, 0.48)):
        rows.append([(r * math.cos(2 * math.pi * k / 16), r * math.sin(2 * math.pi * k / 16), z) for k in range(16)])
    p.grid(rows, lambda i, j, c: (0.95, 0.45, 0.05) if i < 2 else (0.85, 0.38, 0.04), closed=True, flip=True)
    p.poly(rows[-1][::-1], (0.3, 0.3, 0.3))
    p.poly(rows[0], (0.08, 0.15, 0.25))
    p.cyl(0, 0, top - 0.24, top - 0.16, 0.64, METAL, n=16, cap=False)
    return p


BUILDERS = (
    ("helico_sante", lambda: make_body("sante")),
    ("helico_police", lambda: make_body("police")),
    ("helico_pompiers", lambda: make_body("pompiers")),
    ("helico_rotor", make_rotor),
    ("helico_queue", make_tail_rotor),
    ("helico_seau", make_bucket),
)


def assemble(name, coll, mat, offset):
    """Planche : un fuselage avec ses rotors en place."""
    objs = []
    body = dict(BUILDERS)[name]().to_object(name)
    objs.append(body)
    rotor = make_rotor().to_object(name + "_rotor")
    rotor.location = Vector(HUB)
    tail = make_tail_rotor().to_object(name + "_queue")
    tail.location = Vector(TAIL)
    objs += [rotor, tail]
    for o in objs:
        bpy.context.scene.collection.objects.unlink(o)
        coll.objects.link(o)
        o.data.materials.append(mat)
        o.location += offset
    return objs


def preview():
    """Blender ouvert : planche des trois livrées."""
    old = bpy.data.collections.get("Helicos")
    if old:
        for o in list(old.objects):
            bpy.data.objects.remove(o)
        bpy.data.collections.remove(old)
    coll = bpy.data.collections.new("Helicos")
    bpy.context.scene.collection.children.link(coll)
    mat = vertex_color_material("helicos_vc")
    for k, name in enumerate(("helico_sante", "helico_police", "helico_pompiers")):
        assemble(name, coll, mat, Vector((0, k * 13.0, 0)))


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    os.makedirs(OUT_DIR, exist_ok=True)
    for name, builder in BUILDERS:
        obj = builder().to_object(name)
        export(obj, os.path.join(OUT_DIR, f"{name}.glb"))
        tris = sum(len(f.vertices) - 2 for f in obj.data.polygons)
        print("objet", name, tris, "triangles", tuple(round(d, 2) for d in obj.dimensions))


if __name__ == "__main__" and bpy.app.background and "--preview" not in ARGS:
    main()
elif not bpy.app.background:
    preview()
