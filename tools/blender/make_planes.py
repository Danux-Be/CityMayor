"""Avions de CityMayor (Blender), modélisés ici d'après photos.

    blender -b --factory-startup --python tools/blender/make_planes.py -- crates/render/assets/planes

Sans `-b` (Blender ouvert), le script pose les trois avions côte à côte dans
la scène, sans rien exporter : c'est la planche de travail.

Références (Wikimedia Commons, silhouettes et proportions seulement, sans
marque ni livrée ; la livrée est celle d'une compagnie inventée, blanche à
filet sarcelle et dérive bleu nuit) :
  tourisme   Cessna 172 (N12774, profil) : aile haute haubanée, train fixe
             tricycle, cabine vitrée, long cône de queue relevé, hélice
             bipale
  regional   ATR 72-600 (Air Serbia à Zagreb, profil ; Uni Air au roulage) :
             aile haute droite sur un carénage dorsal, deux turbopropulseurs
             à hélice à six pales, empennage en T, train principal dans des
             nacelles de fuselage, queue très relevée
  long       Airbus A330 (Air China en approche, profil) : aile basse en
             flèche à winglets, deux réacteurs sous l'aile, empennage
             classique, bogies à quatre roues

Produit (glTF binaire, couleur par coin, sans texture ni matériau) :
tourisme.glb (8 m), regional.glb (27 m), long_courrier.glb (59 m).

Mètres, Z vers le haut (Y une fois en glTF), nez vers +X, gauche vers +Y.
Origine au sol sous le train principal : le jeu y fait pivoter l'avion à la
rotation. Les faces regardent vers l'extérieur (le jeu élimine l'envers) ;
ce qui est mince (pales) est doublé. Déterministe.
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
from prop_kit import Prop, export, lerp, vertex_color_material  # noqa: E402

ARGS = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT_DIR = os.path.abspath(ARGS[0] if ARGS else "planes")

WHITE = (0.94, 0.95, 0.95)
BELLY = (0.74, 0.76, 0.78)
TEAL = (0.0, 0.42, 0.5)
NAVY = (0.04, 0.1, 0.24)
RED = (0.72, 0.08, 0.07)
WING = (0.76, 0.78, 0.8)
WALKWAY = (0.62, 0.64, 0.66)
GLASS = (0.05, 0.07, 0.1)
COCKPIT = (0.03, 0.04, 0.06)
DOOR = (0.82, 0.83, 0.84)
ENGINE = (0.86, 0.87, 0.88)
METAL = (0.6, 0.62, 0.64)
DARK = (0.1, 0.1, 0.11)
TYRE = (0.05, 0.05, 0.055)
BLADE = (0.12, 0.12, 0.13)
TIP = (0.9, 0.75, 0.1)
NAV_RED = (0.9, 0.05, 0.05)
NAV_GREEN = (0.05, 0.8, 0.2)


# -- fuselage -------------------------------------------------------------------


class Fuselage:
    """Corps lofté : anneaux du nez (x = x_nose) à la queue. `nose`, `tail`
    sont des fractions de la longueur ; la queue se relève par le dessous,
    le dessus reste presque droit."""

    def __init__(self, length, radius, x_nose, zc, nose=0.12, tail=0.3, tail_r=0.12, width=1.0, height=1.04,
                 droop=0.12, top_drop=0.15, n=18):
        self.L, self.R, self.x_nose, self.zc = length, radius, x_nose, zc
        self.nose, self.tail, self.tail_r = nose, tail, tail_r
        self.w, self.h, self.droop, self.top_drop, self.n = width, height, droop, top_drop, n

    def u_of(self, x):
        return (self.x_nose - x) / self.L

    def r(self, u):
        if u < self.nose:
            t = u / self.nose
            return self.R * max(0.04, math.sqrt(max(0.0, 1 - (1 - t) ** 2.2)))
        if u > 1 - self.tail:
            s = (u - (1 - self.tail)) / self.tail
            return self.R * (1 - (1 - self.tail_r) * s ** 1.35)
        return self.R

    def z(self, u):
        if u < self.nose:
            t = u / self.nose
            return self.zc - self.droop * self.R * (1 - t) ** 2
        if u > 1 - self.tail:
            s = (u - (1 - self.tail)) / self.tail
            # Le dessus descend un peu ; le dessous remonte.
            return self.zc + (self.R - self.r(u)) * self.h - self.top_drop * self.R * s ** 2
        return self.zc

    def point(self, u, theta, out=0.0):
        r = self.r(u) + out
        return (self.x_nose - u * self.L, r * self.w * math.cos(theta), self.z(u) + r * self.h * math.sin(theta))

    def stations(self):
        us = [0.0, 0.004, 0.012, 0.025, 0.04, 0.06, 0.085]
        us += [self.nose * k for k in (0.75, 1.0) if self.nose * k > us[-1] + 0.005]
        a, b = self.nose + 0.04, 1 - self.tail
        us += [a + (b - a) * k / 6 for k in range(7) if a + (b - a) * k / 6 > us[-1] + 0.005]
        us += [b + self.tail * k / 8 for k in range(1, 9)]
        return us

    def build(self, p, livery):
        us = self.stations()
        rows = [[self.point(u, 2 * math.pi * k / self.n) for k in range(self.n)] for u in us]

        def color(i, j, c):
            u = (us[i] + us[i + 1]) / 2
            dz = (c.z - self.z(u)) / (self.r(u) * self.h)
            return livery(u, dz)

        p.grid(rows, color, closed=True)
        # Bout de queue : un petit disque.
        p.poly([self.point(1.0, 2 * math.pi * k / self.n) for k in range(self.n)][::-1], livery(1.0, 0.0))

    def side_point(self, x, dz, side, out=0.02):
        """Point du flanc (`dz` : hauteur relative au rayon, `side` : ±1)."""
        u = self.u_of(x)
        r, z0 = self.r(u), self.z(u)
        s = max(-0.99, min(0.99, dz))
        return Vector((x, side * (r * self.w * math.sqrt(1 - s * s) + out), z0 + r * self.h * s))

    def side_rect(self, p, x0, x1, dz0, dz1, color, sides=(1, -1), out=0.02):
        """Rectangle posé sur le flanc (hublot, porte)."""
        for side in sides:
            a, b = self.side_point(x0, dz0, side, out), self.side_point(x1, dz0, side, out)
            c, d = self.side_point(x1, dz1, side, out), self.side_point(x0, dz1, side, out)
            # De face, côté +Y : x vers la droite, z vers le haut ; la
            # normale doit regarder vers l'extérieur.
            p.poly([a, b, c, d] if side > 0 else [a, d, c, b], color)

    def stripe(self, p, x0, x1, dz0, dz1, color, step=0.8, out=0.012):
        """Filet de livrée le long du flanc, en bandes de `step` mètres."""
        n = max(1, int(abs(x0 - x1) / step))
        for k in range(n):
            a, b = lerp(x0, x1, k / n), lerp(x0, x1, (k + 1) / n)
            self.side_rect(p, a, b, dz0, dz1, color, out=out)

    def windows(self, p, x0, x1, step, dz, w, h, color=GLASS, skip=()):
        k, x = 0, x0
        while x > x1:
            if all(abs(x - s) > 0.9 for s in skip):
                self.side_rect(p, x + w / 2, x - w / 2, dz - h / 2, dz + h / 2, color)
            k += 1
            x = x0 - k * step

    def panes(self, p, x0, x1, thetas, color=COCKPIT, out=0.025):
        """Vitres sur la surface du nez : de x0 à x1, entre les angles
        donnés (deux par vitre)."""
        u0, u1 = self.u_of(x0), self.u_of(x1)
        for t0, t1 in thetas:
            rows = [[self.point(u, lerp(t0, t1, k / 2), out) for k in range(3)] for u in (u0, (u0 + u1) / 2, u1)]
            p.grid(rows, color)


def livery_airliner(belly=BELLY):
    def color(u, dz):
        return belly if dz < -0.62 else WHITE
    return color


def cheatline(p, f, x0, x1, step):
    """Filet sarcelle sous les hublots, liseré bleu nuit dessous."""
    f.stripe(p, x0, x1, -0.18, -0.04, TEAL, step)
    f.stripe(p, x0, x1, -0.27, -0.18, NAVY, step)


# -- surfaces portantes ---------------------------------------------------------

UPPER = [(0.0, 0.0), (0.03, 0.5), (0.12, 0.86), (0.3, 1.0), (0.6, 0.72), (0.85, 0.32), (1.0, 0.03)]
LOWER = [(0.85, -0.1), (0.6, -0.32), (0.3, -0.48), (0.12, -0.42), (0.03, -0.28)]
SYMMETRIC = [(0.0, 0.0), (0.05, 0.55), (0.2, 0.92), (0.35, 1.0), (0.65, 0.7), (1.0, 0.05)]


def section(profile_up, profile_low):
    return profile_up + profile_low


def surface(p, sections, place, color, flip=False, cap=True, profile=None):
    """Surface portante : `sections` = [(s, corde, épaisseur relative)] de
    l'emplanture au saumon ; `place(s, c, t)` → point (c : fraction de
    corde depuis le bord d'attaque, t : demi-épaisseur signée en mètres)."""
    prof = profile or (UPPER + LOWER)
    rows = []
    for s, chord, thick in sections:
        rows.append([place(s, c, t * thick * chord * 0.5, chord) for c, t in prof])
    p.grid(rows, color, closed=True, flip=flip)
    if cap:
        p.twin(rows[-1], color)
    return rows


