"""Véhicules de CityMayor (Blender, sans interface).

    blender -b --factory-startup --python tools/blender/make_vehicles.py -- \\
        tools/blender/sources/vehicles/packs.blend crates/render/assets/vehicles

Source (`packs.blend`, hors dépôt, voir `sources/vehicles/README.md`) : deux
packs de comrade1280 sur Sketchfab (CC-BY 4.0). Pour chaque véhicule, produit :
  <nom>.glb          nœuds `lodN_corps` et `lodN_roue_K` (translation = moyeu),
                     trois niveaux de détail, sans matériau
  <nom>.jpg          couleur 1024² (zones peintes : ombrage en gris, la teinte
                     vient du jeu)
  <nom>_masque.jpg   R = peinture, G = rugosité, B = vitre (0,5) ou optique (1)
                     (valeurs linéaires)

Le camion est modélisé ici : cabine et châssis de la dépanneuse, caisse neuve
en tôle (Poly Haven box_profile_metal_sheet, CC0).

Mètres, Z vers le haut, avant vers -Y (+Z une fois en glTF), sol à z = 0,
origine au milieu de l'empattement.
"""

import os
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Vector

ARGS = sys.argv[sys.argv.index("--") + 1:]
PACKS, OUT = os.path.abspath(ARGS[0]), os.path.abspath(ARGS[1])
ONLY = set(ARGS[2:])
HERE = os.path.dirname(os.path.abspath(__file__))
SIZE = 1024

# nom, objet racine, longueur réelle (m), teinte de peinture à isoler (None :
# toute la peinture ; False : véhicule non repeint).
SPECS = [
    ("citadine", "Compact Body", 3.75, None),
    ("compacte", "Hatchback Body", 4.15, None),
    ("berline", "Sedan Body", 4.85, None),
    ("break", "Wagon Body", 4.8, None),
    ("coupe", "Coupe Body", 4.5, None),
    ("monospace", "minivan body", 4.95, None),
    ("suv", "SUV Body", 5.1, None),
    ("tout_terrain", "Offroad Body", 4.4, None),
    ("pickup", "Pickup Body", 5.4, None),
    ("sportive", "Sport body", 4.4, None),
    ("taxi", "taxi", 4.9, False),
    ("fourgon", "postvan", 5.6, (0.0, 0.2, 0.42)),
    ("camion", "towtruck", 7.2, (1.0, 0.62, 0.0)),
    # Véhicules de service : livrée d'origine.
    ("ambulance", "ambulance", 6.0, False),
    ("police", "police_sedan", 4.95, False),
    ("pompiers", "fire_truck", 9.5, False),
    ("benne", "garbage_truck", 8.8, False),
    ("bus_scolaire", "school_bus", 11.0, False),
    ("bus", "citybus", 12.0, False),
    ("voirie", "rdservtruck", 7.6, False),
    # Autocar (cars interurbains) : le bus urbain, caisse rehaussée (plancher
    # haut, soutes) et toute la peinture reprise par le jeu.
    ("autocar", "citybus", 12.6, None),
]
# Autocar : au-dessus de cette hauteur (m), la caisse est étirée.
COACH_SILL_M, COACH_RAISE = 0.75, 1.17
# (triangles de la caisse, triangles d'une roue)
LODS = [(4000, 300), (1700, 80), (620, 24)]
# Étiquettes de sommets : 0 carrosserie, 1.. roues, et pour le camion la caisse
# (gardée telle quelle) et son cadre (niveaux proches seulement).
BOX, FRAME = 98, 99


def load_packs():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    with bpy.data.libraries.load(PACKS) as (src, dst):
        dst.objects = src.objects
    for o in dst.objects:
        bpy.context.scene.collection.objects.link(o)
    bpy.context.view_layer.update()


def pixels(image):
    w, h = image.size
    a = np.empty(w * h * 4, dtype=np.float32)
    image.pixels.foreach_get(a)
    return a.reshape(h, w, 4)


def to_linear(c):
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def to_srgb(c):
    c = np.clip(c, 0, 1)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


def new_image(name, data, color):
    h, w = data.shape[:2]
    out = np.ones((h, w, 4), dtype=np.float32)
    out[..., :3] = data
    img = bpy.data.images.new(name, w, h, is_data=not color)
    img.pixels.foreach_set(out.ravel())
    img.update()
    return img


