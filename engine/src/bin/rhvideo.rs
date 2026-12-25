//! `rhvideo` — Bink 1 (`.vid`) cinematic player and headless frame dumper.
//!
//! Usage:
//!   `rhvideo Intro`
//!   `rhvideo Intro --frames ../extracted/round6 --at 5,10,20`
//!   `rhvideo Intro --bench`

use anyhow::{Context, Result, bail};
use rhviewer::audio::Audio;
use rhviewer::gamedata::GameData;
use rhviewer::video::bink::audio::AudioDecoder;
use rhviewer::video::bink::video::VideoDecoder;
use rhviewer::video::bink::{BinkFile, load_tables, resolve_cinematic_path};
use rhviewer::video::hd::HdMovie;
use rhviewer::video::{Cinematic, VideoTexture, write_frame_png};
use sdl3::event::Event;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const USAGE: &str = "\
usage: rhvideo [--data DIR] MOVIE
       rhvideo [--data DIR] MOVIE --frames OUTDIR --at T1,T2,...
       rhvideo [--data DIR] MOVIE --bench

  MOVIE            cinematic name (e.g. Intro, Outro) or path to .vid file
  --data DIR       game directory containing DATA/ (default ../game or ./game)
  --frames OUTDIR  headless mode: dump PNG frames at --at timestamps and exit
  --at T1,T2,...   comma-separated timestamps in seconds (default 5,10,20)
  --hd DIR         HD pack root; its copy of the movie is shown, or timed with --bench
  --bench          decode the whole movie (video to RGBA, and audio) as fast as possible
                   on one thread and report the speed";

struct Args {
    data: PathBuf,
    movie: String,
    frames_dir: Option<PathBuf>,
    at: Vec<f64>,
    bench: bool,
    hd: Option<PathBuf>,
}

fn default_data_dir() -> PathBuf {
    let up = PathBuf::from("../game");
    if up.join("DATA").is_dir() {
        up
    } else {
        PathBuf::from("game")
    }
}

fn parse_at_list(s: &str) -> Result<Vec<f64>> {
    let mut out = Vec::new();
    for part in s.split(',') {
        let t: f64 = part
            .trim()
            .parse()
            .with_context(|| format!("invalid timestamp {part:?} in --at"))?;
        if !t.is_finite() || t < 0.0 {
            bail!("timestamp in --at must be finite and >= 0, got {t}");
        }
        out.push(t);
    }
    if out.is_empty() {
        bail!("--at requires at least one timestamp");
    }
    Ok(out)
}

fn parse_args() -> Result<Args> {
    let mut data: Option<PathBuf> = None;
    let mut movie: Option<String> = None;
    let mut frames_dir: Option<PathBuf> = None;
    let mut at: Option<Vec<f64>> = None;
    let mut bench = false;
    let mut hd = None;

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "--data" => data = Some(val()?.into()),
            "--frames" => frames_dir = Some(val()?.into()),
            "--at" => at = Some(parse_at_list(&val()?)?),
            "--bench" => bench = true,
            "--hd" => hd = Some(PathBuf::from(val()?)),
            s if s.starts_with('-') => bail!("unknown option {s}\n\n{USAGE}"),
            s if movie.is_none() => movie = Some(s.to_string()),
            s => bail!("unexpected argument {s}\n\n{USAGE}"),
        }
    }

    let movie = movie.with_context(|| format!("missing MOVIE\n\n{USAGE}"))?;
    Ok(Args {
        data: data.unwrap_or_else(default_data_dir),
        movie,
        frames_dir,
        at: at.unwrap_or_else(|| vec![5.0, 10.0, 20.0]),
        bench,
        hd,
    })
}

fn format_secs(t: f64) -> String {
    if (t - t.round()).abs() < 1e-6 {
        format!("{}", t.round() as u64)
    } else {
        format!("{t:.2}")
    }
}

fn run_headless(gd: &GameData, movie: &str, out_dir: &Path, at: &[f64], hd: Option<&Path>) -> Result<()> {
    let mut cin = Cinematic::open_with_audio(gd, movie, None, hd)?;
    let info = cin.info().clone();
    println!(
        "{}: {}x{} @ {:.3} fps, {} frames ({:.2}s), audio={}",
        info.path.display(),
        info.width,
        info.height,
        info.fps,
        info.frame_count,
        info.duration_secs,
        info.has_audio
    );
    if cin.finished() {
        bail!("cinematic has no frames");
    }

    std::fs::create_dir_all(out_dir)?;
    let stem = info
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(movie)
        .to_ascii_lowercase();

    let mut targets: Vec<(usize, f64)> = at.iter().copied().enumerate().collect();
    targets.sort_by(|a, b| a.1.total_cmp(&b.1));

    let dt = 1.0 / info.fps.max(1.0);
    let mut last_frame = cin.update(0.0);
    let mut next_idx = 0usize;

    while next_idx < targets.len() && !cin.finished() {
        while next_idx < targets.len() && cin.elapsed_secs() + 1e-6 >= targets[next_idx].1 {
            let t = targets[next_idx].1;
            let frame = last_frame
                .as_ref()
                .or_else(|| cin.current_frame())
                .context("no frame decoded")?;
            let fname = format!("video_{stem}_{}s.png", format_secs(t));
            let out_path = out_dir.join(&fname);
            write_frame_png(&out_path, frame)?;
            println!(
                "wrote {} (frame #{}, t={:.2}s)",
                out_path.display(),
                frame.index,
                cin.elapsed_secs()
            );
            next_idx += 1;
        }
        if next_idx >= targets.len() {
            break;
        }
        if let Some(f) = cin.update(dt) {
            last_frame = Some(f);
        }
    }

    if next_idx < targets.len() {
        bail!(
            "movie ended at {:.2}s before requested timestamp {:.2}s",
            cin.elapsed_secs(),
            targets[next_idx].1
        );
    }
    Ok(())
}