def wing(p, root, half_span, sections, sweep, dihedral, color, side, profile=None, cap=True):
    """Aile (ou plan horizontal) d'un côté : `root` = bord d'attaque à
    l'emplanture (x, y, z), `sweep` et `dihedral` en degrés."""
    rx, ry, rz = root
    ts, td = math.tan(math.radians(sweep)), math.tan(math.radians(dihedral))

    def place(s, c, t, chord):
        d = s * half_span
        return (rx - d * ts - c * chord, side * (ry + d), rz + d * td + t)

    return surface(p, sections, place, color, flip=side < 0, profile=profile, cap=cap)


def fin(p, root, height, sections, sweep, color, side=0.0, cant=0.0):
    """Dérive (ou winglet) : vers le haut depuis `root` = bord d'attaque au
    pied (x, y, z) ; `cant` incline vers l'extérieur (degrés)."""
    rx, ry, rz = root
    ts, tc = math.tan(math.radians(sweep)), math.sin(math.radians(cant))

    def place(s, c, t, chord):
        h = s * height
        return (rx - h * ts - c * chord, ry + t + side * h * tc, rz + h)

    return surface(p, sections, place, color, flip=True, profile=SYMMETRIC + [(c, -t) for c, t in SYMMETRIC[::-1][1:-1]])


