//! `rhvm-trace MISSION.scb`: loads a compiled mission script, instantiates every class,
//! runs its startup handlers with `TraceHost`, and prints the native call trace.

use std::env;
use std::io::{self, BufWriter, Write};
use std::process;

use rhvm::{MissionVm, Script, TraceHost};

const DEFAULT_BUDGET: usize = 1_000_000;

fn main() {
    let mut args = env::args().skip(1);
    let mut budget = DEFAULT_BUDGET;
    let mut show_sequences = false;
    let mut path: Option<String> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--budget" => {
                let Some(val) = args.next() else {
                    eprintln!("missing value after --budget");
                    process::exit(2);
                };
                budget = val.parse::<usize>().unwrap_or_else(|_| {
                    eprintln!("invalid --budget value: {val}");
                    process::exit(2);
                });
            }
            "--sequences" => {
                show_sequences = true;
            }
            "-h" | "--help" => {
                print_usage();
                return;
            }
            _ if path.is_none() => {
                path = Some(arg);
            }
            other => {
                eprintln!("unexpected argument: {other}");
                print_usage();
                process::exit(2);
            }
        }
    }

    let Some(path) = path else {
        print_usage();
        process::exit(2);
    };

    let script = Script::from_file(&path).unwrap_or_else(|e| {
        eprintln!("failed to load {path}: {e}");
        process::exit(1);
    });

    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());

    let _ = writeln!(
        out,
        "Loaded {path}: SBSCRIPT v{:.1}, {} bytes, {} classes, {} quads total",
        script.version,
        script.size,
        script.classes.len(),
        script.classes.iter().map(|c| c.quads.len()).sum::<usize>(),
    );

    let mut vm = MissionVm::new(script);
    let mut host = TraceHost::new();

    match vm.run_startup(&mut host, budget) {
        Ok(report) => {
            let _ = writeln!(
                out,
                "Startup complete: {} handlers run, {} instructions executed, {} native calls, {} sequences",
                report.handlers_run,
                report.total_steps,
                host.log.len(),
                host.sequences.len(),
            );
            for entry in &host.log {
                if let Err(e) = writeln!(out, "  {entry}")
                    && e.kind() == io::ErrorKind::BrokenPipe
                {
                    return;
                }
            }
            if show_sequences && !host.sequences.is_empty() {
                let _ = writeln!(out, "\nRecorded sequences ({}):", host.sequences.len());
                for (i, seq) in host.sequences.iter().enumerate() {
                    if let Err(e) = write!(out, "  [{i}] {seq}")
                        && e.kind() == io::ErrorKind::BrokenPipe
                    {
                        return;
                    }
                }
            }
            let _ = out.flush();
        }
        Err(err) => {
            eprintln!("VM error after {} native calls: {err}", host.log.len());
            for entry in &host.log {
                let _ = writeln!(out, "  {entry}");
            }
            let _ = out.flush();
            process::exit(1);
        }
    }
}

fn print_usage() {
    eprintln!("Usage: rhvm-trace [--budget N] [--sequences] MISSION.scb");
}
