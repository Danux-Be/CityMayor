"""Trains de fret de CityMayor (Blender, sans interface), modélisés ici.

    blender -b --factory-startup --python tools/blender/make_freight_train.py -- \\
        crates/render/assets/vehicles

Mêmes outils et même format que `make_train.py` (caisse, bogies, roues,
atlas et masque) ; deux modèles :
  fret_loco.glb / .jpg / _masque.jpg          locomotive électrique à
                                              deux cabines, quatre essieux
  wagon_conteneurs.glb / .jpg / _masque.jpg   wagon plat porte-conteneurs à
                                              bogies, un conteneur de 40
                                              pieds et un de 20

D'après des photos (Wikimedia Commons) : une locomotive électrique
moderne à cabines inclinées (style Siemens Vectron, « Vectron 193 289
Dresden Hbf.jpg ») et un wagon plat à longerons en ventre de poisson
(style Sgns, « AAE Containerwagen Sgns.jpg ») ; aucune livrée ni marque
copiée. La peinture du masque (R) prend la livrée de la locomotive et la
couleur des conteneurs, que le jeu varie d'un wagon à l'autre.

Mètres, Z vers le haut, avant vers -Y (+Z une fois en glTF), sol à z = 0
(dessus du rail) ; le milieu du modèle est le milieu de l'empattement.
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import bpy  # noqa: E402
import make_train as t  # noqa: E402

# Teintes de plus : fer (châssis), gris clair (toit), jaune (verrous),
# grilles, second conteneur.
FRAME, ROOF, YELLOW, GRILLE, BOX2, STEEL = range(10, 16)
t.TILES.update({
    FRAME: ((0.20, 0.21, 0.22), (0.0, 0.75, 0.0)),
    ROOF: ((0.55, 0.56, 0.57), (0.0, 0.55, 0.0)),
    YELLOW: ((0.85, 0.62, 0.08), (0.0, 0.5, 0.0)),
    GRILLE: ((0.50, 0.52, 0.53), (0.0, 0.6, 0.0)),
    BOX2: ((0.70, 0.71, 0.70), (0.0, 0.6, 0.0)),
    STEEL: ((0.36, 0.36, 0.37), (0.0, 0.55, 0.0)),
})

LOCO_HALF = 9.45
LOCO_BOGIE, LOCO_AXLES = 5.2, 1.5
WAGON_HALF = 9.85
WAGON_BOGIE, WAGON_AXLES = 7.1, 0.9
DECK_Z = 1.16
# Conteneurs : 40 et 20 pieds (longueur, largeur, hauteur).
FORTY, TWENTY, BOX_W, BOX_H = 12.19, 6.06, 2.44, 2.59


def side_polygon(m, x, profile, tile, outward):
    """Flanc plat à l'abscisse `x` : polygone (y, z) convexe."""
    pts = [(x, y, z) for y, z in profile]
    m.face(pts if outward < 0 else list(reversed(pts)), tile)


def prism(m, profile, half_w, tiles, sides=None):
    """Caisse extrudée en travers : profil (y, z) dans le sens trigonométrique
    vu de la gauche, bandes `tiles[k]` entre les points k et k+1."""
    n = len(profile)
    for k in range(n):
        (y0, z0), (y1, z1) = profile[k], profile[(k + 1) % n]
        m.face([(-half_w, y0, z0), (half_w, y0, z0), (half_w, y1, z1), (-half_w, y1, z1)], tiles[k])
    side_polygon(m, -half_w, profile, sides or t.PAINT, -1)
    side_polygon(m, half_w, profile, sides or t.PAINT, 1)


def buffers(m, y, outward, lod):
    """Tampons et attelage au bout `y` (vers `outward`)."""
    for x in (-0.875, 0.875):
        m.box(x - 0.22, x + 0.22, *sorted((y, y + outward * 0.08)), 0.83, 1.27, FRAME)
        if lod < 2:
            m.box(x - 0.12, x + 0.12, *sorted((y + outward * 0.08, y + outward * 0.5)), 0.93, 1.17, STEEL)
            m.box(x - 0.2, x + 0.2, *sorted((y + outward * 0.5, y + outward * 0.56)), 0.85, 1.25, STEEL)
    if lod < 2:
        m.box(-0.12, 0.12, *sorted((y, y + outward * 0.45)), 0.95, 1.12, t.DARK)


