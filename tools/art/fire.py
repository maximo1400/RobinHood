"""The camp fire of Sherwood, for engine/art/remade/props: twenty frames that follow each other without a jump.

fire.py OUTDIR     (run from the project's root; needs numpy, pillow, scipy)

The original's frames hold a square of the old ground; these are flames alone, half clear, on the ash of the new one.
"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, map_coordinates

FIRST, COUNT, W, H = 5708, 20, 36, 27
K = 8   # samples of an original pixel
# Tongues of flame: foot, height, half width, how fast and from when they flicker.
TONGUES = [(17, 21, 4.6, 1, .0), (12.5, 15, 3.6, 2, .3), (22, 16, 3.8, 1, .55), (8.5, 9, 2.8, 2, .8), (26.5, 10, 2.8, 1, .2), (19.5, 18, 3, 2, .65)]
EMBERS = [(9, 24.2), (13, 25), (16.5, 24.6), (20, 25.2), (24, 24.7), (27.5, 24), (18, 23.4), (11, 23)]


def noise(rng, fine, period):
    """Even noise that repeats downwards after `period` original pixels."""
    n = gaussian_filter(rng.normal(size=(period * K, W * K)), (fine * K * 1.5, fine * K), mode='wrap')
    return n / n.std()


def frames():
    rng = np.random.default_rng(8)
    y, x = np.mgrid[0:H * K, 0:W * K] / K + .5 / K
    wide, small = noise(rng, 2.2, 40), noise(rng, .8, 40)
    for n in range(COUNT):
        t = n / COUNT
        # The noise rises once or twice in a turn, so the last frame leads to the first.
        def rising(field, turns):
            return map_coordinates(field, [(y + 40 * turns * t) * K, x * K], order=1, mode='grid-wrap')
        up = np.clip((24.5 - y) / 22, 0, 1)
        sway = rising(wide, 1) * 2.6 * up + rising(small, 2) * .9 * up
        flame = np.zeros_like(x)
        for foot, height, half, turns, when in TONGUES:
            tall = height * (1 + .15 * np.sin(2 * np.pi * (turns * t + when)))
            v = (24.2 - y) / tall
            # Drawn to a point; leaning in to the middle.
            middle = foot + (17.5 - foot) * .4 * np.clip(v, 0, 1) ** 1.3 + sway
            wide_ = half * (.35 + .65 * np.clip((v + .1) * 4, 0, 1)) * np.clip(1.06 - v, 0, 1) ** .75
            flame += np.exp(-((x - middle) / np.maximum(wide_, .05)) ** 2) * np.clip((v + .1) * 9, 0, 1) * np.clip((1.06 - v) * 3, 0, 1)
        # The rising air tears it into tongues, more so towards their tips.
        torn = .5 * rising(wide, 2) + .5 * rising(small, 2)
        heat = np.clip(1 - np.exp(-1.15 * flame) - (.2 + .22 * up) * np.clip(torn + .55, 0, 3), 0, 1)
        hot = np.clip(heat * 1.12 * (1 - .4 * up), 0, 1)
        ramp = np.array([0, .12, .28, .48, .68, .9])
        rgb = np.stack([np.interp(hot, ramp, c) for c in ([120, 185, 232, 250, 255, 255], [15, 40, 85, 140, 195, 236], [5, 6, 10, 25, 70, 150])], 2)
        cover = np.clip(heat * 2.1, 0, .84)
        glow = .2 * np.exp(-((x - 17.5) / 9) ** 2 - ((y - 21) / 5) ** 2)
        for i, (ex, ey) in enumerate(EMBERS):
            e = np.exp(-(((x - ex) / 1.5) ** 2 + ((y - ey) / .9) ** 2) ** 2) * (.75 + .25 * np.sin(2 * np.pi * (t + i * .37)))
            rgb = rgb * (1 - e[..., None]) + e[..., None] * (255, 120, 30)
            cover = np.maximum(cover, e)
        a = cover + glow * (1 - cover)
        rgb = (rgb * cover[..., None] + np.array([255, 110, 30]) * (glow * (1 - cover))[..., None]) / np.maximum(a, .003)[..., None]
        a = a * np.clip(np.minimum(np.minimum(x, W - x), np.minimum(y, H - y)) / 1.5, 0, 1)
        out = np.dstack([rgb * a[..., None], a * 255])
        out = out.reshape(H * 2, K // 2, W * 2, K // 2, 4).mean((1, 3))
        yield np.dstack([out[..., :3] / np.maximum(out[..., 3:] / 255, .003), out[..., 3]])


if __name__ == '__main__':
    for n, f in enumerate(frames()):
        Image.fromarray(np.clip(f + .5, 0, 255).astype('uint8')).save(Path(sys.argv[1]) / f'{FIRST + n}.png', optimize=True)
