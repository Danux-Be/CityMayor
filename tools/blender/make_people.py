"""Habitants de CityMayor (Blender, sans interface).

    BLENDER_USER_RESOURCES=<profil> blender -b --python tools/blender/make_people.py -- \\
        crates/render/assets/people [nom...]

Il faut l'extension MPFB 2 (humains paramétriques) et le paquet
« makehuman_system_assets » dans le profil (voir CREDITS.md). Corps, peaux,
vêtements, cheveux : CC0. Les mouvements sont calculés ici. Pour chacun :
  <nom>.glb          `lod0` à `lod2` (triangles : voir LODS), squelette commun
                     de 23 os, cinq mouvements en boucle (sur place)
  <nom>.jpg          couleur 512²
  <nom>_masque.jpg   R = haut, G = cheveux (reteintables), B = opacité
et `personnages.json` : taille, pas, vitesse et durée de chaque mouvement.

Mètres, Z vers le haut, avant vers -Y (+Z en glTF), origine au sol.
"""

import json
import math
import os
import sys

import bmesh
import bpy
import numpy as np
from mathutils import Matrix, Quaternion, Vector
from mathutils.bvhtree import BVHTree
from mathutils.kdtree import KDTree

bpy.ops.preferences.addon_enable(module="bl_ext.user_default.mpfb")
from bl_ext.user_default.mpfb.services.exportservice import ExportService  # noqa: E402
from bl_ext.user_default.mpfb.services.humanservice import HumanService  # noqa: E402
from bl_ext.user_default.mpfb.services.locationservice import LocationService  # noqa: E402

ARGS = sys.argv[sys.argv.index("--") + 1:]
OUT, ONLY = os.path.abspath(ARGS[0]), set(ARGS[1:])
DATA = LocationService.get_user_data()
SIZE, LODS, FPS = 512, (3200, 1000, 320), 30

GREY, WHITE, DARK, BROWN = (0.75, 0.74, 0.72), (1.1, 1.1, 1.1), (0.22, 0.20, 0.20), (0.62, 0.50, 0.42)
# nom : genre (0 femme, 1 homme), âge MakeHuman (0,19 = 10 ans, 0,5 = 25 ans,
# 1 = 90 ans), poids, taille, origine, peau, vêtement, chaussures, cheveux,
# teinte des cheveux (None : texture), couleur du haut (None : texture),
# vitesse de marche (m/s).
SPECS = {
    "homme_chemise": (1, .50, .50, .52, "caucasian", "young_caucasian_male", "male_casualsuit02", "shoes01", "short02", None, (.20, .30, .22), 1.40),
    "homme_sweat": (1, .48, .45, .42, "african", "young_african_male", "male_casualsuit04", "shoes04", "afro01", None, (.55, .12, .10), 1.45),
    "homme_veste": (1, .62, .62, .62, "asian", "middleage_asian_male", "male_casualsuit05", "shoes02", "short01", None, None, 1.35),
    "homme_decontracte": (1, .55, .40, .50, "caucasian", "young_caucasian_male2", "male_casualsuit06", "shoes05", "short03", None, (.62, .66, .70), 1.40),
    "homme_costume": (1, .60, .55, .45, "caucasian", "middleage_caucasian_male", "male_elegantsuit01", "shoes03", "short02", DARK, None, 1.45),
    "ouvrier": (1, .58, .60, .45, "african", "middleage_african_male", "male_worksuit01", "shoes06", "short02", DARK, None, 1.35),
    "femme_casual": (0, .50, .45, .55, "caucasian", "young_caucasian_female", "female_casualsuit01", "shoes04", "long01", None, (.78, .74, .66), 1.35),
    "femme_ville": (0, .52, .50, .66, "asian", "young_asian_female", "female_casualsuit02", "shoes01", "bob02", DARK, (.72, .50, .20), 1.35),
    "femme_tailleur": (0, .60, .50, .50, "african", "middleage_african_female", "female_elegantsuit01", "shoes03", "braid01", DARK, None, 1.35),
    "femme_sport": (0, .50, .40, .52, "caucasian", "young_caucasian_female2", "female_sportsuit01", "shoes05", "ponytail01", None, (.62, .16, .34), 1.45),
    "adolescent": (1, .33, .40, .62, "caucasian", "young_caucasian_male", "male_casualsuit04", "shoes04", "short03", BROWN, (.85, .62, .18), 1.45),
    "adolescente": (0, .33, .42, .70, "asian", "young_asian_female", "female_casualsuit01", "shoes04", "ponytail01", DARK, (.36, .28, .52), 1.40),
    "garcon": (1, .19, .50, .50, "african", "young_african_male", "male_casualsuit02", "shoes05", "afro01", None, (.80, .34, .12), 1.15),
    "fille": (0, .19, .48, .55, "caucasian", "young_caucasian_female", "female_casualsuit01", "shoes05", "ponytail01", BROWN, (.80, .38, .46), 1.15),
    "senior_homme": (1, .92, .58, .45, "caucasian", "old_caucasian_male", "male_casualsuit05", "shoes02", "short02", GREY, None, 1.05),
    "senior_femme": (0, .92, .60, .62, "asian", "old_asian_female", "female_elegantsuit01", "shoes01", "bob02", WHITE, None, 1.00),
}
# Hauts reteintables : zones (x0, y0, x1, y1, origine en haut à gauche), logos à
# effacer et décalage du tissu recopié par-dessus.
TOPS = {
    "female_casualsuit01": ([(0, 0, 1, .435), (.72, .56, 1, .87)], [(.715, .15, .885, .32, -.17, 0)]),
    "female_casualsuit02": ([(0, 0, 1, .40), (0, 0, .5, .43), (.72, .56, 1, .87)], [(.715, .15, .885, .32, -.17, 0)]),
    "female_sportsuit01": ([(0, 0, 1, .435), (.72, .56, 1, .87)], []),
    "male_casualsuit02": ([(0, 0, 1, .41), (.72, .05, 1, .95)], [(.48, .10, .63, .24, 0, .14)]),
    "male_casualsuit04": ([(0, 0, 1, .38), (.72, .05, 1, .40)], [(.48, .10, .63, .235, 0, .135)]),
    "male_casualsuit06": ([(0, 0, 1, .42)], [(.19, .10, .30, .18, 0, .12), (.42, .10, .65, .22, 0, .13), (.70, .13, .80, .20, 0, .10)]),
}
BROWS = {0: "eyebrow009", 1: "eyebrow001"}
# Cartables des écoliers et lycéens : couleur du sac, de la poche et des
# bretelles ; largeur, hauteur, épaisseur (m).
BAGS = {
    "garcon": ((.16, .36, .78), (.95, .72, .12), (.10, .12, .16), (.25, .30, .12)),
    "fille": ((.86, .26, .42), (.98, .86, .30), (.22, .10, .16), (.24, .29, .12)),
    "adolescent": ((.16, .18, .20), (.70, .16, .12), (.08, .08, .09), (.29, .38, .14)),
    "adolescente": ((.12, .50, .52), (.86, .86, .82), (.06, .20, .22), (.27, .36, .13)),
}


