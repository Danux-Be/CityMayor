"""Textures urbaines de CityMayor : façades, toits, routes, trottoirs (Blender, sans interface).

    python3 tools/blender/fetch_urban_sources.py
    blender -b --factory-startup --python tools/blender/make_buildings.py -- crates/render/assets/urban

Chaque couche est une texture **répétable** de 1024², rendue en vue
orthographique à partir de vraie géométrie (fenêtres en retrait, appuis,
encadrements, volets, balcons, vitrines, marquages routiers) posée sur des
photos CC0 de Poly Haven (voir `sources/README.md`). Le relief est donc cuit
dans la texture : ombres sous les appuis, tableaux des fenêtres, etc.

Le jeu assemble ensuite les bâtiments (crates/render/src/urban.rs) : murs,
toits et trottoirs prennent ces couches dans un tableau de textures, avec des
coordonnées en mètres divisées par la taille de répétition de la couche
(`LAYERS` ci-dessous ↔ `urban::LAYERS`, même ordre).

Repère d'une cellule : X vers la droite, Y vers le haut de l'image (le haut
du mur pour une façade), Z vers la caméra. Les éléments qui débordent d'un
bord (poteaux d'usine) sont dupliqués sur le bord opposé : la texture se
raccorde sans couture.
"""

import math
import os
import random
import subprocess
import sys

import bpy

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCES = os.path.join(HERE, "sources", "urban")
ARGS = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
OUT_DIR = os.path.abspath(ARGS[0] if ARGS else "urban")
SIZE = 1024
# Débord de la géométrie hors cadre : sans lui, le filtre de pixel mélange le
# fond aux pixels du bord et chaque répétition montre une couture claire.
M = 0.3

# (fichier, largeur m, hauteur m) — même ordre que `urban::LAYERS` en Rust.
LAYERS = [
    ("00_brique_fenetres", 6.0, 6.0),
    ("01_brique", 6.0, 6.0),
    ("02_enduit_fenetres", 6.0, 6.0),
    ("03_enduit", 6.0, 6.0),
    ("04_bardage_fenetres", 6.0, 6.0),
    ("05_bardage", 6.0, 6.0),
    ("06_immeuble", 6.0, 6.0),
    ("07_vitrine", 6.0, 4.5),
    ("08_bureaux", 6.0, 6.0),
    ("09_industrie", 8.0, 8.0),
    ("10_tuiles", 4.0, 4.0),
    ("11_ardoises", 4.0, 4.0),
    ("12_toit_tole", 4.0, 4.0),
    ("13_toit_plat", 8.0, 8.0),
    ("14_asphalte", 8.0, 8.0),
    ("15_marquage", 2.0, 2.0),
    ("16_trottoir", 4.0, 4.0),
    ("17_beton", 4.0, 4.0),
    ("18_pelouse", 6.0, 6.0),
    ("19_porte", 1.6, 2.8),
    ("20_chemin", 6.0, 6.0),
    ("21_chantier", 6.0, 6.0),
    ("22_fleche", 3.5, 7.0),
    ("23_glissiere", 4.0, 0.32),
    ("24_balise", 2.0, 1.0),
    ("25_palissade", 2.5, 2.0),
    ("26_lampe", 1.0, 1.0),
    ("27_villa", 6.0, 6.0),
    ("28_panneaux_beton", 6.0, 6.0),
    ("29_moderne", 6.0, 6.0),
    ("30_panneaux", 2.0, 2.0),
    ("31_feux", 1.0, 1.0),
    ("32_brique_claire", 6.0, 6.0),
    ("33_loft", 6.0, 6.0),
    ("34_colombage", 6.0, 6.0),
    ("35_pierre_taille", 6.0, 6.0),
    ("36_mur_rideau", 6.0, 6.0),
    ("37_lames", 6.0, 6.0),
    ("38_beton_grille", 6.0, 6.0),
    ("39_hotel", 6.0, 6.0),
    ("40_vitrine_moderne", 6.0, 4.5),
    ("41_vitrine_bois", 6.0, 4.5),
    ("42_quai", 8.0, 8.0),
    ("43_sandwich", 4.0, 4.0),
    ("44_usine_brique", 6.0, 6.0),
    ("45_enseignes", 4.0, 4.0),
    ("46_solaire", 2.0, 3.2),
    ("47_zinc", 4.0, 4.0),
    ("48_bardeaux", 4.0, 4.0),
    ("49_cedre", 4.0, 4.0),
    ("50_pierre", 4.0, 4.0),
    ("51_pictos_services", 4.0, 4.0),
]

# Taille réelle (m) des photos Poly Haven : on les répète un nombre entier de
# fois par cellule pour que la couche reste raccordable.
SOURCE_SIZE = {
    "brick_wall_001": 3.0, "painted_plaster_wall": 2.0, "brown_planks_07": 1.0,
    "plaster_grey_04": 1.5, "rectangular_facade_tiles": 2.0, "corrugated_iron_02": 2.7,
    "clay_roof_tiles_02": 2.5, "roof_slates_02": 3.0, "box_profile_metal_sheet": 2.0,
    "gravel_concrete": 2.12, "asphalt_02": 3.0, "square_concrete_pavers": 1.8,
    "concrete_wall_008": 2.71, "leafy_grass": 2.0, "gravel_road": 2.0, "muddy_tracks": 2.25, "asphalt_04": 4.0,
    "concrete_slab_wall": 2.3, "dark_planks": 2.0,
    "red_bricks_04": 2.5, "factory_brick": 1.5, "plastered_wall_03": 4.0,
    "synthetic_wood": 2.0, "rustic_stone_wall": 2.0,
    "grey_roof_tiles": 2.0, "exterior_wall_cladding": 2.0,
}


# ------------------------------------------------------------------ scène

def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.device = "CPU"
    scene.cycles.samples = 48
    try:
        scene.cycles.use_denoising = True
    except AttributeError:
        pass
    scene.render.film_transparent = False
    scene.view_settings.view_transform = "Standard"
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"

    # Éclairage : ciel uniforme seul (rendu ≈ albédo, avec l'occlusion des
    # creux). Pas de soleil cuit : le relief vient de la carte de détail et
    # c'est le soleil du jeu, selon l'heure, qui le fait ressortir.
    world = bpy.data.worlds.new("ciel")
    world.use_nodes = True
    bg = next(n for n in world.node_tree.nodes if n.type == "BACKGROUND")
    bg.inputs["Color"].default_value = (1, 1, 1, 1)
    bg.inputs["Strength"].default_value = 1.0
    scene.world = world
    return scene


def detail_pass(scene):
    """Remplace chaque matériau par une émission qui encode le détail :
    R, G = normale (X à droite, Y en haut de l'image, ramenés dans 0..1),
    B = rugosité. Rendu sans transformation de couleur (valeurs linéaires).
    """
    for mat in bpy.data.materials:
        if not mat.use_nodes:
            continue
        nt = mat.node_tree
        bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
        out = next((n for n in nt.nodes if n.type == "OUTPUT_MATERIAL"), None)
        if bsdf is None or out is None:
            continue
        if bsdf.inputs["Normal"].is_linked:
            normal = bsdf.inputs["Normal"].links[0].from_socket
        else:
            normal = nt.nodes.new("ShaderNodeNewGeometry").outputs["Normal"]
        if bsdf.inputs["Roughness"].is_linked:
            rough = bsdf.inputs["Roughness"].links[0].from_socket
        else:
            value = nt.nodes.new("ShaderNodeValue")
            value.outputs[0].default_value = bsdf.inputs["Roughness"].default_value
            rough = value.outputs[0]
        packed = nt.nodes.new("ShaderNodeVectorMath")
        packed.operation = "MULTIPLY_ADD"
        nt.links.new(normal, packed.inputs[0])
        packed.inputs[1].default_value = (0.5, 0.5, 0.5)
        packed.inputs[2].default_value = (0.5, 0.5, 0.5)
        sep = nt.nodes.new("ShaderNodeSeparateXYZ")
        nt.links.new(packed.outputs["Vector"], sep.inputs["Vector"])
        comb = nt.nodes.new("ShaderNodeCombineColor")
        nt.links.new(sep.outputs["X"], comb.inputs[0])
        nt.links.new(sep.outputs["Y"], comb.inputs[1])
        nt.links.new(rough, comb.inputs[2])
        emit = nt.nodes.new("ShaderNodeEmission")
        nt.links.new(comb.outputs["Color"], emit.inputs["Color"])
        emit.inputs["Strength"].default_value = 1.0
        nt.links.new(emit.outputs["Emission"], out.inputs["Surface"])
    scene.world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.0
    # « Standard » : le fichier est encodé en sRGB ; le jeu le charge comme
    # une texture sRGB et retrouve donc les valeurs linéaires.
    scene.view_settings.view_transform = "Standard"
    scene.cycles.samples = 16
    try:
        scene.cycles.use_denoising = False
    except AttributeError:
        pass


def camera(scene, w, h):
    cam = bpy.data.cameras.new("cam")
    cam.type = "ORTHO"
    cam.ortho_scale = max(w, h)
    obj = bpy.data.objects.new("cam", cam)
    obj.location = (w / 2, h / 2, 20)
    scene.collection.objects.link(obj)
    scene.camera = obj
    # Pixels carrés en mètres ; on redimensionne en 1024² après le rendu.
    scale = SIZE / max(w, h)
    scene.render.resolution_x = round(w * scale)
    scene.render.resolution_y = round(h * scale)
    scene.render.resolution_percentage = 100


# -------------------------------------------------------------- matériaux

def photo(name, cell_w, cell_h, tint=(1, 1, 1), saturation=1.0, value=1.0, roughness=0.8,
          normal_strength=1.0):
    """Matériau photo répété un nombre entier de fois dans la cellule."""
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Roughness"].default_value = roughness
    coords = nt.nodes.new("ShaderNodeTexCoord")
    mapping = nt.nodes.new("ShaderNodeMapping")
    size = SOURCE_SIZE[name]
    mapping.inputs["Scale"].default_value = (
        max(1, round(cell_w / size)) / cell_w,
        max(1, round(cell_h / size)) / cell_h,
        1,
    )
    nt.links.new(coords.outputs["Object"], mapping.inputs["Vector"])

    diff = nt.nodes.new("ShaderNodeTexImage")
    diff.image = bpy.data.images.load(os.path.join(SOURCES, f"{name}_diff.jpg"))
    nt.links.new(mapping.outputs["Vector"], diff.inputs["Vector"])
    hsv = nt.nodes.new("ShaderNodeHueSaturation")
    hsv.inputs["Saturation"].default_value = saturation
    hsv.inputs["Value"].default_value = value
    nt.links.new(diff.outputs["Color"], hsv.inputs["Color"])
    mix = nt.nodes.new("ShaderNodeMix")
    mix.data_type = "RGBA"
    mix.blend_type = "MULTIPLY"
    mix.inputs["Factor"].default_value = 1.0
    nt.links.new(hsv.outputs["Color"], mix.inputs["A"])
    mix.inputs["B"].default_value = (*tint, 1)
    nt.links.new(mix.outputs["Result"], bsdf.inputs["Base Color"])

    nor = nt.nodes.new("ShaderNodeTexImage")
    nor.image = bpy.data.images.load(os.path.join(SOURCES, f"{name}_nor.jpg"))
    nor.image.colorspace_settings.name = "Non-Color"
    nt.links.new(mapping.outputs["Vector"], nor.inputs["Vector"])
    nmap = nt.nodes.new("ShaderNodeNormalMap")
    # Nos plans font face à +Z avec X à droite et Y en haut : l'espace objet
    # y est l'espace tangent de la photo (et nos maillages n'ont pas d'UV).
    nmap.space = "OBJECT"
    nmap.inputs["Strength"].default_value = normal_strength
    nt.links.new(nor.outputs["Color"], nmap.inputs["Color"])
    nt.links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    return mat


