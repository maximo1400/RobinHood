"""The speakers' portraits of the dialogue scroll without their square of paper, for engine/art/remade/faces.

cut_faces.py HD_FOLDER OUTDIR     (run from the project's root; needs numpy, pillow, scipy)

HD_FOLDER holds the pictures `rhhdpack --interface` made (Interface/120x160-*.rhi). All portraits lie on the very same
paper, pixel for pixel: where one differs from it is the man. Each speaker becomes ID.jpg, 240 x 1600, the five mouths
under each other, and ID.png, their common opacity. Always the same result.
"""
import sys
import zlib
from pathlib import Path
import numpy as np
from PIL import Image
from scipy.ndimage import binary_fill_holes, binary_opening, distance_transform_edt, gaussian_filter as g, label, zoom
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from rhres import load_res

W, H = 120, 160
SPEAKERS = [*range(0xfc, 0x10b)]   # 0x10b is a leftover nobody uses: a skull upside down
# The paper over the friar's head shows nowhere else.
BARE = {0x105: 42}


def originals():
    entries = load_res('game/DATA/Interface/DEFAULT.RES')
    entries = entries[0] if isinstance(entries, tuple) else entries
    out = {}
    for e in entries:
        if e.tag.strip() == 'PICC' and e.id in SPEAKERS:
            for k, im in e.images:
                px = np.frombuffer(im.pixels(), '<u2').reshape(H, W)
                out[e.id, k] = np.stack([(px >> 11) * 255 / 31, (px >> 5 & 63) * 255 / 63, (px & 31) * 255 / 31], 2)
    return out


def small(im):
    return im.reshape(H // 2, im.shape[0] // (H // 2), W // 2, -1, 3).mean((1, 3))


def enlarged(folder):
    for f in sorted(Path(folder).glob(f'Interface/{W}x{H}-*.rhi')):
        px = np.frombuffer(zlib.decompress(f.read_bytes()[12:]), np.uint8).reshape(2 * H, 2 * W, 4)[..., :3].astype(float)
        yield small(px), px


def smoothed(im, radius=3, strength=11.):
    """Without the paper's grain, edges kept (bilateral)."""
    total, weight = np.zeros_like(im), 0
    guide = g(im, (.8, .8, 0))
    for dy in range(-radius, radius + 1):
        for dx in range(-radius, radius + 1):
            other = np.roll(im, (dy, dx), (0, 1))
            near = np.roll(guide, (dy, dx), (0, 1))
            k = np.exp(-(dy * dy + dx * dx) / 6 - ((near - guide) ** 2).sum(2, keepdims=True) / (2 * strength ** 2))
            total += k * other
            weight = weight + k
    return total / weight


def paper_of(faces):
    """The paper all lie on: at each pixel the colour most of them share. Black where no two do."""
    same = np.array([[(np.abs(a - b).max(2) < .5) for b in faces] for a in faces]).sum(1)
    best = same.argmax(0)
    paper = np.take_along_axis(np.stack(faces), best[None, ..., None], 0)[0]
    # Two may share the black of their hair.
    light = (paper[..., 0] > 140) & (paper[..., 0] > paper[..., 2] + 20)
    return np.where((light & (same.max(0) > 1))[..., None], paper, 0)


def cover(mouths, paper, bare):
    """How opaque the man is, at twice the size: hard round his head, fading out at the shoulders like the painting.
    One outline for all mouths, that nothing flickers. `bare`: rows where what is light is paper."""
    man = np.any([np.abs(m - paper).max(2) > .5 for m in mouths], 0)
    man[:bare] &= mouths[0][:bare].max(2) < 130
    parts, _ = label(binary_opening(man, np.ones((2, 2))))
    sizes = np.bincount(parts.ravel())
    sizes[0] = 0
    man = binary_fill_holes(sizes[parts] > 60)
    inside = distance_transform_edt(man)
    inside = zoom(inside, 2, order=1, grid_mode=True, mode='nearest') * 2
    hard = np.clip((g(inside, 1.) - 1.) / 1.8, 0, 1)
    t = np.clip((g(inside, 1.5) - 1) / 20, 0, 1)
    low = np.clip((np.arange(2 * H)[:, None] - 200) / 36, 0, 1)
    return hard * (1 - low) + t * t * (3 - 2 * t) * low


def main():
    hd, out = list(enlarged(sys.argv[1])), Path(sys.argv[2])
    old = originals()
    out.mkdir(parents=True, exist_ok=True)
    paper = paper_of([old[i, 0] for i in SPEAKERS])
    for i in SPEAKERS:
        rows = []
        for k in range(5):
            rgb = min(hd, key=lambda h: np.abs(h[0] - small(old[i, k])).mean())[1]
            if k:
                # Only what moves is taken from the other mouths.
                moves = g((np.abs(old[i, k] - old[i, 0]).max(2) > 0).astype(float), 2)
                moves = np.clip(zoom(moves, 2, order=1, grid_mode=True, mode='nearest') * 4, 0, 1)[..., None]
                rgb = rgb * moves + first * (1 - moves)
            else:
                first = rgb
            rows.append(rgb)
        px = np.concatenate([smoothed(r) for r in rows])
        Image.fromarray((px + .5).clip(0, 255).astype('uint8')).save(out / f'{i:03x}.jpg', quality=92, subsampling=0)
        a = cover([old[i, k] for k in range(5)], paper, BARE.get(i, 0))
        Image.fromarray((a * 255 + .5).astype('uint8')).save(out / f'{i:03x}.png', optimize=True)


if __name__ == '__main__':
    main()