# ------------------------------------------------------------------- modèle

def asset(path):
    folder = os.path.join(DATA, path)
    return os.path.join(folder, next(f for f in sorted(os.listdir(folder)) if f.endswith(".mhclo")))


def diffuse(mhmat):
    for line in open(mhmat, encoding="utf-8", errors="ignore"):
        if line.startswith("diffuseTexture"):
            return os.path.join(os.path.dirname(mhmat), line.split(None, 1)[1].strip())
    raise SystemExit(f"{mhmat} : pas de couleur")


def mhmat_of(mhclo):
    for line in open(mhclo, encoding="utf-8", errors="ignore"):
        if line.startswith("material "):
            return os.path.join(os.path.dirname(mhclo), line.split(None, 1)[1].strip())
    raise SystemExit(f"{mhclo} : pas de matériau")


def material(name, image, kind, tint, zone=None):
    """Couleur, masque et opacité en émission ; `bake` choisit la sortie."""
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    nt.nodes.clear()
    uv = nt.nodes.new("ShaderNodeUVMap")
    uv.uv_map = "source"
    tex = nt.nodes.new("ShaderNodeTexImage")
    tex.image = bpy.data.images.load(image, check_existing=True)
    nt.links.new(uv.outputs[0], tex.inputs[0])
    mul = nt.nodes.new("ShaderNodeVectorMath")
    mul.operation = "MULTIPLY"
    mul.inputs[1].default_value = tint or (1, 1, 1)
    nt.links.new(tex.outputs["Color"], mul.inputs[0])
    mask = nt.nodes.new("ShaderNodeCombineColor")
    mask.inputs[0].default_value = 0.0
    if zone:
        area = nt.nodes.new("ShaderNodeTexImage")
        area.image = bpy.data.images.load(zone)
        area.image.colorspace_settings.name = "Non-Color"
        nt.links.new(uv.outputs[0], area.inputs[0])
        nt.links.new(area.outputs["Color"], mask.inputs[0])
    mask.inputs[1].default_value = 1.0 if kind == "cheveux" else 0.0
    if kind in ("cheveux", "sourcils"):
        nt.links.new(tex.outputs["Alpha"], mask.inputs[2])
    else:
        mask.inputs[2].default_value = 1.0
    emit = nt.nodes.new("ShaderNodeEmission")
    out = nt.nodes.new("ShaderNodeOutputMaterial")
    nt.links.new(emit.outputs[0], out.inputs[0])
    mat["sorties"] = [mul.name, mask.name, emit.name]
    return mat


def repaint(image, cloth, top, name):
    """Efface les logos et teint le haut. Renvoie (couleur, zone teinte)."""
    src = bpy.data.images.load(image, check_existing=True)
    w, h = src.size
    a = np.empty(w * h * 4, dtype=np.float32)
    src.pixels.foreach_get(a)
    a = a.reshape(h, w, 4)[::-1].copy()  # ligne 0 en haut
    boxes, logos = TOPS[cloth]
    for x0, y0, x1, y1, dx, dy in logos:
        ys, xs = slice(int(y0 * h), int(y1 * h)), slice(int(x0 * w), int(x1 * w))
        oy, ox = int(dy * h), int(dx * w)
        a[ys, xs] = a[ys.start + oy:ys.stop + oy, xs.start + ox:xs.stop + ox]
    seen = np.zeros((h, w), bool)
    for x0, y0, x1, y1 in boxes:
        seen[int(y0 * h):int(y1 * h), int(x0 * w):int(x1 * w)] = True
    rgb = a[..., :3]
    high, low = rgb.max(-1), rgb.min(-1)
    sat = (high - low) / np.maximum(high, 1e-4)
    # blanc uni pour la chemise claire, sinon bleu ou liseré orange
    cloth_px = seen & ((sat > .6) if cloth != "male_casualsuit06" else (sat < .25))
    trim = cloth_px & (rgb[..., 0] > rgb[..., 2])
    lum = rgb @ np.array([.3, .59, .11], dtype=np.float32)
    plain = cloth_px & ~trim
    shade = lum / np.median(lum[plain])
    if top:
        rgb[plain] = np.clip(np.array(top)[None] * shade[plain][:, None], 0, 1)
        if cloth != "male_casualsuit06":
            rgb[trim] = np.clip(np.array(top)[None] * .6, 0, 1)
    paths = []
    zone = np.zeros_like(a)
    zone[..., :3] = cloth_px[..., None]
    zone[..., 3] = 1
    for label, data in (("haut", a), ("zone", zone)):
        path = os.path.join(bpy.app.tempdir, f"{name}_{label}.png")
        img = bpy.data.images.new(label, w, h, alpha=True)
        img.pixels.foreach_set(data[::-1].ravel().astype(np.float32))
        img.filepath_raw, img.file_format = path, "PNG"
        img.save()
        paths.append(path)
    return paths