def flat(name, color, roughness=0.6, metallic=0.0):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bsdf = next(n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Base Color"].default_value = (*color, 1)
    bsdf.inputs["Roughness"].default_value = roughness
    bsdf.inputs["Metallic"].default_value = metallic
    return mat


def glass(name="vitre", top=(0.32, 0.38, 0.44), bottom=(0.05, 0.065, 0.08)):
    """Vitre vue de face : sombre en bas, reflet du ciel en haut (dégradé)."""
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Roughness"].default_value = 0.12
    coords = nt.nodes.new("ShaderNodeTexCoord")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(coords.outputs["Generated"], sep.inputs["Vector"])
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].position = 0.25
    ramp.color_ramp.elements[0].color = (*bottom, 1)
    ramp.color_ramp.elements[1].position = 1.0
    ramp.color_ramp.elements[1].color = (*top, 1)
    nt.links.new(sep.outputs["Y"], ramp.inputs["Fac"])
    nt.links.new(ramp.outputs["Color"], bsdf.inputs["Base Color"])
    return mat


# ------------------------------------------------------------- géométrie

def box(name, x0, y0, z0, x1, y1, z1, mat):
    """Pavé aligné sur les axes."""
    mesh = bpy.data.meshes.new(name)
    v = [(x0, y0, z0), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0),
         (x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)]
    f = [(0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4), (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7)]
    mesh.from_pydata(v, [], f)
    obj = bpy.data.objects.new(name, mesh)
    obj.data.materials.append(mat)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def quad(name, pts, mat):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(pts, [], [(0, 1, 2, 3)])
    obj = bpy.data.objects.new(name, mesh)
    obj.data.materials.append(mat)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def wall_with_holes(w, h, holes, mat, depth=0.18, reveal_mat=None):
    """Mur plan (z = 0) percé de trous rectangulaires, avec tableaux en retrait.

    Le mur est découpé en grille selon les bords des trous ; les cases qui ne
    tombent dans aucun trou deviennent des faces. Les tableaux (côtés du
    retrait) reçoivent l'ombre du soleil rasant : c'est ce qui donne de la
    profondeur aux fenêtres vues de face.
    """
    xs = sorted({-M, w + M, *[x for hx0, _, hx1, _ in holes for x in (hx0, hx1)]})
    ys = sorted({-M, h + M, *[y for _, hy0, _, hy1 in holes for y in (hy0, hy1)]})
    verts, faces = [], []
    for i in range(len(xs) - 1):
        for j in range(len(ys) - 1):
            cx, cy = (xs[i] + xs[i + 1]) / 2, (ys[j] + ys[j + 1]) / 2
            if any(hx0 < cx < hx1 and hy0 < cy < hy1 for hx0, hy0, hx1, hy1 in holes):
                continue
            b = len(verts)
            verts += [(xs[i], ys[j], 0), (xs[i + 1], ys[j], 0), (xs[i + 1], ys[j + 1], 0), (xs[i], ys[j + 1], 0)]
            faces.append((b, b + 1, b + 2, b + 3))
    for hx0, hy0, hx1, hy1 in holes:
        for (ax, ay), (bx, by) in (((hx0, hy0), (hx1, hy0)), ((hx1, hy0), (hx1, hy1)),
                                   ((hx1, hy1), (hx0, hy1)), ((hx0, hy1), (hx0, hy0))):
            b = len(verts)
            verts += [(ax, ay, 0), (bx, by, 0), (bx, by, -depth), (ax, ay, -depth)]
            faces.append((b, b + 1, b + 2, b + 3))
    mesh = bpy.data.meshes.new("mur")
    mesh.from_pydata(verts, [], faces)
    obj = bpy.data.objects.new("mur", mesh)
    obj.data.materials.append(mat)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def window(x0, y0, x1, y1, frame, pane, depth=0.18, mullion=True, transom=False, curtain=None,
           rng=None):
    """Fenêtre : vitre au fond du retrait, dormant, meneau, rideau éventuel."""
    t = 0.07
    z = -depth + 0.04
    quad("vitre", [(x0, y0, -depth), (x1, y0, -depth), (x1, y1, -depth), (x0, y1, -depth)], pane)
    if curtain is not None and rng is not None and rng.random() < 0.7:
        drop = (y1 - y0) * rng.uniform(0.15, 0.55)
        quad("rideau", [(x0, y1 - drop, -depth + 0.02), (x1, y1 - drop, -depth + 0.02),
                        (x1, y1, -depth + 0.02), (x0, y1, -depth + 0.02)], curtain)
    # Pièces jointives sans chevauchement : un rayon qui part de l'intérieur
    # d'un autre pavé donne des points noirs aux angles.
    box("dormant_b", x0, y0, -depth, x1, y0 + t, z, frame)
    box("dormant_h", x0, y1 - t, -depth, x1, y1, z, frame)
    box("dormant_g", x0, y0 + t, -depth, x0 + t, y1 - t, z, frame)
    box("dormant_d", x1 - t, y0 + t, -depth, x1, y1 - t, z, frame)
    xm = (x0 + x1) / 2
    ym = y1 - (y1 - y0) * 0.28
    if mullion:
        if transom:
            box("meneau", xm - t / 2, y0 + t, -depth, xm + t / 2, ym - t / 2, z, frame)
            box("meneau", xm - t / 2, ym + t / 2, -depth, xm + t / 2, y1 - t, z, frame)
        else:
            box("meneau", xm - t / 2, y0 + t, -depth, xm + t / 2, y1 - t, z, frame)
    if transom:
        box("traverse", x0 + t, ym - t / 2, -depth, x1 - t, ym + t / 2, z, frame)


def sill(x0, x1, y, mat, depth=0.08):
    box("appui", x0 - 0.06, y - 0.07, -0.02, x1 + 0.06, y, depth, mat)


# ---------------------------------------------------------------- couches

def facade_house(scene, wall, w, h, with_windows, shutters=None, lintel=None, seed=1):
    rng = random.Random(seed)
    frame = flat("dormant", (0.86, 0.86, 0.84), 0.45)
    pane = glass()
    curtain = flat("rideau", (0.80, 0.76, 0.68), 0.9)
    stone = flat("pierre", (0.72, 0.70, 0.66), 0.8)
    holes = []
    if with_windows:
        for floor in range(2):
            for bay in range(2):
                cx, base = 1.5 + 3.0 * bay, 3.0 * floor
                holes.append((cx - 0.62, base + 0.9, cx + 0.62, base + 2.35))
    wall_with_holes(w, h, holes, wall)
    for hx0, hy0, hx1, hy1 in holes:
        window(hx0, hy0, hx1, hy1, frame, pane, transom=True, curtain=curtain, rng=rng)
        sill(hx0, hx1, hy0, stone)
        if lintel is not None:
            box("linteau", hx0 - 0.08, hy1, -0.01, hx1 + 0.08, hy1 + 0.2, 0.03, lintel)
        if shutters is not None:
            for sx0 in (hx0 - 0.6, hx1):
                box("volet", sx0, hy0 - 0.02, 0.0, sx0 + 0.58, hy1 + 0.02, 0.05, shutters)
                for k in range(1, 9):
                    yy = hy0 + (hy1 - hy0) * k / 9
                    box("lame", sx0 + 0.04, yy - 0.012, 0.05, sx0 + 0.54, yy + 0.012, 0.065, shutters)
    # Bandeau d'étage (cordon) : marque les niveaux, cache le raccord.
    if with_windows:
        for y in (0.0, 3.0):
            box("cordon", -M, y, 0, w + M, y + 0.12, 0.04, stone)


def layer_brick(scene, windows):
    wall = photo("brick_wall_001", 6, 6, saturation=0.9)
    lintel = flat("linteau", (0.62, 0.58, 0.52), 0.8)
    facade_house(scene, wall, 6, 6, windows, lintel=lintel, seed=11)


def layer_plaster(scene, windows):
    wall = photo("painted_plaster_wall", 6, 6, saturation=0.2, value=1.08, normal_strength=0.6)
    shutters = flat("volets", (0.36, 0.44, 0.40), 0.6)
    facade_house(scene, wall, 6, 6, windows, shutters=shutters, seed=12)


def layer_siding(scene, windows):
    wall = photo("brown_planks_07", 6, 6, saturation=0.15, value=1.35)
    trim = flat("chambranle", (0.9, 0.9, 0.88), 0.5)
    facade_house(scene, wall, 6, 6, windows, lintel=trim, seed=13)
    for x in (0.0, 6.0):  # planches d'angle (raccord : moitié de chaque côté)
        box("angle", x - 0.08, -M, 0.045, x + 0.08, 6 + M, 0.075, trim)


