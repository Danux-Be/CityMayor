"""Boîte à outils des bâtiments de services (voir `make_services.py`) : formes
de révolution, treillis, portiques, véhicules, bassins, aménagements."""

import math
import os
import sys

from mathutils import Vector

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import make_catalog as cat  # noqa: E402
from make_catalog import *  # noqa: E402,F403

SHIELD, FLAME, CROSS, CAP, MAIL, BOLT, DROP, CYCLE, BUS, TRAIN, CAR, TEMPLE, WAVES, TREE, CONE, SHELTER = range(16)
NAVY, WHITE, GRASS = (0.1, 0.16, 0.34), (0.95, 0.95, 0.94), (0.6, 0.76, 0.56)
WATER, ORANGE, SAND = (0.13, 0.42, 0.5), (0.85, 0.38, 0.06), (0.86, 0.76, 0.56)


class Service(Model):
    """Un bâtiment de service : outils propres aux grandes parcelles."""

    # ------------------------------------------------------- formes

    def pipe(self, p, q, r, layer=PAINT, tint=STEEL, n=6, far=False):
        if far is True:
            self.pipe(p, q, r, layer, tint, 3, "only")
            far = False
        p, q = Vector(p), Vector(q)
        d = (q - p).normalized()
        side = d.cross(Vector((0, 0, 1)))
        side = side.normalized() if side.length > 1e-3 else Vector((1, 0, 0))
        up = side.cross(d)
        ring = [side * math.cos(2 * math.pi * k / n) + up * math.sin(2 * math.pi * k / n) for k in range(n)]
        for k in range(n):
            a, b = ring[k], ring[(k + 1) % n]
            self.poly([p + a * r, p + b * r, q + b * r, q + a * r], layer, tint, a + b, far, [a, b, b, a])

    def lathe(self, x, y, profile, layer=PAINT, tint=W, n=24, far_n=8, cap=True):
        """Surface de révolution ; `profile` : (rayon, z) de bas en haut."""
        for count, far in ((n, False), (far_n, "only")):
            if not count:
                continue
            um, vm = SIZE[layer]
            arc = 0.0
            for (r0, z0), (r1, z1) in zip(profile, profile[1:]):
                slope = Vector((z1 - z0, 0, r0 - r1))
                length = math.hypot(r1 - r0, z1 - z0)
                for k in range(count):
                    t = [2 * math.pi * (k + j) / count for j in (0, 1)]
                    dirs = [Vector((math.cos(a), math.sin(a), 0)) for a in t]
                    nor = [(d * slope.x + Vector((0, 0, slope.z))).normalized() for d in dirs]
                    quad = [(x + dirs[j].x * r, y + dirs[j].y * r, z) for j, r, z in ((0, r0, z0), (1, r0, z0), (1, r1, z1), (0, r1, z1))]
                    us = [round(2 * math.pi * max(r0, r1) / um) * a / (2 * math.pi) for a in t]
                    uv = [(us[0], arc / vm), (us[1], arc / vm), (us[1], (arc + length) / vm), (us[0], (arc + length) / vm)]
                    norms = [nor[0], nor[1], nor[1], nor[0]]
                    if r1 < 1e-3:
                        quad, uv, norms = quad[:3], uv[:3], norms[:3]
                    self.face(quad, uv, layer, tint, (nor[0] + nor[1]) if (nor[0] + nor[1]).length > 1e-4 else (0, 0, 1), far, norms)
                arc += length
            r, z = profile[-1]
            if cap and r > 1e-3:
                self.poly([(x + r * math.cos(2 * math.pi * k / count), y + r * math.sin(2 * math.pi * k / count), z) for k in range(count)], layer, tint, (0, 0, 1), far)

    def dome(self, x, y, r, z, layer=ZINC, tint=W, n=24, h=1.0):
        self.lathe(x, y, [(r * math.cos(math.pi / 2 * k / 6), z + r * h * math.sin(math.pi / 2 * k / 6)) for k in range(6)] + [(0.0, z + r * h)], layer, tint, n)

    def vault(self, r, z, rise, layer=ZINC, tint=W, end=SANDWICH, etint=W, axis="x", n=8):
        """Voûte surbaissée au-dessus du rectangle."""
        x0, x1, y0, y1 = r
        a0, a1, c0, c1 = (y0, y1, x0, x1) if axis == "x" else (x0, x1, y0, y1)
        mid, half = (a0 + a1) / 2, (a1 - a0) / 2
        arc = [(mid + half * math.cos(math.pi * k / n), z + rise * math.sin(math.pi * k / n)) for k in range(n + 1)]
        at = (lambda c, p: (c, p[0], p[1])) if axis == "x" else (lambda c, p: (p[0], c, p[1]))
        for a, b in zip(arc, arc[1:]):
            m0, m1 = (Vector(at(0, ((p[0] - mid) / half ** 2, (p[1] - z) / rise ** 2 + 1e-4))) for p in (a, b))
            self.poly([at(c0, a), at(c1, a), at(c1, b), at(c0, b)], layer, tint, m0 + m1, True, [m0.normalized(), m0.normalized(), m1.normalized(), m1.normalized()])
        for c, s in ((c0, -1), (c1, 1)):
            self.poly([at(c, p) for p in arc], end, etint, (s, 0, 0) if axis == "x" else (0, s, 0))

    def lattice(self, x, y, w0, w1, z0, z1, n=8, col=STEEL, r=0.09):
        """Pylône en treillis, carré, effilé."""
        half = lambda z: (w0 + (w1 - w0) * (z - z0) / (z1 - z0)) / 2
        corners = lambda z: [(x + sx * half(z), y + sy * half(z), z) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        for a, b in zip(corners(z0), corners(z1)):
            self.pipe(a, b, r, tint=col, n=4, far=True)
        for k in range(n):
            za, zb = z0 + (z1 - z0) * k / n, z0 + (z1 - z0) * (k + 1) / n
            ca, cb = corners(za), corners(zb)
            for j in range(4):
                i = (j + 1) % 4
                self.pipe(ca[j], cb[i], r * 0.5, tint=col, n=3)
                self.pipe(cb[j], cb[i], r * 0.5, tint=col, n=3)

    # ---------------------------------------------------- bâtiments

    def block(self, r, floors, style, z0=0.0, roof="flat", lobby=None, back=None, tint=None, parapet=0.6, rise=2.6, units=True, roof_layer=None):
        """Corps de bâtiment : façades d'un style du catalogue, toit. Renvoie
        la hauteur de l'égout."""
        front, plain, t, rl = STYLES[style]
        t = tint or t
        if z0 == 0:
            self.plinth(r)
        z = z0
        if lobby is not None:
            h = SIZE[lobby][1] if lobby in (MSHOP, WSHOP) else 4.5
            self.walls(r, z, z + h, lobby, plain if back is None else back, plain, W, t, z)
            self.box((r[0] - 0.12, r[1] + 0.12, r[2], r[3] + 0.18), z + h - 0.15, z + h + 0.12, CONCRETE, (0.9, 0.89, 0.86), far=False, bottom=True)
            z += h
        top = z + 3.0 * floors
        if floors:
            self.walls(r, z, top, front, front if r[3] - r[2] > 5 else plain, back if back is not None else front, t, base=z)
        rl = roof_layer or (rl if rl != FLAT else TILES)
        if roof == "flat":
            self.flat(r, top, parapet, units=units)
        elif roof == "hip":
            self.hip(r, top, rise, rl)
        elif roof == "gable":
            self.gable(r, top, rise, rl, W, plain, t)
        elif roof == "gable_y":
            self.gable(r, top, rise, rl, W, plain, t, "y")
        elif roof == "vault":
            self.vault(r, top, rise, ZINC, W, plain, t)
        elif roof == "shed":
            self.shed(r, top, top + rise, ZINC, W, plain, t)
        return top

    def hall(self, r, h, layer=SANDWICH, tint=W, roof="flat", rise=2.0, base=True, roof_layer=ZINC, stripe=None, skylights=True):
        """Halle technique : murs bas en béton, bardage, bandeau, lanterneaux."""
        x0, x1, y0, y1 = r
        self.plinth(r)
        low = 1.2 if base else 0.0
        if base:
            self.walls((x0 - 0.06, x1 + 0.06, y0 - 0.06, y1 + 0.06), 0, low, CONCRETE, tint=(0.75, 0.74, 0.72), far=False)
        self.walls(r, 0, h, layer, tint=tint)
        if stripe:
            self.walls((x0 - 0.04, x1 + 0.04, y0 - 0.04, y1 + 0.04), h - 1.1, h - 0.4, PAINT, tint=stripe)
        if roof == "flat":
            self.flat(r, h, 0.5, cap=layer if layer in (SANDWICH, BRICK, CONCRETE) else CONCRETE, ctint=tint, units=False)
        elif roof == "vault":
            self.vault(r, h, rise, roof_layer, W, layer, tint)
        elif roof == "vault_y":
            self.vault(r, h, rise, roof_layer, W, layer, tint, "y")
        else:
            self.gable(r, h, rise, roof_layer, (0.92, 0.94, 0.97), SANDWICH if layer in (INDUS, DOCK, WORKS) else layer, tint, "y" if roof == "gable_y" else "x", 0.25)
        if roof == "flat" and skylights:
            for k in range(max(1, int((x1 - x0) / 6))):
                c = x0 + 6 * (k + 0.5)
                if c < x1 - 1.5:
                    self.box((c - 0.8, c + 0.8, y0 + (y1 - y0) * 0.25, y0 + (y1 - y0) * 0.75), h, h + 0.55, PAINT, (0.7, 0.8, 0.84), far=False)

    def bay_door(self, cx, y, w=4.0, h=4.2, tint=RED, out=1, z=0.0):
        """Grande porte sectionnelle avec cadre et rangée de vitres."""
        self.box((cx - w / 2 - 0.2, cx + w / 2 + 0.2, min(y, y + 0.12 * out), max(y, y + 0.12 * out)), z, z + h + 0.25, CONCRETE, (0.86, 0.85, 0.82), far=False)
        y2 = y + 0.14 * out
        rows = 5
        for k in range(rows):
            za, zb = z + h * k / rows + 0.03, z + h * (k + 1) / rows - 0.03
            glass = k == 3
            self.wall((cx - w / 2, y2), (cx + w / 2, y2), za, zb, PAINT, (0.1, 0.13, 0.16) if glass else tint, out=(0, out), far=False)
        self.poly([(cx - w / 2, y + 0.1 * out, z), (cx + w / 2, y + 0.1 * out, z), (cx + w / 2, y + 0.1 * out, z + h), (cx - w / 2, y + 0.1 * out, z + h)], PAINT, tint, (0, out, 0), "only")

    def entrance(self, cx, y, w=5.0, h=3.4, depth=2.0, tint=DARK, icon=None, size=1.4, doors=1):
        """Marquise sur poteaux, portes vitrées, pictogramme."""
        self.box((cx - w / 2, cx + w / 2, y, y + depth), h, h + 0.35, PAINT, tint, bottom=True)
        for s in (-1, 1):
            self.cyl(cx + s * (w / 2 - 0.3), y + depth - 0.3, 0.12, -1.0, h, PAINT, STEEL, 8, far=False, cap=False)
        for k in range(doors):
            self.door(cx + (k - (doors - 1) / 2) * 1.7, y + 0.1, 0.0, (0.75, 0.85, 0.9))
        self.path(cx - w / 2, cx + w / 2, y, min(y + depth + 1.5, 0.0))
        if icon is not None:
            self.badge(cx, y + depth - 0.1, h + 0.35, size, icon)

    def badge(self, cx, y, z, size, icon):
        """Pictogramme de service dans un caisson."""
        self.box((cx - size / 2 - 0.06, cx + size / 2 + 0.06, y - 0.12, y + 0.04), z - 0.06, z + size + 0.06, PAINT, (0.85, 0.86, 0.87), far=False, bottom=True)
        self.sign(cx, y + 0.06, z, size, icon, SERVICE)

    def totem(self, x, y, icon, h=3.4, tint=DARK):
        self.box((x - 0.6, x + 0.6, y - 0.18, y + 0.18), -1.0, h, PAINT, tint)
        self.sign(x, y + 0.2, h - 1.25, 1.1, icon, SERVICE)

    def portico(self, x0, x1, y, depth, z0, h, n=6, tint=(0.95, 0.92, 0.85), pediment=2.2):
        for k in range(n):
            x = x0 + 0.5 + (x1 - x0 - 1.0) * k / (n - 1)
            self.box((x - 0.5, x + 0.5, y + depth - 1.0, y + depth), z0, z0 + 0.3, CONCRETE, tint, far=False)
            self.lathe(x, y + depth - 0.5, [(0.42, z0 + 0.3), (0.36, z0 + h - 0.4), (0.5, z0 + h)], CONCRETE, tint, 12, 4, False)
        r = (x0 - 0.2, x1 + 0.2, y, y + depth + 0.2)
        self.box(r, z0 + h, z0 + h + 0.9, CONCRETE, tint, bottom=True)
        self.box((r[0] - 0.25, r[1] + 0.25, r[2], r[3] + 0.25), z0 + h + 0.9, z0 + h + 1.1, CONCRETE, tint, far=False, bottom=True)
        if pediment:
            self.gable(r, z0 + h + 1.1, pediment, ZINC, W, CONCRETE, tint, "y", 0.25)

    def podium(self, r, z, layer=ASHLAR, tint=(0.9, 0.87, 0.8)):
        self.box(r, -1.2, z, CONCRETE, tint, PAVING, W)

    def steps(self, x0, x1, y, z, n=6, run=0.35):
        """Emmarchement descendant vers la rue depuis y, hauteur z."""
        for k in range(n):
            self.box((x0, x1, y + run * k, y + run * (k + 1)), -0.6, z * (n - k) / (n + 1), CONCRETE, (0.86, 0.85, 0.82), far=False)
        self.box((x0, x1, y, y + run * n * 0.5), -0.6, z * 0.6, CONCRETE, (0.86, 0.85, 0.82), far="only")

    # ---------------------------------------------------- extérieur

    def ground(self, r, layer=ASPHALT, tint=W, z=-0.13):
        self.top(r, z, layer, tint)

    def lawn(self, r, tint=GRASS):
        self.ground(r, LAWN, tint, -0.12)

    def stalls(self, x0, x1, y0, depth=5.0, line=WHITE):
        n = max(1, int((x1 - x0) / 2.6))
        for k in range(n + 1):
            x = x0 + (x1 - x0) * k / n
            self.top((x - 0.06, x + 0.06, y0, y0 + depth), -0.1, PAINT, line, False)
        return [x0 + (x1 - x0) * (k + 0.5) / n for k in range(n)]

    def stripes(self, r, n, z=-0.1, tint=WHITE, axis="x"):
        x0, x1, y0, y1 = r
        for k in range(n):
            if axis == "x":
                a = x0 + (x1 - x0) * k / n
                self.top((a, a + (x1 - x0) / n / 2, y0, y1), z, PAINT, tint, False)
            else:
                a = y0 + (y1 - y0) * k / n
                self.top((x0, x1, a, a + (y1 - y0) / n / 2), z, PAINT, tint, False)

    def vehicle(self, x, y, kind="car", col=WHITE, along="y", band=None):
        """Véhicule garé, caisse et vitrages ; repère : avant vers +Y ou +X."""
        length, w, h, hood = {"car": (4.3, 1.8, 1.45, 1.1), "van": (5.6, 2.0, 2.4, 0.9), "truck": (8.0, 2.45, 3.1, 0.0), "bus": (11.6, 2.5, 3.1, 0.0)}[kind]
        z = -0.13

        def put(a0, a1, half, z0, z1, tint, top=None):
            r = (x - half, x + half, y + a0, y + a1) if along == "y" else (x + a0, x + a1, y - half, y + half)
            self.box(r, z + z0, z + z1, PAINT, tint, ttint=top or tint, far=False)

        l, b = length / 2, w / 2
        for a in (-l * 0.6, l * 0.62):
            put(a - 0.36, a + 0.36, b + 0.02, 0.0, 0.7, BLACK)
        glass = (0.09, 0.11, 0.13)
        if kind == "car":
            put(-l, l, b, 0.28, 0.85, col)
            put(-l + 0.35, l - hood, b - 0.1, 0.85, 1.35, glass, col)
            put(-l + 0.6, l - hood - 0.4, b - 0.16, 1.35, 1.45, col)
        else:
            put(-l, l - hood, b, 0.35, h, col)
            if hood:
                put(l - hood, l, b - 0.05, 0.35, 1.25, col)
            if kind == "bus":
                put(-l + 0.3, l + 0.03, b + 0.03, 1.2, 2.4, glass)
            else:
                put(l - hood - 1.5, l - hood + 0.03, b + 0.03, 1.3, min(h - 0.5, 2.3), glass)
        if band:
            put(-l - 0.02, l - hood - 1.6 if kind != "car" else l + 0.02, b + 0.035, 0.75 if kind != "car" else 0.5, 1.15 if kind != "car" else 0.7, band)

    def lamp(self, x, y, h=4.5):
        self.cyl(x, y, 0.07, -0.8, h, PAINT, DARK, 5, far=False, cap=False)
        self.box((x - 0.25, x + 0.25, y - 0.25, y + 0.25), h, h + 0.18, LAMP, W, PAINT, DARK, far=False, bottom=True)

    def bench(self, x, y, along="x"):
        a, b = (0.9, 0.25) if along == "x" else (0.25, 0.9)
        self.box((x - a, x + a, y - b, y + b), 0.2, 0.3, CEDAR, (0.8, 0.62, 0.45), far=False)
        for s in (-0.7, 0.7):
            c = (x + s, y) if along == "x" else (x, y + s)
            self.box((c[0] - 0.07, c[0] + 0.07, c[1] - 0.2, c[1] + 0.2), -0.5, 0.2, PAINT, DARK, far=False)

    def flag(self, x, y, col, h=9.0):
        self.cyl(x, y, 0.06, -0.8, h, PAINT, WHITE, 5, far=False, cone=0.2)
        for s in (-1, 1):
            self.poly([(x + 0.06, y, h - 1.4), (x + 2.0, y, h - 1.5), (x + 2.0, y, h - 0.2), (x + 0.06, y, h - 0.1)], PAINT, col, (0, s, 0), False)

    def bed(self, r, h=0.35, edge=CONCRETE):
        """Massif planté dans une bordure."""
        self.box(r, -0.8, h - 0.15, edge, (0.8, 0.79, 0.76), far=False)
        i = (r[0] + 0.2, r[1] - 0.2, r[2] + 0.2, r[3] - 0.2)
        self.box(i, h - 0.2, h + 0.35, LAWN, HEDGE, far=False)

    def trees_row(self, x0, x1, y, n):
        self.trees += [(x0 + (x1 - x0) * (k + 0.5) / n, y) for k in range(n)]

    def wire(self, pts, h=2.0, col=(0.36, 0.38, 0.4), step=3.0):
        """Clôture : poteaux et lisses (ouverte, on voit au travers)."""
        for a, b in zip(pts, pts[1:]):
            a, b = Vector((*a, 0)), Vector((*b, 0))
            n = max(1, round((b - a).length / step))
            for k in range(n + 1):
                p = a.lerp(b, k / n)
                self.box((p.x - 0.05, p.x + 0.05, p.y - 0.05, p.y + 0.05), -0.9, h, PAINT, col, far=False)
            for z in (0.15, h * 0.35, h * 0.68, h - 0.05):
                self.pipe((a.x, a.y, z), (b.x, b.y, z), 0.025, tint=col, n=3)

    def barrier(self, x, y, w=4.0):
        self.box((x - 0.2, x + 0.2, y - 0.2, y + 0.2), -0.8, 0.95, PAINT, YELLOW, far=False)
        for k in range(6):
            self.box((x + 0.2 + w * k / 6, x + 0.2 + w * (k + 1) / 6, y - 0.05, y + 0.05), 0.75, 0.88, PAINT, RED if k % 2 else WHITE, far=False, bottom=True)

    def booth(self, x, y, tint=WHITE):
        r = (x - 1.1, x + 1.1, y - 1.1, y + 1.1)
        self.box(r, -1.0, 2.5, PAINT, tint)
        self.walls((r[0] - 0.02, r[1] + 0.02, r[2] - 0.02, r[3] + 0.02), 0.95, 1.95, PAINT, tint=(0.1, 0.13, 0.15), far=False)
        self.box((x - 1.4, x + 1.4, y - 1.4, y + 1.4), 2.5, 2.7, PAINT, DARK, bottom=True)

    def helipad(self, x, y, r, z, col=(0.24, 0.26, 0.28), mark=YELLOW):
        ring = lambda rad, h, t: self.poly([(x + rad * math.cos(2 * math.pi * k / 20), y + rad * math.sin(2 * math.pi * k / 20), h) for k in range(20)], PAINT, t, (0, 0, 1), False)
        ring(r, z + 0.02, col)
        ring(r * 0.82, z + 0.035, mark)
        ring(r * 0.74, z + 0.05, col)
        for q in ((-0.36, -0.2, -0.4, 0.4), (0.2, 0.36, -0.4, 0.4), (-0.2, 0.2, -0.09, 0.09)):
            self.top((x + r * q[0], x + r * q[1], y + r * q[2], y + r * q[3]), z + 0.065, PAINT, WHITE, False)

    def tank(self, x, y, r, h, tint=(0.86, 0.87, 0.86), dome=0.5, band=None):
        self.lathe(x, y, [(r, -1.0), (r, h), (r * 0.55, h + r * dome * 0.6), (0.0, h + r * dome * 0.75)], PAINT, tint, 20, 8)
        self.cyl(x, y, r + 0.04, h - 0.45, h - 0.25, PAINT, tuple(c * 0.75 for c in tint), 20, far=False, cap=False)
        if band:
            self.cyl(x, y, r + 0.05, h * 0.55, h * 0.75, PAINT, band, 20, far=False, cap=False)
        # Échelle.
        for s in (-0.2, 0.2):
            self.box((x + s - 0.03, x + s + 0.03, y + r + 0.05, y + r + 0.11), -0.5, h + 0.4, PAINT, DARK, far=False)

    def stack(self, x, y, r, h, bands=3, tint=(0.82, 0.81, 0.79), base=None):
        """Cheminée effilée, anneaux rouges et blancs en tête, balises."""
        self.lathe(x, y, [(r * 1.35 if base is None else base, -1.0), (r, h * 0.45), (r * 0.8, h), (r * 0.86, h + 0.4)], CONCRETE, tint, 16, 6)
        for k in range(bands):
            z = h - 1.0 - 3.4 * (k + 1)
            rr = r * (0.8 + 0.2 * (h - z) / (h * 0.55)) + 0.05
            self.lathe(x, y, [(rr + 0.03, z), (rr, z + 1.9)], PAINT, RED, 16, 5, False)
        for a in range(3):
            self.box((x + r * 0.95 * math.cos(a * 2.1) - 0.14, x + r * 0.95 * math.cos(a * 2.1) + 0.14, y + r * 0.95 * math.sin(a * 2.1) - 0.14, y + r * 0.95 * math.sin(a * 2.1) + 0.14), h - 0.8, h - 0.4, LAMP, RED, far=False)

    def cooling(self, x, y, r, h):
        """Tour aéroréfrigérante hyperbolique sur piles inclinées."""
        prof = []
        for k in range(11):
            t = k / 10
            waist = 0.62
            prof.append((r * math.sqrt(waist ** 2 + (1 - waist ** 2) * ((t - 0.72) / 0.72) ** 2), h * (0.09 + 0.91 * t)))
        self.lathe(x, y, prof, PLASTER, (0.9, 0.89, 0.86), 32, 8, False)
        # Intérieur visible d'en haut.
        rt = prof[-1][0]
        for count, far in ((32, False), (10, "only")):
            self.poly([(x + rt * 0.99 * math.cos(2 * math.pi * k / count), y + rt * 0.99 * math.sin(2 * math.pi * k / count), h - 1.2) for k in range(count)], PAINT, (0.3, 0.31, 0.32), (0, 0, 1), far)
        n = 20
        r0 = prof[0][0]
        for k in range(n):
            a, b, c = (2 * math.pi * (k + s) / n for s in (0, 0.5, 1))
            top = (x + r0 * math.cos(b), y + r0 * math.sin(b), h * 0.09)
            for q in (a, c):
                self.pipe((x + r0 * 1.06 * math.cos(q), y + r0 * 1.06 * math.sin(q), -0.6), top, 0.28, CONCRETE, (0.8, 0.79, 0.77), 4)
        self.lathe(x, y, [(r0 * 0.9, -1.0), (r0 * 0.9, h * 0.09)], PAINT, (0.16, 0.18, 0.2), 20, 8, False)

    def transformer(self, x, y, s=1.0):
        self.box((x - 1.4 * s, x + 1.4 * s, y - 1.0 * s, y + 1.0 * s), -0.8, 2.4 * s, PAINT, (0.5, 0.55, 0.52))
        for k in range(6):
            xx = x - 1.3 * s + 0.5 * s * k
            self.box((xx, xx + 0.15, y + 1.0 * s, y + 1.5 * s), 0.2, 2.1 * s, PAINT, (0.44, 0.49, 0.46), far=False)
        for k in (-1, 0, 1):
            self.lathe(x + k * 0.8 * s, y, [(0.16, 2.4 * s), (0.22, 2.7 * s), (0.12, 2.9 * s), (0.2, 3.2 * s), (0.06, 3.7 * s)], PAINT, (0.45, 0.26, 0.18), 8, 0)
        self.box((x - 1.8 * s, x + 1.8 * s, y - 1.4 * s, y + 1.9 * s), -1.0, 0.1, CONCRETE, W, far=False)

    def gantry(self, x0, x1, y, h=8.0, insulators=3):
        """Portique de ligne haute tension."""
        for x in (x0, x1):
            self.lattice(x, y, 1.0, 0.5, -0.6, h, 5, (0.62, 0.64, 0.66), 0.06)
        for dy in (-0.25, 0.25):
            self.pipe((x0, y + dy, h), (x1, y + dy, h), 0.07, tint=(0.62, 0.64, 0.66), n=4, far=dy > 0)
        for k in range(insulators):
            x = x0 + (x1 - x0) * (k + 1) / (insulators + 1)
            self.lathe(x, y, [(0.06, h - 1.6), (0.18, h - 1.4), (0.08, h - 1.0), (0.18, h - 0.7), (0.06, h - 0.2)], PAINT, (0.45, 0.26, 0.18), 6, 0, False)

    def basin(self, x, y, r, h=1.2, bridge=True, tint=WATER):
        """Bassin circulaire à pont racleur."""
        self.lathe(x, y, [(r, -1.0), (r, h)], CONCRETE, (0.82, 0.81, 0.78), 24, 8, False)
        for count, far in ((24, False), (8, "only")):
            pts = [(math.cos(2 * math.pi * k / count), math.sin(2 * math.pi * k / count)) for k in range(count)]
            self.poly([(x + (r - 0.35) * a, y + (r - 0.35) * b, h - 0.25) for a, b in pts], PAINT, tint, (0, 0, 1), far)
            for p, q in zip(pts, pts[1:] + pts[:1]):
                self.poly([(x + r * p[0], y + r * p[1], h), (x + r * q[0], y + r * q[1], h), (x + (r - 0.35) * q[0], y + (r - 0.35) * q[1], h), (x + (r - 0.35) * p[0], y + (r - 0.35) * p[1], h)], CONCRETE, (0.86, 0.85, 0.82), (0, 0, 1), far)
        if bridge:
            self.box((x - 0.5, x + r, y - 0.4, y + 0.4), h + 0.15, h + 0.35, PAINT, STEEL, far=False, bottom=True)
            for s in (-0.4, 0.4):
                self.pipe((x - 0.5, y + s, h + 1.2), (x + r, y + s, h + 1.2), 0.04, tint=YELLOW, n=3)
            self.cyl(x, y, 0.6, 0, h + 0.4, CONCRETE, W, 10, far=False)

    def court(self, r, col, line=WHITE):
        x0, x1, y0, y1 = r
        self.ground(r, PAINT, col, -0.11)
        e = 0.06
        for q in ((x0, x1, y0, y0 + 2 * e), (x0, x1, y1 - 2 * e, y1), (x0, x0 + 2 * e, y0, y1), (x1 - 2 * e, x1, y0, y1)):
            i = (q[0] + 0.5 * (q[0] == x0) - 0.5 * (q[0] > x1 - 1), q[1] - 0.5 * (q[1] == x1) + 0.5 * (q[1] < x0 + 1), q[2] + 0.5 * (q[2] == y0) - 0.5 * (q[2] > y1 - 1), q[3] - 0.5 * (q[3] == y1) + 0.5 * (q[3] < y0 + 1))
            self.top(i, -0.09, PAINT, line, False)


def service(kind, w, d, ground="p"):
    m = Service(f"service.{kind}.{w}.{d}.{ground}")
    cat.MODELS.append(m)
    return m, CELL * w / 2, -CELL * d