def grey_hair(image, name):
    """Cheveux blancs : luminance de la texture, relevée."""
    src = bpy.data.images.load(image, check_existing=True)
    a = np.empty(len(src.pixels), dtype=np.float32)
    src.pixels.foreach_get(a)
    a = a.reshape(-1, 4)
    lum = a[:, :3] @ np.array([.3, .59, .11], dtype=np.float32)
    seen = a[:, 3] > .5
    lum = np.clip(.62 + (lum - lum[seen].mean()) * .9, 0, 1)
    a[:, :3] = lum[:, None]
    path = os.path.join(bpy.app.tempdir, name + ".png")
    dst = bpy.data.images.new(name, *src.size, alpha=True)
    dst.pixels.foreach_set(a.ravel())
    dst.filepath_raw, dst.file_format = path, "PNG"
    dst.save()
    return path


def select(*objs):
    bpy.ops.object.select_all(action="DESELECT")
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]


# os gardés ; les doigts suivent la main, la tête et le cou restent séparés
FINGERS = ("index", "middle", "ring", "pinky", "thumb")


def build(name):
    gender, age, weight, height, race, skin, cloth, shoes, hair, hair_tint, top, _ = SPECS[name]
    bpy.ops.wm.read_homefile(use_empty=True, use_factory_startup=False)
    bpy.ops.preferences.addon_enable(module="bl_ext.user_default.mpfb")
    races = {r: float(r == race) for r in ("asian", "caucasian", "african")}
    body = HumanService.create_human(macro_detail_dict={
        "gender": gender, "age": age, "muscle": .55, "weight": weight, "proportions": .6,
        "height": height, "cupsize": .45, "firmness": .5, "race": races})
    rig = HumanService.add_builtin_rig(body, "game_engine")
    parts = [(body, "peau", os.path.join(DATA, "skins", skin))]
    for path, kind, sort in ((f"clothes/{cloth}", "habit", "Clothes"), (f"clothes/{shoes}", "chaussure", "Clothes"),
                             (f"hair/{hair}", "cheveux", "Hair"), (f"eyebrows/{BROWS[gender]}", "sourcils", "Eyebrows"),
                             ("eyes/low-poly", "yeux", "Eyes")):
        f = asset(path)
        obj = HumanService.add_mhclo_asset(f, body, asset_type=sort, subdiv_levels=0, material_type="NONE")
        parts.append((obj, kind, f))
    for obj, kind, f in parts:
        if kind == "peau":
            image = diffuse(os.path.join(f, next(x for x in os.listdir(f) if x.endswith(".mhmat"))))
        elif kind == "yeux":
            image = os.path.join(DATA, "eyes", "materials", "brown_eye.png")
        else:
            image = diffuse(mhmat_of(f))
        tint = zone = None
        if kind in ("cheveux", "sourcils") and hair_tint:
            if hair_tint in (GREY, WHITE):
                image = grey_hair(image, f"{name}_{kind}")
            tint = hair_tint
        if kind == "habit" and cloth in TOPS:
            image, zone = repaint(image, cloth, top, name)
        select(obj)
        if obj.data.shape_keys:
            bpy.ops.object.shape_key_remove(all=True, apply_mix=True)
        for mod in list(obj.modifiers):
            if mod.type != "ARMATURE":
                bpy.ops.object.modifier_apply(modifier=mod.name)
        while len(obj.data.uv_layers) > 1:
            obj.data.uv_layers.remove(obj.data.uv_layers[-1])
        obj.data.uv_layers[0].name = "source"
        obj.data.materials.clear()
        obj.data.materials.append(material(kind, image, kind, tint, zone))
        obj.data.polygons.foreach_set("material_index", np.zeros(len(obj.data.polygons), dtype=np.int32))
    objs = [p[0] for p in parts]
    # même base pour toutes : seuls les os utiles gardent du poids
    bones = {b.name for b in rig.data.bones}
    for obj in objs:
        for group in [g for g in obj.vertex_groups if g.name not in bones]:
            obj.vertex_groups.remove(group)
        for group in [g for g in obj.vertex_groups if g.name.split("_")[0] in FINGERS]:
            hand = obj.vertex_groups.get("hand" + group.name[-2:]) or obj.vertex_groups.new(name="hand" + group.name[-2:])
            for v in obj.data.vertices:
                for g in v.groups:
                    if g.group == group.index and g.weight > 0:
                        hand.add([v.index], g.weight, "ADD")
            obj.vertex_groups.remove(group)
    select(rig)
    bpy.ops.object.mode_set(mode="EDIT")
    for b in [b for b in rig.data.edit_bones if b.name.split("_")[0] in FINGERS]:
        rig.data.edit_bones.remove(b)
    bpy.ops.object.mode_set(mode="OBJECT")
    select(*objs)
    bpy.ops.object.join()
    person = bpy.context.view_layer.objects.active
    person.name = name
    # quatre influences au plus, somme 1
    bpy.ops.object.vertex_group_limit_total(group_select_mode="ALL", limit=4)
    bpy.ops.object.vertex_group_normalize_all(group_select_mode="ALL", lock_active=False)
    # les pieds au sol
    low = min(v.co.z for v in person.data.vertices)
    for data in (person.data, rig.data):
        data.transform(Matrix.Translation((0, 0, -low)))
    return person, rig


