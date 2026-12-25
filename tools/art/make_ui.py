"""The interface's small pictures (hero cards, action icons, HUD buttons, cursors, signs, menu pieces) at twice the size,
for engine/art/remade/ui.

make_ui.py HD_FOLDER OUTDIR [GROUP...]     (run from the project's root; needs numpy, pillow, scipy)

HD_FOLDER holds the pictures `rhhdpack --interface` made (Interface/WxH-CRC.rhi). Each is freed of the 16-bit grain with
its edges kept, brought back to the original's light, and cut out along a smooth outline with the colours running on
under it. What two states of a widget share is taken from the first. The wax seals are drawn anew (seals.py).
The pictures in the message scrolls (scenes, figures, heads) come from Level.res: the heads lose their square of paper
(cut_faces.py), the figures' patch of sand fades out.
A group becomes GROUP.jpg (colours), GROUP.png (opacity) and GROUP.txt: a line `id slot x y w h` per picture (id in hex,
the place in the sheet, the original's size). Always the same result.
"""
import sys
import zlib
from pathlib import Path
import numpy as np
from PIL import Image
from scipy.ndimage import binary_dilation, binary_erosion, binary_opening, distance_transform_edt, gaussian_filter as g, label, maximum_filter
sys.path[:0] = [str(Path(__file__).resolve().parent), str(Path(__file__).resolve().parents[1])]
from rhres import load_res
from seals import seal
import campaign
import cut_faces

SHADOW = 110
WIDTH = 1024
GAP = 8

# Strength of the grain filter and ids.
GROUPS = {
    'cards': (14, [0x2a, *range(0x47, 0x4c), *range(0x71, 0x74), *range(0x12b, 0x134)]),
    'actions': (14, [*range(0x2b, 0x2e), *range(0x4c, 0x5b), 0x74, 0x75, *range(0xc0, 0xc4)]),
    'hud': (12, [*range(1, 6), 0xe, 0x17, 0x3c, 0x3d, 0xfb, 0xf0, 0xf1, 0xa5, 0xd1, 0x46]),
    # The leaves are no smooth thing.
    'leaves': (5, [*range(0x2e, 0x34)]),
    'seals': (14, [0x91, 0x92, 0x115, 0x116, 0x119, 0x11a, 0xd3]),
    'cursors': (18, 'CUR '),
    'signs': (16, [*range(0x9, 0xe), 0x10, 0x1e, *range(0x36, 0x3a), *range(0x76, 0x7b), 0x8e, 0xdc, 0xdd, 0xf2, 0xf3, 0xf9, 0xfa,
                   *range(0x11c, 0x128)]),
    # On the campaign map (campaign.py).
    'map': (14, [*campaign.CROSSROADS, *campaign.SHIELDS, *campaign.ARMIES]),
    'films': (10, [0x129, 0x12a]),
    # On the ground: splashes, the ghost of a QuickAction.
    'marks': (10, [0x21, 0xd0]),
    'menu': (14, [0xbe, 0xbf, 0xc9, 0xb8, 0xb9, 0xe0, 0xe1, 0x11b]),
}
# The minimap's dots are drawn by the engine; only its scroll is a picture.
ONLY = {0x1e: 0x12}
CHECK = {3: 'check', 4: 'check', 6: 'check'}
SEALS = {0x91: ('green', 'check', 0), 0x92: ('red', 'cross', 0), 0x115: ('gold', 'folder', 0), 0x116: ('gold', 'rewind', 0),
         0x119: ('coin', 'check', 0), 0x11a: ('coin', 'cross', 0), 0xd3: ('gold', None, .8)}


def rgba(im):
    """As `ResImage::decode_rgba`."""
    p = np.frombuffer(im.pixels(), '<u2').reshape(im.h, im.w).astype(int)
    r, gr, b = p >> 11, p >> 5 & 63, p & 31
    out = np.stack([r << 3 | r >> 2, gr << 2 | gr >> 4, b << 3 | b >> 2, np.full_like(p, 255)], 2)
    out[(p == 0x7c0) | (p == 0x7e0)] = 0
    out[p == 0x1f] = 0, 0, 0, SHADOW
    return out.astype(np.uint8)


