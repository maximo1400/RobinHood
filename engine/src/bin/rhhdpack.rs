//! Build HD background and character packs **[eng]**: 2× AI-upscaled copies of the level backdrops, made on
//! this machine from the player's own game data with an upscaler they download themselves
//! (Real-ESRGAN ncnn-vulkan, `realesrgan-x4plus` model). See `notes/rendering.md` and `hdpack.rs`.
//!
//! ```text
//! rhhdpack [--levels L1,L2,... | --all | --characters heroes|all|scenery|NAME,... | --interface] [--data GAME_DIR] [--out PACK_ROOT]
//!          [--upscaler PATH] [--models DIR] [--model NAME] [--model-scale N]
//!          [--tile N] [--gpu ID] [--margin PX] [--compression fast|balanced|high] [--keep-work]
//!          [--no-color-fix] [--detail 0..1] [--texture 0..2] [--batch DIR] [--list]
//! ```
//!
//! `--batch DIR` runs no upscaler. It writes the images the model still has to do to `DIR/in` and
//! builds whatever already has its 2x result in `DIR/out` under the same name, so the model can run
//! elsewhere (`tools/colab/`): run it, upscale `in` to `out`, run it again.
//!
//! A level entry is a backdrop (`Day/Lincoln`), a level name (`Lincoln`: every lighting variant)
//! or a mission (`H01_Lin_VL`: the backdrop that mission loads). The upscaler is `--upscaler`, else
//! `$RH_UPSCALER`, else `realesrgan-ncnn-vulkan` on `PATH`; models are `--models`, else
//! `$RH_UPSCALER_MODELS`, else `<upscaler dir>/models`. The pack root is `--out`, else `$RH_HD_DIR`,
//! else `<data_dir>/hd`.
//!
//! Each 1024-px tile is cropped with a `--margin` of real neighbour pixels (edge-replicated at the
//! map border), upscaled ×4 by the model, box-filtered down to ×2, colour-fixed (its low
//! frequencies replaced by the original's, see [`color_fix`]), textured where too soft ([`texture`]) and cut to the tile plus a 2-texel
//! border, so neighbouring tiles agree at their seams. Finished tiles are skipped on the
//! next run (resumable); a changed game file makes the pack stale and it is rebuilt.

use anyhow::{Context, Result, bail};
use rhviewer::formats::backdrop::{Image565, read_backdrop};
use rhviewer::formats::mission::Mission;
use rhviewer::formats::rgb565_to_rgb888;
use rhviewer::gamedata::GameData;
use rhviewer::hdpack::{
    self, HD_BORDER, HD_SCALE, Manifest, SourceId, TileRect, png_size, read_png_rgb, read_png_rgb_sized, tile_grid,
    write_png_rgb,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

#[path = "rhhdpack/characters.rs"]
mod characters;
#[path = "rhhdpack/interface.rs"]
mod interface;
#[path = "rhhdpack/texture.rs"]
mod texture;

const DEFAULT_MODEL: &str = "realesrgan-x4plus";
/// By eye: more looks noisy, less leaves soil and stone smooth.
const DEFAULT_TEXTURE: f32 = 0.45;
const UPSCALER_EXE: &str = if cfg!(windows) { "realesrgan-ncnn-vulkan.exe" } else { "realesrgan-ncnn-vulkan" };

struct Args {
    data: PathBuf,
    levels: Vec<String>,
    characters: Vec<String>,
    all: bool,
    out: Option<PathBuf>,
    upscaler: Option<PathBuf>,
    models: Option<PathBuf>,
    model: String,
    model_scale: u32,
    tile: Option<u32>,
    gpu: Option<String>,
    margin: u32,
    compression: png::Compression,
    keep_work: bool,
    no_color_fix: bool,
    list: bool,
    batch: Option<PathBuf>,
    interface: bool,
    detail: f32,
    texture: f32,
}

impl Args {
    /// What the finished pixels depend on; packs built with another one are rebuilt.
    fn build_name(&self) -> String {
        let fix = if self.no_color_fix { "none".into() } else { format!("detail={},texture={}", self.detail, self.texture) };
        format!("{}-{}-{fix}", self.model, self.model_scale)
    }
}

fn usage() -> &'static str {
    "usage: rhhdpack [--levels L1,L2,... | --all | --characters heroes|all|scenery|NAME,... | --interface] [--data GAME_DIR] [--out PACK_ROOT] [--upscaler PATH] \
     [--models DIR] [--model NAME] [--model-scale N] [--tile N] [--gpu ID] [--margin PX] \
     [--compression fast|balanced|high] [--keep-work] [--no-color-fix] [--detail 0..1] [--texture 0..2] [--batch DIR] [--list]"
}