def texture_of(mat, socket):
    for n in mat.node_tree.nodes:
        if n.type == "TEX_IMAGE" and n.image and socket in n.image.name:
            return n.image
    return None


def emission_material(name, uv, albedo=None, mask=None, flat=None):
    """Matériau à deux émissions (couleur, masque), choisies au bake."""
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    nt.nodes.clear()
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    emit = nt.nodes.new("ShaderNodeEmission")
    nt.links.new(emit.outputs[0], out.inputs[0])
    m["flat"] = flat or []
    uvn = nt.nodes.new("ShaderNodeUVMap")
    uvn.uv_map = uv
    for key, image in (("albedo", albedo), ("mask", mask)):
        if image is None:
            continue
        t = nt.nodes.new("ShaderNodeTexImage")
        t.name = key
        t.image = image
        nt.links.new(uvn.outputs[0], t.inputs[0])
    target = nt.nodes.new("ShaderNodeTexImage")
    target.name = "target"
    nt.nodes.active = target
    return m


def classify(mat, paint):
    """Matériau source → (genre, albedo, masque) en images."""
    low = mat.name.lower()
    base = texture_of(mat, "baseColor")
    if "glass" in low:
        return "glass", None, None
    if "optics" in low:
        col = pixels(base)[..., :3]
        mask = np.zeros_like(col)
        mask[..., 1], mask[..., 2] = 0.15, 1.0
        return "optics", new_image(mat.name + "_c", col, True), new_image(mat.name + "_m", mask, False)
    col = pixels(base)[..., :3]
    mr = texture_of(mat, "metallicRoughness")
    rough = pixels(mr)[..., 1] if mr else np.full(col.shape[:2], 0.6)
    metal = pixels(mr)[..., 2] if mr else np.zeros(col.shape[:2])
    wheel = low.startswith("whee")
    if wheel or paint is False:
        painted = np.zeros(col.shape[:2], dtype=bool)
    else:
        painted = (np.abs(rough - 0.1) < 0.04) & (metal < 0.85)
        if paint is not None:
            # Même teinte que la peinture (les bandes décoratives restent).
            n = col / np.maximum(col.max(axis=2, keepdims=True), 1e-3)
            ref = np.array(paint) / max(paint)
            painted &= np.abs(n - ref).max(axis=2) < 0.3
    albedo = col.copy()
    if painted.any():
        # Liserés de même teinte que le masque manque (bords d'îlots).
        n = col / np.maximum(col.max(axis=2, keepdims=True), 1e-3)
        ref = np.median(n[painted & (col.max(axis=2) > 0.2)], axis=0) if (painted & (col.max(axis=2) > 0.2)).any() else np.ones(3)
        if ref.max() - ref.min() > 0.35:
            painted |= (np.abs(n - ref).max(axis=2) < 0.15) & (col.max(axis=2) > 0.15)
        lin = to_linear(col)
        lum = lin.max(axis=2)
        # Teinte pleine : les surfaces dégagées, sans les creux assombris.
        flat = np.percentile(lum[painted], 80)
        shade = np.clip(lum / max(flat, 1e-3), 0.0, 1.0)
        g = to_srgb(shade)
        for c in range(3):
            albedo[..., c] = np.where(painted, g, albedo[..., c])
    mask = np.zeros_like(col)
    mask[..., 0] = painted
    mask[..., 1] = np.clip(np.where(painted, 0.28, np.maximum(rough, 0.25)), 0, 1)
    return "body", new_image(mat.name + "_c", albedo, True), new_image(mat.name + "_m", mask, False)


def collect(root_name):
    """Maillage unique, repère propre (avant -Y), et indice de matériau."""
    root = bpy.data.objects[root_name]
    # Le coupé porte sa rotation dans ses sommets : celle de ses roues vaut.
    yaw = bpy.data.objects["Wheel_F"].matrix_world.to_euler().z if root_name == "Coupe Body" else root.matrix_world.to_euler().z
    frame = Matrix.Rotation(-yaw, 4, "Z") @ Matrix.Translation(-root.matrix_world.translation)
    own = [o for o in root.children_recursive if o.type == "MESH" and "decal" not in o.name.lower()]
    wheels = []
    if root_name.lower().endswith("body"):
        body = [frame @ o.matrix_world @ Vector(c) for o in own for c in o.bound_box]
        lo = [min(p[i] for p in body) for i in range(2)]
        hi = [max(p[i] for p in body) for i in range(2)]
        for e in bpy.data.objects:
            if e.type == "EMPTY" and e.name.startswith("Wheel_"):
                p = frame @ e.matrix_world.translation
                if lo[0] < p.x < hi[0] and lo[1] < p.y < hi[1]:
                    wheels += [o for o in e.children if o.type == "MESH"]
    parts = []
    for o, is_wheel in [(o, False) for o in own] + [(o, True) for o in wheels]:
        me = o.data.copy()
        me.transform(frame @ o.matrix_world)
        if (frame @ o.matrix_world).determinant() < 0:
            me.flip_normals()
        parts.append((me, o.name, is_wheel))
    return parts


