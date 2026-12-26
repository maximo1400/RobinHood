"""Sherwood camp: its last bare patches, and its night (the epilogue) in the light of the original's own night picture.

camp.py patches     once, after the ground is painted: leaf litter where the painting stayed smooth and shows between the crowns
camp.py night       ground/Sherwood-night.jpg and water/Sherwood-night.jpg, from the day's pictures and crowns

(run from the project's root; needs numpy, pillow, scipy; the game in ./game)

The original has the crowns and the water painted into its night, but draws the day's bright sprites over them, having no
others. The new night has the new crowns painted in as well: the engine cuts them out again to stand before the people.
"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image
from scipy.ndimage import binary_dilation, binary_opening, gaussian_filter as g, maximum_filter, uniform_filter
sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]
from repaint_ground import light
from rhimg import read_images, rgb565_to_rgb888
from rhsprites import SpriteBank

ART = Path('engine/art/remade')
# Bank frame and place of the crowns, in the order they are drawn.
CROWNS = {'Arbre02': (5563, 0, 0), 'Arbre06': (5599, 1172, 140), 'Arbre01': (5554, 638, 0), 'Arbre03': (5572, 1458, 0),
          'Arbre04': (5581, 627, 686), 'Arbre05': (5590, 267, 857)}
# Painted litter without roots or stones: its marks are laid over the smooth places. In pixels of the new picture.
LITTER = (1500, 1110, 1720, 1240)
# Round the litter once filled in by the wasps' nest tree a smooth rim was left: here, less smooth places count too.
RIM = (2200, 390, 2660, 690)
# Of the original's night alone: the music with its loudspeakers. Middle and radii, in original pixels.
GUESTS = [(653, 508, 26, 34), (238, 632, 52, 40)]
WATER = (1160, 84)


def backdrop(time, name='sherwood'):
    path = next(p for p in Path('game/DATA/Levels', time).iterdir() if p.name.lower() == f'{name}.map')
    w, h, _, raw = next(iter(read_images(path.read_bytes())))
    return np.frombuffer(bytes(rgb565_to_rgb888(raw, w, h)), np.uint8).reshape(h, w, 3).astype(np.float32)


def painted(path):
    return np.asarray(Image.open(ART / path), np.float32)


def save(a, path, quality=92):
    Image.fromarray(np.clip(a + .5, 0, 255).astype('uint8')).save(ART / path, quality=quality, subsampling=0, restart_marker_rows=32)


def over(ground, picture, x, y):
    part = ground[y:y + picture.shape[0], x:x + picture.shape[1]]
    p = picture[:part.shape[0], :part.shape[1]]
    a = p[..., 3:] / 255
    part[:] = part * (1 - a) + p[..., :3] * a


def enlarged(a):
    return np.asarray(Image.fromarray(np.clip(a, 0, 255).astype('uint8')).resize((2 * a.shape[1], 2 * a.shape[0]), Image.LANCZOS), np.float32)


def strewn(ground, size, cell=44):
    """The marks of the litter over a whole picture: round pieces from anywhere in it, so that nothing repeats in rows."""
    x0, y0, x1, y1 = LITTER
    piece = ground[y0:y1, x0:x1]
    piece = piece / np.maximum(np.stack([g(piece[..., c], 14) for c in range(3)], 2), 1)
    rng = np.random.default_rng(3)
    r = cell * 3 // 4
    y, x = np.mgrid[-r:r, -r:r] + .5
    # One piece hides another but for a narrow rim, or the leaves would blur.
    soft = np.clip((r - np.hypot(x, y)) / 6, 0, 1)[..., None]
    out = np.ones((size[0] + 4 * r, size[1] + 4 * r, 3), np.float32)
    spots = [(j, i) for j in range(r, size[0] + 3 * r, cell) for i in range(r, size[1] + 3 * r, cell)]
    for n in rng.permutation(len(spots)):
        j, i = (v + rng.integers(-8, 9) for v in spots[n])
        v, u = rng.integers(0, y1 - y0 - 2 * r + 1), rng.integers(0, x1 - x0 - 2 * r + 1)
        p = piece[v:v + 2 * r, u:u + 2 * r]
        p = p[:, ::-1] if rng.random() < .5 else p
        part = out[j - r:j + r, i - r:i + r]
        part[:] = part * (1 - soft[:part.shape[0], :part.shape[1]]) + (p * soft)[:part.shape[0], :part.shape[1]]
    return out[2 * r:2 * r + size[0], 2 * r:2 * r + size[1]]


def patches():
    ground = painted('ground/Sherwood.jpg')
    H, W = ground.shape[:2]
    crowns = np.zeros((H, W, 3), np.float32)
    for name, (_, x, y) in CROWNS.items():
        p = painted(f'quilted/{name}.png').copy()
        p[..., :3] = 255
        over(crowns, p, 2 * x, 2 * y)
    leaves = crowns[..., 0] / 255
    # Smooth for its light, beside a crown, and not hidden by it.
    l = ground.mean(2).astype(float)
    mean = uniform_filter(l, 21)
    rough = lambda n: np.sqrt(np.maximum(uniform_filter((l - g(l, 5)) ** 2, n), 0))
    near = uniform_filter((leaves > .6) * 1., 161) > .1
    bare = binary_opening((rough(15) < .8 + .055 * mean) & (mean < 60) & near, iterations=5)
    x0, y0, x1, y1 = RIM
    rim = np.zeros((H, W), bool)
    rim[y0:y1, x0:x1] = True
    rim &= binary_opening((rough(7) < 1 + .13 * g(l, 4)) & (g(l, 4) < 62), iterations=3)
    bare = binary_dilation(bare | rim, iterations=5) & (rough(5) < 2 + .2 * mean)
    k = np.clip(g(bare * 1., 3) * 1.6 - .2, 0, 1)[..., None]
    marks = strewn(ground, (H, W))
    base = np.maximum(np.stack([g(ground[..., c], 6) for c in range(3)], 2), (15, 11, 5))
    save(ground * (1 - k) + base * marks * k, 'ground/Sherwood.jpg', 91)
    print(f'{(k > .5).mean() * 100:.2f} % of the ground filled')


def night():
    bank = SpriteBank()
    day, dark, new = backdrop('Day'), backdrop('Night'), painted('ground/Sherwood.jpg').copy()
    river = painted('water/Sherwood.jpg')
    # The day as it is seen, with its crowns: that is what the night was painted from.
    for name, (frame, x, y) in CROWNS.items():
        w, h, px = bank.decode(frame)
        over(day, np.frombuffer(px, np.uint8).reshape(h, w, 4).astype(np.float32), x, y)
        over(new, painted(f'quilted/{name}.png'), 2 * x, 2 * y)
    before, after = enlarged(day), enlarged(dark)
    # No spot of a leaf brighter than anything the original has near it.
    out = np.minimum(light(before, after, new), maximum_filter(after, (13, 13, 1)) + 8)
    # What only the night has.
    y, x = np.mgrid[0:out.shape[0], 0:out.shape[1]] / 2
    for cx, cy, rx, ry in GUESTS:
        k = np.clip((1 - np.hypot((x - cx) / rx, (y - cy) / ry)) * 5, 0, 1)[..., None]
        out = out * (1 - k) + after * k
    save(out, 'ground/Sherwood-night.jpg', 90)
    x, y = (2 * v for v in WATER)
    here = np.s_[y:y + river.shape[0], x:x + river.shape[1]]
    save(light(before[here], after[here], river), 'water/Sherwood-night.jpg', 88)


if __name__ == '__main__':
    {'patches': patches, 'night': night}[sys.argv[1]]()