fn parse_args() -> Result<Args> {
    let mut a = Args {
        data: PathBuf::from("../game"),
        levels: Vec::new(),
        characters: Vec::new(),
        all: false,
        out: None,
        upscaler: None,
        models: None,
        model: DEFAULT_MODEL.to_string(),
        model_scale: 4,
        tile: None,
        gpu: None,
        margin: 32,
        compression: png::Compression::Balanced,
        keep_work: false,
        no_color_fix: false,
        list: false,
        batch: None,
        interface: false,
        detail: 1.0,
        texture: DEFAULT_TEXTURE,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().with_context(|| format!("{arg} needs a value\n{}", usage()));
        match arg.as_str() {
            "--data" => a.data = val()?.into(),
            "--characters" => a.characters.extend(val()?.split(',').map(str::trim).map(String::from)),
            "--levels" => a.levels.extend(val()?.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from)),
            "--all" => a.all = true,
            "--detail" => a.detail = val()?.parse()?,
            "--texture" => a.texture = val()?.parse()?,
            "--interface" => a.interface = true,
            "--out" => a.out = Some(val()?.into()),
            "--upscaler" => a.upscaler = Some(val()?.into()),
            "--models" => a.models = Some(val()?.into()),
            "--model" => a.model = val()?,
            "--model-scale" => a.model_scale = val()?.parse()?,
            "--tile" => a.tile = Some(val()?.parse()?),
            "--gpu" => a.gpu = Some(val()?),
            "--margin" => a.margin = val()?.parse()?,
            "--compression" => {
                a.compression = match val()?.as_str() {
                    "fast" => png::Compression::Fast,
                    "balanced" => png::Compression::Balanced,
                    "high" => png::Compression::High,
                    o => bail!("unknown compression {o:?} (fast, balanced, high)"),
                }
            }
            "--keep-work" => a.keep_work = true,
            "--no-color-fix" => a.no_color_fix = true,
            "--batch" => a.batch = Some(val()?.into()),
            "--list" => a.list = true,
            "-h" | "--help" => {
                println!("{}", usage());
                std::process::exit(0);
            }
            o => bail!("unknown argument {o:?}\n{}", usage()),
        }
    }
    if a.model_scale < HD_SCALE || a.model_scale % HD_SCALE != 0 {
        bail!("--model-scale {} must be a multiple of {HD_SCALE}", a.model_scale);
    }
    if !(0.0..=1.0).contains(&a.detail) {
        bail!("--detail {} must be from 0 to 1", a.detail);
    }
    if !(0.0..=2.0).contains(&a.texture) {
        bail!("--texture {} must be from 0 to 2", a.texture);
    }
    if !a.characters.is_empty() && (a.all || !a.levels.is_empty()) {
        bail!("use --characters separately from --levels or --all");
    }
    if a.interface && (a.all || !a.levels.is_empty() || !a.characters.is_empty()) {
        bail!("use --interface on its own");
    }
    if a.characters.is_empty() && !a.interface && !a.all && a.levels.is_empty() && !a.list {
        bail!("nothing to do: pass --levels, --all or --characters\n{}", usage());
    }
    Ok(a)
}