def bag_image(name, colors):
    """Trois bandes de couleur unie : sac, poche, bretelles (UV en x)."""
    path = os.path.join(bpy.app.tempdir, f"{name}_sac.png")
    img = bpy.data.images.new("sac", 24, 8, alpha=True)
    px = np.ones((8, 24, 4), dtype=np.float32)
    for k, c in enumerate(colors):
        px[:, 8 * k:8 * k + 8, :3] = c
    img.pixels.foreach_set(px.ravel())
    img.filepath_raw, img.file_format = path, "PNG"
    img.save()
    return path


def add_backpack(person, rig, name):
    """Cartable sur le dos, porté par `spine_03` ; bretelles sur les épaules."""
    bag_rgb, pocket_rgb, strap_rgb, (w, h, d) = BAGS[name]
    bones = rig.data.bones
    low, high = bones["spine_02"].head_local.z, bones["neck_01"].head_local.z
    arm = abs(bones["upperarm_l"].head_local.x)
    # Le dos : peau et habit seulement (pas la queue de cheval).
    names = [m.name.split(".")[0] for m in person.data.materials]
    body = {i for q in person.data.polygons if names[q.material_index] in ("peau", "habit") for i in q.vertices}
    verts = [person.data.vertices[i].co.copy() for i in sorted(body)]

    def back_y(x, z, r=0.04):
        ys = [c.y for c in verts if abs(c.x - x) < r and abs(c.z - z) < r]
        return max(ys) if ys else None

    def front_y(x, z, r=0.03):
        ys = [c.y for c in verts if abs(c.x - x) < r and abs(c.z - z) < r]
        return min(ys) if ys else None

    # Haut du sac sous les omoplates, bas vers la taille.
    top = high - 0.075
    bottom = top - h
    back = max(back_y(0, z) or 0 for z in (bottom + 0.03, (top + bottom) / 2, top - 0.03))
    bm = bmesh.new()
    uv_of = {}

    def box(x0, x1, y0, y1, z0, z1, band, bevel=0.0):
        made = bmesh.ops.create_cube(bm, size=1.0)["verts"]
        for v in made:
            v.co = Vector(((x0 + x1) / 2 + v.co.x * (x1 - x0), (y0 + y1) / 2 + v.co.y * (y1 - y0), (z0 + z1) / 2 + v.co.z * (z1 - z0)))
        faces = {f for v in made for f in v.link_faces}
        if bevel:
            edges = {e for f in faces for e in f.edges}
            res = bmesh.ops.bevel(bm, geom=list(edges) + made, offset=bevel, segments=2, affect="EDGES", profile=0.5)
            faces |= set(res["faces"])
            faces = {f for f in faces if f.is_valid} | {f for v in res["verts"] for f in v.link_faces}
        for f in faces:
            uv_of[f] = band

    # Corps du sac (arrondi), poche avant, rabat.
    y0 = back + 0.006
    box(-w / 2, w / 2, y0, y0 + d, bottom, top, 0, bevel=min(w, d) * 0.28)
    box(-w * 0.36, w * 0.36, y0 + d - 0.01, y0 + d + 0.04, bottom + 0.03, bottom + h * 0.5, 1, bevel=0.012)
    box(-w * 0.42, w * 0.42, y0 + d * 0.15, y0 + d + 0.012, top - h * 0.22, top + 0.008, 2, bevel=0.01)
    # Bretelles : du haut du sac, par-dessus l'épaule, jusqu'à la poitrine.
    for side in (-1, 1):
        x = side * arm * 0.52
        ridge = [c.z for c in verts if abs(c.x - x) < 0.015 and c.z < high + 0.02 and abs(c.y) < 0.08]
        crest = max(ridge) if ridge else high
        chest = crest - 0.13
        fy = front_y(x, chest) or -0.08
        path = [Vector((x, y0 + 0.02, top - 0.02)), Vector((x, 0.01, crest + 0.012)), Vector((x, fy - 0.008, chest))]
        for a, b in zip(path, path[1:]):
            axis = (b - a).normalized()
            side_v = Vector((1, 0, 0))
            normal = axis.cross(side_v).normalized()
            ring = []
            for p in (a, b):
                for sx, sn in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
                    ring.append(bm.verts.new(p + side_v * sx * 0.019 + normal * sn * 0.006))
            for k in range(4):
                q = bm.faces.new((ring[k], ring[(k + 1) % 4], ring[4 + (k + 1) % 4], ring[4 + k]))
                uv_of[q] = 2
    bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
    layer = bm.loops.layers.uv.new("source")
    # Chaque face prend un petit carré dans la bande de sa couleur (des UV
    # sans surface ne se cuisent pas).
    for f in bm.faces:
        band = uv_of.get(f, 0)
        n = f.normal
        for loop in f.loops:
            c = loop.vert.co
            a, b = (c.y, c.z) if abs(n.x) > max(abs(n.y), abs(n.z)) else (c.x, c.z) if abs(n.y) >= abs(n.z) else (c.x, c.y)
            loop[layer].uv = ((band * 8 + 1 + (a * 20) % 6) / 24, (1 + (b * 20) % 6) / 8)
    mesh = bpy.data.meshes.new("sac")
    bm.to_mesh(mesh)
    bm.free()
    bag = bpy.data.objects.new("sac", mesh)
    bpy.context.scene.collection.objects.link(bag)
    group = bag.vertex_groups.new(name="spine_03")
    group.add(list(range(len(mesh.vertices))), 1.0, "REPLACE")
    bag.data.materials.append(material("sac", bag_image(name, (bag_rgb, pocket_rgb, strap_rgb)), "sac", None))
    select(person, bag)
    bpy.ops.object.join()
    return person


