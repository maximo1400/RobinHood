#!/usr/bin/env python3
"""Grow and paint tree canopies from scratch, as replacements for Sherwood's (no original pixel is used).

    grow_tree.py OUT_DIR [NAME...]      writes OUT_DIR/ArbreNN.png, RGBA at twice the original's size

A canopy is a set of leaf clumps placed by hand (x, y, radius in output pixels), given depth by one big dome,
joined to the painted trunk by curved limbs. Leaves are small folded blades in 3D, lit from the upper left,
shaded by the leaves between them and the light, and composited back to front in slices, each slice
casting a soft shadow on what lies behind it. Needs numpy, scipy and pillow.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import gaussian_filter
from scipy.spatial import cKDTree

SS = 3  # supersampling
SLICES = 30
LIGHT = np.array([-0.50, -0.70, 0.51])  # x right, y down, z towards the viewer
BARK = np.array([92, 74, 58.0])

TREES = {
    # Round tree at the camp's edge: green, turning gold.
    "Arbre04": dict(
        size=(600, 474), seed=4, trunk=(350, 402, 15), density=1.0, leaf=(6.5, 11), mean=(84, 73, 19),
        clumps=[(398, 52, 40), (330, 72, 38), (448, 92, 44), (385, 118, 50), (300, 120, 34), (118, 158, 46), (70, 205, 38),
                (180, 160, 40), (215, 205, 44), (130, 235, 52), (48, 285, 34), (95, 310, 44), (165, 300, 46), (150, 375, 42),
                (215, 392, 38), (240, 335, 36), (232, 270, 38), (300, 200, 48), (368, 195, 54), (440, 170, 50), (505, 195, 40),
                (552, 185, 30), (470, 240, 52), (545, 255, 36), (400, 275, 54), (330, 285, 40), (510, 320, 42), (440, 335, 46),
                (375, 360, 38), (470, 385, 28), (330, 385, 22)],
        limbs=[(350, 402, 240, 380, 175, 330), (240, 380, 225, 310, 215, 220), (350, 402, 330, 330, 300, 210),
               (350, 402, 380, 300, 385, 110), (350, 402, 410, 320, 505, 220), (240, 380, 170, 340, 90, 300),
               (350, 402, 380, 350, 500, 310), (330, 330, 250, 230, 130, 180), (380, 300, 440, 200, 450, 100)],
        colours=[((70, 92, 26), 5), ((104, 116, 34), 4), ((150, 140, 42), 2.6), ((186, 140, 40), 1.5), ((176, 92, 30), 0.8)]),
    # Wide crown below the camera, cut by the map's edge.
    "Arbre05": dict(
        size=(736, 462), seed=5, trunk=(400, 520, 20), density=1.0, leaf=(6.5, 11.5), mean=(71, 62, 15),
        clumps=[(222, 40, 32), (205, 92, 40), (265, 105, 42), (330, 75, 32), (352, 70, 26), (300, 160, 48), (225, 165, 42),
                (170, 130, 30), (70, 185, 34), (120, 205, 44), (55, 250, 40), (110, 275, 50), (45, 320, 34), (180, 265, 50),
                (150, 345, 44), (75, 375, 34), (70, 435, 34), (130, 440, 36), (245, 240, 54), (320, 235, 56), (385, 200, 46),
                (455, 165, 42), (515, 145, 40), (570, 150, 36), (610, 170, 26), (520, 215, 48), (440, 255, 56), (370, 315, 56),
                (285, 320, 50), (225, 335, 44), (300, 400, 40), (230, 430, 36), (380, 395, 44), (450, 340, 52), (520, 300, 48),
                (585, 235, 42), (650, 235, 38), (690, 280, 28), (600, 310, 42), (660, 330, 30), (500, 385, 36), (590, 365, 26),
                (330, 445, 34), (420, 440, 28)],
        limbs=[(400, 520, 330, 380, 180, 270), (400, 520, 370, 350, 270, 110), (400, 520, 420, 380, 510, 160),
               (400, 520, 480, 400, 640, 250), (330, 400, 200, 420, 80, 400), (180, 270, 120, 240, 60, 200),
               (420, 380, 520, 340, 600, 330)],
        colours=[((58, 84, 30), 5), ((92, 110, 38), 4), ((138, 136, 48), 2.4), ((176, 132, 40), 1.3), ((160, 82, 28), 0.7)]),
    # Olive and old gold, in the shade by the stream; the wasp nest at (217, 357) stays clear.
    "Arbre06": dict(
        size=(560, 400), seed=6, trunk=(290, 262, 14), density=0.95, leaf=(6, 10), mean=(59, 45, 6), clear=(217, 350, 34),
        clumps=[(150, 48, 32), (110, 85, 34), (170, 95, 42), (225, 55, 36), (290, 45, 36), (350, 55, 40), (240, 110, 48),
                (310, 105, 50), (380, 105, 48), (430, 85, 36), (480, 110, 34), (445, 140, 42), (515, 150, 28), (500, 190, 32),
                (420, 190, 40), (355, 165, 42), (285, 170, 38), (210, 165, 42), (145, 150, 42), (95, 145, 34), (60, 195, 32),
                (115, 210, 42), (175, 225, 36), (70, 255, 32), (125, 275, 38), (75, 310, 30), (120, 335, 32), (160, 305, 24),
                (455, 225, 28), (385, 225, 24), (95, 365, 20)],
        limbs=[(290, 262, 240, 200, 170, 110), (290, 262, 290, 180, 240, 60), (290, 262, 320, 170, 350, 60),
               (290, 262, 370, 210, 450, 140), (232, 290, 160, 260, 90, 200), (232, 290, 170, 300, 110, 320),
               (380, 230, 440, 200, 500, 170)],
        colours=[((66, 66, 18), 5), ((92, 82, 22), 4), ((134, 106, 26), 2.4), ((172, 130, 30), 1.2), ((120, 66, 22), 0.8)]),
}


def unit(v):
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-6)


def dome(xy, clumps):
    """Depth of the crown's surface: one dome over all clumps, lower parts nearer the viewer."""
    lo, hi = (clumps[:, :2] - clumps[:, 2:]).min(0), (clumps[:, :2] + clumps[:, 2:]).max(0)
    q = (xy - (lo + hi) / 2) / ((hi - lo) / 2)
    return 130 * np.sqrt(np.clip(1.15 - (q ** 2).sum(-1), 0.02, None)) + 60 * q[..., 1]