def layer_apartment(scene):
    rng = random.Random(21)
    wall = photo("plaster_grey_04", 6, 6, tint=(0.95, 0.93, 0.9), saturation=0.4, value=1.1)
    frame = flat("dormant", (0.25, 0.26, 0.27), 0.5)
    pane = glass()
    curtain = flat("rideau", (0.82, 0.78, 0.70), 0.9)
    slab = flat("dalle", (0.80, 0.79, 0.77), 0.7)
    rail = flat("garde-corps", (0.22, 0.23, 0.24), 0.4, 0.6)
    frosted = flat("verre_depoli", (0.62, 0.68, 0.70), 0.3)
    holes = []
    for floor in range(2):
        base = 3.0 * floor
        holes.append((0.65, base + 0.25, 2.35, base + 2.45))   # porte-fenêtre (balcon)
        holes.append((3.75, base + 0.95, 5.25, base + 2.45))   # fenêtre
    wall_with_holes(6, 6, holes, wall)
    for hx0, hy0, hx1, hy1 in holes:
        window(hx0, hy0, hx1, hy1, frame, pane, curtain=curtain, rng=rng)
        if hy0 > 0.5 + 3.0 * (hy0 // 3.0):
            sill(hx0, hx1, hy0, slab)
    for floor in range(2):
        base = 3.0 * floor
        box("balcon", 0.35, base + 0.05, 0, 2.65, base + 0.22, 1.2, slab)
        box("panneau", 0.4, base + 0.22, 1.1, 2.6, base + 1.15, 1.16, frosted)
        box("main_courante", 0.35, base + 1.12, 1.08, 2.65, base + 1.2, 1.2, rail)
        box("bandeau", -M, base, 0, 6 + M, base + 0.08, 0.05, slab)


def layer_shop(scene):
    rng = random.Random(31)
    wall = photo("concrete_wall_008", 6, 4.5, tint=(0.95, 0.94, 0.92), saturation=0.3, value=1.15)
    frame = flat("menuiserie", (0.12, 0.13, 0.14), 0.4, 0.7)
    pane = glass(top=(0.42, 0.46, 0.5), bottom=(0.10, 0.11, 0.12))
    goods = [flat(f"etal{i}", c, 0.8) for i, c in enumerate(
        [(0.7, 0.25, 0.2), (0.85, 0.7, 0.3), (0.3, 0.45, 0.6), (0.85, 0.85, 0.82), (0.35, 0.55, 0.3)])]
    sign = flat("enseigne", (0.16, 0.17, 0.19), 0.5)
    letters = flat("lettres", (0.92, 0.90, 0.85), 0.5)
    awning = flat("store", (0.55, 0.16, 0.14), 0.9)
    stripe = flat("store_raye", (0.92, 0.9, 0.86), 0.9)
    holes = [(0.35, 0.3, 3.65, 3.05), (4.0, 0.0, 5.65, 2.6)]
    wall_with_holes(6, 4.5, holes, wall, depth=0.25)
    # Vitrine : étals colorés derrière le verre (silhouettes de produits).
    for k in range(14):
        x = 0.5 + k * 0.22
        if x + 0.18 > 1.95 and x < 2.05:  # meneau
            continue
        box("produit", x, 0.38, -0.19, x + 0.18, 0.38 + rng.uniform(0.3, 1.2), -0.17, rng.choice(goods))
    window(0.35, 0.3, 3.65, 3.05, frame, pane, depth=0.2, mullion=True)
    # Porte vitrée.
    window(4.0, 0.0, 5.65, 2.6, frame, pane, depth=0.2, mullion=True, transom=True)
    box("seuil", 3.95, 0, 0, 5.7, 0.06, 0.15, frame)
    # Bandeau d'enseigne et lettres stylisées.
    box("bandeau", 0.2, 3.3, 0, 5.8, 4.05, 0.12, sign)
    x = 0.7
    while x < 5.1:
        lw = rng.uniform(0.18, 0.32)
        box("lettre", x, 3.48, 0.12, x + lw, 3.87, 0.14, letters)
        x += lw + rng.uniform(0.06, 0.25)
    # Store banne rayé au-dessus de la vitrine.
    for k in range(12):
        x0 = 0.3 + k * 0.29
        quad("store", [(x0, 3.12, 0.05), (x0 + 0.29, 3.12, 0.05), (x0 + 0.29, 2.75, 0.9), (x0, 2.75, 0.9)],
             awning if k % 2 == 0 else stripe)
    box("socle", -M, 0, 0, 6 + M, 0.3, 0.05, flat("soubassement", (0.35, 0.35, 0.36), 0.8))


def layer_office(scene):
    rng = random.Random(41)
    spandrel = photo("rectangular_facade_tiles", 6, 6, tint=(1.05, 1.05, 1.05), saturation=0.3)
    frame = flat("profil", (0.55, 0.57, 0.6), 0.35, 0.8)
    pane = glass(top=(0.45, 0.55, 0.62), bottom=(0.12, 0.16, 0.2))
    blind = flat("store", (0.75, 0.75, 0.72), 0.8)
    holes = [(-M, 0.85 + 3.0 * f, 6 + M, 2.75 + 3.0 * f) for f in range(2)]
    wall_with_holes(6, 6, holes, spandrel, depth=0.12)
    for hx0, hy0, hx1, hy1 in holes:
        quad("vitre", [(hx0, hy0, -0.12), (hx1, hy0, -0.12), (hx1, hy1, -0.12), (hx0, hy1, -0.12)], pane)
        for k in range(4):
            if rng.random() < 0.6:
                drop = (hy1 - hy0) * rng.uniform(0.1, 0.6)
                quad("store", [(k * 1.5, hy1 - drop, -0.11), (k * 1.5 + 1.5, hy1 - drop, -0.11),
                               (k * 1.5 + 1.5, hy1, -0.11), (k * 1.5, hy1, -0.11)], blind)
        for k in range(5):  # montants (k = 0 et 4 : raccord des deux bords)
            x = k * 1.5
            box("montant", x - 0.04, hy0 + 0.04, -0.12, x + 0.04, hy1 - 0.04, 0.02, frame)
        box("traverse", -M, hy0 - 0.04, -0.12, 6 + M, hy0 + 0.04, 0.02, frame)
        box("traverse", -M, hy1 - 0.04, -0.12, 6 + M, hy1 + 0.04, 0.02, frame)


def layer_industrial(scene):
    wall = photo("corrugated_iron_02", 8, 8, tint=(0.92, 0.95, 0.98), saturation=0.4, value=1.15)
    steel = flat("acier", (0.30, 0.34, 0.38), 0.5, 0.6)
    panel = flat("polycarbonate", (0.70, 0.74, 0.72), 0.3)
    base = photo("concrete_wall_008", 8, 8, saturation=0.4)
    holes = [(0.3, 5.2, 7.7, 6.6)]
    wall_with_holes(8, 8, holes, wall, depth=0.1)
    quad("bandeau", [(0.3, 5.2, -0.1), (7.7, 5.2, -0.1), (7.7, 6.6, -0.1), (0.3, 6.6, -0.1)], panel)
    for k in range(1, 8):
        box("raidisseur", 0.3 + k * (7.4 / 8) - 0.02, 5.2, -0.1, 0.3 + k * (7.4 / 8) + 0.02, 6.6, -0.05, steel)
    for x in (0.0, 8.0):  # poteaux sur les bords (raccord)
        box("poteau", x - 0.18, 0, 0, x + 0.18, 8, 0.2, steel)
    box("muret", -M, -M, 0, 8 + M, 1.2, 0.08, base)
    box("couvertine", -M, 1.2, 0, 8 + M, 1.28, 0.12, steel)


def layer_roof(scene, name, w, h, **kw):
    mat = photo(name, w, h, **kw)
    quad("toit", [(-M, -M, 0), (w + M, -M, 0), (w + M, h + M, 0), (-M, h + M, 0)], mat)


def layer_road(scene, lanes):
    w, h = 3.5 * lanes, 8.0
    asphalt = photo("asphalt_02", w, h, saturation=0.3, value=0.95)
    paint = flat("peinture", (0.86, 0.86, 0.82), 0.6)
    quad("chaussee", [(-M, -M, 0), (w + M, -M, 0), (w + M, h + M, 0), (-M, h + M, 0)], asphalt)
    for x in (0.35, w - 0.35):  # lignes de rive
        box("rive", x - 0.075, -M, 0, x + 0.075, h + M, 0.005, paint)
    mid = w / 2
    if lanes == 2:
        box("axe", mid - 0.07, 1.0, 0, mid + 0.07, 4.0, 0.005, paint)
    else:
        for x in (mid - 0.16, mid + 0.16):
            box("axe", x - 0.07, -M, 0, x + 0.07, h + M, 0.005, paint)
        for x in (3.5, w - 3.5):
            box("voie", x - 0.07, 1.0, 0, x + 0.07, 4.0, 0.005, paint)


def road_paint():
    """Peinture routière : blanc légèrement usé (bruit), mate."""
    mat = bpy.data.materials.new("peinture")
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    bsdf.inputs["Roughness"].default_value = 0.55
    noise = nt.nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 18.0
    noise.inputs["Detail"].default_value = 8.0
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].position = 0.35
    ramp.color_ramp.elements[0].color = (0.78, 0.78, 0.76, 1)
    ramp.color_ramp.elements[1].position = 0.6
    ramp.color_ramp.elements[1].color = (0.9, 0.9, 0.87, 1)
    nt.links.new(noise.outputs["Fac"], ramp.inputs["Fac"])
    nt.links.new(ramp.outputs["Color"], bsdf.inputs["Base Color"])
    return mat


def layer_asphalt(scene):
    layer_roof(scene, "asphalt_04", 8, 8, saturation=0.2, value=0.42)


def layer_marking(scene):
    quad("peinture", [(-M, -M, 0), (2 + M, -M, 0), (2 + M, 2 + M, 0), (-M, 2 + M, 0)], road_paint())


def layer_arrow(scene):
    """Flèche directionnelle au sol (sens de circulation vers le haut de l'image)."""
    w, h = 3.5, 7.0
    asphalt = photo("asphalt_04", 8, 8, saturation=0.2, value=0.42)
    quad("chaussee", [(-M, -M, 0), (w + M, -M, 0), (w + M, h + M, 0), (-M, h + M, 0)], asphalt)
    paint = road_paint()
    mid = w / 2
    box("hampe", mid - 0.15, 1.2, 0, mid + 0.15, 4.6, 0.005, paint)
    mesh = bpy.data.meshes.new("pointe")
    mesh.from_pydata([(mid - 0.6, 4.6, 0.005), (mid + 0.6, 4.6, 0.005), (mid, 5.9, 0.005)], [], [(0, 1, 2)])
    obj = bpy.data.objects.new("pointe", mesh)
    obj.data.materials.append(paint)
    bpy.context.scene.collection.objects.link(obj)


def layer_guardrail(scene):
    """Glissière métallique vue de face : lisse en W galvanisée (32 cm)."""
    w, h = 4.0, 0.32
    steel = flat("acier_galva", (0.5, 0.52, 0.54), 0.45, 0.6)
    dark = flat("poteau", (0.32, 0.33, 0.35), 0.5, 0.8)
    back = flat("fond", (0.05, 0.05, 0.05), 1.0)
    # La couche entière est la lisse en W (le jeu pose les poteaux à part) :
    # trois bandes inclinées alternées sur toute la hauteur de la cellule.
    del back, dark
    bands = [(-M, 0.11, 0.0, 0.03), (0.11, 0.21, 0.03, 0.0), (0.21, h + M, 0.0, 0.03)]
    for k, (y0, y1, z0, z1) in enumerate(bands):
        quad(f"lisse{k}", [(-M, y0, z0), (w + M, y0, z0), (w + M, y1, z1), (-M, y1, z1)], steel)
    for x in (0.0, 4.0):  # boulons de jonction (raccord des deux bords)
        box("boulon", x - 0.05, 0.12, 0.03, x + 0.05, 0.2, 0.05, steel)


def layer_beacon(scene):
    """Balise de chantier rayée rouge et blanc (vue de face)."""
    w, h = 2.0, 1.0
    red = flat("rouge", (0.72, 0.06, 0.04), 0.5)
    white = flat("blanc", (0.92, 0.92, 0.9), 0.5)
    for k in range(-1, 9):
        x0 = k * 0.25
        mat = red if k % 2 == 0 else white
        quad("bande", [(x0, -M, 0), (x0 + 0.25, -M, 0), (x0 + 0.25 + 0.4, h + M, 0), (x0 + 0.4, h + M, 0)], mat)


def layer_hoarding(scene):
    """Palissade de chantier : panneaux de contreplaqué peints, poteaux, lisse."""
    w, h = 2.5, 2.0
    board = photo("painted_plaster_wall", w, h, tint=(0.95, 0.96, 0.94), saturation=0.1, value=1.1, normal_strength=0.4)
    green = flat("vert", (0.12, 0.32, 0.2), 0.6)
    post = flat("poteau", (0.3, 0.31, 0.32), 0.5, 0.6)
    quad("panneaux", [(-M, -M, 0), (w + M, -M, 0), (w + M, h + M, 0), (-M, h + M, 0)], board)
    box("plinthe", -M, 0.0, 0.0, w + M, 0.35, 0.02, green)
    box("bandeau", -M, 1.75, 0.0, w + M, 1.9, 0.02, green)
    for x in (0.0, 1.25, 2.5):
        box("joint", x - 0.01, 0.35, 0.0, x + 0.01, 1.75, 0.01, flat("joint", (0.35, 0.36, 0.35), 0.8))
    for x in (0.0, 2.5):
        box("poteau", x - 0.05, 0.0, 0.02, x + 0.05, h + M, 0.09, post)


