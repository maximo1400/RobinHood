"""What lies on the campaign map: the armies' arrows freed of the old map, the shields and the crossroads' arrows drawn
anew. Used by make_ui.py (group `campaign`)."""
import numpy as np
from scipy.ndimage import binary_closing, distance_transform_edt, gaussian_filter as g, label
from scipy.spatial import cKDTree
from pickups import arms

FINE = 6    # Samples along a side of a new pixel.
MAP = 0x7b
PALE, GOLD = (255, 234, 122), (252, 206, 44)
# The armies: where the picture lies on the map; its arrows (tail, bend, tip), their width and colour; the men's places
# (left, top, right, foot) and the colour of the old arrow under them.
ARMIES = {
    0xe3: ((144, 173), [(((158, 350), (275, 425), (411, 400)), 23, PALE), (((524, 186), (590, 262), (492, 366)), 22, PALE)],
           [((248, 346, 330, 416), PALE), ((511, 256, 564, 350), PALE)]),
    0xe4: ((493, 159), [(((512, 362), (576, 278), (515, 165)), 23, PALE)], [((526, 207, 564, 285), PALE)]),
    0xe5: ((255, 26), [(((262, 78), (334, 60), (428, 108)), 22, PALE)], [((322, 28, 404, 102), PALE)]),
    0xe6: ((141, 322), [(((370, 407), (214, 403), (146, 328)), 23, PALE)], [((202, 332, 282, 411), PALE)]),
    0xe7: ((65, 106), [(((128, 116), (98, 150), (92, 211)), 20, PALE)], [((80, 106, 136, 202), PALE)]),
    0xe8: ((77, 24), [(((432, 104), (358, 66), (257, 85)), 22, PALE), (((98, 206), (92, 158), (134, 131)), 18, PALE)],
           [((293, 24, 376, 92), PALE), ((77, 129, 134, 206), PALE)]),
    0xe9: ((250, 123), [(((346, 236), (321, 161), (263, 126)), 20, GOLD)], [((287, 130, 342, 208), GOLD)]),
    0xea: ((179, 115), [(((288, 130), (342, 166), (352, 252)), 20, GOLD), (((186, 262), (252, 243), (306, 268)), 19, GOLD),
                        (((470, 190), (457, 241), (399, 267)), 20, PALE), (((484, 304), (455, 277), (426, 276)), 17, PALE)],
           [((296, 122, 346, 212), GOLD), ((228, 205, 294, 273), GOLD), ((410, 172, 438, 260), PALE), ((438, 172, 464, 238), PALE), ((428, 244, 444, 303), PALE), ((444, 244, 492, 319), PALE)]),
}
# The flagpoles of the new map that arrows pass behind: x, top and foot, at twice the size.
POLES = [(212, 342, 412), (636, 428, 490), (901, 620, 690)]
SHIELDS = {0xee, 0xef}
CROSSROADS = {0x82, 0x83, 0x84}


def mix(a, b, t):
    return np.asarray(a, float) * (1 - t[..., None]) + np.asarray(b, float) * t[..., None]


def step(x, lo, hi):
    t = np.clip((x - lo) / (hi - lo), 0, 1)
    return t * t * (3 - 2 * t)


def grid(h, w):
    """Samples of a picture whose original is w x h, in its pixels."""
    y, x = (np.mgrid[:2 * h * FINE, :2 * w * FINE] + .5) / (2 * FINE)
    return x, y


def shrunk(rgb, a):
    h, w = a.shape[0] // FINE, a.shape[1] // FINE
    sums = lambda v: v.reshape(h, FINE, w, FINE, -1).mean((1, 3))
    cover = sums(a[..., None])
    return np.dstack([sums(rgb * a[..., None]) / np.maximum(cover, 1e-6), 255 * cover]).clip(0, 255)