def enlarged(folder, a):
    h, w = a.shape[:2]
    f = Path(folder, 'Interface', f'{w}x{h}-{zlib.crc32(a.tobytes()):08x}.rhi')
    return np.frombuffer(zlib.decompress(f.read_bytes()[12:]), np.uint8).reshape(2 * h, 2 * w, 4)


def spread(rgb, known):
    """The colours of `known` pixels carried on over the others."""
    if known.all() or not known.any():
        return rgb.astype(float)
    return rgb[tuple(distance_transform_edt(~known, return_distances=False, return_indices=True))].astype(float)


def smoothed(im, strength, radius, reach):
    """Without grain, edges kept (bilateral)."""
    r, (H, W) = radius, im.shape[:2]
    p = np.pad(im, ((r, r), (r, r), (0, 0)), 'edge')
    guide = g(p, (.7, .7, 0))
    mid = guide[r:r + H, r:r + W]
    total, weight = 0, 0
    for y in range(2 * r + 1):
        for x in range(2 * r + 1):
            k = np.exp(-((y - r) ** 2 + (x - r) ** 2) / reach
                       - ((guide[y:y + H, x:x + W] - mid) ** 2).sum(2, keepdims=True) / (2 * strength ** 2))
            total, weight = total + k * p[y:y + H, x:x + W], weight + k
    return total / weight


