//! Opt-in frame profiler **[eng]** (`RH_PROFILE=1` or `rhviewer --profile`, always on with
//! `--bench`). The game loop marks its stages ([`start`] / [`end`]) and closes each frame with
//! [`frame_end`]; the scene renderer counts its texture copies, geometry batches and texture
//! uploads. Every second a one-line summary (p50 / p95 / max) goes to stderr, and [`finish`]
//! returns the summary of the whole run. Disabled, each hook is one relaxed atomic load.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Frame stages, timed by the game loop. `Draw` contains `Scene` and `Ui`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Event polling and the queued flow commands.
    Events,
    /// Simulation, camera, audio, HUD sync.
    Update,
    /// Everything drawn before `present` (scene, world markers, HUD, menus).
    Draw,
    /// `SceneRenderer::draw` (backdrop and sprites).
    Scene,
    /// HUD / menus / popups.
    Ui,
    /// `SDL_FlushRenderer`: the queued commands handed to the driver.
    Flush,
    /// `SDL_RenderPresent`.
    Present,
    /// A 1x1 read-back after the flush (`RH_PROFILE=sync`): waits until the GPU has executed the
    /// frame, so `Flush + GpuSync` estimates GPU time.
    GpuSync,
}

const STAGES: usize = 8;
const NAMES: [&str; STAGES] = ["events", "update", "draw", "scene", "ui", "flush", "present", "gpu-sync"];

/// Per-frame counters of the scene renderer.
#[derive(Debug, Default, Clone, Copy)]
struct Counts {
    /// `SDL_RenderTexture` calls.
    copies: u32,
    /// `SDL_RenderGeometry` calls.
    geometry: u32,
    /// Quads submitted through geometry batches.
    quads: u32,
    /// Textures created.
    textures: u32,
    /// Bytes uploaded to textures.
    upload: u64,
}

#[derive(Debug, Default, Clone, Copy)]
struct Frame {
    /// Wall time since the previous frame end, ms.
    total: f32,
    stages: [f32; STAGES],
    counts: Counts,
}

struct Profiler {
    header: String,
    cur: Frame,
    last_end: Option<Instant>,
    window_start: Instant,
    window: Vec<Frame>,
    all: Vec<Frame>,
    /// Print a line every second.
    periodic: bool,
}

static ENABLED: AtomicBool = AtomicBool::new(false);
/// `RH_PROFILE=sync`: force a GPU sync point every frame.
static SYNC: AtomicBool = AtomicBool::new(false);

thread_local! {
    static PROF: RefCell<Option<Profiler>> = const { RefCell::new(None) };
}

/// Whether `RH_PROFILE` asks for the profiler (any value but `0`).
pub fn requested_by_env() -> bool {
    std::env::var("RH_PROFILE").is_ok_and(|v| v != "0")
}

/// Turn the profiler on. `header` (`key=value` words: driver, vsync, size) starts every summary.
pub fn enable(header: String, periodic: bool) {
    SYNC.store(std::env::var("RH_PROFILE").is_ok_and(|v| v == "sync"), Ordering::Relaxed);
    eprintln!("[prof] {header}{}", if gpu_sync() { ", gpu-sync on" } else { "" });
    PROF.with_borrow_mut(|p| {
        *p = Some(Profiler {
            header,
            cur: Frame::default(),
            last_end: None,
            window_start: Instant::now(),
            window: Vec::new(),
            all: Vec::new(),
            periodic,
        })
    });
    ENABLED.store(true, Ordering::Relaxed);
}

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// `RH_PROFILE=sync`: the loop should read one pixel back after the flush.
pub fn gpu_sync() -> bool {
    SYNC.load(Ordering::Relaxed)
}

/// `RH_PROFILE_SCENE_REPEAT=N` (profiling only): draw the scene `N` times per frame, so its CPU
/// and GPU cost stand out from the fixed per-frame overhead. 1 otherwise.
pub fn scene_repeat() -> u32 {
    static N: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("RH_PROFILE_SCENE_REPEAT").ok().and_then(|v| v.parse().ok()).unwrap_or(1).max(1))
}

/// `RH_BENCH_ZOOM=Z` (profiling only): hold the benchmark camera at zoom `Z` instead of sweeping it.
fn bench_zoom() -> Option<f32> {
    std::env::var("RH_BENCH_ZOOM").ok().and_then(|v| v.parse().ok())
}

/// Start timing a stage (`None` while disabled).
#[inline]
pub fn start() -> Option<Instant> {
    enabled().then(Instant::now)
}

/// Add the time since `t` to `stage` of the current frame.
#[inline]
pub fn end(stage: Stage, t: Option<Instant>) {
    if let Some(t) = t {
        let ms = t.elapsed().as_secs_f32() * 1000.0;
        with(|p| p.cur.stages[stage as usize] += ms);
    }
}

/// Time `f` as `stage`.
#[inline]
pub fn time<R>(stage: Stage, f: impl FnOnce() -> R) -> R {
    let t = start();
    let r = f();
    end(stage, t);
    r
}

