"""New pictures of the still things on the crossroads, for engine/art/remade/props.

remake_props.py OUTDIR [FRAME...]     (run from the project's root; needs numpy, pillow, scipy)

The places, colours and outlines are the original sprites', the detail comes from the painted grounds: bushes are
quilted like the crowns (quilt_crowns.py), pits, piles and nets are strewn with single leaves cut from the trees
(litter.py), logs are the original drawn finer with painted bark on them, rocks are painted boulders. Always the same result.
"""
import sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw
from scipy.ndimage import gaussian_filter as g, map_coordinates
from litter import Sheet, leaf, painted, twig
from quilt_crowns import blur, donors, enlarge, painted_leaves, quilt, SpriteBank

BUSHES = [*range(7251, 7259), *range(7552, 7556), *range(7994, 8014), *range(8777, 8793)]

# The pits and leaf piles lie on every map, each time under other frame numbers: first and last frame of each.
PITS, PIT_ENDS = [7275, 8137, 8570], [7305, 8167, 8600]
WOOD = [7601, 7647, 8240, 8276, 8693, 8729]
STONE = [7648, 7700, 8168, 8203, 8601, 8646]
# Nets under leaves, set and sprung: the row where the leaves begin, below the rope.
NETS = {7384: 262, 7507: 185, 7826: 148, 8092: 183, 8402: 188, 8525: 146, 7383: 0, 7506: 0, 7825: 0, 8091: 0, 8401: 0, 8524: 0}
# Two hang from a sawn-off bough hidden in moss: down to which row, by the row where their leaves begin.
MOSS = {262: 55, 185: 64}
PILES, PILE_ENDS = [7259, 8308, 8761], [7274, 8323, 8776]
# The same pile with a hero under it, in the colours of their clothes: Tuck, Marian, John, merry men A to C, Robin, Stuteley, Will.
HIDDEN = [98725, 185398, 191111, 213992, 219689, 228570, 293527, 384712, 398710]

# Where the original's pit has its leaves: middle and length; its twigs, from the thick end;
# and the leaves around the open pit.
PIT_LEAVES = [
    (17, 6, 13), (28, 7, 9), (41, 7, 11), (48, 10, 11), (58, 11, 12), (36, 12, 11), (24, 13, 11),
    (17, 16, 14), (51, 15, 9), (30, 15, 9), (39, 15, 9), (7, 21, 12), (22, 21, 10), (48, 19, 11), (35, 20, 9),
    (43, 22, 11), (12, 26, 11), (22, 26, 12), (32, 27, 12), (51, 25, 10), (9, 29, 10), (17, 30, 13), (26, 32, 11),
    (36, 28, 10), (43, 31, 11), (54, 33, 14), (18, 36, 10), (24, 38, 10), (34, 37, 13), (44, 38, 11), (59, 34, 9), (37, 23, 8), (28, 23, 8),
]
PIT_TWIGS = [
    ((0, 16), (12, 17), (28, 19), (41, 18)), ((59, 7), (50, 12), (43, 17), (36, 20)), ((8, 24), (24, 23), (40, 24), (50, 25), (65, 25.5)),
    ((13, 26), (22, 24), (36, 18), (45, 15)), ((61, 39), (50, 36), (43, 33), (36, 30)), ((10, 6), (17, 9), (24, 12)), ((21, 10), (27, 17), (33, 21)),
]
RIM_LEAVES = [
    (26, 7, 13), (36, 9, 10), (47, 7, 11), (55, 11, 11), (66, 12, 13), (27, 12, 12), (35, 14, 9), (17, 18, 14), (24, 20, 11),
    (15, 22, 12), (58, 21, 11), (22, 27, 12), (18, 30, 11), (60, 28, 11), (24, 36, 12), (33, 34, 11), (30, 39, 10),
    (41, 35, 10), (53, 33, 10), (62, 34, 14), (7, 39, 13), (57, 46, 12), (36, 52, 15),
]


CUTS = []   # single painted leaves


def sprite(bank, frame):
    w, h, px = bank.decode(frame)
    return np.frombuffer(bytes(px), np.uint8).reshape(h, w, 4).astype(np.float32)