def wing_point(root, half_span, sweep, dihedral, s, c, chord, side):
    rx, ry, rz = root
    d = s * half_span
    return (rx - d * math.tan(math.radians(sweep)) - c * chord, side * (ry + d), rz + d * math.tan(math.radians(dihedral)))


# -- pièces tournées ------------------------------------------------------------


def lathe(p, profile, y, z, color, n=14, cap_front=None, cap_back=None):
    """Corps de révolution autour d'un axe parallèle à X : `profile` =
    [(x, r)] de l'avant vers l'arrière ; `color` fixe ou `color(i)`."""
    rows = [[(x, y + r * math.cos(2 * math.pi * k / n), z + r * math.sin(2 * math.pi * k / n)) for k in range(n)] for x, r in profile]
    p.grid(rows, (lambda i, j, c: color(i)) if callable(color) else color, closed=True)
    if cap_front:
        p.poly(rows[0][::-1], cap_front)
    if cap_back:
        p.poly(rows[-1], cap_back)
    return rows


def disc(p, x, y, z, r, color, facing=1, n=14):
    ring = [(x, y + r * math.cos(2 * math.pi * k / n), z + r * math.sin(2 * math.pi * k / n)) for k in range(n)]
    p.poly(ring[::-1] if facing > 0 else ring, color)


def wheel(p, x, y, z, r, w, color=TYRE, hub=METAL):
    """Roue d'axe Y, posée à z (centre)."""
    p.tube([(x, y - w / 2, z), (x, y + w / 2, z)], r, color, n=12, cap=True)
    for s in (-1, 1):
        ring = [(x + r * 0.55 * math.cos(2 * math.pi * k / 8), y + s * (w / 2 + 0.01), z + r * 0.55 * math.sin(2 * math.pi * k / 8)) for k in range(8)]
        p.poly(ring if s > 0 else ring[::-1], hub)


