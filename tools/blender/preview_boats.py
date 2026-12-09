"""Planche de contrôle des bateaux :
    blender -b --factory-startup --python tools/blender/preview_boats.py -- crates/render/assets/boats sortie.png [nom] [vue]

`vue` : "trois-quarts" (défaut), "profil", "haut", "proche".
"""
import glob
import math
import os
import sys

import bpy
from mathutils import Vector

A = sys.argv[sys.argv.index("--") + 1:]
D, OUT = A[0], A[1]
ONLY = A[2] if len(A) > 2 and A[2] != "-" else None
VIEW = A[3] if len(A) > 3 else "trois-quarts"
bpy.ops.wm.read_factory_settings(use_empty=True)
names = sorted(os.path.basename(p)[:-4] for p in glob.glob(D + "/*.glb"))
if ONLY:
    names = [n for n in names if n == ONLY]
mat = bpy.data.materials.new("vc")
mat.use_nodes = True
nt = mat.node_tree
bsdf = next(x for x in nt.nodes if x.type == "BSDF_PRINCIPLED")
attr = nt.nodes.new("ShaderNodeVertexColor")
nt.links.new(attr.outputs[0], bsdf.inputs["Base Color"])
bsdf.inputs["Roughness"].default_value = 0.55
y = 0.0
objs = []
for n in names:
    bpy.ops.import_scene.gltf(filepath=f"{D}/{n}.glb")
    for o in list(bpy.context.selected_objects):
        if o.type != "MESH":
            continue
        o.data.materials.clear()
        o.data.materials.append(mat)
        if o.data.color_attributes:
            attr.layer_name = o.data.color_attributes[0].name
        dims = o.dimensions
        o.location.y = y + dims.z / 2  # glTF Y-up importé : largeur sur y
        y += max(dims.y, dims.z) + 6
        objs.append(o)
sc = bpy.context.scene
bpy.ops.mesh.primitive_plane_add(size=2000, location=(0, 0, -0.2))
water = bpy.context.active_object
wm = bpy.data.materials.new("eau")
wm.use_nodes = True
wb = next(x for x in wm.node_tree.nodes if x.type == "BSDF_PRINCIPLED")
wb.inputs["Base Color"].default_value = (0.05, 0.18, 0.25, 1)
wb.inputs["Roughness"].default_value = 0.15
water.data.materials.append(wm)
sun = bpy.data.objects.new("s", bpy.data.lights.new("s", "SUN"))
sun.data.energy = 4
sun.rotation_euler = (0.8, 0.2, 2.4)
sc.collection.objects.link(sun)
w = bpy.data.worlds.new("w")
w.use_nodes = True
w.node_tree.nodes["Background"].inputs[0].default_value = (0.55, 0.7, 0.9, 1)
w.node_tree.nodes["Background"].inputs[1].default_value = 0.8
sc.world = w
lo = Vector((min(o.location.x - o.dimensions.x / 2 for o in objs), 0, 0))
hi_x = max(o.location.x + o.dimensions.x / 2 for o in objs)
span = max(hi_x - lo.x, y)
ctr = Vector(((lo.x + hi_x) / 2, (y - 6) / 2, 2.0))
cam = bpy.data.objects.new("c", bpy.data.cameras.new("c"))
sc.collection.objects.link(cam)
sc.camera = cam
dirs = {
    "trois-quarts": Vector((0.8, -1, 0.55)),
    "profil": Vector((0, -1, 0.08)),
    "haut": Vector((0.05, -0.3, 1)),
    "proche": Vector((0.9, -0.7, 0.35)),
    "arriere": Vector((-0.9, -0.7, 0.45)),
}
d = dirs.get(VIEW, dirs["trois-quarts"]).normalized()
cam.location = ctr + d * (span * 1.25 + 8)
cam.rotation_euler = (ctr - cam.location).to_track_quat("-Z", "Y").to_euler()
cam.data.lens = 50
try:
    sc.render.engine = "BLENDER_EEVEE"
except TypeError:
    sc.render.engine = "BLENDER_EEVEE_NEXT"
sc.render.resolution_x, sc.render.resolution_y = 1400, 800
sc.render.filepath = OUT
bpy.ops.render.render(write_still=True)
