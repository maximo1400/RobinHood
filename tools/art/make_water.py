#!/usr/bin/env python3
"""Make the moving water of the remade ground pictures (engine/art/remade/water/).

The water itself is painted in engine/art/remade/ground/NAME.jpg, still. The engine (render/remade/water.rs) lets that
painting drift along the stream and lays everything that stands in the water back over it. For each map with a river:

    NAME.jpg       the painted water alone, twice the original's size: banks, stones and leaves are filled in with
                   water, so that none is dragged along, and fine detail is a little stronger, since the engine
                   mixes three drifting copies, which softens it
    NAME.png       grey, the same size: where that water shows (white); elsewhere the still ground
    NAME-flow.png  one pixel per corner of a 16-pixel grid over the whole map: how fast the water goes to the right
                   and down (128 = still, 2 steps = 1 original pixel per second), and its phase, so that not all of it
                   renews itself at once

The water is where the original's river sprites are [data]. The stream's direction is that of an ideal liquid between
those banks and stones, from the inlets to the outlet; its speed comes from how much the original's frames change.

    tools/art/make_water.py [--game game/DATA] [--debug DIR]        (numpy, scipy, pillow)
"""
import argparse
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage as nd
from scipy.sparse import coo_matrix
from scipy.sparse.linalg import spsolve

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import rhlevel  # noqa: E402
import rhsprites  # noqa: E402

ART = ROOT / "engine/art/remade"
CELL = 16
STEP = 2  # of the grid the stream is solved on, in original pixels

# In original pixels. `joins`: where the stream goes on under a bridge or a log. `inlets`, `outlet`: boxes, and how
# much comes in. `still`: what stands there in the new picture, beyond the old sprites' outlines
# or under a film of water, and how much of it holds: outlines, or round (x, y, radius).
MAPS = {
    "Croisement03": dict(
        level="Croisement03.rhp",
        joins=[[(850, 640), (1000, 560), (1080, 640), (1000, 700), (930, 750)],
               [(610, 900), (640, 840), (770, 820), (800, 870), (780, 900), (690, 920)]],
        inlets=[((1396, 500, 1408, 600), 1.0)],
        outlet=(600, 948, 830, 960),
        still=[(1.0, [(1351, 536), (1384, 517), (1407, 507), (1407, 519), (1389, 524), (1367, 537)]),
               (1.0, [(1158, 553), (1176, 553), (1176, 578), (1160, 574)]),
               (1.0, [(721, 891), (761, 891), (761, 898), (721, 900)]),
               (0.8, (1351, 514, 11)), (1.0, (1196, 519, 6)), (1.0, (1184, 525, 6)), (1.0, (1176, 534, 5)),
               (1.0, (753, 776, 5)), (1.0, (614, 951, 8))],
    ),
    "Sherwood": dict(
        level="sherwood.rhp",
        joins=[[(1430, 420), (1570, 380), (1640, 400), (1640, 440), (1490, 490), (1470, 470)]],
        inlets=[((1158, 80, 1176, 150), 1.0), ((1908, 800, 1920, 940), 0.35)],
        outlet=(1264, 1076, 1420, 1088),
        still=[(0.6, [(1438, 252), (1462, 242), (1512, 244), (1520, 262), (1496, 278), (1444, 274)]),
               (0.6, [(1492, 316), (1528, 308), (1546, 326), (1536, 346), (1496, 348)]),
               (0.6, [(1556, 446), (1584, 440), (1626, 444), (1622, 458), (1580, 458)]),
               (0.6, [(1540, 512), (1572, 500), (1620, 506), (1632, 524), (1610, 540), (1556, 540)]),
               (0.6, [(1540, 896), (1562, 866), (1600, 858), (1624, 872), (1600, 888)]),
               (1.0, [(1500, 916), (1530, 902), (1580, 900), (1630, 888), (1640, 892), (1616, 914), (1560, 926), (1520, 926)]),
               (0.6, [(1353, 1054), (1400, 1037), (1460, 1037), (1473, 1054), (1427, 1077), (1387, 1077)]),
               (1.0, [(1512, 1021), (1550, 1015), (1570, 1027), (1553, 1044), (1523, 1051), (1507, 1041)]),
               (1.0, [(1490, 1037), (1513, 1054), (1483, 1064), (1480, 1088), (1363, 1088), (1367, 1077), (1447, 1051)]),
               (1.0, [(1260, 1041), (1280, 1054), (1292, 1071), (1292, 1088), (1260, 1088)]),
               (1.0, (1460, 361, 8)), (1.0, (1447, 997, 7)), (1.0, (1521, 998, 7)), (1.0, (1530, 985, 9)),
               (1.0, (1328, 996, 6)), (1.0, (1723, 850, 9)), (1.0, (1909, 791, 10))],
    ),
}


