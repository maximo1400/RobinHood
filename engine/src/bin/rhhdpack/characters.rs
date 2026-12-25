//! Character selection, padded colour atlases and a separate categorical Scale2x mask.
use super::{Args, batch_image, box_down, color_fix, run_model, upscaler};
use anyhow::{Context, Result, ensure};
use rhviewer::formats::bank::SpriteBank;
use rhviewer::formats::rhs::Rhs;
use rhviewer::formats::{KEY_SHADOW, KEY_TRANSPARENT, KEY_TRANSPARENT_ALT, rgb565_to_rgb888};
use rhviewer::gamedata::GameData;
use rhviewer::hdcharacters::{self, GROUP, Group, source_crc};
use rhviewer::hdpack::{read_png_rgb_sized, write_png_rgb};
use rhviewer::occlusion::rgb565;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const HEROES: [&str; 6] = [
    "RobinHood",
    "LittleJohn",
    "LadyMarian",
    "Friar Tuck",
    "Stuteley",
    "WillScarlet",
];
const PAD: usize = 6;
const SIDE: usize = 1024;

fn selected(gd: &GameData, names: &[String]) -> Result<Vec<u32>> {
    let mut paths = BTreeSet::new();
    for name in names {
        let folders: &[[&str; 2]] = if name.eq_ignore_ascii_case("all") {
            &[["Characters", ""]]
        } else if name.eq_ignore_ascii_case("scenery") {
            &[["Animations", "Day"], ["Animations", "Fog"], ["Animations", "Night"]]
        } else {
            &[]
        };
        if !folders.is_empty() {
            for [kind, mode] in folders {
                let dir = gd.require(&["DATA", kind])?;
                let dir = if mode.is_empty() { dir } else { gd.require(&["DATA", kind, mode])? };
                for file in std::fs::read_dir(dir)? {
                    let path = file?.path();
                    if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("rhs")) {
                        paths.insert(path);
                    }
                }
            }
        } else {
            let stems = if name.eq_ignore_ascii_case("heroes") {
                &HEROES[..]
            } else {
                &[name.as_str()][..]
            };
            for stem in stems {
                ensure!(!stem.contains(['/', '\\']), "expected a Characters/*.rhs stem");
                paths.insert(
                    gd.character_path(stem)
                        .with_context(|| format!("no Characters/{stem}.rhs"))?,
                );
            }
        }
    }
    let mut ids = BTreeSet::new();
    for path in paths {
        let rhs = Rhs::parse(&std::fs::read(&path)?).with_context(|| format!("reading {}", path.display()))?;
        for obj in rhs.objects {
            for group in obj.groups {
                ids.extend(group.frames.into_iter().map(|f| f.bank_frame));
            }
        }
    }
    Ok(ids.into_iter().collect())
}

struct Frame {
    id: u32,
    w: usize,
    h: usize,
    px: Vec<u16>,
    crc: u32,
    x: usize,
    y: usize,
}

/// Shelf packing, tallest first. Return the number placed and the occupied rectangle.
fn place(frames: &mut [Frame]) -> (usize, usize, usize) {
    let (mut x, mut y, mut width, mut height) = (0, 0, 0, 0);
    for (i, f) in frames.iter_mut().enumerate() {
        let (w, h) = (f.w + 2 * PAD, f.h + 2 * PAD);
        if x + w > SIDE {
            x = 0;
            y = height;
        }
        if y + h > SIDE {
            return (i, width, height);
        }
        (f.x, f.y) = (x + PAD, y + PAD);
        x += w;
        width = width.max(x);
        height = height.max(y + h);
    }
    (frames.len(), width, height)
}

// No blue or green keys in model input. Grow solid colours into the surround,
// including across the frame boundary, so interpolation sees real edge colours.
fn paint(f: &Frame, rgb: &mut [u8], stride: usize) {
    let w = f.w + PAD * 2;
    let h = f.h + PAD * 2;
    let mut colours = vec![KEY_TRANSPARENT; w * h];
    let mut frontier = Vec::new();
    for (i, &c) in f.px.iter().enumerate() {
        if !matches!(c, KEY_TRANSPARENT | KEY_SHADOW) {
            let j = (i / f.w + PAD) * w + i % f.w + PAD;
            colours[j] = c;
            frontier.push(j);
        }
    }
    let mut start = 0;
    for _ in 0..PAD {
        let end = frontier.len();
        for k in start..end {
            let j = frontier[k];
            for n in [j - 1, j + 1, j - w, j + w] {
                if colours[n] == KEY_TRANSPARENT {
                    colours[n] = colours[j];
                    frontier.push(n);
                }
            }
        }
        start = end;
    }
    for j in frontier {
        let i = ((f.y - PAD + j / w) * stride + f.x - PAD + j % w) * 3;
        rgb[i..i + 3].copy_from_slice(&rgb565_to_rgb888(colours[j]));
    }
}

