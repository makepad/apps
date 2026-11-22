"""Packs a street lamp model (a Wavefront OBJ) into the engine's .lamp file (engine/hdri/resources/lamps, read by
lamp_model.rs). The lamp is normalised: its pole's foot at the origin, y up, its arm reaching along +z (over the road),
and its light's centre 1.0 up, so the engine scales it by the lamp height asked. Every face is one of three materials:
0 the pole (painted metal, the base and its fittings too), 1 the light (the glass or the LED window, lit after dusk),
2 the housing (the head's casing). The models known here are the ones the owner handed over (2026-11-07):

  python street_lamp_models.py modern  <street-light exported from Blender as OBJ, -Z forward, Y up>  modern.lamp
  python street_lamp_models.py classic "<Street Lamp.obj from Cinema 4D>"                           classic.lamp

The Blender one (street-light.fbx / Street_light.blend) is a 4.5 m LED cobra head on a straight pole with a short
arm; export it from Blender with its materials and triangulated, -Z forward and Y up (its arm then lies along +z). The
Cinema 4D one (Street Lamp.obj) is a globe lamp on a curved pole, its arm along +x in the file, turned here to +z.

The file: b"MPLAMP1\\0"; u32 vertices, u32 triangles; f32 light centre (3), light radius (its bound), light's
projected area (looking up at it), pole radius (near the foot), bound centre (3), bound radius; f32 quantisation
corner (3) and step (3); per vertex i16 q (3: position = corner + (q + 32500) * step) and i8 normal (3, over 127); per
triangle
u16 corners (3) and u8 material. Little-endian throughout, lengths in the normalised unit.
"""
import math
import struct
import sys

# Per model: the frame turn (file -> lamp: a function on (x, y, z)), the materials by their OBJ name (dropped when
# None), and whether `o` or `usemtl` names the part.
MODELS = {
    "modern": {
        "turn": lambda x, y, z: (x, y, z),
        "materials": {"Material.003": 0, "Material.004": 0, "Material.001": 2, "Light": 1, "Material.002": None},
        "key": "usemtl",
    },
    "classic": {
        # the arm along +x in the file: +x -> +z, +z -> -x (a proper turn about y)
        "turn": lambda x, y, z: (-z, y, x),
        "materials": {"Pole": 0, "ground": 0, "Cube.1": 0, "Cube.1_1": 0, "Root": 2, "OutherSide": 2, "Glass_Cap": 1},
        "key": "o",
    },
}


def read_obj(path, key):
    """The OBJ's vertices, normals and triangles (fanned), each triangle with the part name in force."""
    v, vn, tris = [], [], []
    part = None
    for line in open(path, encoding="utf-8", errors="ignore"):
        words = line.split()
        if not words:
            continue
        if words[0] == "v":
            v.append(tuple(float(t) for t in words[1:4]))
        elif words[0] == "vn":
            vn.append(tuple(float(t) for t in words[1:4]))
        elif words[0] == key:
            part = " ".join(words[1:])
        elif words[0] == "f":
            corners = []
            for w in words[1:]:
                bits = w.split("/")
                vi = int(bits[0])
                vi = vi - 1 if vi > 0 else len(v) + vi
                ni = None
                if len(bits) >= 3 and bits[2]:
                    ni = int(bits[2])
                    ni = ni - 1 if ni > 0 else len(vn) + ni
                corners.append((vi, ni))
            for k in range(1, len(corners) - 1):
                tris.append((part, corners[0], corners[k], corners[k + 1]))
    return v, vn, tris


def sub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def length(a):
    return math.sqrt(a[0] * a[0] + a[1] * a[1] + a[2] * a[2])


def unit(a):
    n = length(a)
    return (a[0] / n, a[1] / n, a[2] / n) if n > 1e-12 else (0.0, 0.0, 0.0)