def layer_lamp(scene):
    """Diffuseur de lampadaire : verre opalin blanc chaud, léger dégradé."""
    mat = bpy.data.materials.new("opalin")
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    coords = nt.nodes.new("ShaderNodeTexCoord")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(coords.outputs["Generated"], sep.inputs["Vector"])
    ramp = nt.nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].color = (0.92, 0.88, 0.78, 1)
    ramp.color_ramp.elements[1].color = (0.98, 0.96, 0.90, 1)
    nt.links.new(sep.outputs["Y"], ramp.inputs["Fac"])
    nt.links.new(ramp.outputs["Color"], bsdf.inputs["Base Color"])
    quad("diffuseur", [(-M, -M, 0), (1 + M, -M, 0), (1 + M, 1 + M, 0), (-M, 1 + M, 0)], mat)


def layer_villa(scene):
    """Villa : pierre enduite claire, hautes portes-fenêtres à volets,
    garde-corps en fer forgé, encadrements et corniches de pierre."""
    rng = random.Random(51)
    wall = photo("painted_plaster_wall", 6, 6, tint=(1.0, 0.95, 0.86), saturation=0.25, value=1.1)
    stone = flat("pierre_taille", (0.86, 0.82, 0.74), 0.75)
    frame = flat("menuiserie", (0.93, 0.93, 0.90), 0.45)
    pane = glass()
    curtain = flat("voilage", (0.88, 0.84, 0.76), 0.9)
    iron = flat("fer_forge", (0.06, 0.06, 0.07), 0.4, 0.8)
    shutters = flat("volets_bois", (0.20, 0.30, 0.26), 0.6)
    holes = []
    for floor in range(2):
        for bay in range(2):
            cx, base = 1.5 + 3.0 * bay, 3.0 * floor
            holes.append((cx - 0.55, base + 0.15, cx + 0.55, base + 2.45))
    wall_with_holes(6, 6, holes, wall, depth=0.25)
    for hx0, hy0, hx1, hy1 in holes:
        window(hx0, hy0, hx1, hy1, frame, pane, depth=0.25, transom=True, curtain=curtain, rng=rng)
        # Encadrement saillant et clé de linteau.
        box("jambage_g", hx0 - 0.16, hy0, 0.0, hx0, hy1 + 0.16, 0.05, stone)
        box("jambage_d", hx1, hy0, 0.0, hx1 + 0.16, hy1 + 0.16, 0.05, stone)
        box("linteau", hx0, hy1, 0.0, hx1, hy1 + 0.16, 0.05, stone)
        box("cle", (hx0 + hx1) / 2 - 0.09, hy1 + 0.02, 0.05, (hx0 + hx1) / 2 + 0.09, hy1 + 0.22, 0.08, stone)
        # Garde-corps : lisse et barreaux.
        box("lisse", hx0 - 0.05, hy0 + 0.95, 0.08, hx1 + 0.05, hy0 + 1.0, 0.12, iron)
        box("lisse_basse", hx0 - 0.05, hy0 + 0.1, 0.08, hx1 + 0.05, hy0 + 0.14, 0.12, iron)
        for k in range(9):
            x = hx0 + (hx1 - hx0) * (k + 0.5) / 9
            box("barreau", x - 0.012, hy0 + 0.14, 0.09, x + 0.012, hy0 + 0.95, 0.11, iron)
        for sx0 in (hx0 - 0.72, hx1 + 0.16):
            box("volet", sx0, hy0 + 0.05, 0.02, sx0 + 0.56, hy1 + 0.1, 0.06, shutters)
            for k in range(1, 12):
                yy = hy0 + (hy1 - hy0) * k / 12
                box("lame", sx0 + 0.04, yy - 0.012, 0.06, sx0 + 0.52, yy + 0.012, 0.075, shutters)
    for y in (0.0, 3.0):
        box("corniche", -M, y - 0.05, 0, 6 + M, y + 0.12, 0.08, stone)


def layer_prefab(scene):
    """Logements en panneaux de béton préfabriqués : joints, petites
    fenêtres, appuis minces."""
    rng = random.Random(52)
    wall = photo("concrete_slab_wall", 6, 6, tint=(0.95, 0.95, 0.93), saturation=0.25, value=1.08)
    frame = flat("pvc", (0.88, 0.88, 0.86), 0.5)
    pane = glass()
    curtain = flat("rideau", (0.78, 0.74, 0.66), 0.9)
    joint = flat("joint", (0.35, 0.35, 0.34), 0.9)
    sill = flat("appui_alu", (0.6, 0.62, 0.64), 0.4, 0.7)
    holes = []
    for floor in range(2):
        for bay in range(2):
            cx, base = 1.5 + 3.0 * bay, 3.0 * floor
            holes.append((cx - 0.62, base + 1.0, cx + 0.62, base + 2.25))
    wall_with_holes(6, 6, holes, wall, depth=0.12)
    for hx0, hy0, hx1, hy1 in holes:
        window(hx0, hy0, hx1, hy1, frame, pane, depth=0.12, curtain=curtain, rng=rng)
        box("appui", hx0 - 0.04, hy0 - 0.05, -0.01, hx1 + 0.04, hy0, 0.05, sill)
    # Joints des panneaux (3 m × 3 m), raccord sur les bords.
    for y in (0.0, 3.0, 6.0):
        box("joint_h", -M, y - 0.02, 0, 6 + M, y + 0.02, 0.006, joint)
    for x in (0.0, 3.0, 6.0):
        box("joint_v", x - 0.02, -M, 0, x + 0.02, 6 + M, 0.006, joint)


def layer_modern(scene):
    """Immeuble moderne : bardage bois sombre, baies toute hauteur aux fins
    profilés noirs, garde-corps en verre, nez de dalle blancs."""
    rng = random.Random(53)
    wood = photo("dark_planks", 6, 6, tint=(1.05, 0.95, 0.85), saturation=0.8, value=1.1)
    frame = flat("alu_noir", (0.05, 0.05, 0.06), 0.35, 0.8)
    pane = glass(top=(0.42, 0.50, 0.58), bottom=(0.08, 0.11, 0.14))
    blind = flat("store_toile", (0.80, 0.78, 0.74), 0.9)
    railing = flat("verre_garde_corps", (0.62, 0.72, 0.74), 0.15)
    slab = flat("nez_dalle", (0.92, 0.92, 0.90), 0.6)
    holes = []
    for floor in range(2):
        base = 3.0 * floor
        holes.append((0.35, base + 0.15, 3.25, base + 2.75))   # baie toute hauteur
        holes.append((4.35, base + 0.6, 4.95, base + 2.75))    # fente verticale
    wall_with_holes(6, 6, holes, wood, depth=0.2)
    for hx0, hy0, hx1, hy1 in holes:
        window(hx0, hy0, hx1, hy1, frame, pane, depth=0.2, mullion=(hx1 - hx0) > 1.5, curtain=blind, rng=rng)
    for floor in range(2):
        base = 3.0 * floor
        box("nez", -M, base - 0.12, 0, 6 + M, base + 0.12, 0.25, slab)
        box("garde_corps", 0.3, base + 0.12, 0.3, 3.3, base + 1.1, 0.33, railing)
        box("main", 0.3, base + 1.08, 0.28, 3.3, base + 1.12, 0.35, frame)


def ngon(name, cx, cy, radius, sides, z, mat, start=0.0):
    """Polygone régulier plein (panneaux)."""
    pts = [(cx + radius * math.cos(start + k * 2 * math.pi / sides),
            cy + radius * math.sin(start + k * 2 * math.pi / sides), z) for k in range(sides)]
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(pts, [], [list(range(sides))])
    obj = bpy.data.objects.new(name, mesh)
    obj.data.materials.append(mat)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def label(text, cx, cy, size, z, mat):
    """Texte centré (lettrage des panneaux)."""
    curve = bpy.data.curves.new(text, "FONT")
    curve.body = text
    curve.size = size
    curve.align_x = "CENTER"
    curve.align_y = "CENTER"
    obj = bpy.data.objects.new(text, curve)
    obj.location = (cx, cy, z)
    obj.data.materials.append(mat)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def layer_signs(scene):
    """Atlas des panneaux, quatre cases d'un mètre : stop (haut gauche),
    cédez-le-passage (haut droite), rond-point (bas gauche), interdit de
    tourner à gauche (bas droite, coins en aluminium : le dos des
    panneaux). Le jeu découpe la forme dans la géométrie."""
    red = flat("rouge_signal", (0.62, 0.03, 0.04), 0.4)
    white = flat("blanc_signal", (0.92, 0.92, 0.90), 0.4)
    blue = flat("bleu_signal", (0.03, 0.18, 0.55), 0.4)
    alu = flat("aluminium", (0.62, 0.63, 0.65), 0.35, 0.8)
    quad("fond", [(-M, -M, 0), (2 + M, -M, 0), (2 + M, 2 + M, 0), (-M, 2 + M, 0)], alu)
    # Stop : octogone rouge, liseré blanc, lettrage blanc.
    ngon("stop_bord", 0.5, 1.5, 0.5, 8, 0.01, white, math.pi / 8)
    ngon("stop", 0.5, 1.5, 0.46, 8, 0.02, red, math.pi / 8)
    label("STOP", 0.5, 1.5, 0.3, 0.03, white)
    # Cédez-le-passage : triangle pointe en bas, bord rouge, fond blanc.
    ngon("cedez_bord", 1.5, 1.6, 0.56, 3, 0.01, red, -math.pi / 2)
    ngon("cedez", 1.5, 1.6, 0.38, 3, 0.02, white, -math.pi / 2)
    # Rond-point : disque bleu, trois flèches blanches qui tournent.
    ngon("giratoire", 0.5, 0.5, 0.48, 48, 0.01, blue)
    for k in range(3):
        a = k * 2 * math.pi / 3 + 0.25
        sweep, steps, (r0, r1) = 1.35, 12, (0.22, 0.32)
        pts, faces = [], []
        for j in range(steps + 1):
            t = a + sweep * j / steps
            pts += [(0.5 + r0 * math.cos(t), 0.5 + r0 * math.sin(t), 0.02), (0.5 + r1 * math.cos(t), 0.5 + r1 * math.sin(t), 0.02)]
            if j:
                faces.append((2 * j - 2, 2 * j - 1, 2 * j + 1, 2 * j))
        mesh = bpy.data.meshes.new(f"fleche_{k}")
        mesh.from_pydata(pts, [], faces)
        obj = bpy.data.objects.new(f"fleche_{k}", mesh)
        obj.data.materials.append(white)
        bpy.context.scene.collection.objects.link(obj)
        # Pointe : triangle dans le sens de rotation (anti-horaire).
        t = a + sweep
        ux, uy = math.cos(t), math.sin(t)
        tx, ty = -uy, ux
        rm, w = (r0 + r1) / 2, 0.1
        tri = [(0.5 + (rm - w) * ux, 0.5 + (rm - w) * uy, 0.02), (0.5 + (rm + w) * ux, 0.5 + (rm + w) * uy, 0.02),
               (0.5 + rm * ux + 0.13 * tx, 0.5 + rm * uy + 0.13 * ty, 0.02)]
        mesh = bpy.data.meshes.new(f"pointe_{k}")
        mesh.from_pydata(tri, [], [(0, 1, 2)])
        obj = bpy.data.objects.new(f"pointe_{k}", mesh)
        obj.data.materials.append(white)
        bpy.context.scene.collection.objects.link(obj)
    # Interdit de tourner à gauche : disque blanc bordé de rouge, flèche
    # noire qui part vers la gauche, barre rouge en travers.
    black = flat("noir_signal", (0.02, 0.02, 0.02), 0.5)
    ngon("gauche_bord", 1.5, 0.5, 0.48, 48, 0.01, red)
    ngon("gauche_fond", 1.5, 0.5, 0.39, 48, 0.02, white)

    def poly(name, pts, mat, z):
        mesh = bpy.data.meshes.new(name)
        mesh.from_pydata([(x, y, z) for x, y in pts], [], [list(range(len(pts)))])
        obj = bpy.data.objects.new(name, mesh)
        obj.data.materials.append(mat)
        bpy.context.scene.collection.objects.link(obj)

    poly("gauche_hampe", [(1.57, 0.17), (1.67, 0.17), (1.67, 0.64), (1.57, 0.64)], black, 0.03)
    poly("gauche_coude", [(1.36, 0.54), (1.67, 0.54), (1.67, 0.64), (1.36, 0.64)], black, 0.03)
    poly("gauche_pointe", [(1.37, 0.46), (1.37, 0.72), (1.19, 0.59)], black, 0.03)
    d = 0.035
    poly("gauche_barre", [(1.24 - d, 0.76 - d), (1.24 + d, 0.76 + d), (1.76 + d, 0.24 + d), (1.76 - d, 0.24 - d)], red, 0.04)


