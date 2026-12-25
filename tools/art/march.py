"""Small solid models, seen as the originals' little pickups are: shapes are distance functions (for pickups.py).

World: x right, y away from the viewer, z up, in the original's pixels, the ground at z = 0. The camera looks down at 30
degrees, without perspective. Light falls from the upper left; shadows lie straight below, as in the originals.
"""
import numpy as np
from scipy.ndimage import gaussian_filter as g, map_coordinates

S, C = .5, .8660254             # sine and cosine of the camera's angle
INTO = np.array([0, C, -S])     # the way the camera looks
UP = np.array([0, S, C])
LIGHT = np.array([-.46, -.46, .76])
HALF = LIGHT - INTO
HALF = HALF / np.linalg.norm(HALF)
GLINT = HALF * (1, 1, 0) / np.linalg.norm(HALF[:2])     # for an upright plate that turns
FINE = 4                        # samples of a new pixel, along each side


def turn(p, angle, axis=2):
    """Points turned about an axis: 2, the vertical one, goes against the clock seen from above."""
    c, s = np.cos(angle), np.sin(angle)
    i, j = [(1, 2), (2, 0), (0, 1)][axis]
    q = p.copy()
    q[..., i], q[..., j] = c * p[..., i] - s * p[..., j], s * p[..., i] + c * p[..., j]
    return q


def length(v):
    return np.sqrt((v * v).sum(-1))


def ellipsoid(p, r):
    r = np.asarray(r, float)
    a, b = length(p / r), length(p / (r * r))
    return a * (a - 1) / np.maximum(b, 1e-6)


def box(p, half, round_=0.):
    q = np.abs(p) - (np.asarray(half, float) - round_)
    return length(np.maximum(q, 0)) + np.minimum(q.max(-1), 0) - round_


def stick(p, a, b, ra, rb=None):
    """From a to b, round at the ends, its thickness going from ra to rb."""
    a, b = np.asarray(a, float), np.asarray(b, float)
    ab = b - a
    t = np.clip(((p - a) @ ab) / (ab @ ab), 0, 1)
    return length(p - a - t[..., None] * ab) - (ra + ((ra if rb is None else rb) - ra) * t)


def disc(p, r, half, round_=0.):
    """A cylinder about z."""
    q = np.stack([np.hypot(p[..., 0], p[..., 1]) - r + round_, np.abs(p[..., 2]) - half + round_], -1)
    return length(np.maximum(q, 0)) + np.minimum(q.max(-1), 0) - round_


def smin(a, b, k):
    h = np.maximum(k - np.abs(a - b), 0) / k
    return np.minimum(a, b) - h * h * k / 4


def smax(a, b, k):
    return -smin(-a, -b, k)


NOISE = g(np.random.default_rng(7).normal(size=(48, 48, 48)), .8, mode='wrap')
NOISE = NOISE / NOISE.std()


def noise(p, size):
    """Even mottling, about -1..1, its spots `size` large."""
    q = np.moveaxis(np.asarray(p, float) / np.asarray(size, float) * 2 + 11.3, -1, 0)
    return map_coordinates(NOISE, q, order=1, mode='grid-wrap') * .6


def mix(a, b, t):
    t = np.asarray(t)[..., None]
    return np.asarray(a, float) * (1 - t) + np.asarray(b, float) * t


def step(x, a, b):
    """0 up to a, 1 from b on."""
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


class Part:
    """A shape and how it is painted: `paint(p, n)` gives the colour at its own coordinates, `gloss` how much and how
    sharply it shines. `place` takes world points to its own."""

    def __init__(self, shape, paint, gloss=(0., 20.), place=None, wrap=0., glow=0., half=HALF):
        self.shape, self.gloss, self.wrap, self.glow, self.half = shape, gloss, wrap, glow, half
        self.paint = paint if callable(paint) else lambda p, n: np.broadcast_to(np.asarray(paint, float), p.shape)
        self.place = place or (lambda p: p)

    def at(self, p):
        return self.shape(self.place(p)) * getattr(self.place, 'size', 1)


def nearest(parts, p):
    d = np.stack([q.at(p) for q in parts])
    return d.min(0), d.argmin(0)