/// Scale2x on solid/shadow/empty labels only. No intermediate alpha or
/// hallucinated shadow colours, even if the model outputs an exact key.
fn extract(f: &Frame, hd: &[u8], stride: usize) -> Vec<u16> {
    let class = |x: isize, y: isize| {
        if x as usize >= f.w || y as usize >= f.h {
            return KEY_TRANSPARENT;
        }
        match f.px[y as usize * f.w + x as usize] {
            c @ (KEY_SHADOW | KEY_TRANSPARENT) => c,
            _ => 0,
        }
    };
    let mut out = vec![0; 4 * f.w * f.h];
    for y in 0..f.h as isize {
        for x in 0..f.w as isize {
            let (u, d, l, r) = (class(x, y - 1), class(x, y + 1), class(x - 1, y), class(x + 1, y));
            let center = class(x, y);
            for (i, (a, b)) in [(u, l), (u, r), (d, l), (d, r)].into_iter().enumerate() {
                let label = if u != d && l != r && a == b { a } else { center };
                let (sx, sy) = (2 * x as usize + i % 2, 2 * y as usize + i / 2);
                out[sy * 2 * f.w + sx] = if label != 0 {
                    label
                } else {
                    let j = ((2 * f.y + sy) * stride + 2 * f.x + sx) * 3;
                    match rgb565(hd[j], hd[j + 1], hd[j + 2]) {
                        c @ (KEY_SHADOW | KEY_TRANSPARENT | KEY_TRANSPARENT_ALT) => c ^ 1,
                        c => c,
                    }
                };
            }
        }
    }
    out
}

/// Separable Catmull-Rom at quarter-pixel offsets. Non-AI alternative for testing.
fn builtin(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    let pass = |src: &[u8], width: usize, height: usize| {
        let mut out = vec![0; 6 * width * height];
        for y in 0..height {
            for x in 0..width {
                for c in 0..3 {
                    let at = |dx: isize| src[(y * width + x.saturating_add_signed(dx).min(width - 1)) * 3 + c] as i32;
                    for (i, dir) in [-1, 1].into_iter().enumerate() {
                        let v = 111 * at(0) + 29 * at(dir) - 9 * at(-dir) - 3 * at(2 * dir);
                        out[((2 * x + i) * height + y) * 3 + c] = ((v + 64) >> 7).clamp(0, 255) as u8;
                    }
                }
            }
        }
        out
    };
    pass(&pass(rgb, w, h), h, 2 * w)
}

fn upscale(
    a: &Args,
    tool: Option<&(PathBuf, PathBuf)>,
    root: &Path,
    rgb: &[u8],
    w: usize,
    h: usize,
) -> Result<Option<Vec<u8>>> {
    if let Some(batch) = &a.batch {
        let (w, h) = (w as u32, h as u32);
        let Some(mut hd) = batch_image(batch, &a.model, w, h, rgb)? else {
            return Ok(None);
        };
        if !a.no_color_fix {
            color_fix(&mut hd, rgb, w, h, 2);
        }
        return Ok(Some(hd));
    }
    let Some(tool) = tool else {
        return Ok(Some(builtin(rgb, w, h)));
    };
    let work = root.join("Characters/work");
    std::fs::create_dir_all(&work)?;
    let (input, output) = (work.join("input.png"), work.join("output.png"));
    let (w, h, s) = (w as u32, h as u32, a.model_scale);
    write_png_rgb(&input, w, h, rgb, png::Compression::Fast)?;
    if output.exists() {
        std::fs::remove_file(&output)?;
    }
    run_model(a, tool, &input, &output)?;
    let scaled = read_png_rgb_sized(&output, (w * s, h * s))?;
    let (_, _, mut hd) = box_down(&scaled, w * s, h * s, s / 2);
    if !a.no_color_fix {
        color_fix(&mut hd, rgb, w, h, 2);
    }
    if !a.keep_work {
        std::fs::remove_file(input)?;
        std::fs::remove_file(output)?;
    }
    Ok(Some(hd))
}

