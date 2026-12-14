//! `rhvm-trace MISSION.scb`: runs the startup handlers of a mission script with `TraceHost` and
//! prints the native calls.

use std::io::{self, BufWriter, Write};
use std::process::exit;

use rhvm::{MissionVm, Script, TraceHost};

const USAGE: &str = "Usage: rhvm-trace [--budget N] [--sequences] MISSION.scb";

fn fail(code: i32, message: String) -> ! {
    eprintln!("{message}");
    exit(code);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut budget = 1_000_000;
    let mut show_sequences = false;
    let mut path = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--budget" => {
                let val = args.next().unwrap_or_else(|| fail(2, "missing value after --budget".into()));
                budget = val.parse().unwrap_or_else(|_| fail(2, format!("invalid --budget value: {val}")));
            }
            "--sequences" => show_sequences = true,
            "-h" | "--help" => return eprintln!("{USAGE}"),
            _ if path.is_none() => path = Some(arg),
            other => fail(2, format!("unexpected argument: {other}\n{USAGE}")),
        }
    }
    let path = path.unwrap_or_else(|| fail(2, USAGE.into()));
    let data = std::fs::read(&path).unwrap_or_else(|e| fail(1, format!("failed to load {path}: I/O error: {e}")));
    let script = Script::from_bytes(&data).unwrap_or_else(|e| fail(1, format!("failed to load {path}: {e}")));

    // A closed pipe (`| head`) ends the output, nothing more.
    let _ = trace(&path, data.len(), script, budget, show_sequences);
}

fn trace(path: &str, size: usize, script: Script, budget: usize, show_sequences: bool) -> io::Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    let quads: usize = script.classes.iter().map(|c| c.quads.len()).sum();
    let classes = script.classes.len();
    writeln!(out, "Loaded {path}: SBSCRIPT v1.5, {size} bytes, {classes} classes, {quads} quads total")?;

    let mut host = TraceHost::default();
    let result = MissionVm::new(script).run_startup(&mut host, budget);
    let (calls, sequences) = (host.log.len(), host.sequences.len());
    if let Ok((handlers, steps)) = result {
        writeln!(
            out,
            "Startup complete: {handlers} handlers run, {steps} instructions executed, \
             {calls} native calls, {sequences} sequences"
        )?;
    }
    for entry in &host.log {
        writeln!(out, "  {entry}")?;
    }
    if let Err(err) = result {
        out.flush()?;
        fail(1, format!("VM error after {calls} native calls: {err}"));
    }
    if show_sequences && sequences > 0 {
        writeln!(out, "\nRecorded sequences ({sequences}):")?;
        for (i, seq) in host.sequences.iter().enumerate() {
            write!(out, "  [{i}] {seq}")?;
        }
    }
    out.flush()
}