def march(parts, start, way, far, steps=70):
    """How far each ray gets, NaN where it meets nothing."""
    t, out = np.zeros(len(start)), np.full(len(start), np.nan)
    live = np.arange(len(start))
    for _ in range(steps):
        d, _ = nearest(parts, start[live] + t[live, None] * way)
        hit = d < .02
        out[live[hit]] = t[live[hit]]
        t[live] += np.maximum(d * .8, .02)
        live = live[~hit & (t[live] < far)]
        if not len(live):
            break
    return out


def shade(parts, p):
    """The light that comes from each point, 0..255, and which part it lies on."""
    d, who = nearest(parts, p)
    e = .06
    n = np.stack([nearest(parts, p + e * v)[0] - nearest(parts, p - e * v)[0] for v in np.eye(3)], -1)
    n /= np.maximum(length(n), 1e-6)[..., None]
    # Corners and folds are darker; so is what the thing itself shades.
    open_ = sum(np.clip(nearest(parts, p + n * h)[0] / h, 0, 1) * w for h, w in ((.7, .35), (1.8, .4), (3.5, .25)))
    lit = np.ones(len(p))
    for h in (.5, 1., 1.8, 3., 5.):
        lit = np.minimum(lit, np.clip(.5 + 2.2 * nearest(parts, p + n * .15 + LIGHT * h)[0] / h, 0, 1))
    out = np.zeros(p.shape)
    for i, q in enumerate(parts):
        m = who == i
        if not m.any():
            continue
        own = q.place(p[m])
        nm = n[m]
        sun = np.clip((nm @ LIGHT + q.wrap) / (1 + q.wrap), 0, 1) * (.25 + .75 * lit[m])
        sky = .5 + .5 * nm[:, 2]
        light = (np.outer(sun, (1.02, .97, .86)) + np.outer(.11 + .29 * sky, (.86, .95, 1.1))) * (.35 + .65 * open_[m])[:, None]
        # Paint gets darker towards an edge that turns away: the thing stands out from the ground.
        edge = 1 - .5 * np.clip(1 + nm @ INTO, 0, 1) ** 3
        shine = q.gloss[0] * np.clip(nm @ q.half, 0, 1) ** q.gloss[1] * (.3 + .7 * lit[m])
        c = q.paint(own, nm)
        out[m] = c * (light * edge[:, None] * (1 - q.glow) + q.glow) + 255 * shine[:, None] * np.array([1, .97, .88])
    return np.clip(out, 0, 255), who


def rays(box_, fine):
    """The middle of every sample of a picture of the box (x, y, w, h), in the original's pixels."""
    x, y, w, h = box_
    v, u = np.mgrid[0:h * 2 * fine, 0:w * 2 * fine]
    return x + (u.ravel() + .5) / 2 / fine, y + (v.ravel() + .5) / 2 / fine


def small(v, box_, fine):
    w, h = box_[2] * 2, box_[3] * 2
    return v.reshape(h, fine, w, fine, -1).mean((1, 3))


def picture(parts, box_, fine=FINE):
    """Colour, premultiplied, and cover (0..1) of a box, at twice the original's size; and which part covers how much."""
    u, v = rays(box_, fine)
    start = np.outer(u, (1, 0, 0)) - np.outer(v, UP) - 60 * INTO
    t = march(parts, start, INTO, 130)
    hit = ~np.isnan(t)
    rgb, which = np.zeros((len(u), 3)), np.zeros((len(u), len(parts)))
    if hit.any():
        rgb[hit], who = shade(parts, start[hit] + t[hit, None] * INTO)
        which[np.flatnonzero(hit), who] = 1
    return np.dstack([small(rgb, box_, fine), small(hit * 1., box_, fine)]), small(which, box_, fine)


def shadow(parts, box_, fine=2):
    """How much of each pixel's ground lies below something."""
    u, v = rays(box_, fine)
    start = np.stack([u, -v / S, np.zeros(len(u))], -1)
    return small((~np.isnan(march(parts, start, np.array([0, 0, 1.]), 45))) * 1., box_, fine)[..., 0]