#[inline]
fn with(f: impl FnOnce(&mut Profiler)) {
    if enabled() {
        PROF.with_borrow_mut(|p| {
            if let Some(p) = p.as_mut() {
                f(p)
            }
        });
    }
}

/// `n` texture copies (draw calls).
#[inline]
pub fn copies(n: u32) {
    with(|p| p.cur.counts.copies += n);
}

/// One geometry batch of `quads` quads.
#[inline]
pub fn geometry(quads: u32) {
    with(|p| {
        p.cur.counts.geometry += 1;
        p.cur.counts.quads += quads;
    });
}

/// A texture created and filled with `bytes`.
#[inline]
pub fn texture(bytes: usize) {
    with(|p| {
        p.cur.counts.textures += 1;
        p.cur.counts.upload += bytes as u64;
    });
}

/// `bytes` uploaded into an existing texture.
#[inline]
pub fn upload(bytes: usize) {
    with(|p| p.cur.counts.upload += bytes as u64);
}

/// Drop the frames measured so far (e.g. the loading frames before a benchmark).
pub fn reset() {
    with(|p| {
        p.all.clear();
        p.window.clear();
        p.cur = Frame::default();
        p.window_start = Instant::now();
    });
}

/// Close the current frame; prints the per-second line when one is due.
pub fn frame_end() {
    with(|p| {
        let now = Instant::now();
        let mut f = std::mem::take(&mut p.cur);
        f.total = p.last_end.map_or(0.0, |t| (now - t).as_secs_f32() * 1000.0);
        let first = p.last_end.is_none();
        p.last_end = Some(now);
        if first {
            return;
        }
        p.window.push(f);
        p.all.push(f);
        if now - p.window_start >= Duration::from_secs(1) {
            if p.periodic {
                eprintln!("[prof] {}", line(&p.window, (now - p.window_start).as_secs_f32()));
            }
            p.window.clear();
            p.window_start = now;
        }
    });
}

fn pct(v: &mut [f32], q: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f32 * q).round() as usize]
}

/// (p50, p95, max, mean) of `f` over `frames`.
fn stats(frames: &[Frame], f: impl Fn(&Frame) -> f32) -> [f32; 4] {
    let mut v: Vec<f32> = frames.iter().map(f).collect();
    let mean = v.iter().sum::<f32>() / v.len().max(1) as f32;
    [pct(&mut v, 0.5), pct(&mut v, 0.95), pct(&mut v, 1.0), mean]
}

fn line(frames: &[Frame], secs: f32) -> String {
    let t = stats(frames, |f| f.total);
    let s = |i: usize| stats(frames, |f| f.stages[i]);
    let mean = |g: fn(&Counts) -> f32| frames.iter().map(|f| g(&f.counts)).sum::<f32>() / frames.len().max(1) as f32;
    format!(
        "{:5.1} fps  frame p50 {:5.2} p95 {:5.2} max {:6.2} ms | scene {:5.2} ui {:5.2} draw {:5.2} present {:5.2} flush {:5.2} update {:5.2} (p50) | copies {:.0} geo {:.0} tex {:.1} upl {:.0} KB",
        frames.len() as f32 / secs.max(1e-3),
        t[0],
        t[1],
        t[2],
        s(Stage::Scene as usize)[0],
        s(Stage::Ui as usize)[0],
        s(Stage::Draw as usize)[0],
        s(Stage::Present as usize)[0],
        s(Stage::Flush as usize)[0],
        s(Stage::Update as usize)[0],
        mean(|c| c.copies as f32),
        mean(|c| c.geometry as f32),
        mean(|c| c.textures as f32),
        mean(|c| c.upload as f32) / 1024.0,
    )
}