def propeller(p, x, y, z, radius, blades, chord, spinner, color=BLADE, phase=0.0):
    """Hélice dans le plan Y-Z à x, cône d'hélice vers l'avant."""
    lathe(p, [(x + spinner * 1.6, 0.02), (x + spinner * 1.1, spinner * 0.6), (x + spinner * 0.4, spinner * 0.95), (x - spinner * 0.2, spinner)],
          y, z, WHITE, n=12, cap_back=WHITE)
    for k in range(blades):
        a = phase + 2 * math.pi * k / blades
        d = Vector((0, math.cos(a), math.sin(a)))
        t = Vector((0, -math.sin(a), math.cos(a)))
        base = Vector((x, y, z))
        pts = []
        for f, wscale in ((spinner * 0.8, 0.7), (radius * 0.55, 1.0), (radius * 0.86, 0.75), (radius * 0.97, 0.6)):
            pts.append((base + d * f + t * chord * wscale * 0.5 + Vector((0.03, 0, 0)), base + d * f - t * chord * wscale * 0.5 - Vector((0.03, 0, 0))))
        rows = [[a_, b_] for a_, b_ in pts]
        for i in range(len(rows) - 1):
            q = [rows[i][0], rows[i + 1][0], rows[i + 1][1], rows[i][1]]
            col = TIP if i == len(rows) - 2 else color
            p.twin(q, col)


def light(p, x, y, z, color, r=0.12):
    p.ellipsoid((x, y, z), r, r, r, color, lat=3, lon=6)


def box(p, x0, x1, y0, y1, z0, z1, color):
    p.box(x0, x1, y0, y1, z0, z1, color, bottom=True)


# -- tourisme -------------------------------------------------------------------


def make_light():
    """Monomoteur de tourisme (8,3 m, 11 m d'envergure)."""
    p = Prop()
    f = Fuselage(8.3, 0.62, 3.25, 1.36, nose=0.2, tail=0.6, tail_r=0.16, width=0.82, height=1.22, droop=0.05, top_drop=0.55, n=14)

    f.build(p, lambda u, dz: WHITE)
    f.stripe(p, 1.9, -4.6, -0.1, 0.02, NAVY, 0.4)
    f.stripe(p, 1.9, -4.6, -0.2, -0.1, RED, 0.4)
    # Vitres : pare-brise, deux grandes vitres de côté, lunette arrière.
    f.panes(p, 1.55, 0.95, [(math.radians(28), math.radians(86)), (math.radians(94), math.radians(152))], GLASS)
    f.side_rect(p, 0.95, 0.1, 0.3, 0.86, GLASS)
    f.side_rect(p, 0.0, -0.75, 0.3, 0.8, GLASS)
    f.panes(p, -0.8, -1.5, [(math.radians(55), math.radians(125))], GLASS)
    # Aile haute sur le toit de la cabine, saumons arrondis.
    root, half, sweep, dih = (1.1, 0.0, 2.13), 5.5, 0.0, 1.7
    for side in (1, -1):
        wing(p, root, half, [(0.0, 1.62, 0.15), (0.48, 1.62, 0.14), (1.0, 1.12, 0.12)], sweep, dih, WHITE, side)
        tip = wing_point(root, half, sweep, dih, 1.0, 0.1, 1.12, side)
        light(p, tip[0] - 0.02, tip[1] + side * 0.03, tip[2], NAV_GREEN if side < 0 else NAV_RED, 0.06)
        # Hauban.
        a = (0.35, side * 0.48, 0.92)
        b = wing_point(root, half, sweep, dih, 0.5, 0.45, 1.62, side)
        p.strut(a, (b[0], b[1], b[2] - 0.05), 0.045, WHITE, n=6)
    # Empennage : dérive en flèche, plan horizontal.
    fin(p, (-3.5, 0.0, 1.88), 1.25, [(0.0, 1.55, 0.12), (1.0, 0.72, 0.1)], 38, WHITE)
    for side in (1, -1):
        wing(p, (-4.15, 0.05, 1.62), 1.75, [(0.0, 1.1, 0.1), (1.0, 0.75, 0.09)], 6, 0, WHITE, side)
    # Capot, hélice bipale.
    propeller(p, 3.32, 0.0, 1.38, 0.95, 2, 0.16, 0.2, phase=math.radians(70))
    # Train fixe tricycle.
    wheel(p, 2.35, 0.0, 0.2, 0.2, 0.13)
    p.strut((2.38, 0.0, 0.2), (2.55, 0.0, 0.92), 0.04, METAL, n=6)
    for side in (1, -1):
        wheel(p, 0.0, side * 1.18, 0.25, 0.25, 0.16)
        p.strut((0.0, side * 1.08, 0.27), (0.1, side * 0.4, 0.78), 0.035, WHITE, n=6)
    light(p, f.x_nose - 8.3 + 0.05, 0.0, 1.95, NAV_RED, 0.05)
    return p