def load_river(game, name, level):
    """The river sprites in place: outline, how much each pixel changes, mean colour."""
    data = rhlevel.parse_file(game / "Levels" / level)[0]["chunks"]["FLIM"]["data"]
    ground = Image.open(ART / "ground" / f"{name}.jpg").convert("RGB")
    w, h = ground.width // 2, ground.height // 2
    bank = rhsprites.SpriteBank(game)
    water = np.zeros((h, w), bool)
    change, mean, leaves = np.zeros((h, w)), np.zeros((h, w, 3)), np.zeros((h, w), bool)
    box = [w, h, 0, 0]
    files = {p.stem.lower(): p for p in (game / "Animations/Day").iterdir() if p.suffix.lower() == ".rhs"}
    for e in data:
        river = "Riviere" in e["object"]
        if not river and "Arbre" not in e["object"]:
            continue
        obj = next(o for o in rhsprites.read_rhs(files[e["rhs"].lower()]) if o["name"] == e["object"])
        frames = obj["groups"][0]["frames"]
        x, y = e["x"] + frames[0][2], e["y"] + frames[0][3]
        shots = []
        for f in frames if river else frames[:1]:
            fw, fh, px = bank.decode(f[0])
            shots.append(np.frombuffer(px, np.uint8).reshape(fh, fw, 4)[max(-y, 0): h - y, max(-x, 0): w - x])
        x, y = max(x, 0), max(y, 0)
        solid = shots[0][..., 3] == 255
        at = np.s_[y: y + solid.shape[0], x: x + solid.shape[1]]
        if river:
            rgb = np.stack([s[..., :3] for s in shots]).astype(float)
            water[at] |= solid
            change[at][solid] = np.ptp(rgb, 0).mean(2)[solid]
            mean[at][solid] = rgb.mean(0)[solid]
            box = [min(box[0], x), min(box[1], y), max(box[2], x + solid.shape[1]), max(box[3], y + solid.shape[0])]
        elif name != "Sherwood":
            leaves[at] |= solid  # see-through leaves, drawn over the water again by the engine
    return np.asarray(ground).astype(float), water, change, mean, leaves, box


def polygons(size, shapes):
    im = Image.new("L", size)
    for s in shapes:
        ImageDraw.Draw(im).polygon(s, fill=255)
    return np.asarray(im) > 0


def spread(values, weight, sigma):
    """Blur that only takes from where `weight` is, wider where there is nothing near."""
    out, have = np.zeros_like(values), np.zeros(weight.shape)
    for k in (1, 2, 4, 8, 16):
        n = nd.gaussian_filter(weight, sigma * k)
        v = np.stack([nd.gaussian_filter(values[..., c] * weight, sigma * k) for c in range(values.shape[2])], 2)
        new = np.clip(n * 4 if k < 16 else 1.0, 0, 1) * (1 - have)
        out += new[..., None] * v / np.maximum(n, 1e-9)[..., None]
        have += new
    return out


