"""New pictures of what lies about to be taken, and of the targets for the bow, for engine/art/remade/pickups.

pickups.py OUTDIR [NAME...]     (run from the project's root; needs numpy, pillow, scipy; all of them take minutes)

Each thing is a small solid model made of distance functions (march.py), painted, lit as the originals are and turned
to the angle of each frame, so nothing changes its look on the way round. Only its place, size and first angle were
fitted to the original frames. The number, the lions and the pound sign are pen strokes on them.

NAME.png holds all frames of a thing by bank frame, eight in a row, each in a cell two clear pixels larger on every
side than the largest frame at twice its size, from the cell's upper left. Below the pictures, in the same order, are
their shadows: black where the ground is dark; the engine decides how dark. Always the same result.
"""
import sys
from functools import cache
from multiprocessing import Pool
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import distance_transform_edt, gaussian_filter as g, map_coordinates
from march import (C, FINE, GLINT, INTO, S, UP, Part, box, disc, ellipsoid, length, mix, noise, picture, shadow, smax, smin, step, stick,
                   turn)

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from rhsprites import DATA_DIR, SpriteBank, read_rhs


def mottled(base, size=1.2, much=.10):
    def paint(p, n):
        return np.asarray(base, float) * (1 + much * noise(p, size) + much * .8 * noise(p, size / 2.5))[..., None]
    return paint


def put(k, a):
    """Where a thing stands. k: angle in the first frame, how far its top leans away from its front, height of its
    middle, size, and how far that lies off the axis it turns on, sideways and to the back."""
    def place(p):
        p = turn(p, -a - k[0]) - np.array([k[4], k[5], k[2]])
        return turn(p, k[1], 0) / k[3]
    place.size = k[3]
    return place


def blade(p, long, wide, rise, bend, shape, fold=.25, thick=.12):
    """A leaf that grows from the origin along x, rising and then bending down. Distance, how far along (0..1), across."""
    r = long / bend
    c = r * np.array([np.sin(rise), -np.cos(rise)])
    lift = fold * np.abs(p[..., 1])
    vx, vz = p[..., 0] - c[0], p[..., 2] - lift - c[1]
    at = np.arctan2(vx * np.cos(rise) + vz * np.sin(rise), -vx * np.sin(rise) + vz * np.cos(rise)) / bend
    t = np.clip(at, 0, 1)
    near = np.hypot(vx - r * np.sin(t * bend - rise), vz - r * np.cos(t * bend - rise))
    side = np.maximum(np.abs(p[..., 1]) - wide * shape(t), 0)
    return (np.hypot(near, side) - thick) * .8, t, p[..., 1] / np.maximum(wide * shape(t), .1)


def gold(i, of=16, r=None):
    """The four gold points that show the place, sliding out and in."""
    r = 4.45 + .95 * np.cos(2 * np.pi * i / of) if r is None else r
    parts = []
    for a in range(4):
        way = np.pi / 2 * a + np.radians(22)

        def place(p, way=way):
            return turn(p, -way) - np.array([r, 0, .7])

        def shape(q):
            # An arrow head, its point towards the middle.
            wide = .1 + .3 * np.clip(q[..., 0] + 1.7, 0, 3.4)
            return smax(np.maximum(np.abs(q[..., 1]) - wide, np.abs(q[..., 2]) - .8 * wide) * .8, np.abs(q[..., 0]) - 1.7, .3) - .1
        parts.append(Part(shape, (255, 226, 88), (.7, 6.), place, .5, .72))
    return parts


# ---- the things: parts in their own place; front is -y

def ale(place, k):
    def across(p):
        return np.minimum(np.abs(p[..., 0] - p[..., 2] - .3), np.abs(p[..., 0] + p[..., 2] + .3)) * .71

    def skin(p, n):
        base = mix((84, 56, 34), (160, 116, 74), step(p[..., 2], -4, 5))
        base = base * (1 + .16 * noise(p, 1.6) + .12 * noise(p, .6))[..., None]
        base = np.where((np.abs(p[..., 1]) < .5)[..., None], (96, 56, 32), base)
        return np.where((across(p) < .95)[..., None], mix((236, 188, 128), (146, 96, 56), step(across(p), .6, .95)), base)

    def body(p):
        d = ellipsoid(p, (7.1, 3.7, 6.4)) - .3 * step(-across(p), -.95, -.6)
        return smin(d, stick(p, (0, 0, 5), (0, 0, 7.3), 1.9, 1.2), 1.5)
    return [Part(body, skin, (.22, 16.), place),
            Part(lambda p: stick(p, (0, 0, 7.4), (0, 0, 8.6), 1.15, 1.25), (246, 208, 150), (.1, 10.), place)]


def apples(place, k):
    def body(p):
        r = np.hypot(p[..., 0], p[..., 1])
        d = ellipsoid(p, (6.7, 6.7, 6.3))
        return smax(d, -(length(p - np.array([0, 0, 8.6])) - 3.2), 2.6)

    def skin(p, n):
        way = np.arctan2(p[..., 0], -p[..., 1])
        streak = noise(np.stack([way * 5, way * 0, p[..., 2] * .25], -1), 1.1)
        red = np.clip(.42 + .5 * np.cos(way - .4) * .6 + .28 * p[..., 2] / 6 + .3 * streak, 0, 1)
        c = mix((255, 176, 30), (246, 84, 14), red) * (1 + .05 * noise(p, .7))[..., None]
        deep = step(p[..., 2], 4.6, 5.8) * step(-np.hypot(p[..., 0], p[..., 1]), -2.6, -.6)
        return mix(c, (110, 70, 14), deep)

    def leafy(p):
        return blade(turn(p - np.array([0, 0, 6.2]), np.pi / 2), 8.6, 2.5, .5, 1.5, lambda t: np.sin(np.pi * t ** .8) ** .7, .2)

    def green(p, n):
        _, t, s = leafy(p)
        vein = np.maximum(step(-np.abs(s), -.16, -.04), .6 * step(np.sin(t * 34 - np.abs(s) * 5), .75, 1))
        return mix(mix((66, 96, 26), (104, 128, 48), t), (176, 190, 118), vein * .7)
    return [Part(body, skin, (.62, 26.), place), Part(lambda p: leafy(p)[0], green, (.12, 12.), place, .4),
            Part(lambda p: stick(p, (0, 0, 4.8), (.5, .3, 8), .5, .6), (52, 40, 40), (0, 9.), place)]


