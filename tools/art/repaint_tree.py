#!/usr/bin/env python3
"""Repaint a canopy leaf by leaf at twice its size, with the original as the model on the easel.

    repaint_tree.py ORIGINAL.png OUT.png [SEED]

The canvas starts as a dark, blurred underpainting. Pass by pass, from large leaves to small, new leaves go where
the canvas is furthest from the original's light and colour, each taking the colour of the spot it lands on, so
the crown keeps its limbs, gaps and clumps while every edge is drawn fresh. Grey-brown limbs get bark strokes
that follow them. Needs numpy, scipy and pillow.
"""
import sys

import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import binary_closing, binary_opening, gaussian_filter, sobel, zoom

SS = 6  # canvas pixels per original pixel; the result keeps two
# Leaf length in original pixels, passes at that size, how much of the error is worth a leaf.
PASSES = [(10, 2, 20), (8, 4, 16), (6.5, 6, 13), (5, 6, 13), (3.8, 5, 15)]

# Outline of one half of a leaf, (along the midrib, out from it): a slim blade and a small maple.
SHAPES = [np.array([(-0.5, 0.01), (-0.3, 0.1), (-0.08, 0.19), (0.12, 0.17), (0.32, 0.08), (0.56, 0)]),
          np.array([(-0.5, 0.01), (-0.28, 0.05), (-0.32, 0.26), (-0.14, 0.17), (0.02, 0.44), (0.12, 0.15), (0.3, 0.17), (0.58, 0)])]


def blur(a, s):
    return gaussian_filter(a, (s, s, 0) if a.ndim == 3 else s, mode="nearest")


def repaint(src, seed):
    rng = np.random.default_rng(seed)
    px = np.asarray(src.convert("RGBA"), "f4")
    rgb, cover = px[..., :3], (px[..., 3] > 127).astype("f4")
    h, w = cover.shape

    def fill(s):  # blurred colour that ignores the clear pixels
        return blur(rgb * cover[..., None], s) / np.maximum(blur(cover, s), 1e-3)[..., None]

    whole = np.where(cover[..., None] > 0, rgb, fill(3))
    soft = blur(whole, 1.6)
    # Limbs: greyer than any leaf, in long pieces.
    grey = (soft.max(-1) > 48) & ((soft.max(-1) - soft.min(-1)) / soft.max(-1).clip(1) < 0.5)
    limb = binary_opening(binary_closing(grey, iterations=2), iterations=2) & (cover > 0)
    # The way the picture runs at each spot.
    lum = blur(whole.mean(-1), 1.0)
    gx, gy = sobel(lum, 1), sobel(lum, 0)
    xx, yy, xy = blur(gx * gx, 2.5), blur(gy * gy, 2.5), blur(gx * gy, 2.5)
    run = 0.5 * np.arctan2(2 * xy, xx - yy) + np.pi / 2

    up = lambda a: zoom(a, (SS, SS) + (1,) * (a.ndim - 2), order=1, mode="nearest", grid_mode=True)
    canvas = Image.fromarray((up(fill(4)) * 0.35).clip(0, 255).astype("u1"))
    mask = Image.fromarray((up(blur(cover, 0.55)) > 0.55).astype("u1") * 255)
    dc, dm = ImageDraw.Draw(canvas), ImageDraw.Draw(mask)
    box = lambda im, n: np.asarray(im, "f4").reshape(h * SS // n, n, w * SS // n, n, -1).mean((1, 3))
    tint = lambda c: tuple(int(v) for v in np.clip(c, 0, 255))
    count = 0
    for length, rounds, worth in PASSES:
        want = blur(whole, length / 11)
        for _ in range(rounds):
            miss = want - box(canvas, SS)
            err = np.abs(miss).mean(-1) * cover
            err = blur(err, 0.7)
            # The worst spot of every cell of a shifted grid.
            cell = max(2, round(length * 0.5))
            oy, ox = rng.integers(0, cell, 2)
            spots = []
            for y in range(-oy, h, cell):
                for x in range(-ox, w, cell):
                    y0, x0 = max(y, 0), max(x, 0)
                    part = err[y0:y + cell, x0:x + cell]
                    if part.size == 0:
                        continue
                    j, i = np.unravel_index(part.argmax(), part.shape)
                    if part[j, i] > worth * (0.35 + want[y0 + j, x0 + i].mean() / 130):
                        spots.append((y0 + j, x0 + i))
            # Dark ones first, so that lit leaves lie on top.
            spots = [spots[k] for k in np.argsort([want[s].mean() + rng.normal(0, 14) for s in spots])]
            for y, x in spots:
                # Leaves are a touch stronger than their spot, since they never fill it.
                c = want[y, x] + 0.35 * miss[y, x]
                p = (np.array([x, y]) + 0.5 + rng.normal(0, 0.3, 2)) * SS
                if limb[y, x]:
                    a = run[y, x] + rng.normal(0, 0.12)
                    d = np.array([np.cos(a), np.sin(a)]) * length * SS * rng.uniform(0.5, 0.9)
                    n = np.array([-d[1], d[0]]) / np.hypot(*d) * SS * length * rng.uniform(0.05, 0.1)
                    bend = n * rng.normal(0, 1.2)
                    pts = [p - d, p + n + bend, p + d, p - n + bend]
                    dc.polygon([tuple(q) for q in pts], tint(c))
                    continue
                a = run[y, x] + rng.normal(0, 0.6) + (np.pi if rng.random() < 0.5 else 0)
                axis, size = np.array([np.cos(a), np.sin(a)]), length * SS * rng.uniform(0.8, 1.2)
                side = np.array([-axis[1], axis[0]])
                RIB, OUT = SHAPES[int(rng.random() < 0.45)].T
                rib = p + size * RIB[:, None] * axis + (RIB[:, None] ** 2) * size * rng.normal(0, 0.35) * side
                fold = rng.uniform(0.07, 0.2) * (1 if side @ [-0.5, -0.8] > 0 else -1)
                for s in (-1, 1):  # the half turned to the light, the half turned away
                    half = rib + size * OUT[:, None] * rng.uniform(0.6, 1.1) * s * side
                    poly = [tuple(q) for q in np.concatenate([rib, half[::-1]])]
                    dc.polygon(poly, tint(c * (1 + s * fold)))
                    if length < 7:  # only small leaves break the outline, or gaps would close
                        dm.polygon(poly, 255)
                if length > 6:
                    dc.line([tuple(q) for q in rib], tint(c * 1.22 + 5), max(1, SS // 6))
                count += 1

    n = SS // 2
    m = np.asarray(mask, "f4")[..., None] / 255
    alpha = m.reshape(h * 2, n, w * 2, n, 1).mean((1, 3))
    out = (np.asarray(canvas, "f4") * m).reshape(h * 2, n, w * 2, n, 3).mean((1, 3)) / np.maximum(alpha, 1e-4)
    # Same overall light as the original; colour spread into the clear pixels for bilinear filtering.
    out *= (whole * cover[..., None]).sum((0, 1)) / cover.sum() / ((out * alpha).sum((0, 1)) / alpha.sum())
    spread = blur(out * alpha, 3) / np.maximum(blur(alpha, 3), 1e-3)
    out = np.where(alpha > 0, out, spread)
    return Image.fromarray(np.concatenate([out, alpha * 255], -1).round().clip(0, 255).astype("u1"), "RGBA"), count


if __name__ == "__main__":
    picture, leaves = repaint(Image.open(sys.argv[1]), int(sys.argv[3]) if len(sys.argv) > 3 else 1)
    picture.save(sys.argv[2])
    print(sys.argv[2], picture.size, leaves, "leaves")
