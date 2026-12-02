"""Bâtiments d'angle de CityMayor (Blender, sans interface).

    blender -b --factory-startup --python tools/blender/make_corners.py -- crates/render/assets/buildings
    (`--apercu dossier` : planches de contrôle)

Produit `angles.glb`. Mêmes conventions que `make_catalog.py`, avec un nom
`famille.style.LxP.niveaux.sol` : L cases sur la rue de devant (Y = 0), P cases
sur la rue latérale, toujours à droite (X = + demi-largeur) ; le jeu retourne le
modèle pour l'angle gauche. L ≥ P : le jeu prend la rue la plus longue pour
façade.
"""

import math
import os
import sys

from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import make_catalog as cat  # noqa: E402
from service_kit import *  # noqa: E402,F403


class Corner(Service):
    """Bâtiment sur deux rues : une rive extérieure (devant, coin, côté) et un
    dos (mitoyens et cour)."""

    def at(self, a, b, build):
        """Construit `build(longueur)` contre le mur a → b : dans son repère,
        le mur est sur y = 0, vu depuis +Y, et x va de −L/2 à L/2."""
        a, b = Vector(a), Vector(b)
        along = b - a
        length = along.length
        # Extérieur à gauche du sens a → b (la rive va de gauche à droite).
        x = along / length
        y = Vector((-x.y, x.x))
        mid = (a + b) / 2
        start = len(self.faces)
        build(length)
        turn = lambda v: Vector((x.x * v.x + y.x * v.y, x.y * v.x + y.y * v.y, v.z))
        for k in range(start, len(self.faces)):
            pts, uvs, layer, tint, far, nor = self.faces[k]
            self.faces[k] = ([turn(p) + Vector((mid.x, mid.y, 0)) for p in pts], uvs, layer, tint, far, [turn(Vector(n)) for n in nor])

    def edges(self, pts, z0, z1, layer, tint=W, base=None, far=True, smooth=None):
        """Murs d'une rive ouverte ; `smooth` : centre de l'arrondi."""
        for a, b in zip(pts, pts[1:]):
            d = Vector(b) - Vector(a)
            arc = smooth and all(abs((Vector(p) - Vector(smooth[0])).length - smooth[1]) < 0.01 for p in (a, b))
            self.wall(a, b, z0, z1, layer, tint, base, (-d.y, d.x), far, round_at=smooth[0] if arc else None)

    def roof(self, outer, back, z, parapet=0.6, cap=CONCRETE, ctint=W, layer=FLAT, tint=W):
        """Toit plat à acrotère sur un contour quelconque."""
        ring = outer + back
        self.poly3([(*p, z + (0.02 if parapet else 0)) for p in ring], layer, tint)
        if not parapet:
            return
        inner = inset(ring, [0.25] * len(ring))
        n = len(ring)
        for k in range(n):
            a, b, ia, ib = ring[k], ring[(k + 1) % n], inner[k], inner[(k + 1) % n]
            d = Vector(b) - Vector(a)
            o = (-d.y, d.x)
            self.wall(a, b, z, z + parapet, cap, ctint, out=o, snap=False)
            self.wall(ia, ib, z, z + parapet, cap, ctint, out=(-o[0], -o[1]), far=False, snap=False)
            self.poly([(*a, z + parapet), (*b, z + parapet), (*ib, z + parapet), (*ia, z + parapet)], cap, ctint, (0, 0, 1), False)
        for a, b in zip(outer, outer[1:]):
            self.cornice(a, b, z - 0.12, z + 0.22, 0.16, cap, ctint)

    def cornice(self, a, b, z0, z1, depth, layer=CONCRETE, tint=CREAM):
        def build(length):
            self.box((-length / 2, length / 2, 0, depth), z0, z1, layer, tint, far=False, bottom=True)
        self.at(a, b, build)

    def poly3(self, pts, layer, tint=W, out=(0, 0, 1), far=True):
        """Polygone horizontal éventuellement en L : découpé en oreilles."""
        ring = [Vector(p) for p in pts]
        area = sum(ring[k].x * ring[(k + 1) % len(ring)].y - ring[(k + 1) % len(ring)].x * ring[k].y for k in range(len(ring)))
        if area < 0:
            ring.reverse()
        cross = lambda a, b, c: (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
        while len(ring) > 3:
            for k in range(len(ring)):
                a, b, c = ring[k - 1], ring[k], ring[(k + 1) % len(ring)]
                if cross(a, b, c) <= 1e-6:
                    continue
                if any(min(cross(a, b, p), cross(b, c, p), cross(c, a, p)) >= -1e-9 for p in ring if p not in (a, b, c)):
                    continue
                self.poly([a, b, c], layer, tint, out, far)
                del ring[k]
                break
            else:
                break
        self.poly(ring, layer, tint, out, far)


def inset(ring, amounts):
    """Contour (sens horaire, extérieur à gauche) rentré de `amounts[k]` sur
    l'arête k → k+1."""
    n = len(ring)
    out = []
    for k in range(n):
        p0, p1, p2 = Vector(ring[k - 1]), Vector(ring[k]), Vector(ring[(k + 1) % n])
        d0, d1 = (p1 - p0).normalized(), (p2 - p1).normalized()
        n0, n1 = Vector((d0.y, -d0.x)), Vector((d1.y, -d1.x))
        a, b = p1 + n0 * amounts[k - 1], p1 + n1 * amounts[k]
        den = d0.x * d1.y - d0.y * d1.x
        if abs(den) < 1e-4:
            out.append(((a.x + b.x) / 2, (a.y + b.y) / 2))
            continue
        t = ((b.x - a.x) * d1.y - (b.y - a.y) * d1.x) / den
        q = a + d0 * t
        out.append((q.x, q.y))
    return out


def corner(family, style, w, d, levels, ground):
    m = Corner(f"{family}.{style}.{w}x{d}.{levels}.{ground}")
    cat.MODELS.append(m)
    return m, CELL * w / 2, CELL * d


def shape(x, y, s, wing, cut="pan", c=3.0, gap=0.0):
    """Rive extérieure et dos. `x` demi-largeur, `y` profondeur, `s` recul
    sur les deux rues, `wing` épaisseur des ailes, `cut` forme du coin."""
    xr, yf = x - s, -s
    left, rear = -x + gap, -y + gap
    smooth = None
    if cut == "vif":
        mid = [(xr, yf)]
    elif cut == "pan":
        mid = [(xr - c, yf), (xr, yf - c)]
    elif cut == "creux":
        mid = [(xr - c, yf), (xr - c, yf - c), (xr, yf - c)]
    else:
        n = max(3, round(c * math.pi / 2 / 3.0))
        o = (xr - c, yf - c)
        mid = [(o[0] + c * math.sin(math.pi / 2 * k / n), o[1] + c * math.cos(math.pi / 2 * k / n)) for k in range(n + 1)]
        smooth = (o, c)
    outer = [(left, yf), *mid, (xr, rear)]
    solid = xr - wing <= left + 2.5 or yf - wing <= rear + 2.5
    if solid:
        back = [(left, rear)]
    else:
        back = [(xr - wing, rear), (xr - wing, yf - wing), (left, yf - wing)]
    return outer, back, smooth, solid


def ends(m, outer, back, solid, z0, z1, plain, t, court, base=None):
    """Mitoyens et façades sur cour."""
    ring = [outer[-1], *back, outer[0]]
    n = len(ring) - 1
    for k in range(n):
        a, b = ring[k], ring[k + 1]
        dd = Vector(b) - Vector(a)
        party = solid or k in (0, n - 1)
        m.wall(a, b, z0, z1, plain if party else court, t, base, (-dd.y, dd.x))


def pitched(m, outer, back, wing, z, rise, layer, plain, t):
    """Toit à deux pans qui tourne le coin, pignons sur les mitoyens."""
    (x0, yf), (xr, rear) = outer[0], outer[-1]
    h = wing / 2
    e0, rc, e1 = (x0, yf - h, z + rise), (xr - h, yf - h, z + rise), (xr - h, rear, z + rise)
    o = [(*p, z) for p in outer]
    m.poly([o[0], o[1], rc, e0], layer, W, (0, rise, h))
    for a, b in zip(o[1:-1], o[2:-1]):
        mid = (Vector(a) + Vector(b)) / 2 - Vector(rc)
        m.poly([a, b, rc], layer, W, (mid.x, mid.y, 3))
    m.poly([o[-2], o[-1], e1, rc], layer, W, (rise, 0, h))
    i0, ic, i1 = (back[-1][0], back[-1][1], z), (back[1][0], back[1][1], z), (back[0][0], back[0][1], z)
    m.poly([i0, ic, rc, e0], layer, W, (0, -rise, h))
    m.poly([ic, i1, e1, rc], layer, W, (-rise, 0, h))
    m.poly([o[0], i0, e0], plain, t, (-1, 0, 0))
    m.poly([o[-1], i1, e1], plain, t, (0, -1, 0))
    for a, b in zip(outer, outer[1:]):
        m.cornice(a, b, z - 0.3, z + 0.05, 0.24, PAINT, (0.93, 0.93, 0.91))


def mansard(m, outer, back, z, h, layer=SLATE, slope=1.0, dormers=True):
    """Brisis sur les deux rues, terrasson de zinc."""
    ring = outer + back
    n = len(outer) - 1
    top = inset(ring, [slope] * n + [0.0] * (len(ring) - n))
    # Les mitoyens restent verticaux : bouts du brisis dans leur plan.
    for k in range(len(ring)):
        a, b = ring[k], ring[(k + 1) % len(ring)]
        ta, tb = top[k], top[(k + 1) % len(ring)]
        dd = Vector(b) - Vector(a)
        o = (-dd.y, dd.x, 0.3 * dd.length)
        m.poly([(*a, z), (*b, z), (*tb, z + h), (*ta, z + h)], layer if k < n else PLASTER, W if k < n else (0.9, 0.88, 0.84), o)
    m.poly3([(*p, z + h) for p in top], ZINC)
    for a, b in zip(outer, outer[1:]):
        m.cornice(a, b, z - 0.35, z + 0.1, 0.22)
        length = (Vector(b) - Vector(a)).length
        if dormers and length > 2.4:
            def build(L):
                k = max(1, round(L / 3.0))
                for j in range(k):
                    m.dormer(-L / 2 + L * (j + 0.5) / k, -0.15, z + 0.35, 1.2, 1.6, 1.0)
            m.at(a, b, build)


def hip_cap(m, cx, cy, r, z, h, layer=SLATE, n=8, tint=W, ball=True):
    """Toit pointu sur plan rond ou octogonal."""
    m.lathe(cx, cy, [(r, z), (r * 0.62, z + h * 0.42), (r * 0.28, z + h * 0.75), (0.0, z + h)], layer, tint, n, 6)
    if ball:
        m.cyl(cx, cy, 0.06, z + h - 0.2, z + h + 1.2, PAINT, DARK, 5, far=False)
        m.lathe(cx, cy, [(0.0, z + h + 0.1), (0.2, z + h + 0.3), (0.0, z + h + 0.5)], PAINT, (0.75, 0.6, 0.25), 8, 0, False)


def turret(m, x, y, s, r, z0, z1, layer, t, cap="pointe", top=4.0, base=None):
    """Tourelle d'angle en encorbellement, à cheval sur le coin."""
    # En saillie sur les deux façades, sans passer au-dessus du trottoir.
    e = min(r * 0.6, s)
    cx, cy = x - s - r + e, -s - r + e
    n = 12
    for lo, nn in ((False, n), ("only", 6)):
        ring = [(cx + r * math.cos(2 * math.pi * k / nn), cy + r * math.sin(2 * math.pi * k / nn)) for k in range(nn)]
        for k in range(nn):
            a, b = ring[k], ring[(k + 1) % nn]
            m.wall(a, b, z0, z1, layer, t, base, ((a[0] + b[0]) / 2 - cx, (a[1] + b[1]) / 2 - cy), lo, True, (cx, cy))
    for z in (z0, z1):
        m.lathe(cx, cy, [(r, z - 0.18), (r + 0.14, z - 0.1), (r + 0.14, z + 0.12), (r, z + 0.2)], CONCRETE, CREAM, n, 0, False)
    if cap == "pointe":
        hip_cap(m, cx, cy, r + 0.25, z1 + 0.1, top, SLATE, n)
    elif cap == "dome":
        m.dome(cx, cy, r + 0.1, z1 + 0.1, ZINC, (0.62, 0.86, 0.78), n, top / r)
        m.cyl(cx, cy, 0.3, z1 + top, z1 + top + 0.9, PAINT, CREAM, 8, far=False, cone=0.8)
    else:
        m.lathe(cx, cy, [(r, z1), (r, z1 + 0.7)], CONCRETE, CREAM, n, 6)
    return cx, cy


def shop_base(m, outer, shop, stint, icon, awn, z=4.5, terrace=0):
    """Devantures sur les deux rues et entrée dans le coin."""
    last = len(outer) - 2
    for k, (a, b) in enumerate(zip(outer, outer[1:])):
        def build(L, k=k):
            m.box((-L / 2, L / 2, 0, 0.22), z - 0.12, z + 0.1, CONCRETE, CREAM, far=False)
            if L < 2.6:
                return
            c = max(1, round(L / 6.0))
            for j in range(c + 1 if k in (0, last) else 0):
                px = min(max(-L / 2 + L * j / c, -L / 2 + 0.2), L / 2 - 0.2)
                m.box((px - 0.2, px + 0.2, 0, 0.16), -0.3, z - 0.1, PAINT, stint if shop == WSHOP else (0.3, 0.31, 0.33), far=False)
            for j in range(c):
                cx = -L / 2 + L * (j + 0.5) / c
                if awn is not None:
                    m.awning(cx - L / c * 0.42, cx + L / c * 0.42, 0, 3.35, AWNINGS[(awn + j) % len(AWNINGS)], 0.25)
                m.sign(cx, 0.07, 3.5, 0.8, (icon + (3 * j if k else 2 * j)) % 16)
        m.at(a, b, build)


def block(family, style, w, d, levels, mat, floors, shop=None, stint=W, cut="pan", c=3.0, roof="flat", wing=10.0, s=0.3, icon=0, awn=None,
          balconies=0, rail="iron", tint=None, accent=None, attic=False, ground=None, loggia=False):
    """Immeuble d'angle à deux ailes : logements, bureaux ou commerce dessous."""
    m, x, y = corner(family, style, w, d, levels, ground or ("p" if shop is not None or family.endswith("bureau") else "l"))
    front, plain, t, rl = STYLES[mat]
    t = tint or t
    if roof == "gable":
        cut = "pan" if cut == "rond" else cut
    outer, back, smooth, solid = shape(x, y, s, wing, cut, c, 0.0)
    ring = outer + back
    for a, b in zip(ring, ring[1:] + ring[:1]):
        dd = Vector(b) - Vector(a)
        m.wall(a, b, -1.4, 0.0, CONCRETE, (0.85, 0.84, 0.82), out=(-dd.y, dd.x))
    z = 0.0
    if shop is not None:
        z = 4.5
        m.edges(outer, 0, z, shop, stint, 0.0, smooth=smooth)
        ends(m, outer, back, solid, 0, z, plain, t, plain)
        if shop in (SHOP, MSHOP, WSHOP):
            shop_base(m, outer, shop, stint, icon, awn)
        elif cut != "creux":
            for a, b in zip(outer, outer[1:]):
                m.cornice(a, b, 4.3, 4.6, 0.2, CONCRETE, W)
    top = z + 3.0 * floors
    m.edges(outer, z, top, front, t, z, smooth=smooth)
    ends(m, outer, back, solid, z, top, plain, t, front, z)
    if cut == "creux":
        # Angle évidé : le plateau du dernier niveau couvre le parvis.
        xr, yf = x - s, -s
        q = [(xr - c, yf - c), (xr, yf - c), (xr, yf), (xr - c, yf)]
        zc = max(z, 6.0) if loggia else top - 3.0
        m.poly([(*p, zc) for p in q], PAINT, (0.85, 0.85, 0.83), (0, 0, -1))
        for a, b in (((xr - c, yf), (xr, yf)), ((xr, yf), (xr, yf - c))):
            dd = Vector(b) - Vector(a)
            m.wall(a, b, zc, top, front, t, z, (-dd.y, dd.x))
        m.box((xr - 0.6, xr - 0.1, yf - 0.6, yf - 0.1), -1.0, zc, CONCRETE, (0.9, 0.9, 0.88))
        outer = [outer[0], (xr, yf), outer[-1]]
    if family == "immeuble" or balconies:
        last = len(outer) - 2
        for k, (a, b) in enumerate(zip(outer, outer[1:])):
            L = (Vector(b) - Vector(a)).length
            if L < 4.5:
                continue
            def build(L):
                if not balconies:
                    return
                if rail == "iron" and s < 1:
                    for f in (0 if z else 2, floors - 1):
                        m.balcony(-L / 2 + 0.15, L / 2 - 0.15, 0, z + 3.0 * f + 0.05, 0.45, "iron")
                else:
                    m.balconies((-L / 2, L / 2, 0, 0), z, range(0 if z else 1, floors), front, max(1, min(balconies, int(L / 3.5))), rail, t, min(1.15, s - 0.1) if s > 0.6 else 0.45)
            m.at(a, b, build)
    if roof == "flat":
        m.roof(outer, back, top)
    elif roof == "corniche":
        m.roof(outer, back, top, 0.9, plain if plain != CURTAIN else CONCRETE, t)
        for a, b in zip(outer, outer[1:]):
            m.cornice(a, b, top - 0.5, top - 0.1, 0.24)
    elif roof == "mansard":
        mansard(m, outer, back, top, 2.8)
    elif roof == "gable":
        if solid:
            m.hip((outer[0][0], outer[-1][0], outer[-1][1], outer[0][1]), top, 2.6, rl if rl != FLAT else TILES, over=0.2)
            if cut != "vif":
                m.roof(outer, back, top, 0.0)
        else:
            pitched(m, outer, back, wing, top, 3.0, rl if rl != FLAT else TILES, plain, t)
    xr, yf = x - s, -s
    if attic and not solid:
        a0, ab, asm, _ = shape(x, y, s + 2.0, wing - 3.6, "pan" if cut in ("pan", "vif", "creux") else cut, max(1.5, c - 1.0), 0.8)
        m.edges(a0, top, top + 3, MODERN if front not in (CURTAIN, OFFICE, FINS, CGRID) else CURTAIN, W, top, smooth=asm)
        ends(m, a0, ab, False, top, top + 3, MODERN if front != CURTAIN else CURTAIN, W, MODERN, top)
        m.roof(a0, ab, top + 3, 0.3)
    # Toits plats : appareils sur les deux ailes.
    if roof in ("flat", "corniche") and not attic:
        z_units = top
        if solid:
            m.roof_units((outer[0][0] + 0.6, xr - max(c, 1.5), outer[-1][1] + 0.6, yf - max(1.5, min(c, 3))), z_units)
        else:
            m.roof_units((outer[0][0] + 0.6, xr - wing, yf - wing + 0.6, yf - 1.0), z_units)
            m.roof_units((xr - wing + 0.8, xr - 1.0, outer[-1][1] + 0.6, yf - wing), z_units)
    # Accent du coin.
    if accent == "tourelle":
        turret(m, x, y, s, 2.2, z + 0.2, top + 2.6, front if front not in (ASHLAR,) else ASHLAR, t, "pointe", 5.0, z)
    elif accent == "dome":
        r = min(c, 3.2) * 0.95
        cx, cy = xr - c, yf - c
        zc = top + (2.8 if roof == "mansard" else 0.6)
        m.lathe(cx, cy, [(r, top - 0.2), (r, zc + 1.2)], PLASTER, CREAM, 16, 8)
        m.lathe(cx, cy, [(r, zc + 1.0), (r + 0.25, zc + 1.1), (r + 0.25, zc + 1.4), (r, zc + 1.5)], CONCRETE, CREAM, 16, 0, False)
        m.dome(cx, cy, r, zc + 1.4, ZINC, (0.6, 0.85, 0.78), 16, 1.1)
        m.cyl(cx, cy, 0.5, zc + 1.4 + r * 1.05, zc + 2.4 + r * 1.1, PAINT, CREAM, 8, far=False, cone=1.4)
    elif accent == "horloge":
        cx, cy = xr - c / 2 - 2.0, yf - c / 2 - 2.0
        q = (cx - 1.9, cx + 1.9, cy - 1.9, cy + 1.9)
        m.box(q, top, top + 5.0, plain, t)
        m.hip(q, top + 5.0, 3.2, ZINC, (0.6, 0.85, 0.8), 0.35)
        for a, b in (((q[0], q[3]), (q[1], q[3])), ((q[1], q[3]), (q[1], q[2]))):
            def face(L):
                for r, col, e in ((1.15, DARK, 0.04), (1.0, (0.96, 0.95, 0.9), 0.06)):
                    m.poly([(r * math.cos(2 * math.pi * k / 16), e, top + 3.1 + r * math.sin(2 * math.pi * k / 16)) for k in range(16)], PAINT, col, (0, 1, 0), False)
                m.poly([(-0.06, 0.08, top + 3.1), (0.06, 0.08, top + 3.1), (0.04, 0.08, top + 3.9), (-0.04, 0.08, top + 3.9)], PAINT, DARK, (0, 1, 0), False)
                m.poly([(0, 0.08, top + 3.04), (0, 0.08, top + 3.16), (0.6, 0.08, top + 3.14), (0.6, 0.08, top + 3.06)], PAINT, DARK, (0, 1, 0), False)
            m.at(a, b, face)
    elif accent == "lanterne":
        # Coin vitré sur toute la hauteur, plus haut que les ailes.
        g = shape(x, y, s - 0.22, 5.5, "rond" if cut == "rond" else "pan", c + 0.15)[0]
        gx, gy = g[1][0] - 0.8, g[-2][1] - 0.8
        loop = [(gx, g[0][1]), *g[1:-1], (g[-1][0], gy), (gx, gy)]
        m.edges(loop[:-1], z, top + 2.4, CURTAIN, W, z, smooth=None)
        m.edges([loop[-2], loop[-1], loop[0]], top, top + 2.4, CURTAIN, W, z)
        m.poly3([(*p, top + 2.4) for p in loop], ZINC)
        m.poly3([(*p, z) for p in loop], PAINT, (0.8, 0.8, 0.8), (0, 0, -1), False)
    elif accent == "enseigne":
        m.box((xr - c * 0.5 - 0.2, xr - c * 0.5 + 0.2, yf - c * 0.5 - 0.2, yf - c * 0.5 + 0.2), top, top + 4.6, PAINT, DARK, far=False)
        a, b = (xr - c * 0.5 - 1.5, yf - c * 0.5 + 1.5), (xr - c * 0.5 + 1.5, yf - c * 0.5 - 1.5)
        for p, q in ((a, b), (b, a)):
            m.at(p, q, lambda L: m.sign(0, 0.1, top + 1.6, 2.6, icon))
    # Entrée : dans le coin (commerces), au milieu de chaque rive sinon.
    if shop is None:
        for a, b in ((outer[0], outer[1]), (outer[-2], outer[-1])):
            def door(L):
                m.door(0, 0)
                m.path(-1.0, 1.0, 0, s)
                m.box((-1.4, 1.4, 0, min(0.9, s + 0.1)), 2.8, 3.0, CONCRETE, (0.6, 0.6, 0.6), far=False, bottom=True)
                if s > 1.0:
                    for e in (-1, 1):
                        m.box((e * L / 2 if e < 0 else 1.4, -1.4 if e < 0 else e * L / 2, 0.35, s - 0.1), -1.2, 0.5, LAWN, HEDGE, far=False)
            m.at(a, b, door)
        if cut in ("pan", "rond") and s > 1.0:
            m.bench(xr - c * 0.3 + 0.2, yf - c * 0.3 + 0.2) if hasattr(m, "bench") and c > 3.5 else None
    elif cut == "pan" and len(outer) == 4:
        m.at(outer[1], outer[2], lambda L: (m.door(0, 0.02), m.box((-1.3, 1.3, 0, 0.24), 2.75, 2.9, PAINT, DARK, far=False, bottom=True)))
    # Cour : pavée, plantée, locaux.
    if not solid:
        cx0, cy0, cx1, cy1 = -x + 0.4, -y + 0.4, back[0][0] - 0.3, back[1][1] - 0.3
        if cx1 - cx0 > 4 and cy1 - cy0 > 4:
            m.path(cx0 + 1.0, cx1, cy1 - 2.0, cy1, PAVING)
            m.path(cx1 - 2.0, cx1, cy0 + 1.0, cy1 - 2.0, PAVING)
            m.prop("benne", cx1 - 3.6, cy1 - 1.0, -0.2)
            m.hedge(cx0, cx0 + 0.7, cy0, cy1 - 2.4)
            m.hedge(cx0 + 0.7, cx1 - 2.2, cy0, cy0 + 0.7)
    return m


def manor(style, w, d, levels, mat, roof_layer, floors=2, tower=True, porch=True, tint=None, family="maison"):
    """Maison d'angle : deux façades, véranda qui tourne le coin, tourelle."""
    m, x, y = corner(family, style, w, d, levels, "l")
    front, plain, t, _ = STYLES[mat]
    t = tint or t
    s = 3.2 if min(w, d) > 1 else 1.7
    bw, bd = min(2 * x - s - 1.0, 11.0), min(y - s - 0.6, 10.0)
    r = (x - s - bw, x - s, -s - bd, -s)
    z = 3.0 * floors
    m.plinth(r)
    m.walls(r, 0, z, front, tint=t)
    if min(w, d) > 1 or w > 1:
        m.hip(r, z, 2.8, roof_layer, over=0.4)
    else:
        m.gable(r, z, 2.4, roof_layer, W, plain, t, "y", 0.25)
    if tower:
        turret(m, x, y, s, 1.7, 0, z + 1.4, front, t, "pointe", 3.6, 0)
    if porch:
        e = 1.6 if s > 2 else 0.9
        ph = 2.7
        for a, b in (((r[0] + 0.5, r[3]), (r[1], r[3])), ((r[1], r[3]), (r[1], r[2] + 0.5))):
            def build(L):
                m.box((-L / 2, L / 2, 0, e), -1.0, 0.0, CONCRETE, (0.82, 0.8, 0.77), far=False)
                m.poly([(-L / 2, 0, ph + 0.7), (L / 2, 0, ph + 0.7), (L / 2, e + 0.15, ph), (-L / 2, e + 0.15, ph)], roof_layer, W, (0, 0.5, 1))
                m.poly([(-L / 2, 0, ph - 0.05), (L / 2, 0, ph - 0.05), (L / 2, e + 0.15, ph - 0.05), (-L / 2, e + 0.15, ph - 0.05)], PAINT, (0.85, 0.84, 0.82), (0, 0, -1), False)
                n = max(2, round(L / 2.4))
                for k in range(n + 1):
                    px = -L / 2 + 0.1 + (L - 0.2) * k / n
                    m.box((px - 0.08, px + 0.08, e - 0.2, e - 0.04), 0, ph, PAINT, (0.96, 0.95, 0.93), far=False)
                m.box((-L / 2, L / 2, e - 0.15, e - 0.08), 0.75, 0.85, PAINT, (0.96, 0.95, 0.93), far=False)
            m.at(a, b, build)
    m.door((r[0] + r[1]) / 2 - 1, r[3])
    m.path((r[0] + r[1]) / 2 - 1.8, (r[0] + r[1]) / 2 - 0.2, r[3] + (1.6 if porch and s > 2 else 0.2))
    m.chimney(r[0] + 1.2, (r[2] + r[3]) / 2, z, z + 3.2)
    # Haies sur les deux rues, ouvertes devant l'entrée.
    gate = (r[0] + r[1]) / 2 - 1
    m.hedge(-x + 0.3, gate - 1.2, -0.85, -0.3)
    m.hedge(gate + 1.2, x - 0.3, -0.85, -0.3)
    m.hedge(x - 0.85, x - 0.3, -y + 0.3, -0.85)
    if w > 1 and d > 1:
        m.garage(r[0] - 0.2 - 1.6, -s - 3.0) if r[0] + x > 4.2 else None
        if r[0] + x > 4.2:
            g = (r[0] - 3.5, r[0], -s - 8.5, -s - 3.0)
            m.plinth(g)
            m.walls(g, 0, 2.7, plain, tint=t)
            m.flat(g, 2.7, 0.2, units=False)
            m.path(g[0] + 0.3, g[1] - 0.3, g[3], 0.0, ASPHALT)
    return m


def podium(family, style, w, d, levels, mat, floors, base=CURTAIN, cut="rond", c=5.0, crown="lames", tint=None, s=0.5, icon=0):
    """Tour d'angle : socle sur les deux rues, fût arrondi en retrait."""
    m, x, y = corner(family, style, w, d, levels, "p")
    front, plain, t, _ = STYLES[mat]
    t = tint or t
    outer, back, sm, _ = shape(x, y, s, 99, cut, c, 0.2)
    ring = outer + back
    for a, b in zip(ring, ring[1:] + ring[:1]):
        dd = Vector(b) - Vector(a)
        m.wall(a, b, -1.4, 0.0, CONCRETE, (0.85, 0.84, 0.82), out=(-dd.y, dd.x))
    m.edges(outer, 0, 4.5, base, W, 0.0, smooth=sm)
    ends(m, outer, back, True, 0, 4.5, plain, t, plain)
    m.roof(outer, back, 4.5, 0.6)
    if base in (MSHOP, WSHOP, SHOP):
        shop_base(m, outer, base, W, icon, None)
    i = 1.6
    o2, b2, sm2, _ = shape(x, y, s + i, 99, cut, max(1.5, c - i * 0.6), i + 0.2)
    top = 4.5 + 3.0 * floors
    m.edges(o2, 4.5, top, front, t, 4.5, smooth=sm2)
    m.edges([o2[-1], *b2, o2[0]], 4.5, top, front, t, 4.5)
    m.roof(o2, b2, top, 0.6)
    if crown == "lames":
        o3, b3, sm3, _ = shape(x, y, s + i + 1.5, 99, cut, max(1.5, c - i), i + 1.7)
        m.edges(o3, top, top + 3.4, FINS, W, top, smooth=sm3)
        m.edges([o3[-1], *b3, o3[0]], top, top + 3.4, FINS, W, top)
        m.roof(o3, b3, top + 3.4, 0.3)
    elif crown == "fleche":
        cx, cy = x - s - i - c, -s - i - c
        m.lathe(cx, cy, [(2.4, top), (2.4, top + 2.5), (1.4, top + 3.5), (0.5, top + 8.0), (0.0, top + 14.0)], ZINC, (0.75, 0.8, 0.84), 12, 6)
    elif crown == "jardin":
        m.box((o2[0][0] + 1, o2[-1][0] - c, o2[0][1] - 2.0, o2[0][1] - 1.0), top, top + 0.9, LAWN, HEDGE, far=False)
        m.roof_units((o2[0][0] + 1, o2[-1][0] - 2, o2[-1][1] + 1, o2[0][1] - 2.5), top)
    # Terrasse plantée du socle.
    m.box((outer[0][0] + 0.5, outer[1][0], outer[0][1] - 0.95, outer[0][1] - 0.45), 4.5, 5.4, LAWN, HEDGE, far=False)
    m.box((outer[-1][0] - 0.95, outer[-1][0] - 0.45, outer[-1][1] + 0.5, outer[-2][1]), 4.5, 5.4, LAWN, HEDGE, far=False)
    return m


def cafe(style, w, d, levels, body, tint, shop, icon, awn, roof="flat", patio=4.0, upper=None, stint=W):
    """Petit commerce d'angle, terrasse sur le coin."""
    m, x, y = corner("commerce", style, w, d, levels, "p")
    outer, back, sm, _ = shape(x, y, patio if d > 1 else 1.6, 99, "pan" if roof != "rond" else "rond", 2.4, 0.1)
    ring = outer + back
    for a, b in zip(ring, ring[1:] + ring[:1]):
        dd = Vector(b) - Vector(a)
        m.wall(a, b, -1.4, 0.0, CONCRETE, (0.85, 0.84, 0.82), out=(-dd.y, dd.x))
    m.edges(outer, 0, 4.5, shop, stint, 0.0, smooth=sm)
    ends(m, outer, back, True, 0, 4.5, body, tint, body)
    z = 4.5
    if upper:
        fr, pl, t, _ = STYLES[upper]
        m.edges(outer, z, z + 3, fr, t, z, smooth=sm)
        ends(m, outer, back, True, z, z + 3, pl, t, fr, z)
        z += 3
    m.roof(outer, back, z, 0.8, body, tint)
    shop_base(m, outer, shop, stint, icon, awn)
    if roof != "units":
        m.roof_units((outer[0][0] + 0.6, outer[-1][0] - 2.6, outer[-1][1] + 0.6, outer[0][1] - 1.5), z)
    p = patio if d > 1 else 0
    if p >= 3:
        n = 2 * w
        m.terrace(-x + 1, x - p, -p / 2 - 0.3, n, AWNINGS[awn or 0])
        for k in range(d):
            yy = -p - 2.0 - 5.0 * k
            m.prop("table", x - p / 2, yy, -0.15, 1.0)
            m.cyl(x - p / 2, yy, 0.04, -0.15, 2.1, PAINT, STEEL, 4, far=False, cap=False)
            m.cyl(x - p / 2, yy, 1.1, 2.05, 2.06, PAINT, AWNINGS[awn or 0], 8, far=False, cone=0.45)
    m.prop("benne", -x + 1.6, -y + 1.4, -0.2) if d > 1 else None
    return m


def build_all():
    # Maisons d'angle (faible densité).
    manor("victorienne", 1, 1, "01", "bardage", SHINGLE, tower=False)
    manor("cottage", 1, 1, "012", "brique", TILES, tower=False)
    manor("veranda", 2, 1, "01", "bardage", SHINGLE, tint=(0.85, 0.92, 1.0))
    manor("bourgeoise", 2, 1, "12", "brique", SLATE)
    manor("tourelle", 2, 2, "12", "bardage", SHINGLE, tint=(0.9, 0.96, 0.88))
    manor("manoir", 2, 2, "2", "villa", SLATE)
    manor("pavillon", 2, 2, "01", "enduit", TILES, tower=False)
    # Maisons de ville d'angle.
    block("rang", "pan_brique", 1, 1, "01", "brique", 3, cut="pan", c=2.0, roof="flat", s=0.6)
    block("rang", "pan_pierre", 1, 1, "12", "pierre_taille", 3, cut="pan", c=2.0, roof="mansard", s=0.6)
    block("rang", "pignon", 2, 1, "01", "enduit", 3, cut="vif", roof="gable", s=0.6, c=0)
    block("rang", "tourelle", 2, 1, "12", "brique_claire", 3, cut="vif", c=2.0, roof="flat", s=0.8, accent="tourelle")
    block("rang", "equerre", 2, 2, "01", "brique", 3, cut="pan", c=2.5, roof="gable", s=0.8, wing=8.5)
    block("rang", "equerre_claire", 2, 2, "12", "brique_claire", 3, cut="pan", c=2.5, roof="mansard", s=0.8, wing=8.5)
    # Immeubles d'habitation.
    block("immeuble", "petit", 1, 1, "012", "immeuble", 4, cut="vif", s=0.8, c=0)
    block("immeuble", "etroit", 2, 1, "01", "prefab", 5, cut="vif", s=1.2, c=0, balconies=2, rail="beton")
    block("immeuble", "paquebot_court", 2, 1, "12", "moderne", 5, cut="rond", c=4.0, s=1.2, balconies=1, rail="glass")
    block("immeuble", "equerre", 2, 2, "01", "immeuble", 5, cut="pan", c=3.5, s=1.2, wing=10, balconies=2, rail="beton")
    block("immeuble", "haussmann", 2, 2, "12", "pierre_taille", 5, cut="pan", c=3.6, s=0.8, wing=10, roof="mansard", balconies=2)
    block("immeuble", "paquebot", 2, 2, "12", "moderne", 6, cut="rond", c=6.0, s=1.2, wing=10, balconies=1, rail="glass")
    block("immeuble", "jardin", 3, 2, "012", "enduit", 5, cut="pan", c=3.5, s=1.2, wing=10, roof="gable", balconies=3, rail="glass")
    block("immeuble", "prefab", 3, 2, "0", "prefab", 6, cut="vif", c=0, s=1.2, wing=10.5, balconies=3, rail="beton")
    block("immeuble", "ilot", 3, 3, "12", "brique_claire", 6, cut="pan", c=4.0, s=1.2, wing=11, balconies=3, rail="iron", attic=True)
    block("immeuble", "dome", 3, 3, "2", "pierre_taille", 6, cut="rond", c=6.0, s=0.8, wing=11, roof="mansard", accent="dome", balconies=2)
    block("immeuble", "loft", 3, 2, "12", "loft", 5, cut="creux", c=4.0, s=0.8, wing=11, loggia=True)
    # Tours d'habitation.
    podium("tour", "galbee", 2, 2, "12", "moderne", 11, MSHOP, crown="jardin", icon=3)
    podium("tour", "dalle", 2, 2, "01", "prefab", 12, CGRID, cut="pan", c=3.0, crown="jardin")
    podium("tour", "brique", 3, 2, "12", "brique_claire", 12, MSHOP, cut="pan", c=4.0, crown="lames", icon=6)
    podium("tour", "belvedere", 3, 3, "2", "hotel", 14, CURTAIN, crown="lames", c=7.0)
    # Commerce en rez-de-chaussée.
    block("mixte", "pan_bois", 1, 1, "01", "colombage", 2, WSHOP, (0.5, 0.3, 0.2), "pan", 2.2, "gable", icon=1, awn=0)
    block("mixte", "pan_brique", 1, 1, "012", "brique", 3, WSHOP, (0.2, 0.3, 0.25), "pan", 2.2, "corniche", icon=4, awn=1)
    block("mixte", "rond_enduit", 2, 1, "01", "enduit", 3, MSHOP, W, "rond", 4.0, "flat", icon=7, awn=2)
    block("mixte", "flatiron", 2, 1, "12", "pierre_taille", 5, WSHOP, (0.25, 0.22, 0.2), "rond", 3.8, "corniche", icon=2, balconies=2)
    block("mixte", "brasserie", 2, 2, "12", "pierre_taille", 4, WSHOP, (0.45, 0.12, 0.12), "pan", 3.4, "mansard", 10, icon=5, awn=0, balconies=2)
    block("mixte", "tourelle", 2, 2, "01", "brique", 3, WSHOP, (0.22, 0.32, 0.4), "vif", 2.2, "gable", 9.5, s=0.9, icon=9, awn=3, accent="tourelle")
    block("mixte", "colombage", 2, 2, "01", "colombage", 3, WSHOP, (0.4, 0.26, 0.16), "pan", 3.0, "gable", 9.5, icon=12, awn=4)
    block("mixte", "moderne", 2, 2, "12", "moderne", 4, MSHOP, W, "rond", 5.5, "flat", 10.5, icon=10, balconies=1, rail="glass", attic=True)
    block("mixte", "horloge", 3, 2, "12", "brique_claire", 4, WSHOP, (0.2, 0.26, 0.22), "pan", 3.6, "corniche", 10.5, icon=14, accent="horloge")
    block("mixte", "passage", 3, 2, "01", "enduit", 4, MSHOP, W, "pan", 3.6, "gable", 10, icon=3, awn=5)
    block("mixte", "coupole", 3, 3, "2", "pierre_taille", 5, WSHOP, (0.16, 0.2, 0.28), "rond", 6.0, "mansard", 11, icon=6, accent="dome", balconies=2)
    block("mixte", "ilot", 3, 3, "012", "brique", 4, MSHOP, W, "pan", 4.0, "corniche", 11, icon=8, accent="enseigne")
    # Petits commerces.
    cafe("cafe", 1, 1, "01", BRICK, W, WSHOP, 1, 0, stint=(0.22, 0.3, 0.26))
    cafe("pharmacie", 1, 1, "12", PLASTER, (0.95, 0.95, 0.93), MSHOP, 5, 1, upper="moderne")
    cafe("bistrot", 2, 1, "012", PLASTER, (1.0, 0.9, 0.75), WSHOP, 2, 3, stint=(0.4, 0.14, 0.12))
    cafe("terrasse", 2, 2, "01", BRICK, (0.95, 0.86, 0.82), WSHOP, 1, 2, stint=(0.3, 0.2, 0.14))
    cafe("glacier", 2, 2, "12", PLASTER, (0.9, 0.96, 0.98), MSHOP, 11, 4, "rond", upper="moderne")
    cafe("marche", 3, 2, "012", CEDAR, W, MSHOP, 13, 1)
    block("magasin", "grand_magasin", 3, 3, "12", "hotel", 3, MSHOP, W, "rond", 7.0, "corniche", 99, icon=4, accent="dome", balconies=0)
    block("magasin", "art_deco", 3, 2, "012", "beton", 2, MSHOP, W, "rond", 5.0, "corniche", 99, icon=9, accent="enseigne")
    block("magasin", "enseigne", 2, 2, "01", "bureaux", 1, MSHOP, W, "pan", 4.0, "flat", 99, icon=12, accent="enseigne")
    # Bureaux.
    block("bureau", "agence", 1, 1, "012", "beton", 3, CURTAIN, W, "pan", 2.0)
    block("bureau", "proue_courte", 2, 1, "12", "rideau", 4, CURTAIN, W, "rond", 4.0)
    block("bureau", "brique", 2, 1, "01", "loft", 3, CURTAIN, W, "pan", 2.6, "corniche")
    block("bureau", "proue", 2, 2, "12", "rideau", 6, CURTAIN, W, "rond", 6.0, "flat", 11)
    block("bureau", "lanterne", 2, 2, "012", "beton", 5, CURTAIN, W, "pan", 4.0, "flat", 11, accent="lanterne")
    block("bureau", "banque", 2, 2, "12", "pierre_taille", 3, CURTAIN, W, "pan", 3.6, "corniche", 99, accent="dome")
    block("bureau", "lames", 3, 2, "12", "lames", 6, CURTAIN, W, "creux", 5.0, "flat", 11.5, loggia=True)
    block("bureau", "bandeaux", 3, 2, "01", "bureaux", 5, CURTAIN, W, "rond", 5.5, "flat", 11.5)
    block("bureau", "siege", 3, 3, "12", "rideau", 7, CURTAIN, W, "rond", 8.0, "flat", 12, accent="lanterne", attic=False)
    podium("tour_bureau", "galbee", 2, 2, "12", "rideau", 14, crown="lames", c=5.5)
    podium("tour_bureau", "trame", 2, 2, "01", "beton", 12, CGRID, cut="pan", c=3.5, crown="jardin")
    podium("tour_bureau", "fleche", 3, 2, "2", "lames", 16, crown="fleche", c=5.0)
    podium("tour_bureau", "prisme", 3, 3, "12", "rideau", 18, cut="pan", c=7.0, crown="lames")


if __name__ == "__main__":
    cat.main(build_all, "angles.glb")
