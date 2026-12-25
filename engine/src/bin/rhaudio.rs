//! `rhaudio` — CLI audio player, level ambient mixer, and offline WAV renderer.

use anyhow::{Context, Result, bail};
use rhviewer::anim::TICK_MS;
use rhviewer::audio::decode::{AudioCodec, decode_file, sniff_codec};
use rhviewer::audio::{Audio, level_music_name};
use rhviewer::formats::level::Level;
use rhviewer::formats::loud::{SoundSource, SourceKind, parse_loud_chunk};
use rhviewer::formats::mission::Mission;
use rhviewer::gamedata::GameData;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const USAGE: &str = "\
usage: rhaudio [--data DIR] --list
       rhaudio [--data DIR] play FILE [--seconds N] [--dump OUT.wav]
       rhaudio [--data DIR] level MISSION [--seconds N] [--at X,Y] [--music] [--dump OUT.wav]

  --data DIR      game directory containing DATA/ (default ../game)
  --list          list missions, music tracks, sound directories, and .fxg groups
  --seconds N     playback/render duration in seconds (default: full file for play, 10 for level)
  --at X,Y        camera centre in backdrop pixels (default: first hero start)
  --music         also stream the level's music track
  --dump OUT.wav  render offline to a 16-bit stereo WAV instead of opening SDL audio";

enum Command {
    List,
    Play {
        file: String,
        seconds: Option<f64>,
        dump: Option<PathBuf>,
    },
    Level {
        mission: String,
        seconds: f64,
        at: Option<(f32, f32)>,
        music: bool,
        dump: Option<PathBuf>,
    },
}

struct Args {
    data: PathBuf,
    cmd: Command,
}

fn parse_pair(s: &str) -> Result<(f32, f32)> {
    let (a, b) = s.split_once(',').with_context(|| format!("expected X,Y, got {s:?}"))?;
    Ok((
        a.trim().parse().context("invalid X")?,
        b.trim().parse().context("invalid Y")?,
    ))
}

fn parse_args() -> Result<Args> {
    let mut data = PathBuf::from("../game");
    let mut list = false;
    let mut seconds: Option<f64> = None;
    let mut at: Option<(f32, f32)> = None;
    let mut music = false;
    let mut dump: Option<PathBuf> = None;
    let mut pos: Vec<String> = Vec::new();

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut val = || it.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "--data" => data = val()?.into(),
            "--list" => list = true,
            "--seconds" => seconds = Some(val()?.parse().context("--seconds")?),
            "--at" => at = Some(parse_pair(&val()?)?),
            "--music" => music = true,
            "--dump" => dump = Some(val()?.into()),
            s if s.starts_with('-') => bail!("unknown option {s}\n\n{USAGE}"),
            s => pos.push(s.to_string()),
        }
    }

    if list {
        return Ok(Args { data, cmd: Command::List });
    }
    let Some(sub) = pos.first().map(String::as_str) else {
        bail!("{USAGE}");
    };
    let cmd = match sub {
        "play" => {
            let file = pos.get(1).context("play requires FILE")?.clone();
            if pos.len() > 2 {
                bail!("unexpected extra argument {:?}", pos[2]);
            }
            Command::Play { file, seconds, dump }
        }
        "level" => {
            let mission = pos.get(1).context("level requires MISSION")?.clone();
            if pos.len() > 2 {
                bail!("unexpected extra argument {:?}", pos[2]);
            }
            Command::Level {
                mission,
                seconds: seconds.unwrap_or(10.0),
                at,
                music,
                dump,
            }
        }
        other => bail!("unknown subcommand {other:?}\n\n{USAGE}"),
    };
    Ok(Args { data, cmd })
}

fn main() -> Result<()> {
    let args = parse_args()?;
    let gd = GameData::new(&args.data)?;
    match args.cmd {
        Command::List => cmd_list(&gd),
        Command::Play { file, seconds, dump } => cmd_play(&gd, &file, seconds, dump.as_deref()),
        Command::Level { mission, seconds, at, music, dump } => {
            cmd_level(&gd, &mission, seconds, at, music, dump.as_deref())
        }
    }
}

fn cmd_list(gd: &GameData) -> Result<()> {
    let audio = Audio::new_offline(gd)?;
    let mut musics = Vec::new();
    if let Some(dir) = gd.find(&["DATA", "Musics"]) {
        for e in std::fs::read_dir(dir)?.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")) {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                let head = std::fs::read(&p).ok().and_then(|b| sniff_codec(&b));
                let tag = match head {
                    Some(AudioCodec::OggVorbis) => "ogg",
                    Some(AudioCodec::RiffWave) => "wav",
                    None => "?",
                };
                musics.push(format!("{name} ({tag})"));
            }
        }
    }
    musics.sort();

    let mut missions = Vec::new();
    if let Some(dir) = gd.find(&["DATA", "Levels"]) {
        for e in std::fs::read_dir(dir)?.flatten() {
            if let Some(stem) = e.path().file_name().and_then(|n| n.to_str()).and_then(|s| s.strip_suffix(".rhm")) {
                missions.push(stem.to_string());
            }
        }
    }
    missions.sort();

    println!("Music tracks ({}):", musics.len());
    for m in &musics {
        println!("  {m}");
    }
    println!(
        "\nSFX banks: Robin Hood.fxg ({} groups, {} samples), Menu/menu.fxg ({} groups, {} samples)",
        audio.game_fxg().all_groups().len(),
        audio.game_fxg().all_samples().len(),
        audio.menu_fxg().all_groups().len(),
        audio.menu_fxg().all_samples().len(),
    );
    println!("\nMissions ({}):", missions.len());
    for m in &missions {
        println!("  {m}");
    }
    Ok(())
}

