"""Bateaux de CityMayor (Blender, sans interface), modélisés ici.

    blender -b --factory-startup --python tools/blender/make_boats.py -- crates/render/assets/boats

Produit (glTF binaire, couleur par sommet, sans texture, comme les engins
de chantier de `make_site_props.py`) :
  ferry.glb           bateau-bus des lignes de ferry (34 m) : coque blanche à
                      bandeau bleu, salon vitré, pont supérieur ouvert,
                      timonerie, gilets et bouées
  navire.glb          navire vers l'extérieur (92 m) : coque sombre, quatre
                      ponts de superstructure en gradins, passerelle,
                      cheminée, canots de sauvetage
  voilier.glb         voilier de plaisance au mouillage (10 m) : voile
                      ferlée sous son taud bleu
  voilier_voiles.glb  le même, grand-voile et foc hissés
  vedette.glb         bateau à moteur (8 m) : pare-brise, bâche, moteur
                      hors-bord

Mètres, Z vers le haut (Y une fois en glTF), avant vers +X, origine au
milieu du bateau à la ligne de flottaison (z = 0) : ce qui est sous l'eau
est caché par le plan d'eau. Déterministe.
"""

import math
import os
import sys

import bmesh
import bpy
from mathutils import Vector

ARGS = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT_DIR = os.path.abspath(ARGS[0] if ARGS else "boats")

WHITE = (0.92, 0.92, 0.9)
CREAM = (0.88, 0.86, 0.8)
NAVY = (0.08, 0.14, 0.3)
BLUE = (0.12, 0.32, 0.62)
RED = (0.62, 0.12, 0.1)
ANTIFOUL = (0.45, 0.1, 0.08)
GLASS = (0.1, 0.15, 0.2)
DARK = (0.12, 0.12, 0.13)
STEEL = (0.5, 0.52, 0.54)
TEAK = (0.55, 0.38, 0.22)
DECK = (0.62, 0.6, 0.56)
ORANGE = (0.95, 0.45, 0.08)
YELLOW = (0.95, 0.75, 0.1)
SAIL = (0.95, 0.94, 0.9)