def drop_hidden(person):
    """Retire ce qu'on ne voit jamais : bouche et peau sous l'habit."""
    mesh = person.data
    names = [m.name.split(".")[0] for m in mesh.materials]
    solid = [tuple(q.vertices) for q in mesh.polygons if names[q.material_index] not in ("cheveux", "sourcils")]
    tree = BVHTree.FromPolygons([v.co for v in mesh.vertices], solid)
    n = 64
    sphere = [Vector((math.cos(i * 2.399963) * math.sqrt(1 - z * z), math.sin(i * 2.399963) * math.sqrt(1 - z * z), z))
              for i in range(n) for z in [1 - (2 * i + 1) / n]]
    hidden = []
    for q in mesh.polygons:
        if names[q.material_index] != "peau":  # les habits s'entrecroisent : on n'y touche pas
            continue
        normal, start = q.normal, q.center + q.normal * 0.0012
        rays = [d for d in sphere if d.dot(normal) > 0.1]
        if sum(tree.ray_cast(start, d, 3.0)[0] is None for d in rays) < 2:
            hidden.append(q.index)
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.faces.ensure_lookup_table()
    bmesh.ops.delete(bm, geom=[bm.faces[i] for i in hidden], context="FACES")
    bm.to_mesh(mesh)
    bm.free()


def keep_eyes(person):
    """Groupe « garde » : les yeux et leur tour, épargnés par la simplification."""
    names = [m.name.split(".")[0] for m in person.data.materials]
    eyes = {v for q in person.data.polygons if names[q.material_index] == "yeux" for v in q.vertices}
    kd = KDTree(len(eyes))
    for v in eyes:
        kd.insert(person.data.vertices[v].co, v)
    kd.balance()
    group = person.vertex_groups.new(name="garde")
    for v in person.data.vertices:
        d = kd.find(v.co)[2]
        if d < 0.02:
            group.add([v.index], 1 - d / 0.02, "REPLACE")


def unwrap(person):
    """Atlas : les îlots d'origine, à échelle égale ; visage grossi."""
    layer = person.data.uv_layers.new(name="atlas")
    person.data.uv_layers.active = layer
    # Les pièces partagent le carré 0..1 : on les écarte, sinon l'empilement
    # (îlots superposés, utile aux mèches) les confondrait.
    # Chaque pièce garde ses îlots et prend une échelle proportionnelle à sa
    # surface réelle (visage et mains doublés).
    count = len(person.data.materials)
    area, flat = [1e-9] * count, [1e-9] * count
    person.data.calc_loop_triangles()
    for t in person.data.loop_triangles:
        a, b, c = (layer.data[i].uv for i in t.loops)
        area[t.material_index] += t.area
        flat[t.material_index] += abs((b - a).cross(c - a)) / 2
    boost = {"peau": 1.5, "yeux": 1.5, "sourcils": 1.5}
    scale = [math.sqrt(area[i] / flat[i]) * boost.get(m.name.split(".")[0], 1.0) for i, m in enumerate(person.data.materials)]
    for poly in person.data.polygons:
        for i in poly.loop_indices:
            uv = layer.data[i].uv
            layer.data[i].uv = (uv.x * scale[poly.material_index] + 20.0 * poly.material_index, uv.y * scale[poly.material_index])
    select(person)
    bpy.ops.object.mode_set(mode="EDIT")
    bpy.ops.mesh.select_all(action="SELECT")
    bpy.ops.uv.select_all(action="SELECT")
    bpy.ops.uv.pack_islands(rotate=True, scale=True, merge_overlap=True, margin_method="FRACTION", margin=0.004)
    bpy.ops.object.mode_set(mode="OBJECT")


def bake(person, name):
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 4
    scene.cycles.device = "CPU"
    scene.render.bake.margin = 32
    results = {}
    for pick, label in ((0, "couleur"), (1, "masque")):
        image = bpy.data.images.new(label, SIZE, SIZE, alpha=False)
        image.colorspace_settings.name = "sRGB" if pick == 0 else "Non-Color"
        for mat in person.data.materials:
            nt = mat.node_tree
            names = mat["sorties"]
            nt.links.new(nt.nodes[names[pick]].outputs[0], nt.nodes[names[2]].inputs[0])
            target = nt.nodes.get("cible") or nt.nodes.new("ShaderNodeTexImage")
            target.name = "cible"
            target.image = image
            nt.nodes.active = target
        select(person)
        bpy.ops.object.bake(type="EMIT", use_clear=True)
        suffix = "" if pick == 0 else "_masque"
        scene.render.image_settings.file_format = "JPEG"
        scene.render.image_settings.quality = 88
        scene.view_settings.view_transform = "Standard" if pick == 0 else "Raw"
        image.save_render(os.path.join(OUT, f"{name}{suffix}.jpg"), scene=scene)
        results[label] = image
    return results


def tris(obj):
    obj.data.calc_loop_triangles()
    return len(obj.data.loop_triangles)


def lods(person):
    person.data.uv_layers.remove(person.data.uv_layers["source"])
    person.data.materials.clear()
    out = []
    for i, budget in enumerate(LODS):
        obj = person.copy()
        obj.data = person.data.copy()
        bpy.context.scene.collection.objects.link(obj)
        obj.name = obj.data.name = f"lod{i}"
        select(obj)
        mod = obj.modifiers.new("d", "DECIMATE")
        if i < 2:
            mod.vertex_group, mod.invert_vertex_group, mod.vertex_group_factor = "garde", True, 1.5
        obj.modifiers.move(len(obj.modifiers) - 1, 0)
        for _ in range(3):
            mod.ratio = min(1.0, mod.ratio * budget / max(1, evaluated_tris(obj)))
        bpy.ops.object.modifier_apply(modifier="d")
        obj.vertex_groups.remove(obj.vertex_groups["garde"])
        bpy.ops.object.vertex_group_limit_total(group_select_mode="ALL", limit=4)
        bpy.ops.object.vertex_group_normalize_all(group_select_mode="ALL", lock_active=False)
        out.append(obj)
    bpy.data.objects.remove(person)
    return out