def split_wheels(bm):
    """Roues fondues dans la carrosserie (pack 2) : îlots posés au sol, ronds
    et étroits, plus tout ce qui tient dans leur cylindre."""
    seen, islands = set(), []
    for v in bm.verts:
        if v in seen:
            continue
        stack, isl = [v], []
        seen.add(v)
        while stack:
            x = stack.pop()
            isl.append(x)
            for e in x.link_edges:
                y = e.other_vert(x)
                if y not in seen:
                    seen.add(y)
                    stack.append(y)
        islands.append(isl)

    def box(isl):
        c = [[v.co[i] for v in isl] for i in range(3)]
        return [min(x) for x in c], [max(x) for x in c]

    boxes = [box(i) for i in islands]
    ground = min(b[0][2] for b in boxes)
    cores = []
    for lo, hi in boxes:
        d = [hi[i] - lo[i] for i in range(3)]
        if lo[2] < ground + 0.12 and 0.5 < d[2] < 1.3 and abs(d[1] - d[2]) < 0.1 * d[2] and d[0] < 0.85 * d[2]:  # roues jumelées comprises
            cores.append((lo, hi))
    wheel_of = {}
    for isl, (lo, hi) in zip(islands, boxes):
        for k, (a, b) in enumerate(cores):
            cy, cz, r = (a[1] + b[1]) / 2, (a[2] + b[2]) / 2, (b[2] - a[2]) / 2
            if (lo[1] > cy - r * 1.05 and hi[1] < cy + r * 1.05 and lo[2] > cz - r * 1.05 and hi[2] < cz + r * 1.05
                    and lo[0] > a[0] - 0.12 and hi[0] < b[0] + 0.12):
                for v in isl:
                    wheel_of[v] = k
                break
    return wheel_of


def box_body(bm, mats, uv_layer, x, y0, y1, z0, z1, index):
    """Caisse de camion : flancs, toit, portes arrière, cadre."""
    def quad(pts, uvs):
        f = bm.faces.new([bm.verts.new(p) for p in pts])
        f.material_index = index
        for loop, uv in zip(f.loops, uvs):
            loop[uv_layer].uv = uv
    tag = bm.verts.layers.int["wheel"]
    before = set(bm.verts)
    ly, lz, lx = (y1 - y0) / 2.0, (z1 - z0) / 2.0, 2 * x / 2.0
    quad([(-x, y0, z0), (-x, y0, z1), (-x, y1, z1), (-x, y1, z0)], [(0, 0), (0, lz), (ly, lz), (ly, 0)])
    quad([(x, y1, z0), (x, y1, z1), (x, y0, z1), (x, y0, z0)], [(0, 0), (0, lz), (ly, lz), (ly, 0)])
    quad([(-x, y0, z1), (x, y0, z1), (x, y1, z1), (-x, y1, z1)], [(0, 0), (lx, 0), (lx, ly), (0, ly)])
    quad([(-x, y0, z0), (x, y0, z0), (x, y0, z1), (-x, y0, z1)], [(0, 0), (lx, 0), (lx, lz), (0, lz)])
    quad([(x, y1, z0), (-x, y1, z0), (-x, y1, z1), (x, y1, z1)], [(0, 0), (lx, 0), (lx, lz), (0, lz)])
    quad([(-x, y1, z0), (x, y1, z0), (x, y0, z0), (-x, y0, z0)], [(0, 0), (lx, 0), (lx, ly), (0, ly)])

    for v in bm.verts:
        if v not in before:
            v[tag] = BOX
    core = set(bm.verts)

    def bar(a, b):
        (ax, ay, az), (bx, by, bz) = a, b
        geom = bmesh.ops.create_cube(bm, size=1.0)
        for v in geom["verts"]:
            v.co = Vector(((ax + bx) / 2 + v.co.x * (bx - ax), (ay + by) / 2 + v.co.y * (by - ay), (az + bz) / 2 + v.co.z * (bz - az)))
        for f in {f for v in geom["verts"] for f in v.link_faces}:
            f.material_index = index + 1
            for loop in f.loops:
                loop[uv_layer].uv = (0.5, 0.5)
    t = 0.07
    e = 0.025
    for sx in (-1, 1):
        for y in (y0, y1):
            bar((min(sx * x, sx * (x + e)) - 0.02, y - t, z0), (max(sx * x, sx * (x + e)) + 0.02, y + t, z1 + e))
        for z in (z0, z1):
            bar((min(sx * x, sx * (x + e)) - 0.02, y0 - t, z - t), (max(sx * x, sx * (x + e)) + 0.02, y1 + t, z + t * 0.6))
    for z in (z0, z1):
        bar((-x, y1 - t, z - t), (x, y1 + t, z + t * 0.6))
        bar((-x, y0 - t, z - t), (x, y0 + t, z + t * 0.6))
    # Portes arrière : jonction et crémones.
    bar((-0.02, y1, z0), (0.02, y1 + 0.03, z1))
    for sx in (-1, 1):
        bar((sx * 0.35 - 0.02, y1, z0 + 0.05), (sx * 0.35 + 0.02, y1 + 0.05, z1 - 0.05))
    for v in bm.verts:
        if v not in core:
            v[tag] = FRAME