def arrows(place, k):
    oval = np.array([1, 1.18, 1])

    def body(p):
        q = p * oval
        d = disc(q, 1, 8.6, .4) + 1 - (3.5 + .06 * p[..., 2])
        ring = sum(.35 * step(-np.abs(p[..., 2] - z), -.9, -.55) for z in (7.9, 1., -1.2, -7.9))
        return smax((d - ring) * .85, -(disc(q - np.array([0, 0, 8]), 2.9, 2.6)), .3)

    def hide(p, n):
        c = mix((134, 116, 106), (120, 90, 44), step(p[..., 2], -.3, .3))
        c = c * (1 + .16 * noise(p, (1.2, 1.2, 2.4)) + .12 * noise(p, .6))[..., None]
        for z in (7.9, 1., -1.2, -7.9):
            c = np.where((np.abs(p[..., 2] - z) < .85)[..., None], (150, 104, 58) if z > 0 else (96, 62, 46), c)
        return c
    parts = [Part(body, hide, (.16, 14.), place)]
    # Slim feathers, three on a shaft, narrow in front and cut slanting at the back; the odd one is dyed, as on real arrows.
    rng = np.random.default_rng(7)
    white, grey, red = (236, 230, 214), (196, 190, 178), (176, 58, 40)
    spots = [(0., 0.)] + [(2.05 * np.cos(a), 2.05 * np.sin(a)) for a in np.linspace(0, 2 * np.pi, 7, endpoint=False) + .3]
    for (x, y), colour in zip(spots, (white, white, red, white, grey, white, red, white)):
        low = np.array([x, y, 5.])
        top = np.array([x * 1.3 + rng.uniform(-.25, .25), y * 1.3 + rng.uniform(-.25, .25), 16.9 + rng.uniform(-1.1, .9)])
        way, turned = (top - low) / np.linalg.norm(top - low), rng.uniform(0, 2.1)

        def shaft(p, low=low, top=top):
            return stick(p, tuple(low), tuple(top), .36)

        def nock(p, top=top, way=way):
            return stick(p, tuple(top - way * .5), tuple(top + way * .35), .5)

        def feathers(p, top=top, way=way, turned=turned):
            q = p - top
            z = q @ way
            q = q - z[..., None] * way
            wide = 1.05 * np.clip((1 - np.clip((-z - .9) / 3.4, 0, 1)) * 2.2, 0, 1) ** .7
            fins = []
            for i in range(3):
                c, s = np.cos(turned + i * 2 * np.pi / 3), np.sin(turned + i * 2 * np.pi / 3)
                out, side = q[..., 0] * c + q[..., 1] * s, q[..., 1] * c - q[..., 0] * s
                fins.append(np.maximum.reduce([np.abs(side) - .14, -out, out - wide, z + .9 - .35 * out, -z - 4.3]))
            return np.minimum.reduce(fins) * .75

        def paint(p, n, colour=colour):
            return np.asarray(colour, float) * (1 + .1 * noise(p, .7))[..., None]
        parts += [Part(shaft, (188, 140, 84), (.1, 10.), place), Part(feathers, paint, (.02, 9.), place, .45, .4),
                  Part(nock, (120, 70, 40), (.1, 9.), place)]
    return parts


def clover(place, k):
    def lobes(p):
        """In the plane of the leaves: distance to the nearest of the four hearts, how far out, and across."""
        x, z = p[..., 0], p[..., 2]
        q = np.round((np.arctan2(z, x) - k[6]) / (np.pi / 2)) * np.pi / 2 + k[6]
        u, v = x * np.cos(q) + z * np.sin(q), np.abs(-x * np.sin(q) + z * np.cos(q))
        d = np.hypot(u - 4.9, v - .95) - 2.1
        return smin(d, np.maximum(v * .85 - u * .42, u - 4.9), .5), u, v

    def shape(p):
        d, u, v = lobes(p)
        bent = p[..., 1] - .035 * u * u + .22 * v
        return np.hypot(np.maximum(d, 0), np.maximum(np.abs(bent) - .16, 0)) * .8 - .16

    def green(p, n):
        d, u, v = lobes(p)
        c = mix((36, 138, 10), (76, 204, 22), step(u, .5, 6) * .6 + .25 + .15 * noise(p, 1.3))
        pale = step(-np.abs(np.hypot(u - .8, v * .9) - 3.1), -.6, -.1) * .35
        c = mix(c, (150, 226, 96), np.maximum(pale, step(-v, -.4, -.12) * .55))
        return mix(c, (20, 84, 8), step(d, -.6, -.1) * .65)
    foot = np.array([k[4], k[5], 0])

    def stem(p):
        return stick(p, foot, foot + (0, .3, k[2] - .5), .62, .5)
    return [Part(shape, green, (.16, 12.), place, .25), Part(stem, (78, 122, 22), (.1, 9.), lambda p: turn(p, -k[7] - k[0]))]


def meat(place, k):
    knuckle = np.array([0, -3., -8.6])

    def body(p):
        # A round haunch, bulging behind and narrowing to the shank.
        d = smin(stick(p, (0, .3, 3.6), (0, -1.2, -2.6), 5.9, 3.7), stick(p, (0, -1.2, -2), knuckle * .85, 3.3, 1.5), 2.5)
        d = smin(d, length(p - np.array([.6, 1.4, 2.4])) - 4.7, 4.)
        d = d + .22 * noise(p, 2.6)
        return smax(d, p @ CUT - 3.1, .5)

    def paint(p, n):
        skin = mix((232, 140, 22), (150, 66, 10), np.clip(.35 + .5 * noise(p, 1.9) + .35 * noise(p, .8) - .08 * p[..., 2], 0, 1))
        skin = mix(skin, (255, 206, 96), step(noise(p + 7, 1.2), .5, 1.1) * .5)
        # The seam of crisp fat along the cut, and a darker shank.
        skin = mix(skin, (255, 214, 120), step(p @ CUT, 1.5, 2.3) * .6)
        skin = skin * (1 - .3 * step(-p[..., 2], .5, 6.))[..., None]
        r = length(p - (p @ CUT)[..., None] * CUT - np.array([0, .3, 1.5]))
        flesh = mix((206, 104, 100), (232, 150, 140), np.clip(.5 + .7 * noise(p, (1.6, 1.6, .7)), 0, 1))
        flesh = mix(flesh, (250, 226, 200), step(r, 4.6, 5.2))
        flesh = mix(flesh, (255, 246, 222), step(-r, -1.5, -1.1))
        flesh = mix(flesh, (120, 40, 34), step(-r, -.6, -.3))
        return np.where((p @ CUT > 2.75)[..., None], flesh, skin)

    def bone(p):
        a, b = knuckle + (1., -.7, -.3), knuckle + (-1., -.7, -.3)
        return np.minimum(stick(p, knuckle * .8, knuckle, .95), smin(length(p - a) - 1.35, length(p - b) - 1.35, .5))
    return [Part(body, paint, (.28, 18.), place, .1), Part(bone, (255, 246, 220), (.15, 9.), place, .4)]


CUT = np.array([-.93, .1, -.2])
CUT = CUT / np.linalg.norm(CUT)


def purse(place, k):
    def body(p):
        way = np.arctan2(p[..., 1], p[..., 0])
        d = smin(ellipsoid(p, (4.7, 4.7, 5.2)), stick(p, (0, 0, 3), (0, 0, 6.6), 3., 1.6), 3.)
        return (d + .16 * np.cos(way * 9 + .6 * np.sin(p[..., 2])) * step(p[..., 2], -1, 5)) * .85

    def cloth(p, n):
        c = mix((240, 180, 34), (188, 120, 16), np.clip(.4 + .5 * noise(p, 1.7) + .3 * noise(p, .7), 0, 1))
        return c

    def frill(p):
        way = np.arctan2(p[..., 1], p[..., 0])
        q = p - np.array([0, 0, 7.2])
        r = np.hypot(q[..., 0], q[..., 1])
        wave = 1 + .13 * np.cos(way * 7) + .08 * np.cos(way * 3 + 1)
        wide = (1.5 + 1.05 * np.clip(q[..., 2], 0, 3) ** .8) * wave
        d = np.maximum(r - wide, np.abs(q[..., 2] - 1.4) - 1.5)
        return smax(d, 2.1 - length((q - np.array([0, 0, 3.5])) / (1.5, 1.5, 1)), .4) * .6

    def tie(p):
        q = p - np.array([0, 0, 6.8])
        ring = np.hypot(np.hypot(q[..., 0], q[..., 1]) - 1.75, np.abs(q[..., 2]) - .42) - .5
        ends = np.minimum(stick(p, (.3, -2.1, 6.6), (.9, -3.9, 3.9), .42), stick(p, (-.2, -2.1, 6.6), (-.9, -4.5, 2.6), .42))
        return np.minimum(ring, ends)
    return [Part(body, cloth, (.55, 22.), place), Part(frill, mottled((206, 122, 66), 1.2, .16), (.1, 10.), place, .2),
            Part(tie, (104, 100, 124), (.35, 14.), place)]