def halved(a):
    return a.reshape(a.shape[0] // 2, 2, a.shape[1] // 2, 2, -1).mean((1, 3))


def doubled(a):
    b = np.pad(a, ((1, 1), (1, 1), (0, 0)), 'edge').repeat(2, 0).repeat(2, 1)
    b = (b + np.roll(b, 1, 0) + np.roll(b, -1, 0)) / 3
    return ((b + np.roll(b, 1, 1) + np.roll(b, -1, 1)) / 3)[2:-2, 2:-2]


def cover(mask):
    """`mask` at twice the size with a smooth, soft edge; hairlines stay."""
    m = np.pad(mask, 3, 'edge')
    big = lambda b: b.repeat(2, 0).repeat(2, 1).astype(float)
    a = np.clip((g(big(m), 1.15) - .5) * 2.4 + .5, 0, 1)
    thin = m & ~binary_opening(m, np.ones((2, 2)))
    return np.maximum(a, np.clip(g(big(thin), .75) * 1.5, 0, 1))[6:-6, 6:-6]


def colours(old, big, strength):
    solid = old[..., 3] == 255
    # Stray pixels of the green key, as `clean_green` finds them.
    solid &= ~((old[..., 1] >= 160) & (old[..., 0] <= 16) & (old[..., 2] <= 16))
    was = spread(old[..., :3], solid)
    new = smoothed(spread(big[..., :3], solid.repeat(2, 0).repeat(2, 1) & (big[..., 3] > 200)), strength, 3, 5.)
    # Small ones need all of the original's colour.
    small = max(old.shape[:2]) <= 24
    was = was if small else smoothed(was, .7 * strength, 1, 3.)
    return new + (1.2 if small else .6) * doubled(was - halved(new)), solid


def picture(old, big, strength):
    new, solid = colours(old, big, strength)
    a = cover(solid)
    if (old[..., 3] == SHADOW).any():
        # Its shadow lies under it, black.
        under = cover(old[..., 3] > 0) * SHADOW / 255 * (1 - a)
        new = new * (a / np.maximum(a + under, 1e-6))[..., None]
        a = a + under
    return np.dstack([new, a * 255]).clip(0, 255)


def states(images, strength, folder):
    """All pictures of one resource; what one shares with an earlier one is taken from it."""
    done = []
    for slot, old in images:
        new = picture(old, enlarged(folder, old), strength)
        for before, after in done:
            if before.shape == old.shape:
                other = maximum_filter((before != old).any(2).astype(float), 3)
                keep = 1 - np.clip(g(other.repeat(2, 0).repeat(2, 1), 1.) * 2, 0, 1)[..., None]
                new = new * (1 - keep) + after * keep
        done.append((old, new))
        yield slot, old, new


def splash(old, big):
    """A splash covers as much as it is blue; new[..., 3] says so."""
    new, old = smoothed(big[..., :3].astype(float), 24, 2, 4.), old[..., :3].astype(float)
    new = np.maximum(new + doubled(old - halved(new)), 0)
    return np.dstack([new, new[..., 2]]).clip(0, 255)


def sheet(pictures, out, name, quality=93):
    """Rows of pictures, a rim of their own edge round each so that the JPEG blocks of two never mix."""
    place, spots, lines, x, y, row = {}, [], [], 0, 0, 0
    for rid, slot, old, new in sorted(pictures, key=lambda p: -p[3].shape[0]):
        px = (new + .5).astype(np.uint8)
        key = px.shape, px.tobytes()
        if key not in place:
            h, w = px.shape[:2]
            if x + w + 2 * GAP > WIDTH:
                x, y, row = 0, y + row, 0
            place[key] = x + GAP, y + GAP
            spots.append((x, y, np.pad(px, ((GAP, GAP), (GAP, GAP), (0, 0)), 'edge')))
            x, row = x + -(-(w + 2 * GAP) // 8) * 8, max(row, -(-(h + 2 * GAP) // 8) * 8)
        lines.append((rid, slot, *place[key], old.shape[1], old.shape[0]))
    whole = np.zeros((y + row, WIDTH, 4), np.uint8)
    for x, y, px in spots:
        whole[y:y + px.shape[0], x:x + px.shape[1]] = px
    Image.fromarray(whole[..., :3]).save(out / f'{name}.jpg', quality=quality, subsampling=0, optimize=True)
    Image.fromarray(whole[..., 3]).save(out / f'{name}.png', optimize=True)
    text = ''.join(f'{i:x} {" ".join(map(str, rest))}\n' for i, *rest in sorted(lines))
    (out / f'{name}.txt').write_text(text)


# Another paper behind one of the heads: x, y, w, h.
SCRAP = {0xf42d6: (58, 18, 32, 56)}


def standing(old, new):
    """A smooth outline, and the sand under the figure's feet fading out to its rim."""
    r, gr, b = g(old[..., :3].astype(float), (.8, .8, 0)).transpose(2, 0, 1)
    solid = old[..., 3] == 255
    big = lambda m: m.repeat(2, 0).repeat(2, 1).astype(float)
    # Spears and swords, not the corners of the outline.
    parts, _ = label(solid & ~binary_opening(solid, np.ones((3, 3))), np.ones((3, 3)))
    size = np.bincount(parts.ravel())
    size[0] = 0
    thin = size[parts] > 9
    edge = np.clip((g(big(solid), 1.9) - .5) * 3 + .5, 0, 1)
    a = np.maximum(edge, np.where(g(big(thin), 1) > .15, new[..., 3] / 255, 0))
    low = np.arange(len(old))[:, None] > .8 * len(old)
    tan = solid & low & (r > 125) & (gr > 95) & (b > 60) & (r > b + 22) & (r < b + 110)
    sand = binary_opening(tan, np.ones((2, 2)))
    parts, _ = label(sand)
    size = np.bincount(parts.ravel())
    size[0] = 0
    sand = size[parts] > 40
    # Its darker rim goes with it.
    rim_ = solid & ~binary_erosion(np.pad(solid, 2), np.ones((3, 3)), 2)[2:-2, 2:-2]
    sand |= rim_ & low & binary_dilation(sand, np.ones((3, 3)), 3) & (r > 95)
    share = np.clip(g(big(sand), 1.2) * 1.7 - .35, 0, 1)
    rim = np.clip((g(big(distance_transform_edt(np.pad(solid, 1))[1:-1, 1:-1]), 2) - 1) / 6, 0, 1)
    new[..., 3] = 255 * a * (1 - share * (1 - .75 * rim * rim * (3 - 2 * rim)))
    return new


def messages(folder):
    """The pictures of the message scrolls: scenes, figures, heads."""
    entries = load_res('game/2047/data/Text/Level.res')
    entries = entries[0] if isinstance(entries, tuple) else entries
    images = [(e.id, k, rgba(im)) for e in entries if e.tag == 'PIC ' for k, im in e.images]
    size = cut_faces.H, cut_faces.W
    heads = {a.tobytes(): a[..., :3].astype(float) for _, _, a in images if a.shape[:2] == size and (a[..., 3] == 255).all()}
    paper = cut_faces.paper_of(list(heads.values()))
    out, done = {'scenes': [], 'figures': [], 'heads': []}, {}
    for rid, slot, old in images:
        key = old.tobytes()
        kind = 'heads' if key in heads else 'figures' if old.shape[:2] == size else 'scenes'
        if key not in done:
            new = picture(old, enlarged(folder, old), 12)
            if kind == 'heads':
                if rid in SCRAP:
                    x, y, w, h = SCRAP[rid]
                    part = heads[key][y:y + h, x:x + w]
                    part[g(part.min(2), 1) > 95] = paper[y:y + h, x:x + w][g(part.min(2), 1) > 95]
                new[..., 3] = 255 * cut_faces.cover([heads[key]], paper, 0)
            elif kind == 'figures':
                new = standing(old, new)
            else:
                # Drawn at a third of its size in small windows.
                new[..., :3] = g(new[..., :3], (.6, .6, 0))
            done[key] = new
        out[kind].append((rid, slot, old, done[key]))
    return out


def main():
    folder, out, *only = sys.argv[1:]
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    entries = load_res('game/DATA/Interface/DEFAULT.RES')
    entries = entries[0] if isinstance(entries, tuple) else entries
    if not only or 'messages' in only:
        for name, pictures in messages(folder).items():
            sheet(pictures, out, name, 88)
            print(name, len(pictures), sum((out / f'{name}.{x}').stat().st_size for x in ('jpg', 'png', 'txt')) // 1024, 'KB')
    ground = next(rgba(e.images[0][1]) for e in entries if e.id == campaign.MAP)
    ground, new_map = enlarged(folder, ground), np.asarray(Image.open('engine/art/remade/astra/map.png').convert('RGB'))
    for name, (strength, ids) in GROUPS.items():
        if only and name not in only:
            continue
        pictures = []
        for e in entries:
            if e.tag != ids if isinstance(ids, str) else e.id not in ids:
                continue
            images = [(k, rgba(im)) for k, im in e.images if im.h > 1 and im.w > 1 and ONLY.get(e.id, k) == k]
            if e.id in SEALS:
                blob, sign, dy = SEALS[e.id]
                new = [(k, a, seal(a, blob, sign or CHECK.get(k, ''), dy)) for k, a in images]
            elif e.id in campaign.SHIELDS:
                new = [(k, a, campaign.shield(*a.shape[:2])) for k, a in images]
            elif e.id in campaign.CROSSROADS:
                new = [(k, a, campaign.crossroads(*a.shape[:2], k)) for k, a in images]
            elif e.id in campaign.ARMIES:
                new = [(k, a, campaign.army(e.id, a, enlarged(folder, a), ground, new_map, smoothed)) for k, a in images]
            elif e.id == 0x21:
                new = [(k, a, splash(a, enlarged(folder, a))) for k, a in images]
            else:
                new = states(images, strength, folder)
            pictures += [(e.id, *p) for p in new]
        sheet(pictures, out, name)
        print(name, len(pictures), sum((out / f'{name}.{x}').stat().st_size for x in ('jpg', 'png', 'txt')) // 1024, 'KB')


if __name__ == '__main__':
    main()