def stream(domain, inlets, outlet):
    """Speed (x, y) of an ideal liquid on a grid; `domain`: where it can go."""
    h, w = domain.shape
    label, n = nd.label(domain)
    keep = label == 1 + np.argmax(nd.sum(domain, label, range(1, n + 1)))
    index = np.full((h, w), -1)
    index[keep] = np.arange(keep.sum())
    rows, cols, vals = [], [], []
    for a, b in [(np.s_[:, :-1], np.s_[:, 1:]), (np.s_[:-1], np.s_[1:])]:
        ia, ib = index[a], index[b]
        ok = (ia >= 0) & (ib >= 0)
        ia, ib = ia[ok], ib[ok]
        one = np.ones(len(ia))
        rows += [ia, ib, ia, ib]
        cols += [ia, ib, ib, ia]
        vals += [one, one, -one, -one]
    source = np.zeros((h, w))
    for box, amount in [*inlets, (outlet, -sum(a for _, a in inlets))]:
        x0, y0, x1, y1 = [v // STEP for v in box]
        cell = np.zeros((h, w), bool)
        cell[y0:y1, x0:x1] = keep[y0:y1, x0:x1]
        assert cell.any(), f"no water at {box}"
        source[cell] += amount / cell.sum()
    m = index.max() + 1
    rows, cols, vals = map(np.concatenate, (rows, cols, vals))
    # One corner is held, or the pressure would be known but for a constant.
    a = coo_matrix((np.append(vals, 1.0), (np.append(rows, 0), np.append(cols, 0))), (m, m)).tocsc()
    p = np.zeros((h, w))
    p[keep] = spsolve(a, source[keep])
    vx, vy = np.zeros((h, w)), np.zeros((h, w))
    d = np.where(keep[:, :-1] & keep[:, 1:], p[:, :-1] - p[:, 1:], 0)
    vx[:, :-1] += d / 2
    vx[:, 1:] += d / 2
    d = np.where(keep[:-1] & keep[1:], p[:-1] - p[1:], 0)
    vy[:-1] += d / 2
    vy[1:] += d / 2
    return vx, vy, keep


def noise(shape, sigma, seed):
    n = nd.gaussian_filter(np.random.default_rng(seed).standard_normal(shape), sigma)
    return n / n.std()


def make(name, game, debug):
    m = MAPS[name]
    ground, water, change, mean, leaves, box = load_river(game, name, m["level"])
    h, w = water.shape
    twice = lambda a: np.kron(a, np.ones((2, 2))) if a.ndim == 2 else np.stack([twice(a[..., c]) for c in range(3)], 2)

    # What is not water in the new picture though the sprites reach there: leaves and stones a pixel or two beyond their
    # old outline. Their colour is another one than the old water's there; foam only is whiter.
    tone = twice(spread(mean, water * 1.0, 3))
    # The cracks between two sprites.
    water = nd.binary_closing(np.pad(water, 4, mode="edge"), iterations=2)[4:-4, 4:-4]
    fine = np.stack([nd.gaussian_filter(ground[..., c], 0.7) for c in range(3)], 2)
    off = fine - tone
    off -= off.mean(2, keepdims=True)
    foreign = np.sqrt((off**2).sum(2))
    foreign = nd.binary_opening(foreign > 24, iterations=1)
    foreign = nd.binary_dilation(foreign, iterations=2)
    cover = nd.gaussian_filter(twice(leaves * 1.0), 3) > 0.12
    outline = nd.gaussian_filter(nd.zoom(water * 1.0, 2, order=1, grid_mode=True, mode="nearest"), 1.2) > 0.5
    # In the middle of the stream it is only foam in a warm light.
    label, _ = nd.label(foreign)
    foreign = np.isin(label, np.setdiff1d(label[~outline | cover], [0]))
    clean = outline & ~foreign & ~cover
    clean = nd.binary_erosion(clean, iterations=2)
    label, n = nd.label(clean)
    size = nd.sum(clean, label, range(1, n + 1))
    clean = np.isin(label, 1 + np.flatnonzero(size > 150))
    held = np.zeros(clean.shape)
    for hold, slab in m["still"]:
        if isinstance(slab, tuple):
            x, y, r = slab
            slab = [(x + r * np.cos(a), y + r * np.sin(a)) for a in np.linspace(0, 2 * np.pi, 24)]
        rock = polygons((2 * w, 2 * h), [[(2 * x, 2 * y) for x, y in slab]])
        if hold == 1:
            clean &= ~rock  # nor may it leak into the moving water
        else:
            held = np.maximum(held, hold * nd.gaussian_filter(rock * 1.0, 5))
    show = np.clip(nd.gaussian_filter(clean * 1.0, 1.5) * 2 - 0.75, 0, 1) * (1 - held)

    # The water alone: the painting mirrored at its rim, on the light that is near.
    pure = nd.binary_erosion(clean, iterations=3)
    low = spread(ground, pure * 1.0, 5)
    detail = ground - low
    _, (iy, ix) = nd.distance_transform_edt(~pure, return_indices=True)
    yy, xx = np.indices(pure.shape)
    my, mx = np.clip(2 * iy - yy, 0, 2 * h - 1), np.clip(2 * ix - xx, 0, 2 * w - 1)
    good = pure[my, mx]
    # Evenly from one place to the next, or it falls apart into specks.
    my = yy + nd.gaussian_filter(np.where(good, my, iy) - yy, 4.0, output=float) * ~pure
    mx = xx + nd.gaussian_filter(np.where(good, mx, ix) - xx, 4.0, output=float) * ~pure
    alone = low + np.stack([nd.map_coordinates(detail[..., c] * pure, [my, mx], order=1, mode="nearest") for c in range(3)], 2)
    soft = np.stack([nd.gaussian_filter(alone[..., c], 4) for c in range(3)], 2)
    alone = np.clip(soft + (alone - soft) * 1.5, 0, 255)

    # The stream.
    joined = nd.binary_closing(np.pad(water, 8), iterations=4)[8:-8, 8:-8] | polygons((w, h), m["joins"])
    vx, vy, inside = stream(joined[::STEP, ::STEP], m["inlets"], m["outlet"])
    pace = np.hypot(vx, vy)
    # Neighbours pull each other along, and a corner of the mesh may lie on the bank.
    v = spread(np.stack([vx, vy], 2) / np.maximum(pace, 1e-12)[..., None] ** 0.5, inside * 1.0, 3)
    way = v / np.maximum(np.hypot(v[..., 0], v[..., 1]), 1e-9)[..., None]
    pace = np.sqrt(spread(pace[..., None], inside * 1.0, 6)[..., 0])
    pace /= np.median(pace[inside])
    wild = spread(change[..., None], water * 1.0, 4)[::STEP, ::STEP, 0]
    foam = np.clip((wild - 11) / 22, 0, 1)
    speed = np.clip(9 * pace, 4, 16) * (1 - foam) + (26 + 26 * foam) * foam
    v = way * speed[..., None]
    v = np.stack([nd.gaussian_filter(v[..., c], 1.5) for c in range(2)], 2)

    grid = np.zeros((h // CELL + 1, w // CELL + 1, 3))
    ys = np.minimum(np.arange(grid.shape[0]) * CELL // STEP, v.shape[0] - 1)
    xs = np.minimum(np.arange(grid.shape[1]) * CELL // STEP, v.shape[1] - 1)
    grid[..., :2] = 128 + 2 * v[np.ix_(ys, xs)]
    # Slowly from place to place: the mesh is torn where a copy starts anew between two corners.
    grid[..., 2] = 128 + 45 * noise(grid.shape[:2], 5, 7)
    out = ART / "water"
    x0, y0, x1, y1 = [2 * v for v in box]
    # A flat colour far from any water costs nothing in the file.
    far = nd.distance_transform_edt(~clean) > 48
    alone[far] = ground[clean].mean(0)
    cut = np.s_[y0:y1, x0:x1]
    Image.fromarray(alone[cut].round().astype(np.uint8)).save(out / f"{name}.jpg", quality=90, subsampling=0)
    Image.fromarray((show[cut] * 255).round().astype(np.uint8)).save(out / f"{name}.png", optimize=True)
    Image.fromarray(np.clip(grid.round(), 0, 255).astype(np.uint8)).save(out / f"{name}-flow.png", optimize=True)
    print(f"{name}: river at {tuple(box)}, {show.mean() * w * h:.0f} px of water, speed {np.percentile(speed[inside], [5, 50, 95, 100]).round(1)}")
    if debug:
        debug.mkdir(parents=True, exist_ok=True)
        im = Image.fromarray((ground * (0.35 + 0.65 * show[..., None])).astype(np.uint8))
        d = ImageDraw.Draw(im)
        for y in range(4, h // STEP, 8):
            for x in range(4, w // STEP, 8):
                if inside[y, x]:
                    a, b = v[y, x]
                    p = (x * STEP * 2, y * STEP * 2)
                    d.line([p, (p[0] + a, p[1] + b)], fill=(255, 60, 60) if foam[y, x] > 0.3 else (90, 255, 255), width=2)
                    d.ellipse([p[0] - 2, p[1] - 2, p[0] + 2, p[1] + 2], fill=(255, 255, 0))
        im.crop((x0, y0, x1, y1)).save(debug / f"{name}-flow.png")


def calm(name, game):
    """Tone down the white rims round the stones, in the ground picture itself. To be done once after it is painted."""
    ground, water, _, _, _, _ = load_river(game, name, MAPS[name]["level"])
    water = np.kron(water, np.ones((2, 2))) > 0
    pure = nd.binary_erosion(water, iterations=6)
    tone = spread(ground, pure * 1.0, 8)
    light, usual = ground.mean(2), tone.mean(2)
    keep = np.clip(nd.distance_transform_edt(water) / 60, 0.25, 0.6)  # of the white, less near the stones
    over = np.maximum(light - usual - 5, 0) * (1 - keep)
    part = np.clip(nd.gaussian_filter(water * 1.0, 1.0) * 2 - 0.6, 0, 1)
    k = np.clip(over / np.maximum(light - usual, 1), 0, 1) * part
    out = ground + (tone - ground) * k[..., None]
    Image.fromarray(out.clip(0, 255).round().astype(np.uint8)).save(ART / "ground" / f"{name}.jpg", quality=90, subsampling=0, restart_marker_rows=32)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--game", type=Path, default=ROOT / "game/DATA")
    ap.add_argument("--debug", type=Path, help="also write the stream drawn over the ground there")
    ap.add_argument("--calm", metavar="NAME", help="first take most of the foam round the stones out of this ground picture")
    a = ap.parse_args()
    if a.calm:
        calm(a.calm, a.game)
    for name in MAPS:
        make(name, a.game, a.debug)


if __name__ == "__main__":
    main()
