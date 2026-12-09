"""Bateaux de CityMayor (Blender), modélisés ici d'après photos.

    blender -b --factory-startup --python tools/blender/make_boats.py -- crates/render/assets/boats

Sans `-b` (Blender ouvert), le script pose les cinq bateaux côte à côte
dans la scène, sans rien exporter : c'est la planche de travail.

Références (Wikimedia Commons, silhouettes et proportions seulement, sans
marque ni livrée) :
  ferry    bac de port de Hambourg (type HADAG 2000) : coque basse à grosse
           défense noire, salon vitré sur toute la longueur, pont soleil
           ouvert à garde-corps vitré, timonerie surélevée à l'arrière aux
           vitres inclinées vers l'avant, mât radar
  navire   caboteur côtier norvégien : coque noire à bande rouge et rangée
           de fenêtres, superstructure blanche en ponts superposés à
           fenêtres régulières, terrasses en gradins à l'arrière, canots
           orange sous bossoirs, cheminée noire inclinée, passerelle à
           ailerons, mâts à radômes
  porte_conteneurs  caboteur porte-conteneurs (feeder, types « Sven-D » et
           « Aura ») : coque bleue à carène rouge, brise-lames blanc, cales
           chargées sur trois ou quatre hauteurs, château blanc à l'arrière
  voilier  sloop de croisière de 10 m : rouf bas à vitrages sombres, gréement
           fractionné, génois à bande anti-UV
  vedette  bowrider de 8 m : coque blanche à bandeau bleu nuit, pare-brise
           enveloppant cerclé de chrome, sellerie crème, bimini replié,
           gros hors-bord noir

Produit (glTF binaire, couleur par coin, sans texture ni matériau) :
ferry.glb (34 m), navire.glb (92 m), porte_conteneurs.glb (100 m), voilier.glb (voile ferlée),
voilier_voiles.glb (sous voiles), vedette.glb (8 m).

Mètres, Z vers le haut (Y une fois en glTF), avant vers +X, origine au
milieu du bateau à la flottaison (z = 0) : la carène est aplatie au rendu
(l'eau est transparente). Les surfaces courbes partagent leurs sommets
(normales lissées), les arêtes vives sont coupées à l'angle. Les faces
regardent vers l'extérieur (le jeu élimine l'envers) ; ce qui est mince
(voiles, auvents, vitrages isolés) est doublé. Déterministe.
"""

import math
import os
import sys

import bmesh
import bpy
from mathutils import Vector

ARGS = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT_DIR = os.path.abspath(ARGS[0] if ARGS else "boats")

WHITE = (0.93, 0.93, 0.91)
IVORY = (0.88, 0.87, 0.83)
GREY = (0.55, 0.56, 0.57)
NAVY = (0.05, 0.1, 0.22)
HULL_BLACK = (0.035, 0.04, 0.05)
RED = (0.7, 0.07, 0.06)
TEAL = (0.0, 0.36, 0.44)
BLUE = (0.1, 0.3, 0.6)
SKY = (0.3, 0.6, 0.85)
ANTIFOUL = (0.4, 0.08, 0.06)
GLASS = (0.05, 0.08, 0.12)
GLASS_LIT = (0.14, 0.2, 0.26)
GLASS_RAIL = (0.42, 0.52, 0.56)
BLACK = (0.04, 0.04, 0.045)
DARK = (0.12, 0.12, 0.13)
STEEL = (0.5, 0.52, 0.55)
CHROME = (0.8, 0.82, 0.84)
TEAK = (0.5, 0.33, 0.18)
DECK = (0.56, 0.57, 0.55)
DECK_GREEN = (0.28, 0.38, 0.33)
ORANGE = (0.97, 0.4, 0.05)
YELLOW = (0.95, 0.75, 0.1)
SAIL = (0.96, 0.95, 0.91)
CANVAS = (0.08, 0.13, 0.28)
CUSHION = (0.86, 0.8, 0.66)
GREEN = (0.05, 0.6, 0.15)


def lerp(a, b, t):
    return a + (b - a) * t


def smooth(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3 - 2 * t)