def layer_signal(scene):
    """Face d'un feu tricolore : caisson noir, trois optiques éteintes
    (rouge en haut, orange, vert en bas). Le jeu allume l'optique du
    moment (`urban.wesl`)."""
    housing = flat("caisson", (0.035, 0.035, 0.04), 0.5)
    quad("caisson", [(-M, -M, 0), (1 + M, -M, 0), (1 + M, 1 + M, 0), (-M, 1 + M, 0)], housing)
    for name, y, color in [("rouge", 5 / 6, (0.42, 0.06, 0.04)), ("orange", 0.5, (0.45, 0.28, 0.04)), ("vert", 1 / 6, (0.05, 0.38, 0.18))]:
        ngon(f"visiere_{name}", 0.5, y, 0.155, 32, 0.01, flat(f"visiere_{name}", (0.01, 0.01, 0.01), 0.6))
        ngon(f"optique_{name}", 0.5, y, 0.125, 32, 0.02, flat(f"optique_{name}", color, 0.15))


def layer_door(scene):
    w, h = 1.6, 2.8
    surround = flat("encadrement", (0.78, 0.76, 0.72), 0.8)
    wood = flat("porte", (0.30, 0.18, 0.11), 0.55)
    knob = flat("poignee", (0.75, 0.62, 0.3), 0.3, 1.0)
    pane = glass()
    wall_with_holes(w, h, [(0.25, 0.1, 1.35, 2.35), (0.3, 2.42, 1.3, 2.68)], surround, depth=0.1)
    box("porte", 0.25, 0.1, -0.1, 1.35, 2.35, -0.08, wood)
    for y0, y1 in ((0.3, 1.1), (1.25, 2.15)):
        for x0, x1 in ((0.38, 0.75), (0.85, 1.22)):
            box("panneau", x0, y0, -0.08, x1, y1, -0.065, wood)
    quad("imposte", [(0.3, 2.42, -0.1), (1.3, 2.42, -0.1), (1.3, 2.68, -0.1), (0.3, 2.68, -0.1)], pane)
    box("poignee", 1.17, 1.15, -0.08, 1.24, 1.22, -0.03, knob)
    box("marche", 0.1, 0, 0, 1.5, 0.1, 0.25, surround)


# ------------------------------------------------ catalogue de bâtiments

def bays(width=0.62, y0=0.9, y1=2.35):
    """Fenêtres d'une façade courante : deux étages, deux travées de 3 m."""
    return [(1.5 + 3 * b - width, 3 * f + y0, 1.5 + 3 * b + width, 3 * f + y1) for f in range(2) for b in range(2)]


def layer_light_brick(scene):
    """Brique rosée, fenêtres à guillotine, linteaux et bandeaux clairs."""
    rng = random.Random(61)
    wall = photo("factory_brick", 6, 6, tint=(1.0, 0.94, 0.85), saturation=0.6, value=1.6)
    stone = flat("pierre", (0.84, 0.81, 0.74), 0.8)
    frame = flat("bois_blanc", (0.93, 0.93, 0.91), 0.45)
    pane, curtain = glass(), flat("rideau", (0.85, 0.82, 0.75), 0.9)
    holes = bays(0.55, 0.75, 2.45)
    wall_with_holes(6, 6, holes, wall)
    for x0, y0, x1, y1 in holes:
        window(x0, y0, x1, y1, frame, pane, transom=True, curtain=curtain, rng=rng)
        sill(x0, x1, y0, stone)
        box("linteau", x0 - 0.15, y1, -0.01, x1 + 0.15, y1 + 0.26, 0.04, stone)
    for y in (0.0, 3.0):
        box("bandeau", -M, y, 0, 6 + M, y + 0.16, 0.05, stone)


def grid_window(x0, y0, x1, y1, frame, pane, nx, ny, depth=0.2, t=0.045):
    """Châssis métallique à petits carreaux."""
    quad("vitre", [(x0, y0, -depth), (x1, y0, -depth), (x1, y1, -depth), (x0, y1, -depth)], pane)
    for k in range(nx + 1):
        x = x0 + (x1 - x0) * k / nx
        box("fer_v", max(x0, x - t / 2), y0, -depth, min(x1, x + t / 2), y1, -depth + 0.04, frame)
    for k in range(ny + 1):
        y = y0 + (y1 - y0) * k / ny
        box("fer_h", x0, max(y0, y - t / 2), -depth, x1, min(y1, y + t / 2), -depth + 0.05, frame)


def layer_loft(scene):
    wall = photo("red_bricks_04", 6, 6, saturation=0.75, value=1.45)
    steel = flat("acier_noir", (0.05, 0.055, 0.06), 0.45, 0.6)
    stone = flat("beton", (0.55, 0.53, 0.50), 0.85)
    pane = glass(top=(0.45, 0.5, 0.53), bottom=(0.1, 0.12, 0.13))
    holes = bays(1.1, 0.55, 2.6)
    wall_with_holes(6, 6, holes, wall, depth=0.28)
    for x0, y0, x1, y1 in holes:
        grid_window(x0, y0, x1, y1, steel, pane, 4, 4, 0.28)
        sill(x0, x1, y0, stone)
        box("linteau", x0 - 0.2, y1, -0.01, x1 + 0.2, y1 + 0.22, 0.02, steel)


def layer_half_timber(scene):
    """Pans de bois : enduit clair, colombes, décharges et sablières."""
    rng = random.Random(63)
    wall = photo("painted_plaster_wall", 6, 6, tint=(1.0, 0.96, 0.88), saturation=0.2, value=1.15)
    wood = photo("dark_planks", 6, 6, tint=(0.75, 0.6, 0.5), saturation=0.7, value=0.9)
    frame = flat("bois", (0.30, 0.18, 0.10), 0.6)
    pane, curtain = glass(), flat("rideau", (0.85, 0.80, 0.72), 0.9)
    holes = bays(0.5, 1.0, 2.35)
    wall_with_holes(6, 6, holes, wall, depth=0.12)
    for f in range(2):
        y = 3.0 * f
        box("sabliere", -M, y, 0, 6 + M, y + 0.24, 0.07, wood)
        box("lisse", -M, y + 2.5, 0, 6 + M, y + 2.64, 0.05, wood)
        for x in (0.0, 0.85, 2.15, 3.0, 3.85, 5.15, 6.0):
            box("colombe", x - 0.085, y + 0.24, 0, x + 0.085, y + 2.5, 0.055, wood)
        for b in range(2):
            x = 3.0 * b
            for a, c in ((x + 0.1, x + 0.6), (x + 2.75, x + 2.25)):
                quad("decharge", [(a, y + 0.24, 0.045), (a + 0.15, y + 0.24, 0.045), (c + 0.15, y + 2.5, 0.045), (c, y + 2.5, 0.045)], wood)
    for x0, y0, x1, y1 in holes:
        window(x0, y0, x1, y1, frame, pane, depth=0.12, transom=True, curtain=curtain, rng=rng)
        box("appui", x0 - 0.1, y0 - 0.09, -0.01, x1 + 0.1, y0, 0.09, wood)


def layer_ashlar(scene):
    """Pierre de taille : hautes fenêtres, balcon filant en fer, corniches."""
    rng = random.Random(64)
    wall = photo("painted_plaster_wall", 6, 6, tint=(0.96, 0.89, 0.76), saturation=0.25, value=1.1, normal_strength=0.3)
    joint = flat("refend", (0.55, 0.50, 0.42), 0.9)
    stone = flat("pierre_lisse", (0.82, 0.77, 0.67), 0.8)
    frame = flat("menuiserie", (0.90, 0.89, 0.86), 0.45)
    iron = flat("fer_forge", (0.05, 0.05, 0.06), 0.4, 0.8)
    pane, curtain = glass(), flat("voilage", (0.88, 0.85, 0.78), 0.9)
    holes = bays(0.6, 0.2, 2.5)
    wall_with_holes(6, 6, holes, wall, depth=0.3)
    for x0, y0, x1, y1 in holes:
        window(x0, y0, x1, y1, frame, pane, depth=0.3, transom=True, curtain=curtain, rng=rng)
        for a, b in ((x0 - 0.2, x0), (x1, x1 + 0.2)):
            box("chambranle", a, y0, 0, b, y1 + 0.2, 0.06, stone)
        box("linteau", x0, y1, 0, x1, y1 + 0.2, 0.06, stone)
        box("fronton", x0 - 0.3, y1 + 0.2, 0, x1 + 0.3, y1 + 0.3, 0.16, stone)
        box("lisse", x0 - 0.1, y0 + 0.9, 0.12, x1 + 0.1, y0 + 0.95, 0.16, iron)
        box("lisse", x0 - 0.1, y0 + 0.06, 0.12, x1 + 0.1, y0 + 0.1, 0.16, iron)
        for k in range(11):
            x = x0 - 0.06 + (x1 - x0 + 0.12) * k / 10
            box("barreau", x - 0.012, y0 + 0.1, 0.13, x + 0.012, y0 + 0.9, 0.15, iron)
    for x0, y0, x1, y1 in ((-M, 0, 0.7, 3), (2.3, 0, 3.7, 3), (5.3, 0, 6 + M, 3)):
        for f in range(2):
            for k in range(1, 6):
                y = y0 + 3 * f + 0.5 * k
                box("refend", x0, y - 0.012, 0, x1, y + 0.012, 0.004, joint)
    for y in (0.0, 3.0):
        box("corniche", -M, y - 0.06, 0, 6 + M, y + 0.12, 0.22, stone)


