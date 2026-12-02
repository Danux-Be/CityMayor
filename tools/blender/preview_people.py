"""Planches de contrôle des habitants (relit les fichiers exportés) :
    blender -b --factory-startup --python tools/blender/preview_people.py -- crates/render/assets/people planche.png [lod]
    blender -b --factory-startup --python tools/blender/preview_people.py -- crates/render/assets/people mouvements.png mouvement nom
"""
import glob, math, os, sys
import bpy
from mathutils import Vector
A = sys.argv[sys.argv.index("--") + 1:]
D, OUT, MODE = A[0], A[1], (A[2] if len(A) > 2 else "0")
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.fps = 30

def load(n, lod, x, y, action=None, at=0.0):
    bpy.ops.import_scene.gltf(filepath=f"{D}/{n}.glb")
    m = bpy.data.materials.new(n); m.use_nodes = True
    nt = m.node_tree; b = next(q for q in nt.nodes if q.type == "BSDF_PRINCIPLED"); b.inputs["Roughness"].default_value = 0.8
    c = nt.nodes.new("ShaderNodeTexImage"); c.image = bpy.data.images.load(f"{D}/{n}.jpg", check_existing=True)
    k = nt.nodes.new("ShaderNodeTexImage"); k.image = bpy.data.images.load(f"{D}/{n}_masque.jpg", check_existing=True); k.image.colorspace_settings.name = "Non-Color"
    s = nt.nodes.new("ShaderNodeSeparateColor"); nt.links.new(k.outputs[0], s.inputs[0])
    cut = nt.nodes.new("ShaderNodeMath"); cut.operation = "GREATER_THAN"; cut.inputs[1].default_value = 0.4
    nt.links.new(s.outputs[2], cut.inputs[0]); nt.links.new(cut.outputs[0], b.inputs["Alpha"]); nt.links.new(c.outputs[0], b.inputs["Base Color"])
    rig = None
    for o in list(bpy.context.selected_objects):
        if o.type == "ARMATURE":
            rig = o
        elif o.type == "MESH" and not o.name.startswith(f"lod{lod}"):
            bpy.data.objects.remove(o)
        elif o.type == "MESH":
            o.data.materials.clear(); o.data.materials.append(m)
    rig.location.x += x; rig.location.y += y
    rig.animation_data.action = None
    for t in rig.animation_data.nla_tracks:
        t.mute = t.name.split(".")[0] != action
        if not t.mute:
            st = t.strips[0]; st.frame_start = st.frame_start - at * (st.frame_end - st.frame_start)
            st.extrapolation = "HOLD"
    return rig

if MODE in "012":
    names = sorted(os.path.basename(p)[:-4] for p in glob.glob(D + "/*.glb"))
    cols = 8
    for i, n in enumerate(names):
        load(n, MODE, (i % cols) * 1.1, (i // cols) * 0.0 + 0.0, "attente")
    w, h, rows = min(cols, len(names)) * 1.1, 2.1, math.ceil(len(names) / cols)
    done = {}
    for o in [o for o in bpy.data.objects if o.type == "ARMATURE"]:
        key = round(o.location.x, 2); k = done.get(key, 0); done[key] = k + 1
        o.location.z -= k * 2.1
    cam_at, cam_to, span = Vector(((w - 1.1) / 2, -20, 0.95 - (rows - 1) * 1.05)), Vector(((w - 1.1) / 2, 0, 0.95 - (rows - 1) * 1.05)), max(w, rows * 2.1 * 1.6)
    res = (1600, int(1600 * rows * 2.1 / w))
else:
    n = A[3]
    for i in range(8):
        load(n, 0, 0, i * 1.25, MODE, i / 8)
    cam_at, cam_to, span = Vector((-20, 4.4, 0.9)), Vector((0, 4.4, 0.9)), 10.4
    res = (1800, 400)
bpy.ops.mesh.primitive_plane_add(size=80, location=(0, 0, -0.002))
if MODE in "012": bpy.data.objects.remove(bpy.context.object)
sun = bpy.data.lights.new("s", "SUN"); sun.energy = 3; so = bpy.data.objects.new("s", sun); so.rotation_euler = (0.7, -0.3 if MODE in "012" else -0.9, 0.3); scene.collection.objects.link(so)
world = bpy.data.worlds.new("w"); scene.world = world; world.use_nodes = True
world.node_tree.nodes["Background"].inputs[0].default_value = (.75, .8, .85, 1); world.node_tree.nodes["Background"].inputs[1].default_value = 0.8
cam = bpy.data.cameras.new("c"); cam.type = "ORTHO"; cam.ortho_scale = span; co = bpy.data.objects.new("c", cam)
co.location = cam_at; co.rotation_euler = (cam_to - cam_at).to_track_quat("-Z", "Y").to_euler(); scene.collection.objects.link(co); scene.camera = co
scene.render.engine = "CYCLES"; scene.cycles.samples = 24; scene.cycles.device = "CPU"
scene.render.resolution_x, scene.render.resolution_y = res; scene.render.filepath = os.path.abspath(OUT)
scene.frame_set(0)
bpy.ops.render.render(write_still=True)