def bush(im, leaves):
    scene, mask = enlarge(im)
    # Without the holes of single pixels, which are the original's way to show leaves.
    near = np.clip(g(mask, 2.2) * 1.25, 0, 1)
    rgb = quilt(scene, mask, *leaves)
    # The outline follows the leaves painted there: lit ones reach out, the dark between them is left open.
    light = rgb.max(2)
    local = g(light * near, 7) / np.maximum(g(near, 7), .05)
    reach = np.clip((light - local) / np.maximum(local, 12), -1, 1)
    cover = np.clip((near + .28 * g(reach, .7) - .42) * 5, 0, 1) * (near > .1)
    # The originals are of a purer green than anything in the painted grounds: nearer to that.
    around = blur(rgb * near[..., None], 6) / np.maximum(blur(near[..., None], 6), .05)
    rgb = around + 1.15 * (rgb - around)
    grey = rgb.mean(2, keepdims=True)
    rgb = .92 * (grey + .76 * (rgb - grey))
    return np.dstack([rgb, cover * 255])


def colours(im):
    """What the original shows around each pixel."""
    a = im[..., 3:] / 255
    return blur(im[..., :3] * a, 1.1) / np.maximum(blur(a, 1.1), .02)


def rng_for(im):
    return np.random.default_rng(int(im.shape[0] * 1000 + im.shape[1]))


def lay_leaves(sheet, im, leaves, rng, size=2.2):
    seen = colours(im)
    for x, y, length in leaves:
        c = seen[min(int(y), im.shape[0] - 1), min(int(x), im.shape[1] - 1)]
        sheet.lay(leaf(CUTS, size * length, rng.uniform(0, 7), c * 1.04, rng), 2 * x + 1, 2 * y + 1, whole=True)


def pit(im):
    """Leaves on a lattice of twigs, over a hole that nobody should see at once."""
    rng = rng_for(im)
    sheet = Sheet(2 * im.shape[0], 2 * im.shape[1])
    strew(sheet, im, 5, rng, dim=.62, inside=2.2)
    lay_leaves(sheet, im, PIT_LEAVES[::2], rng)
    for i, t in enumerate(PIT_TWIGS):
        twig(sheet, [(2 * x + 1, 2 * y + 1) for x, y in t], 3.8 if i < 5 else 2.8, (214, 192, 160), rng)
    lay_leaves(sheet, im, PIT_LEAVES[1::2], rng)
    return sheet.rgba()


def open_pit(im):
    rng = rng_for(im)
    H, W = 2 * im.shape[0], 2 * im.shape[1]
    y, x = np.mgrid[0:H, 0:W] / 2
    # The walls: earth lit at the top, roots and cracks running down into the dark.
    edge = 1 - np.hypot((x - 41) / 20, (y - 24) / 13.5) + .10 * g(rng.normal(size=(H, W)), (2, 5)) * 8
    scene, _ = enlarge(im)
    fibre = g(rng.normal(size=(H, W)), (5, .7)) * 5.5 + g(rng.normal(size=(H, W)), 1) * 1.2
    earth = blur(scene, 2.2) * np.clip(1 + .55 * fibre, .2, 2)[..., None] * np.clip(1.15 - (y - 14) / 22, .25, 1)[..., None]
    sheet = Sheet(H, W)
    sheet.over(np.dstack([np.clip(earth / 255, 0, 1), np.clip(edge * 14 + .5, 0, 1)]), 0, 0)
    lay_leaves(sheet, im, RIM_LEAVES, rng, 1.9)
    return sheet.rgba()


def strew(sheet, im, length, rng, dim=1., inside=0., limit=.35, seen=None):
    """Cover what the sprite covers with small leaves in its colours, from the back to the front."""
    a = im[..., 3] / 255
    bare = np.where(g(a, max(inside, .01)) > (.85 if inside else .5), a, 0)
    seen = colours(im) if seen is None else seen
    y, x = np.mgrid[0:a.shape[0], 0:a.shape[1]]
    found = []
    while True:
        want = g(bare, length * .22)
        j, i = np.unravel_index(want.argmax(), want.shape)
        if want[j, i] < limit:
            break
        size = length * rng.uniform(.85, 1.25)
        bare = bare * (1 - np.exp(-(((x - i) / (size * .42)) ** 2 + ((y - j) / (size * .30)) ** 2) ** 2))
        found.append((j + rng.uniform(-1.5, 1.5) * length / 7, i, j, size))
    for _, i, j, size in sorted(found):
        c = np.clip(seen[j, i] * dim * rng.uniform(.8, 1.2), 0, 255)
        sheet.lay(leaf(CUTS, 2.1 * size, rng.uniform(0, 7), c, rng), 2 * i + 1, 2 * j + 1, shadow=.45, whole=True)