def pack(kind, obj_path, out_path):
    spec = MODELS[kind]
    v, vn, tris = read_obj(obj_path, spec["key"])
    turn = spec["turn"]
    v = [turn(*p) for p in v]
    vn = [turn(*n) for n in vn]
    kept = []
    for part, a, b, c in tris:
        material = spec["materials"].get(part, 0)
        if material is None:
            continue
        kept.append((material, a, b, c))
    if not kept:
        raise SystemExit("no faces kept")
    # the vertices used, one per (position, normal) pair; a corner without a normal takes its face's
    verts = {}
    out_tris = []
    for material, a, b, c in kept:
        face = unit(cross(sub(v[b[0]], v[a[0]]), sub(v[c[0]], v[a[0]])))
        ids = []
        for vi, ni in (a, b, c):
            n = vn[ni] if ni is not None else face
            ids.append(verts.setdefault((v[vi], n), len(verts)))
        out_tris.append((material, ids))
    positions = [p for (p, n) in verts]
    normals = [unit(n) for (p, n) in verts]
    # the foot: the lowest vertices (the bottom 1 % of the height) centre the x and z axes, the lowest y is 0
    ys = [p[1] for p in positions]
    lo, hi = min(ys), max(ys)
    band = [p for p in positions if p[1] <= lo + 0.01 * (hi - lo)]
    foot = (sum(p[0] for p in band) / len(band), lo, sum(p[2] for p in band) / len(band))
    positions = [sub(p, foot) for p in positions]
    # the light: its centre from its vertices' bound, its height is the unit
    light_ids = sorted({i for (m, ids) in out_tris if m == 1 for i in ids})
    if not light_ids:
        raise SystemExit("no light faces")
    lp = [positions[i] for i in light_ids]
    light_min = tuple(min(p[k] for p in lp) for k in range(3))
    light_max = tuple(max(p[k] for p in lp) for k in range(3))
    light_c = tuple(0.5 * (light_min[k] + light_max[k]) for k in range(3))
    scale = 1.0 / light_c[1]
    positions = [(p[0] * scale, p[1] * scale, p[2] * scale) for p in positions]
    light_c = (light_c[0] * scale, 1.0, light_c[2] * scale)
    light_r = max(length(sub(positions[i], light_c)) for i in light_ids)
    # looking up at it: the light's footprint, an ellipse over its x and z extents
    light_area = 0.25 * math.pi * (light_max[0] - light_min[0]) * scale * (light_max[2] - light_min[2]) * scale
    # the pole's radius: half its thickness across the arm's plane (z) between 20 and 40 % up, clear of the base and
    # any door, where a curved pole still stands straight
    pole_ids = {i for (m, ids) in out_tris if m == 0 for i in ids}
    across = [positions[i][2] for i in pole_ids if 0.2 <= positions[i][1] <= 0.4]
    pole_r = 0.5 * (max(across) - min(across)) if across else 0.01
    bmin = tuple(min(p[k] for p in positions) for k in range(3))
    bmax = tuple(max(p[k] for p in positions) for k in range(3))
    bound_c = tuple(0.5 * (bmin[k] + bmax[k]) for k in range(3))
    bound_r = max(length(sub(p, bound_c)) for p in positions)
    # quantise over the bound
    step = tuple(max((bmax[k] - bmin[k]) / 65000.0, 1e-9) for k in range(3))
    if len(positions) > 65535:
        raise SystemExit("too many vertices for u16 corners")
    data = bytearray(b"MPLAMP1\0")
    data += struct.pack("<II", len(positions), len(out_tris))
    data += struct.pack("<3ffff3ff", *light_c, light_r, light_area, pole_r, *bound_c, bound_r)
    data += struct.pack("<3f3f", *bmin, *step)
    for p, n in zip(positions, normals):
        q = [int(round((p[k] - bmin[k]) / step[k])) - 32500 for k in range(3)]
        data += struct.pack("<3h3b", *q, *[max(-127, min(127, int(round(n[k] * 127.0)))) for k in range(3)])
    for material, ids in out_tris:
        data += struct.pack("<3HB", *ids, material)
    open(out_path, "wb").write(data)
    print(f"{kind}: {len(positions)} vertices, {len(out_tris)} triangles, {len(data)} bytes; light at {light_c}, "
          f"radius {light_r:.4f}, area {light_area:.5f}; pole radius {pole_r:.4f}; bound {bound_c} r {bound_r:.3f}; "
          f"height unit = {1.0 / scale:.3f} file units")


if __name__ == "__main__":
    kind, obj_path, out_path = sys.argv[1:4]
    pack(kind, obj_path, out_path)