def fairing(bm, uv_layer, x, y0, y1, z0, z1, index):
    """Déflecteur de toit de cabine (peint), adossé à la caisse."""
    tag = bm.verts.layers.int["wheel"]
    a = [(-x * 0.8, y0, z0), (x * 0.8, y0, z0), (x, y1, z0), (-x, y1, z0)]
    b = [(-x * 0.75, y1 - 0.25, z1), (x * 0.75, y1 - 0.25, z1), (x * 0.85, y1, z1), (-x * 0.85, y1, z1)]
    va, vb = [bm.verts.new(p) for p in a], [bm.verts.new(p) for p in b]
    for v in va + vb:
        v[tag] = BOX
    for vs in [vb] + [[va[i], va[(i + 1) % 4], vb[(i + 1) % 4], vb[i]] for i in range(4)]:
        f = bm.faces.new(vs)
        f.material_index = index
        for loop in f.loops:
            loop[uv_layer].uv = (0.5, 0.5)


def drop_hidden(obj):
    """Retire les faces qu'on ne voit d'aucune direction (habitacle, dessous)."""
    from mathutils.bvhtree import BVHTree
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bm.faces.ensure_lookup_table()
    tree = BVHTree.FromBMesh(bm)
    dirs = []
    for i in range(96):
        z = -0.12 + 1.1 * (i + 0.5) / 96
        a = i * 2.399963
        r = max(1 - min(z, 1.0) ** 2, 0) ** 0.5
        dirs.append(Vector((r * np.cos(a), r * np.sin(a), z)).normalized())
    tag = bm.verts.layers.int["wheel"]
    doomed = []
    for f in bm.faces:
        if any(v[tag] for v in f.verts):
            continue
        c = f.calc_center_median()
        pts = [c] + [c.lerp(v.co, 0.8) for v in f.verts]
        n = f.normal
        seen = False
        for p in pts:
            for d in dirs:
                if n.dot(d) > 0.02 and tree.ray_cast(p + n * 0.002, d)[0] is None:
                    seen = True
                    break
            if seen:
                break
        if not seen:
            doomed.append(f)
    print(obj.name, "faces cachées :", len(doomed), "/", len(bm.faces))
    bmesh.ops.delete(bm, geom=doomed, context="FACES")
    bm.to_mesh(obj.data)
    bm.free()


