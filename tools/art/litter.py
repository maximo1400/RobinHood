"""Fallen leaves and twigs, laid one by one (for remake_props.py)."""
import numpy as np
from scipy.ndimage import find_objects, gaussian_filter as g, label, map_coordinates

# The cuts that are one whole leaf, seen by eye.
WHOLE = [0, 1, 2, 3, 4, 6, 8, 10, 11, 12, 14, 17, 18, 21, 22, 23, 27, 31, 32, 33, 37, 41, 42, 47, 54, 62, 64, 66, 69]
S = 4   # samples of a painted pixel, along each side


def painted(pictures):
    """Single leaves cut from painted trees: those that lie free on the dark. Each premultiplied, 1 = its mean light."""
    found = []
    for im, cover in pictures:
        light = im.max(2)
        near = g(light, 9)
        lit = (light > near * 1.12 + 12) & (cover > .5)
        names, _ = label(lit)
        for n, box in enumerate(find_objects(names), 1):
            h, w = box[0].stop - box[0].start, box[1].stop - box[1].start
            if not (12 <= w <= 30 and 12 <= h <= 30):
                continue
            y, x = box[0].start - 3, box[1].start - 3
            here = names[y:y + h + 6, x:x + w + 6] == n
            if here.shape != (h + 6, w + 6) or not 110 <= here.sum() <= 420:
                continue
            soft = np.clip(g(here.astype(float), .6) * 1.9 - .35, 0, 1)
            px = im[y:y + h + 6, x:x + w + 6]
            rim = (g(here.astype(float), 1.5) > .08) & ~here
            clear = light[y:y + h + 6, x:x + w + 6][here].mean() / (light[y:y + h + 6, x:x + w + 6][rim].mean() + 20)
            full = here.sum() / (h * w)
            if full > .35:
                found.append((clear, len(found), np.dstack([px / px[here].mean(0) * soft[..., None], soft]), np.sqrt(here.sum() / .55)))
    found.sort(reverse=True)
    return [found[i][2:] for i in WHOLE]


def leaf(cuts, length, angle, colour, rng, flat=.78):
    """One of the painted leaves, turned, sized, lying on the ground and in another colour: RGBA in 0..1."""
    px, size = cuts[rng.integers(len(cuts))]
    k, c, s = size / length, np.cos(angle), np.sin(angle)
    n = int(np.ceil(length * .85)) + 2
    y, x = np.mgrid[-n:n + 1, -n:n + 1].astype(float)
    y = y / flat
    at = [(px.shape[0] - 1) / 2 + (c * y - s * x) * k, (px.shape[1] - 1) / 2 + (s * y + c * x) * k]
    out = np.stack([map_coordinates(px[..., i], at, order=1) for i in range(4)], 2)
    a = out[..., 3:]
    tone = out[..., :3] / np.maximum(a, .02)
    tone = tone * .35 + tone.mean(2, keepdims=True) * .65
    return np.dstack([np.clip(tone * np.asarray(colour) / 255, 0, 1), a])


class Sheet:
    """A picture that things are laid on, each with the small shadow it throws; premultiplied."""

    def __init__(self, h, w):
        self.px = np.zeros((h, w, 4))

    def lay(self, thing, x, y, shadow=.55, opacity=1., whole=False):
        """whole: moved inwards where the picture's edge would cut it."""
        h, w = thing.shape[:2]
        if whole:
            H, W = self.px.shape[:2]
            j, i = np.nonzero(thing[..., 3] > .15)
            x = min(max(x, w / 2 - i.min() + 1), W + w / 2 - i.max() - 3)
            y = min(max(y, h / 2 - j.min() + 1), H + h / 2 - j.max() - 4)
        pad = 4
        thing = np.pad(thing, ((pad, pad), (pad, pad), (0, 0)))
        x, y = int(round(x - w / 2)) - pad, int(round(y - h / 2)) - pad
        dark = np.roll(g(thing[..., 3], 1.1), (2, 1), (0, 1)) * shadow
        self.over(np.dstack([np.zeros(thing.shape[:2] + (3,)), dark]), x, y)
        self.over(np.dstack([thing[..., :3], thing[..., 3] * opacity]), x, y)

    def over(self, thing, x, y):
        H, W = self.px.shape[:2]
        h, w = thing.shape[:2]
        x0, y0, x1, y1 = max(x, 0), max(y, 0), min(x + w, W), min(y + h, H)
        if x0 >= x1 or y0 >= y1:
            return
        t = thing[y0 - y:y1 - y, x0 - x:x1 - x]
        a = t[..., 3:]
        part = self.px[y0:y1, x0:x1]
        part[:] = part * (1 - a) + np.dstack([t[..., :3] * a, a])

    def rgba(self):
        a = self.px[..., 3:]
        return np.dstack([self.px[..., :3] / np.maximum(a, .004), a]) * 255


def twig(sheet, points, width, colour, rng):
    """A bare stick along some points."""
    H, W = sheet.px.shape[:2]
    y, x = np.mgrid[0:H * S, 0:W * S] / S + .5 / S
    near, along, off = np.full(x.shape, 99.), np.zeros(x.shape), np.zeros(x.shape)
    done, whole = 0, sum(np.hypot(b[0] - a[0], b[1] - a[1]) for a, b in zip(points, points[1:]))
    for a, b in zip(points, points[1:]):
        dx, dy = b[0] - a[0], b[1] - a[1]
        n = np.hypot(dx, dy)
        k = np.clip(((x - a[0]) * dx + (y - a[1]) * dy) / n ** 2, 0, 1)
        d = np.hypot(x - a[0] - k * dx, y - a[1] - k * dy)
        s = ((y - a[1]) * dx - (x - a[0]) * dy) / n
        new = d < near
        near, along, off = np.where(new, d, near), np.where(new, done + k * n, along), np.where(new, s * np.sign(dx or 1), off)
        done += n
    half = width / 2 * (1 - .45 * along / whole) * (1 + .12 * np.sin(along * .9) + .1 * np.sin(along * .37 + 1))
    shape = np.clip((half - near) * S * .7 + .5, 0, 1)
    round_ = np.clip(off / half, -1, 1)
    bark = g(rng.normal(size=x.shape), (S * .3, S * 1.5)) * S * 2.4
    tone = np.clip(.92 - .42 * round_ + .16 * bark, .2, 1.3)
    rgb = np.clip(np.asarray(colour) / 255 * tone[..., None], 0, 1)
    small = lambda p: p.reshape(H, S, W, S, -1).mean((1, 3))
    a = small(shape)
    out = np.dstack([small(rgb * shape[..., None]) / np.maximum(a, .01), a])
    dark = np.roll(g(a[..., 0], 1.2), (3, 1), (0, 1)) * .6
    sheet.over(np.dstack([np.zeros((H, W, 3)), dark]), 0, 0)
    sheet.over(out, 0, 0)