pub(super) fn run(a: &Args, gd: &GameData, root: &Path) -> Result<()> {
    let start = Instant::now();
    let bank = SpriteBank::open_game(gd)?;
    let ids = selected(gd, &a.characters)?;
    let tool = if a.list || a.batch.is_some() || a.upscaler.as_deref() == Some(Path::new("builtin")) {
        None
    } else {
        Some(upscaler(a)?)
    };
    let name = if tool.is_some() || a.batch.is_some() {
        format!("{}-{}-fix={}", a.model, a.model_scale, !a.no_color_fix)
    } else {
        "builtin".into()
    };
    let tag = crc32fast::hash(name.as_bytes());
    let mut pixels = 0u64;
    let mut atlas = 0u64;
    let mut present = 0;
    let mut bytes = 0;
    let mut built = 0;
    let mut queued = 0;
    let mut model_time = 0.0;
    let groups = ids.chunk_by(|a, b| a / GROUP == b / GROUP);
    for group in groups {
        let first = group[0] / GROUP * GROUP;
        let path = hdcharacters::path(root, first);
        let old = Group::open(&path)?;
        let mut todo = Vec::new();
        for &id in group {
            let (w, h, px) = bank.decode_565(id)?;
            let crc = source_crc(w, h, &px);
            pixels += px.len() as u64;
            if old.matches(id, crc, (!a.list).then_some(tag)) {
                present += 1;
                continue;
            }
            let (w, h) = (w as usize, h as usize);
            ensure!(w + 2 * PAD <= SIDE && h + 2 * PAD <= SIDE, "frame {id} too large");
            todo.push(Frame {
                id,
                w,
                h,
                px,
                crc,
                x: 0,
                y: 0,
            });
        }
        todo.sort_by_key(|f| std::cmp::Reverse(f.h));
        let mut remaining = todo.as_mut_slice();
        let mut frames = BTreeMap::new();
        let mut waiting = 0;
        while !remaining.is_empty() {
            let (n, w, h) = place(remaining);
            let (batch, rest) = remaining.split_at_mut(n);
            remaining = rest;
            atlas += (w * h) as u64;
            if a.list {
                continue;
            }
            let mut rgb = vec![64; w * h * 3];
            for f in batch.iter() {
                paint(f, &mut rgb, w);
            }
            if a.batch.is_none() {
                eprintln!(
                    "{name}: {} / {} frames ready, {n} in {w}x{h} atlas",
                    present + built,
                    ids.len()
                );
            }
            let t = Instant::now();
            let hd = upscale(a, tool.as_ref(), root, &rgb, w, h)?;
            model_time += t.elapsed().as_secs_f64();
            let Some(hd) = hd else {
                waiting += 1;
                continue;
            };
            for f in batch {
                frames.insert(f.id, (f.crc, extract(f, &hd, w * 2)));
            }
            built += n;
        }
        queued += waiting;
        // Store a batch group only when it is complete: a partial one would repack its other
        // frames into different atlases on the next run.
        if waiting > 0 {
            built -= frames.len();
        } else if !frames.is_empty() {
            old.update(&path, first, tag, &frames)?;
        }
        bytes += std::fs::metadata(&path).map_or(0, |m| m.len());
    }
    let bank_px: u64 = bank
        .frames
        .iter()
        .map(|f| u64::from(f.width) * u64::from(f.height))
        .sum();
    println!(
        "{} unique frames ({pixels} px) of {} bank frames ({bank_px} px); {present} already built, {built} added; {atlas} atlas px {}",
        ids.len(),
        bank.frames.len(),
        if a.list { "remaining" } else { "processed" }
    );
    if let Some(batch) = &a.batch {
        println!("{queued} atlases waiting in {}", batch.join("in").display());
    }
    println!(
        "{} bytes in matching group files, {:.2}s total, {:.2}s scaling",
        bytes,
        start.elapsed().as_secs_f64(),
        model_time
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_and_keys_are_independent() {
        let frame = |colour| Frame {
            id: 1,
            w: 3,
            h: 1,
            px: vec![KEY_TRANSPARENT, colour, KEY_SHADOW],
            crc: 0,
            x: 0,
            y: 0,
        };
        let mut frames = [frame(0xf800), frame(0xffff)];
        let (n, w, h) = place(&mut frames);
        assert_eq!(n, 2);
        let mut rgb = vec![64; w * h * 3];
        for f in &frames {
            paint(f, &mut rgb, w);
        }
        let hd = builtin(&rgb, w, h);
        for f in &frames {
            let row = |c| [KEY_TRANSPARENT, KEY_TRANSPARENT, c, c, KEY_SHADOW, KEY_SHADOW];
            assert_eq!(extract(f, &hd, w * 2), row(f.px[1]).repeat(2));
            for key in [KEY_TRANSPARENT, KEY_TRANSPARENT_ALT, KEY_SHADOW] {
                let fake = rgb565_to_rgb888(key).repeat(w * h * 4);
                assert_eq!(extract(f, &fake, w * 2), row(key ^ 1).repeat(2));
            }
        }
    }

    #[test]
    fn corners_use_subpixel_coverage() {
        let f = Frame {
            id: 0,
            w: 2,
            h: 2,
            px: vec![0, 0, 0, KEY_TRANSPARENT],
            crc: 0,
            x: 0,
            y: 0,
        };
        let out = extract(&f, &[255; 48], 4);
        assert_eq!(out[10], 0xffff);
        assert_eq!(out[11], KEY_TRANSPARENT);
    }
}
