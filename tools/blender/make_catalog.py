"""Catalogue de bâtiments de CityMayor (Blender, sans interface).

    blender -b --factory-startup --python tools/blender/make_catalog.py -- crates/render/assets/buildings
    (ajouter `--apercu dossier` pour rendre des planches de contrôle)

Produit `catalogue.glb` : un maillage par bâtiment et par niveau de détail.
Formes originales ; l'organisation en familles × largeur de parcelle × niveau
suit l'étude `docs/CS2_BATIMENTS.md`.

Nom d'un maillage : `famille.style.cases.niveaux.sol` (+ `.loin`)
  cases    largeur de parcelle, en cases de 8 m (1 à 4)
  niveaux  richesses admises, parmi 0, 1, 2 (ex. `12`)
  sol      couche de sol de la parcelle : l(pelouse) p(avé) b(éton) a(sphalte) g(ravier)

Repère : X à droite de la parcelle, Y vers la rue (0 = bord du trottoir, le
bâtiment est en Y négatif), Z vers le haut (0 = plancher). Les motifs viennent
du tableau de textures urbaines (`make_buildings.py`) : UV en répétitions,
couleur = teinte, alpha = couche / 64 (`urban::LAYER_ENCODING`).
Déterministe.
"""

import json
import math
import os
import random
import sys
import zlib

import bpy
from mathutils import Vector

HERE = os.path.dirname(os.path.abspath(__file__))
ARGS = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT_DIR = os.path.abspath(ARGS[0] if ARGS else "buildings")
PREVIEW = os.path.abspath(ARGS[ARGS.index("--apercu") + 1]) if "--apercu" in ARGS else None
PROPS = json.load(open(os.path.join(HERE, "sources", "buildings", "props.json")))
CELL = 8.0
ENCODING = 64.0

# Couches (même ordre que `urban::Layer`) et tailles (m).
BRICK_W, BRICK, PLASTER_W, PLASTER, SIDING_W, SIDING, APART, SHOP, OFFICE, INDUS = range(10)
TILES, SLATE, TIN, FLAT, ASPHALT, PAINT, PAVING, CONCRETE, LAWN, DOOR, GRAVEL = range(10, 21)
BEACON, LAMP, VILLA, PREFAB, MODERN = 24, 26, 27, 28, 29
LBRICK, LOFT, TIMBER, ASHLAR, CURTAIN, FINS, CGRID, HOTEL, MSHOP, WSHOP = range(32, 42)
DOCK, SANDWICH, WORKS, SIGNS, SOLAR, ZINC, SHINGLE, CEDAR, STONE, SERVICE = range(42, 52)
SIZE = {i: (6.0, 6.0) for i in (0, 1, 2, 3, 4, 5, 6, 8, 18, 20, 27, 28, 29, *range(32, 40), 44)}
SIZE[51] = (4.0, 4.0)
SIZE.update({7: (6, 4.5), 9: (8, 8), 10: (4, 4), 11: (4, 4), 12: (4, 4), 13: (8, 8), 14: (8, 8), 15: (2, 2), 16: (4, 4),
             17: (4, 4), 19: (1.6, 2.8), 24: (2, 1), 26: (1, 1), 40: (6, 4.5), 41: (6, 4.5), 42: (8, 8), 43: (4, 4), 45: (4, 4),
             46: (2, 3.2), 47: (4, 4), 48: (4, 4), 49: (4, 4), 50: (4, 4)})
# Pas des travées (m) : un mur en montre toujours un nombre entier.
BAY = {i: 3.0 for i in (0, 2, 4, 6, 27, 28, 32, 33, 34, 35, 39, 44)}
BAY.update({29: 6.0, 8: 1.5, 36: 1.5, 37: 0.75, 38: 1.5, 7: 6.0, 40: 6.0, 41: 6.0, 42: 4.0, 9: 8.0})

W = (1.0, 1.0, 1.0)
STEEL, DARK, BLACK = (0.55, 0.57, 0.6), (0.2, 0.21, 0.23), (0.07, 0.07, 0.08)
CREAM, RED, GREEN, BLUE = (0.92, 0.87, 0.76), (0.6, 0.12, 0.1), (0.16, 0.34, 0.22), (0.14, 0.25, 0.42)
WOODC, YELLOW, TERRA = (0.5, 0.33, 0.2), (0.9, 0.68, 0.1), (0.72, 0.36, 0.24)
HEDGE = (0.42, 0.58, 0.34)
AWNINGS = [RED, GREEN, BLUE, (0.75, 0.6, 0.3), (0.35, 0.16, 0.3), (0.2, 0.22, 0.24)]


# Relief par couche : genre, teinte, matière.
RELIEF = {
    BRICK_W: ("bandeau", (0.9, 0.87, 0.8), CONCRETE), LBRICK: ("bandeau", (0.95, 0.91, 0.82), CONCRETE),
    PLASTER_W: ("bandeau", (0.96, 0.95, 0.92), PLASTER), ASHLAR: ("bandeau", (0.95, 0.89, 0.76), PLASTER),
    VILLA: ("bandeau", (0.94, 0.92, 0.88), PLASTER), HOTEL: ("bandeau", (0.95, 0.92, 0.86), PLASTER),
    TIMBER: ("dalle", (0.32, 0.22, 0.15), CEDAR), LOFT: ("pilastres", (0.82, 0.74, 0.7), BRICK),
    SIDING_W: ("bandeau", (0.95, 0.95, 0.94), PAINT), PREFAB: ("dalle", (0.82, 0.82, 0.8), CONCRETE),
    APART: ("dalle", (0.84, 0.83, 0.8), CONCRETE), MODERN: ("dalle", (0.95, 0.95, 0.94), PLASTER),
    OFFICE: ("soleil", (0.75, 0.77, 0.79), PAINT), CURTAIN: ("meneaux", (0.5, 0.53, 0.56), PAINT),
    FINS: ("lames", (0.92, 0.93, 0.94), PAINT), CGRID: ("trame", (0.86, 0.84, 0.8), CONCRETE),
    WORKS: ("pilastres", (0.85, 0.76, 0.72), BRICK), INDUS: ("poteaux", (0.55, 0.58, 0.62), PAINT),
    SANDWICH: ("poteaux", (0.62, 0.65, 0.68), PAINT),
}
# Fenêtres creusées (de près) : ouvertures peintes dans un motif de 6 m de
# texture, (u0, u1, z0, z1) en mètres depuis le début du motif et le plancher
# de l'étage ; mêmes mesures que `massing::openings` côté jeu. Les tableaux
# prennent la matière du mur plein associé.
OPENINGS = {
    BRICK_W: [(0.89, 2.15, 0.9, 2.34), (3.89, 5.15, 0.9, 2.34)],
    PLASTER_W: [(0.88, 2.1, 0.92, 2.34), (3.88, 5.1, 0.92, 2.34)],
    SIDING_W: [(0.86, 2.09, 0.92, 2.34), (3.86, 5.09, 0.92, 2.34)],
    APART: [(0.62, 2.33, 1.19, 2.44), (3.75, 5.3, 0.9, 2.44)],
    VILLA: [(0.98, 2.1, 0.24, 2.47), (3.98, 5.1, 0.24, 2.47)],
    PREFAB: [(0.88, 2.1, 1.05, 2.21), (3.88, 5.1, 1.05, 2.21)],
    LBRICK: [(0.9, 2.0, 0.79, 2.49), (3.9, 5.0, 0.79, 2.49)],
    LOFT: [(0.38, 2.55, 0.59, 2.62), (3.38, 5.55, 0.59, 2.62)],
    TIMBER: [(0.98, 1.99, 0.98, 2.36), (3.98, 4.99, 0.98, 2.36)],
    ASHLAR: [(0.88, 2.1, 0.26, 2.51), (3.88, 5.1, 0.26, 2.51)],
    HOTEL: [(0.62, 2.31, 0.56, 2.4), (3.62, 5.31, 0.56, 2.4)],
    MODERN: [(0.3, 3.25, 1.07, 2.67), (4.35, 4.95, 0.58, 2.67)],
}
REVEAL_LAYER = {BRICK_W: BRICK, PLASTER_W: PLASTER, SIDING_W: SIDING, APART: PLASTER, VILLA: PLASTER, PREFAB: CONCRETE,
                LBRICK: PLASTER, LOFT: BRICK, TIMBER: PLASTER, ASHLAR: STONE, HOTEL: PLASTER, MODERN: CEDAR}
REVEAL_M = 0.2
# Creusement : sommets ajoutés au plus par modèle, et plafond du modèle de
# près. Une première passe à plat donne le poids de chaque modèle
# (`DEEP_BUDGET` vide : rien n'est creusé) ; la seconde creuse dans ce qui
# reste, la rue d'abord (les autres murs n'en prennent que 40 %).
DEEP_EXTRA, NEAR_MAX = 1_400, 4_900
DEEP_BUDGET = {}
GLASS = [W, (0.74, 0.88, 0.82), (0.92, 0.8, 0.66), (0.66, 0.72, 0.78), (0.8, 0.9, 1.0)]


