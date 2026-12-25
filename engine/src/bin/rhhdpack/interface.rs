//! `--interface`: the pictures and fonts of the menus, the HUD and the loading screens.
use super::{Args, batch_image, color_fix, scale_once, upscaler};
use anyhow::{Context, Result};
use rhviewer::formats::backdrop::read_images;
use rhviewer::formats::bfn::BitmapFont;
use rhviewer::formats::sres::ResArchive;
use rhviewer::gamedata::GameData;
use rhviewer::hdinterface::{self, opaque_rgba};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const PAD: usize = 8;
/// Width of the sheet the glyphs of a font are laid out on.
const SHEET: usize = 1024;

enum Source {
    Picture(u32, u32, Vec<u8>),
    Font(Box<BitmapFont>),
}

fn files(dir: &Path, ext: &[&str], out: &mut Vec<PathBuf>) -> Result<()> {
    for f in std::fs::read_dir(dir)? {
        let p = f?.path();
        if p.is_dir() {
            files(&p, ext, out)?;
        } else if p.extension().is_some_and(|x| ext.iter().any(|e| x.eq_ignore_ascii_case(e))) {
            out.push(p);
        }
    }
    Ok(())
}

/// Every distinct picture and font, by the pack file it goes to.
fn sources(gd: &GameData, root: &Path) -> Result<BTreeMap<PathBuf, Source>> {
    let mut out = BTreeMap::new();
    let mut add = |w: u32, h: u32, rgba: Vec<u8>| {
        if w * h > 1 {
            out.insert(hdinterface::path(root, w, h, &rgba), Source::Picture(w, h, rgba));
        }
    };
    let level_res = gd.find_lang(&["Text", "Level.res"]);
    for p in [Some(gd.require(&["DATA", "Interface", "DEFAULT.RES"])?), level_res].into_iter().flatten() {
        for e in ResArchive::parse(&std::fs::read(&p)?)?.entries {
            for (_, img) in e.body.images() {
                add(img.width.into(), img.height.into(), img.decode_rgba()?);
            }
        }
    }
    // Backdrop-like files: loading and start pictures, minimaps.
    let mut packed = Vec::new();
    files(&gd.require(&["DATA", "Interface"])?, &["pak", "sxt"], &mut packed)?;
    files(&gd.require(&["DATA", "Levels"])?, &["min"], &mut packed)?;
    for part in ["Interface", "Levels"] {
        if let Some(dir) = gd.find_lang(&[part]) {
            files(&dir, &["pak", "sxt", "min"], &mut packed)?;
        }
    }
    for p in packed {
        for img in read_images(&std::fs::read(&p)?).with_context(|| format!("reading {}", p.display()))? {
            add(img.width, img.height, opaque_rgba(&img.pixels));
        }
    }
    let mut fonts = Vec::new();
    files(&gd.require(&["DATA", "Interface", "Fonts"])?, &["bfn", "fnt"], &mut fonts)?;
    for p in fonts {
        let f = BitmapFont::parse(&std::fs::read(&p)?).with_context(|| format!("reading {}", p.display()))?;
        out.insert(hdinterface::path(root, f.strip_width, f.height, &f.strip_rgba), Source::Font(Box::new(f)));
    }
    Ok(out)
}

/// The key green the engine clears from pictures too ([`rhviewer::ui`]).
fn empty(p: &[u8]) -> bool {
    p[3] != 255 || p[1] >= 160 && p[0] <= 16 && p[2] <= 16
}

/// Picture `rgba` with a border and with its colours grown into its see-through parts, so that the key never
/// reaches the model.
fn paint(w: usize, h: usize, rgba: &[u8]) -> (usize, usize, Vec<u8>) {
    let (pw, ph) = (w + 2 * PAD, h + 2 * PAD);
    let mut out = vec![64; pw * ph * 3];
    let mut known = vec![false; pw * ph];
    let mut frontier = Vec::new();
    for (i, p) in rgba.chunks_exact(4).enumerate().filter(|(_, p)| !empty(p)) {
        let j = (i / w + PAD) * pw + i % w + PAD;
        out[3 * j..3 * j + 3].copy_from_slice(&p[..3]);
        known[j] = true;
        frontier.push(j);
    }
    for _ in 0..PAD {
        for j in std::mem::take(&mut frontier) {
            let (x, y) = (j % pw, j / pw);
            for (ok, n) in [(x > 0, j.wrapping_sub(1)), (x + 1 < pw, j + 1), (y > 0, j.wrapping_sub(pw)), (y + 1 < ph, j + pw)] {
                if ok && !known[n] {
                    known[n] = true;
                    out.copy_within(3 * j..3 * j + 3, 3 * n);
                    frontier.push(n);
                }
            }
        }
    }
    (pw, ph, out)
}

/// Colours from the model, opacity from Scale2x of the original: edges stay clean and shadows stay shadows.
fn picture(w: usize, h: usize, rgba: &[u8], hd: &[u8]) -> Vec<u8> {
    let alpha = |x: isize, y: isize| {
        if x as usize >= w || y as usize >= h {
            return None;
        }
        let p = &rgba[4 * (y as usize * w + x as usize)..][..4];
        Some(if p[3] == 255 && empty(p) { 0 } else { p[3] })
    };
    let stride = 2 * (w + 2 * PAD);
    let mut out = vec![0; 16 * w * h];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let a = alpha(x, y).unwrap();
            // Outside counts as more of the same: a picture that fills its box keeps square corners.
            let at = |x, y| alpha(x, y).unwrap_or(a);
            let (u, d, l, r) = (at(x, y - 1), at(x, y + 1), at(x - 1, y), at(x + 1, y));
            for (i, (p, q)) in [(u, l), (u, r), (d, l), (d, r)].into_iter().enumerate() {
                let a = if u != d && l != r && p == q { p } else { a };
                let (sx, sy) = (2 * x as usize + i % 2, 2 * y as usize + i / 2);
                let to = &mut out[4 * (sy * 2 * w + sx)..][..4];
                if a == 255 {
                    to[..3].copy_from_slice(&hd[3 * ((sy + 2 * PAD) * stride + sx + 2 * PAD)..][..3]);
                }
                to[3] = a;
            }
        }
    }
    out
}