class Prop:
    """Maillage à couleur par sommet et normales plates."""

    def __init__(self):
        self.bm = bmesh.new()
        self.color = self.bm.verts.layers.float_color.new("Col")

    def quad(self, pts, color):
        verts = []
        for p in pts:
            v = self.bm.verts.new(Vector(p))
            v[self.color] = (*color, 1.0)
            verts.append(v)
        self.bm.faces.new(verts)

    def box(self, x0, x1, y0, y1, z0, z1, color, top=None, bottom=False):
        c = color
        self.quad([(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)], top or c)
        if bottom:
            self.quad([(x0, y1, z0), (x1, y1, z0), (x1, y0, z0), (x0, y0, z0)], c)
        self.quad([(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)], c)
        self.quad([(x1, y1, z0), (x0, y1, z0), (x0, y1, z1), (x1, y1, z1)], c)
        self.quad([(x0, y1, z0), (x0, y0, z0), (x0, y0, z1), (x0, y1, z1)], c)
        self.quad([(x1, y0, z0), (x1, y1, z0), (x1, y1, z1), (x1, y0, z1)], c)

    def strut(self, a, b, r, color, n=4):
        """Barre de `a` à `b`, section à `n` côtés de rayon `r` (bouts ouverts)."""
        a, b = Vector(a), Vector(b)
        axis = (b - a).normalized()
        helper = Vector((0, 0, 1)) if abs(axis.z) < 0.9 else Vector((1, 0, 0))
        u = axis.cross(helper).normalized() * r
        w = axis.cross(u).normalized() * r
        ring = [u * math.cos(2 * math.pi * k / n) + w * math.sin(2 * math.pi * k / n) for k in range(n)]
        for k in range(n):
            c0, c1 = ring[k], ring[(k + 1) % n]
            self.quad([a + c0, b + c0, b + c1, a + c1], color)

    def cyl(self, x, y, z0, z1, r, color, n=8, cap=True):
        ring = [(x + r * math.cos(2 * math.pi * k / n), y + r * math.sin(2 * math.pi * k / n)) for k in range(n)]
        for k in range(n):
            (ax, ay), (bx, by) = ring[k], ring[(k + 1) % n]
            self.quad([(ax, ay, z0), (bx, by, z0), (bx, by, z1), (ax, ay, z1)], color)
        if cap:
            self.poly([(px, py, z1) for px, py in ring], color)

    def poly(self, pts, color):
        verts = []
        for p in pts:
            v = self.bm.verts.new(Vector(p))
            v[self.color] = (*color, 1.0)
            verts.append(v)
        self.bm.faces.new(verts)

    def tri(self, a, b, c, color, both=True):
        self.poly([a, b, c], color)
        if both:
            self.poly([c, b, a], color)

    def to_object(self, name):
        mesh = bpy.data.meshes.new(name)
        bmesh.ops.recalc_face_normals(self.bm, faces=self.bm.faces)
        self.bm.to_mesh(mesh)
        mesh.update()
        obj = bpy.data.objects.new(name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        return obj


def hull(p, length, beam, freeboard, draft, bands, deck=DECK, bow=0.32, stern=0.9, n=14):
    """Coque : sections de l'arrière (x = -L/2) à l'étrave (x = +L/2).

    `bands` : [(z, couleur)] du bas vers le haut ; chaque bande peint le
    bordé jusqu'à sa hauteur. `bow` : part de la longueur effilée vers
    l'étrave ; `stern` : largeur relative du tableau arrière."""
    half = length / 2

    def width(t):
        # t : 0 à l'arrière, 1 à l'étrave.
        if t > 1 - bow:
            k = (t - (1 - bow)) / bow
            return beam / 2 * math.sqrt(max(0.0, 1 - k * k))
        if t < 0.15:
            return beam / 2 * (stern + (1 - stern) * t / 0.15)
        return beam / 2

    stations = [(-half + length * k / n, width(k / n)) for k in range(n + 1)]
    # Fond : la largeur se resserre vers la quille.
    levels = [-draft] + [z for z, _ in bands]
    colors = [c for _, c in bands]
    sheer = lambda t: freeboard + 0.5 * max(0.0, (t - 0.6) / 0.4) ** 2 * freeboard

    def at(i, z, side):
        x, w = stations[i]
        t = i / n
        top = sheer(t)
        zz = min(z, top) if z > 0 else z
        # Sous l'eau, le bordé rentre vers la quille.
        shrink = 0.55 + 0.45 * (1 - max(0.0, -zz) / draft) if zz < 0 else 1.0
        return (x, side * w * shrink, zz if z <= freeboard else top)

    for side in (-1, 1):
        for i in range(n):
            for b in range(len(colors)):
                z0, z1 = levels[b], levels[b + 1]
                pts = [at(i, z0, side), at(i + 1, z0, side), at(i + 1, z1, side), at(i, z1, side)]
                if side < 0:
                    pts = pts[::-1]
                p.quad(pts, colors[b])
    # Pont, tableau arrière.
    for i in range(n):
        a, b = at(i, freeboard * 2, -1), at(i + 1, freeboard * 2, -1)
        c, d = at(i + 1, freeboard * 2, 1), at(i, freeboard * 2, 1)
        p.quad([a, b, c, d], deck)
    for b in range(len(colors)):
        z0, z1 = levels[b], levels[b + 1]
        p.quad([at(0, z0, 1), at(0, z0, -1), at(0, z1, -1), at(0, z1, 1)], colors[b])
    return lambda x: width((x + half) / length)


def rail(p, x0, x1, half, z, color=STEEL, step=1.5):
    """Garde-corps des deux bords, de x0 à x1, à la hauteur de pont z."""
    for side in (-1, 1):
        y = side * half
        p.strut((x0, y, z + 1.0), (x1, y, z + 1.0), 0.03, color)
        p.strut((x0, y, z + 0.5), (x1, y, z + 0.5), 0.02, color)
        k = 0
        while x0 + k * step <= x1:
            x = x0 + k * step
            p.strut((x, y, z), (x, y, z + 1.0), 0.025, color)
            k += 1


def windows(p, x0, x1, side_y, z0, z1, pane=1.4, gap=0.25, color=GLASS):
    """Bandeau de vitres d'un bord (`side_y` signé : bord à ± y)."""
    s = 1 if side_y > 0 else -1
    x = x0
    while x + pane <= x1 + 1e-6:
        p.quad([(x, side_y + 0.02 * s, z0), (x + pane, side_y + 0.02 * s, z0), (x + pane, side_y + 0.02 * s, z1), (x, side_y + 0.02 * s, z1)][::s], color)
        x += pane + gap


def buoy(p, x, y, z, along_y=True):
    p.cyl(x, y, z - 0.35, z + 0.35, 0.36, ORANGE, n=8)


def make_ferry():
    p = Prop()
    length, beam, fb = 34.0, 8.6, 1.6
    hull(p, length, beam, fb, 1.4, [(0.25, ANTIFOUL), (0.9, NAVY), (fb, WHITE)], deck=DECK, bow=0.3, stern=0.85)
    hw = beam / 2 - 0.35
    # Salon principal vitré.
    x0, x1 = -12.0, 10.0
    p.box(x0, x1, -hw, hw, fb, fb + 2.6, WHITE, top=CREAM)
    for s in (-1, 1):
        windows(p, x0 + 0.8, x1 - 0.8, s * hw, fb + 0.9, fb + 2.2)
        p.box(x0, x1, s * hw - 0.02 * s if s > 0 else -hw - 0.04, s * hw + 0.04 if s > 0 else -hw + 0.02, fb + 0.25, fb + 0.45, BLUE)
    p.box(x1 - 0.02, x1 + 0.04, -hw + 0.6, hw - 0.6, fb + 0.9, fb + 2.2, GLASS)
    p.box(x0 - 0.04, x0 + 0.02, -hw + 0.6, hw - 0.6, fb + 0.9, fb + 2.2, GLASS)
    # Portes latérales (embarquement au milieu).
    for s in (-1, 1):
        p.box(-1.0, 1.0, s * hw - 0.06, s * hw + 0.06, fb, fb + 2.1, BLUE)
    # Pont supérieur ouvert : garde-corps, bancs, timonerie à l'avant.
    top = fb + 2.6
    rail(p, x0 + 0.3, x1 - 0.3, hw - 0.15, top)
    for k in range(6):
        bx = x0 + 2.0 + k * 2.4
        if bx > x1 - 6.5:
            break
        for s in (-1, 1):
            p.box(bx - 0.9, bx + 0.9, s * 1.6 - 0.3, s * 1.6 + 0.3, top, top + 0.45, BLUE)
    w0, w1 = x1 - 5.0, x1 - 1.0
    p.box(w0, w1, -2.0, 2.0, top, top + 2.3, WHITE, top=CREAM)
    p.box(w1 - 0.02, w1 + 0.03, -1.8, 1.8, top + 1.1, top + 2.0, GLASS)
    for s in (-1, 1):
        p.box(w0 + 0.4, w1 - 0.3, s * 2.0 - 0.02, s * 2.0 + 0.02, top + 1.1, top + 2.0, GLASS)
    p.box(w0 - 0.2, w1 + 0.4, -2.2, 2.2, top + 2.3, top + 2.45, BLUE)
    # Mât à feux et antenne.
    p.strut((w0 + 1.5, 0, top + 2.45), (w0 + 1.5, 0, top + 4.6), 0.07, WHITE)
    p.strut((w0 + 1.2, -0.6, top + 4.0), (w0 + 1.2, 0.6, top + 4.0), 0.04, WHITE)
    # Bouées et radeaux de survie.
    for s in (-1, 1):
        for bx in (x0 + 1.5, x1 - 2.5):
            p.cyl(bx, s * (hw + 0.1), fb + 1.6, fb + 1.62, 0.3, ORANGE, n=8)
        p.cyl(x0 - 1.4, s * 2.6, fb, fb + 0.9, 0.55, WHITE, n=8)
    # Plage arrière et bittes d'amarrage.
    for bx in (-length / 2 + 1.2, length / 2 - 2.5):
        for s in (-1, 1):
            p.cyl(bx, s * (beam / 2 - 0.8), fb, fb + 0.5, 0.15, DARK, n=6)
    return p


def make_ship():
    p = Prop()
    length, beam, fb = 92.0, 16.0, 6.0
    hull(p, length, beam, fb, 4.5, [(0.8, ANTIFOUL), (fb - 0.6, NAVY), (fb, WHITE)], deck=DECK, bow=0.28, stern=0.92, n=18)
    hw = beam / 2 - 0.6
    # Superstructure en gradins, de l'arrière vers l'avant.
    decks = [(-36.0, 24.0, hw), (-30.0, 21.0, hw - 0.4), (-22.0, 18.0, hw - 0.8), (-8.0, 15.0, hw - 1.6)]
    z = fb
    for k, (a, b, w) in enumerate(decks):
        h = 2.8
        p.box(a, b, -w, w, z, z + h, WHITE, top=DECK)
        for s in (-1, 1):
            windows(p, a + 1.0, b - 1.0, s * w, z + 1.0, z + 2.1, pane=1.6, gap=0.5)
        p.box(b - 0.02, b + 0.04, -w + 1, w - 1, z + 1.0, z + 2.1, GLASS)
        rail(p, a + 0.5, b - 0.5, w + 0.3, z, color=WHITE, step=2.5) if k == 0 else None
        z += h
    # Passerelle et ailerons.
    bz = z
    p.box(8.0, 15.0, -hw - 1.2, hw + 1.2, bz, bz + 2.6, WHITE, top=CREAM)
    p.box(15.0, 15.06, -hw, hw, bz + 1.0, bz + 2.2, GLASS)
    for s in (-1, 1):
        p.box(8.5, 14.5, s * (hw + 1.2) - 0.03, s * (hw + 1.2) + 0.03, bz + 1.0, bz + 2.2, GLASS)
    # Cheminée à bandeau, mât radar.
    fx = -18.0
    p.box(fx - 3.0, fx + 3.0, -2.2, 2.2, z, z + 6.0, WHITE)
    p.box(fx - 3.02, fx + 3.02, -2.22, 2.22, z + 3.0, z + 4.4, BLUE)
    p.box(fx - 2.6, fx + 2.6, -1.8, 1.8, z + 6.0, z + 6.6, DARK)
    p.strut((10.0, 0, bz + 2.6), (10.0, 0, bz + 9.0), 0.18, WHITE, n=6)
    p.box(9.0, 11.0, -0.15, 0.15, bz + 7.2, bz + 7.5, DARK)
    # Canots de sauvetage sur bossoirs, des deux bords.
    for s in (-1, 1):
        for k in range(4):
            cx = -28.0 + k * 9.0
            y = s * (hw + 0.2)
            p.box(cx - 3.2, cx + 3.2, y - 1.1, y + 1.1, fb + 4.2, fb + 5.6, ORANGE, top=ORANGE)
            for dx in (-2.6, 2.6):
                p.strut((cx + dx, s * (hw - 0.8), fb + 2.8), (cx + dx, y, fb + 6.0), 0.08, STEEL)
    # Gaillard d'avant : guindeaux, mât de beaupré.
    for s in (-1, 1):
        p.cyl(36.0, s * 2.2, fb, fb + 0.8, 0.6, DARK, n=8)
    p.strut((40.0, 0, fb + 1.0), (40.0, 0, fb + 8.0), 0.1, WHITE)
    # Porte-voitures arrière.
    p.box(-length / 2 + 0.2, -length / 2 + 0.6, -5.0, 5.0, 0.8, fb - 0.4, DARK)
    return p


def sailboat_hull(p):
    length, beam, fb = 10.0, 3.3, 0.9
    hull(p, length, beam, fb, 0.5, [(0.1, ANTIFOUL), (0.2, NAVY), (fb, WHITE)], deck=TEAK, bow=0.38, stern=0.78, n=12)
    # Rouf et hublots.
    p.box(-1.2, 2.2, -1.0, 1.0, fb, fb + 0.65, WHITE, top=CREAM)
    for s in (-1, 1):
        for hx in (-0.5, 0.6, 1.6):
            p.box(hx - 0.3, hx + 0.3, s * 1.0 - 0.02, s * 1.0 + 0.02, fb + 0.25, fb + 0.45, GLASS)
    # Cockpit et barre, balcons.
    p.box(-4.0, -1.4, -0.9, 0.9, fb - 0.35, fb + 0.02, TEAK)
    p.strut((-4.6, 0, fb + 0.1), (-3.2, 0, fb + 0.6), 0.04, STEEL)
    for s in (-1, 1):
        p.strut((-4.8, s * 1.3, fb + 0.65), (-3.0, s * 1.5, fb + 0.65), 0.025, STEEL)
        p.strut((3.5, s * 0.9, fb + 0.65), (4.8, s * 0.15, fb + 0.65), 0.025, STEEL)
    # Mât, haubans, étai.
    mast = (1.0, 0.0)
    top = fb + 12.5
    p.strut((mast[0], 0, fb + 0.6), (mast[0], 0, top), 0.08, STEEL, n=6)
    for s in (-1, 1):
        p.strut((mast[0], 0, top - 1.0), (mast[0] - 0.4, s * 1.55, fb + 0.1), 0.012, DARK, n=3)
    p.strut((mast[0], 0, top - 0.5), (4.9, 0, fb + 0.3), 0.012, DARK, n=3)
    p.strut((mast[0], 0, top - 0.5), (-4.9, 0, fb + 0.4), 0.012, DARK, n=3)
    return fb, mast, top


def make_sailboat():
    p = Prop()
    fb, mast, top = sailboat_hull(p)
    # Bôme et voile ferlée sous son taud bleu ; foc enroulé sur l'étai.
    p.strut((mast[0], 0, fb + 1.6), (-3.6, 0, fb + 1.6), 0.07, STEEL, n=6)
    p.box(-3.4, mast[0] - 0.2, -0.22, 0.22, fb + 1.65, fb + 2.0, BLUE)
    p.strut((mast[0] + 0.3, 0, top - 1.2), (4.6, 0, fb + 0.5), 0.09, SAIL, n=6)
    return p


def make_sailboat_sailing():
    p = Prop()
    fb, mast, top = sailboat_hull(p)
    # Grande-voile bordée sur tribord, foc au vent.
    boom = (-3.6, 0.9, fb + 1.6)
    p.strut((mast[0], 0, fb + 1.6), boom, 0.07, STEEL, n=6)
    p.tri((mast[0], 0, fb + 1.7), (mast[0], 0, top - 0.3), boom, SAIL)
    p.tri((mast[0] + 0.1, 0, top - 1.2), (4.6, 0, fb + 0.5), (0.8, 1.1, fb + 0.9), SAIL)
    return p


def make_motorboat():
    p = Prop()
    length, beam, fb = 8.0, 2.8, 0.85
    hull(p, length, beam, fb, 0.45, [(0.1, ANTIFOUL), (0.3, BLUE), (fb, WHITE)], deck=CREAM, bow=0.42, stern=0.95, n=12)
    # Console, pare-brise, bâche et banquettes.
    p.box(-0.6, 1.4, -1.0, 1.0, fb, fb + 0.9, WHITE, top=CREAM)
    p.poly([(1.4, -1.0, fb + 0.9), (1.4, 1.0, fb + 0.9), (0.9, 1.0, fb + 1.5), (0.9, -1.0, fb + 1.5)], GLASS)
    p.poly([(0.9, -1.0, fb + 1.5), (0.9, 1.0, fb + 1.5), (1.4, 1.0, fb + 0.9), (1.4, -1.0, fb + 0.9)], GLASS)
    p.box(-2.8, -0.6, -1.05, 1.05, fb + 1.6, fb + 1.7, BLUE)
    for x in (-2.7, -0.7):
        for s in (-1, 1):
            p.strut((x, s * 1.0, fb), (x, s * 1.0, fb + 1.6), 0.025, STEEL)
    p.box(-3.6, -2.4, -1.1, 1.1, fb - 0.2, fb + 0.35, CREAM)
    # Moteur hors-bord.
    p.box(-4.35, -3.95, -0.3, 0.3, fb - 0.6, fb + 0.6, DARK)
    p.box(-4.3, -4.0, -0.08, 0.08, -0.4, fb - 0.6, DARK)
    return p


def export(obj, path):
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=True, export_yup=True,
        export_normals=True, export_vertex_color="ACTIVE", export_materials="NONE", export_texcoords=False,
    )


def main():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    os.makedirs(OUT_DIR, exist_ok=True)
    for name, builder in (
        ("ferry", make_ferry),
        ("navire", make_ship),
        ("voilier", make_sailboat),
        ("voilier_voiles", make_sailboat_sailing),
        ("vedette", make_motorboat),
    ):
        obj = builder().to_object(name)
        export(obj, os.path.join(OUT_DIR, f"{name}.glb"))
        print("objet", name, len(obj.data.polygons), "faces")


main()