def evaluated_tris(obj):
    dg = bpy.context.evaluated_depsgraph_get()
    e = obj.evaluated_get(dg)
    m = e.to_mesh()
    m.calc_loop_triangles()
    n = len(m.loop_triangles)
    e.to_mesh_clear()
    return n


# --------------------------------------------------------------- mouvements

def smooth(t):
    t = min(max(t, 0.0), 1.0)
    return t * t * (3 - 2 * t)


def curve(t, points):
    """Courbe périodique lissée passant par `points` (temps 0..1, valeur)."""
    t %= 1.0
    points = [(points[-1][0] - 1, points[-1][1])] + points + [(points[0][0] + 1, points[0][1])]
    for (a, va), (b, vb) in zip(points, points[1:]):
        if a <= t <= b:
            return va + (vb - va) * smooth((t - a) / (b - a))
    return points[-1][1]


class Poser:
    """Poses dans l'espace du squelette : angles autour des axes du corps."""

    def __init__(self, rig):
        self.rig = rig
        self.rest = {b.name: b.matrix_local.copy() for b in rig.data.bones}
        self.head = {n: m.translation.copy() for n, m in self.rest.items()}
        for b in rig.pose.bones:
            b.rotation_mode = "QUATERNION"
        self.hip = self.head["thigh_l"].z
        self.thigh = (self.head["calf_l"] - self.head["thigh_l"]).length
        self.shin = (self.head["foot_l"] - self.head["calf_l"]).length
        self.ankle = self.head["foot_l"].z
        self.toe = -(self.head["ball_l"].y - self.head["foot_l"].y)
        self.heel = 0.38 * self.toe
        self.leg = self.thigh + self.shin
        self.reset()

    def reset(self):
        self.spin, self.move = {}, Vector()

    def turn(self, bone, x=0.0, y=0.0, z=0.0):
        """Rotations (degrés) : x = en avant (-) ou arrière, y = côté, z = lacet."""
        q = Quaternion((0, 0, 1), math.radians(z)) @ Quaternion((1, 0, 0), math.radians(x)) @ Quaternion((0, 1, 0), math.radians(y))
        self.spin[bone] = q @ self.spin.get(bone, Quaternion())

    def matrices(self):
        """Position et rotation (repère du squelette) de chaque os posé."""
        done = {}
        for b in self.rig.data.bones:
            q = self.spin.get(b.name, Quaternion())
            if b.parent is None:
                done[b.name] = (q, self.head[b.name].copy())
                continue
            pq, pp = done[b.parent.name]
            pos = pp + pq @ (self.head[b.name] - self.head[b.parent.name])
            if b.name == "pelvis":
                pos = pos + self.move
            done[b.name] = (pq @ q, pos)
        return done

    def leg_ik(self, side, target, pitch, spread=0.0):
        """Cheville en `target`, pied incliné de `pitch` degrés (talon levé > 0)."""
        pose = self.matrices()
        pq, _ = pose["pelvis"]
        hip = pose[f"thigh_{side}"][1]
        rest_thigh = (self.head[f"calf_{side}"] - self.head[f"thigh_{side}"]).normalized()
        rest_shin = (self.head[f"foot_{side}"] - self.head[f"calf_{side}"]).normalized()
        to = target - hip
        dist = min(to.length, self.leg * 0.9995)
        direction = to.normalized()
        # genou vers l'avant (-Y), à peine vers l'extérieur
        out = 1 if side == "l" else -1
        pole = Vector((0.10 * out + spread * out, -1, 0)).normalized()
        axis = (pole - direction * pole.dot(direction)).normalized()
        c = (self.thigh ** 2 + dist ** 2 - self.shin ** 2) / (2 * self.thigh * dist)
        a = math.acos(max(-1, min(1, c)))
        knee = hip + direction * (math.cos(a) * self.thigh) + axis * (math.sin(a) * self.thigh)
        thigh_dir = (knee - hip).normalized()
        shin_dir = (hip + direction * dist - knee).normalized()

        def swing(rest, want, base):
            return (base @ rest).rotation_difference(want) @ base
        tq = swing(rest_thigh, thigh_dir, pq)
        sq = swing(rest_shin, shin_dir, tq)
        fq = Quaternion((1, 0, 0), math.radians(pitch))
        self.spin[f"thigh_{side}"] = pq.inverted() @ tq
        self.spin[f"calf_{side}"] = tq.inverted() @ sq
        self.spin[f"foot_{side}"] = sq.inverted() @ fq

    def key(self, frame):
        for b in self.rig.pose.bones:
            name = b.name
            q = self.spin.get(name, Quaternion())
            r = self.rest[name].to_quaternion()
            b.rotation_quaternion = r.inverted() @ q @ r
            b.keyframe_insert("rotation_quaternion", frame=frame)
            if name == "pelvis":
                b.location = r.inverted() @ self.move
                b.keyframe_insert("location", frame=frame)

    def arm(self, side, forward, elbow, out=7.0, inward=0.0):
        """Bras le long du corps, `forward` et `elbow` en degrés vers l'avant."""
        o = 1 if side == "l" else -1
        pose = self.matrices()
        torso = pose["spine_03"][0]
        clav = pose[f"clavicle_{side}"][0]

        def direction(fore, aside):
            f, a = math.radians(fore), math.radians(aside) * o
            return torso @ Vector((math.sin(a) * math.cos(f), -math.sin(f), -math.cos(a) * math.cos(f)))
        rest_up = (self.head[f"lowerarm_{side}"] - self.head[f"upperarm_{side}"]).normalized()
        rest_low = (self.head[f"hand_{side}"] - self.head[f"lowerarm_{side}"]).normalized()
        uq = (clav @ rest_up).rotation_difference(direction(forward, out)) @ clav
        lq = (uq @ rest_low).rotation_difference(direction(forward + elbow, out - inward)) @ uq
        self.spin[f"upperarm_{side}"] = clav.inverted() @ uq
        self.spin[f"lowerarm_{side}"] = uq.inverted() @ lq