def build(name, root_name, length, paint):
    parts = collect(root_name)
    mats, slots = [], {}
    bm = bmesh.new()
    uv_src = bm.loops.layers.uv.new("src")
    wheel_tag = bm.verts.layers.int.new("wheel")
    kinds = []
    for me, oname, is_wheel in parts:
        src_mat = me.materials[0]
        key = src_mat.name
        if key not in slots:
            kind, albedo, mask = classify(src_mat, paint)
            # Vitres des gyrophares/lanternes : optiques sans lumière.
            m = emission_material(f"{name}_{key}", "src", albedo, mask,
                                  None if albedo else [0.03, 0.035, 0.042, 0.0, 0.08, 0.5])
            slots[key] = len(mats)
            mats.append(m)
            kinds.append(kind)
        mi = slots[key]
        tmp = bmesh.new()
        tmp.from_mesh(me)
        src_uv = tmp.loops.layers.uv.active
        vmap = {}
        for v in tmp.verts:
            nv = bm.verts.new(v.co)
            nv[wheel_tag] = 1 if is_wheel else 0
            vmap[v] = nv
        for f in tmp.faces:
            try:
                nf = bm.faces.new([vmap[v] for v in f.verts])
            except ValueError:
                continue
            nf.material_index = mi
            nf.smooth = True
            for a, b in zip(f.loops, nf.loops):
                b[uv_src].uv = a[src_uv].uv if src_uv else (0.5, 0.5)
        tmp.free()
    # Échelle réelle, sol à 0.
    ys = [v.co.y for v in bm.verts]
    k = length / (max(ys) - min(ys))
    bmesh.ops.scale(bm, vec=(k, k, k), verts=bm.verts)
    gz = min(v.co.z for v in bm.verts)
    xm = (max(v.co.x for v in bm.verts) + min(v.co.x for v in bm.verts)) / 2
    bmesh.ops.translate(bm, vec=(-xm, 0, -gz), verts=bm.verts)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.0008)
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")

    if any(v[wheel_tag] for v in bm.verts):
        wverts = [v for v in bm.verts if v[wheel_tag]]
    else:
        wo = split_wheels(bm)
        for v in wo:
            v[wheel_tag] = 1
        wverts = list(wo)
    # Regroupe les roues par moyeu (quadrants, plus le 2e essieu éventuel).
    groups = {}
    for v in wverts:
        groups.setdefault((v.co.x > 0, round(v.co.y / 0.9)), []).append(v)
    merged = []
    for (side, _), vs in sorted(groups.items()):
        c = sum(v.co.y for v in vs) / len(vs)
        for m in merged:
            if m[0] == side and abs(m[1] - c) < 0.75:
                m[2].extend(vs)
                m[1] = sum(v.co.y for v in m[2]) / len(m[2])
                break
        else:
            merged.append([side, c, list(vs)])
    hubs = []
    for n, (side, _, vs) in enumerate(merged):
        lo = [min(v.co[i] for v in vs) for i in range(3)]
        hi = [max(v.co[i] for v in vs) for i in range(3)]
        hubs.append(Vector([(a + b) / 2 for a, b in zip(lo, hi)]))
        for v in vs:
            v[wheel_tag] = n + 1
    print(name, "roues:", [tuple(round(x, 2) for x in h) for h in hubs])
    if name == "autocar":
        # Plancher haut : la caisse monte, les roues restent au sol.
        for v in bm.verts:
            if not v[wheel_tag] and v.co.z > COACH_SILL_M:
                v.co.z = COACH_SILL_M + (v.co.z - COACH_SILL_M) * COACH_RAISE

    if name not in ("camion", "fourgon"):
        # Verres de phares sombres : on les retire, l'optique est dessous.
        height = max(v.co.z for v in bm.verts)
        a = sorted(h.y for h in hubs)
        half = (a[-1] - a[0]) / 2
        mid_y = (a[-1] + a[0]) / 2
        covers = [f for f in bm.faces if kinds[f.material_index] == "glass"
                  and f.calc_center_median().z < 0.58 * height and abs(f.calc_center_median().y - mid_y) > half * 0.95]
        print(name, "verres retirés :", len(covers))
        bmesh.ops.delete(bm, geom=covers, context="FACES")
    if name == "camion":
        # La plateforme de la dépanneuse laisse place à une caisse.
        # Cabine : |avant| ; tout ce qui dépasse du châssis derrière elle part.
        front = min(v.co.y for v in bm.verts)
        cab_back = front + 1.95
        doomed = [f for f in bm.faces if f.calc_center_median().y > cab_back and f.calc_center_median().z > 0.93
                  and not any(v[wheel_tag] for v in f.verts)]
        bmesh.ops.delete(bm, geom=doomed, context="FACES")
        # Rampe lumineuse de toit.
        doomed, seen = [], set()
        for v in bm.verts:
            if v in seen:
                continue
            stack, isl = [v], []
            seen.add(v)
            while stack:
                x = stack.pop()
                isl.append(x)
                for e in x.link_edges:
                    y = e.other_vert(x)
                    if y not in seen:
                        seen.add(y)
                        stack.append(y)
            if min(x.co.z for x in isl) > 2.12:
                doomed += isl
        bmesh.ops.delete(bm, geom=doomed, context="VERTS")
        src = os.path.join(HERE, "sources/urban/box_profile_metal_sheet_diff.jpg")
        img = bpy.data.images.load(src)
        c = pixels(img)[..., :3]
        g = to_linear(c).max(axis=2)
        g = g / np.percentile(g, 85)
        white = to_srgb(np.clip(np.stack([g * 0.82, g * 0.82, g * 0.8], axis=2), 0, 0.9)).astype(np.float32)
        mk = np.zeros_like(white)
        mk[..., 1] = 0.45
        mats.append(emission_material("camion_tole", "src", new_image("tole_c", white, True), new_image("tole_m", mk, False)))
        kinds.append("body")
        mats.append(emission_material("camion_cadre", "src", flat=[0.28, 0.29, 0.3, 0.0, 0.4, 0.0]))
        kinds.append("flat")
        mats.append(emission_material("camion_deflecteur", "src", flat=[0.9, 0.9, 0.9, 1.0, 0.28, 0.0]))
        kinds.append("flat")
        fairing(bm, uv_src, 1.0, front + 0.35, cab_back + 0.08, 2.1, 3.05, len(mats) - 1)
        end = max(v.co.y for v in bm.verts)
        box_body(bm, mats, uv_src, 1.18, cab_back + 0.12, max(end, front + length) - 0.05, 0.98, 3.25, len(mats) - 3)

    # Repère final : milieu de l'empattement.
    axles = [h.y for h in hubs]
    mid = (min(axles) + max(axles)) / 2
    bmesh.ops.translate(bm, vec=(0, -mid, 0), verts=bm.verts)
    if name == "camion":
        # Caisse soudée : volume fermé, normales vers l'extérieur.
        bmesh.ops.remove_doubles(bm, verts=[v for v in bm.verts if v[wheel_tag] == BOX], dist=0.001)
        added = [f for f in bm.faces if f.verts[0][wheel_tag] in (BOX, FRAME)]
        bmesh.ops.recalc_face_normals(bm, faces=added)
        for f in added:
            f.smooth = False
    hubs = [h - Vector((0, mid, 0)) for h in hubs]

    me = bpy.data.meshes.new(name)
    tri = bmesh.ops.triangulate(bm, faces=bm.faces)
    bm.to_mesh(me)
    bm.free()
    for m in mats:
        me.materials.append(m)
    me.set_sharp_from_angle(angle=0.6)
    obj = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(obj)
    drop_hidden(obj)
    unwrap(obj, kinds)
    bake(obj, name, mats)
    export(obj, name, hubs)


