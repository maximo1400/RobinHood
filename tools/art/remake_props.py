"""New pictures of the still things on the crossroads, for engine/art/remade/props.

remake_props.py OUTDIR [FRAME...]     (run from the project's root; needs numpy, pillow, scipy)

The places, colours and outlines are the original sprites', the detail comes from the painted grounds: bushes are
quilted like the crowns (quilt_crowns.py), pits, piles and nets are strewn with single leaves cut from the trees
(litter.py), logs and rocks are the original drawn finer, with painted bark and stone on them. Always the same result.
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
        sheet.lay(leaf(CUTS, size * length, rng.uniform(0, 7), c * 1.04, rng), 2 * x + 1, 2 * y + 1)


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
        sheet.lay(leaf(CUTS, 2.1 * size, rng.uniform(0, 7), c, rng), 2 * i + 1, 2 * j + 1, shadow=.45)


def pile(im, limit):
    rng = rng_for(im)
    sheet = Sheet(2 * im.shape[0], 2 * im.shape[1])
    strew(sheet, im, 7.5, rng, dim=1.08, limit=limit)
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


def stone(im):
    """Rocks: the light on the original's faces, with the stone and lichen of a painted boulder on it."""
    scene, mask, cover = solid(im)
    faces = blur(calm(calm(scene, 2, 14), 2, 10), .5)
    faces = faces + .7 * (faces - blur(faces, 3))
    # Rims catch the light above and lose it below.
    depth = g(mask, 3)
    faces = faces * (1 + 1.6 * np.clip(np.gradient(depth, axis=0), -.12, .12))[..., None]
    boulder = grain('Croisement01', 2235, 1400, 210, 130)
    marks = spread(boulder, mask.shape, .3, 1.15) * (.6 + .4 * spread(boulder, mask.shape, 1.9, 2.1))
    # Cracks: the boulder's darkest lines, wider apart.
    marks *= 1 - .55 * np.clip(.78 - spread(boulder, mask.shape, 1.1, .8), 0, .3) / .3
    marks /= g(marks, 12)
    rough = g(rng_for(im).normal(size=mask.shape), 5) * 5 * 3.5
    lichen = np.clip(rough - .5, 0, 1)[..., None] * np.clip(faces.mean(2, keepdims=True) / 90, 0, 1)
    rgb = np.clip(faces, 0, 255) * np.clip(1 + .95 * (marks[..., None] - 1), .25, 1.9)
    rgb = rgb + .5 * (rgb - blur(rgb, 1.3))
    cover = np.clip((g(mask, .9) - .5) * 3.4 + .5, 0, 1)
    rgb = rgb * (1 - .3 * lichen) + lichen * .3 * rgb.mean(2, keepdims=True) * (1.05, 1.15, .6)
    return np.dstack([rgb, cover * 255])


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
            rgba = stone(im)
        else:
            rgba = pile(im, .35 if f in PILES + HIDDEN else .25)
        Image.fromarray(np.clip(np.where(rgba[..., 3:] < .5, 0, rgba) + .5, 0, 255).astype('uint8')).save(out / f'{f}.png', optimize=True)


if __name__ == '__main__':
    main()
