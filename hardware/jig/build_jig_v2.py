# Blender (bpy) script: builds the UART probe jig for the MJSXJ05CM lens board.
# Frame: origin = centre of the flash chip body on the PCB surface, X right, Y up, Z up
# (top view matches the user's photo with the lens at the top). Units: mm.
import bpy, bmesh, math, os, sys
from mathutils import Matrix, Vector

OUT = sys.argv[sys.argv.index('--') + 1]
os.makedirs(OUT, exist_ok=True)

# ---- measured board geometry (from photo, chip lead pitch 1.27 mm as scale); y_img points down
PADS_IMG = {'G': (5.345, 2.610), 'T': (5.382, 5.064), 'R': (3.270, 5.184)}
UNUSED_IMG = (5.383, 7.189)
POST_IMG, POST_R_CUT = (10.04, -0.40), 2.2
LENS_Y_IMG = -1.9                     # lens holder: nothing allowed at y_img < this
CHIP_HALF = (2.615, 2.64)             # SOP8 208 mil body (D/2, E1/2)
CHIP_TOP = 1.95
LEAD_TIP_Y_IMG = 4.2

# ---- jig parameters
THETA = math.radians(20)
AZ = {'G': 40, 'T': 120, 'R': 210}    # tilt azimuth, degrees, image frame (0 = right, 90 = down)
CH = 2.85                             # square channel for 2.54 mm Dupont housings
RIB_W, RIB_H = 0.6, 0.30              # crush rib on one channel face (friction grip)
M1_IMG, M1_HOLE_R = (-8.34, 3.38), 1.35   # mounting hole (2.07 mm) -> screw clearance 2.7 mm
M1_RING_R = 2.45                      # gold ring radius (4.98 mm)
ARM_R = 3.0                           # arm outline radius around the hole (board edge is ~3.3 mm away)
HEAD_R, FLOOR = 2.4, 1.2              # counterbore for the screw head, material left under the head
ARM_Z = 0.2                           # arm underside clearance over vias
PIN_D = 1.3                           # hole for the ~0.64 mm male pin
S_FLOOR = 4.6                         # along-axis distance where the square channel starts
Z_TOP = 9.0
WALL = 1.2
POCKET_CLR = 0.2
WALL_BOTTOM = 0.6

def img2m(x, y): return Vector((x, -y))

def axis(name):
    az = math.radians(AZ[name])
    return Vector((math.sin(THETA) * math.cos(az), -math.sin(THETA) * math.sin(az), math.cos(THETA)))

def side_vec(name):
    az = math.radians(AZ[name])
    return Vector((-math.sin(az), -math.cos(az), 0.0)).normalized()

def new_obj(name, bm):
    me = bpy.data.meshes.new(name); bm.to_mesh(me); bm.free()
    ob = bpy.data.objects.new(name, me); bpy.context.collection.objects.link(ob); return ob