def pile(im, limit):
    rng = rng_for(im)
    sheet = Sheet(2 * im.shape[0], 2 * im.shape[1])
    strew(sheet, im, 7.5, rng, dim=1.2, limit=limit)
    return sheet.rgba()


def net(im, row):
    """The rope stays the original's. The leaves are laid anew, as large as those of the pits; the
    original's few pixels a leaf only tell how light it is at each place."""
    rng = rng_for(im)
    scene, mask, cover = solid(im)
    sheet = Sheet(*mask.shape)
    if row == 0:
        # Sprung: single leaves lie about, and the bag hangs there.
        sheet.over(np.dstack([scene / 255, cover]), 0, 0)
        lit = im * 1
        lit[..., 3] *= g(im[..., :3].max(2), .7) > 60
        strew(sheet, lit, 7, rng, dim=1.05, limit=.4)
        return sheet.rgba()
    above = np.arange(len(mask))[:, None] < 2 * row
    sheet.over(np.dstack([scene / 255, np.where(above, mask, 0)]), 0, 0)
    if row in MOSS:
        sheet.px[:2 * MOSS[row]] = 0
        moss(sheet, np.where(np.arange(len(im))[:, None, None] < MOSS[row], im, 0))
    bed = im * 1
    bed[:row, :, 3] = 0
    a = bed[..., 3:] / 255
    light = blur(bed[..., :3] * a, 5) / np.maximum(blur(a, 5), .02)
    strew(sheet, bed, 6, rng, dim=.4, limit=.3, seen=light)
    # Not from the back to the front, or only strips of them would show: any one may lie on top, whole.
    spots = np.argwhere(g(bed[..., 3] / 255, 1.5) > .62)
    left = [spots[i] for i in rng.permutation(len(spots))]
    laid = []
    for apart in (6.5, 4.5):
        for y, x in left:
            if all(np.hypot(x - i, (y - j) * 1.3) > apart for j, i in laid):
                laid.append((y, x))
    for j, i in laid:
        c = light[j, i] * rng.uniform(.9, 1.55) * (1, rng.uniform(.84, 1.08), rng.uniform(.6, 1.1))
        sheet.lay(leaf(CUTS, 2 * rng.uniform(8.5, 12), rng.uniform(0, 7), np.clip(c, 0, 255), rng), 2 * i + 1, 2 * j + 1, shadow=.6)
    return sheet.rgba()


def grain(name, x, y, w, h):
    """The fine marks of a painted place, as light against what is around: 1 is even."""
    im = np.asarray(Image.open(f'engine/art/remade/ground/{name}.jpg').convert('L'), np.float32)[y:y + h, x:x + w]
    im = np.pad(im, ((60, 60), (60, 60)), 'reflect')
    out = im / g(im, 9)
    return np.clip(out[60:-60, 60:-60], .5, 1.45)


def spread(texture, size, turn=0., k=1.):
    """`texture` over a whole picture, turned and mirrored at its borders."""
    y, x = np.mgrid[0:size[0], 0:size[1]].astype(float)
    y, x = y - size[0] / 2, x - size[1] / 2
    c, s = np.cos(turn) * k, np.sin(turn) * k
    return map_coordinates(texture, [c * y - s * x + texture.shape[0] / 2, s * y + c * x + texture.shape[1] / 2], order=1, mode='mirror')


def flow(light, mask, s):
    """Which way lines run at each pixel, and how clearly."""
    gy, gx = np.gradient(g(light, 1.2))
    m = g(mask, 1.5) > .9
    j = [g(v * m, s) for v in (gx * gx, gy * gy, gx * gy)]
    return .5 * np.arctan2(2 * j[2], j[0] - j[1]) + np.pi / 2, np.hypot(j[0] - j[1], 2 * j[2]) / (j[0] + j[1] + 4)