fn resolve_play_path(gd: &GameData, file: &str) -> Result<PathBuf> {
    let direct = Path::new(file);
    if direct.is_file() {
        return Ok(direct.to_path_buf());
    }
    let rel: Vec<&str> = file.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    for prefix in [
        &[][..],
        &["DATA", "Sounds"][..],
        &["DATA", "Musics"][..],
        &[gd.lang(), "data", "Sounds"][..],
        &[gd.lang(), "data", "Text", "Dialogues"][..],
    ] {
        let mut parts = prefix.to_vec();
        parts.extend_from_slice(&rel);
        if let Some(p) = gd.find(&parts)
            && p.is_file()
        {
            return Ok(p);
        }
    }
    bail!("audio file {file:?} not found");
}

fn cmd_play(gd: &GameData, file: &str, seconds: Option<f64>, dump: Option<&Path>) -> Result<()> {
    let path = resolve_play_path(gd, file)?;
    let buf = decode_file(&path)?;
    let dur = seconds.unwrap_or_else(|| buf.duration_secs());
    eprintln!(
        "playing {} ({} Hz, {} ch, {:.2}s)",
        path.display(),
        buf.sample_rate,
        buf.channels,
        buf.duration_secs()
    );

    if let Some(out) = dump {
        let mut audio = Audio::new_offline(gd)?;
        audio.play_file(&path, 1.0, 0.0, false)?;
        let stats = audio.render_to_wav(out, dur, (0.0, 0.0), 0)?;
        eprintln!(
            "wrote {} ({} frames @ {} Hz, peak={:.4}, rms={:.4})",
            out.display(),
            stats.frames,
            stats.sample_rate,
            stats.peak,
            stats.rms
        );
        return Ok(());
    }

    let mut audio = Audio::new(gd)?;
    let vid = audio.play_file(&path, 1.0, 0.0, false)?;
    let start = Instant::now();
    while audio.is_voice_playing(vid) {
        if let Some(limit) = seconds
            && start.elapsed().as_secs_f64() >= limit
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn default_camera(mission: &Mission, sources: &[SoundSource]) -> (f32, f32) {
    if let Some(h) = mission.heroes.first() {
        return (h.x as f32, h.y as f32);
    }
    for s in sources {
        if s.active
            && s.is_active_in_mode(mission.mode)
            && let Some(area) = &s.area
            && let Some(&p) = area.points.first()
        {
            return (p.0 as f32, p.1 as f32);
        }
    }
    (500.0, 500.0)
}

fn cmd_level(
    gd: &GameData,
    mission_name: &str,
    seconds: f64,
    at: Option<(f32, f32)>,
    music: bool,
    dump: Option<&Path>,
) -> Result<()> {
    let rhm_file = if mission_name.ends_with(".rhm") {
        mission_name.to_string()
    } else {
        format!("{mission_name}.rhm")
    };
    let mission = Mission::parse(&gd.read(&["DATA", "Levels", &rhm_file])?)?;
    let level = Level::parse(&gd.read(&["DATA", "Levels", &format!("{}.rhp", mission.level)])?)?;
    let loud = match level.raw_chunk("LOUD") {
        Some(raw) => parse_loud_chunk(raw)?,
        None => Vec::new(),
    };
    let cam = at.unwrap_or_else(|| default_camera(&mission, &loud));

    let active_count = loud
        .iter()
        .filter(|s| s.active && s.is_active_in_mode(mission.mode))
        .count();
    eprintln!(
        "{} (level={}, mode={:#x}): {}/{} active LOUD sources at camera ({:.0}, {:.0})",
        mission_name,
        mission.level,
        mission.mode,
        active_count,
        loud.len(),
        cam.0,
        cam.1
    );
    for (i, s) in loud.iter().enumerate() {
        if !s.is_active_in_mode(mission.mode) {
            continue;
        }
        let kind_str = match s.kind {
            SourceKind::Triggered => "trig".to_string(),
            SourceKind::Looping => "loop".to_string(),
            SourceKind::Periodic { min_ticks, max_ticks, .. } => format!("per({min_ticks}..{max_ticks})"),
            SourceKind::Unknown(k) => format!("unk({k})"),
        };
        let pos_str = match &s.area {
            None => "global".to_string(),
            Some(a) => {
                let pt = a.closest_point(cam).unwrap_or(cam);
                let dist = (pt.0 - cam.0).hypot(pt.1 - cam.1);
                format!("dist={dist:.0}px r={}..{} vol={}%", a.min_radius, a.max_radius, a.volume)
            }
        };
        eprintln!("  [{i:2}] {} {kind_str} active={} {pos_str}", s.sound_filename(), s.active);
    }

    let mut audio = if dump.is_some() {
        Audio::new_offline(gd)?
    } else {
        Audio::new(gd)?
    };
    audio.set_level_sources_for_mode(&loud, mission.mode);

    if music && let Some(track) = level_music_name(&mission.level, mission.mode) {
        eprintln!("  music: {track}");
        audio.play_music(track)?;
    }

    if let Some(out) = dump {
        let stats = audio.render_to_wav(out, seconds, cam, 0)?;
        eprintln!(
            "wrote {} ({} frames @ {} Hz, peak={:.4}, rms={:.4})",
            out.display(),
            stats.frames,
            stats.sample_rate,
            stats.peak,
            stats.rms
        );
        return Ok(());
    }

    let total_ticks = ((seconds.max(0.0) * 1000.0) / TICK_MS as f64).ceil() as u64;
    for tick in 0..total_ticks {
        audio.update(cam, tick);
        std::thread::sleep(Duration::from_millis(TICK_MS));
    }
    Ok(())
}
