"""Binary STL reader and geometric summaries for comparing renders."""
import struct
import math


def read_stl(path):
    with open(path, "rb") as f:
        data = f.read()
    if len(data) < 84:
        raise ValueError("too short to be an STL")
    # Detect ASCII STL ("solid" header) and fall back to a tiny parser.
    if data[:5] == b"solid" and b"facet" in data[:200]:
        return _read_ascii(data)
    n = struct.unpack_from("<I", data, 80)[0]
    expect = 84 + n * 50
    if len(data) < expect:
        # header lies; recompute from length
        n = (len(data) - 84) // 50
    tris = []
    off = 84
    for _ in range(n):
        vals = struct.unpack_from("<12f", data, off)
        v0 = vals[3:6]
        v1 = vals[6:9]
        v2 = vals[9:12]
        tris.append((v0, v1, v2))
        off += 50
    return tris


def _read_ascii(data):
    text = data.decode("utf-8", "replace")
    tris = []
    verts = []
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("vertex"):
            parts = line.split()
            verts.append(tuple(float(x) for x in parts[1:4]))
            if len(verts) == 3:
                tris.append(tuple(verts))
                verts = []
    return tris


def bounds(tris):
    if not tris:
        return None
    xs = [v[0] for t in tris for v in t]
    ys = [v[1] for t in tris for v in t]
    zs = [v[2] for t in tris for v in t]
    return (min(xs), min(ys), min(zs)), (max(xs), max(ys), max(zs))


def volume(tris):
    """Signed volume by the divergence theorem (abs at the end)."""
    v = 0.0
    for a, b, c in tris:
        v += (
            a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
        ) / 6.0
    return abs(v)


def area(tris):
    s = 0.0
    for a, b, c in tris:
        u = (b[0] - a[0], b[1] - a[1], b[2] - a[2])
        w = (c[0] - a[0], c[1] - a[1], c[2] - a[2])
        cx = u[1] * w[2] - u[2] * w[1]
        cy = u[2] * w[0] - u[0] * w[2]
        cz = u[0] * w[1] - u[1] * w[0]
        s += 0.5 * math.sqrt(cx * cx + cy * cy + cz * cz)
    return s


def centroid(tris):
    """Volume centroid."""
    v = 0.0
    cx = cy = cz = 0.0
    for a, b, c in tris:
        t = (
            a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
        )
        v += t
        cx += t * (a[0] + b[0] + c[0])
        cy += t * (a[1] + b[1] + c[1])
        cz += t * (a[2] + b[2] + c[2])
    if v == 0:
        return None
    return (cx / (4 * v), cy / (4 * v), cz / (4 * v))


def summary(path):
    tris = read_stl(path)
    b = bounds(tris)
    return {
        "triangles": len(tris),
        "volume": volume(tris),
        "area": area(tris),
        "bounds_min": b[0] if b else None,
        "bounds_max": b[1] if b else None,
        "centroid": centroid(tris),
    }
