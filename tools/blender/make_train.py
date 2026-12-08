"""Trains de CityMayor (Blender, sans interface), modélisés ici.

    blender -b --factory-startup --python tools/blender/make_train.py -- \\
        crates/render/assets/vehicles

Trois caisses, au format des autres véhicules (`make_vehicles.py`) :
  train.glb / .jpg / _masque.jpg           tête d'automotrice de ville
  train_milieu.glb / .jpg / _masque.jpg    voiture du milieu (les deux trains)
  intercite.glb / .jpg / _masque.jpg       motrice profilée des trains de
                                           l'extérieur
La caisse de queue est la caisse de tête retournée (le jeu la pose à
l'envers) ; les caisses sont symétriques autour de leur milieu, qui est
aussi le milieu de l'empattement. Deux bogies de deux essieux par caisse.

Nœuds `lodN_corps` et `lodN_roue_K` (translation = moyeu), trois niveaux de
détail. Textures : un atlas de teintes unies (tuiles de 128 px) ; le masque
donne R = peinture (bandeau et face avant, à la couleur de la ligne ou de
la livrée), G = rugosité, B = vitre (0,5) ou optique (1), en valeurs
linéaires.

Mètres, Z vers le haut, avant vers -Y (+Z une fois en glTF), sol à z = 0
(dessus du rail).
"""

import os
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector

ARGS = sys.argv[sys.argv.index("--") + 1:]
OUT = os.path.abspath(ARGS[0])
SIZE = 1024
TILE = 128

# Teintes (sRGB) et masque (peinture, rugosité, vitre/optique) par tuile.
WHITE, PAINT, GLASS, DARK, LIGHT, RED, GREY, DOOR, BELLOWS, WHEEL = range(10)
TILES = {
    WHITE: ((0.88, 0.89, 0.90), (0.0, 0.35, 0.0)),
    PAINT: ((0.93, 0.93, 0.93), (1.0, 0.3, 0.0)),
    GLASS: ((0.05, 0.07, 0.09), (0.0, 0.06, 0.5)),
    DARK: ((0.08, 0.08, 0.09), (0.0, 0.85, 0.0)),
    LIGHT: ((0.97, 0.96, 0.9), (0.0, 0.15, 1.0)),
    RED: ((0.62, 0.05, 0.04), (0.0, 0.3, 0.0)),
    GREY: ((0.45, 0.46, 0.48), (0.0, 0.5, 0.0)),
    DOOR: ((0.10, 0.12, 0.14), (0.0, 0.1, 0.5)),
    BELLOWS: ((0.13, 0.13, 0.14), (0.0, 0.95, 0.0)),
    WHEEL: ((0.12, 0.12, 0.12), (0.0, 0.7, 0.0)),
}

# Profil de la caisse (x, z), de bas en haut côté gauche, puis le toit et le
# côté droit en redescendant ; bandes entre deux points consécutifs.
PROFILE = [(-1.30, 0.55), (-1.45, 1.05), (-1.45, 1.35), (-1.42, 2.80), (-1.30, 3.55), (-0.85, 3.95),
           (0.85, 3.95), (1.30, 3.55), (1.42, 2.80), (1.45, 1.35), (1.45, 1.05), (1.30, 0.55)]
# Rôle des bandes du côté gauche (0 à 4) ; le toit (5) ; la droite en miroir.
SIDE = ["low", "stripe", "window", "upper", "shoulder"]
# Demi-longueurs des caisses, milieu des bogies, demi-écart des essieux.
HEAD_HALF, MIDDLE_HALF = 11.0, 10.5
BOGIE, AXLES = 7.6, 1.25
WHEEL_R, WHEEL_X, WHEEL_W = 0.45, 0.72, 0.12
# Hauteur du fil de contact (le jeu y tend la caténaire : `railway.rs`).
WIRE_Z = 6.2
# Portes de chaque flanc (milieu de la baie, m) : tête, voiture du milieu,
# milieu de l'intercité ; pantographe sur le toit (pas pour le métro, qui
# prend le courant au troisième rail).
HEAD_DOORS, MIDDLE_DOORS, INTERCITY_MIDDLE_DOORS = [-6.0, 4.5], [-5.8, 4.5], [-8.6, 7.3]
PANTOGRAPH = True


def tile_uv(tile):
    col, row = tile % 8, tile // 8
    return ((col + 0.5) * TILE / SIZE, 1.0 - (row + 0.5) * TILE / SIZE)