# -- régional -------------------------------------------------------------------


def make_regional():
    """Turbopropulseur régional (27 m, 27 m d'envergure, empennage en T)."""
    p = Prop()
    f = Fuselage(27.2, 1.36, 14.0, 2.33, nose=0.1, tail=0.32, tail_r=0.1, width=0.95, height=1.04, droop=0.16, top_drop=0.2)
    f.build(p, livery_airliner())
    cheatline(p, f, 12.6, -9.5, 0.7)
    f.windows(p, 9.6, -7.8, 0.78, 0.28, 0.26, 0.38, skip=(9.0, -7.0))
    f.side_rect(p, 10.3, 9.3, -0.35, 0.65, DOOR, sides=(1,))
    f.side_rect(p, -6.6, -7.5, -0.35, 0.65, DOOR, sides=(1,))
    f.side_rect(p, 10.3, 9.3, -0.35, 0.65, DOOR, sides=(-1,))
    f.panes(p, 12.6, 12.0, [(math.radians(30), math.radians(55)), (math.radians(58), math.radians(86)),
                            (math.radians(94), math.radians(122)), (math.radians(125), math.radians(150))])
    # Carénage dorsal de l'aile, nacelles du train principal.
    p.ellipsoid((1.0, 0.0, 3.4), 5.2, 0.95, 0.62, WHITE, lat=5, lon=12, z_from=-0.3)
    for side in (1, -1):
        p.ellipsoid((-0.1, side * 1.02, 1.3), 2.5, 0.5, 0.52, BELLY, lat=5, lon=12)
    # Aile haute, droite.
    root, half, sweep, dih = (2.55, 0.0, 3.62), 13.5, 3.0, 0.0
    for side in (1, -1):
        wing(p, root, half, [(0.0, 2.6, 0.18), (0.35, 2.4, 0.16), (1.0, 1.4, 0.13)], sweep, dih, WING, side)
        tip = wing_point(root, half, sweep, dih, 1.0, 0.15, 1.4, side)
        light(p, tip[0], tip[1] + side * 0.04, tip[2], NAV_GREEN if side < 0 else NAV_RED)
        # Nacelle sous l'aile, hélice à six pales.
        ny = side * 4.1
        le = wing_point(root, half, sweep, dih, 4.1 / half, 0.0, 2.45, side)
        cz = le[2] - 0.32
        nose_x = le[0] + 2.6
        lathe(p, [(nose_x, 0.38), (nose_x - 0.3, 0.52), (nose_x - 1.2, 0.6), (nose_x - 3.6, 0.6), (nose_x - 5.6, 0.42), (nose_x - 6.4, 0.12)],
              ny, cz, lambda i: NAVY if i == 0 else WHITE, cap_back=DARK)
        p.box(nose_x - 4.6, nose_x - 1.4, ny - 0.28, ny + 0.28, cz, le[2] - 0.1, WHITE)
        propeller(p, nose_x + 0.05, ny, cz, 1.96, 6, 0.26, 0.38, phase=math.radians(15 * side))
    # Empennage en T.
    fin(p, (-8.5, 0.0, 3.2), 4.4, [(0.0, 4.6, 0.12), (1.0, 2.6, 0.12)], 33, NAVY)
    p.poly([(-7.2, 0.0, 3.25), (-8.6, 0.0, 3.25), (-8.6, 0.0, 3.9)], NAVY)
    top = (-8.5 - 4.4 * math.tan(math.radians(33)) + 0.2, 0.0, 7.55)
    for side in (1, -1):
        wing(p, top, 3.7, [(0.0, 2.0, 0.11), (1.0, 1.25, 0.1)], 9, 0, NAVY, side)
    # Bandeau sarcelle sur la dérive.
    fin(p, (-8.5 - 2.0 * math.tan(math.radians(33)) - 0.6, 0.0, 5.2), 0.5, [(0.0, 3.6, 0.125), (1.0, 3.5, 0.125)], 33, TEAL)
    # Train.
    for side in (1, -1):
        for dx in (0.45, -0.45):
            wheel(p, dx, side * 1.12, 0.45, 0.45, 0.3)
    wheel(p, 11.0, 0.0, 0.33, 0.33, 0.22)
    p.strut((11.0, 0.0, 0.33), (11.1, 0.0, 1.25), 0.07, METAL)
    light(p, -0.5, 0.0, f.zc + f.R * f.h + 0.05, NAV_RED, 0.1)
    return p