def net(place, k):
    half = np.array([7.8, 4.4, 7.4])

    def body(p):
        d = box(p, half, 3.2) + .35 * noise(p, 3.)
        cord = np.minimum(np.abs(p[..., 0]), np.abs(p[..., 2] - .8))
        return (d + .55 * step(-cord, -1.6, -.3)) * .85

    def mesh(p, n):
        # Drawn across the side that the point is on.
        side = (np.abs(p) / half).argmax(-1)
        u = np.where(side == 0, p[..., 1], p[..., 0]) + .3 * noise(p, 2.)
        v = np.where(side == 2, p[..., 1], p[..., 2]) + .3 * noise(p + 5, 2.)
        a, b = (u + v) / 2.7, (u - v) / 2.7
        fa, fb = np.abs(a - np.round(a)), np.abs(b - np.round(b))
        line = np.maximum(step(-fa, -.2, -.07), step(-fb, -.2, -.07))
        knot = step(-np.hypot(fa, fb), -.28, -.14)
        c = mix(np.array([62, 54, 32.]), (158, 142, 92), line)
        c = mix(c, (226, 214, 160), knot * .9)
        return c * (1 + .18 * noise(p, 2.2))[..., None]

    def cords(p):
        d = box(p, half, 3.2)
        near = np.minimum(np.abs(p[..., 0]), np.abs(p[..., 2] - .8))
        return np.maximum(np.hypot(d * .9 + .15, near) - .72, d - .6) * .9
    return [Part(body, mesh, (.05, 9.), place), Part(cords, mottled((206, 122, 76), .8, .14), (.12, 10.), place, .1)]


def plants(place, k):
    n = 4

    def leaves(p):
        p = p - np.array([0, 0, -.4])
        way = np.arctan2(p[..., 1], p[..., 0])
        sector = np.round(way / (2 * np.pi / n)) * 2 * np.pi / n
        c, s = np.cos(-sector), np.sin(-sector)
        q = np.stack([c * p[..., 0] - s * p[..., 1], s * p[..., 0] + c * p[..., 1], p[..., 2]], -1)
        return blade(q, k[6], k[7], k[8], k[9], lambda t: np.sin(np.pi * np.clip(.06 + .94 * t, 0, 1) ** .85) ** .8 + .05 - .05 * t, .32, .16)

    def green(p, m):
        _, t, s = leaves(p)
        c = mix((56, 106, 12), (156, 200, 66), t ** 1.3) * (1 + .10 * noise(p, 1.))[..., None]
        rib = step(np.cos(np.abs(s) * 11 + .5), .5, 1) * .16
        c = mix(c, (214, 240, 140), np.maximum(rib, step(-np.abs(s), -.13, -.05) * .65))
        return mix(c, (40, 78, 8), step(np.abs(s), .84, .99) * .5)

    def stem(p):
        return stick(p, (0, 0, -3.6), (0, 0, .6), .75, 1.25)
    return [Part(lambda p: leaves(p)[0], green, (.22, 12.), place, .25), Part(stem, (72, 104, 18), (.05, 9.), place)]


def stones(place, k):
    cuts = [((-.6, -.5, .62), 5.1), ((.72, -.5, .5), 5.4), ((.1, -.95, -.2), 5.0), ((-.95, .2, .1), 6.0), ((.9, .35, -.15), 5.9),
            ((.1, .8, .6), 5.0), ((-.4, .8, -.4), 5.3), ((.2, .1, 1), 5.0), ((0, -.2, -1), 4.7), ((-.5, -.75, -.42), 5.2), ((.55, -.7, -.45), 5.2)]

    def body(p):
        d = ellipsoid(p, (7.2, 6.2, 5.9))
        for way, far in cuts:
            way = np.asarray(way, float) / np.linalg.norm(way)
            d = smax(d, p @ way - far, .7)
        return (d + .22 * noise(p, 2.4) + .1 * noise(p, 1.)) * .85

    def rock(p, n):
        c = mix((150, 136, 118), (190, 174, 146), np.clip(.5 + .7 * noise(p, 1.8), 0, 1)) * (1 + .14 * noise(p, .6))[..., None]
        crack = np.abs(noise(p + 3, 3.4))
        c = mix(c, (92, 80, 68), step(-crack, -.05, -.01) * .6)
        return mix(c, (150, 150, 96), step(noise(p + 9, 2.8), .55, .9) * step(n[..., 2], .1, .6) * .4)
    return [Part(body, rock, (.08, 10.), place)]


def nest(place, k):
    lumps = np.random.default_rng(3).normal(size=(46, 3))
    lumps /= length(lumps)[:, None]

    def shell(p):
        """Papery lobes, each a cap that hangs over the one below."""
        q = p / 5.6
        far = np.stack([length((q - c * .8) * (1, 1, 1.25)) for c in lumps])
        order = np.sort(far, 0)
        return order[0], order[1] - order[0], far.argmin(0)

    def body(p):
        near, gap, _ = shell(p)
        d = ellipsoid(p, (5.4, 5.4, 5.5)) - 1. * step(-near, -.5, .1) + .55 * step(-gap, -.12, 0)
        hole = length(p - np.array([.4, -5.2, -2.4])) - 1.25
        return smax(d, -hole, .4) * .7

    def paper(p, n):
        near, gap, which = shell(p)
        tone = np.array([.78, 1.12, 1., .66, 1.22, .9, 1.06])[which % 7]
        c = mix((196, 142, 92), (252, 214, 156), np.clip(.5 + .5 * np.sin(near * 26 + noise(p, 2.) * 2), 0, 1) * .6 + .2) * tone[..., None]
        c = mix(c, (96, 64, 42), step(-gap, -.09, -.01) * .6)
        return mix(c, (26, 18, 14), step(-length(p - np.array([.4, -5.2, -2.4])), -1.8, -1.2))
    return [Part(body, paper, (.12, 12.), place, .1)]


# How the wasps fly round the nest, in the picture: middle, swing and phase across; the same upwards; turns in 16 frames.
WASPS = [(.9, 5.3, 2.21, -13.7, 2.8, 4.25, 1), (-1.8, 7.6, 5.9, -16, 3.6, 3.63, -1), (3, 3, 3.75, -20.5, -4.5, .34, 1),
         (.1, 4.4, 1.13, -16.5, 7.2, 1.8, 1), (-3.9, 4.2, 4.89, -18.6, 1.1, 1.36, 1)]


def wasps(i):
    parts = []
    for x, dx, ax, y, dy, ay, laps in WASPS:
        a = 2 * np.pi * i * laps / 16
        at = np.array([x + dx * np.cos(a + ax), 9.5 * np.cos(a + ax + np.pi / 2), 0])
        at[2] = (-(y + dy * np.cos(a + ay)) - S * at[1]) / C
        way = a + ax + np.pi / 2 * (3 if laps > 0 else 1)

        def place(p, at=at, way=way):
            return turn(p - at, -way)

        def body(p):
            return stick(p, (-.8, 0, 0), (.8, 0, 0), .78, .66)

        def coat(p, n):
            return np.where((np.sin(p[..., 0] * 4.4 + .6) > .25)[..., None], (70, 44, 10), (255, 214, 46))

        def wings(p):
            q = np.stack([p[..., 0] + .1, np.abs(p[..., 1]) - 1., p[..., 2] - .55], -1)
            return ellipsoid(q, (.38, .8, .14))
        parts += [Part(body, coat, (.3, 9.), place, .4, .65), Part(wings, (214, 186, 112), (.1, 6.), place, .5, .3)]
    return parts