def bezier(p, n=34):
    t = np.linspace(0, 1, n)[:, None]
    a, b, c = np.array(p, float).reshape(3, 2)
    return (1 - t) ** 2 * a + 2 * t * (1 - t) * b + t * t * c


# Outline of one half of a blade: along the midrib, and out from it (a shallow-lobed oak leaf).
RIB = np.array([-0.5, -0.32, -0.18, -0.08, 0.06, 0.17, 0.3, 0.42, 0.52])
OUT = np.array([0.02, 0.17, 0.27, 0.21, 0.34, 0.25, 0.27, 0.13, 0.0])


def grow(name):
    t = TREES[name]
    rng = np.random.default_rng(t["seed"])
    (w, h), clumps = t["size"], np.array(t["clumps"], float) * [1, 1, 1.13]
    depth = dome(clumps[:, :2], clumps) + rng.uniform(-28, 28, len(clumps))
    base = np.array([c for c, _ in t["colours"]], float)
    weight = np.array([p for _, p in t["colours"]], float)

    pos, nrm, col, size = [], [], [], []
    for (cx, cy, r), z in zip(clumps, depth):
        n = int(t["density"] * 0.145 * r * r)
        d = unit(rng.normal(size=(n, 3)) + [0, -0.25, 0.45])
        # Shell, a little flattened, with wisps beyond it, so that clumps do not end in a circle.
        rad = r * rng.uniform(0.35, 1.0, (n, 1)) ** 0.6 * (1 + 0.28 * rng.normal(size=(n, 1)).clip(-1, 2.2))
        pos.append(np.array([cx, cy, z]) + d * rad * [1.08, 0.88, 0.8])
        nrm.append(unit(d + 0.55 * rng.normal(size=(n, 3)) + [-0.1, -0.35, 0.25]))
        # One clump turns before the next: its own mix of the palette.
        mix = weight * rng.gamma(2.2, 1 / 2.2, len(weight))
        k = rng.choice(len(base), n, p=mix / mix.sum())
        col.append(base[k] * rng.normal(1, 0.13, (n, 1)) * rng.normal(1, 0.05, (n, 3)))
        size.append(rng.uniform(*t["leaf"], n))
    pos, nrm, col, size = map(np.concatenate, (pos, nrm, col, size))
    keep = (pos[:, 0] > 7) & (pos[:, 0] < w - 8) & (pos[:, 1] > 8) & (pos[:, 1] < h + 12)
    if name != "Arbre05":
        keep &= pos[:, 1] < h - 8
    if "clear" in t:
        x, y, r = t["clear"]
        keep &= np.hypot(pos[:, 0] - x, pos[:, 1] - y) > r
    pos, nrm, col, size = pos[keep], nrm[keep], col[keep], size[keep]

    # Shade: how many leaves lie between this one and the light, near its ray.
    side = unit(np.cross(LIGHT, [0, 0, 1.0]))
    up = np.cross(side, LIGHT)
    plane, along = np.stack([pos @ side, pos @ up], -1), pos @ LIGHT
    near = cKDTree(plane).query_ball_point(plane, 13)
    blockers = np.array([np.clip((along[j] - along[i] - 4) / 25, 0, 1).sum() for i, j in enumerate(near)])
    sun = 0.13 + 0.87 * np.exp(-0.13 * blockers)
    # Under-sides of clumps and the inside of the crown see less sky.
    near = cKDTree(pos).query_ball_point(pos, 30)
    inside = np.array([max(0.0, float(((pos[j] - pos[i]) @ [0, -0.6, 0.8] > 5).mean())) for i, j in enumerate(near)])
    sky = 1 - 0.8 * inside

    # Blades
    droop = unit(rng.normal(size=pos.shape) * [1, 0.8, 0.8] + [0, 0.45, 0.1])
    axis = unit(droop - (droop * nrm).sum(-1, keepdims=True) * nrm)
    across = np.cross(nrm, axis)
    fold = rng.uniform(0.15, 0.5, len(pos))
    items = []
    for i in range(len(pos)):
        rib = pos[i] + size[i] * RIB[:, None] * axis[i] - (RIB[:, None] ** 2) * size[i] * 0.5 * nrm[i]
        for s in (-1, 1):
            half = rib + size[i] * OUT[:, None] * (s * across[i] + fold[i] * nrm[i])
            n = unit(nrm[i] - s * fold[i] * across[i])
            facing = n if n[2] >= 0 else -n
            lit = max(0.0, facing @ LIGHT)
            through = max(0.0, -(facing @ LIGHT))  # light seen through the blade: warmer
            glint = max(0.0, facing @ unit(LIGHT + [0, 0, 1.0])) ** 14
            c = col[i] * ((0.22 + 0.12 * n[1] * -1) * sky[i] + sun[i] * (1.55 * lit + 0.55 * through)) + 70 * glint * sun[i] * np.array([1, 0.95, 0.6])
            c += np.array([10, 7, 3]) * sky[i]
            poly = np.concatenate([rib, half[::-1]])[:, :2]
            items.append((pos[i, 2], poly, c))
        items.append((pos[i, 2] + 0.01, rib[:, :2], col[i] * (0.18 * sky[i] + 1.05 * sun[i]) + 8, max(1, round(0.55 * SS))))

    # Limbs: from the trunk into the crown, thinning, behind most leaves.
    def limb(path, r0, r1, z0, z1, shade):
        n = len(path)
        path = path + np.cumsum(rng.normal(0, 1.0, path.shape), 0) * np.linspace(0, 1, n)[:, None]
        for k in range(n - 1):
            f = k / (n - 1)
            r = (r0 + (r1 - r0) * f ** 0.7) * rng.uniform(0.86, 1.14)
            a, b = path[k], path[k + 1] + (path[k + 1] - path[k]) * 0.25
            nx = unit(np.array([-(b - a)[1], (b - a)[0]]))
            if nx @ [-0.6, -0.8] < 0:
                nx = -nx
            z = z0 + (z1 - z0) * f
            for lo, hi, v in ((-1, -0.5, 0.18), (-0.5, -0.1, 0.34), (-0.1, 0.25, 0.6), (0.25, 0.55, 0.85), (0.55, 0.8, 1.0), (0.8, 1, 0.6)):
                v *= shade * rng.uniform(0.55, 1.35)
                items.append((z + 0.001 * hi, np.array([a + nx * r * lo, b + nx * r * lo, b + nx * r * hi, a + nx * r * hi]), BARK * v))

    for k, p in enumerate(t["limbs"]):
        path = bezier(p)
        big = k < 4
        z1 = float(dome(path[-1], clumps)) - 45
        z0 = -40 if big else float(dome(path[0], clumps)) - 75
        limb(path, t["trunk"][2] * (0.5 if big else 0.32), 1.2, z0, z1, 0.62)
        for f in range(5, len(path), 3):  # twigs
            a = path[f]
            d = unit(rng.normal(size=2) + 0.9 * unit(path[f] - path[f - 1]) + [0, -0.3])
            ln = rng.uniform(22, 52)
            e = a + d * ln
            z = z0 + (z1 - z0) * f / len(path)
            limb(bezier((*a, *(a + d * ln * 0.5 + rng.normal(0, 5, 2)), *e), 8), 2.1, 0.7, z, z + 30, 0.7)

    # Paint far to near.
    W, H = w * SS, h * SS
    items.sort(key=lambda i: i[0])
    zs = np.array([i[0] for i in items])
    acc, cov = np.zeros((H, W, 3), "f4"), np.zeros((H, W), "f4")
    for part in np.array_split(np.arange(len(items)), SLICES):
        layer, mask = Image.new("RGB", (W, H)), Image.new("L", (W, H))
        dl, dm = ImageDraw.Draw(layer), ImageDraw.Draw(mask)
        for j in part:
            _, poly, c, *line = items[j]
            pts = [tuple(p) for p in (poly * SS)]
            c = tuple(int(v) for v in np.clip(c, 0, 255))
            if line:
                dl.line(pts, c, line[0])
            else:
                dl.polygon(pts, c)
                dm.polygon(pts, 255)
        m = np.asarray(mask, "f4") / 255
        cast = np.roll(gaussian_filter(m, 2.6 * SS), (int(3 * SS), int(2 * SS)), (0, 1))
        acc *= 1 - 0.36 * cast[..., None].clip(0, 1)
        m3 = m[..., None]
        acc = acc * (1 - m3) + np.asarray(layer, "f4") * m3
        cov = np.maximum(cov, m)
    del zs

    # Box down, keeping colour and cover apart so edges carry leaf colour, not black.
    box = lambda a: a.reshape(h, SS, w, SS, -1).mean((1, 3))
    alpha = box(cov[..., None])
    rgb = box(acc * cov[..., None]) / np.maximum(alpha, 1e-4)
    # Settle the overall light into the scene: one gain per channel, detail untouched.
    now = (rgb * alpha).sum((0, 1)) / alpha.sum()
    rgb = rgb * (np.array(t["mean"], float) / now)
    rgb = np.clip(rgb + rng.normal(0, 2.2, (h, w, 1)), 0, None)
    rgb = np.where(rgb > 200, 200 + (rgb - 200) * 0.4, rgb)
    # Spread colour into the clear pixels, for bilinear filtering.
    soft = gaussian_filter(rgb * alpha, (3, 3, 0)) / np.maximum(gaussian_filter(alpha, (3, 3, 0)), 1e-3)
    rgb = np.where(alpha > 0, rgb, soft)
    out = np.concatenate([rgb, alpha * 255], -1).round().clip(0, 255).astype("u1")
    return Image.fromarray(out, "RGBA"), len(pos)


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for name in sys.argv[2:] or TREES:
        im, n = grow(name)
        im.save(out / f"{name}.png")
        print(name, im.size, n, "leaves")
