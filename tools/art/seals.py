"""The wax seals of the interface, drawn anew: a relief under a lamp, in the colours of the original (used by make_ui.py)."""
import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import distance_transform_edt as distance, gaussian_filter as g, gaussian_filter1d

K = 8   # samples per original pixel; the picture gets 2 x 2 pixels for one
LAMP = np.array([.50, -.62, .60])
FILL = np.array([-.75, .35, .55])

# Edge of the wax, in original pixels.
BLOBS = {
    'green': [(3, 13), (5, 7), (11, 3.5), (20, 1.7), (30, 2.2), (36, 6), (38.5, 12), (39, 22), (37, 31), (30, 36.5), (21, 40), (13, 40), (6.5, 35), (3.2, 26)],
    'red': [(3, 13), (8, 5), (15, 2.5), (24, 1.5), (33, 2.7), (37, 8), (38.2, 18), (37, 26), (32, 32.5), (24, 38.5), (15, 39.5), (7, 35), (2.2, 28), (2, 20)],
    'gold': [(3.5, 16), (8, 6.5), (16, 3.2), (24, 1.8), (33, 2.4), (38.5, 9), (40.5, 18), (39, 28), (33.5, 35), (26, 41), (16, 42), (6.5, 37), (2, 29), (1.8, 22)],
    'coin': [(20.5 + 17.9 * np.cos(a), 20.3 + 17.9 * np.sin(a)) for a in np.arange(24) * np.pi / 12],
}


def curve(p, n=40):
    """Through the points `p` (Catmull-Rom)."""
    p = np.array([p[0], *p, p[-1]], float)
    t = np.linspace(0, 1, n)[:, None]
    return np.concatenate([.5 * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t ** 2 + (3 * b - a - 3 * c + d) * t ** 3)
                           for a, b, c, d in zip(p, p[1:], p[2:], p[3:])])


def polygon(size, points):
    im = Image.new('L', size)
    ImageDraw.Draw(im).polygon([(x * K, y * K) for x, y in points], fill=1)
    return np.array(im, bool)


def ridge(shape, points, widths):
    """Height of a stroke along `points`, as wide as `widths` says along it."""
    c = curve(points)
    w = np.interp(np.linspace(0, 1, len(c)), np.linspace(0, 1, len(widths)), widths)
    y, x = np.mgrid[:shape[0], :shape[1]] / K
    h = np.zeros(shape)
    for (cx, cy), r in zip(c, w):
        h = np.maximum(h, r * np.sqrt(np.clip(1 - ((x - cx) ** 2 + (y - cy) ** 2) / r ** 2, 0, 1)))
    return h


def plate(shape, points):
    return np.minimum(distance(polygon(shape[::-1], points)) / K, .9) * 1.3


def mark(name, shape, dx, dy):
    at = lambda *p: [(x + dx, y + dy) for x, y in p]
    if name == 'check':
        return np.maximum.reduce([
            ridge(shape, at((12, 11), (11, 17), (12.5, 24), (16, 28.3), (21, 30.5)), [.8, 1.4, 1.7, 1.8, 1.4]),
            ridge(shape, at((20.8, 34), (21, 30), (25, 20.5), (30, 9.5)), [.3, 1.7, 1.9, 2.1, 1.3])])
    if name == 'cross':
        return np.maximum.reduce([
            ridge(shape, at((17, 7.5), (19, 13.5), (20.5, 21), (22.5, 27.5), (27, 33)), [.9, 1.8, 2.0, 1.8, 1.1]),
            ridge(shape, at((8.5, 29), (14.5, 26), (20, 20), (25, 13.5), (31, 11)), [.9, 1.8, 2.0, 1.8, 1.1])])
    if name == 'folder':
        back = plate(shape, at((11, 13), (16.5, 13), (17.5, 15), (30, 15), (30, 17), (18.5, 17), (12.5, 29.5), (11, 29.5)))
        return np.maximum(back * .7, plate(shape, at((18.7, 18), (35.5, 18), (30, 29.8), (13, 29.8))))
    if name == 'rewind':
        return np.maximum.reduce([plate(shape, at((11.5, 13.5), (14, 13.5), (14, 29.5), (11.5, 29.5))),
                                  plate(shape, at((14.4, 21.5), (21.5, 13.5), (21.5, 29.5))),
                                  plate(shape, at((23, 21.5), (31, 14), (31, 29.5)))])
    return np.zeros(shape)