def shield(h, w):
    shape, lions = arms()
    x, y = grid(h, w)
    k = min(w / 22.4, h / 29.6)
    u, v = (x - w / 2) / k, (y - h / 2) / k - .2
    d, beast = shape(u, v), lions(u, v - .3)
    # Bulging, lit from the upper left.
    light = 1 + .20 * step(-u - .5 * v, -9, 9) - .16
    field = mix((250, 62, 16), (190, 14, 8), step(v + .4 * u, -11, 12))
    field = field * (1 - .45 * step(d, -3.1, -1.7))[..., None]
    shade = lions(u - .45, v - .3 - .55)
    field = mix(field, (96, 10, 4), .75 * step(-shade, -.35, .15))
    gold = mix((255, 216, 34), (236, 156, 6), step(v + .5 * u, -10, 10))
    field = mix(field, gold, step(-beast, -.16, .1))
    # The rim: a round bar, its light from its slope.
    dy, dx = np.gradient(d)
    n = np.maximum(np.hypot(dx, dy), 1e-6)
    across = np.clip((d + .95) / .95, -1, 1)
    slope = (-(dx / n) * .6 - (dy / n) * .8) * across
    rim = mix((184, 98, 4), (255, 220, 52), step(slope, -.8, .7))
    rgb = np.where((d > -1.9)[..., None], rim, field * light[..., None])
    # A thin dark line round it all.
    rgb = mix(rgb, (70, 34, 8), step(d, -.12, .22))
    return shrunk(rgb, (d < .55).astype(float))


def crossroads(h, w, state):
    """A red arrow head at the end of a beam of light, over a lit spot; without the arrow in state 0."""
    x, y = grid(h, w)
    warm = [0, 0, .32, .62][state]
    # The spot.
    r = np.hypot((x - 14.5) / 13.4, (y - 29.5) / 11)
    spot = np.clip(1 - r, 0, 1)
    a = [.35, .75, .85, 1.][state] * step(spot, 0, .55)
    rgb = mix((255, 190, 70), (255, 246, 190), step(spot, .1, .9 - .4 * warm))
    if state:
        half = 8.6 + .06 * (15 - y) * 2
        inside = half - np.abs(x - 14.5)
        beam = step(inside, 0, 2.4) * step(y, 0, 11) * (y < 16) * (.72 + .28 * warm)
        rgb, a = over(rgb, a, mix((255, 226, 130), (255, 252, 226), np.clip(step(inside, 1, 8) * .6 + warm, 0, 1)), beam)

        def head(x, y):
            # Rounded a little; its point lies at (14.5, 30).
            side = (np.abs(x - 14.5) * 15 + (y - 30) * 13.4) / np.hypot(15, 13.4)
            return np.maximum(side, 15.2 - y)
        rgb, a = over(rgb, a, np.array([60, 20, 0.]), .5 * step(-head(x - .8, y - 1.4), -1.6, 1.2))
        d = head(x, y)
        t = step(y, 15, 29)
        red = mix(mix((255, 150, 64), (232, 22, 20), t), (255, 226, 206), warm * (1 - t) ** .7)
        red = mix(red, (255, 236, 190), .55 * step(-np.abs(d + 1.1), -.7, 0) * (y < 16.8))
        red = mix(red, (118, 10, 6), .8 * step(d, -.75, -.2))
        rgb, a = over(rgb, a, red, (d < 0).astype(float))
    return shrunk(rgb, a)


def over(rgb, a, top, cover):
    out = cover + a * (1 - cover)
    top = np.broadcast_to(top, rgb.shape)
    return (top * cover[..., None] + rgb * (a * (1 - cover))[..., None]) / np.maximum(out, 1e-6)[..., None], out


def without_crumbs(mask, least):
    """`mask` without its small holes and small parts."""
    for wanted in (False, True):
        parts, _ = label(mask == wanted)
        size = np.bincount(parts.ravel())
        mask = np.where((mask == wanted) & (size[parts] < least), not wanted, mask)
    return mask


