"""Planche de contrôle des véhicules :
    blender -b --factory-startup --python tools/blender/preview_vehicles.py -- crates/render/assets/vehicles sortie.png [lod]
"""
import os, sys, glob, math
import bpy
from mathutils import Vector
A = sys.argv[sys.argv.index("--") + 1:]
D, OUT, LOD = A[0], A[1], (A[2] if len(A) > 2 else "0")
bpy.ops.wm.read_factory_settings(use_empty=True)
PAINT = [(0.5, 0.03, 0.03), (0.05, 0.12, 0.4), (0.8, 0.8, 0.8), (0.02, 0.02, 0.025), (0.25, 0.27, 0.3), (0.05, 0.22, 0.12)]
names = sorted(os.path.basename(p)[:-4] for p in glob.glob(D + "/*.glb"))
cols = max(1, math.ceil(math.sqrt(len(names)))) 
for i, n in enumerate(names):
    bpy.ops.import_scene.gltf(filepath=f"{D}/{n}.glb")
    m = bpy.data.materials.new(n); m.use_nodes = True
    nt = m.node_tree; b = next(x for x in nt.nodes if x.type == "BSDF_PRINCIPLED")
    c = nt.nodes.new("ShaderNodeTexImage"); c.image = bpy.data.images.load(f"{D}/{n}.jpg")
    k = nt.nodes.new("ShaderNodeTexImage"); k.image = bpy.data.images.load(f"{D}/{n}_masque.jpg"); k.image.colorspace_settings.name = "Non-Color"
    sep = nt.nodes.new("ShaderNodeSeparateColor"); nt.links.new(k.outputs[0], sep.inputs[0])
    mul = nt.nodes.new("ShaderNodeMix"); mul.data_type = "RGBA"; mul.blend_type = "MULTIPLY"
    s = {x.identifier: x for x in mul.inputs}
    nt.links.new(sep.outputs[0], s["Factor_Float"]); nt.links.new(c.outputs[0], s["A_Color"])
    s["B_Color"].default_value = (*PAINT[i % len(PAINT)], 1)
    nt.links.new(next(o for o in mul.outputs if o.type == "RGBA"), b.inputs["Base Color"])
    nt.links.new(sep.outputs[1], b.inputs["Roughness"])
    for o in list(bpy.context.selected_objects):
        if not o.name.startswith(f"lod{LOD}_"):
            bpy.data.objects.remove(o); continue
        o.data.materials.clear(); o.data.materials.append(m)
        o.location.x += (i % cols) * 4.6; o.location.y += (i // cols) * 9.5
sc = bpy.context.scene
bpy.ops.mesh.primitive_plane_add(size=200, location=(0, 0, 0))
sun = bpy.data.objects.new("s", bpy.data.lights.new("s", "SUN")); sun.data.energy = 3; sun.rotation_euler = (0.7, 0.3, 0.5); sc.collection.objects.link(sun)
w = bpy.data.worlds.new("w"); w.use_nodes = True; w.node_tree.nodes["Background"].inputs[0].default_value = (0.5, 0.65, 0.9, 1); sc.world = w
cam = bpy.data.objects.new("c", bpy.data.cameras.new("c")); sc.collection.objects.link(cam); sc.camera = cam
rows = math.ceil(len(names) / cols)
ctr = Vector(((cols - 1) * 2.3, (rows - 1) * 4.75, 0.8))
cam.location = ctr + Vector((-0.5, -1, 0.75)).normalized() * (12 + 9.5 * cols)
cam.rotation_euler = (ctr - cam.location).to_track_quat("-Z", "Y").to_euler()
cam.data.lens = 48
sc.render.engine = "CYCLES"; sc.cycles.samples = 24; sc.cycles.use_denoising = True
sc.render.resolution_x, sc.render.resolution_y = 1500, 1000
sc.render.filepath = OUT; bpy.ops.render.render(write_still=True)