def ramp(old, wax):
    """The wax's colours in the original from dark to light: 64 steps, and the shine."""
    px = old[..., :3][wax].astype(float)
    px = px[np.argsort(px @ (.3, .55, .15), kind='stable')]
    rows = np.stack([c.mean(0) for c in np.array_split(px[len(px) // 50:], 64)])
    # The lightest are highlights, which are laid on apart.
    body = gaussian_filter1d(rows[:56], 3, axis=0, mode='nearest')
    return body, px[-len(px) // 40:].mean(0)


def seal(old, blob, sign, dy=0.):
    """RGBA at twice the size of `old`, the original picture (RGBA)."""
    H, W = old.shape[:2]
    shape = (H * K, W * K)
    edge = curve(BLOBS[blob] + BLOBS[blob][:3], 24)[24:-24]
    out = edge - edge.mean(0)
    r = np.hypot(*out.T)[:, None]
    edge = edge.mean(0) + out * (.45 + .55 * r.mean() / r)
    wax = polygon(shape[::-1], edge)
    wax = g(wax.astype(float), .6 * K) > .5
    d = distance(wax) / K
    rng = np.random.default_rng(7)
    grain = g(rng.standard_normal(shape), 1.15 * K)
    wave = g(rng.standard_normal(shape), 3.2 * K)
    grain, wave = grain / grain.std(), wave / wave.std()
    broad = 6.2 if blob != 'coin' else 5.
    # The rim swells round a dish.
    rim = 3.1 * np.sqrt(np.clip(1 - ((d - .46 * broad) / (.56 * broad)) ** 2, 0, 1)) * (1 + .05 * wave)
    dish = .7 + .16 * grain + .12 * wave
    h = np.maximum(rim, np.where(d > .5 * broad, dish, 0))
    m = mark(sign, shape, 0, dy)
    h = np.maximum(h, np.where(m > 0, dish * .5 + .35 + 1.25 * m, 0))
    h = g(h, .22 * K)
    gy, gx = np.gradient(h * K)
    n = np.dstack([-gx, -gy, np.full(shape, 1.15)])
    n /= np.linalg.norm(n, axis=2, keepdims=True)
    lamp, fill = LAMP / np.linalg.norm(LAMP), FILL / np.linalg.norm(FILL)
    hollow = np.clip((g(h, 1.4 * K) - h) * .5, 0, .5)
    # The mark and the rim stand out of a dark dish, as in the original, or they are lost at its size.
    raised = np.maximum(g((m > .25).astype(float), .25 * K), np.clip((broad * .95 - d) / 1.5, 0, 1) * .75)
    light = .16 + .72 * np.clip(n @ lamp, 0, 1) + .16 * np.clip(n @ fill, 0, 1) + .42 * raised - .30 - hollow
    halves = [v + (0, 0, 1) for v in (lamp, fill)]
    shine = [np.clip(n @ (v / np.linalg.norm(v)), 0, 1) ** p for v, p in zip(halves, (38, 60))]
    small = old[..., :3] @ np.array([.3, .55, .15])
    inside = wax.reshape(H, K, W, K).mean((1, 3)) > .99
    body, gloss = ramp(old, inside)
    steps = np.linspace(0, 1, len(body))
    # As bright as the original on the whole.
    wanted = small[inside].mean()
    tone = lambda lift: np.stack([np.interp(np.clip(light + lift, 0, 1), steps, body[:, c]) for c in range(3)], 2)
    s = np.clip((1.7 * shine[0] + 1.2 * shine[1]) * (.25 + .75 * np.clip(raised, 0, 1)) + .22 * g((m > .25).astype(float), .25 * K), 0, 1)[..., None]
    low, high = -.5, .5
    for _ in range(12):
        mid = (low + high) / 2
        rgb = tone(mid) * (1 - s) + gloss * s
        low, high = (mid, high) if (rgb @ (.3, .55, .15))[wax].mean() < wanted else (low, mid)
    # A dark line where the wax ends, and its shadow on the paper.
    line = np.clip(1 - d / .55, 0, 1)[..., None] * .6
    rgb = rgb * (1 - line)
    a = wax.astype(float)
    under = np.zeros(shape)
    if blob == 'coin':
        y, x = np.mgrid[:shape[0], :shape[1]] / K
        r = np.hypot(x - 20.5, y - 20.3)
        ring = (r > 17.9) & (r < 19.6)
        t = np.clip(.86 + .2 * ((x - 20.5) * .5 - (y - 20.3) * .6) / 14, 0, 1)[..., None] * (1 - .35 * np.abs(r - 18.75) / .85)[..., None]
        rgb = np.where(ring[..., None], np.array([250, 236, 160]) * t, rgb)
        a = (r < 19.6).astype(float)
        under = np.clip((20.4 - r) * 2, 0, 1) * .75
    else:
        under = np.clip(np.roll(g(a, 1. * K), (int(1.1 * K), int(-.2 * K)), (0, 1)) * .62, 0, 1)
    out = np.dstack([rgb * a[..., None], a + (1 - a) * under])
    k = K // 2
    out = out.reshape(2 * H, k, 2 * W, k, 4).mean((1, 3))
    out[..., :3] /= np.maximum(out[..., 3:], 1e-6)
    out[..., 3] *= 255
    return out.clip(0, 255)