def ribbon(h, w, corner, path, wide, tone):
    """An arrow along the curve `path` (tail, bend, tip; on the map), its tail fading out, a thin shadow at its foot."""
    x, y = grid(h, w)
    x, y = x[::FINE // 2, ::FINE // 2] + corner[0], y[::FINE // 2, ::FINE // 2] + corner[1]
    tail, bend, tip = np.array(path, float)
    head = 1.55 * wide
    t = np.linspace(0, 1, 400)[:, None]
    line = tail * (1 - t) ** 2 + 2 * bend * t * (1 - t) + tip * t * t
    along = np.r_[0, np.cumsum(np.hypot(*np.diff(line, axis=0).T))]
    line = line[along <= along[-1] - head]
    way = tip - line[-1]
    way /= np.hypot(*way)
    # On into the head, so that no edge shows where they meet.
    along, line = np.r_[along[:len(line)], [along[-1]] * 8], np.r_[line, line[-1] + way * np.arange(1, 9)[:, None]]

    def shape(x, y):
        """Distance to the outline, inside below 0, and how far along the shaft."""
        far, at = cKDTree(line).query(np.stack([x, y], -1))
        shaft = np.where(at < len(line) - 1, np.where(at > 0, far - wide / 2, 9), 9)
        u, v = (x - tip[0]) * way[0] + (y - tip[1]) * way[1], np.abs((y - tip[1]) * way[0] - (x - tip[0]) * way[1])
        point = np.maximum((v + u * 1.05 * wide / head) / np.hypot(1, 1.05 * wide / head), -u - head)
        return np.minimum(shaft, np.where(u > -head - 3, point, 9)), along[at] / along[-1]

    d, at = shape(x, y)
    fade = step(at, .02, .34)
    light = tone + (255 - np.asarray(tone, float)) * .35
    rgb = mix(tone, light, step(-d, 1, wide / 2))
    rgb = mix(rgb, np.asarray(tone, float) * (.80, .68, .5), .8 * step(d, -1.1, -.2))
    low, _ = shape(x - .8, y - 1.6)
    rgb, a = over(np.broadcast_to((84, 48, 14), rgb.shape).astype(float), .55 * step(-low, -.9, .7) * fade, rgb, .93 * step(-d, -.15, .15) * fade)
    k = 2
    h, w = a.shape[0] // k, a.shape[1] // k
    sums = lambda v: v.reshape(h, k, w, k, -1).mean((1, 3))
    cover = sums(a[..., None])
    return sums(rgb * a[..., None]) / np.maximum(cover, 1e-6), cover[..., 0]


def flags(new_map):
    """The flags and their poles on the new map: 1 where an arrow passes behind."""
    r, gr, b = new_map[..., :3].astype(float).transpose(2, 0, 1)
    blue = without_crumbs((b > r + 8) & (b > gr + 2), 60)
    # The lion on them.
    blue = binary_closing(np.pad(blue, 12), np.ones((13, 13)))[12:-12, 12:-12]
    for x, top, foot in POLES:
        blue[top:foot, x - 4:x + 5] = True
    return np.clip(g(blue.astype(float), .8) * 1.6, 0, 1)


def army(rid, old, big, ground, new_map, smoothed):
    """The men, taken from what was painted over the old map (both at twice the size), on arrows drawn anew."""
    key = (old[..., 3] == 255).repeat(2, 0).repeat(2, 1)
    (left, top), arrows, groups = ARMIES[rid]
    h, w = old.shape[:2]
    part = lambda m: np.pad(m, ((0, 2 * h), (0, 2 * w)) + ((0, 0),) * (m.ndim - 2))[2 * top:2 * (top + h), 2 * left:2 * (left + w)]
    ground = part(ground[..., :3].astype(float))
    big = np.where(key[..., None], big[..., :3], ground)
    big, ground = smoothed(big, 9, 2, 3.), smoothed(ground, 14, 3, 5.)
    soft = lambda p, r: g(p, (r, r, 0))
    rgb, a = np.zeros((2 * h, 2 * w, 3)), np.zeros((2 * h, 2 * w))
    for path, wide, tone in arrows:
        rgb, a = over(rgb, a, *ribbon(h, w, (left, top), path, wide, tone))
    a = a * (1 - part(flags(new_map)))
    far = np.abs(soft(big, .8) - soft(ground, .8)).max(2)
    for (x0, y0, x1, y1), tone in groups:
        x0, x1, y0, y1 = 2 * (x0 - left), 2 * (x1 - left), max(2 * (y0 - top), 0), 2 * (y1 - top)
        cut = np.s_[y0:y1, max(x0, 0):x1]
        here = big[cut]
        # They stand partly on the old arrow, partly on the old map.
        off = np.minimum(np.abs(soft(here, .5) - np.asarray(tone, float)).max(2), 1.4 * far[cut])
        r, gr, b = soft(here, .8).transpose(2, 0, 1)
        # The old arrow's foot and the shade round it are brown.
        brown = (r > 112) & (r < 224) & (b > 48) & (r - gr > 22) & (gr - b < 68)
        low = np.arange(len(here))[:, None] > .3 * len(here)
        men = without_crumbs((off > 55) & ~(brown & low), 90)
        cover = np.clip(g(men.astype(float), .8) * 1.3, 0, 1) * np.maximum(step(off, 22, 62), step(distance_transform_edt(men), 1, 2.5))
        rgb[cut], a[cut] = over(rgb[cut], a[cut], here, cover)
    return np.dstack([rgb, 255 * a]).clip(0, 255)
