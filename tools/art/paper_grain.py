"""Give the new scroll a paper's grain: that of the original scroll, but softer.

paper_grain.py SMOOTH.png OUT.png [SHARE]     (run from the project's root; needs numpy, pillow, scipy)

To be laid once on the smooth painting (engine/art/remade/astra/scroll.png before it, in the git history). The grain is
low relief lit from the upper left: short fibres and small dents, as strong as SHARE of the original's.
"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter as g
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from rhres import load_res


def original():
    entries = load_res('game/DATA/Interface/DEFAULT.RES')
    entries = entries[0] if isinstance(entries, tuple) else entries
    im = next(e for e in entries if e.tag.strip() == 'PIC' and e.id == 0xa2).images[0][1]
    px = np.frombuffer(im.pixels(), '<u2').reshape(im.h, im.w)
    return ((px >> 11) * 255 / 31 + (px >> 5 & 63) * 255 / 63 + (px & 31) * 255 / 31) / 3


def relief(shape, rng):
    """Slopes of a rough surface towards the light; standard deviation 1."""
    unit = lambda a: a / a.std()
    high = unit(g(rng.normal(size=shape), (5, 2))) + .6 * unit(g(rng.normal(size=shape), (1.6, 3.2))) + 1.3 * unit(g(rng.normal(size=shape), 7))
    slope = np.roll(high, (-1, -1), (0, 1)) - np.roll(high, (1, 1), (0, 1))
    slope = unit(slope) + .25 * unit(g(rng.normal(size=shape), .7))
    return np.clip(unit(slope), -2.5, 2.5)


def main():
    share = float(sys.argv[3]) if len(sys.argv) > 3 else .45
    old = original()
    y, x = old.shape[0] // 2, old.shape[1] // 2
    flat = old[y - 60:y + 60, x - 150:x + 150]
    strength = (flat - g(flat, 6)).std() / flat.mean()
    im = np.asarray(Image.open(sys.argv[1]).convert('RGBA'), np.float32)
    grain = relief(im.shape[:2], np.random.default_rng(1190))
    rgb = im[..., :3] * (1 + share * strength * grain[..., None] * (1, 1.05, 1.2))
    print(f'the original varies by {strength:.1%}, the new one by {share * strength:.1%} more')
    Image.fromarray(np.dstack([rgb.clip(0, 255), im[..., 3]]).round().astype('uint8')).save(sys.argv[2], optimize=True)


if __name__ == '__main__':
    main()
