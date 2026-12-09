"""Outils de maillage communs aux modèles Blender de CityMayor (bateaux,
avions) : couleur par coin, sans texture ni matériau ; export glTF.

Repris de `make_boats.py` (mêmes conventions : quads de `grid` dans l'ordre
(i, j) → (i + 1, j) → (i + 1, j + 1) → (i, j + 1), faces vers l'extérieur,
le jeu élimine l'envers)."""

import math

import bmesh
import bpy
from mathutils import Vector


def lerp(a, b, t):
    return a + (b - a) * t


def smooth(t):
    t = max(0.0, min(1.0, t))
    return t * t * (3 - 2 * t)


class Prop:
    """Maillage à couleur par coin (une teinte par face)."""

    def __init__(self):
        self.bm = bmesh.new()
        self.color = self.bm.loops.layers.float_color.new("Col")

    def vert(self, p):
        return self.bm.verts.new(Vector(p))

    def face(self, verts, color):
        try:
            f = self.bm.faces.new(verts)
        except ValueError:
            return None
        for loop in f.loops:
            loop[self.color] = (*color, 1.0)
        return f

    def poly(self, pts, color):
        return self.face([self.vert(p) for p in pts], color)

    def twin(self, pts, color):
        """Polygone mince visible des deux côtés."""
        self.poly(pts, color)
        self.poly(list(pts)[::-1], color)

    def grid(self, rows, color, closed=False, flip=False):
        """Surface par rangées de points (sommets partagés : lissée).
        Quad (i, j) → (i + 1, j) → (i + 1, j + 1) → (i, j + 1) ; `color`
        fixe ou `color(i, j, centre)`."""
        vs = [[self.vert(p) for p in row] for row in rows]
        n = len(rows[0])
        span = n if closed else n - 1
        for i in range(len(rows) - 1):
            for j in range(span):
                j1 = (j + 1) % n
                quad = [vs[i][j], vs[i + 1][j], vs[i + 1][j1], vs[i][j1]]
                if flip:
                    quad = quad[::-1]
                uniq = []
                for v in quad:
                    if all((v.co - u.co).length > 1e-6 for u in uniq):
                        uniq.append(v)
                if len(uniq) < 3:
                    continue
                c = color(i, j, sum((v.co for v in uniq), Vector()) / len(uniq)) if callable(color) else color
                self.face(uniq, c)
        return vs

    def box(self, x0, x1, y0, y1, z0, z1, color, top=None, bottom=False):
        t = top or color
        self.poly([(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)], t)
        if bottom:
            self.poly([(x0, y1, z0), (x1, y1, z0), (x1, y0, z0), (x0, y0, z0)], color)
        self.poly([(x0, y0, z0), (x1, y0, z0), (x1, y0, z1), (x0, y0, z1)], color)
        self.poly([(x1, y1, z0), (x0, y1, z0), (x0, y1, z1), (x1, y1, z1)], color)
        self.poly([(x0, y1, z0), (x0, y0, z0), (x0, y0, z1), (x0, y1, z1)], color)
        self.poly([(x1, y0, z0), (x1, y1, z0), (x1, y1, z1), (x1, y0, z1)], color)

    def tube(self, path, r, color, n=6, cap=False):
        """Tube lisse le long d'une polyligne."""
        path = [Vector(p) for p in path]
        rows = []
        prev = None
        for k, q in enumerate(path):
            a = path[max(0, k - 1)]
            b = path[min(len(path) - 1, k + 1)]
            axis = (b - a).normalized()
            if prev is None:
                helper = Vector((0, 0, 1)) if abs(axis.z) < 0.9 else Vector((1, 0, 0))
                u = axis.cross(helper).normalized()
            else:
                u = (prev - axis * prev.dot(axis)).normalized()
            w = axis.cross(u).normalized()
            prev = u
            rows.append([q + (u * math.cos(2 * math.pi * i / n) + w * math.sin(2 * math.pi * i / n)) * r for i in range(n)])
        self.grid(rows, color, closed=True, flip=True)
        if cap:
            self.poly(rows[-1][::-1], color)
            self.poly(rows[0], color)

    def strut(self, a, b, r, color, n=4):
        self.tube([a, b], r, color, n=n)

    def cyl(self, x, y, z0, z1, r, color, n=10, cap=True, top=None, ry=None):
        ry = ry or r
        ring0 = [(x + r * math.cos(2 * math.pi * k / n), y + ry * math.sin(2 * math.pi * k / n), z0) for k in range(n)]
        ring1 = [(px, py, z1) for px, py, _ in ring0]
        self.grid([ring0, ring1], color, closed=True, flip=True)
        if cap:
            self.poly(ring1, top or color)

    def ellipsoid(self, c, rx, ry, rz, color, lat=6, lon=12, z_from=-1.0):
        """Ellipsoïde, ou calotte au-dessus de `z_from` (fraction de rz)."""
        cx, cy, cz = c
        lo = math.asin(max(-1.0, z_from))
        rows = []
        for i in range(lat + 1):
            phi = min(lo + (math.pi / 2 - lo) * i / lat, math.pi / 2 - 1e-4)
            rows.append([(cx + rx * math.cos(phi) * math.cos(2 * math.pi * k / lon),
                          cy + ry * math.cos(phi) * math.sin(2 * math.pi * k / lon),
                          cz + rz * math.sin(phi)) for k in range(lon)])
        self.grid(rows, color, closed=True, flip=True)
        if z_from > -1:
            self.poly(rows[0][::-1], color)

    def torus(self, c, axis, R, r, color, n=12, m=4):
        """Tore autour de l'axe `axis` ('x' ou 'y')."""
        cx, cy, cz = c
        rows = []
        for i in range(n):
            a = 2 * math.pi * i / n
            ring = []
            for j in range(m):
                b = 2 * math.pi * j / m
                rr = R + r * math.cos(b)
                h = r * math.sin(b)
                if axis == "y":
                    ring.append((cx + rr * math.cos(a), cy + h, cz + rr * math.sin(a)))
                else:
                    ring.append((cx + h, cy + rr * math.cos(a), cz + rr * math.sin(a)))
            rows.append(ring)
        rows.append(rows[0])
        vs = [[self.vert(p) for p in row] for row in rows[:-1]]
        vs.append(vs[0])
        for i in range(n):
            for j in range(m):
                j1 = (j + 1) % m
                quad = [vs[i][j], vs[i + 1][j], vs[i + 1][j1], vs[i][j1]]
                self.face(quad[::-1] if axis == "y" else quad, color)

    def to_object(self, name):
        mesh = bpy.data.meshes.new(name)
        self.bm.to_mesh(mesh)
        mesh.update()
        mesh.shade_smooth()
        mesh.set_sharp_from_angle(angle=math.radians(40))
        if mesh.color_attributes:
            mesh.color_attributes.active_color = mesh.color_attributes[0]
        obj = bpy.data.objects.new(name, mesh)
        bpy.context.scene.collection.objects.link(obj)
        return obj


def export(obj, path):
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(
        filepath=path, export_format="GLB", use_selection=True, export_apply=True, export_yup=True,
        export_normals=True, export_vertex_color="ACTIVE", export_materials="NONE", export_texcoords=False,
    )


def vertex_color_material(name):
    """Matériau qui montre la couleur des sommets, envers éliminé comme dans
    le jeu (planche de travail dans Blender ouvert)."""
    mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
    mat.use_nodes = True
    mat.use_backface_culling = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == "BSDF_PRINCIPLED")
    attr = next((n for n in nt.nodes if n.type == "VERTEX_COLOR"), None) or nt.nodes.new("ShaderNodeVertexColor")
    attr.layer_name = "Col"
    nt.links.new(attr.outputs[0], bsdf.inputs["Base Color"])
    bsdf.inputs["Roughness"].default_value = 0.45
    return mat