def box(name, x0, x1, y0, y1, z0, z1):
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    ob = new_obj(name, bm)
    ob.scale = (x1 - x0, y1 - y0, z1 - z0)
    ob.location = ((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2)
    return ob

def prism(name, pts2d, z0, z1):
    bm = bmesh.new()
    vb = [bm.verts.new((p[0], p[1], z0)) for p in pts2d]
    vt = [bm.verts.new((p[0], p[1], z1)) for p in pts2d]
    bm.faces.new(list(reversed(vb))); bm.faces.new(vt)
    n = len(pts2d)
    for i in range(n):
        bm.faces.new((vb[i], vb[(i + 1) % n], vt[(i + 1) % n], vt[i]))
    bm.normal_update()
    return new_obj(name, bm)

def oriented_box(name, origin, a, u, w_u, w_v, s0, s1):
    v = a.cross(u).normalized()
    bm = bmesh.new()
    bmesh.ops.create_cube(bm, size=1.0)
    ob = new_obj(name, bm)
    M = Matrix((
        (u.x * w_u, v.x * w_v, a.x * (s1 - s0), 0),
        (u.y * w_u, v.y * w_v, a.y * (s1 - s0), 0),
        (u.z * w_u, v.z * w_v, a.z * (s1 - s0), 0),
        (0, 0, 0, 1)))
    centre = origin + a * ((s0 + s1) / 2)
    ob.matrix_world = Matrix.Translation(centre) @ M
    return ob

def cylinder_along(name, origin, a, r, s0, s1, seg=32):
    bm = bmesh.new()
    bmesh.ops.create_cone(bm, cap_ends=True, segments=seg, radius1=r, radius2=r, depth=1.0)
    ob = new_obj(name, bm)
    rot = a.to_track_quat('Z', 'Y').to_matrix().to_4x4()
    ob.matrix_world = Matrix.Translation(origin + a * ((s0 + s1) / 2)) @ rot @ Matrix.Diagonal((1, 1, s1 - s0, 1))
    return ob

def apply_all(ob):
    for o in bpy.context.selected_objects: o.select_set(False)
    bpy.context.view_layer.objects.active = ob
    ob.select_set(True)
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    ob.select_set(False)

def boolean(target, tool, op):
    m = target.modifiers.new('b', 'BOOLEAN'); m.operation = op; m.solver = 'EXACT'; m.object = tool
    bpy.context.view_layer.objects.active = target
    bpy.ops.object.modifier_apply(modifier=m.name)
    bpy.data.objects.remove(tool, do_unlink=True)

def hull2d(pts):
    pts = sorted(set((round(p[0], 4), round(p[1], 4)) for p in pts))
    def cross(o, a, b): return (a[0]-o[0])*(b[1]-o[1]) - (a[1]-o[1])*(b[0]-o[0])
    lo, up = [], []
    for p in pts:
        while len(lo) >= 2 and cross(lo[-2], lo[-1], p) <= 0: lo.pop()
        lo.append(p)
    for p in reversed(pts):
        while len(up) >= 2 and cross(up[-2], up[-1], p) <= 0: up.pop()
        up.append(p)
    return lo[:-1] + up[:-1]

for ob in list(bpy.data.objects): bpy.data.objects.remove(ob, do_unlink=True)

# ---- footprint of the main block
pts = []
for name, (px, py) in PADS_IMG.items():
    pad = img2m(px, py)
    a = axis(name); u = side_vec(name); v = a.cross(u).normalized()
    for z in (CHIP_TOP, Z_TOP):
        s = z / a.z
        c = Vector((pad.x, pad.y, 0)) + a * s
        hu, hv = CH / 2 + WALL, (CH / 2 + WALL) / math.cos(THETA)
        dirv = Vector((v.x, v.y, 0)).normalized()
        for su in (-1, 1):
            for sv in (-1, 1):
                q = c + u * (su * hu) + dirv * (sv * hv)
                pts.append((q.x, q.y))
px0, px1 = -(CHIP_HALF[0] + POCKET_CLR + 1.0), (CHIP_HALF[0] + POCKET_CLR + 1.0)
pts += [(px0, -LENS_Y_IMG + 0.1), (px1, -LENS_Y_IMG + 0.1), (px0, -(LEAD_TIP_Y_IMG + 1.25)), (px1, -(LEAD_TIP_Y_IMG + 1.25))]
jig = prism('jig', hull2d(pts), CHIP_TOP, Z_TOP)

# registration walls beside the chip's lead-free sides, and a stop behind the bottom lead row
inner = CHIP_HALF[0] + POCKET_CLR
for nm, x0, x1, y0, y1 in (
        ('wall_left', -inner - 1.0, -inner, -LENS_Y_IMG + 0.1, -(LEAD_TIP_Y_IMG + 1.25)),
        ('wall_right', inner, inner + 1.0, -LENS_Y_IMG + 0.1, -2.4),
        ('stop', -inner - 1.0, 0.8, -(LEAD_TIP_Y_IMG + 0.2), -(LEAD_TIP_Y_IMG + 1.25))):
    w = box(nm, x0, x1, min(y0, y1), max(y0, y1), WALL_BOTTOM, CHIP_TOP + 0.5)
    apply_all(w); boolean(jig, w, 'UNION')

# arm to the mounting hole, full height so it prints flat on the bed
m1 = img2m(*M1_IMG)
arm_pts = [(m1.x + ARM_R * math.cos(t), m1.y + ARM_R * math.sin(t)) for t in [i * 2 * math.pi / 48 for i in range(48)]]
arm_pts += [(-4.5, -(LENS_Y_IMG - 0.3) * 1 + 0.0) if False else (-4.5, 1.6), (-(CHIP_HALF[0] + POCKET_CLR), 1.6),
            (-4.5, -(LEAD_TIP_Y_IMG + 1.25)), (-(CHIP_HALF[0] + POCKET_CLR), -(LEAD_TIP_Y_IMG + 1.25))]
arm = prism('arm', hull2d(arm_pts), ARM_Z, Z_TOP)
apply_all(arm); boolean(jig, arm, 'UNION')
bm = bmesh.new(); bmesh.ops.create_cone(bm, cap_ends=True, segments=64, radius1=M1_RING_R, radius2=M1_RING_R, depth=ARM_Z + 0.4)
boss = new_obj('boss', bm); boss.location = (m1.x, m1.y, (ARM_Z + 0.4) / 2); apply_all(boss); boolean(jig, boss, 'UNION')

# keep-outs: lens holder above, brass post
lens = box('lens_cut', -30, 30, -LENS_Y_IMG, 30, -5, 40); apply_all(lens); boolean(jig, lens, 'DIFFERENCE')
pm = img2m(*POST_IMG)
bm = bmesh.new(); bmesh.ops.create_cone(bm, cap_ends=True, segments=64, radius1=POST_R_CUT, radius2=POST_R_CUT, depth=40)
post = new_obj('post_cut', bm); post.location = (pm.x, pm.y, 10); apply_all(post); boolean(jig, post, 'DIFFERENCE')

# screw: clearance hole through the floor, counterbore for the head from the top
for nm, r, z0, z1 in (('screw', M1_HOLE_R, -2, 3), ('head', HEAD_R, FLOOR, 30)):
    bm = bmesh.new(); bmesh.ops.create_cone(bm, cap_ends=True, segments=64, radius1=r, radius2=r, depth=z1 - z0)
    c = new_obj(nm, bm); c.location = (m1.x, m1.y, (z0 + z1) / 2); apply_all(c); boolean(jig, c, 'DIFFERENCE')

# channels and pin holes
for name, (px, py) in PADS_IMG.items():
    pad = img2m(px, py); origin = Vector((pad.x, pad.y, 0))
    a = axis(name); u = side_vec(name)
    ch = oriented_box('ch_' + name, origin, a, u, CH, CH, S_FLOOR, 40); apply_all(ch)
    rib = oriented_box('rib_' + name, origin + u * (CH / 2 - RIB_H / 2 + 0.02), a, u, RIB_H + 0.04, RIB_W, S_FLOOR - 1, 41); apply_all(rib)
    boolean(ch, rib, 'DIFFERENCE')
    boolean(jig, ch, 'DIFFERENCE')
    pin = cylinder_along('pin_' + name, origin, a, PIN_D / 2, -2, S_FLOOR + 0.4); apply_all(pin); boolean(jig, pin, 'DIFFERENCE')
    # chamfer-like entry cone on top is unnecessary; engrave the letter beside the channel exit
    s_top = Z_TOP / a.z
    exitc = origin + a * s_top
    lab = Vector((exitc.x, exitc.y, 0)) - Vector((a.x, a.y, 0)).normalized() * 0.0
    bpy.ops.object.text_add(location=(0, 0, 0))
    t = bpy.context.active_object; t.data.body = name; t.data.size = 2.4; t.data.extrude = 0.35
    t.data.align_x = 'CENTER'; t.data.align_y = 'CENTER'
    t['exit'] = (exitc.x, exitc.y)
    t.name = 'txt_' + name

# place letters next to channel exits, on the top face, then engrave
offsets = {'G': (2.9, 0.4), 'T': (2.6, -2.2), 'R': (-0.2, 2.5)}
for name in PADS_IMG:
    t = bpy.data.objects['txt_' + name]
    ex, ey = t['exit']; dx, dy = offsets[name]
    t.location = (ex + dx, ey + dy, Z_TOP - 0.3)
    bpy.context.view_layer.objects.active = t
    for o in bpy.context.selected_objects: o.select_set(False)
    t.select_set(True)
    bpy.ops.object.convert(target='MESH')
    apply_all(t)
    boolean(jig, t, 'DIFFERENCE')

# report and export (use orientation) plus a print-ready copy (top face down on the bed)
bm = bmesh.new(); bm.from_mesh(jig.data)
vol = bm.calc_volume(); bb = [v.co for v in bm.verts]; bm.free()
xs = [p.x for p in bb]; ys = [p.y for p in bb]; zs = [p.z for p in bb]
print('JIG volume_mm3=%.1f bbox x[%.2f,%.2f] y[%.2f,%.2f] z[%.2f,%.2f]' % (vol, min(xs), max(xs), min(ys), max(ys), min(zs), max(zs)))
print('JIG manifold:', all(e.is_manifold for e in jig.data.edges) if hasattr(jig.data.edges[0], 'is_manifold') else 'n/a')

bpy.ops.object.select_all(action='DESELECT'); jig.select_set(True); bpy.context.view_layer.objects.active = jig
bpy.ops.wm.stl_export(filepath=os.path.join(OUT, 'jig_v2_use_orientation.stl'), export_selected_objects=True, apply_modifiers=True)
jig.matrix_world = Matrix.Rotation(math.pi, 4, 'X') @ jig.matrix_world
apply_all(jig)
zmin = min(v.co.z for v in jig.data.vertices)
jig.location.z -= zmin; apply_all(jig)
jig.select_set(True); bpy.context.view_layer.objects.active = jig
bpy.ops.wm.stl_export(filepath=os.path.join(OUT, 'suporte_uart_v2.stl'), export_selected_objects=True, apply_modifiers=True)
print('EXPORTED', OUT)