def along(im, angle, length):
    """Each pixel the mean of those before and behind it on its line."""
    H, W = angle.shape
    y, x = np.mgrid[0:H, 0:W].astype(float)
    out, sum_ = np.zeros_like(im), 0
    for t in np.arange(-length, length + 1):
        k = np.exp(-2 * (t / length) ** 2)
        at = [y + t * np.sin(angle), x + t * np.cos(angle)]
        out += k * np.stack([map_coordinates(im[..., c], at, order=1, mode='nearest') for c in range(im.shape[2])], 2)
        sum_ += k
    return out / sum_


def solid(im):
    """A sprite with one hard outline at twice the size: colours that go on beyond it, and the outline without steps."""
    scene, mask = enlarge(im)
    m = mask[..., None]
    beyond = blur(scene * m, 3) / np.maximum(blur(m, 3), .02)
    scene = np.where(m > .6, scene, beyond)
    return scene, mask, np.clip((g(mask, 1.1) - .5) * 2.6 + .5, 0, 1)


def wood(im):
    """Logs: the original's, drawn out along themselves, with the bark of a painted oak."""
    scene, mask, cover = solid(im)
    angle, sure = flow(scene.mean(2), mask, 4)
    sure = np.clip((sure - .25) * 2.5, 0, 1)[..., None]
    drawn = along(scene, angle, 7) * sure + blur(scene, .8) * (1 - sure)
    drawn = drawn + .45 * (drawn - blur(drawn, 2.2))
    bark = grain('Croisement01', 376, 540, 80, 400)
    turns = np.arange(12) * np.pi / 12
    # The bark is painted standing.
    near = np.stack([np.clip(np.cos(angle - t), -1, 1) ** 2 for t in turns]) ** 40
    marks = sum(n * spread(bark, mask.shape, t - np.pi / 2, 1.3) for n, t in zip(near, turns)) / near.sum(0)
    rgb = drawn * (1 + sure * .6 * (marks[..., None] - 1))
    return np.dstack([rgb, cover * 255])


def calm(im, reach, step):
    """Each pixel the mean of those around it that differ little in light: faces turn smooth, edges and cracks stay."""
    light = g(im.mean(2), 1)
    out, sum_ = np.zeros_like(im), 0
    for dy in range(-2 * reach, 2 * reach + 1):
        for dx in range(-2 * reach, 2 * reach + 1):
            k = np.exp(-(dy * dy + dx * dx) / (2 * reach ** 2) - ((np.roll(light, (dy, dx), (0, 1)) - light) / step) ** 2 / 2)
            out += k[..., None] * np.roll(im, (dy, dx), (0, 1))
            sum_ += k
    return out / sum_[..., None]