def scroll(ribbon):
    def make(place, k):
        def body(p):
            r = np.hypot(p[..., 0], p[..., 2])
            d = np.maximum(r - 2.35 - .05 * np.abs(p[..., 1]) ** 1.2, np.abs(p[..., 1]) - 6.6)
            return smax(d, .85 - r - 9 * step(-np.abs(p[..., 1]), -5.8, -5.4), .2) * .9

        def paper(p, n):
            c = np.array([255, 243, 206.]) * (1 + .05 * noise(p, 1.6) + .04 * noise(p, .6))[..., None]
            r = np.hypot(p[..., 0], p[..., 2])
            curl = .5 + .5 * np.sin(r * 7.5 + np.arctan2(p[..., 2], p[..., 0]))
            c = np.where((np.abs(p[..., 1]) > 6.35)[..., None], mix((150, 112, 70), (248, 226, 176), curl), c)
            return mix(c, (206, 170, 118), step(np.abs(p[..., 1]), 5.2, 6.5) * .5)

        def band(p):
            r = np.hypot(p[..., 0], p[..., 2])
            ring = np.maximum(np.abs(r - 2.6) - .35, np.abs(p[..., 1]) - 1.55)
            knot = ellipsoid(p - np.array([-2.7, 0, .3]), (1.1, 1.5, 1.2))
            ends = [stick(p, (-2.8, s * .4, 0), (-5.2, s * 1.5, -1.2 - s * .3), .75, .6) for s in (1, -1)]
            more = [stick(p, (-5.2, s * 1.5, -1.2 - s * .3), (-7.4, s * 2.6, -1.5 + s * .5), .6, .8) for s in (1, -1)]
            return np.minimum.reduce([ring, smin(knot, np.minimum(*ends), .6), *more])
        return [Part(body, paper, (.1, 12.), place, .25), Part(band, mottled(ribbon, 1., .08), (.3, 14.), place, .15)]
    return make


def letter(place, k):
    """The parchment without its ribbon, half unrolled."""
    rolls = [(-1.3, .35, 2.15), (2.15, -.35, 1.5)]

    def body(p):
        d = [np.abs(np.hypot(p[..., 0] - x, p[..., 2] - z) - r * .72) - r * .28 for x, z, r in rolls]
        sheet = np.maximum(np.abs(p[..., 2] + 1.55) - .2, np.abs(p[..., 0] - .4) - 1.7)
        return np.maximum(np.minimum(np.minimum(*d), sheet), np.abs(p[..., 1]) - 6.2) * .9

    def paper(p, n):
        c = np.array([255, 243, 206.]) * (1 + .05 * noise(p, 1.6) + .04 * noise(p, .6))[..., None]
        end = np.abs(p[..., 1])
        curl = .5 + .5 * np.sin(9 * np.minimum(*[np.hypot(p[..., 0] - x, p[..., 2] - z) / r for x, z, r in rolls]))
        c = np.where((end > 5.98)[..., None], mix((156, 118, 76), (250, 228, 180), curl), c)
        return mix(c, (206, 170, 118), step(end, 4.9, 6.1) * .5)
    return [Part(body, paper, (.1, 12.), place, .2)]


# How large the parchment still is while it goes away.
GOING = [1, 1, .97, .92, .85, .78, .71, .64, .57, .5, .43, .36, .28, .18, 0, 0]


# ---- drawings on flat things: strokes of a broad pen, x to the right and y down

FIGURES = {
    '1': [[(2, 3.4), (5.6, .8)], [(5.6, .8), (5.6, 15.2)], [(2.6, 15.3), (8.6, 15.3)]],
    '2': [[(1.7, 4.4), (2.3, 1.9), (5, .7), (8, 2), (8.4, 4.8), (6.6, 8.4), (3.6, 12), (1.4, 15)], [(1.4, 15), (9.3, 15), (9.8, 12.6)]],
    '3': [[(1.8, 3), (3.8, .9), (6.8, 1), (8.2, 3.2), (7.1, 6), (4.2, 7.3)], [(4.2, 7.3), (7.4, 7.9), (9, 10.8), (7.8, 14), (4.6, 15.4), (1.4, 13.6)]],
    '4': [[(7, .7), (1, 10.8)], [(1, 10.8), (9.9, 10.8)], [(7, .7), (7, 15.3)], [(4.8, 15.3), (9.2, 15.3)]],
    '5': [[(8.8, 1), (3.3, 1)], [(3.3, 1), (2.7, 7.2)], [(2.7, 7.2), (5.6, 6.2), (8.5, 7.8), (9, 11), (7.2, 14.4), (4, 15.4), (1.2, 13.8)]],
    '£': [[(9, 3.1), (7.9, 1), (5.7, .8), (4, 2.8), (4, 7), (3.5, 10.8), (1.4, 13.6)], [(1.2, 13.7), (9.2, 13.7)], [(1.3, 7.3), (7.2, 7.3)]],
}
LION = [([(-3.2, 0), (0, .35), (3.8, .1)], 1.05), ([(-4.2, -1.1), (-3.6, -.6)], 1.55), ([(-5.6, -.7), (-4.5, -.8)], .7),
        ([(-3.2, .4), (-5, 1.5), (-6.3, .9)], .5), ([(-2.6, .6), (-2.9, 2.7), (-3.7, 2.8)], .5), ([(2.6, .6), (2., 2.7), (1.2, 2.8)], .5),
        ([(3.9, .4), (4.9, 1.6), (4.3, 2.8), (3.5, 2.8)], .55), ([(4.3, -.1), (6.4, -.4), (6.3, -2.2), (4.2, -2.2), (3.4, -2.9)], .42)]
DOTS = 12   # of a drawing, for one of the original's pixels


def curve(points, n=14):
    if len(points) < 3:
        return points
    p = np.array([points[0], *points, points[-1]], float)
    out = []
    for a, b, c, d in zip(p, p[1:], p[2:], p[3:]):
        for t in np.linspace(0, 1, n, endpoint=False):
            out.append(.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (3 * b - a - 3 * c + d) * t ** 3))
    return [*out, p[-1]]


class Drawing:
    """A flat shape: how far a point is from its edge, inside less than 0."""

    def __init__(self, half, strokes=(), outline=None):
        self.half = np.array(half, float)
        size = tuple(int(v) for v in 2 * self.half * DOTS)
        im = Image.new('L', size)
        draw = ImageDraw.Draw(im)
        if outline is not None:
            draw.polygon([tuple((np.array(p) + self.half) * DOTS) for p in outline], fill=255)
        for points, wide in strokes:
            points = [np.asarray(p, float) for p in curve(points)]
            for a, b in zip(points, points[1:]):
                for t in np.linspace(0, 1, 1 + int(np.hypot(*(b - a)) * 6)):
                    x, y = (a + (b - a) * t + self.half) * DOTS
                    r = wide * DOTS
                    draw.ellipse((x - r, y - r, x + r, y + r), fill=255)
        ink = np.asarray(im) > 127
        self.far = (distance_transform_edt(~ink) - distance_transform_edt(ink)) / DOTS

    def __call__(self, x, y):
        at = [(y + self.half[1]) * DOTS - .5, (x + self.half[0]) * DOTS - .5]
        d = map_coordinates(self.far, at, order=1, mode='nearest')
        out = np.maximum(np.abs(np.stack([x, y], -1)) - self.half, 0)
        return d + length(out)