fn run_window(gd: &GameData, movie: &str, hd: Option<&Path>) -> Result<()> {
    let sdl = sdl3::init().map_err(|e| anyhow::anyhow!("SDL init failed: {e}"))?;
    let audio = match Audio::with_sdl(&sdl, gd) {
        Ok(a) => Some(a),
        Err(e) => {
            eprintln!("warning: SDL audio unavailable ({e}); playing silent video");
            None
        }
    };
    let mut cin = Cinematic::open_with_audio(gd, movie, audio.as_ref(), hd)?;
    let info = cin.info().clone();
    println!(
        "{}: {}x{} @ {:.3} fps, {} frames ({:.2}s), audio={}",
        info.path.display(),
        info.width,
        info.height,
        info.fps,
        info.frame_count,
        info.duration_secs,
        info.has_audio
    );
    if cin.finished() {
        return Ok(());
    }

    let video_sub = sdl.video().map_err(|e| anyhow::anyhow!("SDL video failed: {e}"))?;
    let win_w = info.width.max(640);
    let win_h = (info.height * 3 / 2).max(480);
    let window = video_sub
        .window(&format!("Robin Hood — {movie}"), win_w, win_h)
        .resizable()
        .build()
        .map_err(|e| anyhow::anyhow!("window build failed: {e}"))?;
    let mut canvas = window.into_canvas();
    let tc = canvas.texture_creator();
    let mut cache = VideoTexture::new(&tc);
    let mut events = sdl.event_pump().map_err(|e| anyhow::anyhow!("event pump failed: {e}"))?;

    let mut prev = Instant::now();
    cin.update(0.0);

    while !cin.finished() {
        for ev in events.poll_iter() {
            if matches!(ev, Event::Quit { .. }) {
                cin.skip();
                break;
            }
            cin.handle_event(&ev);
        }
        if cin.finished() {
            break;
        }
        let now = Instant::now();
        let dt = now.duration_since(prev).as_secs_f64();
        prev = now;

        cin.update(dt);
        cin.draw_cached(&mut canvas, &mut cache)?;
        canvas.present();
        std::thread::sleep(Duration::from_millis(8));
    }

    Ok(())
}

fn run_bench(gd: &GameData, movie: &str, hd: Option<&Path>) -> Result<()> {
    let path = resolve_cinematic_path(gd, movie)?;
    let file = BinkFile::open(&path)?;
    if let Some(root) = hd {
        let pack = HdMovie::open(root, &path, file.frame_count())?;
        let n = file.frame_count();
        let t0 = Instant::now();
        for i in 0..n {
            pack.frame(i)?;
        }
        let t = t0.elapsed().as_secs_f64();
        let fps = n as f64 / t;
        println!(
            "{movie}: {n} HD frames {}x{}: {fps:.0} fps ({:.1}x real time)",
            pack.width,
            pack.height,
            fps / file.header.fps()
        );
        return Ok(());
    }
    let tables = Arc::new(load_tables(gd)?);
    let (w, h) = (file.header.width as usize, file.header.height as usize);
    let mut video = VideoDecoder::new(tables, w, h)?;
    let mut rgba = vec![0u8; w * h * 4];
    let n = file.frame_count();
    let t0 = Instant::now();
    for i in 0..n {
        video.decode(file.frame(i)?.video)?;
    }
    let t_video = t0.elapsed().as_secs_f64();
    let t0 = Instant::now();
    for i in 0..n {
        video.decode(file.frame(i)?.video)?;
        video.planes().to_rgba(&mut rgba);
    }
    let t_rgba = t0.elapsed().as_secs_f64();
    let mut t_audio = 0.0;
    if let Some(a) = file.audio {
        let mut audio = AudioDecoder::new(a.sample_rate, a.channels)?;
        let mut pcm = Vec::new();
        let t0 = Instant::now();
        for i in 0..n {
            pcm.clear();
            audio.decode_packet(file.frame(i)?.audio, &mut pcm);
        }
        t_audio = t0.elapsed().as_secs_f64();
    }
    let secs = n as f64 / file.header.fps();
    println!(
        "{movie}: {n} frames ({secs:.1} s): video {:.0} fps, video+RGBA {:.0} fps ({:.1}x real time), audio {:.0}x real time",
        n as f64 / t_video,
        n as f64 / t_rgba,
        secs / t_rgba,
        secs / t_audio.max(1e-9)
    );
    Ok(())
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let gd = GameData::new(&args.data)?;
    let hd = args.hd.as_deref();
    if args.bench {
        return run_bench(&gd, &args.movie, hd);
    }
    match args.frames_dir {
        Some(dir) => run_headless(&gd, &args.movie, &dir, &args.at, hd),
        None => run_window(&gd, &args.movie, hd),
    }
}