class Model:
    """Faces texturées ; `far` : True (deux niveaux), False (de près
    seulement) ou "only" (niveau lointain seulement)."""

    def __init__(self, name):
        self.name = name
        self.trees = []   # (x, y)
        self.faces = []   # (points, uvs, couche, teinte, lointain)
        self.rng = random.Random(zlib.crc32(name.encode()))
        self.glass = random.Random(zlib.crc32(name.encode()) ^ 0x61A5).choice(GLASS)
        self.deep_used = 0

    def face(self, pts, uvs, layer, tint, out, far=True, normals=None):
        pts = [Vector(p) for p in pts]
        n = Vector((0, 0, 0))
        for i in range(1, len(pts) - 1):
            n += (pts[i] - pts[0]).cross(pts[i + 1] - pts[0])
        if n.length < 1e-6:
            return
        if n.dot(Vector(out)) < 0:
            pts, uvs = pts[::-1], uvs[::-1]
            n, normals = -n, normals[::-1] if normals else None
        n.normalize()
        self.faces.append((pts, uvs, layer, tint, far, normals or [n] * len(pts)))

    def wall(self, a, b, z0, z1, layer, tint=W, base=None, out=None, far=True, snap=True, round_at=None):
        """Mur de `a` à `b` (plan XY), vu de l'extérieur ; `out` : côté dehors
        (par défaut à droite du sens a → b)."""
        base = z0 if base is None else base
        if layer in (CURTAIN, FINS) and tint == W:
            tint = self.glass
        um, vm = SIZE[layer]
        d = Vector((b[0] - a[0], b[1] - a[1]))
        length = d.length
        if length < 1e-3 or z1 - z0 < 1e-3:
            return
        o = Vector(out) if out else Vector((d.y, -d.x))
        bay = BAY.get(layer)
        # u croît vers la droite de l'observateur (= sens de z × normale).
        right = Vector((-o.y, o.x))
        if right.dot(d) < 0:
            a, b = b, a
        if bay and snap:
            u0, u1 = 0.0, max(1, round(length / bay)) * bay / um
        else:
            u0, u1 = 0.0, length / um
        v = lambda z: (z - base) / vm
        if far is True and snap and bay and not round_at and layer in OPENINGS and self.deep(a, b, z0, z1, base, layer, tint, o, u1 * um):
            # Au loin, le mur plat ; de près, le mur percé (déjà posé).
            far = "only"
        self.face([(a[0], a[1], z0), (b[0], b[1], z0), (b[0], b[1], z1), (a[0], a[1], z1)],
                  [(u0, v(z0)), (u1, v(z0)), (u1, v(z1)), (u0, v(z1))], layer, tint, (o.x, o.y, 0), far,
                  [Vector((q[0] - round_at[0], q[1] - round_at[1], 0)).normalized() for q in (a, b, b, a)] if round_at else None)
        if far is True and snap and layer in RELIEF and z1 - z0 > 2.5:
            self.relief(a, b, z0, z1, base, layer, tint, Vector((o.x, o.y)).normalized())

    def deep(self, a, b, z0, z1, base, layer, tint, o, total):
        """Mur percé de près : le mur s'arrête au bord des ouvertures peintes,
        la vitre recule de `REVEAL_M`, tableaux dans la matière du mur plein.
        `a` est à gauche de l'observateur ; `total` : largeur en mètres de
        texture. Faux si aucune ouverture entière ne tombe sur le mur."""
        um, vm = SIZE[layer]
        a, b = Vector(a), Vector(b)
        length = (b - a).length
        scale = total / length
        cut = []
        for storey in range(math.floor((z0 - base) / 3.0 + 1e-3), math.ceil((z1 - base) / 3.0 - 1e-3)):
            zz = base + 3.0 * storey
            start = 0.0
            while start < total - 0.01:
                for h in OPENINGS[layer]:
                    w0, w1, h0, h1 = start + h[0], start + h[1], zz + h[2], zz + h[3]
                    if w1 <= total + 0.01 and h0 >= z0 - 0.01 and h1 <= z1 + 0.01:
                        cut.append((w0, w1, h0, h1))
                start += 6.0
        if not cut:
            return False
        o = Vector((o[0], o[1])).normalized()
        # Coût : une vitre et quatre tableaux par ouverture, plus le mur découpé.
        cost = 28 * len(cut) + 16
        budget = DEEP_BUDGET.get(self.name, 0) * (1.0 if o.y > 0.7 else 0.4)
        if self.deep_used + cost > budget:
            return False
        self.deep_used += cost
        point = lambda w, inset=0.0: a + (b - a) * (w / scale / length) - o * inset
        uv = lambda w, z: (w / um, (z - base) / vm)
        out = (o.x, o.y, 0)

        def quad(w0, w1, h0, h1, inset=0.0):
            p, q = point(w0, inset), point(w1, inset)
            self.face([(p.x, p.y, h0), (q.x, q.y, h0), (q.x, q.y, h1), (p.x, p.y, h1)], [uv(w0, h0), uv(w1, h0), uv(w1, h1), uv(w0, h1)], layer, tint, out, False)

        zs = sorted({z0, z1, *[c[2] for c in cut], *[c[3] for c in cut]})
        for h0, h1 in zip(zs, zs[1:]):
            if h1 - h0 < 0.005:
                continue
            mid = (h0 + h1) / 2
            spans = sorted((c[0], c[1]) for c in cut if c[2] < mid < c[3])
            w = 0.0
            for s0, s1 in spans + [(total, total)]:
                if s0 > w + 0.005:
                    quad(w, s0, h0, h1)
                w = max(w, s1)
        lay = REVEAL_LAYER[layer]
        rm, rv = SIZE[lay]
        along = (b - a).normalized()
        shade = tuple(c * 0.8 for c in tint)
        for w0, w1, h0, h1 in cut:
            quad(w0, w1, h0, h1, REVEAL_M)
            p, q, pi, qi = point(w0), point(w1), point(w0, REVEAL_M), point(w1, REVEAL_M)
            side = [(0, h0 / rv), (REVEAL_M / rm, h0 / rv), (REVEAL_M / rm, h1 / rv), (0, h1 / rv)]
            self.face([(p.x, p.y, h0), (pi.x, pi.y, h0), (pi.x, pi.y, h1), (p.x, p.y, h1)], side, lay, tint, (along.x, along.y, 0), False)
            self.face([(q.x, q.y, h0), (qi.x, qi.y, h0), (qi.x, qi.y, h1), (q.x, q.y, h1)], side, lay, tint, (-along.x, -along.y, 0), False)
            span = (q - p).length / rm
            flat = [(0, 0), (span, 0), (span, REVEAL_M / rv), (0, REVEAL_M / rv)]
            self.face([(p.x, p.y, h0), (q.x, q.y, h0), (qi.x, qi.y, h0), (pi.x, pi.y, h0)], flat, lay, tint, (0, 0, 1), False)
            self.face([(p.x, p.y, h1), (q.x, q.y, h1), (qi.x, qi.y, h1), (pi.x, pi.y, h1)], flat, lay, shade, (0, 0, -1), False)
        return True

    # Éléments saillants d'un mur, de près seulement : c'est ce qui accroche
    # la lumière quand on descend dans la rue.
    def relief(self, a, b, z0, z1, base, layer, tint, o):
        a, b = Vector(a), Vector(b)
        length = (b - a).length
        along = (b - a) / length

        def bar(s0, s1, h0, h1, depth, col, lay=CONCRETE, ends=False):
            p, q = a + along * s0, a + along * s1
            r, t = p + o * depth, q + o * depth
            self.wall(r, t, h0, h1, lay, col, out=o, far=False, snap=False)
            if h1 - h0 < 1.2:
                self.poly([(*p, h1), (*q, h1), (*t, h1), (*r, h1)], lay, col, (0, 0, 1), False)
                self.poly([(*p, h0), (*q, h0), (*t, h0), (*r, h0)], lay, col, (0, 0, -1), False)
            if ends:
                self.wall(p, r, h0, h1, lay, col, out=-along, far=False, snap=False)
                self.wall(q, t, h0, h1, lay, col, out=along, far=False, snap=False)

        kind, col, lay = RELIEF[layer]
        n = max(1, round(length / 3.0))
        floors = [base + 3.0 * k for k in range(1, 40) if z0 + 0.5 < base + 3.0 * k < z1 - 0.5]
        if kind == "bandeau":
            for z in floors:
                bar(0, length, z - 0.02, z + 0.2, 0.09, col, lay)
            if length > 3:
                for s0 in (0.0, length - 0.35):
                    bar(s0, s0 + 0.35, z0, z1, 0.07, col, lay, True)
        elif kind == "dalle":
            for z in floors:
                bar(0, length, z - 0.16, z + 0.02, 0.1, col, lay)
        elif kind == "soleil":
            for z in [*floors, z1]:
                bar(0, length, z - 0.1, z, 0.4, col, lay, True)
        elif kind == "meneaux":
            for k in range(n + 1):
                c = min(max(length * k / n, 0.07), length - 0.07)
                bar(c - 0.07, c + 0.07, z0, z1, 0.16, col, lay, True)
            for z in floors[1::2]:
                bar(0, length, z - 0.08, z + 0.08, 0.1, col, lay)
        elif kind == "lames":
            for k in range(n + 1):
                c = min(max(length * k / n, 0.06), length - 0.06)
                bar(c - 0.06, c + 0.06, z0, z1, 0.4, col, lay, True)
        elif kind == "trame":
            for k in range(n + 1):
                c = min(max(length * k / n, 0.2), length - 0.2)
                bar(c - 0.2, c + 0.2, z0, z1, 0.18, col, lay, True)
            for z in floors:
                bar(0, length, z - 0.2, z + 0.2, 0.14, col, lay)
        elif kind == "pilastres":
            for k in range(n + 1):
                c = min(max(length * k / n, 0.28), length - 0.28)
                bar(c - 0.28, c + 0.28, z0, z1, 0.16, col, lay, True)
            bar(0, length, z1 - 0.35, z1, 0.2, col, lay)
        elif kind == "poteaux":
            m = max(1, round(length / (8.0 if layer == INDUS else 4.0)))
            for k in range(m + 1):
                c = min(max(length * k / m, 0.12), length - 0.12)
                bar(c - 0.12, c + 0.12, z0, z1, 0.18, col, lay, True)

    def walls(self, r, z0, z1, front, side=None, back=None, tint=W, stint=None, base=None, far=True):
        """Quatre murs du rectangle r = (x0, x1, y0, y1)."""
        x0, x1, y0, y1 = r
        side = front if side is None else side
        back = side if back is None else back
        stint = tint if stint is None else stint
        self.wall((x0, y1), (x1, y1), z0, z1, front, tint, base, (0, 1), far)
        self.wall((x0, y0), (x1, y0), z0, z1, back, stint, base, (0, -1), far)
        self.wall((x0, y0), (x0, y1), z0, z1, side, stint, base, (-1, 0), far)
        self.wall((x1, y0), (x1, y1), z0, z1, side, stint, base, (1, 0), far)

    def top(self, r, z, layer, tint=W, far=True, up=1):
        x0, x1, y0, y1 = r
        self.poly([(x0, y0, z), (x1, y0, z), (x1, y1, z), (x0, y1, z)], layer, tint, (0, 0, up), far)

    def poly(self, pts, layer, tint, out, far=True, normals=None):
        """Polygone plan quelconque, motif projeté (pente : v suit la ligne de plus grande pente)."""
        um, vm = SIZE[layer]
        pts = [Vector(p) for p in pts]
        n = Vector((0, 0, 0))
        for i in range(1, len(pts) - 1):
            n += (pts[i] - pts[0]).cross(pts[i + 1] - pts[0])
        if n.length < 1e-6:
            return
        n.normalize()
        if n.dot(Vector(out)) < 0:
            n = -n
        if abs(n.z) > 0.999:
            ua, va = Vector((1, 0, 0)), Vector((0, 1, 0))
        else:
            ua = Vector((0, 0, 1)).cross(n).normalized()
            va = n.cross(ua)
        self.face(pts, [(p.dot(ua) / um, p.dot(va) / vm) for p in pts], layer, tint, n, far, normals)

    def box(self, r, z0, z1, layer=PAINT, tint=W, top=None, ttint=None, far=True, bottom=False):
        self.walls(r, z0, z1, layer, tint=tint, far=far)
        self.top(r, z1, layer if top is None else top, tint if ttint is None else ttint, far)
        if bottom:
            self.top(r, z0, layer, tint, far, -1)

    def cyl(self, x, y, r, z0, z1, layer=PAINT, tint=W, n=10, far=True, cone=None, cap=True):
        if far is True and n > 6:
            self.cyl(x, y, r, z0, z1, layer, tint, 5, "only", cone, cap)
            far = False
        ring = [(x + r * math.cos(2 * math.pi * k / n), y + r * math.sin(2 * math.pi * k / n)) for k in range(n)]
        for k in range(n):
            a, b = ring[k], ring[(k + 1) % n]
            self.wall(a, b, z0, z1, layer, tint, out=((a[0] + b[0]) / 2 - x, (a[1] + b[1]) / 2 - y), far=far, snap=False, round_at=(x, y))
            if cone:
                out = ((a[0] + b[0]) / 2 - x, (a[1] + b[1]) / 2 - y, 1)
                up = [Vector(((q[0] - x) * cone / r, (q[1] - y) * cone / r, r)).normalized() for q in (a, b)]
                self.poly([(*a, z1), (*b, z1), (x, y, z1 + cone)], layer, tint, out, far, [*up, (up[0] + up[1]).normalized()])
        if cap and not cone:
            self.poly([(*p, z1) for p in ring], layer, tint, (0, 0, 1), far)

    def hcyl(self, x0, x1, y, z, r, layer=TIN, tint=W, n=10, far=True):
        ring = [(y + r * math.cos(2 * math.pi * k / n), z + r * math.sin(2 * math.pi * k / n)) for k in range(n)]
        for k in range(n):
            a, b = ring[k], ring[(k + 1) % n]
            na, nb = (Vector((0, q[0] - y, q[1] - z)).normalized() for q in (a, b))
            self.poly([(x0, *a), (x1, *a), (x1, *b), (x0, *b)], layer, tint, (0, (a[0] + b[0]) / 2 - y, (a[1] + b[1]) / 2 - z), far, [na, na, nb, nb])
        for x, s in ((x0, -1), (x1, 1)):
            self.poly([(x, *p) for p in ring], layer, tint, (s, 0, 0), far)

    def prop(self, name, x, y, z, s=1.0, rot=0.0):
        c, sn = math.cos(rot), math.sin(rot)
        verts = [(x + s * (a * c - b * sn), y + s * (a * sn + b * c), z + s * h) for a, b, h in PROPS[name]["verts"]]
        for idx, col in PROPS[name]["faces"]:
            # Texturée à l'origine : peinture verte de benne.
            col = (0.12, 0.26, 0.18) if name == "benne" else col
            pts = [Vector(verts[i]) for i in idx]
            n = (pts[1] - pts[0]).cross(pts[2] - pts[0])
            if n.length > 1e-9:
                self.face(pts, [(p.x * 0.5, p.z * 0.5) for p in pts], PAINT, tuple(min(1.0, v * 1.15 + 0.02) for v in col), n, False)

    # ----------------------------------------------------------- toitures

    def gable(self, r, z, rise, layer, tint=W, wall=PLASTER, wtint=W, axis="x", over=0.4, far=True):
        """Toit à deux pans, faîtage parallèle à X (rue) ou à Y (pignon sur rue)."""
        x0, x1, y0, y1 = r
        if axis == "x":
            ym, h = (y0 + y1) / 2, (y1 - y0) / 2
            lo = z - over * rise / h
            for yy, s in ((y1 + over, 1), (y0 - over, -1)):
                self.poly([(x0 - over, yy, lo), (x1 + over, yy, lo), (x1 + over, ym, z + rise), (x0 - over, ym, z + rise)], layer, tint, (0, s * rise, h), far)
                self.eave([(x0 - over, yy, lo), (x1 + over, yy, lo), (x1 + over, ym, z + rise), (x0 - over, ym, z + rise)], (0, s, 0), far)
            for x, s in ((x0, -1), (x1, 1)):
                self.poly([(x, y0, z), (x, y1, z), (x, ym, z + rise)], wall, wtint, (s, 0, 0), far)
        else:
            xm, h = (x0 + x1) / 2, (x1 - x0) / 2
            lo = z - over * rise / h
            for xx, s in ((x1 + over, 1), (x0 - over, -1)):
                self.poly([(xx, y0 - over, lo), (xx, y1 + over, lo), (xm, y1 + over, z + rise), (xm, y0 - over, z + rise)], layer, tint, (s * rise, 0, h), far)
                self.eave([(xx, y0 - over, lo), (xx, y1 + over, lo), (xm, y1 + over, z + rise), (xm, y0 - over, z + rise)], (s, 0, 0), far)
            for y, s in ((y0, -1), (y1, 1)):
                self.poly([(x0, y, z), (x1, y, z), (xm, y, z + rise)], wall, wtint, (0, s, 0), far)

    def eave(self, q, out, far=True):
        """Épaisseur d'un pan de toit (bas a-b, haut c-d) : sous-face, rives,
        planche et gouttière de l'égout."""
        if not far:
            return
        e, col = 0.2, (0.93, 0.93, 0.91)
        low = [(x, y, z - e) for x, y, z in q]
        n = (Vector(q[1]) - Vector(q[0])).cross(Vector(q[2]) - Vector(q[0]))
        down = -n if n.z > 0 else n
        self.poly(low, PAINT, (0.8, 0.8, 0.78), down, False)
        self.poly([q[0], q[1], low[1], low[0]], PAINT, col, out, False)
        along = (Vector(q[1]) - Vector(q[0])).normalized()
        self.poly([q[1], q[2], low[2], low[1]], PAINT, col, along, False)
        self.poly([q[0], q[3], low[3], low[0]], PAINT, col, -along, False)
        o = Vector(out) * 0.12
        g = [Vector(q[0]) + Vector((0, 0, -0.04)), Vector(q[1]) + Vector((0, 0, -0.04))]
        self.poly([g[0] + o, g[1] + o, g[1] + o * 0.6 - Vector((0, 0, 0.13)), g[0] + o * 0.6 - Vector((0, 0, 0.13))], PAINT, (0.45, 0.46, 0.48), out, False)
        self.poly([g[0], g[1], g[1] + o, g[0] + o], PAINT, (0.45, 0.46, 0.48), (0, 0, 1), False)

    def hip(self, r, z, rise, layer, tint=W, over=0.4, far=True):
        x0, x1, y0, y1 = r[0] - over, r[1] + over, r[2] - over, r[3] + over
        h = min(x1 - x0, y1 - y0) / 2
        z -= over * rise / h
        top = z + rise * 1.0
        if x1 - x0 >= y1 - y0:
            a, b = (x0 + h, (y0 + y1) / 2, top), (x1 - h, (y0 + y1) / 2, top)
            q = [[(x0, y1, z), (x1, y1, z), b, a], [(x0, y0, z), (x1, y0, z), b, a], [(x0, y0, z), (x0, y1, z), a], [(x1, y0, z), (x1, y1, z), b]]
        else:
            a, b = ((x0 + x1) / 2, y0 + h, top), ((x0 + x1) / 2, y1 - h, top)
            q = [[(x0, y1, z), (x1, y1, z), b], [(x0, y0, z), (x1, y0, z), a], [(x0, y0, z), (x0, y1, z), b, a], [(x1, y0, z), (x1, y1, z), b, a]]
        for pts, o in zip(q, ((0, rise, h), (0, -rise, h), (-rise, 0, h), (rise, 0, h))):
            self.poly(pts, layer, tint, o, far)
        if over > 0 and far:
            self.top((x0, x1, y0, y1), z - 0.16, PAINT, (0.8, 0.8, 0.78), False, -1)
            self.walls((x0, x1, y0, y1), z - 0.18, z, PAINT, tint=(0.93, 0.93, 0.91), far=False)

    def shed(self, r, z0, z1, layer, tint=W, wall=PLASTER, wtint=W, over=0.35, high="back", far=True):
        """Toit à un pan ; `z0` côté bas, `z1` côté haut (arrière ou avant)."""
        x0, x1, y0, y1 = r
        if high == "back":
            lo, hi = (y1, z0), (y0, z1)
        else:
            lo, hi = (y0, z0), (y1, z1)
        s = 1 if lo[0] > hi[0] else -1
        slope = (z1 - z0) / abs(hi[0] - lo[0])
        self.poly([(x0 - over, lo[0] + s * over, z0 - over * slope), (x1 + over, lo[0] + s * over, z0 - over * slope),
                   (x1 + over, hi[0] - s * over, z1 + over * slope), (x0 - over, hi[0] - s * over, z1 + over * slope)], layer, tint, (0, s * slope, 1), far)
        for x, o in ((x0, -1), (x1, 1)):
            self.poly([(x, lo[0], z0), (x, hi[0], z0), (x, hi[0], z1)], wall, wtint, (o, 0, 0), far)
        self.wall((x0, hi[0]), (x1, hi[0]), z0, z1, wall, wtint, out=(0, -s), far=far, snap=False)

    def flat(self, r, z, parapet=0.6, tint=W, roof=FLAT, cap=CONCRETE, ctint=W, units=True):
        x0, x1, y0, y1 = r
        t = 0.25
        self.top((x0, x1, y0, y1), z + (0.02 if parapet else 0), roof, tint)
        if parapet:
            self.walls(r, z, z + parapet, cap, tint=ctint)
            i = (x0 + t, x1 - t, y0 + t, y1 - t)
            for a, b, o in (((i[0], i[3]), (i[1], i[3]), (0, -1)), ((i[0], i[2]), (i[1], i[2]), (0, 1)), ((i[0], i[2]), (i[0], i[3]), (1, 0)), ((i[1], i[2]), (i[1], i[3]), (-1, 0))):
                self.wall(a, b, z, z + parapet, cap, ctint, out=o, far=False)
            for q in ((x0, x1, i[3], y1), (x0, x1, y0, i[2]), (x0, i[0], i[2], i[3]), (i[1], x1, i[2], i[3])):
                self.top(q, z + parapet, cap, ctint)
            for a, b, o in (((x0, y1), (x1, y1), (0, 1)), ((x0, y0), (x1, y0), (0, -1))):
                y = a[1] + o[1] * 0.16
                self.wall((x0, y), (x1, y), z - 0.12, z + 0.22, cap, ctint, out=o, far=False)
                self.top((x0, x1, min(a[1], y), max(a[1], y)), z + 0.22, cap, ctint, False)
                self.top((x0, x1, min(a[1], y), max(a[1], y)), z - 0.12, cap, ctint, False, -1)
        if units:
            self.roof_units(r, z)

    def roof_units(self, r, z):
        """Édicule, climatisations, antenne : toits plats vus d'avion."""
        x0, x1, y0, y1 = r
        w, d = x1 - x0, y1 - y0
        if w < 3 or d < 4:
            return
        rng = self.rng
        if d > 9 and w > 6.5 and z > 7:
            # Édicule d'escalier : porte, dalle débordante, au fond.
            bx, by = rng.uniform(x0 + 0.8, x1 - 3.6), y0 + rng.uniform(0.7, 1.6)
            q = (bx, bx + 2.6, by, by + 3.0)
            self.box(q, z, z + 2.3, PLASTER, (0.86, 0.85, 0.82), FLAT)
            self.box((q[0] - 0.2, q[1] + 0.2, q[2] - 0.2, q[3] + 0.35), z + 2.3, z + 2.45, CONCRETE, (0.8, 0.8, 0.78), far=False, bottom=True)
            self.face([(bx + 1.8, q[3] + 0.03, z), (bx + 0.8, q[3] + 0.03, z), (bx + 0.8, q[3] + 0.03, z + 2.0), (bx + 1.8, q[3] + 0.03, z + 2.0)],
                      [(0.1, 0), (0.9, 0), (0.9, 0.8), (0.1, 0.8)], DOOR, (0.6, 0.62, 0.64), (0, 1, 0), False)
        for _ in range(min(6, int(w * d / 45))):
            # Ventilations et lanterneaux.
            px, py = rng.uniform(x0 + 0.8, x1 - 0.8), rng.uniform(y0 + 5.0, y1 - 0.8) if d > 7 else rng.uniform(y0 + 0.8, y1 - 0.8)
            if rng.random() < 0.6:
                self.cyl(px, py, 0.16, z, z + 0.7, PAINT, STEEL, 6, far=False, cone=0.15)
            else:
                self.box((px - 0.55, px + 0.55, py - 0.55, py + 0.55), z, z + 0.3, PAINT, (0.62, 0.72, 0.78), far=False)
        for _ in range(1 + int(w * d / 90)):
            kind = rng.choice(["clim", "clim", "clim", "caisson", "antenne"])
            px, py = rng.uniform(x0 + 1.1, x1 - 1.1), rng.uniform((y0 + y1) / 2 + 0.6, y1 - 1.0)
            if kind == "clim":
                self.box((px - 0.6, px + 0.6, py - 0.45, py + 0.45), z, z + 0.8, PAINT, (0.78, 0.79, 0.8), far=False)
                self.cyl(px, py, 0.34, z + 0.8, z + 0.86, PAINT, DARK, 6, far=False)
            elif kind == "caisson":
                self.box((px - 0.8, px + 0.8, py - 0.5, py + 0.5), z, z + 0.9, PAINT, (0.7, 0.71, 0.72), far=False)
            else:
                self.prop(kind, px, py, z, 1.2, rng.choice([0, math.pi / 2]))

    def mansard(self, r, z, h, layer=SLATE, tint=W, inset=0.9, dormers=0):
        x0, x1, y0, y1 = r
        i = (x0 + inset * 0.3, x1 - inset * 0.3, y0 + inset, y1 - inset)
        c0 = [(x0, y0, z), (x1, y0, z), (x1, y1, z), (x0, y1, z)]
        c1 = [(i[0], i[2], z + h), (i[1], i[2], z + h), (i[1], i[3], z + h), (i[0], i[3], z + h)]
        for k, o in enumerate(((0, -1, 0.3), (1, 0, 0.3), (0, 1, 0.3), (-1, 0, 0.3))):
            j = (k + 1) % 4
            self.poly([c0[k], c0[j], c1[j], c1[k]], layer, tint, o)
        self.top(i, z + h, ZINC)
        self.box((x0 - 0.15, x1 + 0.15, y1 - 0.05, y1 + 0.25), z - 0.2, z + 0.05, CONCRETE, CREAM, far=False)
        for k in range(dormers):
            cx = x0 + (x1 - x0) * (k + 0.5) / dormers
            self.dormer(cx, y1 - 0.15, z + 0.35, 1.2, 1.6, 1.3)

    def dormer(self, cx, y, z, w, h, depth, layer=ZINC):
        self.window(cx, y + 0.01, z + 0.1, w * 0.75, h - 0.3)
        self.wall((cx - w / 2, y), (cx + w / 2, y), z, z + h, PLASTER, CREAM, out=(0, 1), far=False)
        for x, s in ((cx - w / 2, -1), (cx + w / 2, 1)):
            self.wall((x, y - depth), (x, y), z, z + h, PLASTER, CREAM, out=(s, 0), far=False)
        for s in (-1, 1):
            self.poly([(cx + s * (w / 2 + 0.12), y + 0.15, z + h - 0.05), (cx + s * (w / 2 + 0.12), y - depth - 0.4, z + h - 0.05), (cx, y - depth - 0.4, z + h + 0.45), (cx, y + 0.15, z + h + 0.45)], layer, W, (s, 0, 1.5), False)
        self.poly([(cx - w / 2, y, z + h), (cx + w / 2, y, z + h), (cx, y, z + h + 0.4)], PLASTER, CREAM, (0, 1, 0), False)

    # ------------------------------------------------------------- détails

    def window(self, cx, y, z, w, h, layer=PLASTER_W):
        """Une fenêtre découpée dans la façade d'enduit, plaquée face à la rue."""
        u0, u1, v0, v1 = 0.88 / 6, 2.12 / 6, 0.9 / 6, 2.35 / 6
        # vue de la rue : la droite de l'image est vers −X
        self.face([(cx + w / 2, y, z), (cx - w / 2, y, z), (cx - w / 2, y, z + h), (cx + w / 2, y, z + h)],
                  [(u0, v0), (u1, v0), (u1, v1), (u0, v1)], layer, W, (0, 1, 0), False)

    def door(self, cx, y, z=0.0, tint=W):
        w, h = 1.5, 2.6
        self.face([(cx + w / 2, y + 0.03, z), (cx - w / 2, y + 0.03, z), (cx - w / 2, y + 0.03, z + h), (cx + w / 2, y + 0.03, z + h)],
                  [(0, 0), (1, 0), (1, 1), (0, 1)], DOOR, tint, (0, 1, 0), False)
        self.box((cx - 0.9, cx + 0.9, y, y + 0.7), -1.0, -0.12, CONCRETE, far=False)

    def garage(self, cx, y, w=2.6, tint=(0.88, 0.88, 0.86)):
        """Porte de garage : une porte sectionnelle de la couche « quai »."""
        self.face([(cx + w / 2, y + 0.03, 0), (cx - w / 2, y + 0.03, 0), (cx - w / 2, y + 0.03, 2.3), (cx + w / 2, y + 0.03, 2.3)],
                  [(0.6 / 8, 0.35 / 8), (3.4 / 8, 0.35 / 8), (3.4 / 8, 3.9 / 8), (0.6 / 8, 3.9 / 8)], DOCK, tint, (0, 1, 0), False)

    def sign(self, cx, y, z, size, index, layer=SIGNS):
        u, v = (index % 4) / 4, (index // 4) / 4
        e = 0.004
        self.face([(cx + size / 2, y, z), (cx - size / 2, y, z), (cx - size / 2, y, z + size), (cx + size / 2, y, z + size)],
                  [(u + e, v + e), (u + 0.25 - e, v + e), (u + 0.25 - e, v + 0.25 - e), (u + e, v + 0.25 - e)], layer, W, (0, 1, 0), False)

    def blade_sign(self, x, y, z, size, index):
        """Enseigne en drapeau, perpendiculaire à la façade (deux faces)."""
        u, v = (index % 4) / 4, (index // 4) / 4
        for s in (-1, 1):
            a, b = (y + 0.1 + size, y + 0.1) if s < 0 else (y + 0.1, y + 0.1 + size)
            self.face([(x + s * 0.05, b if s > 0 else a, z), (x + s * 0.05, a if s > 0 else b, z), (x + s * 0.05, a if s > 0 else b, z + size), (x + s * 0.05, b if s > 0 else a, z + size)][::1],
                      [(u + 0.25, v), (u, v), (u, v + 0.25), (u + 0.25, v + 0.25)], SIGNS, W, (s, 0, 0), False)
        self.box((x - 0.05, x + 0.05, y, y + 0.1 + size), z + size, z + size + 0.06, PAINT, DARK, far=False)

    def awning(self, x0, x1, y, z, tint, depth=1.1):
        # Dessous compris : l'auvent se voit depuis la rue.
        pts = [(x0, y, z), (x1, y, z), (x1, y + depth, z - 0.5), (x0, y + depth, z - 0.5)]
        self.poly(pts, PAINT, tint, (0, 0.4, 1), False)
        self.poly([(a, b, c - 0.02) for a, b, c in pts], PAINT, tuple(t * 0.7 for t in tint), (0, -0.4, -1), False)
        self.wall((x0, y + depth), (x1, y + depth), z - 0.75, z - 0.5, PAINT, tint, out=(0, 1), far=False)

    def balcony(self, x0, x1, y, z, depth=1.2, rail="glass", tint=W):
        self.box((x0, x1, y, y + depth), z - 0.16, z, CONCRETE, (0.88, 0.87, 0.84), far=False, bottom=True)
        edges = (((x0, y + depth), (x1, y + depth), (0, 1)), ((x0, y), (x0, y + depth), (-1, 0)), ((x1, y), (x1, y + depth), (1, 0)))
        for k, (a, b, o) in enumerate(edges):
            if rail == "iron":
                # Garde-corps ajouré : main courante, lisse et montants.
                self.wall(a, b, z + 0.86, z + 0.95, PAINT, DARK, out=o, far=False)
                self.wall(a, b, z + 0.1, z + 0.16, PAINT, DARK, out=o, far=False)
                for j in range(max(3, round((x1 - x0) / 0.5)) if k == 0 else 0):
                    n = max(3, round((x1 - x0) / 0.5)) - 1
                    c = x0 + (x1 - x0) * j / n
                    c = min(max(c, x0 + 0.03), x1 - 0.03)
                    self.wall((c - 0.03, a[1]), (c + 0.03, a[1]), z, z + 0.9, PAINT, DARK, out=o, far=False)
            elif rail == "glass":
                self.wall(a, b, z, z + 0.88, PAINT, (0.26, 0.35, 0.38), out=o, far=False)
                self.wall(a, b, z + 0.88, z + 0.95, PAINT, STEEL, out=o, far=False)
                self.wall(a, b, z, z + 0.95, PAINT, (0.24, 0.31, 0.34), out=(-o[0], -o[1]), far=False)
            else:
                lay = CONCRETE if rail == "beton" else PLASTER
                self.wall(a, b, z, z + 0.95, lay, tint, out=o, far=False)
                self.wall(a, b, z, z + 0.95, lay, tint, out=(-o[0], -o[1]), far=False)

    def balconies(self, r, z0, floors, layer, count, rail, tint=W, depth=1.15):
        """Balcons posés sur les baies de la façade ; sur les couches qui ont
        un balcon peint, exactement devant lui."""
        x0, x1, _, y = r
        w = x1 - x0
        if layer == MODERN:
            n = max(1, round(w / 6.0))
            p = w / n
            spots = [(x1 - p * (k + 0.33), p * 0.29) for k in range(n)]
            rail = "glass"
        else:
            n = max(1, round(w / 3.0))
            p = w / n
            pick = range(0, n, 2) if layer == APART else sorted({int((k + 0.5) * n / count) for k in range(count)})
            spots = [(x1 - p * (k + 0.5), p * 0.45) for k in pick]
        for c, hw in spots:
            for f in floors:
                self.balcony(c - hw, c + hw, y, z0 + 3.0 * f + 0.02, depth, rail, tint)

    def side_windows(self, r, z0, z1, sides=(-1, 1)):
        """Pignons : une ou deux colonnes de petites fenêtres."""
        x0, x1, y0, y1 = r
        u0, u1, v0, v1 = 0.88 / 6, 2.12 / 6, 0.9 / 6, 2.35 / 6
        cols = [0.5] if y1 - y0 < 9 else [0.28, 0.7]
        for s in sides:
            x = x1 + 0.03 if s > 0 else x0 - 0.03
            for c in cols:
                yc = y0 + (y1 - y0) * c
                z = z0 + 0.9
                while z + 1.4 < z1:
                    a, b = (yc + 0.5, yc - 0.5) if s < 0 else (yc - 0.5, yc + 0.5)
                    self.face([(x, a, z), (x, b, z), (x, b, z + 1.3), (x, a, z + 1.3)], [(u1, v0), (u0, v0), (u0, v1), (u1, v1)][::1], PLASTER_W, W, (s, 0, 0), False)
                    z += 3.0

    def chimney(self, x, y, z0, z1, layer=BRICK, tint=(0.9, 0.82, 0.78)):
        self.box((x - 0.35, x + 0.35, y - 0.3, y + 0.3), z0, z1, layer, tint, CONCRETE, far=False)
        self.cyl(x, y, 0.13, z1, z1 + 0.35, PAINT, TERRA, 6, far=False)

    def porch(self, x0, x1, y, depth, z=2.7, tint=W, roof=SHINGLE):
        self.box((x0, x1, y, y + depth), -1.0, 0.0, CONCRETE, (0.8, 0.8, 0.78), far=False)
        for x in (x0 + 0.12, x1 - 0.12):
            self.box((x - 0.1, x + 0.1, y + depth - 0.25, y + depth - 0.05), 0, z, PAINT, tint, far=False)
        self.poly([(x0 - 0.2, y, z + 0.7), (x1 + 0.2, y, z + 0.7), (x1 + 0.2, y + depth + 0.2, z), (x0 - 0.2, y + depth + 0.2, z)], roof, W, (0, 0.5, 1))
        for x, s in ((x0, -1), (x1, 1)):
            self.poly([(x, y, z), (x, y + depth, z), (x, y, z + 0.6)], SIDING, tint, (s, 0, 0), False)

    def path(self, x0, x1, y0, y1=0.0, layer=PAVING, tint=W):
        """Allée : dalle affleurant la parcelle (le terrain est ~0,3 m sous le plancher)."""
        self.top((x0, x1, y0, y1), -0.14, layer, tint)
        self.walls((x0, x1, y0, y1), -1.0, -0.14, CONCRETE, far=False)

    def hedge(self, x0, x1, y0, y1, h=0.9):
        self.box((x0, x1, y0, y1), -1.2, h - 0.3, LAWN, HEDGE, far=False)

    def fence(self, x0, x1, y0, y1, h=0.8, tint=W, layer=SIDING):
        """Clôture mince entre deux points (le long de X ou de Y)."""
        if x0 == x1:
            x0, x1 = x0 - 0.05, x1 + 0.05
        if y0 == y1:
            y0, y1 = y0 - 0.05, y1 + 0.05
        self.box((x0, x1, y0, y1), -1.2, h - 0.3, layer, tint, far=False)

    def pool(self, x0, x1, y0, y1):
        self.path(x0 - 0.8, x1 + 0.8, y0 - 0.8, y1 + 0.8)
        self.top((x0, x1, y0, y1), -0.1, PAINT, (0.16, 0.55, 0.66), far=False)

    def solar(self, x0, x1, y0, y1, z0, z1):
        """Panneaux inclinés vers la rue (posés sur toit plat)."""
        self.poly([(x0, y0, z1), (x1, y0, z1), (x1, y1, z0), (x0, y1, z0)], SOLAR, W, (0, 0.4, 1), False)

    def parking(self, x0, x1, y, depth=5.0, n=None):
        n = n or max(2, int((x1 - x0) / 2.6))
        for k in range(n + 1):
            x = x0 + (x1 - x0) * k / n
            self.top((x - 0.06, x + 0.06, y - depth, y), -0.09, PAINT, W, far=False)
            self.walls((x - 0.06, x + 0.06, y - depth, y), -0.5, -0.09, PAINT, far=False)

    def terrace(self, x0, x1, y, n, tint):
        """Tables et parasols."""
        for k in range(n):
            x = x0 + (x1 - x0) * (k + 0.5) / n
            self.prop("table", x, y, -0.15, 1.0)
            self.cyl(x, y, 0.04, -0.15, 2.1, PAINT, STEEL, 4, far=False, cap=False)
            self.cyl(x, y, 1.1, 2.05, 2.06, PAINT, tint, 8, far=False, cone=0.45)

    def plinth(self, r, tint=(0.85, 0.84, 0.82)):
        self.walls(r, -1.4, 0.0, CONCRETE, tint=tint, base=0.0)


# ------------------------------------------------------------- styles

# nom : façade à fenêtres, mur nu, teinte, toiture
STYLES = {
    "brique": (BRICK_W, BRICK, W, TILES), "enduit": (PLASTER_W, PLASTER, (1, 0.97, 0.9), TILES),
    "bardage": (SIDING_W, SIDING, W, SHINGLE), "brique_claire": (LBRICK, PLASTER, (0.9, 0.82, 0.74), SLATE),
    "colombage": (TIMBER, PLASTER, (1, 0.97, 0.9), TILES), "pierre_taille": (ASHLAR, PLASTER, (0.98, 0.92, 0.8), SLATE),
    "villa": (VILLA, PLASTER, (1, 0.97, 0.9), SLATE), "loft": (LOFT, BRICK, (0.9, 0.82, 0.8), FLAT),
    "prefab": (PREFAB, CONCRETE, (0.97, 0.97, 0.95), FLAT), "moderne": (MODERN, CEDAR, W, ZINC),
    "immeuble": (APART, PLASTER, (0.95, 0.93, 0.9), FLAT), "hotel": (HOTEL, PLASTER, (1, 0.96, 0.9), FLAT),
    "bureaux": (OFFICE, CONCRETE, W, FLAT), "rideau": (CURTAIN, CURTAIN, W, FLAT),
    "lames": (FINS, CONCRETE, W, FLAT), "beton": (CGRID, CONCRETE, W, FLAT),
}
MODELS = []


def model(family, style, cells, levels, ground):
    m = Model(f"{family}.{style}.{cells}.{levels}.{ground}")
    MODELS.append(m)
    return m


def span(cells, margin=0.0):
    return -CELL * cells / 2 + margin, CELL * cells / 2 - margin


# --------------------------------------------------------- résidentiel

def row_house(tag, style, levels, floors, roof="gable", depth=9.0, setback=1.4, bay=False, stoop=False, dormers=0, tint=None):
    """Maison de rang : toute la largeur de la case, mitoyenne."""
    m = model("rang", tag, 1, levels, "l")
    front, plain, t, rl = STYLES[style]
    t = tint or t
    x0, x1 = span(1)
    r = (x0, x1, -setback - depth, -setback)
    top = floors * 3.0
    m.plinth(r)
    m.walls(r, 0, top, front, plain, front, t)
    if plain != PLASTER or levels != "0":
        m.side_windows(r, 0, top)
    dx = m.rng.choice([-1, 1]) * 2.6
    m.door(dx, r[3])
    m.path(dx - 0.7, dx + 0.7, r[3])
    if roof == "gable":
        m.gable(r, top, 2.6, rl, W, plain, t, over=0.25)
        for k in range(dormers):
            m.dormer(x0 + 8 * (k + 0.5) / dormers, r[3] - 1.2, top + 0.4, 1.3, 1.3, 1.8)
        m.chimney(x1 - 0.5, (r[2] + r[3]) / 2, top, top + 3.4)
    elif roof == "mansard":
        m.mansard(r, top, 2.7, dormers=dormers or 2)
        m.chimney(x1 - 0.5, (r[2] + r[3]) / 2, top, top + 4.0)
    else:
        m.flat(r, top, 0.6, units=levels != "0")
        m.box((x0, x1, r[3], r[3] + 0.3), top + 0.1, top + 0.5, CONCRETE, CREAM, far=False)
    if bay:
        b = (-dx * 0.6 - 1.3, -dx * 0.6 + 1.3, r[3], r[3] + 0.9)
        m.plinth(b)
        m.walls(b, 0, min(6.0, top), front, plain, tint=t)
        m.top(b, min(6.0, top), ZINC)
    if stoop:
        for k in range(4):
            m.box((dx - 0.9, dx + 0.9, r[3], r[3] + 1.2 - 0.28 * k), -1.0, -0.25 + 0.07 * k, CONCRETE, (0.8, 0.78, 0.74), far=False)
    m.fence(x0 + 0.1, x0 + 0.1, r[2] - 8, r[2], 1.6, (0.7, 0.6, 0.5))
    m.box((x1 - 2.4, x1 - 0.3, r[2] - 4.6, r[2] - 2.4), -1.0, 1.9, SIDING, (0.6, 0.5, 0.42), SHINGLE, far=False)


def cottage(tag, style, levels, floors, roof="gable", width=6.4, depth=8.0, setback=4.0, porch=False, axis="x", rise=2.6, roof_layer=None, tint=None, garage=False, shed=True):
    """Pavillon d'une case."""
    m = model("maison", tag, 1, levels, "l")
    front, plain, t, rl = STYLES[style]
    t, rl = tint or t, rl if roof_layer is None else roof_layer
    r = (-width / 2, width / 2, -setback - depth, -setback)
    top = floors * 3.0
    m.plinth(r)
    m.walls(r, 0, top, front, tint=t)
    if roof == "gable":
        m.gable(r, top, rise, rl, W, plain, t, axis)
    elif roof == "hip":
        m.hip(r, top, rise, rl)
    elif roof == "shed":
        m.shed(r, top, top + rise, rl, W, plain, t)
    else:
        m.flat(r, top, 0.4, units=False)
    dx = -1.5 if not garage else -1.7
    m.door(dx, r[3])
    m.path(dx - 0.6, dx + 0.6, r[3])
    if garage:
        m.garage(1.5, r[3])
        m.path(0.2, 2.8, r[3], 0, GRAVEL)
    if porch:
        m.porch(-width / 2 + 0.2, width / 2 - 0.2, r[3], 1.9, tint=t)
    if levels != "0" and roof != "flat":
        m.chimney(width / 2 - 1.0, (r[2] + r[3]) / 2 - 0.8, top, top + rise + 0.9, plain if plain != CEDAR else BRICK)
    for s in (-1, 1):
        if levels == "0":
            m.fence(s * 3.85, s * 3.85, r[2] - 6, -0.3, 1.0, (0.75, 0.68, 0.6))
        else:
            m.hedge(s * 3.75 - 0.2, s * 3.75 + 0.2, r[2] - 6, -0.4, 1.0)
    if shed:
        m.box((1.4, 3.4, r[2] - 5.5, r[2] - 3.4), -1.0, 2.0, SIDING, (0.75, 0.62, 0.5), SHINGLE, far=False)


def house(tag, style, levels, floors, cells=2, roof="gable", wing=True, pool=False, garage=True, rise=2.8, roof_layer=None, tint=None, setback=4.5, depth=9.0):
    """Grande maison de deux ou trois cases : corps, aile, garage, piscine."""
    m = model("maison", tag, cells, levels, "l")
    front, plain, t, rl = STYLES[style]
    t, rl = tint or t, rl if roof_layer is None else roof_layer
    x0, x1 = span(cells, 1.2)
    gw = 4.6 if garage else 0.0
    body = (x0, min(x1 - gw, x0 + 11.5), -setback - depth, -setback)
    top = floors * 3.0
    m.plinth(body)
    m.walls(body, 0, top, front, tint=t)

    def roofed(r, z, h, axis="x"):
        if roof == "gable":
            m.gable(r, z, h, rl, W, plain, t, axis)
        elif roof == "hip":
            m.hip(r, z, h, rl)
        else:
            m.flat(r, z, 0.35, units=False)
    roofed(body, top, rise)
    if wing:
        w = (body[0], body[0] + 4.6, body[3], body[3] + 2.2)
        m.plinth(w)
        m.walls(w, 0, top, front, tint=t)
        if roof == "flat":
            m.flat(w, top, 0.35, units=False)
        else:
            # Pignon sur rue qui vient mourir dans le pan avant.
            m.gable((w[0], w[1], w[2] - 3.0, w[3]), top, rise * 0.72, rl, W, plain, t, "y", 0.3)
    dx = (body[0] + 4.6 + body[1]) / 2 if wing else (body[0] + body[1]) / 2
    m.door(dx, body[3])
    m.path(dx - 0.8, dx + 0.8, body[3])
    if garage:
        g = (body[1], body[1] + 4.2, -setback - 7.0, -setback - 0.8)
        m.plinth(g)
        m.walls(g, 0, 2.8, plain, tint=t)
        roofed(g, 2.8, 1.5)
        m.garage((g[0] + g[1]) / 2, g[3], 3.0)
        m.path(g[0] + 0.5, g[1] - 0.5, g[3], 0, PAVING if levels != "0" else GRAVEL)
    if roof != "flat":
        m.chimney(body[1] - 1.6, (body[2] + body[3]) / 2 - 1, top, top + rise + 0.8, plain if plain not in (CEDAR, PLASTER) else BRICK)
    else:
        m.solar(body[0] + 1, body[1] - 1, body[2] + 1.5, body[2] + 4.5, top + 0.2, top + 1.3)
    m.path(body[0] + 1, body[1] - 1, body[2] - 2.6, body[2], CEDAR if roof == "flat" else PAVING)
    if pool:
        m.pool(0.5, x1 - 1.0, body[2] - 8.2, body[2] - 4.4)
    e0, e1 = span(cells, 0.2)
    for x in (e0, e1):
        m.hedge(x - 0.15, x + 0.15, body[2] - 9, -0.4, 1.1)
    m.hedge(e0 + 0.5, dx - 1.0, -0.6, -0.25, 0.8)


def duplex(tag, style, levels, floors, tint=None, roof="gable"):
    m = model("maison", tag, 2, levels, "l")
    front, plain, t, rl = STYLES[style]
    t = tint or t
    r = (-6.6, 6.6, -13.0, -4.0)
    top = floors * 3.0
    m.plinth(r)
    m.walls(r, 0, top, front, tint=t)
    (m.gable(r, top, 2.8, rl, W, plain, t) if roof == "gable" else m.hip(r, top, 2.8, rl))
    for s in (-1, 1):
        m.door(s * 1.5, r[3])
        m.path(s * 1.5 - 0.6, s * 1.5 + 0.6, r[3])
        m.box((s * 6.6 if s > 0 else -7.9, 7.9 if s > 0 else -6.6, -11, -6), -1.0, 2.5, plain, t, TIN, far=True)
        m.garage(s * 7.25, -6.0, 1.2)
        m.chimney(s * 5.4, -8.5, top, top + 3.4)
    m.hedge(-0.15, 0.15, r[2] - 8, r[2], 1.5)


def apartments(tag, style, levels, cells, floors, depth=13.0, roof="flat", balconies=2, rail="glass", tint=None, attic=False, shape="bar", family="immeuble", setback=1.0):
    """Immeuble d'habitation : barre, U sur cour ou plots, balcons en façade."""
    m = model(family, tag, cells, levels, "l")
    front, plain, t, rl = STYLES[style]
    t = tint or t
    x0, x1 = span(cells, 0.15 if cells < 3 else 0.6)
    y1 = -setback
    top = floors * 3.0
    blocks = [(x0, x1, y1 - depth, y1)]
    if shape == "U":
        w = (x1 - x0) * 0.3
        blocks = [(x0, x1, y1 - depth, y1 - depth + 8.0), (x0, x0 + w, y1 - depth + 8.0, y1), (x1 - w, x1, y1 - depth + 8.0, y1)]
    elif shape == "plots":
        mid = (x0 + x1) / 2
        blocks = [(x0, mid - 2.0, y1 - depth, y1), (mid + 2.0, x1, y1 - depth, y1), (mid - 2.0, mid + 2.0, y1 - depth + 3, y1 - 3)]
    for k, r in enumerate(blocks):
        side = plain if (cells < 3 and shape == "bar") else front
        z = top - (3.0 if shape == "plots" and k == 2 else 0)
        m.plinth(r)
        m.walls(r, 0, z, front, side, front, t)
        if roof == "mansard":
            m.mansard(r, z, 2.8, dormers=max(1, round((r[1] - r[0]) / 3)) if k == 0 else 0)
        elif roof == "gable":
            m.gable(r, z, 3.0, rl if rl != FLAT else TILES, W, plain, t)
        else:
            m.flat(r, z, 0.6)
    main = blocks[0]
    if attic and shape == "bar":
        a = (main[0] + 1.6, main[1] - 1.6, main[2] + 1.6, main[3] - 2.2)
        m.walls(a, top, top + 3, MODERN)
        m.flat(a, top + 3, 0.3, units=False)
    fr = blocks if shape == "U" else blocks[:2] if shape == "plots" else [main]
    for r in fr:
        if balconies:
            n = max(1, min(balconies, int((r[1] - r[0]) / 3.5)))
            m.balconies(r, 0, range(1, floors), front, n, rail, t, 1.15 if setback >= 1 else 0.6)
        if front == ASHLAR:
            # Balcons filants du deuxième et du dernier étage.
            for f in (2, floors - 1):
                m.balcony(r[0] + 0.1, r[1] - 0.1, r[3], 3.0 * f, 0.5, "iron")
        if shape == "bar" and cells < 3:
            m.side_windows(r, 0, top)
    ex = (main[0] + main[1]) / 2 if shape != "plots" else (main[0] + main[1]) / 2
    m.door(ex, main[3])
    m.path(ex - 1.0, ex + 1.0, main[3])
    m.box((ex - 1.4, ex + 1.4, main[3], main[3] + min(0.9, setback + 0.2)), 2.8, 3.0, CONCRETE, (0.6, 0.6, 0.6), far=False, bottom=True)
    if levels == "0":
        m.prop("benne", x1 - 1.6, main[2] - 2.0, -0.2)
    if cells > 1:
        m.path(x0 + 1, x1 - 1, main[2] - 6.0, main[2] - 0.8, ASPHALT)
        m.parking(x0 + 1.5, x1 - 1.5, main[2] - 1.0, 4.6)


def tower(tag, style, levels, cells, floors, depth=16.0, crown="flat", podium=1, family="tour", tint=None, balconies=0, setbacks=0, base=None):
    """Tour : socle, fût (avec retraits), couronnement."""
    m = model(family, tag, cells, levels, "p")
    front, plain, t, _ = STYLES[style]
    t = tint or t
    x0, x1 = span(cells, 0.4)
    y1 = -0.6 if podium else -1.4
    pod = (x0, x1, y1 - depth - 2.0, y1)
    pz = 4.5 if podium else 0.0
    base = base if base is not None else (CURTAIN if family != "tour" else CGRID)
    if podium:
        m.plinth(pod)
        m.walls(pod, 0, pz, base, base, plain, W)
        m.flat(pod, pz, 0.5, units=False)
        m.box((-2.0, 2.0, y1, y1 + 0.5), 3.1, 3.35, PAINT, DARK, far=False, bottom=True)
    inset = 1.4 if podium else 0.0
    r = (x0 + inset, x1 - inset, y1 - depth - (2.0 - inset if podium else 0), y1 - inset)
    if not podium:
        m.plinth(r)
    z = pz
    steps = setbacks + 1
    per = floors // steps
    for k in range(steps):
        n = per if k < steps - 1 else floors - per * (steps - 1)
        zt = z + 3.0 * n
        m.walls(r, z, zt, front, tint=t, base=z)
        if k == 0:
            if balconies:
                m.balconies(r, z, range(0 if podium else 1, n), front, balconies, "beton" if front == PREFAB else "glass", t, 1.2)
        m.flat(r, zt, 0.5, units=k == steps - 1)
        z = zt
        if k < steps - 1:
            r = (r[0] + 1.6, r[1] - 1.6, r[2] + 1.4, r[3] - 1.4)
    cx, cy = (r[0] + r[1]) / 2, (r[2] + r[3]) / 2
    if crown == "mast":
        m.box((cx - 2, cx + 2, cy - 2, cy + 2), z, z + 3.5, PAINT, (0.5, 0.53, 0.56))
        m.cyl(cx, cy, 0.18, z + 3.5, z + 13, PAINT, STEEL, 5, cone=1.5)
    elif crown == "pyramid":
        m.hip((r[0] + 0.3, r[1] - 0.3, r[2] + 0.3, r[3] - 0.3), z + 0.5, 6.0, ZINC, (0.6, 0.85, 0.8), over=0.0)
    elif crown == "slab":
        m.walls((r[0] + 0.5, r[1] - 0.5, r[2] + 0.5, r[3] - 0.5), z, z + 3.2, FINS)
        m.flat((r[0] + 0.5, r[1] - 0.5, r[2] + 0.5, r[3] - 0.5), z + 3.2, 0.0)
    elif crown == "wedge":
        m.shed((r[0], r[1], r[2], r[3]), z, z + 5.5, CURTAIN if front == CURTAIN else ZINC, W, front, t, 0.0)
    elif crown == "garden":
        m.hedge(r[0] + 0.6, r[1] - 0.6, r[3] - 1.2, r[3] - 0.6, 0)
        m.box((r[0] + 0.7, r[1] - 0.7, r[3] - 1.3, r[3] - 0.5), z, z + 0.9, LAWN, HEDGE, far=False)
        m.solar(r[0] + 1, r[1] - 1, r[2] + 1, r[2] + 4, z + 0.2, z + 1.4)


# ---------------------------------------------------------------- mixte, commerce

def shop_front(m, r, z=4.5, layer=MSHOP, tint=W, side=PLASTER, stint=W):
    m.plinth(r)
    m.walls(r, 0, z, layer, side, side, tint, stint, 0.0)


def mixed(tag, style, levels, cells, floors, shop=WSHOP, stint=W, roof="flat", depth=12.0, awn=None, icon=0, balconies=0, tint=None, dormers=2):
    """Commerce au rez-de-chaussée, logements au-dessus."""
    m = model("mixte", tag, cells, levels, "p")
    front, plain, t, rl = STYLES[style]
    t = tint or t
    x0, x1 = span(cells, 0.05)
    r = (x0, x1, -depth - 0.3, -0.3)
    shop_front(m, r, 4.5, shop, stint, plain, t)
    top = 4.5 + 3.0 * floors
    m.walls(r, 4.5, top, front, plain, front, t)
    m.box((x0, x1, r[3], r[3] + 0.25), 4.4, 4.6, CONCRETE, CREAM, far=False)
    if roof == "flat":
        m.flat(r, top, 0.6)
    elif roof == "mansard":
        m.mansard(r, top, 2.8, dormers=dormers * cells)
    elif roof == "gable":
        m.gable(r, top, 3.0, rl if rl != FLAT else TILES, W, plain, t, over=0.2)
    else:
        m.gable(r, top, 2.8, rl if rl != FLAT else TILES, W, front if front == TIMBER else plain, t, "y", 0.2)
    m.side_windows(r, 4.5, top)
    if balconies:
        m.balcony(x0 + 0.1, x1 - 0.1, r[3], 4.55, 0.45, "iron")
        m.balcony(x0 + 0.1, x1 - 0.1, r[3], 4.55 + 3.0 * (floors - 1), 0.45, "iron")
    elif front == MODERN:
        m.balconies(r, 4.5, range(floors), front, 1, "glass", W, 0.45)
    for c in range(cells + 1):
        # Trumeaux de devanture.
        px = min(max(x0 + CELL * c, x0 + 0.2), x1 - 0.2)
        m.box((px - 0.2, px + 0.2, r[3], r[3] + 0.18), -0.3, 4.4, PAINT, stint if shop == WSHOP else (0.3, 0.31, 0.33), far=False)
    for c in range(cells):
        cx = x0 + CELL * (c + 0.5)
        i = (icon + 3 * c) % 16
        if awn is not None:
            m.awning(cx - 3.4, cx + 3.4, r[3], 3.35, AWNINGS[(awn + c) % len(AWNINGS)], 0.25)
        m.sign(cx, r[3] + 0.06, 3.5, 0.8, i)
        if c == 0:
            m.blade_sign(x0 + 0.6, r[3], 4.9, 0.45, i)
    m.prop("benne", x1 - 1.6, r[2] - 1.6, -0.2)


def boutique(tag, levels, cells, icon, body=PLASTER, tint=W, shop=MSHOP, stint=W, roof="flat", depth=10.0, terrace=False, awn=None, height=4.5, setback=0.3, upper=None):
    """Petit commerce : boutique, café, restaurant, garage…"""
    m = model("commerce", tag, cells, levels, "p")
    x0, x1 = span(cells, 0.2)
    y1 = -(4.2 if terrace else setback)
    r = (x0, x1, y1 - depth, y1)
    shop_front(m, r, 4.5, shop, stint, body, tint)
    z = 4.5
    if upper:
        fr, pl, t, rl = STYLES[upper]
        z += 3.0
        m.walls(r, 4.5, z, fr, pl, fr, t)
    if roof == "flat":
        m.flat(r, z, 0.7, cap=body, ctint=tint)
    elif roof == "gable":
        m.gable(r, z, 2.4, TILES, W, body, tint)
    elif roof == "gable_y":
        m.gable(r, z, 2.4, SHINGLE, W, body, tint, "y")
    elif roof == "shed":
        m.shed(r, z, z + 1.8, ZINC, W, body, tint)
    elif roof == "false":
        m.flat(r, z, 0.0)
        m.box((x0, x1, y1 - 0.4, y1), z, z + 1.8, body, tint)
    elif roof == "vault":
        n = 6
        yc, hh = (r[2] + r[3]) / 2, depth / 2
        pts = [(yc + hh * math.cos(math.pi * k / n), z + 2.2 * math.sin(math.pi * k / n)) for k in range(n + 1)]
        for a, b in zip(pts, pts[1:]):
            m.poly([(x0, *a), (x1, *a), (x1, *b), (x0, *b)], ZINC, W, (0, (a[0] + b[0]) / 2 - yc, 1.5))
        for x, s in ((x0, -1), (x1, 1)):
            m.poly([(x, *p) for p in pts], body, tint, (s, 0, 0))
    for c in range(cells):
        cx = x0 + (x1 - x0) * (c + 0.5) / cells
        m.sign(cx, y1 + 0.05, 3.5, 0.85, (icon + (5 * c if cells > 2 else 0)) % 16)
        if awn is not None:
            m.awning(cx - 3.2, cx + 3.2, y1, 3.3, AWNINGS[(awn + c) % 6], 1.2 if terrace else 0.25)
    if terrace:
        m.terrace(x0 + 0.5, x1 - 0.5, -2.2, 2 * cells, AWNINGS[(awn or 0)])
        for x in (x0 + 0.2, x1 - 0.2):
            m.box((x - 0.35, x + 0.35, -3.8, -0.5), -1.0, 0.3, CEDAR, W, LAWN, HEDGE, far=False)
    m.prop("cartons", x1 - 1.2, r[2] - 1.0, -0.2)
    m.prop("benne", x0 + 1.6, r[2] - 1.2, -0.2)


def petrol(tag, levels, cells, tint):
    m = model("commerce", tag, cells, levels, "a")
    x0, x1 = span(cells, 0.6)
    r = (x0, x0 + min(12, (x1 - x0) * 0.75), -21.0, -13.0)
    shop_front(m, r, 4.5, MSHOP, W, SANDWICH, tint)
    m.flat(r, 4.5, 0.6, cap=SANDWICH, ctint=tint)
    c = (x0 + 1, x1 - 1, -10.5, -3.0)
    m.box(c, 4.6, 5.4, PAINT, tint, TIN, bottom=True)
    m.walls((c[0] - 0.02, c[1] + 0.02, c[2] - 0.02, c[3] + 0.02), 4.75, 4.95, PAINT, tint=(0.95, 0.95, 0.93), far=False)
    for x in (c[0] + 1.5, c[1] - 1.5):
        for y in (-5.0, -8.5):
            m.box((x - 0.2, x + 0.2, y - 0.2, y + 0.2), -0.5, 4.6, PAINT, (0.85, 0.85, 0.85))
    for k in range(cells):
        x = c[0] + (c[1] - c[0]) * (k + 0.5) / cells
        m.box((x - 0.5, x + 0.5, -8.0, -5.5), -0.5, -0.05, CONCRETE, far=False)
        for y in (-7.4, -6.1):
            m.box((x - 0.3, x + 0.3, y - 0.25, y + 0.25), -0.05, 1.6, PAINT, tint, far=False)
    m.box((x1 - 0.7, x1 - 0.5, -1.4, -1.2), -0.8, 5.5, PAINT, STEEL)
    m.sign(x1 - 0.6, -1.1, 4.2, 1.4, 13)
    m.prop("propane", x1 - 2, -18, -0.2, 0.7)


def big_store(tag, levels, cells, icon, body, tint, depth=18.0, front=MSHOP, lot_front=7.0, entry=True, family="magasin", upper=0, uplayer=None):
    """Supermarché, grand magasin : volume large, parvis ou stationnement."""
    m = model(family, tag, cells, levels, "a" if lot_front > 3 else "p")
    x0, x1 = span(cells, 0.5)
    y1 = -lot_front
    r = (x0, x1, y1 - depth, y1)
    m.plinth(r)
    z = 4.5
    m.walls(r, 0, z, front, body, body, W, tint, 0.0)
    if upper:
        ul = body if uplayer is None else uplayer
        m.walls(r, z, z + 3 * upper, ul, tint=tint if ul == body else W)
        z += 3.0 * upper
    else:
        m.walls(r, z, z + 1.6, body, tint=tint)
        z += 1.6
    m.flat(r, z, 0.6, cap=body, ctint=tint)
    if entry:
        e = (-2.8, 2.8, y1, min(y1 + 1.6, 0.2))
        et = 6.9 if upper else z + 0.8
        for x in (-2.55, 2.55):
            m.box((x - 0.25, x + 0.25, y1, e[3]), -0.8, 3.4, PAINT, DARK, far=False)
        m.box(e, 3.4, 4.0, PAINT, DARK, bottom=True)
        m.box((e[0], e[1], y1, y1 + 0.3), 4.0, et, PAINT, DARK)
        m.sign(0, y1 + 0.34, et - 2.2, 1.8, icon)
    else:
        m.sign(0, y1 + 0.05, z - 1.6, 1.4, icon)
    if lot_front > 5:
        m.parking(x0 + 0.5, x1 - 0.5, -0.8, 4.8)
    m.prop("benne", x1 - 2, r[2] - 1.4, -0.2)
    m.prop("benne", x1 - 4.4, r[2] - 1.4, -0.2)


def hotel(tag, levels, cells, floors, style="hotel", shape="bar", tint=None, icon=8, canopy=RED):
    m = model("magasin", tag, cells, levels, "p")
    front, plain, t, _ = STYLES[style]
    t = tint or t
    x0, x1 = span(cells, 0.2)
    r = (x0, x1, -14.0, -1.6)
    m.plinth(r)
    m.walls(r, 0, 4.5, CURTAIN, plain, plain, W, t)
    top = 4.5 + 3.0 * floors
    m.walls(r, 4.5, top, front, tint=t)
    m.box((x0 - 0.0, x1 + 0.0, r[3], r[3] + 0.35), top - 0.1, top + 0.5, CONCRETE, CREAM, far=False)
    m.flat(r, top, 0.7)
    m.box((-2.2, 2.2, r[3], -0.1), 3.2, 3.5, PAINT, canopy, bottom=True)
    m.sign(0, -0.06, 3.5, 0.9, icon)
    m.blade_sign(x0 + 0.8, r[3], top - 2.4, 1.1, icon)
    for k in (-1, 1):
        m.box((k * 3.2 - 0.4, k * 3.2 + 0.4, -1.2, -0.5), -1.0, 0.5, CONCRETE, W, LAWN, HEDGE, far=False)


def motel(tag, levels, cells, tint):
    m = model("magasin", tag, cells, levels, "a")
    x0, x1 = span(cells, 0.6)
    r = (x0, x1, -18.0, -10.0)
    m.plinth(r)
    m.walls(r, 0, 6, HOTEL, PLASTER, tint=tint)
    m.gable(r, 6, 1.8, SHINGLE, W, PLASTER, tint)
    m.balcony(x0, x1, r[3], 3.0, 1.4, "iron")
    for k in range(cells * 2 + 1):
        x = x0 + 0.2 + (x1 - x0 - 0.4) * k / (cells * 2)
        m.box((x - 0.08, x + 0.08, r[3] + 1.2, r[3] + 1.36), -0.8, 3, PAINT, W, far=False)
    m.parking(x0 + 0.5, x1 - 0.5, -3.0, 5.0)
    m.box((x1 - 0.8, x1 - 0.5, -1.3, -1.0), -0.8, 6.5, PAINT, STEEL)
    m.sign(x1 - 0.65, -0.95, 5.0, 1.6, 8)


def cinema(tag, levels, cells, tint):
    m = model("magasin", tag, cells, levels, "p")
    x0, x1 = span(cells, 0.2)
    r = (x0, x1, -22.0, -0.8)
    m.plinth(r)
    m.walls(r, 0, 4.5, MSHOP, BRICK, BRICK, W, (0.9, 0.85, 0.82))
    m.walls(r, 4.5, 10.5, SANDWICH, BRICK, BRICK, tint, (0.9, 0.85, 0.82), 4.5)
    m.flat(r, 10.5, 0.7)
    m.box((x0 + 1, x1 - 1, r[3], r[3] + 0.6), 3.4, 4.6, PAINT, (0.95, 0.9, 0.75), bottom=True)
    m.walls((x0 + 1, x1 - 1, r[3], r[3] + 0.62), 3.4, 3.6, LAMP, far=False)
    m.box((-0.8, 0.8, r[3], r[3] + 0.5), 4.6, 13.0, PAINT, tint)
    for k in range(3):
        m.sign(0, r[3] + 0.53, 6.0 + 2.2 * k, 1.4, 7)


# --------------------------------------------------------- bureaux, industrie

def office(tag, style, levels, cells, floors, depth=13.0, lobby=True, setback=1.2, roof="flat", tint=None, mass="bar", awn=False):
    m = model("bureau", tag, cells, levels, "p")
    front, plain, t, _ = STYLES[style]
    t = tint or t
    x0, x1 = span(cells, 0.2)
    r = (x0, x1, -setback - depth, -setback)
    m.plinth(r)
    z = 0.0
    side = front if cells > 1 else plain
    if lobby:
        m.walls(r, 0, 4.5, CURTAIN, plain, plain, W, W)
        m.box((r[0], r[1], r[3], r[3] + 0.2), 4.3, 4.6, CONCRETE, W, far=False)
        z = 4.5
    top = z + 3 * floors
    if mass == "bar":
        m.walls(r, z, top, front, side, front, t)
        m.flat(r, top, 0.6)
    elif mass == "decale":
        half = floors // 2
        u = (r[0] + 0.0, r[1] - (x1 - x0) * 0.3, r[2], r[3])
        m.walls(r, z, z + 3 * half, front, side, front, t)
        m.flat(r, z + 3 * half, 0.5, units=False)
        m.walls(u, z + 3 * half, top, front, tint=t, base=z + 3 * half)
        m.flat(u, top, 0.6)
        m.hedge(u[1] + 0.5, r[1] - 0.6, r[3] - 1.0, r[3] - 0.5, 0)
        m.box((u[1] + 0.6, r[1] - 0.6, r[3] - 1.2, r[3] - 0.5), z + 3 * half, z + 3 * half + 0.9, LAWN, HEDGE, far=False)
    elif mass == "atrium":
        a = (-2.5, 2.5, r[2] + 1, r[3] + 0.8)
        m.walls(r, z, top, front, side, front, t)
        m.flat(r, top, 0.6)
        m.walls(a, 0, top + 2.4, CURTAIN)
        m.flat(a, top + 2.4, 0.3, units=False)
    if roof == "solar":
        for k in range(cells if mass == "bar" else int(cells * 0.67)):
            c = x0 + CELL * (k + 0.5)
            m.solar(c - 2.6, c + 2.6, r[2] + 1.2, r[2] + 4, top + 0.2, top + 1.3)
    m.box((-1.8, 1.8, r[3], r[3] + 0.9), 3.2, 3.4, PAINT, DARK, far=False, bottom=True)
    for s in (-1, 1):
        m.box((s * (x1 - 1.6) - 0.9, s * (x1 - 1.6) + 0.9, -setback + 0.15, -0.15), -1.0, 0.25, CONCRETE, W, LAWN, HEDGE, far=False)


def workshop(tag, levels, cells, body, tint, height=6.0, roof="gable", depth=14.0, front=None, stack=False, yard=True, icon=None):
    m = model("usine", tag, cells, levels, "b")
    x0, x1 = span(cells, 0.5)
    y1 = -3.0 if yard else -0.6
    r = (x0, x1, y1 - depth, y1)
    f = body if front is None else front
    gw = {WORKS: BRICK, INDUS: SANDWICH}.get(body, body)
    m.plinth(r)
    m.walls(r, 0, height, f, body, body, tint if f == body else W, tint)
    if roof == "gable":
        m.gable(r, height, min(2.6, depth * 0.14), ZINC, (0.95, 0.97, 1.0), gw, tint, "x", 0.2)
    elif roof == "gable_y":
        m.gable(r, height, 1.2 * cells + 0.4, ZINC, (0.95, 0.97, 1.0), gw, tint, "y", 0.2)
    elif roof == "saw":
        n = max(2, round(depth / 5))
        d = depth / n
        for k in range(n):
            a, b = r[2] + d * k, r[2] + d * (k + 1)
            m.poly([(x0, a, height), (x1, a, height), (x1, b, height + 2.2), (x0, b, height + 2.2)], ZINC, W, (0, -1, 2))
            m.wall((x0, b), (x1, b), height, height + 2.2, LOFT, base=height - 0.6, out=(0, 1), snap=False)
            for x, s in ((x0, -1), (x1, 1)):
                m.poly([(x, a, height), (x, b, height), (x, b, height + 2.2)], gw, tint, (s, 0, 0))
    else:
        m.flat(r, height, 0.7, cap=CONCRETE)
    if stack:
        m.cyl(x1 - 2.0, r[2] + 2.0, 0.75, 0, height + 10, BRICK, (0.9, 0.82, 0.78), 10)
        m.cyl(x1 - 2.0, r[2] + 2.0, 0.9, height + 9, height + 9.6, BRICK, (0.8, 0.7, 0.66), 10, far=False)
    if f != DOCK:
        m.garage(x0 + 2.4, r[3], 3.2, (0.6, 0.66, 0.72))
    if f != DOCK:
        m.door(x1 - 1.6, r[3], 0, (0.6, 0.65, 0.7))
    if icon is not None:
        m.sign(x0 + (x1 - x0) / 2, r[3] + 0.05, height - 1.7, 1.2, icon)
    for k in range(cells):
        m.box((x0 + 1.4 + 5 * k, x0 + 2.8 + 5 * k, r[2] - 1.2, r[2] - 0.2), -1.0, 1.1, PAINT, (0.75, 0.76, 0.77), far=False)
    m.prop("cartons", x1 - 3.4, r[3] + 0.9, -0.2)
    m.prop("benne", x1 - 1.6, r[2] - 1.4, -0.2)


def warehouse(tag, levels, cells, tint, height=8.0, depth=20.0, accent=BLUE, office_wing=False):
    m = model("entrepot", tag, cells, levels, "a")
    x0, x1 = span(cells, 0.5)
    r = (x0, x1, -5.0 - depth, -5.0)
    m.plinth(r)
    m.walls(r, 0, height, DOCK, SANDWICH, SANDWICH, W, tint)
    m.walls((r[0] - 0.02, r[1] + 0.02, r[2] - 0.02, r[3] + 0.02), height - 1.0, height, PAINT, tint=accent)
    m.flat(r, height, 0.0)
    for k in range(cells):
        x = x0 + CELL * (k + 0.5) - 0.5
        m.box((x - 0.8, x + 0.8, r[2] + 3, r[3] - 3), height, height + 0.5, PAINT, (0.75, 0.8, 0.82), far=False)
    if office_wing:
        o = (x1 - 6.0, x1, r[3], r[3] + 4.0)
        m.plinth(o)
        m.walls(o, 0, 6, OFFICE)
        m.flat(o, 6, 0.5, units=False)
    m.prop("cartons", x0 + 1.5, -3.6, -0.2, 1.1)
    m.prop("benne", x0 + 3.6, r[2] - 1.4, -0.2)


def storage(tag, cells, kind, tint=W):
    m = model("stockage", tag, cells, "012", "g" if kind in ("grain", "minerai") else "b")
    x0, x1 = span(cells, 0.7)
    if kind == "grain":
        n = 2 * cells - 1
        for k in range(n):
            x = x0 + (x1 - x0) * (k + 0.5) / n
            for y in (-6.0, -12.0):
                m.cyl(x, y, 2.0, -1.0, 9.0, ZINC, (0.95, 0.97, 1.0), 16, cone=1.6)
        t = (x0 + 0.4, x0 + 2.8, -17.8, -15.2)
        m.box(t, -1.0, 14.0, SANDWICH, tint, TIN)
        m.box((x0 + 1.2, x1 - 1.5, -9.4, -8.6), 11.0, 11.8, PAINT, STEEL, far=False, bottom=True)
        m.box((x0 + 1.2, x0 + 2.0, -15.2, -9.4), 11.0, 11.8, PAINT, STEEL, far=False, bottom=True)
    elif kind == "cuves":
        for k in range(cells):
            x = x0 + (x1 - x0) * (k + 0.5) / cells
            m.cyl(x, -6.5, 3.2, -1.0, 6.5, PAINT, (0.88, 0.88, 0.85), 20, cone=0.7)
            m.cyl(x, -14.0, 3.0, -1.0, 5.0, PAINT, tint, 20, cone=0.6)
            m.cyl(x, -6.5, 3.25, 5.6, 5.9, PAINT, tint, 20, far=False, cap=False)
            m.box((x - 3.0, x + 3.0, -10.4, -10.0), 0.6, 0.9, PAINT, STEEL, far=False, bottom=True)
        m.prop("propane", x1 - 1.5, -19, -0.2)
    elif kind == "conteneurs":
        cols = [(0.55, 0.18, 0.14), (0.16, 0.3, 0.48), (0.2, 0.4, 0.28), (0.72, 0.5, 0.14), (0.6, 0.6, 0.58)]
        for k in range(cells * 2):
            x = x0 + 1.4 + (x1 - x0 - 2.8) * k / max(1, cells * 2 - 1)
            for y in (-8.0, -15.0):
                pile = m.rng.randint(1, 3)
                for h in range(pile):
                    col = m.rng.choice(cols)
                    m.box((x - 1.2, x + 1.2, y - 3.0, y + 3.0), -0.3 + 2.6 * h - (0.6 if h == 0 else 0), 2.3 + 2.6 * h, ZINC, col, far=False)
                m.box((x - 1.2, x + 1.2, y - 3.0, y + 3.0), -0.9, 2.6 * pile - 0.3, ZINC, col, far="only")
        b = (x0, x0 + 5.0, -4.0, -1.6)
        m.box(b, -0.8, 2.6, SANDWICH, W, TIN)
        m.window(x0 + 2.5, -1.58, 0.9, 2.0, 1.1)
    elif kind == "minerai":
        for k in range(cells):
            x = x0 + (x1 - x0) * (k + 0.5) / cells
            for y, rad, col in ((-8.0, 3.2, (0.75, 0.62, 0.5)), (-15.5, 2.8, (0.5, 0.48, 0.46))):
                m.cyl(x, y, rad, -1.0, -0.6, GRAVEL, col, 12, cone=rad)
                for dx, dy in ((1.4, 0.8), (-1.2, 1.0), (0.3, -1.5)):
                    m.cyl(x + dx, y + dy, rad * 0.62, -1.0, -0.6, GRAVEL, col, 9, far=False, cone=rad * 0.62)
        m.box((x0 + 0.3, x0 + 3.3, -22.0, -19.0), -1.0, 9.0, ZINC, tint)
        m.poly([(x0 + 1.4, -19, 8.0), (x0 + 2.2, -19, 8.0), (x0 + 2.2, -8, 3.2), (x0 + 1.4, -8, 3.2)], PAINT, STEEL, (0, 0.4, 1))
        m.poly([(x0 + 1.4, -19, 7.7), (x0 + 2.2, -19, 7.7), (x0 + 2.2, -8, 2.9), (x0 + 1.4, -8, 2.9)], PAINT, DARK, (0, -0.4, -1))
    elif kind == "citernes":
        for k in range(cells):
            x = x0 + (x1 - x0) * (k + 0.5) / cells
            for y in (-5.5, -9.5, -13.5):
                m.hcyl(x - 2.8, x + 2.8, y, 1.9, 1.4, PAINT, (0.9, 0.9, 0.88), 10)
                for s in (-1.8, 1.8):
                    m.box((x + s - 0.3, x + s + 0.3, y - 1.0, y + 1.0), -1.0, 0.9, CONCRETE, far=False)
        m.prop("citerne", x1 - 2.2, -18.0, -0.2, 1.5)
        m.box((x0 + 0.5, x0 + 4.5, -19.5, -16.5), -1.0, 3.2, BRICK, (0.9, 0.85, 0.82), FLAT)
    e0, e1 = span(cells, 0.15)
    for x in (e0, e1):
        m.fence(x, x, -22.0, -0.4, 1.9, (0.5, 0.52, 0.54), CONCRETE)


def plant(tag, levels, cells, tint):
    """Usine lourde : halles, tour de procédé, cuves, cheminées."""
    m = model("usine", tag, cells, levels, "b")
    x0, x1 = span(cells, 0.6)
    h = (x0, x0 + (x1 - x0) * 0.62, -21.0, -4.0)
    m.plinth(h)
    m.walls(h, 0, 9, INDUS, tint=tint)
    m.gable(h, 9, 2.4, ZINC, W, SANDWICH, tint, "y", 0.2)
    t = (h[1], h[1] + 3.6, -16.0, -10.0)
    m.plinth(t)
    m.walls(t, 0, 15, SANDWICH, tint=tint)
    m.flat(t, 15, 0.5, units=False)
    n = max(1, cells - 1)
    for k in range(n):
        x = h[1] + 2.0 + (x1 - h[1] - 3.6) * (k / max(1, n - 1) if n > 1 else 0.3)
        m.cyl(x, -6.5, 1.5, -1.0, 7.5, ZINC, (0.95, 0.97, 1.0), 10, cone=0.8)
        m.cyl(x, -18.8, 0.55, 0, 19.0, PAINT, (0.75, 0.75, 0.73), 8)
        m.cyl(x, -18.8, 0.57, 16.0, 18.0, PAINT, RED, 8, far=False, cap=False)
    m.box((h[1] - 0.3, x1 - 1.0, -8.4, -8.0), 5.0, 5.4, PAINT, STEEL, far=False, bottom=True)
    m.garage(h[0] + 3.0, h[3], 3.6, (0.5, 0.58, 0.66))
    m.prop("benne", h[0] + 6.5, -3.0, -0.2)


# -------------------------------------------------------------- catalogue

def build_all():
    # Rangs mitoyens (1 case).
    row_house("georgien", "brique_claire", "12", 3, "flat", stoop=True)
    row_house("victorien", "brique", "12", 3, "gable", bay=True, dormers=2)
    row_house("ouvrier", "brique", "01", 2, "gable", depth=8.0, setback=0.8)
    row_house("enduit", "enduit", "01", 3, "gable", dormers=1)
    row_house("colombage", "colombage", "12", 3, "gable", setback=0.8)
    row_house("haussmann", "pierre_taille", "2", 4, "mansard", depth=11.0, setback=0.4)
    row_house("brownstone", "loft", "12", 3, "flat", stoop=True, depth=11.0)
    row_house("moderne", "moderne", "2", 3, "flat", depth=10.0)
    row_house("bardage", "bardage", "01", 3, "gable", bay=True)
    row_house("prefab", "prefab", "0", 3, "flat", depth=9.0)
    row_house("villa", "villa", "2", 3, "mansard", depth=10.0)
    row_house("bow", "brique_claire", "1", 3, "gable", bay=True, dormers=1)

    # Maisons (1 case).
    cottage("pavillon", "enduit", "01", 2)
    cottage("brique", "brique", "12", 2, "hip")
    cottage("bungalow", "bardage", "0", 1, "gable", porch=True, axis="y", rise=2.0)
    cottage("americaine", "bardage", "01", 2, "gable", porch=True, axis="y", depth=9.0)
    cottage("cottage", "brique_claire", "1", 2, "gable", axis="y", rise=3.2)
    cottage("colombage", "colombage", "12", 2, "gable", axis="y", rise=3.4)
    cottage("pignon", "enduit", "1", 2, "gable", axis="y", rise=3.4, roof_layer=SLATE, garage=True)
    cottage("cubique", "moderne", "2", 2, "flat", depth=10.0, width=6.8)
    cottage("appentis", "moderne", "12", 2, "shed", rise=1.6, depth=9.0, width=6.6)
    cottage("mobile", "bardage", "0", 1, "gable", width=5.0, depth=11.0, rise=0.9, roof_layer=TIN, axis="y")
    cottage("garage", "brique", "01", 2, "gable", garage=True)
    cottage("bourgeoise", "villa", "2", 3, "hip", width=6.8, depth=9.5, rise=3.0)

    # Maisons larges (2 et 3 cases).
    house("ranch", "bardage", "01", 1, roof="gable", rise=2.2)
    house("suburbaine", "bardage", "12", 2, tint=(0.88, 0.93, 1.0))
    house("suburbaine_brique", "brique", "12", 2)
    house("longere", "enduit", "01", 1, wing=False, roof_layer=TILES, rise=3.0)
    house("bourgeoise", "villa", "2", 2, roof="hip", wing=False)
    house("contemporaine", "moderne", "2", 2, roof="flat", pool=True)
    house("colombage", "colombage", "12", 2, roof="gable", wing=False)
    house("manoir", "brique_claire", "2", 2, cells=3, roof="hip", pool=True, rise=3.4)
    house("villa_piscine", "villa", "2", 2, cells=3, roof="hip", pool=True, wing=False)
    house("architecte", "moderne", "2", 2, cells=3, roof="flat", pool=True, wing=False, depth=8.0)
    duplex("jumelees_brique", "brique", "01", 2)
    duplex("jumelees_enduit", "enduit", "01", 2, roof="hip")
    duplex("jumelees_bardage", "bardage", "1", 2, (1.0, 0.94, 0.84))

    # Immeubles (1 à 4 cases).
    apartments("etroit", "immeuble", "1", 1, 4, balconies=1, depth=14)
    apartments("etroit_brique", "brique_claire", "12", 1, 4, balconies=0, roof="mansard", depth=13, setback=0.4)
    apartments("etroit_prefab", "prefab", "0", 1, 4, balconies=1, rail="beton")
    apartments("balcons", "immeuble", "1", 2, 5)
    apartments("haussmannien", "pierre_taille", "2", 2, 5, roof="mansard", balconies=0, setback=0.4)
    apartments("brique", "brique", "01", 2, 4, rail="iron", roof="gable")
    apartments("loft", "loft", "12", 2, 5, balconies=0, depth=15)
    apartments("moderne", "moderne", "2", 2, 5, attic=True)
    apartments("barre", "prefab", "0", 3, 5, balconies=4, rail="beton")
    apartments("cour", "brique_claire", "12", 3, 4, shape="U", depth=18, balconies=1, rail="iron")
    apartments("cour_enduit", "immeuble", "1", 3, 5, shape="U", depth=18, balconies=1)
    apartments("residence", "moderne", "2", 3, 5, attic=True, balconies=3, depth=14)
    apartments("plots", "immeuble", "12", 4, 5, shape="plots", balconies=2, depth=14)
    apartments("plots_bois", "moderne", "2", 4, 4, shape="plots", balconies=2, depth=14)
    apartments("grand_ensemble", "prefab", "0", 4, 7, balconies=5, rail="beton", depth=12, family="immeuble")
    apartments("social_brique", "brique", "0", 3, 4, balconies=3, rail="iron", roof="gable")

    # Tours d'habitation.
    tower("prefab", "prefab", "0", 2, 9, podium=0, depth=14, balconies=2)
    tower("immeuble", "immeuble", "1", 2, 9, podium=0, depth=14, balconies=2)
    tower("moderne", "moderne", "2", 3, 11, crown="garden", depth=15, balconies=2)
    tower("beton", "beton", "01", 3, 10, crown="slab", depth=15)
    tower("verre", "rideau", "2", 3, 13, crown="wedge", depth=15, setbacks=1)
    tower("art_deco", "brique_claire", "12", 3, 12, crown="pyramid", depth=16, setbacks=2)
    tower("balcons", "hotel", "12", 4, 11, crown="garden", depth=15, balconies=4)

    # Mixte.
    mixed("boulangerie", "enduit", "01", 1, 2, WSHOP, (0.55, 0.3, 0.2), "gable", icon=0, awn=3)
    mixed("pharmacie", "brique", "01", 1, 3, MSHOP, icon=11)
    mixed("fleuriste", "pierre_taille", "2", 1, 3, WSHOP, (0.35, 0.5, 0.4), "mansard", icon=5, awn=1, balconies=1)
    mixed("colombage", "colombage", "12", 1, 2, WSHOP, (0.5, 0.25, 0.18), "gable_y", icon=3, awn=0)
    mixed("librairie", "brique_claire", "12", 1, 3, WSHOP, (0.22, 0.32, 0.45), icon=10)
    mixed("epicerie", "bardage", "0", 1, 2, MSHOP, W, "flat", icon=2, awn=1)
    mixed("loft", "loft", "12", 1, 4, MSHOP, W, icon=9)
    mixed("moderne", "moderne", "2", 1, 4, MSHOP, W, icon=1)
    mixed("angle_enduit", "enduit", "1", 2, 3, WSHOP, (0.4, 0.45, 0.5), "gable", icon=0, awn=2)
    mixed("passage", "pierre_taille", "2", 2, 4, WSHOP, (0.3, 0.22, 0.2), "mansard", icon=9, balconies=1)
    mixed("galerie", "brique", "01", 2, 3, MSHOP, W, icon=2, awn=0)
    mixed("ilot", "immeuble", "12", 3, 4, MSHOP, W, icon=1, depth=14)
    mixed("ilot_brique", "brique_claire", "12", 3, 4, WSHOP, (0.32, 0.4, 0.36), "mansard", icon=3, depth=13)
    mixed("residence_bois", "moderne", "2", 2, 5, MSHOP, W, icon=5, depth=14)

    # Petits commerces.
    boutique("cafe", "12", 1, 1, BRICK, W, WSHOP, (0.3, 0.42, 0.36), terrace=True, awn=1)
    boutique("boucherie", "01", 1, 3, PLASTER, (1, 0.92, 0.85), WSHOP, (0.6, 0.2, 0.18), "false")
    boutique("poissonnerie", "01", 1, 6, SIDING, (0.8, 0.9, 1.0), WSHOP, (0.3, 0.5, 0.6), "gable_y", awn=2)
    boutique("superette", "01", 1, 2, SANDWICH, (0.85, 1.0, 0.85), MSHOP, W, "flat", awn=1)
    boutique("mode", "2", 1, 9, CEDAR, W, MSHOP, W, "flat")
    boutique("animalerie", "1", 1, 12, BRICK, W, MSHOP, W, "false", awn=3)
    boutique("musique", "12", 1, 14, STONE, W, WSHOP, (0.4, 0.2, 0.34), upper="brique_claire")
    boutique("atelier_auto", "0", 2, 4, SANDWICH, (0.85, 0.9, 1.0), DOCK, W, "false", depth=12, height=8)
    boutique("restaurant", "12", 2, 3, STONE, W, WSHOP, (0.42, 0.24, 0.16), "gable", terrace=True, awn=0)
    boutique("brasserie", "2", 2, 1, BRICK, (0.9, 0.85, 0.82), WSHOP, (0.2, 0.28, 0.24), terrace=True, awn=1, upper="pierre_taille")
    boutique("jardinerie", "1", 2, 15, CEDAR, W, MSHOP, W, "vault", depth=12)
    boutique("halle", "01", 3, 2, BRICK, W, MSHOP, W, "vault", depth=16)
    boutique("rangee", "01", 3, 0, BRICK, (1, 0.95, 0.9), MSHOP, W, "false", awn=0)
    petrol("station", "01", 2, (0.75, 0.2, 0.15))
    petrol("station_verte", "12", 3, (0.2, 0.45, 0.28))

    # Grands commerces, hôtels.
    big_store("supermarche", "01", 3, 2, SANDWICH, (0.9, 1.0, 0.9))
    big_store("discount", "0", 2, 2, SANDWICH, (1.0, 0.95, 0.8), depth=15)
    big_store("bricolage", "01", 4, 4, SANDWICH, (1.0, 0.86, 0.7), depth=19)
    big_store("grand_magasin", "2", 3, 9, PLASTER, (0.98, 0.92, 0.8), lot_front=0.6, upper=4, uplayer=ASHLAR)
    big_store("grand_magasin_verre", "2", 4, 9, CONCRETE, W, lot_front=0.8, upper=3, uplayer=CURTAIN)
    big_store("electronique", "12", 2, 14, SANDWICH, (0.8, 0.88, 1.0), lot_front=1.0, upper=1, uplayer=FINS, depth=15)
    big_store("galerie", "1", 4, 10, BRICK, W, lot_front=0.8, upper=2, uplayer=LBRICK, depth=18)
    hotel("hotel_etroit", "12", 1, 5)
    hotel("hotel", "12", 2, 6)
    hotel("palace", "2", 3, 6, "pierre_taille", canopy=(0.12, 0.2, 0.36))
    hotel("hotel_affaires", "2", 3, 8, "lames", canopy=DARK)
    motel("motel", "0", 3, (1.0, 0.9, 0.78))
    motel("motel_bleu", "01", 2, (0.8, 0.9, 1.0))
    cinema("cinema", "12", 2, (0.5, 0.2, 0.25))
    cinema("cinema_large", "12", 3, (0.22, 0.26, 0.42))

    # Bureaux.
    office("cabinet", "brique_claire", "12", 1, 3, lobby=False)
    office("etroit", "lames", "12", 1, 5)
    office("etroit_beton", "beton", "01", 1, 4)
    office("ruban", "bureaux", "01", 2, 4)
    office("beton", "beton", "01", 2, 5)
    office("lames", "lames", "12", 2, 5, roof="solar")
    office("loft", "loft", "12", 2, 4, depth=15)
    office("decale", "bureaux", "12", 2, 6, mass="decale")
    office("atrium", "bureaux", "12", 3, 5, mass="atrium", depth=15)
    office("campus", "moderne", "2", 3, 3, mass="decale", depth=15, roof="solar")
    office("verre", "rideau", "2", 3, 6, depth=15)
    office("decale_verre", "rideau", "2", 4, 8, mass="decale", depth=16)
    tower("bureaux_ruban", "bureaux", "01", 3, 10, family="tour_bureau", crown="slab")
    tower("bureaux_verre", "rideau", "2", 3, 14, family="tour_bureau", crown="mast", setbacks=1)
    tower("bureaux_lames", "lames", "12", 3, 12, family="tour_bureau", crown="garden")
    tower("bureaux_biseau", "rideau", "2", 4, 13, family="tour_bureau", crown="wedge")
    tower("bureaux_beton", "beton", "01", 4, 10, family="tour_bureau", crown="slab")
    tower("bureaux_gradins", "pierre_taille", "2", 4, 12, family="tour_bureau", crown="pyramid", setbacks=2)
    tower("bureaux_etroit", "rideau", "12", 2, 11, family="tour_bureau", crown="mast", depth=13)

    # Industrie.
    workshop("atelier", "01", 1, SANDWICH, (0.85, 0.92, 1.0), 5.0, "gable_y", icon=4)
    workshop("atelier_brique", "012", 1, WORKS, W, 6.0, "gable_y")
    workshop("menuiserie", "01", 1, SIDING, (0.9, 0.75, 0.6), 5.0, "gable_y")
    workshop("imprimerie", "12", 1, BRICK, W, 6.0, "flat", front=LOFT)
    workshop("halle", "01", 2, INDUS, W, 8.0, "gable", depth=16)
    workshop("sheds", "01", 2, WORKS, W, 6.0, "saw", depth=16)
    workshop("sheds_larges", "012", 3, WORKS, W, 6.0, "saw", depth=20, stack=True)
    workshop("filature", "12", 3, WORKS, W, 12.0, "flat", depth=14, stack=True)
    workshop("agroalimentaire", "12", 3, SANDWICH, W, 8.0, "flat", depth=18, icon=0, front=DOCK)
    workshop("brasserie", "12", 2, WORKS, W, 12.0, "gable_y", depth=14, stack=True, icon=13)
    workshop("technologie", "2", 3, SANDWICH, (0.92, 0.95, 1.0), 9.0, "flat", depth=18, front=CURTAIN)
    workshop("metallurgie", "0", 4, INDUS, (0.8, 0.78, 0.74), 8.0, "saw", depth=19, stack=True)
    plant("chimie", "01", 3, (0.9, 0.95, 1.0))
    plant("cimenterie", "0", 4, (0.92, 0.9, 0.86))
    plant("raffinage", "12", 4, (0.86, 0.94, 0.88))
    plant("petite_usine", "01", 2, (1.0, 0.92, 0.8))
    warehouse("depot", "01", 1, (0.95, 0.97, 1.0), 8.0, 14.0, (0.7, 0.4, 0.1))
    warehouse("entrepot", "01", 2, W, 8.0, 18.0)
    warehouse("logistique", "12", 3, W, 8.0, 19.0, GREEN, True)
    warehouse("plateforme", "12", 4, (0.92, 0.95, 1.0), 8.0, 19.0, RED, True)
    storage("silos", 2, "grain")
    storage("silos_larges", 3, "grain")
    storage("cuves", 1, "cuves", (0.6, 0.68, 0.74))
    storage("cuves_larges", 3, "cuves", (0.7, 0.35, 0.2))
    storage("conteneurs", 2, "conteneurs")
    storage("conteneurs_larges", 4, "conteneurs")
    storage("minerai", 2, "minerai", (0.7, 0.72, 0.74))
    storage("minerai_large", 3, "minerai", (0.75, 0.6, 0.45))
    storage("citernes", 1, "citernes")
    storage("citernes_larges", 2, "citernes")


def to_object(m, far):
    """Objet Blender : sommets non partagés, UV et couleur par coin."""
    verts, faces, uvs, cols, nors = [], [], [], [], []
    for pts, uv, layer, tint, keep, nor in m.faces:
        if not keep if far else keep == "only":
            continue
        faces.append(list(range(len(verts), len(verts) + len(pts))))
        verts += [tuple(p) for p in pts]
        uvs += uv
        nors += nor
        cols += [(*[min(1.0, c) for c in tint], layer / ENCODING)] * len(pts)
    name = m.name + (".loin" if far else "")
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(verts, [], faces)
    layer_uv = mesh.uv_layers.new(name="UVMap")
    layer_uv.data.foreach_set("uv", [c for uv in uvs for c in uv])
    col = mesh.color_attributes.new("Col", "FLOAT_COLOR", "CORNER")
    col.data.foreach_set("color", [c for q in cols for c in q])
    mesh.color_attributes.active_color = col
    mesh.normals_split_custom_set([tuple(n) for n in nors])
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def main(build=build_all, filename="catalogue.glb"):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    # Première passe à plat : poids de chaque modèle, puis budget de creusement.
    DEEP_BUDGET.clear()
    build()
    flat = {m.name: sum(len(f[0]) for f in m.faces if f[4] != "only") for m in MODELS}
    MODELS.clear()
    DEEP_BUDGET.update({name: max(0, min(DEEP_EXTRA, NEAR_MAX - n)) for name, n in flat.items()})
    build()
    names = [m.name for m in MODELS]
    assert len(set(names)) == len(names), "noms en double"
    for m in MODELS:
        near, far = to_object(m, False), to_object(m, True)
        if m.trees:
            # Un petit triangle par arbre : le jeu y plante ses propres arbres.
            mesh = bpy.data.meshes.new(m.name + ".arbres")
            mesh.from_pydata([p for x, y in m.trees for p in ((x, y, 0), (x + 0.1, y, 0), (x, y + 0.1, 0))], [], [(3 * k, 3 * k + 1, 3 * k + 2) for k in range(len(m.trees))])
            bpy.context.scene.collection.objects.link(bpy.data.objects.new(mesh.name, mesh))
        print("bâtiment", m.name, len(near.data.vertices), len(far.data.vertices))
    print("total", len(MODELS))
    os.makedirs(OUT_DIR, exist_ok=True)
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.export_scene.gltf(
        filepath=os.path.join(OUT_DIR, filename), export_format="GLB", use_selection=True, export_yup=True,
        export_normals=True, export_texcoords=True, export_vertex_color="ACTIVE", export_active_vertex_color_when_no_material=True,
        export_materials="NONE", export_animations=False, export_skins=False, export_morph=False,
    )
    if PREVIEW:
        preview()


def preview():
    """Planches de contrôle (Eevee) : mêmes couches que le jeu, par famille."""
    os.makedirs(PREVIEW, exist_ok=True)
    scene = bpy.context.scene
    tex = os.path.join(HERE, "..", "..", "crates", "render", "assets", "urban")
    files = sorted(f for f in os.listdir(tex) if f.endswith(".jpg"))
    mats = {}
    for f in files:
        i = int(f[:2])
        mat = bpy.data.materials.new(f)
        mat.use_nodes = True
        nt = mat.node_tree
        bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
        bsdf.inputs["Roughness"].default_value = 0.7
        img = nt.nodes.new("ShaderNodeTexImage")
        img.image = bpy.data.images.load(os.path.join(tex, f))
        att = nt.nodes.new("ShaderNodeVertexColor")
        att.layer_name = "Col"
        mix = nt.nodes.new("ShaderNodeMix")
        mix.data_type, mix.blend_type = "RGBA", "MULTIPLY"
        mix.inputs["Factor"].default_value = 1.0
        nt.links.new(img.outputs["Color"], mix.inputs["A"])
        nt.links.new(att.outputs["Color"], mix.inputs["B"])
        nt.links.new(mix.outputs["Result"], bsdf.inputs["Base Color"])
        mat.use_backface_culling = True
        mats[i] = mat
    world = bpy.data.worlds.new("ciel")
    world.use_nodes = True
    next(n for n in world.node_tree.nodes if n.type == "BACKGROUND").inputs["Color"].default_value = (0.7, 0.8, 0.95, 1)
    next(n for n in world.node_tree.nodes if n.type == "BACKGROUND").inputs["Strength"].default_value = 0.7
    scene.world = world
    sun = bpy.data.objects.new("soleil", bpy.data.lights.new("soleil", "SUN"))
    sun.data.energy = 3.0
    sun.rotation_euler = (math.radians(50), 0, math.radians(150))
    scene.collection.objects.link(sun)
    for o in [o for o in bpy.data.objects if o.name.endswith(".loin")]:
        o.hide_render = True
    ground = bpy.data.meshes.new("sol")
    ground.from_pydata([(-400, -400, -0.3), (400, -400, -0.3), (400, 400, -0.3), (-400, 400, -0.3)], [], [(0, 1, 2, 3)])
    gm = bpy.data.materials.new("sol")
    gm.use_nodes = True
    next(n for n in gm.node_tree.nodes if n.type == "BSDF_PRINCIPLED").inputs["Base Color"].default_value = (0.3, 0.36, 0.24, 1)
    ground.materials.append(gm)
    scene.collection.objects.link(bpy.data.objects.new("sol", ground))
    cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
    scene.collection.objects.link(cam)
    scene.camera = cam
    for engine in ("BLENDER_EEVEE", "BLENDER_EEVEE_NEXT", "CYCLES"):
        try:
            scene.render.engine = engine
            break
        except TypeError:
            continue
    scene.view_settings.view_transform = "Standard"
    for m in MODELS:
        o = bpy.data.objects[m.name]
        near = [f for f in m.faces if f[4] != "only"]
        used = sorted({f[2] for f in near})
        for i in used:
            o.data.materials.append(mats[i])
        slot = {i: k for k, i in enumerate(used)}
        o.data.polygons.foreach_set("material_index", [slot[f[2]] for f in near])
        o.hide_render = True
    scene.render.resolution_x, scene.render.resolution_y = 640, 560
    scene.render.image_settings.file_format = "JPEG"
    cam.data.lens = 50
    for m in MODELS:
        # Un bâtiment par image, cadré sur son volume, vu de trois quarts.
        o = bpy.data.objects[m.name]
        o.hide_render = False
        pts = [v.co for v in o.data.vertices]
        lo = Vector([min(p[k] for p in pts) for k in range(3)])
        hi = Vector([max(p[k] for p in pts) for k in range(3)])
        mid = (lo + hi) / 2
        mid.z = max(mid.z, 1.5)
        dist = (hi - lo).length * 1.45 + 4
        view = Vector((0.55, 1.0, 0.42)).normalized()
        cam.location = mid + view * dist
        cam.rotation_euler = (-view).to_track_quat("-Z", "Y").to_euler()
        scene.render.filepath = os.path.join(PREVIEW, m.name + ".jpg")
        bpy.ops.render.render(write_still=True)
        o.hide_render = True


if __name__ == "__main__":
    main()