# Boulders of the painted grounds: picture, corner, and their outline from there.
BOULDERS = {
    'tent': ('Croisement01', 1410, 820, [(20, 137), (24, 95), (33, 65), (50, 47), (78, 19), (95, 24), (125, 42), (150, 58), (170, 92), (177, 110), (165, 130), (145, 145), (100, 135), (60, 137)]),
    'slab': ('Croisement01', 460, 780, [(84, 38), (105, 18), (130, 14), (155, 20), (178, 50), (197, 85), (206, 110), (203, 150), (190, 185), (160, 208), (120, 225), (95, 200), (85, 150), (82, 100), (80, 65)]),
    'egg': ('Croisement03', 1460, 395, [(21, 50), (35, 26), (70, 18), (100, 24), (150, 52), (178, 66), (182, 85), (166, 112), (135, 118), (97, 110), (60, 132), (30, 108)]),
    'loaf': ('Croisement03', 1410, 1225, [(28, 50), (35, 32), (58, 20), (95, 27), (125, 47), (145, 75), (143, 96), (112, 104), (75, 112), (45, 100), (28, 80)]),
    'layers': ('Croisement03', 1215, 450, [(20, 40), (45, 22), (70, 17), (110, 22), (145, 37), (163, 60), (170, 85), (171, 120), (155, 145), (130, 170), (108, 170), (95, 150), (57, 135), (42, 110), (22, 70)]),
    'cracked': ('Croisement01', 590, 1095, [(35, 85), (45, 60), (75, 52), (110, 50), (150, 42), (180, 40), (203, 57), (223, 95), (230, 128), (212, 143), (165, 146), (110, 146), (58, 137), (52, 110)]),
}
# The stones in each frame from the back to the front, in the original's pixels: boulder, whether mirrored, outline, and
# whether the original's grass and earth cover part of it.
STONES = {
    7648: [
        ('loaf', 0, [(18, 16), (42, 16), (46, 34), (32, 40), (16, 34)], 0),
        ('slab', 1, [(18, 8), (22, 1), (30, 0), (37, 3), (40, 10), (39, 20), (30, 27), (20, 24)], 0),
        ('loaf', 0, [(43, 40), (54, 40), (54, 51), (50, 54), (45, 53)], 0),
        ('cracked', 1, [(36, 16), (42, 9), (50, 6), (59, 4), (67, 7), (74, 14), (79, 20), (78, 30), (74, 38), (66, 45), (54, 46), (44, 45), (37, 34)], 0),
        ('egg', 0, [(1, 24), (3, 13), (9, 6), (16, 3), (21, 6), (23, 18), (18, 28), (9, 33), (2, 31)], 0),
        ('loaf', 1, [(24, 20), (26, 14), (31, 11), (33, 16), (29, 23)], 0),
        ('layers', 1, [(1, 40), (4, 33), (12, 28), (20, 24), (28, 23), (36, 27), (41, 34), (44, 44), (43, 54), (36, 60), (24, 61), (14, 63), (5, 58), (1, 48)], 0)],
    7700: [
        ('loaf', 1, [(0, 6), (3, 1), (9, 0), (14, 4), (14, 9), (9, 13), (3, 11)], 0),
        ('loaf', 0, [(34, 45), (38, 39), (46, 40), (49, 48), (44, 53), (38, 54), (34, 50)], 0),
        ('egg', 1, [(51, 52), (57, 41), (64, 35), (74, 32), (84, 32), (90, 36), (97, 44), (99, 54), (93, 67), (75, 72), (56, 62)], 1),
        ('tent', 0, [(21, 22), (26, 12), (31, 8), (37, 4), (44, 4), (50, 9), (58, 12), (65, 19), (67, 28), (64, 36), (56, 41), (46, 42), (36, 42), (28, 38), (22, 31)], 0),
        ('cracked', 1, [(77, 22), (81, 14), (90, 8), (100, 6), (112, 7), (121, 11), (125, 22), (123, 33), (117, 43), (107, 48), (97, 46), (86, 40), (79, 32)], 0)],
    8168: [
        ('slab', 0, [(0, 22), (2, 10), (9, 2), (15, 0), (23, 4), (27, 10), (26, 20), (18, 31), (6, 27)], 1),
        ('layers', 0, [(20, 14), (30, 9), (38, 4), (47, 0), (48, 16), (46, 31), (39, 35), (31, 29), (22, 22)], 1)],
    8203: [
        ('loaf', 0, [(71, 18), (74, 13), (79, 14), (79, 19), (74, 21)], 0),
        ('slab', 0, [(46, 16), (49, 9), (56, 7), (62, 5), (67, 10), (67, 20), (59, 28), (50, 22)], 0),
        ('egg', 1, [(57, 27), (62, 19), (70, 16), (75, 21), (73, 28), (66, 33), (58, 34)], 0),
        ('layers', 0, [(1, 17), (5, 8), (12, 2), (22, 0), (32, 5), (37, 12), (39, 19), (32, 25), (26, 30), (18, 33), (9, 27), (3, 23)], 0),
        ('cracked', 0, [(24, 39), (26, 28), (33, 20), (44, 18), (53, 22), (56, 30), (55, 40), (50, 46), (42, 48), (33, 45), (27, 42)], 0),
        ('loaf', 0, [(47, 55), (51, 49), (56, 49), (58, 54), (55, 59), (50, 58)], 0)],
    8601: [
        ('egg', 0, [(31, 14), (36, 4), (46, 2), (58, 0), (66, 6), (71, 16), (69, 26), (63, 34), (52, 36), (42, 34), (33, 24)], 0),
        ('cracked', 0, [(0, 16), (5, 6), (14, 1), (26, 1), (32, 6), (35, 18), (40, 27), (47, 32), (45, 38), (36, 44), (24, 46), (12, 47), (5, 40), (1, 28)], 0)],
    8646: [
        ('layers', 0, [(80, 10), (88, 2), (95, -2), (106, -2), (106, 24), (97, 32), (88, 26), (82, 20)], 1),
        ('loaf', 0, [(65, 56), (71, 44), (82, 40), (90, 48), (90, 58), (80, 66), (68, 65)], 1),
        ('cracked', 0, [(54, 26), (62, 19), (70, 17), (75, 14), (82, 16), (90, 26), (92, 34), (84, 42), (72, 46), (62, 42), (55, 38)], 0),
        ('egg', 1, [(32, 52), (40, 42), (54, 42), (60, 54), (57, 68), (50, 73), (41, 75), (34, 66)], 1)],
}