/// Where each glyph of `f` lies on the sheet, and the sheet size.
fn cells(f: &BitmapFont) -> (Vec<(usize, usize, usize, usize)>, usize, usize) {
    let mut glyphs: Vec<_> = f.glyphs().filter(|g| g.width > 0).map(|g| (g.x as usize, g.width as usize)).collect();
    glyphs.sort_unstable();
    glyphs.dedup();
    let step = f.height as usize + 2 * PAD;
    let (mut x, mut y) = (0, 0);
    let mut out = Vec::new();
    for (gx, gw) in glyphs {
        if x > 0 && x + gw + 2 * PAD > SHEET {
            (x, y) = (0, y + step);
        }
        out.push((gx, gw, x + PAD, y + PAD));
        x += gw + 2 * PAD;
    }
    let w = out.iter().map(|c| c.2 + c.1 + PAD).max().unwrap_or(1).max(64);
    (out, w, y + step)
}

/// The opacity of every glyph, white on black, well apart.
fn font_sheet(f: &BitmapFont) -> (usize, usize, Vec<u8>) {
    let (cells, w, h) = cells(f);
    let mut out = vec![0; w * h * 3];
    for (gx, gw, x, y) in cells {
        for dy in 0..f.height as usize {
            for dx in 0..gw {
                let a = f.strip_rgba[4 * (dy * f.strip_width as usize + gx + dx) + 3];
                out[3 * ((y + dy) * w + x + dx)..][..3].fill(a);
            }
        }
    }
    (w, h, out)
}

fn font(f: &BitmapFont, hd: &[u8]) -> Vec<u8> {
    let (cells, w, _) = cells(f);
    let sw = f.strip_width as usize;
    let mut out = vec![0; f.strip_rgba.len() * 4];
    for (gx, gw, x, y) in cells {
        for dy in 0..2 * f.height as usize {
            for dx in 0..2 * gw {
                let to = &mut out[4 * (dy * 2 * sw + 2 * gx + dx)..][..4];
                to[..3].copy_from_slice(&f.strip_rgba[4 * (dy / 2 * sw + gx + dx / 2)..][..3]);
                let p = &hd[3 * ((2 * y + dy) * 2 * w + 2 * x + dx)..][..3];
                to[3] = (p.iter().map(|&v| u32::from(v)).sum::<u32>() / 3) as u8;
            }
        }
    }
    out
}

pub(super) fn run(a: &Args, gd: &GameData, root: &Path) -> Result<()> {
    let builtin = a.upscaler.as_deref() == Some(Path::new("builtin"));
    let tool = if a.batch.is_some() || a.list || builtin { None } else { Some(upscaler(a)?) };
    let name = if builtin { "builtin".into() } else { format!("{}-{}-fix={}", a.model, a.model_scale, !a.no_color_fix) };
    let tag = crc32fast::hash(name.as_bytes());
    let all = sources(gd, root)?;
    let (mut present, mut built, mut waiting) = (0, 0, 0);
    for (path, source) in &all {
        if hdinterface::tag(path).is_some_and(|t| a.list || t == tag) {
            present += 1;
            continue;
        }
        if a.list {
            waiting += 1;
            continue;
        }
        let (w, h, rgb) = match source {
            Source::Picture(w, h, rgba) => paint(*w as usize, *h as usize, rgba),
            Source::Font(f) => font_sheet(f),
        };
        let hd = match (&a.batch, &tool) {
            (Some(batch), _) => batch_image(batch, &a.model, w as u32, h as u32, &rgb)?,
            (None, Some(tool)) => Some(scale_once(a, tool, &root.join("Interface/work"), w as u32, h as u32, &rgb)?),
            (None, None) => Some(super::characters::builtin(&rgb, w, h)),
        };
        let Some(mut hd) = hd else {
            waiting += 1;
            continue;
        };
        let out = match source {
            Source::Picture(pw, ph, rgba) => {
                if !a.no_color_fix {
                    color_fix(&mut hd, &rgb, w as u32, h as u32, 2);
                }
                picture(*pw as usize, *ph as usize, rgba, &hd)
            }
            Source::Font(f) => font(f, &hd),
        };
        hdinterface::save(path, tag, &out)?;
        built += 1;
    }
    println!("{} pictures and fonts: {present} already built, {built} added, {waiting} not built", all.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_stay_out_of_the_model_and_opacity_stays_exact() {
        let (red, key, shadow) = ([200, 0, 0, 255], [0, 255, 0, 255], [0, 0, 0, 96]);
        let rgba = [red, key, shadow].concat();
        let (w, h, rgb) = paint(3, 1, &rgba);
        assert_eq!((w, h), (3 + 2 * PAD, 1 + 2 * PAD));
        assert!(rgb.chunks_exact(3).all(|p| p == [200, 0, 0] || p == [64; 3]));
        let out = picture(3, 1, &rgba, &vec![7; w * h * 12]);
        let row = [[7, 7, 7, 255], [7, 7, 7, 255], [0; 4], [0; 4], [0, 0, 0, 96], [0, 0, 0, 96]].concat();
        assert_eq!(out, row.repeat(2));
    }
}