/// Summary of every frame since [`enable`] / [`reset`] (`None` when disabled or empty). The last
/// line is `PROFILE key=value ...` for scripts.
pub fn finish() -> Option<String> {
    let mut out = None;
    with(|p| {
        let fr = &p.all;
        if fr.is_empty() {
            return;
        }
        let mut s = String::new();
        let secs: f32 = fr.iter().map(|f| f.total).sum::<f32>() / 1000.0;
        let _ = writeln!(s, "[prof] summary: {} — {} frames in {:.1} s ({:.1} fps)", p.header, fr.len(), secs, fr.len() as f32 / secs.max(1e-3));
        let _ = writeln!(s, "[prof]   {:<9} {:>7} {:>7} {:>7} {:>7}  (ms)", "stage", "p50", "p95", "max", "mean");
        let row = |s: &mut String, name: &str, v: [f32; 4]| {
            let _ = writeln!(s, "[prof]   {name:<9} {:7.2} {:7.2} {:7.2} {:7.2}", v[0], v[1], v[2], v[3]);
        };
        row(&mut s, "frame", stats(fr, |f| f.total));
        for (i, n) in NAMES.iter().enumerate() {
            if i == Stage::GpuSync as usize && !gpu_sync() {
                continue;
            }
            row(&mut s, n, stats(fr, |f| f.stages[i]));
        }
        let crow = |s: &mut String, name: &str, v: [f32; 4]| {
            let _ = writeln!(s, "[prof]   {name:<9} {:7.0} {:7.0} {:7.0} {:7.1}", v[0], v[1], v[2], v[3]);
        };
        crow(&mut s, "copies", stats(fr, |f| f.counts.copies as f32));
        crow(&mut s, "geometry", stats(fr, |f| f.counts.geometry as f32));
        crow(&mut s, "quads", stats(fr, |f| f.counts.quads as f32));
        crow(&mut s, "textures", stats(fr, |f| f.counts.textures as f32));
        crow(&mut s, "upload KB", stats(fr, |f| f.counts.upload as f32 / 1024.0));
        let t = stats(fr, |f| f.total);
        let st = |i: Stage| stats(fr, |f| f.stages[i as usize]);
        let c = |g: fn(&Counts) -> f32| fr.iter().map(|f| g(&f.counts)).sum::<f32>() / fr.len() as f32;
        let _ = write!(
            s,
            "PROFILE {} frames={} fps={:.1} frame_p50={:.2} frame_p95={:.2} frame_max={:.2} scene_p50={:.2} scene_p95={:.2} ui_p50={:.2} draw_p50={:.2} flush_p50={:.2} present_p50={:.2} present_p95={:.2} update_p50={:.2} gpusync_p50={:.2} copies={:.0} geometry={:.1} quads={:.0} textures={:.2} upload_kb={:.1}",
            p.header,
            fr.len(),
            fr.len() as f32 / secs.max(1e-3),
            t[0],
            t[1],
            t[2],
            st(Stage::Scene)[0],
            st(Stage::Scene)[1],
            st(Stage::Ui)[0],
            st(Stage::Draw)[0],
            st(Stage::Flush)[0],
            st(Stage::Present)[0],
            st(Stage::Present)[1],
            st(Stage::Update)[0],
            st(Stage::GpuSync)[0],
            c(|c| c.copies as f32),
            c(|c| c.geometry as f32),
            c(|c| c.quads as f32),
            c(|c| c.textures as f32),
            c(|c| c.upload as f32) / 1024.0,
        );
        out = Some(s);
    });
    out
}

/// Benchmark camera at `t` in `0..=1` of the sweep **[eng]**: the view centre runs a figure-eight
/// over 84 % of the map while the zoom swings three times between the ends of `zoom` (log scale),
/// starting zoomed in.
pub fn bench_camera(t: f32, map: (u32, u32), view: (u32, u32), zoom: (f32, f32)) -> super::Camera {
    use std::f32::consts::TAU;
    let (w, h) = (map.0 as f32, map.1 as f32);
    let centre = (w * (0.5 + 0.42 * (TAU * t).sin()), h * (0.5 + 0.42 * (2.0 * TAU * t).sin()));
    let k = 0.5 + 0.5 * (3.0 * TAU * t).cos();
    let (lo, hi) = (zoom.0.max(0.05).ln(), zoom.1.max(zoom.0).max(0.05).ln());
    let z = bench_zoom().unwrap_or((lo + (hi - lo) * k).exp());
    super::Camera::centered_on(centre, view, z)
}

/// Benchmark screenshots: frame `k` of `frames` is saved when it ends one eighth of the sweep,
/// as `out` with `-1` .. `-8` before the extension.
pub fn bench_shot_path(out: &std::path::Path, k: u32, frames: u32) -> Option<std::path::PathBuf> {
    let n = (1..=8u32).find(|&i| (u64::from(frames) * u64::from(i)).div_ceil(8) == u64::from(k) + 1)?;
    let stem = out.file_stem()?.to_string_lossy();
    let ext = out.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
    Some(out.with_file_name(format!("{stem}-{n}{ext}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_and_summary() {
        let mut v = vec![5.0, 1.0, 3.0, 2.0, 4.0];
        assert_eq!(pct(&mut v, 0.5), 3.0);
        assert_eq!(pct(&mut v, 1.0), 5.0);
        assert_eq!(pct(&mut [], 0.5), 0.0);
        assert!(finish().is_none(), "disabled profiler has no summary");
    }

    #[test]
    fn bench_camera_sweeps_zoom_range_and_map() {
        let c0 = bench_camera(0.0, (4000, 3000), (1000, 800), (0.3, 2.0));
        assert!((c0.zoom - 2.0).abs() < 1e-4);
        assert!((c0.center((1000, 800)).0 - 2000.0).abs() < 1e-2);
        let shots: Vec<_> = (0..600).filter_map(|k| bench_shot_path(std::path::Path::new("a/b.png"), k, 600)).collect();
        assert_eq!(shots.len(), 8);
        assert_eq!(shots[7], std::path::Path::new("a/b-8.png"));
        assert_eq!(bench_shot_path(std::path::Path::new("b.png"), 599, 600).unwrap(), std::path::Path::new("b-8.png"));
        let c1 = bench_camera(1.0 / 6.0, (4000, 3000), (1000, 800), (0.3, 2.0));
        assert!((c1.zoom - 0.3).abs() < 1e-4);
    }
}
