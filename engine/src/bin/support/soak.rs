//! Minute samples at 25 Hz. Time only the simulation, excluding level loading,
//! comparisons, checkpoint compression and smoke's player-order generator.
use super::{Scene, ScriptRuntime};
use std::time::Duration;

pub const MINUTE: u64 = 25 * 60;
pub const HOUR: u64 = 60 * MINUTE;
pub const SAVE_INTERVAL: u64 = 5 * MINUTE;
pub const MISSIONS: [&str; 3] = ["Emb02_FoC_MK", "H04_Lei_VL", "Tac03_FoC_MP"];

fn rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

pub const METRICS: [&str; 7] = [
    "rss_KiB",
    "sprites",
    "projectiles",
    "queues",
    "deferred_AI",
    "temp_locations",
    "ns/step",
];

#[derive(Default)]
pub struct Monitor {
    elapsed: Duration,
    samples: Vec<[u64; METRICS.len()]>,
}

impl Monitor {
    pub fn step(
        &mut self,
        tick: u64,
        elapsed: Duration,
        scene: &Scene,
        script: Option<&ScriptRuntime>,
    ) {
        self.elapsed += elapsed;
        if !tick.is_multiple_of(MINUTE) {
            return;
        }
        let (projectiles, steps) = scene.actions.workload();
        let world = &scene.world;
        let mut queues = steps
            + world.targets.events.len()
            + world.scrolls.events.len()
            + world.bonuses.events.len()
            + world.beggars.events.len()
            + scene.actions.stolen.len()
            + scene.actions.npc_money_deltas.len()
            + scene.actions.target_arrow_hits.len();
        let mut temps = 0;
        if let Some(rt) = script {
            let h = &rt.host;
            queues += h.messages.len()
                + h.new_sequences.len()
                + h.popups.len()
                + h.world_ops.len()
                + rt.player.running.len();
            temps = h.world.temps.len();
        }
        let sample = [
            rss_kib().unwrap_or_default(),
            scene.sprites.len() as u64,
            projectiles as u64,
            queues as u64,
            scene.ai.queued_count() as u64,
            temps as u64,
            self.elapsed.as_nanos() as u64 / MINUTE,
        ];
        self.elapsed = Duration::ZERO;
        self.samples.push(sample);
        if tick.is_multiple_of(SAVE_INTERVAL) {
            println!(
                "  soak {} minute {} {sample:?}",
                scene.mission_name,
                tick / MINUTE
            );
        }
    }

    pub fn finish(&self) -> Vec<String> {
        let mut issues = vec![];
        for (i, name) in METRICS.iter().enumerate() {
            let values: Vec<_> = self.samples.iter().map(|s| s[i]).collect();
            let peak = values.iter().max().copied().unwrap_or(0);
            if i == 0 && peak == 0 {
                println!("  RSS unavailable on this platform");
                continue;
            }
            let n = values.len() / 3;
            if n == 0 {
                continue;
            }
            let medians = std::array::from_fn::<_, 3, _>(|j| {
                let mut window = values[j * n..(j + 1) * n].to_vec();
                window.sort_unstable();
                window[n / 2]
            });
            println!("  {name} thirds {medians:?} peak {peak}");
            if n >= 3 && growing(medians, i) {
                issues.push(format!("sustained growth in {name}: {medians:?}"));
            }
        }
        issues
    }
}

// Require an increase in both successive windows so initial cache fills and
// brief bursts of work don't trip the check. Allow allocator and timing noise.
fn growing([a, b, c]: [u64; 3], metric: usize) -> bool {
    let slack = match METRICS[metric] {
        "rss_KiB" => 16 * 1024,
        "ns/step" => a / 2,
        "queues" => 16,
        // Bounded per NPC (16 script events, one search route), so it follows how many are searching.
        "deferred_AI" => 64,
        // Scripts may keep these 12-byte handles, so they are never freed; only a runaway script matters.
        "temp_locations" => 16 * 1024,
        "projectiles" => 4,
        _ => 0,
    };
    a < b && b < c && c - a > slack
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_progressive_growth_but_allows_spikes_and_warmup() {
        for i in 0..METRICS.len() {
            assert!(growing([10, 20000, 40000], i));
            assert!(!growing([10, 40000, 40000], i));
            assert!(!growing([10, 40000, 10], i));
        }
        assert!(!growing([100, 105, 110], 6));
    }
}