def unwrap(obj, kinds):
    """Atlas : îlots d'origine, décalés par matériau puis rangés ensemble."""
    me = obj.data
    src = me.uv_layers["src"]
    dst = me.uv_layers.new(name="atlas")
    n = len(me.loops)
    uv = np.empty(n * 2, dtype=np.float32)
    src.uv.foreach_get("vector", uv)
    uv = uv.reshape(n, 2)
    area = np.empty(len(me.polygons), dtype=np.int32)
    me.polygons.foreach_get("material_index", area)
    for p in me.polygons:
        k = p.material_index
        for li in p.loop_indices:
            if kinds[k] in ("glass", "flat"):
                # Aplat : un point suffit (îlot minuscule).
                c = li - p.loop_start
                uv[li] = (k * 100 + (0.05 if c == 1 else 0.0), 0.05 if c == 2 else 0.0)
            else:
                uv[li] = (uv[li][0] + k * 3, uv[li][1])
    # Densité de texels égale entre matériaux (une seule échelle par matériau :
    # les îlots superposés d'un même matériau doivent rester superposés).
    for k, kind in enumerate(kinds):
        if kind in ("glass", "flat"):
            continue
        loops, a3, a2 = [], 0.0, 0.0
        for p in me.polygons:
            if p.material_index != k:
                continue
            loops.extend(p.loop_indices)
            a3 += p.area
            x = uv[list(p.loop_indices)]
            for j in range(1, len(x) - 1):
                (ux, uy), (vx, vy) = x[j] - x[0], x[j + 1] - x[0]
                a2 += abs(ux * vy - uy * vx) / 2
        if loops:
            uv[loops] = (uv[loops] - (k * 3, 0)) * (max(a3, 1e-6) / max(a2, 1e-9)) ** 0.5 + (k * 100, 0)
    dst.uv.foreach_set("vector", uv.ravel())
    me.uv_layers.active = dst
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.pack_islands(rotate=True, scale=True, merge_overlap=True, margin_method="FRACTION", margin=0.004)
    bpy.ops.object.mode_set(mode="OBJECT")