def loco(lod):
    m = t.Mesh()
    h = LOCO_HALF
    # Profil vu de gauche (y, z), de l'avant en bas, dans le sens
    # trigonométrique : face avant, pare-brise incliné, toit, arrière.
    nose = [(-h, 1.32), (-h, 2.22), (-h + 0.28, 2.42), (-h + 0.95, 3.55), (-h + 1.45, 3.92)]
    back = [(-y, z) for y, z in reversed(nose)]
    profile = nose + back
    tiles = [t.PAINT, t.DARK, t.GLASS, ROOF, ROOF, ROOF, t.GLASS, t.DARK, t.PAINT, FRAME]
    if lod == 2:
        profile = [(-h, 1.32), (-h, 2.3), (-h + 1.2, 3.9), (h - 1.2, 3.9), (h, 2.3), (h, 1.32)]
        tiles = [t.PAINT, t.GLASS, ROOF, t.GLASS, t.PAINT, FRAME]
    prism(m, profile, 1.42, tiles)
    # Châssis, jupe, réservoirs entre les bogies.
    m.box(-1.4, 1.4, -h + 0.1, h - 0.1, 1.05, 1.32, FRAME, skip=("top",))
    m.box(-1.0, 1.0, -2.6, 2.6, 0.55, 1.05, FRAME, skip=("top",))
    if lod < 2:
        for s in (-1, 1):
            x = s * 1.425
            # Bande blanche basse, cabines : porte et vitre latérale.
            m.box(x - 0.005, x + 0.005, -h + 1.0, h - 1.0, 1.55, 1.75, t.WHITE)
            for e in (-1, 1):
                y = e * (h - 2.15)
                m.box(x - 0.008, x + 0.008, y - 0.38, y + 0.38, 1.4, 3.3, t.DOOR)
                m.box(x - 0.01, x + 0.01, y - 0.32, y + 0.32, 2.55, 3.15, t.GLASS)
                yy = e * (h - 1.25)
                m.box(x - 0.008, x + 0.008, yy - 0.35, yy + 0.35, 2.5, 3.2, t.GLASS)
            # Grilles d'aération du compartiment machines.
            # Quatre grands panneaux gris à lamelles, en haut du flanc.
            for k in (-1.5, -0.5, 0.5, 1.5):
                y = k * 2.3
                m.box(x - 0.012, x + 0.012, y - 1.0, y + 1.0, 2.7, 3.55, GRILLE)
                if lod == 0:
                    for z in [2.78 + 0.11 * i for i in range(7)]:
                        m.box(x - 0.022, x + 0.022, y - 0.95, y + 0.95, z, z + 0.035, t.DARK)
            # Mains courantes aux portes.
            if lod == 0:
                for e in (-1, 1):
                    y = e * (h - 2.15)
                    for d in (-0.48, 0.48):
                        m.box(x + s * 0.03, x + s * 0.06, y + d - 0.025, y + d + 0.025, 1.45, 3.1, STEEL)
        # Phares et feux rouges, aux deux bouts ; bandeau noir du pare-brise.
        for e in (-1, 1):
            y = e * (h + 0.01)
            for x in (-0.95, 0.95):
                m.box(x - 0.2, x + 0.2, *sorted((y, y - e * 0.04)), 1.62, 1.82, t.LIGHT, skip=())
                m.box(x - 0.08, x + 0.08, *sorted((y, y - e * 0.04)), 1.9, 2.02, t.RED)
            m.box(-0.18, 0.18, *sorted((e * (h - 1.38), e * (h - 1.42))), 3.75, 3.86, t.LIGHT)
            buffers(m, e * h, e, lod)
        # Toit : appareillage, deux pantographes.
        m.box(-0.9, 0.9, -3.2, 3.2, 3.92, 4.18, ROOF)
        m.box(-0.35, 0.35, -1.0, 1.0, 4.18, 4.45, STEEL)
    for y in (-(h - 3.3), h - 3.3):
        t.pantograph(m, y, lod)
    hubs = []
    for b in (-LOCO_BOGIE, LOCO_BOGIE):
        bogie(m, b, lod, LOCO_AXLES)
        for y in (b - LOCO_AXLES, b + LOCO_AXLES):
            hubs += [(x, y, t.WHEEL_R) for x in (-t.WHEEL_X, t.WHEEL_X)]
    return m, hubs


def bogie(m, y, lod, axles):
    """Bogie : cadre, longerons latéraux, boîtes d'essieux, ressorts."""
    m.box(-0.55, 0.55, y - axles - 0.4, y + axles + 0.4, 0.42, 0.68, FRAME, skip=("top",))
    if lod < 2:
        for s in (-1, 1):
            m.box(s * 0.95, s * 1.12, y - axles - 0.55, y + axles + 0.55, 0.45, 0.8, FRAME)
            for a in (y - axles, y + axles):
                m.box(s * 0.9, s * 1.2, a - 0.22, a + 0.22, 0.32, 0.62, t.DARK)
            if lod == 0:
                m.box(s * 0.98, s * 1.1, y - 0.35, y + 0.35, 0.8, 1.0, t.GREY)