def pen(figure, size, wide):
    """Upright strokes come out broader than level ones."""
    lines = FIGURES[figure]
    points = np.array([p for line in lines for p in line])
    mid = (points.min(0) + points.max(0)) / 2
    strokes = []
    for line in lines:
        line = [np.asarray(p, float) for p in curve(line)]
        for a, b in zip(line, line[1:]):
            way = np.abs(b - a) / max(np.hypot(*(b - a)), 1e-6)
            strokes.append(([a * size - mid * size, b * size - mid * size], wide * (.62 + .38 * way[1])))
    return Drawing((7.5, 10.5), strokes)


@cache
def arms():
    side = [(10, -13.2), (10, 5), (9.4, 8.4), (7.4, 10.8), (4.2, 12.6), (0, 13.6)]
    outline = [(-x, y) for x, y in side] + side[::-1]
    # The lowest lion has less room.
    lions = Drawing((9, 14), [([(x * long, y + at) for x, y in line], wide) for at, long in ((-7.2, 1.08), (-.4, 1.08), (6.3, .78)) for line, wide in LION])
    return Drawing((11, 14.5), outline=outline), lions


@cache
def figure(name, size, wide):
    return pen(name, size, wide)


def shield(number):
    def make(place, k):
        shape, lions = arms()
        digit = figure(number, 1.12, 1.15)
        r = k[6]

        def flat(p):
            """Along the bent plate, down it, and out of it towards the lions."""
            far = np.hypot(p[..., 0], p[..., 1] - r)
            return r * np.arctan2(p[..., 0], r - p[..., 1]) / k[7], -p[..., 2] / k[8], far - r

        def near(d, out):
            """Far from the plate it only counts how far."""
            return np.where(np.abs(out) > 3.5, np.abs(out) - 2, d)

        def rim(p):
            u, v, out = flat(p)
            d = shape(u, v)
            return near(smax(np.maximum(d, -(d + 1.35)), np.abs(out) - 1.25, .5), out) * .8

        def plate(p):
            u, v, out = flat(p)
            raised = .22 * step(-lions(u, v - .3), -.25, .3) * (out > 0) + .22 * step(-digit(-u, v + .4), -.2, .25) * (out < 0)
            return near(np.maximum(shape(u, v) + .9, np.abs(out) - .7 - raised), out) * .8

        def paint(p, n):
            u, v, out = flat(p)
            front = mix((226, 30, 14), (255, 218, 84), step(-lions(u, v - .3), -.12, .12))
            front = front * (1 + .06 * noise(p, 1.4))[..., None]
            back = mix((74, 94, 158), (30, 44, 76), step(v, -9, 11)) * (1 + .10 * noise(p, 1.6))[..., None]
            back = mix(back, (255, 248, 188), step(-digit(-u, v + .4), -.12, .12))
            return np.where((out > 0)[..., None], front, back)
        return [Part(plate, paint, (.62, 34.), place, .4, .5, GLINT), Part(rim, mottled((255, 214, 56), 1.2, .06), (.55, 12.), place, .4, .42)]
    return make


def pound(place, k):
    shape = figure('£', 1.05, 1.2)

    def body(p):
        d = shape(p[..., 0] - k[1] * p[..., 2], -p[..., 2])
        return smax(d, np.abs(p[..., 1]) - .85, .35) * .85
    return [Part(body, (255, 246, 178), (.2, 10.), place, .5, .85)]


def sack(at, r, tone, tilt=0.):
    """One of the ransom's bags, its middle in the picture at `at`, tied, with a red seal."""
    middle = np.array([at[0], 0, -at[1] / C])

    def place(p):
        return turn(p - middle, tilt, 1) / r

    def body(p):
        way = np.arctan2(p[..., 1], p[..., 0])
        d = smin(ellipsoid(p, (1, .92, .94)), stick(p, (0, 0, .6), (0, 0, 1.15), .52, .34), .5)
        frill = np.maximum(np.hypot(p[..., 0], p[..., 1]) - .3 - .75 * np.clip(p[..., 2] - 1.15, 0, 1), np.abs(p[..., 2] - 1.36) - .26) * .7
        return smin(d + .03 * np.cos(way * 9) * step(p[..., 2], -.2, .9), frill, .08) * r * .85

    def cloth(p, n):
        c = np.asarray(tone, float) * (1 + .12 * noise(p, .36) + .08 * noise(p, .14))[..., None]
        return mix(c, (58, 34, 18), step(-np.abs(p[..., 2] - 1.16), -.17, -.06))

    def seal(p):
        q = p - np.array([-.3, -.82, .16])
        return ellipsoid(q, (.3, .22, .33)) * r
    return [Part(body, cloth, (.12, 12.), place, .3, .2), Part(seal, (244, 30, 30), (.4, 12.), place, .3, .4)]


def chest(at):
    middle, half = np.array([at[0], 0, -at[1] / C]), np.array([12.2, 6.6, 4.6])

    def place(p):
        return turn(p - middle, -np.radians(CHEST))

    def box_(p):
        return box(p, half, .4)

    def bands(p):
        q = np.abs(p) - half
        edge = np.sort(q, -1)[..., 1]                       # along every edge
        across = np.abs(np.abs(p[..., 0]) - 4.1) - .75       # and twice round the chest
        lid = np.abs(p[..., 2] - 1.9) - .4
        return np.maximum(box(p, half + .35, .3), np.minimum(np.minimum(-edge - 1.25, across), lid)) * .9

    def wood(p, n):
        side = np.abs(n).argmax(-1)
        plank = np.where(side == 2, p[..., 1], p[..., 2])
        c = mix((150, 82, 44), (112, 58, 30), .5 + .6 * noise(p, (3.2, .8, .5)))
        return mix(c, (46, 24, 14), step(np.cos(plank * 2 * np.pi / 2.7), .8, .97) * .7)

    def seal(p):
        return ellipsoid(p - np.array([0, -half[1] - .4, .9]), (1.25, .6, 1.25))
    return [Part(box_, wood, (.06, 10.), place), Part(bands, mottled((228, 176, 52), 1., .12), (.45, 12.), place, .1),
            Part(seal, (226, 24, 24), (.4, 12.), place, .2, .15)]


CHEST = 47


