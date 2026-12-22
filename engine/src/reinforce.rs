//! Reinforcement for a fallen merry man (`0x493c10`, `0x5d9070`, `0x49fbc0`, `FUN_004e2390`) [bin].
//!
//! When an unnamed merry man dies while the band has another one who is not in the mission, his portrait shows a
//! button (`BTTN 0xe0`). A click blows `Jingle_01`; 100 ticks later one of them, of the same profile if there is
//! one, walks in through a random `HIRN/POW ` point and the dead man's portrait goes.

use crate::campaign::Campaign;
use crate::gamedata::GameData;
use crate::nav::PathPoint;
use crate::scene::Scene;
use crate::script::ScriptRuntime;

/// `pc+0x5ec` set at `0x4dc947`; it runs out when a tick finds it at 0 (`0x49fbc0`).
pub const DELAY_TICKS: u64 = 100;

/// Offers and arrivals of this mission (saved).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reinforcements {
    /// Fallen merry men already looked at: the offer is made when they die, never later.
    pub seen: Vec<usize>,
    /// Hero sprites whose portrait has the button.
    pub offered: Vec<usize>,
    /// `(fallen hero, tick the new man comes)`.
    pub called: Vec<(usize, u64)>,
    /// Those who came, in the order of their sprites, which follow all sprites of the level.
    pub joined: Vec<Joined>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Joined {
    /// `.rhs` stem of the new man.
    pub rhs: String,
    pub sprite: usize,
    /// The man he replaces: his portrait is gone.
    pub fallen: usize,
}

impl Reinforcements {
    /// The portrait of `hero` was taken away (`FUN_004936a0(0)`).
    pub fn replaced(&self, hero: usize) -> bool {
        self.joined.iter().any(|j| j.fallen == hero)
    }

    /// The button was clicked (`0x5d8392`, message 0x27).
    pub fn call(&mut self, hero: usize, tick: u64) -> bool {
        let Some(k) = self.offered.iter().position(|&h| h == hero) else { return false };
        self.offered.remove(k);
        self.called.push((hero, tick + DELAY_TICKS + 1));
        true
    }
}

/// Unnamed band members not in the mission (`member+0x44 == 0`), given those who are.
fn spare(c: &Campaign, deployed: &[usize]) -> Vec<usize> {
    (0..c.band.len()).filter(|b| !c.band[*b].is_hero() && !deployed.contains(b)).collect()
}

/// `FUN_00452130`: one of the same profile, else any, at random.
fn choose(c: &mut Campaign, deployed: &[usize], profile: Option<u32>) -> Option<usize> {
    let all = spare(c, deployed);
    let same: Vec<_> = all.iter().copied().filter(|&b| Some(c.band[b].profile) == profile).collect();
    let from = if same.is_empty() { all } else { same };
    (!from.is_empty()).then(|| from[c.random(from.len())])
}

/// Note the merry men who died since the last call, with the band's `deployed` members (`RHPC::OnDie`, `0x493c9e`),
/// and tell the script who can still be replaced (#253).
pub fn note_deaths(c: &Campaign, deployed: &[usize], scene: &mut Scene, rt: Option<&mut ScriptRuntime>) {
    let down: Vec<usize> = scene.actions.heroes.iter().filter(|(_, h)| h.health <= 0).map(|(&h, _)| h).collect();
    for h in down {
        if !scene.named_hero(h) && !scene.reinforce.seen.contains(&h) {
            scene.reinforce.seen.push(h);
            if !spare(c, deployed).is_empty() {
                scene.reinforce.offered.push(h);
            }
        }
    }
    let Some(rt) = rt else { return };
    let spare = spare(c, deployed);
    let replaceable = |h: usize| {
        let p = crate::campaign::pc_index(&scene.sprites[h].label);
        !scene.reinforce.replaced(h) && spare.iter().any(|&b| Some(c.band[b].profile) == p)
    };
    let w = &rt.host.world;
    rt.host.replaceable = scene.reinforce.seen.iter().filter(|&&h| replaceable(h)).filter_map(|&h| w.entity_of_sprite(h)).collect();
}

/// Bring in the men whose time has come. Returns `(sprite, band member)` of each.
pub fn arrivals(
    c: &mut Campaign, deployed: &[usize], scene: &mut Scene, mut rt: Option<&mut ScriptRuntime>, gd: &GameData, tick: u64,
) -> Vec<(usize, usize)> {
    let due: Vec<_> = scene.reinforce.called.iter().filter(|c| c.1 <= tick).map(|c| c.0).collect();
    scene.reinforce.called.retain(|c| c.1 > tick);
    let mut deployed = deployed.to_vec();
    let mut out = Vec::new();
    for fallen in due {
        if scene.mission.exits.is_empty() {
            continue; // `0x4e23f1`: only a log line
        }
        let Some(b) = choose(c, &deployed, crate::campaign::pc_index(&scene.sprites[fallen].label)) else { continue };
        let exit = scene.mission.exits[c.random(scene.mission.exits.len())];
        let rhs = c.band[b].rhs().to_string();
        let start = crate::ai::archery::exit_off_map(exit, scene.backdrop.width as f32, scene.backdrop.height as f32);
        let dir = (exit.dir % 16) as u8;
        let Some(h) = scene.add_hero(gd, &rhs, start, (i32::from(exit.area), exit.layer), dir) else { continue };
        scene.reinforce.joined.push(Joined { rhs, sprite: h, fallen });
        if let Some(rt) = rt.as_deref_mut() {
            rt.add_hero(scene, h);
        }
        walk_in(c, scene, h, (f32::from(exit.x), f32::from(exit.y)));
        deployed.push(b);
        out.push((h, b));
    }
    out
}

/// Through the map edge to the point, then to a free spot within 50 px of it if one of 10 tries finds one
/// (`0x4e2575..0x4e2712`), walking.
fn walk_in(c: &mut Campaign, scene: &mut Scene, h: usize, inside: (f32, f32)) {
    let half = scene.nav.as_ref().map_or((0.0, 0.0), |n| n.half);
    let s = &mut scene.sprites[h];
    let Some(m) = s.motion.as_deref_mut() else { return };
    let area = scene.nav.as_ref().zip(m.area).map(|(n, a)| &n.areas[a]);
    let mut offset = || c.random(0x8000) as f32 * 100.0 / 32768.0 - 50.0;
    let spot = area.and_then(|a| {
        (0..10).map(|_| (inside.0 + offset(), inside.1 + offset())).find(|&p| a.contains(p) && a.segment_free(inside, p, half))
    });
    let point = |pos| PathPoint { pos, area: m.area.unwrap_or(0), layer: m.layer, link: None };
    let path: Vec<_> = std::iter::once(inside).chain(spot).map(point).collect();
    let obj = &s.rhs.objects[s.object];
    if m.follow(path, false, obj, obj.anim_table()) {
        (s.anim, s.anim_hold) = (m.anim, false);
    }
}

/// Put back the men who had come when the mission was saved, before its state is read.
pub fn restore(r: &Reinforcements, scene: &mut Scene, mut rt: Option<&mut ScriptRuntime>, gd: &GameData) -> anyhow::Result<()> {
    for j in &r.joined {
        let h = scene.add_hero(gd, &j.rhs, (0.0, 0.0), (-1, 0), 0);
        anyhow::ensure!(h == Some(j.sprite), "cannot put back the reinforcement {}", j.rhs);
        if let Some(rt) = rt.as_deref_mut() {
            rt.add_hero(scene, j.sprite);
        }
    }
    Ok(())
}
