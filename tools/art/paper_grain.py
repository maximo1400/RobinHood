"""Give the new scroll and the new campaign map the grain of the originals' paper, but softer.

paper_grain.py scroll|map SMOOTH.png OUT.png [SHARE]     (run from the project's root; needs numpy, pillow, scipy)

To be laid once on the smooth painting (as Astra left it, in the git history: scroll.png before 8bfed60, map.png of
4be37e0). The grain is that of a plain spot of the original, spread by chance over the whole: combed fibres on the scroll,
leathery dents on the map; SHARE of the original's strength. The map's towns and trees keep most of their own surface.
"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter as g, zoom
from scipy.signal import fftconvolve
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from rhres import load_res

# Picture, a plain spot of its paper (left, top, right, foot), the size of its largest marks.
PAPERS = {'scroll': (0xa2, (120, 60, 380, 135), 4), 'map': (0x7b, (262, 416, 402, 450), 5)}


def original(rid):
    entries = load_res('game/DATA/Interface/DEFAULT.RES')
    entries = entries[0] if isinstance(entries, tuple) else entries
    im = next(e for e in entries if e.tag.strip() == 'PIC' and e.id == rid).images[0][1]
    px = np.frombuffer(im.pixels(), '<u2').reshape(im.h, im.w)
    return ((px >> 11) * 255 / 31 + (px >> 5 & 63) * 255 / 63 + (px & 31) * 255 / 31) / 3


def grain_of(kind, shape, rng):
    """The spot's marks strewn over `shape` (at twice the size), and how strong they are: noise with its spectrum."""
    rid, (x0, y0, x1, y1), size = PAPERS[kind]
    spot = original(rid)[y0:y1, x0:x1]
    marks = spot / g(spot, size) - 1
    # What stands out is no grain.
    strength = np.median(np.abs(marks)) * 1.4826
    marks = marks.clip(-3 * strength, 3 * strength)
    marks -= marks.mean()
    window = np.hanning(marks.shape[0] + 2)[1:-1, None] * np.hanning(marks.shape[1] + 2)[None, 1:-1]
    h, w = shape[0] // 2 + 2, shape[1] // 2 + 2
    noise = fftconvolve(rng.normal(size=(h + 2 * marks.shape[0], w + 2 * marks.shape[1])), marks * window, 'same')
    noise = noise[marks.shape[0]:, marks.shape[1]:][:h, :w]
    fine = zoom(noise, 2, order=3)[:shape[0], :shape[1]]
    return np.clip(fine / fine.std(), -2.6, 2.6), strength


def paper(rgb):
    """Where the map is bare: light, tan, without lines."""
    light = rgb.mean(2)
    rough = np.sqrt(np.maximum(g(light ** 2, 5) - g(light, 5) ** 2, 0))
    tan = np.clip((rgb[..., 0] - rgb[..., 2] - 15) / 30, 0, 1) * np.clip((rgb[..., 0] - rgb[..., 1] + 4) / 14, 0, 1)
    return g(np.clip((24 - rough) / 12, 0, 1) * np.clip((light - 95) / 50, 0, 1) * tan, 2)


def main():
    kind, source, out, *share = sys.argv[1:]
    share = float(share[0]) if share else .75
    im = np.asarray(Image.open(source).convert('RGBA'), np.float32)
    grain, strength = grain_of(kind, im.shape[:2], np.random.default_rng(1190))
    much = share * strength * (1 if kind == 'scroll' else .25 + .75 * paper(im[..., :3]))
    rgb = im[..., :3] * (1 + (much * grain)[..., None] * (1, 1.05, 1.2))
    print(f'the original varies by {strength:.1%}, the new one by {share * strength:.1%} more')
    Image.fromarray(np.dstack([rgb.clip(0, 255), im[..., 3]]).round().astype('uint8')).save(out)


if __name__ == '__main__':
    main()