def pelvis_heights(p, speed, period, stance, lift, **_):
    """Hauteur du bassin sur un cycle : la jambe d'appui reste presque tendue
    (pendule inversé) ; en course, le corps monte entre deux appuis."""
    run, stride, n = stance < 0.5, speed * period, 240
    most = (0.965 if run else 0.998) * p.leg
    z = np.full(n, np.nan)
    for i in range(n):
        for side, phase in (("l", i / n), ("r", i / n + 0.5)):
            if phase % 1.0 <= stance:
                at, _pitch = foot(p, side, phase % 1.0, stride, stance, lift, run)
                top = at.z + math.sqrt(max(most ** 2 - at.y ** 2, 0.0))
                z[i] = top if np.isnan(z[i]) else min(z[i], top)
    known = np.flatnonzero(~np.isnan(z))
    z = np.interp(np.arange(n), np.concatenate([known - n, known, known + n]), np.tile(z[known], 3))
    if run:
        mid = 2 * np.pi * 2 * (np.arange(n) / n - stance / 2)
        z = np.minimum(z, np.median(z)) * 0.5 + np.median(z) * 0.5 - 0.035 * p.leg * np.cos(mid)
    k = np.exp(-np.linspace(-2, 2, 41 if run else 21) ** 2)
    smooth_z = np.convolve(np.tile(z, 3), k / k.sum(), "same")[n:2 * n]
    return lambda t: float(np.interp((t % 1.0) * n, np.arange(n + 1), np.append(smooth_z, smooth_z[0]))) - p.hip


def gait(poser, t, height, speed, period, stance, lift, swing_arm, lean, elbow):
    """Une image de marche ou de course, `t` dans 0..1 (talon gauche à 0)."""
    p = poser
    p.reset()
    stride = speed * period
    run = stance < 0.5
    sway = 0.016 * p.leg * math.sin(2 * math.pi * (t - 0.05)) * (0.4 if run else 1.0)
    p.move = Vector((sway, 0, height(t)))
    yaw = 5.0 * math.cos(2 * math.pi * t) * (1.3 if run else 1.0)
    p.turn("pelvis", x=lean * 0.35, z=-yaw)
    p.turn("spine_01", x=lean * 0.4, z=yaw * 0.6)
    p.turn("spine_02", x=lean * 0.25, z=yaw * 0.7)
    p.turn("spine_03", z=yaw * 0.6)
    p.turn("neck_01", x=-lean * 0.5, z=-yaw * 0.5)
    p.turn("head", x=-lean * 0.4, z=-yaw * 0.4)
    for side, phase in (("l", t), ("r", t + 0.5)):
        target, pitch = foot(p, side, phase % 1.0, stride, stance, lift, run)
        p.leg_ik(side, target, pitch)
        # le bras avance avec la jambe opposée
        angle = -swing_arm * math.cos(2 * math.pi * (phase % 1.0))
        p.arm(side, angle + (4 if not run else -8), elbow + max(0.0, angle) * 0.5, inward=0 if not run else 18)


def foot(p, side, t, stride, stance, lift, run):
    """Cheville et inclinaison du pied. En appui, le point d'appui recule à
    vitesse constante : le pied ne glisse pas."""
    x = p.head[f"foot_{side}"].x * 0.55
    strike = -22.0 if not run else -4.0
    off = 58.0 if not run else 58.0
    mid_y = (0.0 if run else 0.06) * p.leg  # appui centré un peu derrière la hanche
    anchor = lambda u: mid_y + stride * (u - stance / 2)  # noqa: E731

    def placed(u, pitch):
        """Cheville pour un pied posé à `u` dans l'appui."""
        a = math.radians(pitch)
        y = anchor(u)
        if pitch < 0:  # sur le talon
            dy, dz = -p.heel, p.ankle
            return Vector((x, y + p.heel + dy * math.cos(a) - dz * math.sin(a), dy * math.sin(a) + dz * math.cos(a)))
        dy, dz = p.toe, p.ankle  # sur l'avant du pied
        return Vector((x, y - p.toe + dy * math.cos(a) - dz * math.sin(a), dy * math.sin(a) + dz * math.cos(a)))

    def pitch_at(u):
        s = u / stance
        if s < 0.18:
            return strike * (1 - smooth(s / 0.18))
        if s < 0.55:
            return 0.0
        return off * smooth((s - 0.55) / 0.45) ** 1.3

    if t <= stance:
        pitch = pitch_at(t)
        return placed(t, pitch), pitch
    s = (t - stance) / (1 - stance)
    a, b = placed(stance, off), placed(0.0, strike)
    span = 1 - stance
    # Hermite : mêmes vitesses qu'à l'appui aux deux bouts
    eps = 0.01
    va = (placed(stance, pitch_at(stance)) - placed(stance - eps, pitch_at(stance - eps))) / eps * span
    vb = (placed(eps, pitch_at(eps)) - placed(0.0, strike)) / eps * span
    va, vb = va * 0.6, vb * 0.6
    h = (2 * s ** 3 - 3 * s ** 2 + 1, s ** 3 - 2 * s ** 2 + s, -2 * s ** 3 + 3 * s ** 2, s ** 3 - s ** 2)
    target = a * h[0] + va * h[1] + b * h[2] + vb * h[3]
    target.z = max(target.z, p.ankle * 0.9) + lift * p.leg * math.sin(math.pi * s) ** 2 * (1 - 0.45 * s)
    pitch = off + (strike - off) * smooth(s / 0.85) + (14 if run else 0) * math.sin(math.pi * s)
    return target, pitch