def reach(outline, middle):
    """How far a closed outline lies from its middle, for every angle."""
    p = np.array([*outline, outline[0]], float) - middle
    p = np.concatenate([a + np.linspace(0, 1, 40, endpoint=False)[:, None] * (b - a) for a, b in zip(p, p[1:])])
    turn, far = np.arctan2(p[:, 1], p[:, 0]), np.hypot(p[:, 0], p[:, 1])
    order = np.argsort(turn)
    angles = np.linspace(-np.pi, np.pi, 720, endpoint=False)
    return g(np.interp(angles, turn[order], far[order], period=2 * np.pi), 5, mode='wrap')


def stone(im, frame):
    """Rocks: painted boulders pulled into the outlines of the original's stones, in the original's light."""
    old, _, whole = solid(im)
    H, W = whole.shape
    K = 2   # samples of a new pixel
    y, x = np.mgrid[0:H * K, 0:W * K] / (2. * K) + .125
    rgb, cover = np.zeros((H * K, W * K, 3)), np.zeros((H * K, W * K))
    fine = lambda a: a.repeat(K, 0).repeat(K, 1)
    light, earth = blur(fine(old), 9).mean(2), g(fine(whole), 2)
    for name, mirrored, outline, buried in STONES[frame]:
        ground, bx, by, edge = BOULDERS[name]
        a = np.asarray(Image.open(f'engine/art/remade/ground/{ground}.jpg').crop((bx, by, bx + 250, by + 260)), float)
        if mirrored:
            a, edge = a[:, ::-1], [(249 - u, v) for u, v in edge]
        there, here = np.mean(edge, 0), np.mean(outline, 0)
        dx, dy = x - here[0], y - here[1]
        i = ((np.arctan2(dy, dx) + np.pi) / (2 * np.pi) * 720) % 720
        at = lambda r: np.interp(i, np.arange(721), np.append(r, r[0]))
        near, far = at(reach(outline, here)), at(reach(edge, there))
        away = np.hypot(dx, dy) / near
        k = away * far * .97 / np.maximum(np.hypot(dx, dy), 1e-6)
        # A boulder shrunk to a pebble keeps only what a pebble can show.
        shrink = np.clip(reach(edge, there).mean() / reach(outline, here).mean() / (2 * K), 1, None) * .45
        src = blur(a, shrink) if shrink > .5 else a
        paint = np.dstack([map_coordinates(src[..., c], [there[1] + dy * k, there[0] + dx * k], order=1, mode='nearest') for c in range(3)])
        part = np.clip((1 - away) * near * 2 * K / 1.6 + .5, 0, 1)
        if buried:
            part *= np.clip((earth - .5) * 3 + .5, 0, 1)
        body = part > .5
        if not body.any():
            continue
        # Moss would make it a bush; the light of the original, but no blacker than the boulders' own shade.
        grey = paint.mean(2, keepdims=True)
        paint = grey + (paint - grey) * .8
        paint[..., 1] = np.minimum(paint[..., 1], paint[..., 0] * .92)
        wanted = light / max(light[body].mean(), 1)
        paint *= np.clip(wanted, .5, 1.6)[..., None] ** .7 * (np.clip(light[body].mean() * 1.08, 44, 98) / max(paint[body].mean(), 1))
        # Round at the rim: lit from above, dark below.
        paint *= (1 - np.clip((away - .72) / .28, 0, 1) * np.clip(dy / near, -.35, .75) * .75)[..., None]
        # What lies behind is in its shade.
        gloom = np.clip(g(np.roll(part, (6, 4), (0, 1)), 7) * 1.1, 0, .8)
        rgb *= (1 - gloom)[..., None]
        rgb = rgb * (1 - part[..., None]) + paint * part[..., None]
        cover += part * (1 - cover)
    small = lambda v: v.reshape(H, K, W, K, -1).mean((1, 3))
    c, colour = small(cover), small(rgb)
    colour = colour / np.maximum(c, .02)
    colour = colour + .45 * (colour - blur(colour, 1.)) * (c > .98)
    return np.dstack([np.clip(colour, 0, 255), c * 255])