def cushion(colour, at):
    middle, h = np.array([at[0], 0, -at[1] / C]), 8.6

    def place(p):
        return turn(p - middle, -np.pi / 4)

    def flat(p):
        x, y = np.abs(p[..., 0]), np.abs(p[..., 1])
        # Drawn in between the corners.
        a, b = h - 1.1 * (1 - (y / h) ** 2), h - 1.1 * (1 - (x / h) ** 2)
        return x, y, 1 - (x / np.maximum(a, 1)) ** 2, 1 - (y / np.maximum(b, 1)) ** 2

    def body(p):
        x, y, u, v = flat(p)
        rise = np.sqrt(np.clip(u, 0, 1) * np.clip(v, 0, 1) + .002)
        d = np.abs(p[..., 2]) - np.where(p[..., 2] > 0, 5.2, 1.8) * rise
        return np.maximum(d * .5, np.maximum(x, y) - h)

    def piping(p):
        x, y, u, v = flat(p)
        d = np.maximum(np.hypot(np.minimum(u, v) * 4.2, p[..., 2]) - .8, np.maximum(x, y) - h)
        q = np.stack([x, y, p[..., 2]], -1)
        return np.minimum(d * .6, stick(q, (h - .5, h - .5, 0), (h + 1.5, h + 1.5, -1.3), .55, .95))

    def velvet(p, n):
        c = np.asarray(colour, float) * (1 + .16 * noise(p, 1.6) + .1 * noise(p, .6))[..., None]
        return c * (1 + .35 * np.clip(-n[..., 2:] + .75, 0, 1))
    return [Part(body, velvet, (.1, 6.), place, .1), Part(piping, mottled((255, 228, 140), .7, .14), (.3, 10.), place, .3, .25)]


def ampulla(place, k):
    def glass(p):
        return smin(ellipsoid(p, (4.4, 4.4, 4.5)), stick(p, (0, 0, 2.5), (0, 0, 9), 2.6, .95), 2.)

    def paint(p, n):
        c = mix((222, 182, 78), (244, 208, 190), step(p[..., 2], -.8, .4))
        return mix(c, (172, 130, 168), step(p[..., 2], 4.6, 6.4))

    def cork(p):
        return np.minimum(stick(p, (0, 0, 9), (0, 0, 10.6), 1.2, 1.), np.hypot(np.hypot(p[..., 0], p[..., 1]) - 1.3, p[..., 2] - 6.6) - .45)
    return [Part(glass, paint, (.95, 30.), place, .2, .08), Part(cork, (222, 176, 88), (.4, 12.), place)]


def flipped(place):
    down = lambda p: place(p) * (1, 1, -1)
    down.size = place.size
    return down


def silver_arrow(place, k):
    """It points down."""
    place = flipped(place)

    def shaft(p):
        return stick(p, (0, 0, -7), (0, 0, 5.5), .55)

    def head(p):
        t = np.clip((8.6 - p[..., 2]) / 4.2, 0, 1)
        return np.maximum(np.maximum(np.abs(p[..., 0]) - 1.9 * t - .1, np.abs(p[..., 1]) - .8 * t - .1) * .75, np.maximum(4.4 - p[..., 2], p[..., 2] - 8.6))

    def feathers(p):
        fins = np.minimum(np.maximum(np.abs(p[..., 0]) - 1.8, np.abs(p[..., 1]) - .24), np.maximum(np.abs(p[..., 1]) - 1.8, np.abs(p[..., 0]) - .24))
        return np.maximum(fins, np.abs(p[..., 2] + 6 - .5 * np.maximum(np.abs(p[..., 0]), np.abs(p[..., 1]))) - 2.) * .8
    return [Part(shaft, (214, 214, 222), (.7, 14.), place, .2, .1), Part(head, (236, 236, 244), (.8, 14.), place, .2, .15),
            Part(feathers, (250, 250, 252), (.2, 9.), place, .4, .2)]


def book(place, k):
    half = np.array([5., 1.9, 6.4])

    def cover(p):
        q = np.abs(p)
        boards = np.maximum(box(p, half, .4), -(q[..., 1] - 1.25))
        spine = np.maximum(box(p, half, .4), p[..., 0] + half[0] - .7)
        return np.minimum(boards, spine)

    def leather_(p, n):
        c = np.array([186, 44, 22.]) * (1 + .14 * noise(p, 1.3) + .1 * noise(p, .5))[..., None]
        q = half - np.abs(p)
        frame = np.minimum(q[..., 0], q[..., 2])
        c = mix(c, (232, 160, 50), step(-np.abs(frame - 1.5), -.35, -.15) * .7)
        c = mix(c, (255, 214, 40), step(-(q[..., 0] + q[..., 2]), -2.6, -2.2) * (p[..., 0] > 0))
        rib = step(np.cos(p[..., 2] * 2.4), .75, .95) * (p[..., 0] < -half[0] + .5)
        return mix(c, (212, 140, 50), rib * .6)

    def pages(p):
        return box(p - np.array([-.1, 0, 0]), half - np.array([.6, .5, .6]))

    def leaves(p, n):
        return np.array([244, 226, 180.]) * (1 - .12 * step(np.sin(p[..., 1] * 12), .2, .9))[..., None]

    def mark(p):
        return np.minimum(stick(p, (-1.5, -.2, -5.5), (-2., -.8, -8), .5), stick(p, (-2, -.8, -8), (-1.3, -.6, -9.6), .5, .65))
    return [Part(cover, leather_, (.2, 14.), place, .1), Part(pages, leaves, (0, 9.), place, .3), Part(mark, (226, 26, 22), (.2, 9.), place, .2)]


def crown(place, k):
    def ring(p):
        way = np.arctan2(p[..., 1], p[..., 0])
        r = np.hypot(p[..., 0], p[..., 1])
        wide = 3.9 + .16 * np.maximum(p[..., 2] + 2, 0)
        band = np.maximum(np.abs(r - wide) - .5, np.abs(p[..., 2] + 1.4) - 2.)
        a = (way + np.pi / 5) % (2 * np.pi / 5) - np.pi / 5
        side, up = a * wide, p[..., 2]
        tine = np.maximum(np.abs(side) - np.clip(.55 + .9 * np.abs(np.sin((up - .2) * 1.15)) - .25 * np.maximum(up - 2.2, 0), .05, 9), np.abs(up - 2.2) - 2.7)
        beads = np.sqrt(side ** 2 + (r - wide) ** 2 + (up - 5.) ** 2) - .7
        edge = np.minimum(np.hypot(r - wide, up + 3.2) - .75, np.hypot(r - wide, up - .5) - .65)
        return np.minimum.reduce([smin(band, np.maximum(tine, np.abs(r - wide) - .45), .4), beads, edge]) * .7

    def metal(p, n):
        way = np.arctan2(p[..., 1], p[..., 0])
        a = (way + np.pi / 5) % (2 * np.pi / 5) - np.pi / 5
        gem = np.hypot(a * 4, p[..., 2] + 1.4)
        return mix(mix((255, 222, 110), (222, 170, 62), .5 + .5 * noise(p, 1.)), (206, 40, 30), step(-gem, -1., -.75))
    return [Part(ring, metal, (.8, 16.), place, .2, .1), Part(lambda p: ellipsoid(p, (3.6, 3.6, 3.4)), (214, 164, 62), (.5, 8.), place, .3, .15)]


def sceptre(place, k):
    def rod(p):
        d = stick(p, (0, 0, -10), (0, 0, 7), .62, .85)
        for z, r in ((-9.8, 1.1), (-3, 1.05), (3, 1.2), (7.4, 1.6)):
            d = smin(d, ellipsoid(p - np.array([0, 0, z]), (r, r, .7)), .4)
        r, way = np.hypot(p[..., 0], p[..., 1]), np.arctan2(p[..., 1], p[..., 0])
        claw = np.maximum(np.hypot(r - 1.9 * np.sin(np.clip((p[..., 2] - 7) / 5.2, 0, 1) * np.pi * .75) - .2, 0) - .45,
                          np.maximum(np.abs(np.sin(way * 2)) * r - .8, np.abs(p[..., 2] - 9.4) - 2.4)) * .7
        return np.minimum(d, claw)

    def gem(p):
        q = p - np.array([0, 0, 10.4])
        return (np.abs(q) * (1, 1, .9)).sum(-1) * .62 - 1.75
    return [Part(rod, (240, 194, 92), (.7, 14.), place, .2, .08), Part(gem, (120, 206, 250), (.9, 9.), place, .3, .3)]