def layer_curtain_wall(scene):
    rng = random.Random(65)
    pane = glass(top=(0.42, 0.56, 0.66), bottom=(0.13, 0.20, 0.26))
    dark = flat("allege", (0.10, 0.15, 0.19), 0.2)
    frame = flat("profil", (0.36, 0.39, 0.42), 0.35, 0.8)
    blind = flat("store", (0.72, 0.74, 0.74), 0.8)
    for f in range(2):
        y = 3.0 * f
        for k in range(-1, 5):
            x = 1.5 * k
            quad("vitre", [(x, y + 0.75, 0), (x + 1.5, y + 0.75, 0), (x + 1.5, y + 3, 0), (x, y + 3, 0)], pane)
            if 0 <= k < 4 and rng.random() < 0.35:
                drop = rng.uniform(0.2, 1.2)
                quad("store", [(x, y + 3 - drop, 0.005), (x + 1.5, y + 3 - drop, 0.005), (x + 1.5, y + 3, 0.005), (x, y + 3, 0.005)], blind)
        quad("allege", [(-M, y - (M if f == 0 else 0), 0.006), (6 + M, y - (M if f == 0 else 0), 0.006), (6 + M, y + 0.75, 0.006), (-M, y + 0.75, 0.006)], dark)
        for yy in (y, y + 0.75):
            box("traverse", -M, yy - 0.03, 0.006, 6 + M, yy + 0.03, 0.05, frame)
    quad("vitre_haut", [(-M, 6, 0.001), (6 + M, 6, 0.001), (6 + M, 6 + M, 0.001), (-M, 6 + M, 0.001)], dark)
    for k in range(5):
        box("montant", 1.5 * k - 0.03, -M, 0.006, 1.5 * k + 0.03, 6 + M, 0.08, frame)
    box("traverse", -M, 5.97, 0.006, 6 + M, 6.03, 0.05, frame)


def layer_fins(scene):
    """Bureaux à brise-soleil verticaux clairs devant un vitrage continu."""
    pane = glass(top=(0.38, 0.46, 0.5), bottom=(0.1, 0.13, 0.15))
    fin = flat("lame", (0.90, 0.89, 0.86), 0.55)
    slab = flat("nez", (0.82, 0.81, 0.78), 0.7)
    for f in range(2):
        y = 3.0 * f
        quad("vitre", [(-M, y + 0.35, 0), (6 + M, y + 0.35, 0), (6 + M, y + 3, 0), (-M, y + 3, 0)], pane)
        box("nez", -M, y - (M if f == 0 else 0), 0, 6 + M, y + 0.35, 0.18, slab)
    box("nez", -M, 6, 0, 6 + M, 6 + M, 0.18, slab)
    for k in range(9):
        x = 0.75 * k
        box("lame", x - 0.06, -M, 0.18, x + 0.06, 6 + M, 0.42, fin)


def layer_concrete_grid(scene):
    """Trame de béton profonde, une fenêtre par case de 1,5 m × 3 m."""
    rng = random.Random(67)
    wall = photo("concrete_wall_008", 6, 6, tint=(0.98, 0.96, 0.92), saturation=0.4, value=1.2)
    frame = flat("alu", (0.10, 0.10, 0.11), 0.4, 0.6)
    pane, blind = glass(), flat("store", (0.75, 0.73, 0.68), 0.9)
    holes = [(1.5 * k + 0.2, 3 * f + 0.7, 1.5 * k + 1.3, 3 * f + 2.6) for f in range(2) for k in range(4)]
    wall_with_holes(6, 6, holes, wall, depth=0.4)
    for x0, y0, x1, y1 in holes:
        window(x0, y0, x1, y1, frame, pane, depth=0.4, mullion=False, curtain=blind, rng=rng)
        box("allege", x0 - 0.12, y0 - 0.5, 0, x1 + 0.12, y0 - 0.1, 0.06, wall)


def layer_hotel(scene):
    rng = random.Random(68)
    wall = photo("painted_plaster_wall", 6, 6, tint=(1.0, 0.95, 0.88), saturation=0.2, value=1.12, normal_strength=0.4)
    frame = flat("bronze", (0.22, 0.17, 0.12), 0.4, 0.6)
    trim = flat("corniche", (0.92, 0.90, 0.85), 0.7)
    pane, curtain = glass(), flat("rideau", (0.62, 0.50, 0.40), 0.9)
    holes = bays(0.85, 0.55, 2.4)
    wall_with_holes(6, 6, holes, wall, depth=0.2)
    for x0, y0, x1, y1 in holes:
        window(x0, y0, x1, y1, frame, pane, depth=0.2, curtain=curtain, rng=rng)
        sill(x0, x1, y0, trim)
        box("panneau", x0, y0 - 0.42, 0, x1, y0 - 0.1, 0.02, frame)
    for y in (0.0, 3.0):
        box("cordon", -M, y, 0, 6 + M, y + 0.1, 0.07, trim)


def shop_goods(rng, x0, x1, y0, hmax):
    goods = [flat(f"etal{i}", c, 0.8) for i, c in enumerate(
        [(0.66, 0.28, 0.22), (0.82, 0.68, 0.32), (0.28, 0.42, 0.55), (0.85, 0.84, 0.80), (0.34, 0.50, 0.30), (0.45, 0.32, 0.22)])]
    x = x0
    while x < x1 - 0.2:
        w = rng.uniform(0.14, 0.32)
        box("produit", x, y0, -0.19, x + w, y0 + rng.uniform(0.25, hmax), -0.17, rng.choice(goods))
        x += w + rng.uniform(0.02, 0.15)


def layer_modern_shop(scene):
    """Grande vitrine toute hauteur, bandeau nu (l'enseigne est posée à part)."""
    rng = random.Random(69)
    frame = flat("alu", (0.08, 0.085, 0.09), 0.4, 0.7)
    fascia = flat("bandeau", (0.86, 0.86, 0.85), 0.6)
    pane = glass(top=(0.5, 0.53, 0.55), bottom=(0.16, 0.16, 0.16))
    quad("vitre", [(-M, -M, -0.2), (6 + M, -M, -0.2), (6 + M, 3.3, -0.2), (-M, 3.3, -0.2)], pane)
    # Intérieur deviné : deux rayonnages garnis, un comptoir, des suspensions.
    shelf = flat("rayon", (0.2, 0.18, 0.16), 0.7)
    muted = [flat(f"article{k}", c, 0.7) for k, c in enumerate(
        [(0.3, 0.22, 0.15), (0.36, 0.33, 0.28), (0.14, 0.2, 0.22), (0.3, 0.12, 0.1), (0.2, 0.24, 0.16), (0.42, 0.36, 0.2)])]
    for x0, x1 in ((0.12, 1.4), (3.1, 4.1)):
        for y in (0.2, 0.75, 1.3, 1.85):
            box("planche", x0, y, -0.195, x1, y + 0.05, -0.17, shelf)
            x = x0 + 0.04
            while x < x1 - 0.12:
                w, h = rng.uniform(0.07, 0.16), rng.uniform(0.14, 0.4)
                box("article", x, y + 0.05, -0.195, x + w, y + 0.05 + h, -0.18, rng.choice(muted))
                x += w + rng.uniform(0.01, 0.06)
    box("comptoir", 1.75, 0.12, -0.195, 2.75, 1.0, -0.17, shelf)
    box("plateau", 1.7, 1.0, -0.195, 2.8, 1.06, -0.16, flat("plateau", (0.4, 0.34, 0.26), 0.5))
    for x in (1.95, 2.25, 2.55):
        box("fil", x - 0.008, 2.75, -0.195, x + 0.008, 3.3, -0.18, frame)
        box("suspension", x - 0.07, 2.62, -0.195, x + 0.07, 2.75, -0.17, flat("lampe", (0.75, 0.66, 0.45), 0.5))
    for x in (0.0, 1.5, 3.0, 4.2, 5.4, 6.0):
        box("montant", x - 0.04, -M, -0.2, x + 0.04, 3.3, -0.1, frame)
    box("porte_h", 4.2, 2.35, -0.2, 5.4, 2.43, -0.1, frame)
    box("poignee", 4.75, 0.9, -0.1, 4.85, 1.5, -0.06, fascia)
    box("plinthe", -M, -M, -0.2, 4.2, 0.12, -0.08, frame)
    box("plinthe", 5.4, -M, -0.2, 6 + M, 0.12, -0.08, frame)
    box("bandeau", -M, 3.3, -0.2, 6 + M, 4.5 + M, 0.0, fascia)
    box("filet", -M, 3.3, 0, 6 + M, 3.36, 0.03, frame)


def layer_wood_shop(scene):
    """Devanture de bois peint (blanche : teintée par le jeu)."""
    rng = random.Random(70)
    wood = flat("bois_peint", (0.88, 0.87, 0.84), 0.55)
    pane = glass(top=(0.45, 0.47, 0.48), bottom=(0.14, 0.13, 0.12))
    holes = [(0.35, 0.95, 2.3, 3.0), (2.5, 0.1, 3.5, 2.95), (3.7, 0.95, 5.65, 3.0)]
    wall_with_holes(6, 4.5, holes, wood, depth=0.2)
    for x0, x1 in ((0.45, 2.2), (3.8, 5.55)):
        shop_goods(rng, x0, x1, 1.0, 0.9)
    grid_window(0.35, 0.95, 2.3, 3.0, wood, pane, 3, 3, 0.2)
    grid_window(3.7, 0.95, 5.65, 3.0, wood, pane, 3, 3, 0.2)
    window(2.5, 0.1, 3.5, 2.95, wood, pane, depth=0.2, mullion=False, transom=True)
    box("bas_porte", 2.57, 0.17, -0.2, 3.43, 0.8, -0.14, wood)
    for x0, x1 in ((0.35, 2.3), (3.7, 5.65)):
        box("soubassement", x0, 0.25, 0, x1, 0.75, 0.04, wood)
    for x in (0.12, 2.4, 3.6, 5.88):
        box("pilastre", x - 0.09, -M, 0, x + 0.09, 3.2, 0.08, wood)
    box("corniche", -M, 3.2, 0, 6 + M, 3.3, 0.14, wood)
    box("tableau", 0.2, 3.4, 0, 5.8, 4.1, 0.03, wood)
    box("corniche_haute", -M, 4.2, 0, 6 + M, 4.4, 0.25, wood)