/// Every `.map` backdrop under `DATA/Levels/` (mode folders and the root).
fn all_backdrops(gd: &GameData) -> Result<Vec<PathBuf>> {
    let levels = gd.require(&["DATA", "Levels"])?;
    let mut out = Vec::new();
    let mut dirs = vec![levels.clone()];
    for e in std::fs::read_dir(&levels)?.flatten() {
        if e.path().is_dir() {
            dirs.push(e.path());
        }
    }
    for d in dirs {
        for e in std::fs::read_dir(&d)?.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map")) {
                out.push(p);
            }
        }
    }
    out.sort_by_key(|p| hdpack::source_key(p).to_ascii_lowercase());
    Ok(out)
}

/// Backdrop files named by one `--levels` entry.
fn resolve(gd: &GameData, all: &[PathBuf], spec: &str) -> Result<Vec<PathBuf>> {
    let spec = spec.strip_suffix(".map").unwrap_or(spec);
    if let Some((dir, stem)) = spec.split_once('/') {
        let p = gd
            .find(&["DATA", "Levels", dir, &format!("{stem}.map")])
            .with_context(|| format!("no backdrop DATA/Levels/{dir}/{stem}.map"))?;
        return Ok(vec![p]);
    }
    let mission = spec.strip_suffix(".rhm").unwrap_or(spec);
    if let Some(p) = gd.find(&["DATA", "Levels", &format!("{mission}.rhm")]) {
        let m = Mission::parse(&std::fs::read(&p)?).with_context(|| format!("parsing {}", p.display()))?;
        let b = gd
            .backdrop_path(&m.level, m.mode)
            .with_context(|| format!("no backdrop for mission {mission} (level {}, mode {:#x})", m.level, m.mode))?;
        return Ok(vec![b]);
    }
    let v: Vec<PathBuf> = all
        .iter()
        .filter(|p| p.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(spec)))
        .cloned()
        .collect();
    if v.is_empty() {
        bail!("{spec:?} is not a backdrop (Day/Lincoln), a level name (Lincoln) or a mission (H01_Lin_VL)");
    }
    Ok(v)
}

fn find_on_path(exe: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(exe)).find(|p| p.is_file()))
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Locate the upscaler and its model folder, with a clear message when absent.
fn upscaler(a: &Args) -> Result<(PathBuf, PathBuf)> {
    let help = "Download Real-ESRGAN ncnn-vulkan (https://github.com/xinntao/Real-ESRGAN/releases, \
                realesrgan-ncnn-vulkan-*-ubuntu/windows/macos.zip) yourself, unpack it, and pass \
                --upscaler /path/to/realesrgan-ncnn-vulkan (or set RH_UPSCALER, or put it on PATH).";
    let exe = match a.upscaler.clone().or_else(|| env_path("RH_UPSCALER")) {
        Some(p) if p.is_file() => p,
        Some(p) => bail!("upscaler {} not found. {help}", p.display()),
        None => find_on_path(UPSCALER_EXE).with_context(|| format!("{UPSCALER_EXE} not found on PATH. {help}"))?,
    };
    let models = a
        .models
        .clone()
        .or_else(|| env_path("RH_UPSCALER_MODELS"))
        .unwrap_or_else(|| exe.parent().unwrap_or(Path::new(".")).join("models"));
    let param = models.join(format!("{}.param", a.model));
    if !param.is_file() || !models.join(format!("{}.bin", a.model)).is_file() {
        bail!(
            "model {} not found in {} (expected {}.param/.bin; pass --models DIR or set RH_UPSCALER_MODELS)",
            a.model,
            models.display(),
            a.model
        );
    }
    Ok((exe, models))
}