class Mesh:
    def __init__(self):
        self.bm = bmesh.new()
        self.uv = self.bm.loops.layers.uv.new("UVMap")

    def face(self, points, tile):
        verts = [self.bm.verts.new(p) for p in points]
        f = self.bm.faces.new(verts)
        u = tile_uv(tile)
        for loop in f.loops:
            loop[self.uv].uv = u
        return f

    def box(self, x0, x1, y0, y1, z0, z1, tile, skip=()):
        c = [(x, y, z) for z in (z0, z1) for y in (y0, y1) for x in (x0, x1)]
        quads = {
            "bottom": (0, 1, 3, 2), "top": (4, 6, 7, 5), "front": (0, 4, 5, 1),
            "back": (2, 3, 7, 6), "left": (0, 2, 6, 4), "right": (1, 5, 7, 3),
        }
        for name, q in quads.items():
            if name not in skip:
                self.face([c[i] for i in q], tile)

    def beam(self, p, q, thick, tile):
        """Barre de section carrée de `p` à `q`."""
        p, q = Vector(p), Vector(q)
        d = (q - p).normalized()
        side = d.cross(Vector((1, 0, 0)))
        if side.length < 1e-3:
            side = d.cross(Vector((0, 1, 0)))
        side.normalize()
        up = d.cross(side).normalized()
        h = thick * 0.5
        ring = lambda c: [c + side * sx * h + up * sy * h for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        a, b = ring(p), ring(q)
        for i in range(4):
            j = (i + 1) % 4
            self.face([a[i], a[j], b[j], b[i]], tile)
        self.face(list(reversed(a)), tile)
        self.face(b, tile)

    def object(self, name):
        bmesh.ops.remove_doubles(self.bm, verts=self.bm.verts, dist=1e-5)
        bmesh.ops.recalc_face_normals(self.bm, faces=self.bm.faces)
        me = bpy.data.meshes.new(name)
        self.bm.to_mesh(me)
        self.bm.free()
        o = bpy.data.objects.new(name, me)
        bpy.context.scene.collection.objects.link(o)
        return o


def ring(y, sx=1.0, zs=1.0):
    """Profil à l'abscisse `y`, rétréci (nez) : `sx` en largeur, `zs` au-dessus
    de la ceinture."""
    out = []
    for x, z in PROFILE:
        zz = z if z <= 1.0 else 1.0 + (z - 1.0) * zs
        out.append((x * sx, y, zz))
    return out


def side_pattern(y0, y1, doors, lod):
    """Intervalles le long du flanc : (début, fin, genre) avec genre
    `window`, `pillar` ou `door`."""
    out, y = [], y0
    pillar = 0.16 if lod == 0 else 0.0
    window = 1.25 if lod == 0 else 2.6
    while y < y1 - 1e-3:
        door = next((d for d in doors if y <= d < y + window + pillar), None)
        if door is not None:
            if door - y > 0.05:
                out.append((y, door, "window" if pillar == 0.0 else "pillar"))
            out.append((door, min(door + 1.3, y1), "door"))
            y = min(door + 1.3, y1)
            if pillar:
                out.append((y, min(y + pillar, y1), "pillar"))
                y = min(y + pillar, y1)
            continue
        if pillar:
            out.append((y, min(y + pillar, y1), "pillar"))
            y = min(y + pillar, y1)
        out.append((y, min(y + window, y1), "window"))
        y = min(y + window, y1)
    return out


LIVERY = False


def band_tile(band, kind, nose=False):
    role = SIDE[band] if band < 5 else ("roof" if band == 5 else SIDE[10 - band])
    if band == 11:
        return DARK
    if nose:
        return {"low": PAINT, "stripe": PAINT, "window": GLASS, "upper": GLASS, "shoulder": PAINT, "roof": GREY if LIVERY else WHITE}[role]
    if kind == "door" and role in ("low", "stripe", "window"):
        return DOOR
    if role == "window":
        return GLASS if kind == "window" else WHITE
    if role == "stripe" or (LIVERY and role == "low"):
        return PAINT
    if role == "roof" and LIVERY:
        return GREY
    return WHITE


def loft(m, stations):
    """Caisse : anneaux successifs `(anneau, genre, nez)` ; bandes entre deux
    anneaux selon le genre de l'intervalle."""
    n = len(PROFILE)
    for (a, kind, nose), (b, _, _) in zip(stations, stations[1:]):
        for k in range(n):
            j = (k + 1) % n
            m.face([a[k], a[j], b[j], b[k]], band_tile(k, kind, nose))


def cap(m, r, front, tiles):
    """Face d'about en bandes horizontales (gauche k, droite n-1-k) ; la
    dernière monte jusqu'au toit."""
    n = len(PROFILE)
    for k in range(5):
        l0, l1, r0, r1 = r[k], r[k + 1], r[n - 1 - k], r[n - 2 - k]
        quad = [l0, r0, r1, l1] if front else [l0, l1, r1, r0]
        m.face(quad, tiles[k])


def bellows(m, y, outward):
    """Soufflet d'intercirculation, au bout d'une caisse."""
    r0 = ring(y, 0.86, 0.86)
    r1 = ring(y + outward * 0.16, 0.86, 0.86)
    stations = [(r0, "pillar", False), (r1, "pillar", False)] if outward > 0 else [(r1, "pillar", False), (r0, "pillar", False)]
    n = len(PROFILE)
    for (a, _, _), (b, _, _) in zip(stations, stations[1:]):
        for k in range(n):
            j = (k + 1) % n
            m.face([a[k], a[j], b[j], b[k]], BELLOWS)
    cap(m, r1, outward < 0, [BELLOWS] * 5)
    cap(m, ring(y), outward < 0, [DARK] * 5)


def bogie(m, y, lod):
    m.box(-0.6, 0.6, y - 1.6, y + 1.6, 0.25, 0.62, DARK, skip=("top",))
    if lod == 0:
        m.box(-1.0, 1.0, y - 1.8, y + 1.8, 0.42, 0.56, DARK, skip=("top",))
        for s in (-1, 1):
            m.box(s * 0.95, s * 1.15, y - 0.5, y + 0.5, 0.35, 0.6, GREY)


def pantograph(m, y, lod):
    roof = PROFILE[5][1]
    m.box(-0.6, 0.6, y - 0.55, y + 0.55, roof, roof + 0.14, GREY)
    if lod > 0:
        return
    base, knee, head = (0.0, y - 0.45, roof + 0.14), (0.0, y + 0.35, roof + 1.15), (0.0, y - 0.15, WIRE_Z - 0.05)
    for x in (-0.25, 0.25):
        m.beam((x, base[1], base[2]), (x, knee[1], knee[2]), 0.06, GREY)
        m.beam((x, knee[1], knee[2]), (x * 0.3, head[1], head[2]), 0.05, GREY)
    m.box(-0.85, 0.85, head[1] - 0.05, head[1] + 0.05, head[2], head[2] + 0.06, DARK)
    for x in (-0.85, 0.85):
        m.beam((x, head[1], head[2] + 0.03), (x * 1.12, head[1], head[2] - 0.12), 0.04, DARK)


def build_body(kind, lod):
    m = Mesh()
    half = MIDDLE_HALF if kind == "middle" else HEAD_HALF
    stations = []
    if kind == "head":
        # Nez d'automotrice : face presque plate, pare-brise enveloppant.
        nose = [(-half, 0.80, 0.86), (-half + 0.3, 0.92, 0.95), (-half + 0.7, 0.98, 0.99)]
        if lod == 2:
            nose = nose[:1]
        start = -half + 1.1
        doors = HEAD_DOORS if lod < 2 else []
    elif kind == "intercity":
        # Nez profilé, long et bas.
        nose = [(-half, 0.42, 0.40), (-half + 0.8, 0.66, 0.62), (-half + 1.8, 0.82, 0.80), (-half + 3.0, 0.93, 0.92), (-half + 4.2, 0.99, 0.99)]
        if lod == 2:
            nose = [nose[0], nose[2]]
        start = -half + 4.6
        doors = [7.6] if lod < 2 else []
    else:
        nose = []
        start = -half + 0.15
        stations.append((ring(-half), "pillar", False))
        doors = (INTERCITY_MIDDLE_DOORS if LIVERY else MIDDLE_DOORS) if lod < 2 else []
    stations += [(ring(y, sx, zs), "window", True) for y, sx, zs in nose]
    end = half - 0.15
    for y0, y1, k in side_pattern(start, end, doors, lod):
        stations.append((ring(y0), k, False))
    stations.append((ring(end), "pillar", False))
    stations.append((ring(half), "pillar", False))
    # L'intervalle qui suit un anneau prend le genre de cet anneau.
    loft(m, [(r, k, nose) for r, k, nose in stations])
    if kind != "middle":
        cap(m, stations[0][0], True, [PAINT, PAINT, GLASS, GLASS, PAINT])
        if lod < 2:
            y = stations[0][0][0][1] - 0.02
            sx = 0.42 if kind == "intercity" else 0.8
            for x in (-0.75 * sx, 0.75 * sx):
                m.box(x - 0.18, x + 0.18, y - 0.03, y, 0.75, 0.92, LIGHT, skip=("back",))
                m.box(x - 0.18, x + 0.18, y - 0.03, y, 0.96, 1.04, RED, skip=("back",))
            if kind == "head":
                # Girouette au-dessus du pare-brise.
                m.box(-0.6, 0.6, -half + 0.12, -half + 0.2, 3.35, 3.55, DARK, skip=("back",))
        bellows(m, half, 1.0) if lod < 2 else cap(m, stations[-1][0], False, [DARK] * 5)
        if PANTOGRAPH:
            pantograph(m, half - 4.0 if kind == "intercity" else -half + 5.0, lod)
        if lod == 0 and PANTOGRAPH:
            m.box(-0.75, 0.75, 0.0, 4.0, PROFILE[5][1], PROFILE[5][1] + 0.3, GREY)
    else:
        if lod < 2:
            bellows(m, -half, -1.0)
            bellows(m, half, 1.0)
        else:
            cap(m, stations[0][0], True, [DARK] * 5)
            cap(m, stations[-1][0], False, [DARK] * 5)
        m.box(-0.8, 0.8, -2.0, 2.0, PROFILE[5][1], PROFILE[5][1] + 0.3, GREY)
    # Jupe sous la caisse, entre les bogies.
    m.box(-1.2, 1.2, -BOGIE + 2.0, BOGIE - 2.0, 0.6, 0.62, DARK, skip=("top",))
    hubs = []
    for b in (-BOGIE, BOGIE):
        bogie(m, b, lod)
        for y in (b - AXLES, b + AXLES):
            hubs += [Vector((x, y, WHEEL_R)) for x in (-WHEEL_X, WHEEL_X)]
    return m.object(f"lod{lod}_corps"), hubs


def wheel(lod, k, hub):
    m = Mesh()
    seg = (12, 8, 5)[lod]
    w = WHEEL_W * 0.5
    pts = [(np.cos(2 * np.pi * i / seg) * WHEEL_R, np.sin(2 * np.pi * i / seg) * WHEEL_R) for i in range(seg)]
    for i in range(seg):
        (y0, z0), (y1, z1) = pts[i], pts[(i + 1) % seg]
        m.face([(-w, y0, z0), (-w, y1, z1), (w, y1, z1), (w, y0, z0)], WHEEL)
    m.face([(-w, y, z) for y, z in reversed(pts)], WHEEL)
    m.face([(w, y, z) for y, z in pts], WHEEL)
    o = m.object(f"lod{lod}_roue_{k}")
    o.location = hub
    return o


def atlas():
    color = np.ones((SIZE, SIZE, 4), dtype=np.float32)
    mask = np.ones((SIZE, SIZE, 4), dtype=np.float32)
    color[..., :3] = 0.5
    mask[..., :3] = 0.0
    lin = lambda c: np.where(np.array(c) <= 0.04045, np.array(c) / 12.92, ((np.array(c) + 0.055) / 1.055) ** 2.4)
    for tile, (rgb, m) in TILES.items():
        col, row = tile % 8, tile // 8
        # Blender : la ligne 0 des pixels est en bas de l'image.
        r0 = SIZE - (row + 1) * TILE
        color[r0:r0 + TILE, col * TILE:(col + 1) * TILE, :3] = lin(rgb)
        mask[r0:r0 + TILE, col * TILE:(col + 1) * TILE, :3] = m
    return color, mask


def save(name, data, is_data):
    img = bpy.data.images.new(name, SIZE, SIZE, is_data=is_data)
    img.pixels.foreach_set(data.ravel())
    img.update()
    img.filepath_raw = os.path.join(OUT, name + ".jpg")
    img.file_format = "JPEG"
    img.save(quality=92)


def export(kind, name):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    nodes = []
    for lod in range(3):
        body, hubs = build_body(kind, lod)
        nodes.append(body)
        for k, hub in enumerate(hubs):
            nodes.append(wheel(lod, k, hub))
    bpy.ops.object.select_all(action="DESELECT")
    for o in nodes:
        o.select_set(True)
    print(name, {n.name: len(n.data.polygons) for n in nodes if "corps" in n.name})
    bpy.ops.export_scene.gltf(filepath=os.path.join(OUT, name + ".glb"), export_format="GLB", use_selection=True,
                              export_materials="NONE", export_tangents=False, export_yup=True, export_animations=False)
    color, mask = atlas()
    save(name, color, False)
    save(name + "_masque", mask, True)


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    export("head", "train")
    export("middle", "train_milieu")
    LIVERY = True
    export("intercity", "intercite")