# -- long-courrier --------------------------------------------------------------


def make_long_haul(cargo=False):
    """Biréacteur long-courrier (59 m, 60 m d'envergure) ; `cargo` : sa
    version cargo (style A330-200F) : sans hublots, une porte avant, la
    grande porte cargo du pont principal à gauche, carénage du train avant
    sous le nez."""
    p = Prop()
    f = Fuselage(58.8, 2.82, 31.0, 4.72, nose=0.085, tail=0.28, tail_r=0.1, width=1.0, height=1.02, droop=0.18, top_drop=0.12, n=20)
    f.build(p, livery_airliner())
    if cargo:
        doors = (26.2,)
        for d in doors:
            f.side_rect(p, d + 0.55, d - 0.55, -0.1, 0.62, DOOR)
        # Porte cargo du pont principal : grand cadre à gauche, en avant de
        # l'aile ; liston bleu-vert du nez à la queue sous la ceinture.
        f.side_rect(p, 22.4, 17.4, -0.05, 0.95, DOOR, sides=(1,))
        f.side_rect(p, 22.25, 17.55, 0.05, 0.85, WHITE, sides=(1,), out=0.03)
        cheatline(p, f, 28.5, -22.5, 1.0)
        p.ellipsoid((21.6, 0.0, 1.55), 3.4, 1.15, 0.75, BELLY, lat=4, lon=12)
    else:
        cheatline(p, f, 28.5, -22.5, 1.0)
        doors = (26.2, 14.8, -6.2, -19.6)
        f.windows(p, 27.2, -21.5, 0.54, 0.3, 0.24, 0.36, skip=doors)
        for d in doors:
            f.side_rect(p, d + 0.55, d - 0.55, -0.1, 0.62, DOOR)
    f.panes(p, 28.4, 27.6, [(math.radians(38), math.radians(56)), (math.radians(59), math.radians(84)),
                            (math.radians(96), math.radians(121)), (math.radians(124), math.radians(142))])
    # Carénage ventral de l'aile.
    p.ellipsoid((1.8, 0.0, 2.6), 13.0, 2.5, 1.1, BELLY, lat=4, lon=14)
    # Aile basse en flèche, cassure du bord de fuite, winglets.
    root, half, sweep, dih = (8.0, 2.4, 3.05), 27.7, 30.0, 5.5
    secs = [(0.0, 10.8, 0.13), (0.3, 6.3, 0.11), (1.0, 1.7, 0.09)]
    for side in (1, -1):
        wing(p, root, half, secs, sweep, dih, WING, side)
        tip = wing_point(root, half, sweep, dih, 1.0, 0.0, 1.7, side)
        fin(p, (tip[0] + 0.1, tip[1] - side * 0.05, tip[2]), 2.6, [(0.0, 1.8, 0.1), (1.0, 0.6, 0.1)], 45, NAVY, side=side, cant=10)
        light(p, tip[0] - 0.4, tip[1] + side * 0.1, tip[2] + 0.1, NAV_GREEN if side < 0 else NAV_RED, 0.18)
        # Réacteur sous l'aile, mât.
        s = 9.6 / half
        le = wing_point(root, half, sweep, dih, s, 0.0, 1.0, side)
        ey, ez, ex = le[1], 2.45, le[0] + 4.0
        prof = [(ex, 1.25), (ex - 0.25, 1.45), (ex - 1.6, 1.5), (ex - 4.2, 1.36), (ex - 5.5, 1.06), (ex - 6.0, 0.8)]
        lathe(p, prof, ey, ez, lambda i: METAL if i == 0 else ENGINE)
        lathe(p, [(ex, 1.25), (ex - 0.3, 1.18)], ey, ez, METAL)
        disc(p, ex - 0.02, ey, ez, 1.25, DARK, facing=1)
        lathe(p, [(ex - 6.0, 0.72), (ex - 6.9, 0.45), (ex - 7.5, 0.06)], ey, ez, METAL)
        disc(p, ex - 6.0, ey, ez, 0.8, DARK, facing=-1)
        lathe(p, [(ex + 0.2, 0.05), (ex - 0.05, 0.3), (ex - 0.25, 0.36)], ey, ez, ENGINE, n=10)
        # Mât : voile mince de la nacelle à l'intrados.
        top_z = wing_point(root, half, sweep, dih, s, 0.3, 1.0, side)[2] - 0.25
        p.box(ex - 6.4, ex - 1.0, ey - 0.22, ey + 0.22, ez + 1.2, top_z, WHITE)
    # Empennage : plan horizontal en flèche, dérive bleu nuit à bande.
    for side in (1, -1):
        wing(p, (-20.6, 1.0, 6.2), 9.8, [(0.0, 6.4, 0.11), (1.0, 2.4, 0.1)], 33, 6, WING, side)
    fin(p, (-18.6, 0.0, 6.9), 9.6, [(0.0, 8.6, 0.11), (1.0, 3.3, 0.11)], 40, NAVY)
    fin(p, (-18.6 - 5.5 * math.tan(math.radians(40)) - 1.2, 0.0, 12.4), 1.2, [(0.0, 5.1, 0.115), (1.0, 4.8, 0.115)], 40, TEAL)
    # Train : bogies à quatre roues, roulette avant double.
    for side in (1, -1):
        y = side * 5.3
        for dx in (0.75, -0.75):
            for dy in (0.42, -0.42):
                wheel(p, dx, y + dy, 0.62, 0.62, 0.38)
        box(p, -1.0, 1.0, y - 0.12, y + 0.12, 0.55, 0.75, METAL)
        p.strut((0.0, y, 0.7), (0.3, y, 3.0), 0.16, METAL)
    for dy in (0.35, -0.35):
        wheel(p, 22.0, dy, 0.52, 0.52, 0.3)
    p.strut((22.0, 0.0, 0.52), (22.1, 0.0, 2.3), 0.12, METAL)
    light(p, 2.0, 0.0, f.zc + f.R * f.h + 0.06, NAV_RED, 0.16)
    return p