fn run_model(a: &Args, tool: &(PathBuf, PathBuf), input: &Path, output: &Path) -> Result<()> {
    let mut cmd = Command::new(&tool.0);
    cmd.arg("-i").arg(input).arg("-o").arg(output).arg("-n").arg(&a.model).arg("-m").arg(&tool.1);
    cmd.arg("-s").arg(a.model_scale.to_string()).arg("-f").arg("png");
    if let Some(t) = a.tile {
        cmd.arg("-t").arg(t.to_string());
    }
    if let Some(g) = &a.gpu {
        cmd.arg("-g").arg(g);
    }
    let st = cmd.status().with_context(|| format!("running {}", tool.0.display()))?;
    if !st.success() {
        bail!("{} failed ({st})", tool.0.display());
    }
    Ok(())
}

/// Run the model on one image and reduce the result to 2x.
fn scale_once(a: &Args, tool: &(PathBuf, PathBuf), work: &Path, w: u32, h: u32, rgb: &[u8]) -> Result<Vec<u8>> {
    std::fs::create_dir_all(work)?;
    let (input, output) = (work.join("input.png"), work.join("output.png"));
    write_png_rgb(&input, w, h, rgb, png::Compression::Fast)?;
    if output.exists() {
        std::fs::remove_file(&output)?;
    }
    run_model(a, tool, &input, &output)?;
    let s = a.model_scale;
    let scaled = read_png_rgb_sized(&output, (w * s, h * s))?;
    if !a.keep_work {
        std::fs::remove_file(input)?;
        std::fs::remove_file(output)?;
    }
    Ok(box_down(&scaled, w * s, h * s, s / HD_SCALE).2)
}

/// `--batch`: the finished 2x image for `rgb`, or `None` after queueing it in `DIR/in`. Files are
/// named by content, so the second run finds them whatever else changed.
fn batch_image(dir: &Path, model: &str, w: u32, h: u32, rgb: &[u8]) -> Result<Option<Vec<u8>>> {
    let name = format!("{w}x{h}-{:08x}.png", crc32fast::hash(rgb));
    let (input, output) = (dir.join("in").join(&name), dir.join("out").join(model).join(&name));
    if output.is_file() {
        let hd = read_png_rgb_sized(&output, (w * HD_SCALE, h * HD_SCALE))
            .with_context(|| format!("batch result {}", output.display()))?;
        return Ok(Some(hd));
    }
    if !input.is_file() {
        std::fs::create_dir_all(dir.join("in"))?;
        // Renamed when complete: an interrupted export must not leave half an image to upscale.
        let part = input.with_extension("part");
        write_png_rgb(&part, w, h, rgb, png::Compression::Fast)?;
        std::fs::rename(&part, &input)?;
    }
    Ok(None)
}

/// Crop tile `t` plus `margin` pixels on every side (edge-replicated outside the map) as RGB.
fn crop_rgb(img: &Image565, t: &TileRect, margin: u32) -> (u32, u32, Vec<u8>) {
    let (cw, ch) = (t.w + 2 * margin, t.h + 2 * margin);
    let mut rgb = Vec::with_capacity((cw * ch * 3) as usize);
    for oy in 0..ch {
        let sy = (t.y as i64 + oy as i64 - margin as i64).clamp(0, img.height as i64 - 1) as u32;
        for ox in 0..cw {
            let sx = (t.x as i64 + ox as i64 - margin as i64).clamp(0, img.width as i64 - 1) as u32;
            rgb.extend_from_slice(&rgb565_to_rgb888(img.pixels[(sy * img.width + sx) as usize]));
        }
    }
    (cw, ch, rgb)
}

/// Box-filter `rgb` (`w × h`) down by integer factor `f`.
fn box_down(rgb: &[u8], w: u32, h: u32, f: u32) -> (u32, u32, Vec<u8>) {
    if f == 1 {
        return (w, h, rgb.to_vec());
    }
    let (ow, oh) = (w / f, h / f);
    let n = f * f;
    let mut out = Vec::with_capacity((ow * oh * 3) as usize);
    for y in 0..oh {
        for x in 0..ow {
            let mut s = [0u32; 3];
            for dy in 0..f {
                let row = ((y * f + dy) * w + x * f) as usize * 3;
                for dx in 0..f as usize {
                    for c in 0..3 {
                        s[c] += rgb[row + dx * 3 + c] as u32;
                    }
                }
            }
            out.extend(s.iter().map(|&v| ((v + n / 2) / n) as u8));
        }
    }
    (ow, oh, out)
}