class Prop:
    """Maillage à couleur par coin (une teinte par face)."""

    def __init__(self):
        self.bm = bmesh.new()
        self.color = self.bm.loops.layers.float_color.new("Col")

    def vert(self, p):
        return self.bm.verts.new(Vector(p))

    def face(self, verts, color):
        try:
            f = self.bm.faces.new(verts)
        except ValueError:
            return None
        for loop in f.loops:
            loop[self.color] = (*color, 1.0)
        return f

    def poly(self, pts, color):
        return self.face([self.vert(p) for p in pts], color)

    def twin(self, pts, color):
        """Polygone mince visible des deux côtés."""
        self.poly(pts, color)
        self.poly(list(pts)[::-1], color)

    def grid(self, rows, color, closed=False, flip=False):
        """Surface par rangées de points (sommets partagés : lissée).
        Quad (i, j) → (i + 1, j) → (i + 1, j + 1) → (i, j + 1) ; `color`
        fixe ou `color(i, j, centre)`."""
        vs = [[self.vert(p) for p in row] for row in rows]
        n = len(rows[0])
        span = n if closed else n - 1
        for i in range(len(rows) - 1):
            for j in range(span):
                j1 = (j + 1) % n
                quad = [vs[i][j], vs[i + 1][j], vs[i + 1][j1], vs[i][j1]]
                if flip:
                    quad = quad[::-1]
                uniq = []
                for v in quad:
                    if all((v.co - u.co).length > 1e-6 for u in uniq):
                        uniq.append(v)
                if len(uniq) < 3:
                    continue
                c = color(i, j, sum((v.co for v in uniq), Vector()) / len(uniq)) if callable(color) else color
                self.face(uniq, c)
        return vs

    def box(self, x0, x1, y0, y1, z0, z1, color, top=None, bottom=False):
        t = top or color
        self.poly([(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)], t)
        if bottom:
            self.poly([(x0, y1, z0), (x1, y1, z0), (x1, y0, z0), (x0, y0, z0)], color)
        self.poly([(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)], color)
        self.poly([(x1, y1, z0), (x0, y1, z0), (x0, y1, z1), (x1, y1, z1)], color)
        self.poly([(x0, y1, z0), (x0, y0, z0), (x0, y0, z1), (x0, y1, z1)], color)
        self.poly([(x1, y0, z0), (x1, y1, z0), (x1, y1, z1), (x1, y0, z1)], color)

    def tube(self, path, r, color, n=6, cap=False):
        """Tube lisse le long d'une polyligne."""
        path = [Vector(p) for p in path]
        rows = []
        prev = None
        for k, q in enumerate(path):
            a = path[max(0, k - 1)]
            b = path[min(len(path) - 1, k + 1)]
            axis = (b - a).normalized()
            if prev is None:
                helper = Vector((0, 0, 1)) if abs(axis.z) < 0.9 else Vector((1, 0, 0))
                u = axis.cross(helper).normalized()
            else:
                u = (prev - axis * prev.dot(axis)).normalized()
            w = axis.cross(u).normalized()
            prev = u
            rows.append([q + (u * math.cos(2 * math.pi * i / n) + w * math.sin(2 * math.pi * i / n)) * r for i in range(n)])
        self.grid(rows, color, closed=True, flip=True)
        if cap:
            self.poly(rows[-1][::-1], color)
            self.poly(rows[0], color)

    def strut(self, a, b, r, color, n=4):
        self.tube([a, b], r, color, n=n)

    def cyl(self, x, y, z0, z1, r, color, n=10, cap=True, top=None, ry=None):
        ry = ry or r
        ring0 = [(x + r * math.cos(2 * math.pi * k / n), y + ry * math.sin(2 * math.pi * k / n), z0) for k in range(n)]
        ring1 = [(px, py, z1) for px, py, _ in ring0]
        self.grid([ring0, ring1], color, closed=True, flip=True)
        if cap:
            self.poly(ring1, top or color)

    def ellipsoid(self, c, rx, ry, rz, color, lat=6, lon=12, z_from=-1.0):
        """Ellipsoïde, ou calotte au-dessus de `z_from` (fraction de rz)."""
        cx, cy, cz = c
        lo = math.asin(max(-1.0, z_from))
        rows = []
        for i in range(lat + 1):
            phi = min(lo + (math.pi / 2 - lo) * i / lat, math.pi / 2 - 1e-4)
            rows.append([(cx + rx * math.cos(phi) * math.cos(2 * math.pi * k / lon),
                          cy + ry * math.cos(phi) * math.sin(2 * math.pi * k / lon),
                          cz + rz * math.sin(phi)) for k in range(lon)])
        self.grid(rows, color, closed=True, flip=True)
        if z_from > -1:
            self.poly(rows[0][::-1], color)

    def torus(self, c, axis, R, r, color, n=12, m=4):
        """Tore autour de l'axe `axis` ('x' ou 'y')."""
        cx, cy, cz = c
        rows = []
        for i in range(n):
            a = 2 * math.pi * i / n
            ring = []
            for j in range(m):
                b = 2 * math.pi * j / m
                rr = R + r * math.cos(b)
                h = r * math.sin(b)
                if axis == "y":
                    ring.append((cx + rr * math.cos(a), cy + h, cz + rr * math.sin(a)))
                else:
                    ring.append((cx + h, cy + rr * math.cos(a), cz + rr * math.sin(a)))
            rows.append(ring)
        rows.append(rows[0])
        vs = [[self.vert(p) for p in row] for row in rows[:-1]]
        vs.append(vs[0])
        for i in range(n):
            for j in range(m):
                j1 = (j + 1) % m
                quad = [vs[i][j], vs[i + 1][j], vs[i + 1][j1], vs[i][j1]]
                self.face(quad[::-1] if axis == "y" else quad, color)

    def to_object(self, name):
        mesh = bpy.data.meshes.new(name)
        self.bm.to_mesh(mesh)
        mesh.update()
        mesh.shade_smooth()
        mesh.set_sharp_from_angle(angle=math.radians(40))
        if mesh.color_attributes:
            mesh.color_attributes.active_color = mesh.color_attributes[0]
        obj = bpy.data.objects.new(name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        return obj


# -- coque -----------------------------------------------------------------------


class Hull:
    """Coque paramétrique lissée.

    `u` ∈ [0, 1] de l'arrière à l'étrave, `z` absolu. Le livet monte vers
    l'avant (tonture), l'étrave est élancée (`stem_rake` : recul du pied
    d'étrave), la muraille s'évase en haut (`flare`), le bouchain est rond
    (`bilge` grand) ou en V (`bilge` = 1)."""

    def __init__(self, length, beam, freeboard, draft, *, bow=0.3, stern=0.9, sheer_fore=0.4, sheer_aft=0.1,
                 stem_rake=0.25, transom_rake=0.0, flare=0.12, bilge=3.0, entry=1.25, ox=0.0, oy=0.0, oz=0.0):
        self.L, self.B, self.D, self.T = length, beam, freeboard, draft
        self.bow, self.stern = bow, stern
        self.sheer_fore, self.sheer_aft = sheer_fore, sheer_aft
        self.stem_rake, self.transom_rake = stem_rake, transom_rake
        self.flare, self.bilge, self.entry = flare, bilge, entry
        self.o = Vector((ox, oy, oz))

    def sheer(self, u):
        fore = max(0.0, (u - 0.55) / 0.45) ** 2 * self.sheer_fore
        aft = max(0.0, (0.25 - u) / 0.25) ** 2 * self.sheer_aft
        return self.D * (1 + fore + aft)

    def half(self, u, z):
        top = self.sheer(u)
        t = max(0.0, min(1.0, (z + self.T) / (top + self.T)))
        wl = self.T / (top + self.T)
        if t <= wl:
            s = (1 - (1 - t / wl) ** self.bilge) ** (1 / self.bilge) * (1 - self.flare)
        else:
            s = (1 - self.flare) + self.flare * math.sin((t - wl) / (1 - wl) * math.pi / 2)
        b = 1.0
        if u > 1 - self.bow:
            k = (u - (1 - self.bow)) / self.bow
            p = lerp(self.entry, 2.2, smooth(t))
            b = max(0.0, 1 - k ** p) ** (1 / p)
        elif u < 0.2:
            b = lerp(self.stern, 1.0, math.sin(u / 0.2 * math.pi / 2))
        return self.B / 2 * s * b

    def x_at(self, u, z):
        top = self.sheer(1.0)
        t = max(0.0, min(1.0, (z + self.T) / (top + self.T)))
        fore = self.L / 2 - self.stem_rake * (1 - t) ** 1.6
        aft = -self.L / 2 + self.transom_rake * (1 - t)
        return lerp(aft, fore, u)

    def point(self, u, z, side, out=0.0):
        return self.o + Vector((self.x_at(u, z), side * (self.half(u, z) + out), z))

    def u_at(self, x, z=None):
        """u tel que x_at(u, z) = x (z : livet du milieu par défaut)."""
        z = self.D if z is None else z
        lo, hi = 0.0, 1.0
        for _ in range(30):
            mid = (lo + hi) / 2
            if self.x_at(mid, z) < x:
                lo = mid
            else:
                hi = mid
        return (lo + hi) / 2

    def build(self, p, bands, n=24, deck=DECK, deck_drop=0.0, bulwark=WHITE, camber=0.08):
        """Bordé. `bands` : [(niveau, couleur)] du bas vers le haut ; niveau
        = z absolu, ou ('top', dz) sous le livet. `deck_drop(u)` : pont
        sous le livet (pavois)."""
        us = [(0.5 * (1 - math.cos(math.pi * k / n))) ** 0.8 for k in range(n + 1)]
        specs = [-self.T] + [s for s, _ in bands]
        colors = [c for _, c in bands]
        fine = []
        for b in range(len(colors)):
            steps = 3 if b == 0 else 1
            fine += [(b, k / steps) for k in range(steps)]

        def zs(u):
            top = self.sheer(u)
            lv = [top - s[1] if isinstance(s, tuple) else min(s, top) for s in specs]
            return [lerp(lv[b], lv[b + 1], f) for b, f in fine] + [lv[-1]]

        for side in (-1, 1):
            rows = [[self.point(u, z, side) for z in zs(u)] for u in us]
            p.grid(rows, lambda i, j, c: colors[fine[j][0]], flip=side > 0)
        lv = zs(0.0)
        for j in range(len(lv) - 1):
            a, b = lv[j], lv[j + 1]
            p.poly([self.point(0, a, 1), self.point(0, a, -1), self.point(0, b, -1), self.point(0, b, 1)], colors[fine[j][0]])
        drop = deck_drop if callable(deck_drop) else (lambda u: deck_drop)
        rows, inner = [], []
        for u in us:
            top = self.sheer(u)
            dz = drop(u)
            w = max(0.0, self.half(u, top) - (0.12 if dz > 0.01 else 0.0))
            x = self.x_at(u, top)
            row = []
            for k in range(7):
                y = -w + 2 * w * k / 6
                c = camber * (1 - (y / w) ** 2) if w > 1e-6 else 0.0
                row.append(self.o + Vector((x, y, top - dz + c)))
            rows.append(row)
            inner.append((x, top, top - dz, w, self.half(u, top)))
        p.grid(rows, deck)
        if any(top - z > 0.01 for _, top, z, _, _ in inner):
            for side in (-1, 1):
                rows = [[self.o + Vector((x, side * w, z)), self.o + Vector((x, side * w, top)), self.o + Vector((x, side * hw, top))]
                        for x, top, z, w, hw in inner]
                p.grid(rows, bulwark, flip=side < 0)
        return us

    def edge(self, u0, u1, side, dz=0.0, out=0.0, n=20, z=None):
        """Polyligne au livet (moins `dz`), ou à la hauteur absolue `z`."""
        pts = []
        for k in range(n + 1):
            u = lerp(u0, u1, k / n)
            zz = (self.sheer(u) - dz) if z is None else z
            pts.append(self.point(u, zz, side, out))
        return pts

    def portholes(self, p, x0, x1, z0, z1, w, gap, color, out=0.03):
        """Fenêtres rectangulaires sur le bordé (partie droite)."""
        x = x0
        while x + w <= x1:
            for side in (-1, 1):
                ua, ub = self.u_at(x, z0), self.u_at(x + w, z0)
                pts = [self.point(ua, z0, side, out), self.point(ub, z0, side, out), self.point(ub, z1, side, out), self.point(ua, z1, side, out)]
                p.poly(pts if side < 0 else pts[::-1], color)
            x += w + gap


# -- superstructures ---------------------------------------------------------------


def plan(xa, xf, half, front=0.5, aft=0.1, n=8, point=0.0):
    """Contour d'un rouf (sens trigonométrique vu du dessus) : flancs droits,
    avant arrondi (`front` : longueur de l'arrondi en fraction de la largeur ;
    `point` > 0 le pince), coins arrière arrondis (`aft`)."""
    rf = max(0.01, front * half * 2)
    ra = max(0.01, aft * half * 2)
    e = 2.0 - point
    pts = [(xa + ra, -half)]
    for k in range(2 * n + 1):
        a = -math.pi / 2 + math.pi * k / (2 * n)
        c, s = math.cos(a), math.sin(a)
        pts.append((xf - rf + rf * abs(c) ** (2 / e), half * math.copysign(abs(s) ** (2 / e), s)))
    m = max(2, n // 2)
    for k in range(m + 1):
        a = math.pi / 2 + (math.pi / 2) * k / m
        pts.append((xa + ra + ra * math.cos(a), half - ra + ra * math.sin(a)))
    for k in range(1, m):
        a = math.pi + (math.pi / 2) * k / m
        pts.append((xa + ra + ra * math.cos(a), -half + ra + ra * math.sin(a)))
    out = []
    for q in pts:
        if not out or abs(out[-1][0] - q[0]) + abs(out[-1][1] - q[1]) > 1e-5:
            out.append(q)
    return out


def normals2d(pts):
    out = []
    n = len(pts)
    for k in range(n):
        a, b = Vector(pts[k - 1]), Vector(pts[(k + 1) % n])
        d = (b - a).normalized()
        out.append(Vector((d.y, -d.x)))
    return out


class House:
    """Rouf : contour `pts` de z0 à z1 ; l'avant recule en montant de
    `rake` (négatif : vitres penchées vers l'avant), les murs rentrent de
    `tumble`."""

    def __init__(self, pts, z0, z1, rake=0.0, tumble=0.0):
        self.pts, self.z0, self.z1, self.rake, self.tumble = pts, z0, z1, rake, tumble
        self.xa = min(x for x, _ in pts)
        self.xf = max(x for x, _ in pts)
        self.nrm = normals2d(pts)
        self.n = len(pts)

    def at(self, k, z, out=0.0):
        x, y = self.pts[k % self.n]
        t = (z - self.z0) / max(1e-6, self.z1 - self.z0)
        front = max(0.0, (x - self.xa) / max(1e-6, self.xf - self.xa))
        x -= self.rake * t * front ** 4
        nx, ny = self.nrm[k % self.n]
        x -= nx * self.tumble * t
        y -= ny * self.tumble * t
        return Vector((x + nx * out, y + ny * out, z))

    def build(self, p, color, top=None, roof=True, wall=None):
        rows = [[self.at(k, self.z0) for k in range(self.n)], [self.at(k, self.z1) for k in range(self.n)]]
        p.grid(rows, wall or color, closed=True, flip=True)
        if roof:
            p.poly(rows[1], top or color)
        return self

    def band(self, p, za, zb, color, out=0.03, keep=None):
        """Bandeau continu (vitrage, liston) sur les segments retenus."""
        for k in range(self.n):
            mx = (self.pts[k][0] + self.pts[(k + 1) % self.n][0]) / 2
            my = (self.pts[k][1] + self.pts[(k + 1) % self.n][1]) / 2
            if keep and not keep(mx, my):
                continue
            p.poly([self.at(k, za, out), self.at(k + 1, za, out), self.at(k + 1, zb, out), self.at(k, zb, out)], color)

    def _walk(self):
        """Longueurs cumulées du contour."""
        acc = [0.0]
        for k in range(self.n):
            acc.append(acc[-1] + (Vector(self.pts[(k + 1) % self.n]) - Vector(self.pts[k])).length)
        return acc

    def _at_s(self, acc, s, z, out):
        s %= acc[-1]
        k = max(i for i in range(self.n) if acc[i] <= s)
        t = (s - acc[k]) / max(1e-6, acc[k + 1] - acc[k])
        return self.at(k, z, out).lerp(self.at(k + 1, z, out), t), Vector(self.pts[k]).lerp(Vector(self.pts[(k + 1) % self.n]), t)

    def windows(self, p, za, zb, w, gap, color, out=0.03, keep=None):
        """Fenêtres régulières le long du contour."""
        acc = self._walk()
        s = gap / 2
        while s + w < acc[-1]:
            a0, m0 = self._at_s(acc, s, za, out)
            a1, m1 = self._at_s(acc, s + w, za, out)
            if not keep or (keep(m0.x, m0.y) and keep(m1.x, m1.y)):
                b1, _ = self._at_s(acc, s + w, zb, out)
                b0, _ = self._at_s(acc, s, zb, out)
                p.poly([a0, a1, b1, b0], color)
            s += w + gap

    def mullions(self, p, za, zb, step, color, out=0.05, keep=None, r=0.05):
        acc = self._walk()
        s = 0.0
        while s < acc[-1]:
            a, m = self._at_s(acc, s, za, out)
            if not keep or keep(m.x, m.y):
                b, _ = self._at_s(acc, s, zb, out)
                p.strut(a, b, r, color, n=4)
            s += step

    def rail(self, p, h, color=CHROME, inset=0.15, glass=None, step=1.6, keep=None):
        """Garde-corps sur le toit : panneaux vitrés (`glass`) ou filières."""
        z = self.z1
        ring = [self.at(k, z, -inset) for k in range(self.n)]
        runs, cur = [], []
        for k in range(self.n + 1):
            a, b = ring[k % self.n], ring[(k + 1) % self.n]
            cur.append(a)
            if keep and not keep((a.x + b.x) / 2, (a.y + b.y) / 2):
                if len(cur) > 1:
                    runs.append(cur)
                cur = []
        if len(cur) > 1:
            runs.append(cur)
        up = Vector((0, 0, h))
        for run in runs:
            p.tube([v + up for v in run], 0.035, color, n=4)
            if glass:
                for a, b in zip(run, run[1:]):
                    p.twin([a + Vector((0, 0, 0.1)), b + Vector((0, 0, 0.1)), b + up * 0.95, a + up * 0.95], glass)
            else:
                p.tube([v + up * 0.5 for v in run], 0.02, color, n=3)
            acc = 0.0
            for a, b in zip(run, run[1:]):
                d = (b - a).length
                while acc <= d:
                    q = a.lerp(b, acc / max(d, 1e-6))
                    p.strut(q, q + up, 0.025, color, n=3)
                    acc += step
                acc -= d


def rail_path(p, path, h, color=WHITE, step=1.5, r=0.035, glass=None):
    path = [Vector(q) for q in path]
    up = Vector((0, 0, h))
    p.tube([v + up for v in path], r, color, n=4)
    if glass:
        for a, b in zip(path, path[1:]):
            p.twin([a + Vector((0, 0, 0.1)), b + Vector((0, 0, 0.1)), b + up * 0.95, a + up * 0.95], glass)
    else:
        p.tube([v + up * 0.5 for v in path], r * 0.6, color, n=3)
    acc = 0.0
    for a, b in zip(path, path[1:]):
        d = (b - a).length
        while acc <= d:
            q = a.lerp(b, acc / max(d, 1e-6))
            p.strut(q, q + up, r * 0.7, color, n=3)
            acc += step
        acc -= d


def life_ring(p, x, y, z, side):
    # Bouée plaquée contre une paroi parallèle à x : tore d'axe y.
    p.torus((x, y + side * 0.08, z), "y", 0.3, 0.075, ORANGE)


def bollard(p, x, y, z, r=0.14, h=0.45):
    p.cyl(x, y, z, z + h, r, DARK, n=8)
    p.cyl(x, y, z + h, z + h + 0.07, r * 1.35, DARK, n=8)


def light(p, x, y, z, color, r=0.12):
    p.ellipsoid((x, y, z), r, r, r, color, lat=2, lon=6)


def bench(p, x, y, z, length, color, facing=1):
    """Banc à dossier ; `facing` : +1 regarde vers +x."""
    p.box(x - 0.25, x + 0.25, y - length / 2, y + length / 2, z + 0.4, z + 0.48, color)
    bx = x - 0.25 * facing
    p.box(bx - 0.05, bx + 0.05, y - length / 2, y + length / 2, z + 0.48, z + 0.95, color)
    for dy in (-length / 2 + 0.15, length / 2 - 0.15):
        p.box(x - 0.2, x + 0.2, y + dy - 0.04, y + dy + 0.04, z, z + 0.4, STEEL)


def raft_canister(p, x, y, z):
    rows = []
    for k in range(7):
        xx = x - 0.55 + 1.1 * k / 6
        r = 0.32 * math.sqrt(max(0.0, 1 - ((xx - x) / 0.6) ** 6))
        rows.append([(xx, y + r * math.cos(2 * math.pi * i / 8), z + 0.34 + r * math.sin(2 * math.pi * i / 8)) for i in range(8)])
    p.grid(rows, WHITE, closed=True)
    p.strut((x - 0.1, y, z + 0.66), (x - 0.1, y, z + 0.02), 0.035, RED, n=4)
    p.strut((x + 0.1, y, z + 0.66), (x + 0.1, y, z + 0.02), 0.035, RED, n=4)


def lifeboat(p, cx, cy, z, length=7.2, beam=2.4):
    """Canot de sauvetage fermé : coque et toit orange, hublots."""
    h = Hull(length, beam, 0.7, 0.55, bow=0.38, stern=0.5, sheer_fore=0.2, sheer_aft=0.12, stem_rake=0.35,
             transom_rake=0.15, flare=0.08, entry=1.6, ox=cx, oy=cy, oz=z + 0.55)
    h.build(p, [(("top", 0.3), ORANGE), (("top", 0.0), WHITE)], n=10, deck=ORANGE, camber=0.0)
    p.ellipsoid((cx - 0.2, cy, z + 1.2), length * 0.4, beam * 0.42, 0.95, ORANGE, lat=4, lon=14, z_from=0.0)
    p.box(cx + 0.8, cx + 1.9, cy - 0.45, cy + 0.45, z + 1.9, z + 2.35, ORANGE)
    p.box(cx + 1.88, cx + 1.92, cy - 0.38, cy + 0.38, z + 2.0, z + 2.25, GLASS)
    for dx in (-1.6, -0.5, 0.6):
        for s in (-1, 1):
            q = Vector((cx + dx, cy + s * beam * 0.37, z + 1.55))
            p.ellipsoid(tuple(q), 0.22, 0.09, 0.14, GLASS, lat=2, lon=6)


def davit(p, cx, y_in, y_out, z_deck, z_top):
    for dx in (-2.6, 2.6):
        path = [(cx + dx, y_in, z_deck), (cx + dx, y_in, z_top - 0.9), (cx + dx, lerp(y_in, y_out, 0.6), z_top), (cx + dx, y_out, z_top - 0.4)]
        p.tube(path, 0.12, STEEL, n=5)
        p.strut((cx + dx, y_out, z_top - 0.4), (cx + dx * 0.8, y_out, z_top - 1.2), 0.02, DARK, n=3)


def radome(p, x, y, z, r=0.55):
    p.cyl(x, y, z, z + 0.6, 0.15, WHITE, n=6)
    p.ellipsoid((x, y, z + 0.6 + r), r, r, r, WHITE, lat=4, lon=10)


# -- ferry : bac de port --------------------------------------------------------------


def make_ferry():
    p = Prop()
    L, B, D = 34.0, 8.6, 1.35
    h = Hull(L, B, D, 1.25, bow=0.24, stern=0.9, sheer_fore=0.25, sheer_aft=0.0, stem_rake=0.7, flare=0.05,
             bilge=3.5, entry=1.5, transom_rake=0.2)
    h.build(p, [(0.2, ANTIFOUL), (0.45, BLACK), (("top", 0.0), TEAL)], n=26, deck=DECK, camber=0.04)
    # Grosse défense noire au livet, tout autour (silhouette des bacs).
    for side in (-1, 1):
        p.tube(h.edge(0.0, 0.985, side, dz=0.12, out=0.1, n=26), 0.22, BLACK, n=6)
    p.tube([h.point(0.0, D - 0.12, -1, 0.1) + Vector((-0.1, 0, 0)), h.point(0.0, D - 0.12, 1, 0.1) + Vector((-0.1, 0, 0))], 0.22, BLACK, n=6)
    p.tube(h.edge(0.0, 0.98, -1, z=0.55, out=0.05, n=20), 0.07, DARK, n=4)
    p.tube(h.edge(0.0, 0.98, 1, z=0.55, out=0.05, n=20), 0.07, DARK, n=4)
    hw = B / 2 - 0.35
    z0 = D
    # Salon : tout vitré, avant arrondi incliné, toit = pont soleil.
    sx0, sx1 = -10.8, 11.0
    salon = House(plan(sx0, sx1, hw, front=0.42, aft=0.04, n=10), z0, z0 + 2.45, rake=1.0, tumble=0.1)
    salon.build(p, WHITE, top=DECK_GREEN)
    side = lambda x, y: x > sx0 + 0.3
    salon.band(p, z0 + 0.15, z0 + 0.8, TEAL, out=0.02)
    salon.band(p, z0 + 0.8, z0 + 2.15, GLASS, out=0.03, keep=side)
    salon.mullions(p, z0 + 0.8, z0 + 2.15, 1.7, WHITE, out=0.05, keep=side, r=0.055)
    salon.band(p, z0 + 2.15, z0 + 2.45, ORANGE, out=0.035)
    # Portes d'embarquement à l'avant des flancs (bleu clair, vitrées).
    for s in (-1, 1):
        for dx in (6.0, -6.0):
            p.box(dx - 0.9, dx + 0.9, s * (hw + 0.06) - 0.05, s * (hw + 0.06) + 0.05, z0, z0 + 2.1, SKY)
            p.box(dx - 0.75, dx + 0.75, s * (hw + 0.12) - 0.02, s * (hw + 0.12) + 0.02, z0 + 0.9, z0 + 1.95, GLASS_LIT)
    top = z0 + 2.45
    # Pont soleil : garde-corps vitré, bancs dos à dos.
    salon.rail(p, 1.05, CHROME, inset=0.12, glass=GLASS_RAIL, step=1.7, keep=lambda x, y: x > sx0 + 4.6)
    for k in range(6):
        bx = sx0 + 6.0 + k * 2.2
        for s in (-1, 1):
            bench(p, bx, s * 1.5, top, 2.2, BLUE, facing=1)
    # Tour arrière et timonerie surélevée (vitres penchées vers l'avant).
    tx0, tx1 = -16.4, -10.6
    tower = House(plan(tx0, tx1, 2.7, front=0.12, aft=0.15, n=6), z0, top + 0.0, rake=0.0)
    tower.build(p, WHITE, top=DECK)
    tower.band(p, z0 + 0.15, z0 + 0.8, TEAL, out=0.02)
    tower.windows(p, z0 + 1.0, z0 + 2.0, 0.8, 0.9, GLASS, keep=lambda x, y: x < tx1 - 0.3)
    for s in (-1, 1):
        p.box(tx0 + 1.3, tx0 + 2.3, s * 2.72 - 0.04, s * 2.72 + 0.04, z0, z0 + 2.0, SKY)
    wz0, wz1 = top, top + 2.3
    wh = House(plan(tx0 + 0.2, tx1 + 0.4, 3.0, front=0.1, aft=0.1, n=6), wz0, wz1, rake=-0.7)
    wh.build(p, WHITE, top=WHITE)
    wh.band(p, wz0 + 0.95, wz1 - 0.25, GLASS, out=0.03, keep=lambda x, y: x > tx0 + 1.2)
    wh.mullions(p, wz0 + 0.95, wz1 - 0.25, 1.2, WHITE, out=0.05, keep=lambda x, y: x > tx0 + 1.2, r=0.045)
    wh.band(p, wz0 + 0.3, wz0 + 0.55, ORANGE, out=0.03)
    roof = House(plan(tx0 + 0.0, tx1 + 1.4, 3.25, front=0.1, aft=0.1, n=6), wz1, wz1 + 0.2)
    roof.build(p, ORANGE, top=WHITE)
    # Mât radar en portique, feux, pavillon.
    mz = wz1 + 0.2
    mx = tx0 + 2.4
    for s in (-1, 1):
        p.strut((mx, s * 0.9, mz), (mx + 0.25, s * 0.6, mz + 2.4), 0.07, WHITE, n=5)
    p.box(mx + 0.05, mx + 0.45, -0.75, 0.75, mz + 2.4, mz + 2.55, WHITE)
    p.box(mx - 0.8, mx + 1.2, -0.08, 0.08, mz + 2.75, mz + 2.88, DARK)
    p.cyl(mx + 0.25, 0, mz + 2.55, mz + 2.75, 0.1, DARK, n=6)
    light(p, mx + 0.25, 0, mz + 3.1, WHITE)
    light(p, tx1 + 0.4, -3.05, wz1 - 0.3, RED, r=0.1)
    light(p, tx1 + 0.4, 3.05, wz1 - 0.3, GREEN, r=0.1)
    p.strut((-L / 2 + 0.6, 0, D), (-L / 2 + 0.6, 0, D + 2.6), 0.04, CHROME)
    p.twin([(-L / 2 + 0.6, 0, D + 2.55), (-L / 2 - 0.5, 0, D + 2.4), (-L / 2 - 0.5, 0, D + 1.85), (-L / 2 + 0.6, 0, D + 2.0)], BLUE)
    # Pont avant (accès à quai) : garde-corps, bittes, bouées, radeaux.
    for side in (-1, 1):
        rail_path(p, h.edge(0.84, 0.99, side, out=-0.15, n=8), 1.0, CHROME, step=1.3, r=0.03)
        bollard(p, sx1 + 1.0, side * 2.9, h.sheer(h.u_at(sx1 + 1.0)))
        bollard(p, -L / 2 + 0.9, side * 3.2, D)
        life_ring(p, sx0 + 1.0, side * (hw + 0.03), z0 + 1.6, side)
        life_ring(p, tx0 + 3.8, side * 2.7, z0 + 1.5, side)
        raft_canister(p, sx0 + 3.0, side * (hw - 0.55), top)
    p.cyl(L / 2 - 3.2, 0, h.sheer(0.9) - 0.02, h.sheer(0.9) + 0.4, 0.38, DARK, n=10, top=STEEL)
    return p


# -- navire : caboteur côtier -----------------------------------------------------------


def make_ship():
    p = Prop()
    L, B, D = 92.0, 16.0, 6.2
    h = Hull(L, B, D, 4.6, bow=0.26, stern=0.9, sheer_fore=0.3, sheer_aft=0.02, stem_rake=6.0, flare=0.08,
             bilge=4.0, entry=1.2, transom_rake=0.8)
    h.build(p, [(0.0, ANTIFOUL), (3.2, HULL_BLACK), (("top", 0.25), RED), (("top", 0.0), WHITE)],
            n=36, deck=DECK, deck_drop=lambda u: 1.1 * smooth((u - 0.83) / 0.06), bulwark=WHITE, camber=0.15)
    # Rangée de fenêtres dans la bande rouge (cabines), hublots dans le noir.
    h.portholes(p, -38.0, 30.0, 4.4, 5.3, 1.1, 0.9, GLASS)
    h.portholes(p, -30.0, 22.0, 1.6, 2.0, 0.45, 2.55, DARK)
    # Écubiers et ancres.
    for s in (-1, 1):
        u = 0.955
        q = h.point(u, D + 0.6, s, 0.02)
        p.ellipsoid(tuple(q), 0.6, 0.12, 0.45, BLACK, lat=2, lon=8)
        a = q + Vector((-0.15, s * 0.1, -0.45))
        p.strut(a, a + Vector((-0.1, 0, -1.3)), 0.11, DARK)
        p.strut(a + Vector((-0.55, 0, -1.25)), a + Vector((0.35, 0, -1.4)), 0.13, DARK)
    hw = B / 2 - 0.4
    z = D
    H = 2.85
    # Pont 4 (premier niveau blanc) : presque toute la longueur.
    d4 = House(plan(-41.0, 31.0, hw, front=0.3, aft=0.03, n=10), z, z + H, rake=0.5, tumble=0.04)
    d4.build(p, WHITE, top=DECK)
    d4.windows(p, z + 1.0, z + 2.05, 1.3, 0.85, GLASS, keep=lambda x, y: x > -40.0)
    d4.band(p, z + H - 0.12, z + H, IVORY, out=0.04)
    z += H
    # Pont 5 : pont promenade des canots (rentré), terrasse à l'arrière.
    hw5 = hw - 1.9
    d5 = House(plan(-34.0, 27.0, hw5, front=0.35, aft=0.04, n=10), z, z + H, rake=0.7, tumble=0.04)
    d5.build(p, WHITE, top=DECK)
    d5.windows(p, z + 0.95, z + 2.1, 1.6, 0.7, GLASS, keep=lambda x, y: x > -33.0)
    for s in (-1, 1):
        rail_path(p, [(-40.5, s * (hw - 0.15), z), (30.0, s * (hw - 0.15), z)], 1.05, WHITE, step=2.2, r=0.04)
    rail_path(p, [(-40.6, -(hw - 0.15), z), (-40.6, hw - 0.15, z)], 1.05, WHITE, step=2.0, r=0.04)
    z5 = z
    z += H
    # Pont 6 : salons panoramiques (grands vitrages).
    hw6 = hw5
    d6 = House(plan(-27.0, 24.0, hw6, front=0.4, aft=0.04, n=10), z, z + H, rake=0.8, tumble=0.04)
    d6.build(p, WHITE, top=DECK)
    d6.windows(p, z + 0.7, z + 2.3, 2.2, 0.35, GLASS, keep=lambda x, y: x > -26.0)
    for s in (-1, 1):
        rail_path(p, [(-33.6, s * (hw5 - 0.15), z), (-27.4, s * (hw5 - 0.15), z)], 1.05, WHITE, step=2.0)
    rail_path(p, [(-33.6, -(hw5 - 0.15), z), (-33.6, hw5 - 0.15, z)], 1.05, WHITE, step=2.0, glass=GLASS_RAIL)
    z += H
    # Pont 7 : passerelle à l'avant (ailerons), cabines, pont soleil arrière.
    d7 = House(plan(-14.0, 21.5, hw6 - 0.3, front=0.25, aft=0.04, n=10), z, z + H, rake=0.6, tumble=0.0)
    d7.build(p, WHITE, top=IVORY)
    d7.windows(p, z + 1.0, z + 2.0, 1.1, 0.9, GLASS, keep=lambda x, y: -13.0 < x < 15.0)
    d7.band(p, z + 1.0, z + 2.45, GLASS, out=0.03, keep=lambda x, y: x > 16.0)
    d7.mullions(p, z + 1.0, z + 2.45, 1.25, WHITE, out=0.05, keep=lambda x, y: x > 16.0, r=0.05)
    for s in (-1, 1):
        p.box(15.0, 19.5, s * (hw6 - 0.3), s * (B / 2 - 0.1), z + 0.0, z + 2.75, WHITE, top=IVORY)
        p.box(19.48, 19.56, s * (hw6 + 0.1), s * (B / 2 - 0.3), z + 1.0, z + 2.45, GLASS)
        p.box(15.2, 19.3, s * (B / 2 - 0.1) - 0.04 * s - 0.02, s * (B / 2 - 0.1) - 0.04 * s + 0.02, z + 1.0, z + 2.45, GLASS)
        light(p, 17.5, s * (B / 2 - 0.05), z + 2.95, GREEN if s > 0 else RED, r=0.14)
    rail_path(p, [(-26.6, -(hw6 - 0.15), z), (-14.6, -(hw6 - 0.15), z)], 1.05, WHITE, step=2.0, glass=GLASS_RAIL)
    rail_path(p, [(-26.6, hw6 - 0.15, z), (-14.6, hw6 - 0.15, z)], 1.05, WHITE, step=2.0, glass=GLASS_RAIL)
    rail_path(p, [(-26.6, -(hw6 - 0.15), z), (-26.6, hw6 - 0.15, z)], 1.05, WHITE, step=2.0, glass=GLASS_RAIL)
    # Transats du pont soleil.
    for k in range(4):
        for s in (-1, 1):
            cx = -25.0 + k * 2.4
            p.box(cx - 0.35, cx + 0.35, s * 3.2 - 0.95, s * 3.2 + 0.95, z, z + 0.32, WHITE, top=CUSHION)
    p.box(-25.5, -16.0, -1.5, 1.5, z - 0.02, z + 0.06, TEAK)
    z7 = z
    z += H
    # Toit de passerelle : mât radar avant à radôme, mât arrière.
    p.box(-14.2, 21.7, -(hw6 - 0.1), hw6 - 0.1, z, z + 0.18, WHITE, top=DECK)
    mx = 12.0
    for dy in (-1.4, 1.4):
        p.strut((mx - 1.0, dy, z + 0.18), (mx, dy * 0.3, z + 5.0), 0.16, WHITE, n=6)
    p.strut((mx + 1.2, 0, z + 0.18), (mx, 0, z + 5.0), 0.16, WHITE, n=6)
    p.box(mx - 0.8, mx + 0.8, -1.6, 1.6, z + 3.3, z + 3.55, WHITE)
    p.box(mx - 0.15, mx + 0.15, -2.2, 2.2, z + 3.85, z + 4.05, DARK)
    p.cyl(mx, 0, z + 3.55, z + 3.85, 0.18, DARK, n=6)
    radome(p, mx - 0.6, 1.2, z + 3.55, 0.45)
    p.strut((mx, 0, z + 5.0), (mx, 0, z + 7.0), 0.06, WHITE)
    light(p, mx, 0, z + 7.1, WHITE)
    radome(p, -2.0, 0.0, z + 0.18, 0.9)
    radome(p, 2.5, -2.0, z + 0.18, 0.6)
    # Cheminée noire inclinée vers l'arrière (sans marque), bandeau blanc.
    fx, fz = -20.0, z7
    fpts = plan(fx - 3.2, fx + 2.6, 2.0, front=0.8, aft=0.3, n=6)
    rows = []
    levels = [(0.0, WHITE), (1.2, WHITE), (1.35, BLACK), (4.6, BLACK), (4.8, WHITE), (5.0, BLACK), (6.6, BLACK)]
    for zz, _ in levels:
        t = zz / 6.6
        rows.append([(x - 2.0 * t + (0.0 if x < fx else 0.0), y * (1 - 0.08 * t), fz + zz + (fx - x) * 0.12 * t) for x, y in fpts])
    p.grid(rows, lambda i, j, c: levels[i + 1][1] if i + 1 < len(levels) else BLACK, closed=True, flip=True)
    p.poly(rows[-1], DARK)
    p.cyl(fx - 2.8, 0, rows[-1][0][2] - 0.3, rows[-1][0][2] + 0.6, 0.35, DARK, n=8)
    p.cyl(fx - 1.8, 0, rows[-1][0][2] - 0.3, rows[-1][0][2] + 0.4, 0.3, DARK, n=8)
    # Canots orange sous bossoirs, sur le pont promenade.
    for s in (-1, 1):
        for k, cx in enumerate((-22.0, -12.0, 4.0)):
            y = s * (hw - 0.8)
            lifeboat(p, cx, y, z5 + 0.6, length=7.6, beam=2.3)
            davit(p, cx, s * (hw5 + 0.2), s * (hw - 0.8), z5, z5 + 3.8)
        for k in range(4):
            raft_canister(p, -6.5 + k * 1.3, s * (hw - 1.1), z5)
    # Gaillard d'avant : guindeaux, chaînes, bittes, grue de chargement.
    fd = h.sheer(0.88) - 1.1
    for s in (-1, 1):
        p.cyl(36.0, s * 2.0, fd, fd + 0.9, 0.7, DARK, n=10, top=STEEL)
        p.strut((36.0, s * 2.0, fd + 0.05), (41.2, s * 2.4, fd + 0.05), 0.13, DARK)
        bollard(p, 33.5, s * 5.2, h.sheer(0.86) - 1.1, r=0.28, h=0.6)
        bollard(p, -L / 2 + 5.0, s * 5.8, D, r=0.28, h=0.6)
    p.cyl(32.5, 0, D, D + 4.0, 0.45, STEEL, n=8)
    p.strut((32.5, 0, D + 3.6), (39.0, 0, D + 1.5), 0.25, STEEL, n=6)
    bx = h.x_at(0.995, h.sheer(0.995))
    p.strut((bx - 1.4, 0, h.sheer(0.98) - 1.1), (bx - 1.4, 0, h.sheer(0.98) + 5.0), 0.07, WHITE)
    # Pont arrière : bittes, garde-corps, pavillon.
    for side in (-1, 1):
        rail_path(p, h.edge(0.0, 0.03, side, out=-0.2, n=3), 1.1, WHITE, step=1.8)
    rail_path(p, [h.point(0.0, D, -1, -0.2) + Vector((0.2, 0, 0)), h.point(0.0, D, 1, -0.2) + Vector((0.2, 0, 0))], 1.1, WHITE, step=1.8)
    fs = h.x_at(0.0, D) + 0.8
    p.strut((fs, 0, D), (fs, 0, D + 4.2), 0.06, WHITE)
    p.twin([(fs, 0, D + 4.1), (fs - 1.6, 0, D + 3.95), (fs - 1.6, 0, D + 3.05), (fs, 0, D + 3.2)], RED)
    return p


# -- voilier ------------------------------------------------------------------------


def sailboat_hull(p):
    L, B, D = 10.0, 3.3, 0.95
    h = Hull(L, B, D, 0.55, bow=0.45, stern=0.8, sheer_fore=0.25, sheer_aft=0.0, stem_rake=0.2,
             transom_rake=-0.3, flare=0.12, bilge=2.2, entry=1.15)
    h.build(p, [(0.08, ANTIFOUL), (0.16, NAVY), (("top", 0.13), WHITE), (("top", 0.07), NAVY), (("top", 0.0), WHITE)],
            n=18, deck=WHITE, camber=0.06)
    for s in (-1, 1):
        p.tube(h.edge(0.02, 0.985, s, dz=-0.02, n=16), 0.03, CHROME, n=4)
    # Rouf bas : vitrages sombres allongés, avant incliné.
    rf = House(plan(-1.4, 2.5, 1.0, front=0.65, aft=0.08, n=8, point=0.4), D, D + 0.55, rake=0.5, tumble=0.12)
    rf.build(p, WHITE, top=IVORY)
    rf.band(p, D + 0.22, D + 0.4, GLASS, out=0.02, keep=lambda x, y: -1.0 < x < 2.2)
    p.box(0.2, 1.4, -0.45, 0.45, D + 0.55, D + 0.57, GLASS)
    # Cockpit en creux, bancs en teck, barre à roue, capote repliée.
    p.box(-4.15, -1.4, -0.95, 0.95, D - 0.38, D - 0.36, TEAK)
    for s in (-1, 1):
        p.poly([(-4.15, s * 0.95, D - 0.38), (-1.4, s * 0.95, D - 0.38), (-1.4, s * 0.95, D), (-4.15, s * 0.95, D)][:: -s], WHITE)
        p.box(-3.9, -1.55, s * 0.72 - 0.22, s * 0.72 + 0.22, D - 0.38, D - 0.08, WHITE, top=TEAK)
    p.poly([(-1.4, -0.95, D - 0.38), (-1.4, 0.95, D - 0.38), (-1.4, 0.95, D), (-1.4, -0.95, D)], WHITE)
    p.poly([(-4.15, 0.95, D - 0.38), (-4.15, -0.95, D - 0.38), (-4.15, -0.95, D), (-4.15, 0.95, D)], WHITE)
    p.torus((-3.5, 0, D + 0.25), "x", 0.45, 0.03, CHROME, n=12, m=3)
    p.strut((-3.5, 0, D - 0.36), (-3.5, 0, D + 0.25), 0.04, CHROME)
    p.tube([(-1.45, -0.9, D), (-1.3, -0.85, D + 0.25), (-1.25, 0, D + 0.32), (-1.3, 0.85, D + 0.25), (-1.45, 0.9, D)], 0.1, CANVAS, n=5)
    # Filières, balcons avant et arrière.
    for s in (-1, 1):
        rail_path(p, h.edge(0.15, 0.9, s, out=-0.1, n=8), 0.6, CHROME, step=1.5, r=0.018)
    bow = Vector((h.x_at(1.0, h.sheer(1.0)), 0, h.sheer(1.0)))
    rail_path(p, [h.point(0.9, h.sheer(0.9), -1, -0.1), bow + Vector((-0.2, 0, 0)), h.point(0.9, h.sheer(0.9), 1, -0.1)], 0.6, CHROME, step=0.6, r=0.02)
    sx = h.x_at(0.0, D)
    rail_path(p, [(sx + 0.6, -1.25, D), (sx + 0.15, -0.5, D), (sx + 0.15, 0.5, D), (sx + 0.6, 1.25, D)], 0.65, CHROME, step=0.7, r=0.02)
    # Mât à barres de flèche, haubans, étai, pataras.
    mx = 0.9
    top = D + 13.2
    p.cyl(mx, 0, D + 0.55, top, 0.1, CHROME, n=8, ry=0.07)
    for s in (-1, 1):
        sp = Vector((mx - 0.15, s * 0.9, D + 7.4))
        p.strut((mx, 0, D + 7.4), sp, 0.025, CHROME, n=3)
        p.strut((mx, 0, top - 2.8), sp, 0.01, DARK, n=3)
        p.strut(sp, (mx - 0.4, s * 1.55, D + 0.05), 0.01, DARK, n=3)
        p.strut((mx, 0, D + 7.3), (mx - 0.1, s * 1.5, D + 0.05), 0.008, DARK, n=3)
    p.strut((mx, 0, top - 2.6), bow + Vector((-0.1, 0, 0)), 0.012, DARK, n=3)
    p.strut((mx, 0, top), (sx + 0.2, 0, D + 0.1), 0.012, DARK, n=3)
    light(p, mx, 0, top + 0.08, WHITE, r=0.08)
    return h, D, mx, top, bow


def make_sailboat():
    p = Prop()
    h, D, mx, top, bow = sailboat_hull(p)
    # Bôme et grand-voile ferlée dans son lazy-bag bleu.
    boom_z = D + 1.75
    p.strut((mx, 0, boom_z), (-3.8, 0, boom_z), 0.07, CHROME, n=6)
    rows = []
    for k in range(10):
        x = lerp(mx - 0.2, -3.6, k / 9)
        r = lerp(0.24, 0.12, k / 9)
        rows.append([(x, r * math.cos(2 * math.pi * i / 8), boom_z + 0.22 + 1.3 * r * math.sin(2 * math.pi * i / 8)) for i in range(8)])
    p.grid(rows, CANVAS, closed=True, flip=True)
    p.poly(rows[0][::-1], CANVAS)
    p.poly(rows[-1], CANVAS)
    # Génois enroulé sur l'étai : fuseau à bande anti-UV.
    fore = bow + Vector((-0.1, 0, 0.25))
    head = Vector((mx, 0, top - 2.6))
    path = [fore.lerp(head, k / 12) for k in range(13)]
    for k in range(12):
        r = 0.035 + 0.06 * math.sin(math.pi * (k + 0.5) / 12)
        p.strut(path[k], path[k + 1], r, CANVAS, n=6)
    # Annexe semi-rigide sur le pont avant.
    p.ellipsoid((2.9, 0, D + 0.22), 0.95, 0.6, 0.22, DARK, lat=2, lon=12, z_from=0.0)
    return p


def sail_surface(p, luff_a, luff_b, clew, depth, color, uv=None, rows=9, cols=6):
    """Voile galbée : guindant a → b, point d'écoute `clew`, creux `depth`
    (fraction de la corde) vers +y. `uv` : bande anti-UV sur chute et
    bordure."""
    a, b, c = Vector(luff_a), Vector(luff_b), Vector(clew)
    grid = []
    for i in range(rows + 1):
        t = i / rows
        l = a.lerp(b, t)
        leech = c.lerp(b, t)
        chord = (leech - l).length
        grid.append([l.lerp(leech, j / cols) + Vector((0, 1, 0)) * depth * chord * math.sin(math.pi * (j / cols) ** 0.8) * (1 - 0.4 * t)
                     for j in range(cols + 1)])

    def col(i, j, _):
        if uv and (j == cols - 1 or i == 0):
            return uv
        return color

    p.grid(grid, col)
    p.grid(grid, col, flip=True)


def make_sailboat_sailing():
    p = Prop()
    h, D, mx, top, bow = sailboat_hull(p)
    boom_z = D + 1.75
    clew = Vector((-3.7, 1.05, boom_z))
    p.strut((mx, 0, boom_z), clew, 0.07, CHROME, n=6)
    sail_surface(p, (mx - 0.08, 0, boom_z + 0.05), (mx - 0.08, 0, top - 0.2), clew + Vector((0.1, 0, 0.05)), 0.1, SAIL)
    for k in range(1, 5):
        t = k / 5
        a = Vector((mx - 0.08, 0, lerp(boom_z, top - 0.2, t)))
        b = clew.lerp(Vector((mx - 0.08, 0, top - 0.2)), t)
        p.strut(a.lerp(b, 0.6) + Vector((0, 0.12 * (1 - t), 0)), b + Vector((0, 0.02, 0)), 0.018, IVORY, n=3)
    sail_surface(p, bow + Vector((-0.1, 0, 0.25)), (mx + 0.05, 0, top - 2.6), (-1.5, 1.3, D + 0.7), 0.13, SAIL, uv=CANVAS)
    return p


# -- vedette : bowrider ----------------------------------------------------------------


def make_motorboat():
    p = Prop()
    L, B, D = 7.3, 2.7, 0.95
    h = Hull(L, B, D, 0.45, bow=0.48, stern=0.97, sheer_fore=0.3, sheer_aft=0.0, stem_rake=0.75, flare=0.15,
             bilge=1.0, entry=1.05, transom_rake=0.15)
    h.build(p, [(0.06, ANTIFOUL), (0.12, WHITE), (("top", 0.26), NAVY), (("top", 0.2), CHROME), (("top", 0.0), WHITE)],
            n=18, deck=WHITE, camber=0.05)
    for s in (-1, 1):
        p.tube(h.edge(0.02, 0.985, s, dz=0.02, out=0.02, n=16), 0.035, DARK, n=4)
    # Proue ouverte : banquettes crème en U.
    for s in (-1, 1):
        pts = h.edge(0.62, 0.9, s, dz=0.0, out=-0.35, n=6)
        for a, b in zip(pts, pts[1:]):
            p.box(min(a.x, b.x), max(a.x, b.x), min(a.y, b.y) - 0.15 if s < 0 else min(a.y, b.y) - 0.1,
                  max(a.y, b.y) + 0.1 if s < 0 else max(a.y, b.y) + 0.15, D - 0.15, D + 0.12, CUSHION)
    p.box(1.4, 3.3, -0.45, 0.45, D - 0.3, D - 0.28, DARK)
    # Console et pare-brise enveloppant cerclé de chrome.
    cz = D
    for s in (-1, 1):
        dash = House(plan(0.0, 1.35, 0.42, front=0.4, aft=0.1, n=6), cz, cz + 0.7, rake=0.25)
        dash.pts = [(x, y + s * 0.72) for x, y in dash.pts]
        dash.nrm = normals2d(dash.pts)
        dash.build(p, WHITE, top=DARK)
    rows = []
    for k in range(11):
        a = -math.pi / 2 + math.pi * k / 10
        bx, by = 1.0 + 0.55 * math.cos(a), 1.22 * math.sin(a)
        rows.append([(bx, by, cz + 0.7), (bx - 0.28 * math.cos(a) - 0.3, by * 0.97, cz + 1.15)])
    p.grid(rows, GLASS)
    p.grid(rows, GLASS, flip=True)
    p.tube([r[1] for r in rows], 0.025, CHROME, n=4)
    # Sièges pilote, banquette arrière, bain de soleil.
    for s in (-1, 1):
        p.box(-0.85, -0.25, s * 0.62 - 0.27, s * 0.62 + 0.27, D - 0.3, D + 0.22, CUSHION)
        p.box(-0.9, -0.78, s * 0.62 - 0.27, s * 0.62 + 0.27, D + 0.22, D + 0.72, CUSHION)
    p.box(-3.3, -2.55, -1.1, 1.1, D - 0.3, D + 0.15, CUSHION)
    p.box(-3.45, -3.3, -1.1, 1.1, D + 0.15, D + 0.6, CUSHION)
    p.box(-3.65, -3.45, -1.1, 1.1, D - 0.1, D + 0.2, CUSHION)
    p.box(-2.9, 0.0, -1.15, 1.15, D - 0.32, D - 0.3, TEAK)
    # Bimini replié dans sa housse, arceaux.
    for s in (-1, 1):
        p.strut((-2.6, s * 1.15, D), (-3.6, s * 1.1, D + 0.95), 0.025, CHROME, n=4)
    p.tube([(-3.62, -1.1, D + 0.98), (-3.62, 0, D + 1.05), (-3.62, 1.1, D + 0.98)], 0.14, CANVAS, n=6, cap=True)
    # Plage arrière et gros hors-bord noir.
    tx = h.x_at(0.0, 0.3)
    p.box(tx - 0.55, tx + 0.05, -1.25, 1.25, 0.25, 0.33, TEAK)
    ox = tx - 0.45
    rows = []
    for k in range(9):
        zz = D + 0.05 + 0.75 * k / 8
        sx = 0.38 * math.sqrt(max(0.0, 1 - ((k / 8) * 1.6 - 0.6) ** 2 * 0.6))
        rows.append([(ox - 0.3 + sx * 1.3 * math.cos(2 * math.pi * i / 10), 0.95 * sx * math.sin(2 * math.pi * i / 10), zz) for i in range(10)])
    p.grid(rows, BLACK, closed=True, flip=True)
    p.poly(rows[-1], BLACK)
    p.poly(rows[0][::-1], BLACK)
    p.box(ox - 0.12, ox + 0.05, -0.18, 0.18, D + 0.35, D + 0.5, CHROME)
    p.box(ox - 0.42, ox - 0.18, -0.11, 0.11, -0.45, D + 0.05, BLACK)
    p.box(ox - 0.7, ox - 0.05, -0.13, 0.13, -0.45, -0.32, BLACK)
    # Feux de navigation, taquets, mât de feu de mouillage.
    bx = h.x_at(0.97, h.sheer(0.97))
    light(p, bx - 0.15, -0.14, h.sheer(0.97) + 0.04, RED, r=0.07)
    light(p, bx - 0.15, 0.14, h.sheer(0.97) + 0.04, GREEN, r=0.07)
    p.strut((-3.0, 0, D + 0.6), (-3.0, 0, D + 1.6), 0.02, CHROME)
    light(p, -3.0, 0, D + 1.65, WHITE, r=0.06)
    for s in (-1, 1):
        p.box(2.7, 2.95, s * 0.95 - 0.04, s * 0.95 + 0.04, h.sheer(0.84), h.sheer(0.84) + 0.07, CHROME)
        p.box(-3.7, -3.45, s * 1.25 - 0.04, s * 1.25 + 0.04, D, D + 0.07, CHROME)
    return p


# -- porte-conteneurs ----------------------------------------------------------------

# Couleurs des conteneurs (sans marque), choisies sans ordre apparent.
BOX_COLORS = [(0.62, 0.14, 0.08), (0.1, 0.27, 0.55), (0.12, 0.4, 0.2), (0.8, 0.5, 0.08), (0.45, 0.46, 0.48),
              (0.7, 0.7, 0.68), (0.42, 0.12, 0.1), (0.05, 0.42, 0.45), (0.15, 0.17, 0.35), (0.78, 0.33, 0.1)]


def box_stack(p, x0, length, y0, z0, tiers, seed):
    """Pile de conteneurs de `length` m (12,19 ou 6,06) à la rangée `y0`
    (milieu), depuis `z0` ; une ligne sombre entre deux niveaux."""
    w, h = 2.44, 2.59
    for k in range(tiers):
        c = BOX_COLORS[(seed * 7 + k * 3 + seed // 3) % len(BOX_COLORS)]
        z = z0 + k * h
        p.box(x0, x0 + length - 0.08, y0 - w / 2 + 0.03, y0 + w / 2 - 0.03, z, z + h - 0.06, c)
        p.box(x0 + 0.02, x0 + length - 0.1, y0 - w / 2 + 0.06, y0 + w / 2 - 0.06, z + h - 0.06, z + h, DARK)


def make_container_ship():
    """Caboteur porte-conteneurs (feeder) d'environ 100 m : coque bleue à
    carène rouge, brise-lames blanc sur le gaillard, cales ouvertes à
    hiloires rouges chargées sur trois ou quatre hauteurs, château blanc à
    l'arrière avec passerelle à ailerons, mât radar."""
    p = Prop()
    L, B, D = 100.0, 18.0, 7.0
    h = Hull(L, B, D, 5.0, bow=0.24, stern=0.92, sheer_fore=0.32, sheer_aft=0.03, stem_rake=5.0, flare=0.1,
             bilge=4.5, entry=1.15, transom_rake=1.0)
    royal = (0.05, 0.14, 0.48)
    h.build(p, [(0.0, ANTIFOUL), (0.35, ANTIFOUL), (("top", 0.0), royal)], n=36, deck=DECK,
            deck_drop=lambda u: 1.3 * smooth((u - 0.82) / 0.05), bulwark=royal, camber=0.1)
    # Gaillard : brise-lames blanc en V, guindeaux, mât avant.
    fd = h.sheer(0.9)
    bx = 36.0
    for s in (-1, 1):
        p.twin([(bx, 0, D), (bx - 4.0, s * 7.0, D), (bx - 4.0, s * 7.0, D + 2.4), (bx, 0, D + 3.4)], WHITE)
        p.cyl(41.0, s * 2.0, fd - 1.2, fd - 0.4, 0.6, DARK, n=8, top=STEEL)
        bollard(p, 44.0, s * 3.8, fd - 1.3, r=0.25, h=0.5)
    p.cyl(43.5, 0, fd - 1.3, fd + 5.5, 0.22, WHITE, n=6)
    light(p, 43.5, 0, fd + 5.6, WHITE)
    # Cales : hiloires rouges, conteneurs de 40 pieds sur six rangées.
    hx0, hx1 = -27.0, 34.0
    hw = 7.6
    p.box(hx0, hx1, -hw, hw, D, D + 1.4, RED, top=DARK)
    for s in (-1, 1):
        rail_path(p, [(hx0 - 9.0, s * (B / 2 - 0.25), D), (hx1 + 1.0, s * (B / 2 - 0.25), D)], 1.0, WHITE, step=2.4, r=0.035)
    bays = [(hx0 + 0.6 + k * 12.25, 12.19) for k in range(4)] + [(hx0 + 0.6 + 4 * 12.25, 6.06), (hx0 + 0.6 + 4 * 12.25 + 6.12, 6.06)]
    tiers = [[3, 3, 4, 4, 3, 2], [4, 4, 4, 3, 3, 3], [2, 3, 4, 4, 4, 3], [3, 4, 3, 2, 4, 4], [2, 2, 3, 3, 2, 1], [1, 2, 2, 2, 2, 0]]
    for b, (x0, length) in enumerate(bays):
        for r in range(6):
            y = -6.1 + r * 2.44
            n = tiers[b][r]
            if n:
                box_stack(p, x0, length, y, D + 1.4, n, b * 6 + r)
    # Château à l'arrière : cinq niveaux blancs à fenêtres, passerelle à
    # ailerons et vitrage continu, mât radar, cheminée intégrée.
    xa, xf = -46.0, -33.0
    z = D
    H = 2.8
    for level in range(5):
        half = B / 2 - 1.2 if level < 2 else B / 2 - 2.4
        house = House(plan(xa + 0.6 * level, xf, half, front=0.02, aft=0.05, n=3), z, z + H)
        house.build(p, WHITE, top=DECK)
        house.windows(p, z + 1.0, z + 2.0, 1.0, 1.6, GLASS, keep=lambda x, y: x > xf - 0.5 or abs(abs(y) - half) < 0.3)
        z += H
    # Passerelle : plus large, vitrage continu vers l'avant, ailerons.
    bridge = House(plan(xa + 3.5, xf + 0.4, B / 2 - 0.2, front=0.02, aft=0.05, n=3), z, z + 2.9, rake=-0.3)
    bridge.build(p, WHITE, top=IVORY)
    bridge.band(p, z + 1.0, z + 2.3, GLASS, out=0.04, keep=lambda x, y: x > xf - 1.0)
    for s in (-1, 1):
        light(p, xf - 1.5, s * (B / 2 - 0.1), z + 2.0, GREEN if s > 0 else RED, r=0.16)
    z += 2.9
    p.box(xa + 4.0, xf, -3.0, 3.0, z, z + 0.4, WHITE)
    mx = -40.0
    p.strut((mx, 0, z + 0.4), (mx, 0, z + 6.0), 0.3, BLACK, n=6)
    p.box(mx - 1.2, mx + 1.2, -2.6, 2.6, z + 3.5, z + 3.75, BLACK)
    p.box(mx - 0.15, mx + 0.15, -2.4, 2.4, z + 4.5, z + 4.65, DARK)
    radome(p, mx + 1.6, 1.2, z + 0.4, 0.5)
    light(p, mx, 0, z + 6.1, WHITE)
    p.box(-45.0, -42.0, -1.4, 1.4, D + 5 * H, D + 5 * H + 4.5, WHITE, top=BLACK)
    # Arrière : garde-corps, bittes, pavillon.
    for side in (-1, 1):
        rail_path(p, h.edge(0.0, 0.03, side, out=-0.2, n=3), 1.1, WHITE, step=1.8)
        bollard(p, -L / 2 + 3.0, side * 6.0, D, r=0.28, h=0.6)
    fs = h.x_at(0.0, D) + 0.8
    p.strut((fs, 0, D), (fs, 0, D + 4.2), 0.06, WHITE)
    return p


BUILDERS = (
    ("ferry", make_ferry),
    ("navire", make_ship),
    ("porte_conteneurs", make_container_ship),
    ("voilier", make_sailboat),
    ("voilier_voiles", make_sailboat_sailing),
    ("vedette", make_motorboat),
)


def export(obj, path):
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=True, export_yup=True,
        export_normals=True, export_vertex_color="ACTIVE", export_materials="NONE", export_texcoords=False,
    )


def preview():
    """Blender ouvert : planche des cinq bateaux, matériau couleur de sommet,
    envers éliminé comme dans le jeu."""
    old = bpy.data.collections.get("Bateaux")
    if old:
        for o in list(old.objects):
            bpy.data.objects.remove(o)
        bpy.data.collections.remove(old)
    coll = bpy.data.collections.new("Bateaux")
    bpy.context.scene.collection.children.link(coll)
    mat = bpy.data.materials.get("bateaux_vc") or bpy.data.materials.new("bateaux_vc")
    mat.use_nodes = True
    mat.use_backface_culling = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    attr = next((n for n in nt.nodes if n.type == "VERTEX_COLOR"), None) or nt.nodes.new("ShaderNodeVertexColor")
    attr.layer_name = "Col"
    nt.links.new(attr.outputs[0], bsdf.inputs["Base Color"])
    bsdf.inputs["Roughness"].default_value = 0.5
    y = 0.0
    for name, builder in BUILDERS:
        obj = builder().to_object(name)
        bpy.context.scene.collection.objects.unlink(obj)
        coll.objects.link(obj)
        obj.data.materials.append(mat)
        obj.location.y = y + obj.dimensions.y / 2
        y += obj.dimensions.y + 8
        tris = sum(len(f.vertices) - 2 for f in obj.data.polygons)
        print("objet", name, tris, "triangles")


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    os.makedirs(OUT_DIR, exist_ok=True)
    for name, builder in BUILDERS:
        obj = builder().to_object(name)
        export(obj, os.path.join(OUT_DIR, f"{name}.glb"))
        tris = sum(len(f.vertices) - 2 for f in obj.data.polygons)
        print("objet", name, tris, "triangles")


if bpy.app.background:
    main()
else:
    preview()