def layer_dock(scene):
    """Entrepôt : panneaux sandwich, deux portes sectionnelles, butoirs."""
    wall = photo("exterior_wall_cladding", 8, 8, saturation=0.15, value=2.6)
    door = flat("porte_section", (0.80, 0.81, 0.80), 0.5)
    line = flat("joint", (0.42, 0.43, 0.44), 0.6)
    rubber = flat("butoir", (0.03, 0.03, 0.03), 0.9)
    yellow = flat("jaune", (0.85, 0.6, 0.05), 0.5)
    base = photo("concrete_wall_008", 8, 8, saturation=0.3)
    pane = glass()
    holes = [(0.5, 0.3, 3.5, 4.0), (4.5, 0.3, 7.5, 4.0), (0.5, 5.8, 7.5, 6.7)]
    wall_with_holes(8, 8, holes, wall, depth=0.15)
    quad("bandeau", [(0.5, 5.8, -0.15), (7.5, 5.8, -0.15), (7.5, 6.7, -0.15), (0.5, 6.7, -0.15)], pane)
    for k in range(6):
        box("montant", 0.5 + 1.4 * k - 0.03, 5.8, -0.15, 0.5 + 1.4 * k + 0.03, 6.7, -0.05, line)
    for x0, x1 in ((0.5, 3.5), (4.5, 7.5)):
        quad("porte", [(x0, 0.3, -0.15), (x1, 0.3, -0.15), (x1, 4.0, -0.15), (x0, 4.0, -0.15)], door)
        for k in range(1, 7):
            y = 0.3 + 3.7 * k / 7
            box("lame", x0, y - 0.02, -0.15, x1, y + 0.02, -0.13, line)
        for x in (x0 - 0.15, x1):
            box("sas", x, 0.3, 0, x + 0.15, 4.15, 0.12, rubber)
            box("repere", x + 0.03, 0.3, 0.12, x + 0.12, 1.2, 0.13, yellow)
        box("sas_h", x0 - 0.15, 4.0, 0, x1 + 0.15, 4.25, 0.12, rubber)
    box("muret", -M, -M, 0, 8 + M, 0.3, 0.06, base)
    box("couvertine", -M, 7.8, 0, 8 + M, 8 + M, 0.08, line)


def layer_sandwich(scene):
    wall = photo("exterior_wall_cladding", 4, 4, saturation=0.12, value=2.8)
    line = flat("joint", (0.55, 0.56, 0.57), 0.6)
    quad("panneau", [(-M, -M, 0), (4 + M, -M, 0), (4 + M, 4 + M, 0), (-M, 4 + M, 0)], wall)
    for y in (0.0, 1.0, 2.0, 3.0, 4.0):
        box("joint", -M, y - 0.012, 0, 4 + M, y + 0.012, 0.006, line)


def layer_brick_works(scene):
    """Manufacture : travées de brique entre pilastres, grandes verrières."""
    wall = photo("red_bricks_04", 6, 6, saturation=0.7, value=1.4)
    steel = flat("acier", (0.14, 0.20, 0.19), 0.5, 0.5)
    stone = flat("pierre", (0.62, 0.58, 0.52), 0.85)
    pane = glass(top=(0.5, 0.54, 0.52), bottom=(0.16, 0.18, 0.17))
    holes = [(0.55 + 3 * b, 1.1, 2.45 + 3 * b, 4.7) for b in range(2)]
    wall_with_holes(6, 6, holes, wall, depth=0.3)
    for x0, y0, x1, y1 in holes:
        grid_window(x0, y0, x1, y1, steel, pane, 4, 8, 0.3)
        sill(x0, x1, y0, stone)
        box("linteau", x0 - 0.12, y1, -0.01, x1 + 0.12, y1 + 0.3, 0.05, stone)
    for x in (0.0, 3.0, 6.0):
        box("pilastre", x - 0.28, -M, 0, x + 0.28, 5.5, 0.12, wall)
    box("soubassement", -M, -M, 0, 6 + M, 0.4, 0.1, stone)
    box("corniche", -M, 5.5, 0, 6 + M, 5.75, 0.2, wall)
    box("dents", -M, 5.75, 0, 6 + M, 6 + M, 0.1, stone)