/// Separable box blur of radius `r`, applied twice (close to a Gaussian), on `f32` RGB planes.
fn blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut a = src.to_vec();
    let mut b = vec![0f32; a.len()];
    let n = (2 * r + 1) as f32;
    for _ in 0..2 {
        for (horizontal, len, lines) in [(true, w, h), (false, h, w)] {
            for line in 0..lines {
                let at = |i: usize| if horizontal { (line * w + i) * 3 } else { (i * w + line) * 3 };
                for c in 0..3 {
                    let get = |i: isize| a[at(i.clamp(0, len as isize - 1) as usize) + c];
                    let mut acc: f32 = (-(r as isize)..=r as isize).map(get).sum();
                    for i in 0..len {
                        b[at(i) + c] = acc / n;
                        acc += get(i as isize + r as isize + 1) - get(i as isize - r as isize);
                    }
                }
            }
            std::mem::swap(&mut a, &mut b);
        }
    }
    a
}

/// Colours, lost grain and finer texture from the original, for a `2w × 2h` result of the model.
fn finish(a: &Args, hd: &mut [u8], orig: &[u8], w: u32, h: u32) {
    if a.no_color_fix {
        return;
    }
    color_fix(hd, orig, w, h, HD_SCALE, a.detail);
    if a.detail > 0.0 {
        // The first pass is spread between pixels and so falls short of the finest detail.
        color_fix(hd, orig, w, h, HD_SCALE, a.detail);
    }
    if a.texture > 0.0 {
        texture::add(hd, orig, w as usize, h as usize, a.texture);
    }
}

/// Colour fix: the upscaler (x4plus) shifts colours and darkens shadows (about -10 % mean
/// brightness on the Lincoln backdrop). Keep its detail, but replace its low frequencies by the
/// original's: `hd += upsample(blur(orig) - blur(down(hd)))`. `orig` is `w × h`, `hd` is
/// `w·s × h·s`.
///
/// The model also takes fine grain (soil, straw, stone) for noise and smooths it away. `detail` puts back that
/// share of what the result, brought down to the original's size, lacks: at 1 it averages to the original, with
/// the model's finer edges inside each pixel.
fn color_fix(hd: &mut [u8], orig: &[u8], w: u32, h: u32, s: u32, detail: f32) {
    const RADIUS: usize = 4;
    let (_, _, hd1) = box_down(hd, w * s, h * s, s);
    let f = |v: &[u8]| v.iter().map(|&x| x as f32).collect::<Vec<f32>>();
    let lo_o = blur(&f(orig), w as usize, h as usize, RADIUS);
    let lo_h = blur(&f(&hd1), w as usize, h as usize, RADIUS);
    let delta: Vec<f32> = (0..orig.len())
        .map(|i| {
            let low = lo_o[i] - lo_h[i];
            low + detail * (f32::from(orig[i]) - f32::from(hd1[i]) - low)
        })
        .collect();
    let (wi, hi) = (w as i64, h as i64);
    let d = |x: i64, y: i64, c: usize| delta[((y.clamp(0, hi - 1) * wi + x.clamp(0, wi - 1)) * 3) as usize + c];
    texture::lines(hd, (w * s * 3) as usize, |y, line| {
        let v = (y as f32 + 0.5) / s as f32 - 0.5;
        let (y0, fy) = (v.floor() as i64, v - v.floor());
        for x in 0..w * s {
            let u = (x as f32 + 0.5) / s as f32 - 0.5;
            let (x0, fx) = (u.floor() as i64, u - u.floor());
            let o = (x * 3) as usize;
            for c in 0..3 {
                let top = d(x0, y0, c) * (1.0 - fx) + d(x0 + 1, y0, c) * fx;
                let bot = d(x0, y0 + 1, c) * (1.0 - fx) + d(x0 + 1, y0 + 1, c) * fx;
                let add = top * (1.0 - fy) + bot * fy;
                line[o + c] = (line[o + c] as f32 + add).round().clamp(0.0, 255.0) as u8;
            }
        }
    });
}

