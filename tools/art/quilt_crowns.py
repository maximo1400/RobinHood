"""Foliage for tree crowns, quilted from leaves already painted for the crossroads (engine/art/remade/ground).

quilt_crowns.py OUTDIR CROWN.png...     (run from the project's root; needs numpy, pillow, scipy)

CROWN is an original sprite's first frame (tools/rhsprites.py png FRAME); OUTDIR gets it at twice the size, RGBA. Every
small square of a crown gets the painted square whose light, colour and clumps are most like it, joined along the quietest seam; then the
original's large-scale light is laid over it.
"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter as g, uniform_filter
from scipy.spatial import cKDTree
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from rhsprites import SpriteBank

# The see-through trees of the three maps: bank frame, place.
TREES = {
    'Croisement01': [(8817, 786, 0), (8809, 0, 0), (8793, 360, 0), (8801, 649, 43), (8857, 0, 574), (8841, 1181, 672)],
    'Croisement02': [(8914, 768, 0), (8906, 140, 0), (8898, 1491, 319), (8890, 775, 394), (8882, 0, 490), (8874, 633, 704), (8866, 1072, 783)],
    'Croisement03': [(9034, 674, 0), (9042, 335, 0), (9050, 0, 0), (9010, 1007, 0), (9026, 228, 178), (9002, 668, 245), (9018, 244, 517), (8994, 1092, 522)],
}
SIZE, LAP, GRID = 56, 20, 7   # square, overlap, cells a square is compared by
STEP = SIZE - LAP


def blur(a, s):
    return g(a, (s, s, 0))


def cells(low, ys, xs):
    """What squares at ys, xs look like from afar."""
    c = SIZE // GRID
    at = (np.arange(GRID) * c + c // 2)
    return np.stack([low[ys + dy, xs + dx] for dy in at for dx in at], 1).reshape(len(ys), -1)


def donors(bank):
    for name, trees in TREES.items():
        im = np.asarray(Image.open(f'engine/art/remade/ground/{name}.jpg').convert('RGB'), np.float32)
        cover = np.zeros(im.shape[:2], np.float32)
        for frame, x, y in trees:
            w, h = bank.frames[frame][:2]
            d = bank.decode(frame)
            d = d if isinstance(d, (bytes, bytearray)) else d[-1]
            a = (np.asarray(Image.frombytes('RGBA', (w, h), bytes(d)))[..., 3] > 0).astype(np.float32)
            a = (uniform_filter(a, 5) > .3).repeat(2, 0).repeat(2, 1)
            part = cover[2 * y:2 * (y + h), 2 * x:2 * (x + w)]
            part[:] = np.maximum(part, a[:part.shape[0], :part.shape[1]])
        yield im, cover


def cut(old, new):
    """Where along an overlap (columns) to go from old to new: a mask, 1 = new."""
    cost = ((old - new) ** 2).sum(2)
    for y in range(1, len(cost)):
        p = np.pad(cost[y - 1], 1, constant_values=1e12)
        cost[y] += np.minimum(np.minimum(p[:-2], p[1:-1]), p[2:])
    seam, j = np.zeros(len(cost), int), int(cost[-1].argmin())
    for y in range(len(cost) - 1, -1, -1):
        seam[y] = j
        if y:
            lo = max(j - 1, 0)
            j = lo + int(cost[y - 1][lo:j + 2].argmin())
    return (np.arange(cost.shape[1]) >= seam[:, None]).astype(np.float32)


def painted_leaves():
    """The painted squares: their pictures, places, and what finds the ones most like some cells."""
    rng = np.random.default_rng(7)
    pictures, feats, where = [], [], []
    for n, (im, cover) in enumerate(donors(SpriteBank())):
        full = uniform_filter(cover, SIZE)
        c = SIZE // 2
        ys, xs = np.mgrid[0:im.shape[0] - SIZE:6, 0:im.shape[1] - SIZE:6].reshape(2, -1)
        ok = full[ys + c, xs + c] > .97
        ys, xs = ys[ok], xs[ok]
        pictures.append(im)
        feats.append(cells(blur(im, 4), ys, xs))
        where.append(np.stack([np.full(len(ys), n), ys, xs], 1))
    feats, where = np.concatenate(feats), np.concatenate(where)
    mean = feats.mean(0)
    axes = np.linalg.svd((feats - mean)[rng.choice(len(feats), 6000)], full_matrices=False)[2][:20].T
    tree = cKDTree((feats - mean) @ axes)
    print(len(feats), 'painted squares', flush=True)
    return lambda low: tree.query((low - mean) @ axes, 24), pictures, where


def enlarge(im):
    """An RGBA sprite at twice the size: its colours, and how much of each pixel it covers."""
    cover = im[..., 3:] / 255
    # Premultiplied, so that enlarging mixes no colour from outside into the edges.
    flat = np.dstack([im[..., :3] * cover, cover])
    size = (im.shape[1] * 2, im.shape[0] * 2)
    flat = np.stack([np.asarray(Image.fromarray(flat[..., c]).resize(size, Image.BICUBIC)) for c in range(4)], 2)
    mask = np.clip(flat[..., 3], 0, 1)
    return np.clip(flat[..., :3] / np.maximum(mask, .05)[..., None], 0, 255), mask


def main():
    leaves = painted_leaves()
    for path in sys.argv[2:]:
        scene, mask = enlarge(np.asarray(Image.open(path).convert('RGBA'), np.float32))
        rgb = quilt(scene, mask, *leaves)
        out = np.dstack([rgb, mask * 255])
        Image.fromarray(np.clip(out + .5, 0, 255).astype('uint8')).save(Path(sys.argv[1]) / Path(path).name)
        print(path, flush=True)


def quilt(scene, mask, query, pictures, where):
    pad = SIZE
    H, W = mask.shape
    want = np.pad(scene, ((pad, pad), (pad, pad), (0, 0)), 'edge')
    # Outside the crowns their own mean colour, so that edges look for leaves and not for ground.
    m = np.pad(mask, pad, 'edge')[..., None]
    low = blur(want * m, 4) / np.maximum(blur(m, 4), .02)
    far = blur(want * m, 30) / np.maximum(blur(m, 30), .001)
    t = np.clip(blur(m, 4) * 3, 0, 1)
    low = low * t + far * (1 - t)
    out = np.zeros_like(want)
    done = np.zeros(m.shape[:2], bool)
    used = {}
    for y in range(pad - LAP, pad + H, STEP):
        xs = np.arange(pad - LAP, pad + W, STEP)
        xs = xs[[m[y:y + SIZE, x:x + SIZE].max() > .05 and x + SIZE <= W + 2 * pad and y + SIZE <= H + 2 * pad for x in xs]]
        if not len(xs):
            continue
        near = query(cells(low, np.full(len(xs), y), xs))
        for x, dist, ids in zip(xs, *near):
            here, filled = out[y:y + SIZE, x:x + SIZE], done[y:y + SIZE, x:x + SIZE]
            best = None
            for d, i in zip(dist, ids):
                n, sy, sx = where[i]
                p = pictures[n][sy:sy + SIZE, sx:sx + SIZE]
                p = p + (low[y:y + SIZE, x:x + SIZE].mean((0, 1)) - p.mean((0, 1))) * .8
                seam = ((p - here)[filled] ** 2).mean() ** .5 if filled.any() else 0
                again = sum(1 for (a, b, c2, yy, xx) in used.get((n, sy // 40, sx // 40), ()) if abs(yy - y) + abs(xx - x) < 500)
                score = d / GRID + .35 * seam + 14 * again
                if best is None or score < best[0]:
                    best = (score, p, (n, sy, sx))
            _, p, (n, sy, sx) = best
            for dy in (-1, 0, 1):
                for dx in (-1, 0, 1):
                    used.setdefault((n, sy // 40 + dy, sx // 40 + dx), []).append((n, sy, sx, y, x))
            take = np.ones((SIZE, SIZE), np.float32)
            if filled[:, :LAP].all():
                take[:, :LAP] *= cut(here[:, :LAP], p[:, :LAP])
            if filled[:LAP].all():
                take[:LAP] *= cut(here[:LAP].swapaxes(0, 1), p[:LAP].swapaxes(0, 1)).T
            take = np.where(filled, g(take, .7), 1)[..., None]
            out[y:y + SIZE, x:x + SIZE] = here * (1 - take) + p * take
            filled[:] = True
    diff = (low - blur(out, 4))
    out = out + .55 * blur(diff, 5) + .35 * blur(diff, 14)
    return out[pad:-pad, pad:-pad]


if __name__ == '__main__':
    main()