def container(m, y0, y1, z0, tile, lod):
    """Conteneur de `y0` à `y1`, posé à `z0` : ondulations des flancs,
    portes et verrous à l'arrière (+Y), coins."""
    w = BOX_W * 0.5
    z1 = z0 + BOX_H
    m.box(-w, w, y0, y1, z0, z1, tile)
    if lod == 2:
        return
    # Ondulations (nervures verticales des flancs).
    step = 0.28 if lod == 0 else 0.0
    if step:
        y = y0 + 0.3
        while y < y1 - 0.3:
            for s in (-1, 1):
                m.box(s * w, s * (w + 0.025), y, y + 0.12, z0 + 0.12, z1 - 0.12, tile)
            y += step
    # Rails haut et bas, coins.
    for s in (-1, 1):
        m.box(s * (w - 0.02), s * (w + 0.03), y0, y1, z0, z0 + 0.12, tile)
        m.box(s * (w - 0.02), s * (w + 0.03), y0, y1, z1 - 0.12, z1, tile)
    for yy in (y0, y1 - 0.18):
        for s in (-1, 1):
            for z in (z0, z1 - 0.12):
                m.box(s * w - 0.1, s * w + 0.1, yy, yy + 0.18, z, z + 0.12, t.DARK)
    # Portes : deux battants et quatre barres de verrouillage.
    m.box(-w + 0.05, w - 0.05, y1, y1 + 0.02, z0 + 0.12, z1 - 0.12, tile)
    for x in (-0.85, -0.35, 0.35, 0.85):
        m.box(x - 0.025, x + 0.025, y1 + 0.02, y1 + 0.06, z0 + 0.15, z1 - 0.15, STEEL)
    m.box(-0.01, 0.01, y1 + 0.02, y1 + 0.05, z0 + 0.12, z1 - 0.12, t.DARK)


def wagon(lod):
    m = t.Mesh()
    h = WAGON_HALF
    # Plancher mince et longerons en ventre de poisson.
    m.box(-1.35, 1.35, -h + 0.35, h - 0.35, DECK_Z - 0.12, DECK_Z, STEEL)
    belly = [(-h + 0.35, DECK_Z - 0.12), (-4.6, DECK_Z - 0.12), (-3.2, 0.52), (3.2, 0.52), (4.6, DECK_Z - 0.12), (h - 0.35, DECK_Z - 0.12),
             (h - 0.35, DECK_Z), (-h + 0.35, DECK_Z)]
    for x in (-1.32, 1.26):
        pts = [(x, y, z) for y, z in belly]
        m.face(pts, STEEL)
        m.face([(x + 0.06, y, z) for y, z in reversed(belly)], STEEL)
        # Semelle sous le ventre.
        for (ya, za), (yb, zb) in zip(belly[:5], belly[1:6]):
            m.face([(x - 0.15, ya, za), (x + 0.21, ya, za), (x + 0.21, yb, zb), (x - 0.15, yb, zb)], STEEL)
    if lod < 2:
        # Traverses et têtes de wagon.
        for y in (-h + 0.35, h - 0.65):
            m.box(-1.4, 1.4, y, y + 0.3, 0.8, DECK_Z, STEEL)
        for e in (-1, 1):
            buffers(m, e * (h - 0.05), e, lod)
        # Verrous jaunes (aux coins des conteneurs) et marchepieds.
        for y in (-h + 0.6, -h + 0.6 + FORTY, h - 0.6 - TWENTY, h - 0.6):
            for x in (-1.2, 1.2):
                m.box(x - 0.08, x + 0.08, y - 0.08, y + 0.08, DECK_Z, DECK_Z + 0.08, YELLOW)
    # Conteneurs : 40 pieds à l'avant, 20 pieds à l'arrière.
    y0 = -h + 0.55
    container(m, y0, y0 + FORTY, DECK_Z, t.PAINT, lod)
    container(m, h - 0.55 - TWENTY, h - 0.55, DECK_Z, BOX2, lod)
    hubs = []
    for b in (-WAGON_BOGIE, WAGON_BOGIE):
        bogie(m, b, lod, WAGON_AXLES)
        for y in (b - WAGON_AXLES, b + WAGON_AXLES):
            hubs += [(x, y, t.WHEEL_R) for x in (-t.WHEEL_X, t.WHEEL_X)]
    return m, hubs


def export(build, name, wheel_r):
    from mathutils import Vector
    bpy.ops.wm.read_factory_settings(use_empty=True)
    t.WHEEL_R = wheel_r
    nodes = []
    for lod in range(3):
        m, hubs = build(lod)
        nodes.append(m.object(f"lod{lod}_corps"))
        for k, hub in enumerate(hubs):
            nodes.append(t.wheel(lod, k, Vector(hub)))
    bpy.ops.object.select_all(action="DESELECT")
    for o in nodes:
        o.select_set(True)
    print(name, {n.name: len(n.data.polygons) for n in nodes if "corps" in n.name})
    bpy.ops.export_scene.gltf(filepath=os.path.join(t.OUT, name + ".glb"), export_format="GLB", use_selection=True,
                              export_materials="NONE", export_tangents=False, export_yup=True, export_animations=False)
    color, mask = t.atlas()
    t.save(name, color, False)
    t.save(name + "_masque", mask, True)


if __name__ == "__main__":
    os.makedirs(t.OUT, exist_ok=True)
    export(loco, "fret_loco", 0.625)
    export(wagon, "wagon_conteneurs", 0.46)