def spoon(place, k):
    def body(p):
        bowl = ellipsoid(p - np.array([0, 0, -4.6]), (2.5, 1.1, 3.4))
        return smin(bowl, stick(p, (0, 0, -2), (0, .2, 7), .6, .7), .8)

    def tip(p):
        return ellipsoid(p - np.array([0, .2, 7.6]), (.95, .95, 1.2))
    return [Part(body, (244, 238, 230), (.7, 16.), place, .2, .12), Part(tip, (208, 120, 108), (.5, 12.), place, .1, .1)]


def stamp(place, k):
    def grip(p):
        d = smin(ellipsoid(p - np.array([0, 0, 5]), (2.7, 2.7, 2.4)), stick(p, (0, 0, 4), (0, 0, -2), 1.1, 1.6), 1.6)
        return d

    def wood(p, n):
        return mix((156, 88, 56), (96, 48, 28), np.clip(.4 + .6 * noise(p, (.6, .6, 3.)), 0, 1))

    def seal(p):
        return np.minimum(disc(p - np.array([0, 0, -3.6]), 2.9, .95, .3), disc(p - np.array([0, 0, -2.4]), 1.9, .6, .2))
    return [Part(grip, wood, (.6, 22.), place), Part(seal, (214, 210, 210), (.8, 14.), place, .2, .08)]


def sword(place, k):
    def sheath(p):
        q = p * (1, 1.6, 1)
        return stick(q, (0, 0, -15.5), (0, 0, 3), .95, 1.5) * .6

    def hide(p, n):
        stud = np.hypot((p[..., 2] % 3.) - 1.5, p[..., 0]) - .55
        c = mix((44, 38, 40), (24, 20, 22), .5 + .5 * noise(p, 1.2))
        c = mix(c, (246, 246, 248), step(-stud, -.12, .12))
        return np.where((p[..., 2] < -13.4)[..., None], (190, 190, 198), c)

    def hilt(p):
        guard = np.minimum(stick(p, (-3.6, 0, 4.6), (3.6, 0, 4.6), .7), np.minimum(*[length(p - np.array([s * 3.9, 0, 4.5])) - 1. for s in (1, -1)]))
        grip = stick(p, (0, 0, 4.4), (0, 0, 10), .75, .65)
        return np.minimum.reduce([smin(guard, ellipsoid(p - np.array([0, 0, 4.4]), (1.9, 1.2, 1.5)), .5), grip, length(p - np.array([0, 0, 11.2])) - 1.35])
    return [Part(sheath, hide, (.45, 18.), place), Part(hilt, (206, 206, 214), (.85, 14.), place, .15, .08)]


def target(i):
    """A painted straw target that sways a little, facing the viewer, over a green mark that does not."""
    a = 2 * np.pi * i / 20
    tip, side = np.radians(27 + 2.5 * np.sin(a)), np.radians(4 - 7 * np.cos(a))
    middle = -(16.7 - 40) * UP + np.array([-.1 - .35 * np.cos(a), 0, 0])

    def place(p):
        return turn(turn(p - middle, -side), -np.pi / 2 + tip, 0)

    # Where arrows have been.
    holes = [(3.1, -6.2), (-7.4, 3.), (5.6, 8.), (-2.2, 1.6), (9.8, -1.5), (-4.8, -9.6), (1.4, 4.6)]

    def polar(p):
        return np.hypot(p[..., 0] / 1.05, p[..., 1] / 1.02), np.arctan2(p[..., 1], p[..., 0])

    def pierced(p, wide):
        return sum(np.exp(-((p[..., 0] - x) ** 2 + (p[..., 1] - y) ** 2) / wide) for x, y in holes)

    def coil(r, way):
        return np.cos((r / 2.05 + way / (2 * np.pi)) * 2 * np.pi)

    def body(p):
        r, way = polar(p)
        rough = .025 * coil(r, way) + .06 * noise(p, .8) - .35 * pierced(p, .35)
        edge = 16.3 + .18 * noise(np.stack([way * 8, way * 0, way * 0], -1), .7)
        return (disc(p / np.array([1.05, 1.02, 1]), edge, 1.6, .9) - rough * (r < 15.6)) * .8

    def paint(p, n):
        r, way = polar(p)
        wavy = r + .28 * noise(p, 2.) + .13 * noise(p, .7)
        red = step(wavy, 3.8, 4.25) * step(-wavy, -8.1, -7.7) + step(wavy, 11.5, 11.95) * step(-wavy, -15.3, -14.9)
        straw = noise(np.stack([way * r * .35, r * 3., r * 0], -1), .8)
        groove = step(-coil(r, way), .35, 1.)
        c = mix((244, 208, 130), (232, 72, 36), red)
        # The paint has rubbed off in places and shows the straw; the lower half is dirty.
        c = mix(c, (206, 164, 96), step(.9 * noise(p + 4, 2.6) + .5 * straw + .25 * (1 - groove), .75, 1.25) * red * .75)
        c = c * (.96 + .08 * straw + .09 * noise(p, 3.4) - .06 * groove + .12 * step(noise(p * (1, .5, 1) + 20, 2.2), -.6, 1.2))[..., None]
        c = mix(c, (112, 82, 46), step(noise(p + 9, 3.6) - .045 * p[..., 1], .55, 1.6) * .28)
        c = mix(c, (48, 28, 16), np.clip(pierced(p, .16), 0, 1) * .85) * (.93 + .014 * p[..., 1])[..., None]
        return mix(c, (92, 56, 30), step(r, 15.7, 16.2) * .8)
    return [Part(body, paint, (.10, 8.), place, .2, 0.)]


def mark():
    middle = -(36.6 - 40) * UP

    def flat(p):
        q = p - middle
        return q[..., 0] - .1, -(q @ UP), q @ INTO

    def body(p):
        x, y, z = flat(p)
        return np.maximum(np.maximum((np.abs(x) + y * 1.05 - 3.5) * .7, -y - 2.9), np.abs(z) - 1)

    def green(p, n):
        x, y, _ = flat(p)
        return np.where((y < -1.7)[..., None], (10, 118, 48), mix((66, 255, 146), (24, 226, 100), step(x, -3, 3)))
    return [Part(body, green, (0, 9.), glow=1.)]