def moss(sheet, im):
    """Beards of moss, thread by thread from the back to the front, over what they hang from."""
    rng = rng_for(im)
    a = im[..., 3:] / 255
    light = blur(im[..., :3] * a, 2.2) / np.maximum(blur(a, 2.2), .02)
    inside = im[..., 3] > 0
    H, W = inside.shape
    K = 4   # samples of an original pixel
    over = Image.new('RGBA', (W * K, H * K))
    draw = ImageDraw.Draw(over)
    # Dark under the threads, so that no gaps show.
    near = Image.fromarray((np.clip(g(a[..., 0], .8) * 2 - .6, 0, 1) * 255).astype('uint8')).resize(over.size, Image.BICUBIC)
    over.paste(Image.fromarray((np.clip(light * .38, 0, 255)).astype('uint8')).resize(over.size, Image.BICUBIC), (0, 0), near)
    ys, xs = np.nonzero(inside)
    for i in np.argsort(ys + rng.uniform(-5, 5, len(ys))):
        if rng.random() > .75:
            continue
        y, x = ys[i] + rng.random(), xs[i] + rng.random()
        c = light[ys[i], xs[i]] * rng.uniform(.5, 1.75) * (1, rng.uniform(.92, 1.1), rng.uniform(.7, 1))
        c = tuple(int(v) for v in np.clip(c, 0, 255))
        length, bend, phase = rng.uniform(4, 13), rng.uniform(.2, .8), rng.uniform(0, 6)
        last = (x, y)
        for t in np.arange(.5, length, .5):
            now = (x + bend * np.sin(t * .5 + phase) - bend * np.sin(phase), y + t)
            if not (0 <= int(now[1]) < H and 0 <= int(now[0]) < W and inside[int(now[1]), int(now[0])]):
                break
            draw.line([tuple(v * K for v in last), tuple(v * K for v in now)], fill=c + (255,), width=max(1, round(K * .5 * (1 - .5 * t / length))))
            last = now
    small = over.resize((W * 2, H * 2), Image.LANCZOS)
    out = np.asarray(small, np.float32) / 255
    sheet.over(out, 0, 0)


def main():
    out, bank = Path(sys.argv[1]), SpriteBank()
    frames = [int(f) for f in sys.argv[2:]] or BUSHES + PITS + PIT_ENDS + PILES + PILE_ENDS + HIDDEN + WOOD + STONE + [*NETS]
    CUTS.extend(painted(list(donors(bank))))
    leaves = painted_leaves() if set(frames) & set(BUSHES) else None
    for f in frames:
        im = sprite(bank, f)
        if f in BUSHES:
            rgba = bush(im, leaves)
        elif f in PITS:
            rgba = pit(im)
        elif f in PIT_ENDS:
            rgba = open_pit(im)
        elif f in NETS:
            rgba = net(im, NETS[f])
        elif f in WOOD:
            rgba = wood(im)
        elif f in STONE:
            rgba = stone(im, f)
        else:
            rgba = pile(im, .35 if f in PILES + HIDDEN else .25)
        Image.fromarray(np.clip(np.where(rgba[..., 3:] < .5, 0, rgba) + .5, 0, 255).astype('uint8')).save(out / f'{f}.png', optimize=True)


if __name__ == '__main__':
    main()