BUILDERS = (
    ("tourisme", make_light),
    ("regional", make_regional),
    ("long_courrier", make_long_haul),
    ("cargo", lambda: make_long_haul(cargo=True)),
)


def preview():
    """Blender ouvert : planche des trois avions."""
    old = bpy.data.collections.get("Avions")
    if old:
        for o in list(old.objects):
            bpy.data.objects.remove(o)
        bpy.data.collections.remove(old)
    coll = bpy.data.collections.new("Avions")
    bpy.context.scene.collection.children.link(coll)
    mat = vertex_color_material("avions_vc")
    y = 0.0
    for name, builder in BUILDERS:
        obj = builder().to_object(name)
        bpy.context.scene.collection.objects.unlink(obj)
        coll.objects.link(obj)
        obj.data.materials.append(mat)
        obj.location.y = y + obj.dimensions.y / 2
        y += obj.dimensions.y + 10
        tris = sum(len(f.vertices) - 2 for f in obj.data.polygons)
        print("objet", name, tris, "triangles", tuple(round(d, 2) for d in obj.dimensions))


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    os.makedirs(OUT_DIR, exist_ok=True)
    for name, builder in BUILDERS:
        obj = builder().to_object(name)
        export(obj, os.path.join(OUT_DIR, f"{name}.glb"))
        tris = sum(len(f.vertices) - 2 for f in obj.data.polygons)
        print("objet", name, tris, "triangles", tuple(round(d, 2) for d in obj.dimensions))


if bpy.app.background:
    main()
else:
    preview()