def idle(p, t, phone=False):
    p.reset()
    w = math.sin(2 * math.pi * t)
    p.move = Vector((0.014 * p.leg * w, 0, p.leg * 0.992 + p.ankle - p.hip))
    p.turn("pelvis", y=-1.2 * w)
    breath = 0.8 * math.sin(4 * math.pi * t)
    p.turn("spine_02", x=breath * 0.5 + (3 if phone else 0))
    p.turn("neck_01", x=14 if phone else 0)
    p.turn("head", x=14 if phone else 2, z=0 if phone else 16 * curve(t, [(0.1, 0), (0.3, 1), (0.5, 0), (0.75, -1), (0.9, 0)]))
    for side, out in (("l", 1), ("r", -1)):
        at = p.head[f"foot_{side}"].copy()
        at.x *= 0.75
        at.y += 0.02 * out
        p.leg_ik(side, at, 0.0)
        if phone and side == "r":
            p.arm(side, 14 + breath, 112, inward=22)
        else:
            p.arm(side, 1 + breath, 12)


def sit(p, t):
    """Assis sur un banc de 45 cm (proportionné à la jambe)."""
    p.reset()
    seat = 0.50 * p.leg + p.ankle
    p.move = Vector((0, 0, seat - p.hip))
    breath = math.sin(4 * math.pi * t)
    p.turn("pelvis", x=-10)
    p.turn("spine_01", x=6)
    p.turn("spine_02", x=8 + breath * 0.5)
    p.turn("head", z=14 * math.sin(2 * math.pi * t))
    for side, out in (("l", 1), ("r", -1)):
        at = p.head[f"foot_{side}"].copy()
        at.y -= p.thigh * 0.93
        p.leg_ik(side, at, 0.0, spread=0.12)
        p.arm(side, 22, 48, inward=10)


def animate(rig, speed, child, senior):
    """Crée les cinq mouvements ; renvoie leurs mesures."""
    p = Poser(rig)
    rig.animation_data_create()
    whole = lambda seconds: round(seconds * FPS) / FPS  # noqa: E731  images entières
    k = math.sqrt(p.leg / 0.83)  # jambe adulte de référence
    walk_period = whole((1.0 + (0.06 if senior else 0)) * k)
    walk = dict(speed=speed, period=walk_period, stance=0.64 if senior else 0.62, lift=0.055 if senior else 0.075,
                swing_arm=13 if senior else 21, lean=7 if senior else 3, elbow=24 if senior else 16)
    run = dict(speed=(2.6 if child else 2.0 if senior else 2.9) , period=whole(0.72 * k), stance=0.40, lift=0.20,
               swing_arm=34, lean=9, elbow=78)
    stats = {}
    for label, length, frame in (("marche", walk_period, None), ("course", run["period"], None), ("attente", 4.0, idle),
                                 ("telephone", 4.0, lambda q, t: idle(q, t, True)), ("assis", 4.0, sit)):
        action = bpy.data.actions.new(label)
        rig.animation_data.action = action
        count = round(length * FPS) if length < 2 else 24
        spec = walk if label == "marche" else run
        high = None if frame else pelvis_heights(p, **spec)
        for i in range(count + 1):
            t = i / count
            frame(p, t) if frame else gait(p, t, high, **spec)
            p.key(i)
        stats[label] = {"duree_s": round(length, 4), "images": count}
        if not frame:
            stats[label] |= {"vitesse_m_s": round(spec["speed"], 2), "foulee_m": round(spec["speed"] * length, 3)}
        for fc in fcurves(action):
            for kp in fc.keyframe_points:
                kp.interpolation = "LINEAR"
        # attitudes lentes : une clé toutes les cinq images
        for fc in fcurves(action):
            for kp in fc.keyframe_points:
                kp.co.x *= length * FPS / count
            fc.update()
        action.use_frame_range, action.frame_start, action.frame_end = True, 0, round(length * FPS)
        track = rig.animation_data.nla_tracks.new()
        track.name = label
        track.strips.new(label, 0, action)
        rig.animation_data.action = None
    return stats


def fcurves(action):
    for layer in action.layers:
        for strip in layer.strips:
            for bag in strip.channelbags:
                yield from bag.fcurves


def main():
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, "personnages.json")
    table = json.load(open(path)) if os.path.exists(path) else {}
    for name, spec in SPECS.items():
        if ONLY and name not in ONLY:
            continue
        person, rig = build(name)
        if name in BAGS:
            add_backpack(person, rig, name)
        full, tall = tris(person), max(v.co.z for v in person.data.vertices)
        drop_hidden(person)
        keep_eyes(person)
        unwrap(person)
        bake(person, name)
        levels = lods(person)
        stats = animate(rig, spec[-1], spec[1] < 0.25, spec[1] > 0.85)
        bpy.context.scene.render.fps = FPS
        select(rig, *levels)
        bpy.ops.export_scene.gltf(filepath=os.path.join(OUT, f"{name}.glb"), use_selection=True, export_materials="NONE",
                                  export_animation_mode="NLA_TRACKS", export_force_sampling=False, export_def_bones=False,
                                  export_optimize_animation_size=True, export_yup=True)
        counts = [tris(o) for o in levels]
        table[name] = {"taille_m": round(tall, 3), "triangles": counts, "os": len(rig.data.bones), "mouvements": stats}
        print("PERSONNE", name, round(tall, 2), full, counts, len(rig.data.bones), json.dumps(stats), flush=True)
    json.dump(dict(sorted(table.items())), open(path, "w"), indent=1, ensure_ascii=False)
    open(path, "a").write("\n")


main()