/// Copy the `w × h` window at (`x`, `y`) out of `rgb` (`stride` pixels wide).
fn cut(rgb: &[u8], stride: u32, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for r in y..y + h {
        let o = ((r * stride + x) * 3) as usize;
        out.extend_from_slice(&rgb[o..o + (w * 3) as usize]);
    }
    out
}

fn dir_size(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("tile_"))
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

fn mb(b: u64) -> f64 {
    b as f64 / (1024.0 * 1024.0)
}

/// Cut tile `t` and its border out of its finished 2x crop (`stride` pixels wide).
fn write_tile(a: &Args, dir: &Path, t: &TileRect, hd: &[u8], stride: u32) -> Result<()> {
    let off = a.margin * HD_SCALE - HD_BORDER;
    let (w, h) = t.hd_size();
    write_png_rgb(&dir.join(t.file_name()), w, h, &cut(hd, stride, off, off, w, h), a.compression)
}

struct Built {
    pixels: u64,
    upscaled_pixels: u64,
    secs: f64,
    bytes: u64,
}

fn build_one(a: &Args, tool: Option<&(PathBuf, PathBuf)>, root: &Path, backdrop: &Path, label: &str) -> Result<Built> {
    let t0 = Instant::now();
    let bytes = std::fs::read(backdrop).with_context(|| format!("reading {}", backdrop.display()))?;
    let id = SourceId::of(&bytes);
    let img = read_backdrop(&bytes).with_context(|| format!("decoding {}", backdrop.display()))?;
    drop(bytes);
    let key = hdpack::source_key(backdrop);
    let dir = hdpack::pack_dir(root, backdrop);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let manifest = Manifest::new(key.clone(), id, img.width, img.height, &a.build_name());
    let tiles = tile_grid(img.width, img.height);
    // A pack built from another file version, layout or model is rebuilt from scratch.
    if let Ok(old) = Manifest::load(&dir) {
        let why = old.mismatch(&manifest).or_else(|| (old.model != manifest.model).then(|| format!("model {} -> {}", old.model, manifest.model)));
        if let Some(why) = why {
            eprintln!("{label}: rebuilding ({why})");
            for e in std::fs::read_dir(&dir)?.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with("tile_") {
                    std::fs::remove_file(e.path())?;
                }
            }
            let _ = std::fs::remove_dir_all(dir.join("work"));
        }
    }
    manifest.write(&dir)?;
    let todo: Vec<&TileRect> = tiles.iter().filter(|t| png_size(&dir.join(t.file_name())) != Some(t.hd_size())).collect();
    eprintln!(
        "{label}: {key} {}x{}, {} tiles, {} to upscale -> {}",
        img.width,
        img.height,
        tiles.len(),
        todo.len(),
        dir.display()
    );
    let mut queued = 0;
    let upscaled_pixels: u64 = todo.iter().map(|t| t.w as u64 * t.h as u64).sum();
    if let Some(batch) = &a.batch {
        for t in &todo {
            let (cw, ch, orig) = crop_rgb(&img, t, a.margin);
            let Some(mut hd) = batch_image(batch, &a.model, cw, ch, &orig)? else {
                queued += 1;
                continue;
            };
            finish(a, &mut hd, &orig, cw, ch);
            write_tile(a, &dir, t, &hd, cw * HD_SCALE)?;
        }
        if queued > 0 {
            eprintln!("{label}: {queued} crop(s) waiting in {}", batch.join("in").display());
        }
    } else if let (Some(tool), false) = (tool, todo.is_empty()) {
        let work = dir.join("work");
        let (win, wout) = (work.join("in"), work.join("out"));
        std::fs::create_dir_all(&win)?;
        std::fs::create_dir_all(&wout)?;
        let m = a.margin;
        let ms = a.model_scale;
        let expect_out = |t: &TileRect| ((t.w + 2 * m) * ms, (t.h + 2 * m) * ms);
        let crop_name = |t: &TileRect| format!("crop_{:02}_{:02}.png", t.col, t.row);
        // Inputs only for tiles whose model output is not already there (an interrupted run).
        let mut inputs = 0;
        for t in &todo {
            let (i, o) = (win.join(crop_name(t)), wout.join(crop_name(t)));
            if png_size(&o) == Some(expect_out(t)) {
                let _ = std::fs::remove_file(&i);
                continue;
            }
            let (cw, ch, rgb) = crop_rgb(&img, t, m);
            write_png_rgb(&i, cw, ch, &rgb, png::Compression::Fast)?;
            inputs += 1;
        }
        if inputs > 0 {
            eprintln!("{label}: upscaling {inputs} crop(s) with {} ({})...", a.model, tool.0.display());
            run_model(a, tool, &win, &wout)?;
        }
        for (k, t) in todo.iter().enumerate() {
            let o = wout.join(crop_name(t));
            let (w, h, rgb) = read_png_rgb(&o).with_context(|| format!("upscaler output for tile {},{}", t.col, t.row))?;
            if (w, h) != expect_out(t) {
                bail!("{}: {w}x{h}, expected {:?} (does --model-scale {ms} match the model?)", o.display(), expect_out(t));
            }
            let (dw, _, mut down) = box_down(&rgb, w, h, ms / HD_SCALE);
            drop(rgb);
            let (cw, ch, orig) = crop_rgb(&img, t, m);
            finish(a, &mut down, &orig, cw, ch);
            write_tile(a, &dir, t, &down, dw)?;
            if !a.keep_work {
                let _ = std::fs::remove_file(&o);
                let _ = std::fs::remove_file(win.join(crop_name(t)));
            }
            eprintln!("{label}: tile {},{} done ({}/{})", t.col, t.row, k + 1, todo.len());
        }
        if !a.keep_work {
            let _ = std::fs::remove_dir(&win);
            let _ = std::fs::remove_dir(&wout);
            let _ = std::fs::remove_dir(&work);
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    let bytes = dir_size(&dir);
    eprintln!("{label}: done in {secs:.1} s, {:.1} MB on disk", mb(bytes));
    Ok(Built { pixels: img.width as u64 * img.height as u64, upscaled_pixels, secs, bytes })
}

fn main() -> Result<()> {
    let a = parse_args()?;
    let gd = GameData::new(&a.data)?;
    let root = a.out.clone().or_else(hdpack::default_root).context("no pack root: pass --out or set RH_HD_DIR")?;
    if !a.characters.is_empty() {
        characters::run(&a, &gd, &root)?;
        texture::report();
        return Ok(());
    }
    if a.interface {
        interface::run(&a, &gd, &root)?;
        texture::report();
        return Ok(());
    }
    let all = all_backdrops(&gd)?;
    let mut targets: Vec<PathBuf> = Vec::new();
    if a.all || (a.list && a.levels.is_empty()) {
        targets = all.clone();
    } else {
        for spec in &a.levels {
            for p in resolve(&gd, &all, spec)? {
                if !targets.contains(&p) {
                    targets.push(p);
                }
            }
        }
    }
    if a.list {
        for p in &targets {
            let img = read_backdrop(&std::fs::read(p)?)?;
            let dir = hdpack::pack_dir(&root, p);
            let status = match hdpack::HdPack::open(&root, p, img.width, img.height) {
                Ok(Some(pack)) => format!("{}/{} tiles, {:.1} MB", pack.present(), pack.tiles.len(), mb(dir_size(&dir))),
                Ok(None) => "not built".to_string(),
                Err(e) => format!("unusable: {e:#}"),
            };
            println!("{:<24} {:>5}x{:<5} {status}", hdpack::source_key(p), img.width, img.height);
        }
        return Ok(());
    }
    let tool = if a.batch.is_some() { None } else { Some(upscaler(&a)?) };
    eprintln!("pack root {}", root.display());
    let t0 = Instant::now();
    let mut done = Vec::new();
    for (i, p) in targets.iter().enumerate() {
        let label = format!("[{}/{}]", i + 1, targets.len());
        done.push((hdpack::source_key(p), build_one(&a, tool.as_ref(), &root, p, &label)?));
    }
    let (px, up, bytes): (u64, u64, u64) =
        done.iter().fold((0, 0, 0), |s, (_, b)| (s.0 + b.pixels, s.1 + b.upscaled_pixels, s.2 + b.bytes));
    let secs = t0.elapsed().as_secs_f64();
    println!("{:<24} {:>10} {:>9} {:>9}", "backdrop", "pixels", "seconds", "MB");
    for (k, b) in &done {
        println!("{k:<24} {:>10} {:>9.1} {:>9.1}", b.pixels, b.secs, mb(b.bytes));
    }
    println!("{:<24} {px:>10} {secs:>9.1} {:>9.1}", "total", mb(bytes));
    texture::report();
    if up > 0 {
        let all_px: u64 = all
            .iter()
            .filter_map(|p| std::fs::read(p).ok())
            .filter_map(|b| read_backdrop(&b).ok())
            .map(|i| i.width as u64 * i.height as u64)
            .sum();
        let rate = up as f64 / secs;
        println!(
            "rate {:.0} kpx/s, {:.2} bytes/px; all {} backdrops ({:.1} Mpx): ~{:.0} min, ~{:.0} MB",
            rate / 1000.0,
            bytes as f64 / px as f64,
            all.len(),
            all_px as f64 / 1e6,
            all_px as f64 / rate / 60.0,
            all_px as f64 * bytes as f64 / px as f64 / (1024.0 * 1024.0)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_brings_the_smoothed_grain_back() {
        // One bright pixel in ten that the "model" flattened completely.
        let (w, h) = (40, 40);
        let orig: Vec<u8> = (0..w * h).flat_map(|i| [if i % 10 == 3 { 160 } else { 80 }; 3]).collect();
        let error = |detail| {
            let mut hd = vec![88; orig.len() * 4];
            color_fix(&mut hd, &orig, w, h, 2, detail);
            let (_, _, down) = box_down(&hd, 2 * w, 2 * h, 2);
            orig.iter().zip(&down).map(|(&a, &b)| u32::from(a.abs_diff(b))).sum::<u32>() / orig.len() as u32
        };
        assert!(error(1.0) < error(0.5) && error(0.5) < error(0.0), "{} {} {}", error(1.0), error(0.5), error(0.0));
    }

    #[test]
    fn batch_queues_then_reads_the_result() {
        let dir = std::env::temp_dir().join(format!("rhhdpack-batch-{}", std::process::id()));
        let rgb = [10, 20, 30, 40, 50, 60];
        assert!(batch_image(&dir, "m", 2, 1, &rgb).unwrap().is_none());
        let queued: Vec<_> = std::fs::read_dir(dir.join("in")).unwrap().flatten().collect();
        assert_eq!(queued.len(), 1);
        assert_eq!(read_png_rgb(&queued[0].path()).unwrap(), (2, 1, rgb.to_vec()));
        let out = dir.join("out/m");
        std::fs::create_dir_all(&out).unwrap();
        let hd = [7; 4 * 2 * 3];
        write_png_rgb(&out.join(queued[0].file_name()), 4, 2, &hd, png::Compression::Fast).unwrap();
        assert_eq!(batch_image(&dir, "m", 2, 1, &rgb).unwrap().unwrap(), hd);
        assert!(batch_image(&dir, "other", 2, 1, &rgb).unwrap().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