def bake(obj, name, mats):
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    sc.cycles.device = "CPU"
    sc.cycles.samples = 4
    sc.render.bake.margin = 8
    me = obj.data
    me.uv_layers["src"].active_render = True
    me.uv_layers.active = me.uv_layers["atlas"]
    for key, color in (("albedo", True), ("mask", False)):
        img = bpy.data.images.new(f"{name}_{key}", SIZE, SIZE, is_data=not color)
        for m in mats:
            nt = m.node_tree
            nt.nodes["target"].image = img
            nt.nodes.active = nt.nodes["target"]
            emit = next(x for x in nt.nodes if x.type == "EMISSION")
            for link in list(emit.inputs[0].links):
                nt.links.remove(link)
            if key in nt.nodes:
                nt.links.new(nt.nodes[key].outputs[0], emit.inputs[0])
            else:
                f = list(m["flat"])
                emit.inputs[0].default_value = (*(f[:3] if color else f[3:6]), 1.0)
        bpy.ops.object.bake(type="EMIT", uv_layer="atlas", use_clear=True)
        img.filepath_raw = os.path.join(OUT, name + (".jpg" if color else "_masque.jpg"))
        img.file_format = "JPEG"
        img.save(quality=92)


def part(obj, faces_of, name):
    """Copie ne gardant que les sommets d'étiquette `faces_of` (0 = caisse)."""
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    tag = bm.verts.layers.int["wheel"]
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if v[tag] != faces_of], context="VERTS")
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    o = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(o)
    return o


def tris(o):
    dg = bpy.context.evaluated_depsgraph_get()
    e = o.evaluated_get(dg).to_mesh()
    return sum(len(p.vertices) - 2 for p in e.polygons)


def decimate(o, target):
    count = len(o.data.polygons)
    if count > target:
        mod = o.modifiers.new("d", "DECIMATE")
        mod.ratio = target / count
        mod.use_collapse_triangulate = True
        bpy.context.view_layer.objects.active = o
        bpy.ops.object.modifier_apply(modifier="d")
    o.data.validate()
    o.data.set_sharp_from_angle(angle=0.7)


def export(obj, name, hubs):
    nodes = []
    for lod, (budget, wheel_budget) in enumerate(LODS):
        body = part(obj, 0, f"lod{lod}_corps")
        decimate(body, budget)
        extra = [BOX, FRAME] if lod < 2 else [BOX]
        bm = bmesh.new()
        bm.from_mesh(body.data)
        for t in extra:
            o = part(obj, t, "extra")
            if o.data.polygons:
                bm.from_mesh(o.data)
            bpy.data.objects.remove(o)
        bm.to_mesh(body.data)
        bm.free()
        nodes.append(body)
        for k, hub in enumerate(hubs):
            w = part(obj, k + 1, f"lod{lod}_roue_{k}")
            w.data.transform(Matrix.Translation(-hub))
            w.location = hub
            decimate(w, wheel_budget)
            # Allégées, les roues jumelées passeraient sous le sol.
            for v in w.data.vertices:
                v.co.z = max(v.co.z, -hub.z)
            nodes.append(w)
    bpy.ops.object.select_all(action="DESELECT")
    for o in nodes:
        o.data.uv_layers.remove(o.data.uv_layers["src"])
        o.data.materials.clear()
        o.select_set(True)
    print(name, {n.name: len(n.data.polygons) for n in nodes if "corps" in n.name or n.name.endswith("_0")},
          "dims", [round(x, 2) for x in obj.dimensions])
    bpy.ops.export_scene.gltf(filepath=os.path.join(OUT, name + ".glb"), export_format="GLB", use_selection=True,
                              export_materials="NONE", export_tangents=False, export_yup=True, export_animations=False)


os.makedirs(OUT, exist_ok=True)
for spec in SPECS:
    if ONLY and spec[0] not in ONLY:
        continue
    load_packs()
    build(*spec)