BAGS = {
    'ransom1': [((1.3, -2.3), 3.4, (184, 116, 58))],
    'ransom2': [((-3.6, -2.8), 3., (176, 116, 56)), ((2.2, -2.9), 3.2, (160, 98, 48))],
    'ransom3': [((-.7, -2.4), 4.5, (206, 156, 84), -.12)],
    'ransom4': [((-1.2, -2.4), 5.4, (216, 168, 96))],
}
# File, group in it, its model, and where it stands (see `put`), by hand and then fitted to the originals.
THINGS = {
    'ale': ('BONUS_Ale', 0, ale, (-.877, -.168, 10.089, .952, .225, -.094)),
    'apples': ('BONUS_Apples', 0, apples, (-2.454, -.043, 9.146, 1.029, .099, -.084)),
    'arrows': ('BONUS_Arrows', 0, arrows, (-2.435, .377, 11.713, 1.097, -.043, .285)),
    'clover': ('BONUS_FourLeavedClover', 0, clover, (-2.385, .585, 12.449, .948, 0, -3.2, 1.796)),
    'meat': ('BONUS_LegOfLamb', 0, meat, (-.84, .1, 8.7, .86, 0, 0)),
    'purse': ('BONUS_MoneyBag', 0, purse, (-1.383, .045, 8.33, .935, -.192, .394)),
    'net': ('BONUS_Nets', 0, net, (-.813, 1.239, 9.746, 1.087, -.168, -.102)),
    'plants': ('BONUS_Plants', 0, plants, (.785, 0, 5.6, 1., 0, 0, 20., 4., 1.02, .75)),
    'stones': ('BONUS_Stones', 0, stones, (.413, .359, 9.078, 1.087, .401, -.317)),
    'wasps': ('BONUS_WaspsNest', 0, nest, (-.5, 0., 11.29, 1.22, -.1, 0)),
    'scroll1': ('BONUS_parchment', 0, scroll((226, 34, 24)), (.406, -.024, 8.824, .988, .045, -.026)),
    'scroll2': ('BONUS_parchment', 16, scroll((44, 108, 226)), (.406, -.024, 8.824, .988, .045, -.026)),
    'scroll3': ('BONUS_parchment', 32, letter, (.825, .013, 9.6, .961, .3, -.166)),
    'scroll4': ('BONUS_parchment', 48, letter, (.825, .013, 9.6, .961, .3, -.166)),
    **{f'ransom{n}': ('BONUS_GoldBagsRansom', 16 * (n - 1), pound, (-2.358, .128, 22.62, .972, .1, -.05)) for n in range(1, 6)},
    'shield1': ('BONUS_Shield', 0, shield('1'), (-.45, 0., 29.93, 1.056, 0, -1.69, 17.4, 1.034, .985)),
    **{f'shield{n}': ('BONUS_Shield', 0, shield(str(n)), (-.45, 0., 29.93, 1.056, 0, -1.69, 17.4, 1.034, .985)) for n in range(2, 6)},
    'target': ('TG_BowTarget', 0, None, ()),
    'ampulla': ('RELIC_Ampulla', 0, ampulla, (0, .02, 9.536, 1.06, .013, -.3), (120, 146, 172)),
    'arrow': ('RELIC_Arrow', 0, silver_arrow, (-.447, 1.232, 9.692, .972, -.055, .659), (138, 82, 138)),
    'book': ('RELIC_Book', 0, book, (-.854, 1.136, 13.06, 1.197, -.476, .311), (100, 138, 86)),
    'crown': ('RELIC_Crown', 0, crown, (.064, .15, 11.51, 1.06, .014, -.322), (232, 14, 10)),
    'sceptre': ('RELIC_Sceptre', 0, sceptre, (-2.006, .351, 15.09, 1.111, -.4, -.406), (138, 82, 138)),
    'spoon': ('RELIC_Spoon', 0, spoon, (-3.861, .438, 10.388, 1.082, .045, -.347), (34, 40, 158)),
    'stamp': ('RELIC_Stamp', 0, stamp, (-.158, .924, 11.78, 1.027, -.053, -1.075), (98, 134, 12)),
    'sword': ('RELIC_Sword', 0, sword, (.006, .592, 18.559, 1.07, -.3, -.706), (232, 14, 10)),
}
# How much wider than the thing its shadow is.
SPREAD = {'stones': 1.5, 'net': 1.2, 'apples': 1.2, 'wasps': 1.2}


def frames(name):
    """Bank frame and corner of each picture, from the point the thing stands on."""
    file, group = THINGS[name][:2]
    obj = read_rhs(next(DATA_DIR.rglob(f'{file}.rhs')))[0]
    ax, ay = obj['anchor']
    of = lambda g: [(f[0], f[2] - ax, f[3] - ay) for f in obj['groups'][g]['frames']]
    if name == 'target':
        return of(0)
    if name[:6] == 'shield' and name != 'shield1':
        # Only the frames that show the number; in the place of number 1's.
        n = int(name[6:])
        return [(58953 + 15 * (n - 2) + j, *f[1:]) for j, f in enumerate(of(0)[7:22])]
    return of(group)


def scene(name, i, k=None):
    """The thing in its frame `i`, and what stands still with it."""
    file, _, make, own = THINGS[name][:4]
    k = own if k is None else k
    if name == 'target':
        return target(i % 20), mark()
    if name[:6] == 'shield':
        return make(put(k, -(i + (7 if name != 'shield1' else 0)) * np.pi / 16), k), []
    a = i * np.pi / 8
    if name[:6] == 'ransom':
        still = chest((.5, -4.5)) if name == 'ransom5' else [q for b in BAGS[name] for q in sack(*b)]
        return make(put((k[0], 0, *k[2:]), a), k), still
    if file[:5] == 'RELIC':
        return make(put(k, a), k), cushion(THINGS[name][4], (-.3, -.9))
    if name == 'clover':
        k = (*k[:7], a)
    if name == 'scroll4':
        k = (*k[:3], k[3] * max(GOING[i], .01), *k[4:])
        return make(put(k, a), k) if GOING[i] else [], gold(i)
    return make(put(k, a), k) + (wasps(i) if name == 'wasps' else []), gold(i)


def one(job):
    name, i, box_, fine = job
    thing, still = scene(name, i)
    rgba, which = picture(thing + still, box_, fine)
    wide = SPREAD.get(name, 1)
    below = [Part(lambda p, q=q: q.at(p / (wide, wide, 1)), 0) for q in thing] + still
    return rgba, which[..., :len(thing)].sum(2), shadow(below, box_, 2) if name != 'target' else rgba[..., 3] * 0


def finish(rgba):
    """Straight colours, a little crisper: at the original's size four pixels become one."""
    a = rgba[..., 3:]
    near = g(a, (.9, .9, 0))
    around = np.dstack([g(rgba[..., c], .9) for c in range(3)]) / np.maximum(near, .02)
    c = rgba[..., :3] / np.maximum(a, .02)
    c = c + .55 * np.clip(a * 1.5 - .5, 0, 1) * (c - around)
    out = np.dstack([np.clip(c, 0, 255), a * 255])
    return np.where(a < .01, 0, out + .5).astype('uint8')


def main():
    out, bank = Path(sys.argv[1]), SpriteBank()
    jobs, sizes = [], {}
    for name in sys.argv[2:] or THINGS:
        named = frames(name)
        # Some are played backwards, and the ransom's last frame is its first.
        order = sorted(range(len(named)), key=lambda i: named[i][0])
        boxes = [(*named[i][1:], *bank.frames[named[i][0]][:2]) for i in order]
        sizes[name] = [b[2:] for b in boxes]
        jobs += [(name, i, b, FINE) for i, b in zip(order, boxes)]
    with Pool() as pool:
        pictures = iter(pool.map(one, jobs, chunksize=1))
    for name, size in sizes.items():
        w, h = (2 * max(s[c] for s in size) + 4 for c in (0, 1))
        rows = -(-len(size) // 8)
        sheet = np.zeros((2 * rows * h, 8 * w, 4), 'uint8')
        for j, _ in enumerate(size):
            rgba, _, dark = next(pictures)
            y, x = j // 8 * h, j % 8 * w
            sheet[y:y + rgba.shape[0], x:x + rgba.shape[1]] = finish(rgba)
            sheet[y + rows * h:y + rows * h + rgba.shape[0], x:x + rgba.shape[1], 3] = dark * 255 + .5
        Image.fromarray(sheet).save(out / f'{name}.png', optimize=True)


if __name__ == '__main__':
    main()