def layer_shop_signs(scene):
    """Atlas d'enseignes : seize cases d'un mètre, pictogrammes sans texte
    (rien à traduire). Colonne puis ligne depuis le bas à gauche."""
    white = flat("blanc", (0.94, 0.93, 0.88), 0.5)
    cream = flat("creme", (0.93, 0.80, 0.50), 0.5)
    colors = [(0.45, 0.10, 0.08), (0.10, 0.22, 0.40), (0.07, 0.30, 0.17), (0.20, 0.13, 0.09),
              (0.55, 0.25, 0.05), (0.28, 0.08, 0.28), (0.05, 0.28, 0.32), (0.10, 0.10, 0.11),
              (0.60, 0.42, 0.06), (0.35, 0.05, 0.12), (0.12, 0.16, 0.30), (0.02, 0.36, 0.14),
              (0.40, 0.28, 0.18), (0.08, 0.35, 0.50), (0.45, 0.06, 0.22), (0.20, 0.26, 0.12)]
    for k, color in enumerate(colors):
        x, y = float(k % 4), float(k // 4)
        mat = flat(f"fond{k}", tuple(c * 0.55 for c in color), 0.5)
        # Le fond déborde sur les bords extérieurs de l'atlas (raccord).
        quad("fond", [(x - (M if x == 0 else 0), y - (M if y == 0 else 0), 0), (x + 1 + (M if x == 3 else 0), y - (M if y == 0 else 0), 0),
                      (x + 1 + (M if x == 3 else 0), y + 1 + (M if y == 3 else 0), 0), (x - (M if x == 0 else 0), y + 1 + (M if y == 3 else 0), 0)], mat)

        # Chaque pièce se pose un peu plus haut que la précédente : jamais deux
        # faces confondues (points noirs au rendu).
        level = [0.0]

        def lift():
            level[0] += 0.002
            return level[0]

        def b(x0, y0, x1, y1, _z=0.0, m=white):
            z = lift()
            quad("picto", [(x + x0, y + y0, z), (x + x1, y + y0, z), (x + x1, y + y1, z), (x + x0, y + y1, z)], m)

        def d(cx, cy, r, m=white, _z=0.0, sides=24, start=0.0):
            ngon("picto", x + cx, y + cy, r, sides, lift(), m, start)

        if k == 0:      # pain
            d(0.36, 0.55, 0.17, cream); d(0.64, 0.55, 0.17, cream); b(0.2, 0.3, 0.8, 0.58, m=cream)
        elif k == 1:    # tasse
            d(0.72, 0.5, 0.14); d(0.72, 0.5, 0.08, mat, 0.014); b(0.28, 0.32, 0.7, 0.68, 0.016); b(0.2, 0.24, 0.78, 0.28)
        elif k == 2:    # panier
            b(0.25, 0.28, 0.75, 0.5); b(0.2, 0.5, 0.8, 0.56); b(0.34, 0.56, 0.38, 0.76); b(0.62, 0.56, 0.66, 0.76); b(0.34, 0.72, 0.66, 0.76)
        elif k == 3:    # couverts
            b(0.34, 0.2, 0.4, 0.8); b(0.28, 0.6, 0.31, 0.8); b(0.43, 0.6, 0.46, 0.8); b(0.28, 0.56, 0.46, 0.61); b(0.6, 0.2, 0.66, 0.8); d(0.63, 0.7, 0.08)
        elif k == 4:    # clé
            d(0.35, 0.5, 0.17); d(0.35, 0.5, 0.09, mat, 0.014); b(0.5, 0.46, 0.82, 0.54); b(0.7, 0.36, 0.75, 0.47); b(0.78, 0.36, 0.82, 0.47)
        elif k == 5:    # fleur
            for a in range(6):
                d(0.5 + 0.17 * math.cos(a * math.pi / 3), 0.55 + 0.17 * math.sin(a * math.pi / 3), 0.11)
            d(0.5, 0.55, 0.1, cream, 0.016)
        elif k == 6:    # poisson
            d(0.45, 0.5, 0.2, sides=6); d(0.74, 0.5, 0.16, sides=3, start=math.pi)
        elif k == 7:    # pellicule
            b(0.2, 0.28, 0.8, 0.72)
            for q in range(5):
                b(0.23 + 0.12 * q, 0.31, 0.29 + 0.12 * q, 0.37, 0.016, mat); b(0.23 + 0.12 * q, 0.63, 0.29 + 0.12 * q, 0.69, 0.016, mat)
        elif k == 8:    # lit
            b(0.18, 0.28, 0.23, 0.72); b(0.18, 0.36, 0.82, 0.48); b(0.77, 0.28, 0.82, 0.48); d(0.33, 0.56, 0.08)
        elif k == 9:    # chemise
            b(0.35, 0.22, 0.65, 0.74); b(0.2, 0.56, 0.35, 0.74); b(0.65, 0.56, 0.8, 0.74); d(0.5, 0.74, 0.08, mat, 0.016)
        elif k == 10:   # livre
            b(0.2, 0.3, 0.48, 0.7); b(0.52, 0.3, 0.8, 0.7)
        elif k == 11:   # croix
            b(0.42, 0.22, 0.58, 0.78); b(0.22, 0.42, 0.78, 0.58)
        elif k == 12:   # patte
            d(0.5, 0.42, 0.16)
            for cx, cy in ((0.28, 0.58), (0.42, 0.7), (0.58, 0.7), (0.72, 0.58)):
                d(cx, cy, 0.075)
        elif k == 13:   # goutte
            d(0.5, 0.42, 0.18); d(0.5, 0.6, 0.18, sides=3, start=math.pi / 2)
        elif k == 14:   # note
            d(0.38, 0.32, 0.11); b(0.44, 0.32, 0.49, 0.76); b(0.44, 0.68, 0.68, 0.76)
        else:           # arbre
            b(0.46, 0.2, 0.54, 0.4); d(0.5, 0.48, 0.22, sides=3, start=math.pi / 2); d(0.5, 0.65, 0.16, sides=3, start=math.pi / 2)


def layer_service_signs(scene):
    """Atlas des services publics : seize pictogrammes sans texte."""
    white = flat("blanc", (0.94, 0.94, 0.92), 0.5)
    navy, red, green, sky, amber = (0.05, 0.13, 0.34), (0.5, 0.05, 0.04), (0.05, 0.3, 0.14), (0.05, 0.3, 0.5), (0.62, 0.4, 0.04)
    teal, gray, plum = (0.04, 0.28, 0.28), (0.16, 0.18, 0.21), (0.24, 0.12, 0.3)
    colors = [navy, red, (0.02, 0.36, 0.2), plum, amber, (0.6, 0.36, 0.02), sky, green, navy, gray, (0.55, 0.36, 0.02), (0.3, 0.2, 0.1), teal, green, (0.6, 0.26, 0.02), gray]
    for k, color in enumerate(colors):
        x, y = float(k % 4), float(k // 4)
        mat = flat(f"fond{k}", tuple(c * 0.75 for c in color), 0.5)
        lo, hi = lambda v: v - (M if v == 0 else 0), lambda v: v + 1 + (M if v == 3 else 0)
        quad("fond", [(lo(x), lo(y), 0), (hi(x), lo(y), 0), (hi(x), hi(y), 0), (lo(x), hi(y), 0)], mat)
        level = [0.0]

        def poly(pts, m=white):
            level[0] += 0.002
            quad("picto", [(x + px, y + py, level[0]) for px, py in pts], m)

        def b(x0, y0, x1, y1, m=white):
            poly([(x0, y0), (x1, y0), (x1, y1), (x0, y1)], m)

        def d(cx, cy, r, m=white, sides=24, start=0.0):
            level[0] += 0.002
            ngon("picto", x + cx, y + cy, r, sides, level[0], m, start)

        def wheels(y0, *xs):
            for c in xs:
                d(c, y0, 0.08); d(c, y0, 0.035, mat)

        if k == 0:      # bouclier
            poly([(0.22, 0.5), (0.5, 0.18), (0.78, 0.5), (0.5, 0.6)]); b(0.22, 0.5, 0.78, 0.8)
            d(0.5, 0.56, 0.16, mat, 5, math.pi / 2)
        elif k == 1:    # flamme
            d(0.5, 0.38, 0.2); poly([(0.3, 0.4), (0.7, 0.4), (0.56, 0.84), (0.44, 0.7)]); d(0.5, 0.34, 0.1, mat)
        elif k == 2:    # croix
            b(0.4, 0.2, 0.6, 0.8); b(0.2, 0.4, 0.8, 0.6)
        elif k == 3:    # toque d'étudiant
            poly([(0.14, 0.6), (0.5, 0.44), (0.86, 0.6), (0.5, 0.76)]); poly([(0.3, 0.32), (0.7, 0.32), (0.7, 0.5), (0.3, 0.5)]); poly([(0.14, 0.62), (0.5, 0.47), (0.86, 0.62), (0.5, 0.78)]); b(0.79, 0.34, 0.83, 0.6)
        elif k == 4:    # enveloppe
            b(0.18, 0.28, 0.82, 0.72); poly([(0.18, 0.72), (0.22, 0.72), (0.52, 0.48), (0.48, 0.44)], mat); poly([(0.82, 0.72), (0.78, 0.72), (0.48, 0.48), (0.52, 0.44)], mat)
        elif k == 5:    # éclair
            poly([(0.56, 0.84), (0.26, 0.46), (0.5, 0.46), (0.62, 0.84)]); poly([(0.44, 0.16), (0.74, 0.54), (0.5, 0.54), (0.38, 0.16)])
        elif k == 6:    # goutte
            d(0.5, 0.4, 0.2); poly([(0.315, 0.47), (0.5, 0.2), (0.685, 0.47), (0.5, 0.84)])
        elif k == 7:    # trois flèches
            for a in (math.pi / 2, math.pi * 7 / 6, math.pi * 11 / 6):
                c, s = math.cos(a), math.sin(a)
                q = lambda u, v: (0.5 + u * c - v * s, 0.48 + u * s + v * c)
                poly([q(0.16, -0.22), q(0.26, -0.22), q(0.26, 0.1), q(0.16, 0.1)])
                poly([q(0.1, 0.1), q(0.32, 0.1), q(0.22, 0.26), q(0.2, 0.26)])
        elif k == 8:    # autobus
            b(0.16, 0.3, 0.84, 0.74)
            for q in range(3):
                b(0.21 + 0.2 * q, 0.5, 0.38 + 0.2 * q, 0.67, mat)
            wheels(0.3, 0.32, 0.68)
        elif k == 9:    # train
            b(0.3, 0.3, 0.7, 0.8); b(0.35, 0.52, 0.65, 0.72, mat); d(0.39, 0.4, 0.04, mat); d(0.61, 0.4, 0.04, mat)
            poly([(0.24, 0.18), (0.32, 0.18), (0.42, 0.3), (0.34, 0.3)]); poly([(0.76, 0.18), (0.68, 0.18), (0.58, 0.3), (0.66, 0.3)])
        elif k == 10:   # voiture
            b(0.16, 0.34, 0.84, 0.52); poly([(0.28, 0.52), (0.72, 0.52), (0.64, 0.7), (0.36, 0.7)]); wheels(0.34, 0.32, 0.68)
        elif k == 11:   # fronton à colonnes
            poly([(0.16, 0.62), (0.84, 0.62), (0.5, 0.82), (0.33, 0.72)]); b(0.18, 0.2, 0.82, 0.28)
            for q in range(4):
                b(0.24 + 0.16 * q, 0.28, 0.3 + 0.16 * q, 0.6)
        elif k == 12:   # antenne
            b(0.47, 0.16, 0.53, 0.56)
            for r in (0.34, 0.22):
                d(0.5, 0.56, r); d(0.5, 0.56, r - 0.05, mat)
            b(0.1, 0.1, 0.9, 0.52, mat); b(0.47, 0.16, 0.53, 0.56); d(0.5, 0.56, 0.08)
        elif k == 13:   # arbre
            b(0.46, 0.18, 0.54, 0.42); d(0.5, 0.56, 0.22); d(0.36, 0.46, 0.13); d(0.64, 0.46, 0.13)
        elif k == 14:   # cône de chantier
            b(0.22, 0.2, 0.78, 0.27); poly([(0.3, 0.27), (0.7, 0.27), (0.54, 0.8), (0.46, 0.8)]); poly([(0.36, 0.44), (0.64, 0.44), (0.61, 0.54), (0.39, 0.54)], mat)
        else:           # abri
            poly([(0.14, 0.48), (0.86, 0.48), (0.5, 0.82), (0.32, 0.65)]); b(0.24, 0.2, 0.76, 0.48); b(0.43, 0.2, 0.57, 0.38, mat)


def layer_solar(scene):
    cell = flat("cellule", (0.015, 0.03, 0.09), 0.15)
    line = flat("grille", (0.12, 0.15, 0.22), 0.3)
    frame = flat("cadre", (0.65, 0.66, 0.68), 0.4, 0.8)
    quad("panneau", [(-M, -M, 0), (2 + M, -M, 0), (2 + M, 3.2 + M, 0), (-M, 3.2 + M, 0)], cell)
    for k in range(13):
        box("ligne", k / 6 - 0.006, -M, 0, k / 6 + 0.006, 3.2 + M, 0.004, line)
    for k in range(21):
        quad("ligne", [(-M, 0.16 * k - 0.006, 0.006), (2 + M, 0.16 * k - 0.006, 0.006), (2 + M, 0.16 * k + 0.006, 0.006), (-M, 0.16 * k + 0.006, 0.006)], line)
    for x in (0.0, 1.0, 2.0):
        box("cadre", x - 0.03, -M, 0, x + 0.03, 3.2 + M, 0.02, frame)
    for y in (0.0, 1.6, 3.2):
        quad("cadre", [(-M, y - 0.03, 0.03), (2 + M, y - 0.03, 0.03), (2 + M, y + 0.03, 0.03), (-M, y + 0.03, 0.03)], frame)


def layer_zinc(scene):
    """Couverture de zinc à joints debout (les joints suivent la pente)."""
    mat = photo("plastered_wall_03", 4, 4, tint=(0.80, 0.88, 0.95), saturation=0.1, value=1.35, roughness=0.45, normal_strength=0.2)
    seam = flat("joint_debout", (0.42, 0.45, 0.48), 0.4, 0.5)
    quad("zinc", [(-M, -M, 0), (4 + M, -M, 0), (4 + M, 4 + M, 0), (-M, 4 + M, 0)], mat)
    for k in range(9):
        box("joint", 0.5 * k - 0.02, -M, 0, 0.5 * k + 0.02, 4 + M, 0.05, seam)


def render(scene, out, w, h, quality=90):
    tmp = out + ".png"
    scene.render.filepath = tmp
    bpy.ops.render.render(write_still=True)
    subprocess.run(["magick", tmp, "-resize", f"{SIZE}x{SIZE}!", "-quality", str(quality), out], check=True)
    os.remove(tmp)


def main():
    os.makedirs(OUT_DIR, exist_ok=True)
    builders = {
        "00_brique_fenetres": lambda s: layer_brick(s, True),
        "01_brique": lambda s: layer_brick(s, False),
        "02_enduit_fenetres": lambda s: layer_plaster(s, True),
        "03_enduit": lambda s: layer_plaster(s, False),
        "04_bardage_fenetres": lambda s: layer_siding(s, True),
        "05_bardage": lambda s: layer_siding(s, False),
        "06_immeuble": layer_apartment,
        "07_vitrine": layer_shop,
        "08_bureaux": layer_office,
        "09_industrie": layer_industrial,
        "10_tuiles": lambda s: layer_roof(s, "clay_roof_tiles_02", 4, 4, saturation=0.85),
        "11_ardoises": lambda s: layer_roof(s, "roof_slates_02", 4, 4, saturation=0.5, value=0.8),
        "12_toit_tole": lambda s: layer_roof(s, "box_profile_metal_sheet", 4, 4, saturation=0.15,
                                            value=1.6),
        "13_toit_plat": lambda s: layer_roof(s, "gravel_concrete", 8, 8, saturation=0.3),
        "14_asphalte": layer_asphalt,
        "15_marquage": layer_marking,
        "16_trottoir": lambda s: layer_roof(s, "square_concrete_pavers", 4, 4, saturation=0.12,
                                           value=1.25),
        "17_beton": lambda s: layer_roof(s, "concrete_wall_008", 4, 4, saturation=0.3),
        "18_pelouse": lambda s: layer_roof(s, "leafy_grass", 6, 6, tint=(0.8, 1.0, 0.7),
                                          saturation=1.2),
        "19_porte": layer_door,
        "20_chemin": lambda s: layer_roof(s, "gravel_road", 6, 6, saturation=0.8),
        "21_chantier": lambda s: layer_roof(s, "muddy_tracks", 6, 6, saturation=0.9),
        "22_fleche": layer_arrow,
        "23_glissiere": layer_guardrail,
        "24_balise": layer_beacon,
        "25_palissade": layer_hoarding,
        "26_lampe": layer_lamp,
        "27_villa": layer_villa,
        "28_panneaux_beton": layer_prefab,
        "29_moderne": layer_modern,
        "30_panneaux": layer_signs,
        "31_feux": layer_signal,
        "32_brique_claire": layer_light_brick,
        "33_loft": layer_loft,
        "34_colombage": layer_half_timber,
        "35_pierre_taille": layer_ashlar,
        "36_mur_rideau": layer_curtain_wall,
        "37_lames": layer_fins,
        "38_beton_grille": layer_concrete_grid,
        "39_hotel": layer_hotel,
        "40_vitrine_moderne": layer_modern_shop,
        "41_vitrine_bois": layer_wood_shop,
        "42_quai": layer_dock,
        "43_sandwich": layer_sandwich,
        "44_usine_brique": layer_brick_works,
        "45_enseignes": layer_shop_signs,
        "46_solaire": layer_solar,
        "51_pictos_services": layer_service_signs,
        "47_zinc": layer_zinc,
        "48_bardeaux": lambda s: layer_roof(s, "grey_roof_tiles", 4, 4, saturation=0.12, value=1.0),
        "49_cedre": lambda s: layer_roof(s, "synthetic_wood", 4, 4, saturation=0.9, value=1.25),
        "50_pierre": lambda s: layer_roof(s, "rustic_stone_wall", 4, 4, saturation=0.6, value=1.2),
    }
    only = set(ARGS[1:])
    for name, w, h in LAYERS:
        if only and name not in only:
            continue
        scene = reset()
        camera(scene, w, h)
        builders[name](scene)
        render(scene, os.path.join(OUT_DIR, f"{name}.jpg"), w, h)
        # Carte de détail : même scène, matériaux encodant normale et rugosité.
        detail_pass(scene)
        os.makedirs(os.path.join(OUT_DIR, "detail"), exist_ok=True)
        render(scene, os.path.join(OUT_DIR, "detail", f"{name}.jpg"), w, h, quality=94)
        print("couche", name)


main()
