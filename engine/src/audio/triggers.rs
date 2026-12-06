//! Gameplay audio trigger system: animation frame-flag footsteps & action SFX,
//! actor voice barks (`Barks`) on AI transitions and hero commands, combat/item SFX,
//! and spoken mission dialogue WAV resolution.
//!
//! Pure-Rust observer layer over [`Scene`], [`ActionEvent`], and [`UiEvent`]: does not
//! require modifying `ai/` or `actions/`.

use super::barks::BarkCategory;
use super::mixer::VoiceId;
use super::{ArmorKind, Audio, WeaponKind};
use crate::actions::{self, ActionEvent, Missile, NoiseKind, Order};
use crate::ai::{self, AiEvent, main_state, sub};
use crate::anim;
use crate::formats::profile::Profiles;
use crate::gamedata::GameData;
use crate::scene::{Scene, Sprite, SpriteKind};
use crate::script::ScriptRuntime;
use crate::script::host::UiEvent;
use crate::text::{TextSystem, mission_to_red_code};
use std::collections::HashMap;

/// Player character bark situation indices (`0..32`) verified in `Game.exe` (`RHelementactorpc` vtable+0x104 -> `0x49bfd0`).
pub mod pc_sit {
    /// Action start (`0x49ad47`) **[obs]**.
    pub const ACTION_START: usize = 0;
    /// Action finished (`0x49adfd`) **[obs]**.
    pub const ACTION_DONE: usize = 1;
    /// Heavy combat hit taken (`0x47361d`) **[obs]**.
    pub const HIT_HEAVY: usize = 2;
    /// Combat hit taken (`0x47362e`, `0x4737be`) **[obs]**.
    pub const HIT_LIGHT: usize = 5;
    /// Knocked down / KO (`0x473656`) **[obs]**.
    pub const DOWNED: usize = 7;
    /// Hero selected (`0x4dc0cb`) **[obs]**.
    pub const SELECTED: usize = 11;
    /// Move / general order acknowledged (`0x4df04a`, `0x4d7b1c`, `0x4bb59c`) **[obs]**.
    pub const MOVE_ORDER: usize = 12;
    /// Attack / combat order acknowledged (`0x49bed0`) **[obs]**.
    pub const ATTACK_ORDER: usize = 13;
    /// Order impossible / unreachable (`0x4df199`, `0x467d07`) **[obs]**.
    pub const IMPOSSIBLE: usize = 14;
    /// Special action / item use (`0x497ad1`) **[obs]**.
    pub const ITEM_USE: usize = 20;
    /// Loot / pickpocket body (`0x497d37`, `PCRH` & `PCLM`) **[obs]**.
    pub const LOOT_BODY: usize = 21;
    /// Healed by teammate or self (`0x497eac`) **[obs]**.
    pub const HEALED: usize = 22;
    /// Last item charge / ammo exhausted (`0x49f5a9` in `use_item` `0x49f520`) **[obs]**.
    pub const OUT_OF_AMMO: usize = 24;
}

/// Global NPC bark situation indices (`0..119`) from `Game.exe` `0x420d40` / `0x6ab3d8`
/// (`0..77` Soldiers `SD*`, `78..105` Civilians `CV*`, `106..119` VIPs `VP*`).
pub mod npc_sit {
    // Soldiers (SD E00..E77)
    /// "Ca va?" — checking a downed body **[inf]**.
    pub const SD_CHECK_BODY: usize = 0;
    /// "Leve-toi!" — waking a knocked-out comrade **[inf]**.
    pub const SD_WAKE_BODY: usize = 1;
    /// "Il est mort!" — inspecting a dead body **[inf]**.
    pub const SD_BODY_DEAD: usize = 2;
    /// "Halte!" — spotting a hero **[inf]**.
    pub const SD_HALT: usize = 4;
    /// "Defends-toi !" — engaging hero **[inf]**.
    pub const SD_DEFEND: usize = 5;
    /// "A l'assaut!" — charging hero **[inf]**.
    pub const SD_ATTACK: usize = 9;
    /// "Où est-il?" — searching for lost hero **[inf]**.
    pub const SD_WHERE: usize = 21;
    /// "Je ne le trouve pas!" — search failed **[inf]**.
    pub const SD_NOT_FOUND: usize = 22;
    /// "Bon sang de guepe!" — stung by wasps **[obs]**.
    pub const SD_WASPS: usize = 25;
    /// "Au secours! Sortez-moi d'ici!" — caught under a net **[inf]**.
    pub const SD_NETTED: usize = 26;
    /// "Qu'est-ce ?" — suspicious / shadow **[inf]**.
    pub const SD_WHAT: usize = 28;
    /// "Ouille!" — hit **[inf]**.
    pub const SD_OUCH: usize = 29;
    /// "Qu'est-ce que c'est?" — suspicious / noise **[inf]**.
    pub const SD_WHAT_IS_IT: usize = 33;
    /// "Hmm! Ca c'est gentil!" — noticing ale **[inf]**.
    pub const SD_ALE_NOTICE: usize = 34;
    /// "HUPS On ne boit pas..." — drinking ale **[inf]**.
    pub const SD_ALE_DRINK: usize = 36;
    /// "Ah, de l'or!" — noticing coins / purse **[inf]**.
    pub const SD_GOLD: usize = 40;
    /// "Il faut que je retourne a mon poste..." — returning to post **[inf]**.
    pub const SD_RETURN_POST: usize = 45;
    /// "Qui va la?..." — heard footsteps / whistle **[inf]**.
    pub const SD_WHO_GOES: usize = 47;
    /// "Alerte!!! Alerte!!!" — raising alarm **[obs]**.
    pub const SD_ALARM: usize = 51;
    /// "A moi, la garde!" — officer raising alarm **[inf]**.
    pub const SD_OFFICER_ALARM: usize = 67;

    // Civilians (CV E00..E27 -> global 78..105)
    /// "Oh, le pauvre!" — finding downed body **[inf]**.
    pub const CV_POOR_BODY: usize = 78;
    /// "Mais il est mort!" — finding dead body **[inf]**.
    pub const CV_DEAD_BODY: usize = 79;
    /// "Eh, le garde!" — running to alert guards **[inf]**.
    pub const CV_CALL_GUARD: usize = 80;
    /// "Qu'il est beau!" — admiring hero **[inf]**.
    pub const CV_ADMIRE: usize = 82;
    /// "A l'aide!" — fleeing in panic **[inf]**.
    pub const CV_HELP: usize = 83;
    /// "Pitie!" — scared / enemy reaction **[inf]**.
    pub const CV_MERCY: usize = 84;
    /// "Une bonne chopine..." — noticing ale **[inf]**.
    pub const CV_ALE: usize = 88;
    /// "Au secours, des guepes!" — stung by wasps **[obs]**.
    pub const CV_WASPS: usize = 93;
    /// "Oh! Quelle chance!" — noticing coins **[inf]**.
    pub const CV_GOLD: usize = 96;

    // VIPs (VP E00..E13 -> global 106..119)
    /// "Qu'on l'echarpe!" — spotting hero **[inf]**.
    pub const VP_ATTACK: usize = 106;
    /// "Je vais t'ecraser!" — engaging hero **[inf]**.
    pub const VP_CRUSH: usize = 108;
    /// "Argh!" — hit **[inf]**.
    pub const VP_HIT: usize = 109;
    /// VIP special strike / pressing weak adversary (`0x70` at `0x43e961` in `FUN_0043db20`) **[obs]**.
    pub const VP_SPECIAL_STRIKE: usize = 112;
    /// "De la biere Tiede!..." — noticing ale **[inf]**.
    pub const VP_ALE: usize = 115;
    /// "Des guepes?..." — stung by wasps **[inf]**.
    pub const VP_WASPS: usize = 118;
    /// "Hmm Si un serviteur la ramasse..." — noticing coins **[inf]**.
    pub const VP_GOLD: usize = 119;
}

/// `.fxg` sound effect IDs (`Robin Hood.fxg`) verified in `Game.exe` and `Characters/*.rhs`.
pub mod sfx_id {
    /// Bow release (`fx_0178.wav`, anim 93/94) **[obs]**.
    pub const BOW_RELEASE: u32 = 178;
    /// Punch impact group (`fx_0200`/`fx_0201`, anim 123) **[obs]**.
    pub const PUNCH: u32 = 199;
    /// Arrow flight/release (`fx_0205.wav`, anim 93/94) **[obs]**.
    pub const ARROW_WHOOSH: u32 = 205;
    /// Net throw/land (`fx_0209.wav`, anim 168) **[obs]**.
    pub const THROW_NET: u32 = 209;
    /// Apple throw (`fx_0210.wav`, anim 218) **[obs]**.
    pub const THROW_APPLE: u32 = 210;
    /// Whistle (`fx_0220.wav`, anim 254) **[obs]**.
    pub const WHISTLE: u32 = 220;
    /// Body drop / heavy fall group (`fx_0369`/`fx_0370`, anim 44/102) **[obs]**.
    pub const BODY_DROP: u32 = 378;
    /// Set down ale (`fx_0468.wav`, anim 241) **[obs]**.
    pub const SET_ALE: u32 = 468;
    /// Projectile hitting a character (`0x1d6`, `fx_0470.wav`, `Game.exe` `0x4b8868`) **[obs]**.
    pub const PROJECTILE_HIT_HUMAN: u32 = 470;
    /// Purse landing (`0x1fa`, `fx_0506.wav`, `Game.exe` `0x4b9200`) **[obs]**.
    pub const PURSE_LAND: u32 = 506;
    /// Wasps' nest landing / swarm (`0x1fb`, `fx_0507.wav`, `Game.exe` `0x4be1c5`) **[obs]**.
    pub const WASPS_NEST: u32 = 507;
    /// Catapult stone landing (`0x1fc`, `fx_0508.wav`, `Game.exe` `0x4ba970`) **[obs]**.
    pub const STONE_LAND: u32 = 508;
    /// Apple landing (`0x1fd`, `fx_0509.wav`, `Game.exe` `0x4a6370`) **[obs]**.
    pub const APPLE_LAND: u32 = 509;

    /// Arrow/projectile ground-impact `.fxg` group by ground material (`0..=7`) from `Game.exe`
    /// `0x4b9990` jump table `0x4b9a20` **[obs]**.
    pub fn arrow_ground_sfx(material: usize) -> u32 {
        match material {
            0 => 481, // 0x1e1
            1 => 500, // 0x1f4
            2 => 493, // 0x1ed
            7 => 487, // 0x1e7
            _ => 474, // 0x1da (materials 3..=6 and default)
        }
    }
}

/// Global minimum ticks between regular NPC barks (0.8 s at 25 Hz) **[inf]**.
pub const GLOBAL_NPC_BARK_COOLDOWN: u64 = 20;
/// Global minimum ticks between high-priority alert/spot NPC barks (0.32 s) **[inf]**.
pub const GLOBAL_ALERT_BARK_COOLDOWN: u64 = 8;
/// Per-NPC minimum ticks between barks (4.0 s) **[inf]**.
pub const PER_NPC_BARK_COOLDOWN: u64 = 100;
/// Global minimum ticks between hero command barks (0.48 s) **[inf]**.
pub const GLOBAL_HERO_BARK_COOLDOWN: u64 = 12;
/// Per-hero minimum ticks between barks (1.6 s) **[inf]**.
pub const PER_HERO_BARK_COOLDOWN: u64 = 40;
/// Cap on simultaneous frame-flag SFX triggered on a single tick to prevent crowd flood **[inf]**.
const MAX_FRAME_SFX_PER_TICK: usize = 6;
/// Dedup window (ticks) between animation frame-flag SFX and matching `ActionEvent` SFX.
const ACTION_SFX_DEDUP_TICKS: u64 = 6;

#[derive(Debug, Clone)]
struct ActorMeta {
    code: Option<String>,
    weapon: WeaponKind,
    armor: ArmorKind,
}

impl Default for ActorMeta {
    fn default() -> Self {
        Self {
            code: None,
            weapon: WeaponKind::Sword,
            armor: ArmorKind::Leather,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NpcSnapshot {
    main: u8,
    sub: u8,
    netted: bool,
    stung: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum BarkPriority {
    Low = 0,
    Normal = 1,
    High = 2,
}

#[derive(Debug, Clone)]
enum PendingTrigger {
    FrameSfx {
        sfx_id: u32,
        material: usize,
        pos: (f32, f32),
    },
    ActionSfx {
        sprite: Option<usize>,
        sfx_id: u32,
        pos: (f32, f32),
        volume: f32,
        tick: u64,
    },
    WeaponClash {
        kind: u8,
        weapon_a: WeaponKind,
        weapon_b: WeaponKind,
        pos: (f32, f32),
    },
    ArmorImpact {
        heavy: bool,
        weapon: WeaponKind,
        armor: ArmorKind,
        pos: (f32, f32),
    },
    Bark {
        sprite: usize,
        global_sit: usize,
        pos: (f32, f32),
        priority: BarkPriority,
        is_hero: bool,
        tick: u64,
    },
}

/// Stateful observer that converts scene ticks, AI transitions, animation frame flags, and
/// hero orders into rate-limited SFX and dialogue-bus voice barks.
pub struct GameplayAudio {
    meta: Vec<ActorMeta>,
    /// Previous `(group_idx, frame_idx)` per sprite for frame-start edge detection.
    last_frame: Vec<Option<(usize, usize)>>,
    /// Previous AI state snapshot indexed by `scene.ai.npcs` index.
    last_npc: Vec<NpcSnapshot>,
    /// Previous hero ammo totals `(sprite -> [u16; 3])` to detect out-of-ammo (`PC E24`).
    last_hero_ammo: HashMap<usize, [u16; 3]>,
    /// Last tick a given `(sprite, sfx_id)` fired from a frame flag (dedup against ActionEvents).
    recent_frame_sfx: HashMap<(usize, u32), u64>,
    /// `#264 ForbidNPCRemark`: blocked global remark ids indexed by sprite.
    forbidden_remarks: HashMap<usize, Vec<i32>>,
    /// Cooldown tracking.
    last_global_npc_bark: Option<u64>,
    last_global_hero_bark: Option<u64>,
    last_actor_bark: HashMap<usize, (u64, VoiceId)>,
    pending: Vec<PendingTrigger>,
    rng: u64,
}

impl GameplayAudio {
    /// Build a tracker synchronized to the initial state of `scene` (so tick 0 emits no false edges).
    pub fn new(gd: &GameData, scene: &Scene) -> Self {
        let profiles = Profiles::open_game(gd).ok();
        let meta = resolve_scene_actor_meta(scene, profiles.as_ref());
        let last_frame = scene
            .sprites
            .iter()
            .map(|sp| current_anim_frame(sp, 0))
            .collect();
        let last_npc = scene
            .ai
            .npcs
            .iter()
            .map(|n| snapshot_npc(scene, n))
            .collect();
        let last_hero_ammo = scene
            .actions
            .heroes
            .iter()
            .map(|(&si, h)| (si, h.ammo))
            .collect();
        Self {
            meta,
            last_frame,
            last_npc,
            last_hero_ammo,
            recent_frame_sfx: HashMap::new(),
            forbidden_remarks: HashMap::new(),
            last_global_npc_bark: None,
            last_global_hero_bark: None,
            last_actor_bark: HashMap::new(),
            pending: Vec::new(),
            rng: 0x517C_C1B7_2722_0A95,
        }
    }

    pub fn set_seed(&mut self, seed: u64) {
        self.rng = if seed == 0 { 1 } else { seed };
    }

    /// Synchronize `#264 ForbidNPCRemark` masks from the active script world onto sprite indices.
    pub fn sync_forbidden_remarks(&mut self, script: Option<&crate::script::ScriptRuntime>) {
        self.forbidden_remarks.clear();
        let Some(rt) = script else { return };
        for e in &rt.host.world.entities {
            if let Some(s) = e.sprite
                && !e.forbidden_remarks.is_empty()
            {
                self.forbidden_remarks.insert(s, e.forbidden_remarks.clone());
            }
        }
    }

    fn next_rand(&mut self) -> u64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x
    }

    /// Resolved 4-character bark code for `sprite_idx` (e.g. `"PCRH"`, `"SDHL"`, `"CVPM"`, `"VPSN"`).
    pub fn actor_code(&self, sprite_idx: usize) -> Option<&str> {
        self.meta.get(sprite_idx)?.code.as_deref()
    }

    pub fn weapon_of(&self, sprite_idx: usize) -> WeaponKind {
        self.meta.get(sprite_idx).map_or(WeaponKind::Sword, |m| m.weapon)
    }

    pub fn armor_of(&self, sprite_idx: usize) -> ArmorKind {
        self.meta.get(sprite_idx).map_or(ArmorKind::Leather, |m| m.armor)
    }

    /// Number of queued audio triggers awaiting [`Self::flush`].
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Drop queued triggers (used when running headless without an audio device).
    pub fn discard_pending(&mut self) {
        self.pending.clear();
    }

    /// Queue a hero selection bark (`PC E11`, `Game.exe` `0x4dc0cb`) **[obs]**.
    pub fn on_hero_selected(&mut self, scene: &Scene, hero: usize, tick: u64) {
        if let Some(pos) = sprite_pos(scene, hero) {
            self.pending.push(PendingTrigger::Bark {
                sprite: hero,
                global_sit: pc_sit::SELECTED,
                pos,
                priority: BarkPriority::Normal,
                is_hero: true,
                tick,
            });
        }
    }

    /// Queue a scripted-style NPC remark with `Game.exe`'s global NPC id (`FUN_00418c40(id, prio)`),
    /// e.g. a beggar's answer after being paid (99..102, `crate::world::BeggarEvent::Paid`) [obs].
    /// Priority `0` maps to [`BarkPriority::Low`] (`BARK_PAID_OUT`); positive priority (e.g. `10`)
    /// maps to [`BarkPriority::High`].
    pub fn on_npc_remark(
        &mut self,
        scene: &Scene,
        npc: usize,
        global_sit: usize,
        priority: u8,
        tick: u64,
    ) {
        if let Some(pos) = sprite_pos(scene, npc) {
            self.pending.push(PendingTrigger::Bark {
                sprite: npc,
                global_sit,
                pos,
                priority: if priority == 0 {
                    BarkPriority::Low
                } else {
                    BarkPriority::High
                },
                is_hero: false,
                tick,
            });
        }
    }

    /// Queue a hero movement bark (`PC E12` on valid path, `PC E14` on no path) **[obs]**.
    pub fn on_hero_move(&mut self, scene: &Scene, hero: usize, ok: bool, tick: u64) {
        if let Some(pos) = sprite_pos(scene, hero) {
            self.pending.push(PendingTrigger::Bark {
                sprite: hero,
                global_sit: if ok { pc_sit::MOVE_ORDER } else { pc_sit::IMPOSSIBLE },
                pos,
                priority: BarkPriority::Normal,
                is_hero: true,
                tick,
            });
        }
    }

    /// Queue a hero command bark for an [`Order`] (attack, heal, item use, or failure) **[obs]**.
    pub fn on_hero_order(&mut self, scene: &Scene, hero: usize, order: Order, ok: bool, tick: u64) {
        let Some(pos) = sprite_pos(scene, hero) else { return };
        let sit = if !ok {
            pc_sit::IMPOSSIBLE
        } else {
            match order {
                Order::Sword | Order::Shoot | Order::Punch | Order::Strangle | Order::Catapult => {
                    pc_sit::ATTACK_ORDER
                }
                Order::ThrowPurse
                | Order::ThrowNet
                | Order::ThrowWasps
                | Order::ThrowApple
                | Order::SetAle
                | Order::EatMeat
                | Order::Whistle
                | Order::Shield
                | Order::LegUp
                | Order::Disguise
                | Order::Spy => pc_sit::ITEM_USE,
                Order::Heal
                | Order::Revive
                | Order::Tie
                | Order::Carry
                | Order::Search
                | Order::Pickpocket => pc_sit::MOVE_ORDER,
            }
        };
        self.pending.push(PendingTrigger::Bark {
            sprite: hero,
            global_sit: sit,
            pos,
            priority: BarkPriority::Normal,
            is_hero: true,
            tick,
        });
    }

    /// Observe one stepped simulation tick of `scene` and queue animation frame-flag SFX,
    /// AI transition barks, and combat/item `ActionEvent` sounds.
    pub fn observe_tick(&mut self, scene: &Scene, tick: u64, action_events: &[ActionEvent]) {
        // Resize tracking tables if sprites were appended dynamically.
        if self.last_frame.len() < scene.sprites.len() {
            self.last_frame.resize(scene.sprites.len(), None);
        }
        if self.meta.len() < scene.sprites.len() {
            self.meta.resize(scene.sprites.len(), ActorMeta::default());
        }
        if self.last_npc.len() < scene.ai.npcs.len() {
            let start = self.last_npc.len();
            for n in &scene.ai.npcs[start..] {
                self.last_npc.push(snapshot_npc(scene, n));
            }
        }

        // 1. Animation frame-flag footsteps and frame-baked action SFX (`FUN_005bb5f0` -> `FUN_005ae380`).
        let mut frame_sfx_this_tick = 0usize;
        for (si, sp) in scene.sprites.iter().enumerate() {
            if sp.hidden || !matches!(sp.kind, SpriteKind::Hero | SpriteKind::Actor) {
                self.last_frame[si] = None;
                continue;
            }
            let cur = current_anim_frame(sp, tick);
            let prev = self.last_frame[si];
            self.last_frame[si] = cur;
            if cur == prev {
                continue;
            }
            let Some((gi, fi)) = cur else { continue };
            let Some(frame) = sp.object().groups.get(gi).and_then(|g| g.frames.get(fi)) else {
                continue;
            };
            if frame.flags == 0 {
                continue;
            }
            if frame_sfx_this_tick >= MAX_FRAME_SFX_PER_TICK {
                continue;
            }
            let pos = (sp.pos.0 as f32, sp.pos.1 as f32);
            let mat = scene.ai.materials.at(pos) as usize;
            let sfx_id = frame.flags as u32;
            self.recent_frame_sfx.insert((si, sfx_id), tick);
            self.pending.push(PendingTrigger::FrameSfx {
                sfx_id,
                material: mat,
                pos,
            });
            frame_sfx_this_tick += 1;
        }

        // 2. NPC AI state transitions (guards, civilians, VIPs).
        for (ni, npc) in scene.ai.npcs.iter().enumerate() {
            let cur = snapshot_npc(scene, npc);
            let prev = self.last_npc[ni];
            self.last_npc[ni] = cur;
            if cur == prev {
                continue;
            }
            let si = npc.sprite;
            if scene.sprites.get(si).is_none_or(|s| s.hidden) {
                continue;
            }
            let Some(code) = self.actor_code(si).map(str::to_string) else {
                continue;
            };
            let Some(cat) = BarkCategory::from_code(&code) else {
                continue;
            };
            let pos = sprite_pos(scene, si).unwrap_or((0.0, 0.0));

            if let Some((sit, priority)) =
                self.classify_npc_transition(cat, &code, prev, cur)
            {
                self.pending.push(PendingTrigger::Bark {
                    sprite: si,
                    global_sit: sit,
                    pos,
                    priority,
                    is_hero: false,
                    tick,
                });
            }
        }

        // 2b. Explicit AI events (Alert / Detected) in case a guard re-alerts within the same state.
        for ev in &scene.ai.events {
            match *ev {
                AiEvent::Alert { npc: si, pos } => {
                    if let Some(code) = self.actor_code(si)
                        && let Some(cat) = BarkCategory::from_code(code)
                    {
                        let sit = match cat {
                            BarkCategory::Soldier => {
                                if code.eq_ignore_ascii_case("SDOF") {
                                    npc_sit::SD_OFFICER_ALARM
                                } else {
                                    npc_sit::SD_ALARM
                                }
                            }
                            BarkCategory::Civilian => npc_sit::CV_CALL_GUARD,
                            BarkCategory::Vip => npc_sit::VP_ATTACK,
                            BarkCategory::Pc => continue,
                        };
                        self.pending.push(PendingTrigger::Bark {
                            sprite: si,
                            global_sit: sit,
                            pos,
                            priority: BarkPriority::High,
                            is_hero: false,
                            tick,
                        });
                    }
                }
                AiEvent::Detected { npc: si, .. } => {
                    if let Some(code) = self.actor_code(si)
                        && let Some(cat) = BarkCategory::from_code(code)
                    {
                        let pos = sprite_pos(scene, si).unwrap_or((0.0, 0.0));
                        let sit = match cat {
                            BarkCategory::Soldier => self.pick_sd_spot(),
                            BarkCategory::Civilian => npc_sit::CV_ADMIRE,
                            BarkCategory::Vip => npc_sit::VP_ATTACK,
                            BarkCategory::Pc => continue,
                        };
                        self.pending.push(PendingTrigger::Bark {
                            sprite: si,
                            global_sit: sit,
                            pos,
                            priority: BarkPriority::High,
                            is_hero: false,
                            tick,
                        });
                    }
                }
                AiEvent::AdversaryWeak { npc: si, .. } => {
                    // `FUN_0043db20(1)` (`0x43e946..0x43e972`): soldier presses weak/exhausted foe
                    // with bark `0x09` ("A l'assaut!") or armoured VIP bark `0x70` (112) [obs].
                    if let Some(code) = self.actor_code(si)
                        && let Some(cat) = BarkCategory::from_code(code)
                    {
                        let pos = sprite_pos(scene, si).unwrap_or((0.0, 0.0));
                        let sit = match cat {
                            BarkCategory::Soldier => npc_sit::SD_ATTACK,
                            BarkCategory::Vip => npc_sit::VP_SPECIAL_STRIKE,
                            BarkCategory::Civilian | BarkCategory::Pc => continue,
                        };
                        self.pending.push(PendingTrigger::Bark {
                            sprite: si,
                            global_sit: sit,
                            pos,
                            priority: BarkPriority::High,
                            is_hero: false,
                            tick,
                        });
                    }
                }
                AiEvent::SearchNothingFound { npc: si } => {
                    // `FUN_0043d530` (`0x43d6ca..0x43d6ee`): seek queue exhausted without quick or
                    // quiet flags (`(flags & 0x18) == 0`) → `FUN_00418c40(0x2d, 0)` [C].
                    if let Some(code) = self.actor_code(si)
                        && matches!(BarkCategory::from_code(code), Some(BarkCategory::Soldier))
                    {
                        let pos = sprite_pos(scene, si).unwrap_or((0.0, 0.0));
                        self.pending.push(PendingTrigger::Bark {
                            sprite: si,
                            global_sit: npc_sit::SD_RETURN_POST,
                            pos,
                            priority: BarkPriority::Low,
                            is_hero: false,
                            tick,
                        });
                    }
                }
                _ => {}
            }
        }

        // 3. Action / combat / item events.
        for ev in action_events {
            self.observe_action_event(scene, tick, ev);
        }

        // 4. Out-of-ammo detection for heroes (`PC E24`, `0x49f5a9` in `use_item`) [obs].
        for (&si, hero) in &scene.actions.heroes {
            let prev = self.last_hero_ammo.insert(si, hero.ammo);
            if let Some(prev_ammo) = prev {
                let depleted = prev_ammo
                    .iter()
                    .zip(hero.ammo.iter())
                    .any(|(&before, &after)| before > 0 && after == 0);
                if depleted && let Some(pos) = sprite_pos(scene, si) {
                    self.pending.push(PendingTrigger::Bark {
                        sprite: si,
                        global_sit: pc_sit::OUT_OF_AMMO,
                        pos,
                        priority: BarkPriority::Normal,
                        is_hero: true,
                        tick,
                    });
                }
            }
        }
    }

    fn pick_sd_spot(&mut self) -> usize {
        const CHOICES: [usize; 3] = [npc_sit::SD_HALT, npc_sit::SD_DEFEND, npc_sit::SD_ATTACK];
        CHOICES[(self.next_rand() as usize) % CHOICES.len()]
    }

    fn pick_sd_suspicious(&mut self) -> usize {
        const CHOICES: [usize; 3] = [npc_sit::SD_WHAT, npc_sit::SD_WHAT_IS_IT, npc_sit::SD_WHO_GOES];
        CHOICES[(self.next_rand() as usize) % CHOICES.len()]
    }

    fn classify_npc_transition(
        &mut self,
        cat: BarkCategory,
        code: &str,
        prev: NpcSnapshot,
        cur: NpcSnapshot,
    ) -> Option<(usize, BarkPriority)> {
        // Stung by wasps (anim 166).
        if cur.stung && !prev.stung {
            let sit = match cat {
                BarkCategory::Soldier => npc_sit::SD_WASPS,
                BarkCategory::Civilian => npc_sit::CV_WASPS,
                BarkCategory::Vip => npc_sit::VP_WASPS,
                BarkCategory::Pc => return None,
            };
            return Some((sit, BarkPriority::High));
        }

        // Caught under a net.
        if cur.netted && !prev.netted {
            let sit = match cat {
                BarkCategory::Soldier => npc_sit::SD_NETTED,
                BarkCategory::Civilian => npc_sit::CV_HELP,
                BarkCategory::Vip => npc_sit::VP_HIT,
                BarkCategory::Pc => return None,
            };
            return Some((sit, BarkPriority::High));
        }

        if cur.main == prev.main && cur.sub == prev.sub {
            return None;
        }

        match cat {
            BarkCategory::Soldier => match cur.sub {
                sub::RUN_TO_ALERT_SOLDIERS | sub::SEEKING_COMBAT_ALERT_REACTIONTIME => {
                    let sit = if code.eq_ignore_ascii_case("SDOF") {
                        npc_sit::SD_OFFICER_ALARM
                    } else {
                        npc_sit::SD_ALARM
                    };
                    Some((sit, BarkPriority::High))
                }
                sub::ATTACKING_REACTIONTIME
                | sub::ATTACKING_REACTIONTIME_TURNING
                | sub::RUNNING_TO_ENEMY
                    if prev.main != main_state::ATTACKING =>
                {
                    Some((self.pick_sd_spot(), BarkPriority::High))
                }
                sub::BODY_REACTIONTIME | sub::SEEKING_BODY => {
                    Some((npc_sit::SD_CHECK_BODY, BarkPriority::Normal))
                }
                sub::LOOKING_DEAD_BODY => Some((npc_sit::SD_BODY_DEAD, BarkPriority::Normal)),
                sub::AWAKENING_SLEEPER => Some((npc_sit::SD_WAKE_BODY, BarkPriority::Normal)),
                sub::ALE_REACTIONTIME => Some((npc_sit::SD_ALE_NOTICE, BarkPriority::Normal)),
                sub::DRINKING_ALE => Some((npc_sit::SD_ALE_DRINK, BarkPriority::Low)),
                sub::MONEY_REACTIONTIME => Some((npc_sit::SD_GOLD, BarkPriority::Normal)),
                sub::SEEKPOINT if prev.main != main_state::SEEKING => {
                    Some((npc_sit::SD_WHERE, BarkPriority::Low))
                }
                sub::SEEKPOINT_WATCHING => Some((npc_sit::SD_NOT_FOUND, BarkPriority::Low)),
                sub::LOOKING_SHADOW
                | sub::WONDERING_WATCHING
                | sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME
                | sub::SEEKING_JUST_WATCHING
                    if prev.main == main_state::DEFAULT =>
                {
                    Some((self.pick_sd_suspicious(), BarkPriority::Low))
                }
                sub::GOTOROUTE if prev.main == main_state::ATTACKING => {
                    Some((npc_sit::SD_RETURN_POST, BarkPriority::Low))
                }
                sub::GOT_HIT => Some((npc_sit::SD_OUCH, BarkPriority::Normal)),
                _ => None,
            },
            BarkCategory::Civilian => match cur.sub {
                sub::CIVILIAN_ADMIRING_HERO => Some((npc_sit::CV_ADMIRE, BarkPriority::Low)),
                sub::CIVILIAN_ENEMY_REACTIONTIME => Some((npc_sit::CV_MERCY, BarkPriority::High)),
                sub::FLEEING_PANIC => Some((npc_sit::CV_HELP, BarkPriority::High)),
                sub::RUN_TO_ALERT_SOLDIERS => Some((npc_sit::CV_CALL_GUARD, BarkPriority::High)),
                sub::CIVILIAN_BODY_REACTIONTIME => {
                    Some((npc_sit::CV_POOR_BODY, BarkPriority::Normal))
                }
                sub::LOOKING_DEAD_BODY => Some((npc_sit::CV_DEAD_BODY, BarkPriority::Normal)),
                sub::ALE_REACTIONTIME => Some((npc_sit::CV_ALE, BarkPriority::Low)),
                sub::MONEY_REACTIONTIME => Some((npc_sit::CV_GOLD, BarkPriority::Low)),
                _ => None,
            },
            BarkCategory::Vip => match cur.sub {
                sub::ATTACKING_REACTIONTIME
                | sub::ATTACKING_REACTIONTIME_TURNING
                | sub::RUNNING_TO_ENEMY
                    if prev.main != main_state::ATTACKING =>
                {
                    let sit = if self.next_rand() & 1 == 0 {
                        npc_sit::VP_ATTACK
                    } else {
                        npc_sit::VP_CRUSH
                    };
                    Some((sit, BarkPriority::High))
                }
                sub::GOT_HIT => Some((npc_sit::VP_HIT, BarkPriority::Normal)),
                sub::ALE_REACTIONTIME => Some((npc_sit::VP_ALE, BarkPriority::Normal)),
                sub::MONEY_REACTIONTIME => Some((npc_sit::VP_GOLD, BarkPriority::Normal)),
                _ => None,
            },
            BarkCategory::Pc => None,
        }
    }

    fn observe_action_event(&mut self, scene: &Scene, tick: u64, ev: &ActionEvent) {
        match *ev {
            ActionEvent::ArrowShot { by, .. } => {
                if let Some(pos) = sprite_pos(scene, by) {
                    self.pending.push(PendingTrigger::ActionSfx {
                        sprite: Some(by),
                        sfx_id: sfx_id::BOW_RELEASE,
                        pos,
                        volume: 1.0,
                        tick,
                    });
                }
            }
            ActionEvent::ArrowLanded { pos, hit, .. } => {
                let sfx = if hit.is_some() {
                    sfx_id::PROJECTILE_HIT_HUMAN
                } else {
                    let mat = scene.ai.materials.at(pos) as usize;
                    sfx_id::arrow_ground_sfx(mat)
                };
                self.pending.push(PendingTrigger::ActionSfx {
                    sprite: None,
                    sfx_id: sfx,
                    pos,
                    volume: 1.0,
                    tick,
                });
            }
            ActionEvent::MissileLanded { kind, pos, hit, .. } => {
                let (sfx, vol) = if hit.is_some() {
                    (sfx_id::PROJECTILE_HIT_HUMAN, 1.0)
                } else {
                    match kind {
                        Missile::Stone => (sfx_id::STONE_LAND, 1.0),
                        Missile::Apple => (sfx_id::APPLE_LAND, 1.0),
                        Missile::Purse => (sfx_id::PURSE_LAND, 1.0),
                        Missile::Coin => (sfx_id::PURSE_LAND, 0.55),
                        Missile::Nest => (sfx_id::WASPS_NEST, 1.0),
                        Missile::Net => (sfx_id::THROW_NET, 1.0),
                        Missile::Arrow => {
                            let mat = scene.ai.materials.at(pos) as usize;
                            (sfx_id::arrow_ground_sfx(mat), 1.0)
                        }
                    }
                };
                self.pending.push(PendingTrigger::ActionSfx {
                    sprite: None,
                    sfx_id: sfx,
                    pos,
                    volume: vol,
                    tick,
                });
            }
            ActionEvent::Strike { by, target, parried, health, .. } => {
                let pos = sprite_pos(scene, target)
                    .or_else(|| sprite_pos(scene, by))
                    .unwrap_or((0.0, 0.0));
                if parried {
                    let kind = if health >= 15 { 2 } else { 1 };
                    self.pending.push(PendingTrigger::WeaponClash {
                        kind,
                        weapon_a: self.weapon_of(target),
                        weapon_b: self.weapon_of(by),
                        pos,
                    });
                } else {
                    self.pending.push(PendingTrigger::ArmorImpact {
                        heavy: health >= 15,
                        weapon: self.weapon_of(by),
                        armor: self.armor_of(target),
                        pos,
                    });
                }
            }
            ActionEvent::Noise { pos, kind, source, .. } => match kind {
                NoiseKind::Punch => {
                    self.pending.push(PendingTrigger::ActionSfx {
                        sprite: Some(source),
                        sfx_id: sfx_id::PUNCH,
                        pos,
                        volume: 1.0,
                        tick,
                    });
                }
                NoiseKind::BodyDrop => {
                    self.pending.push(PendingTrigger::ActionSfx {
                        sprite: Some(source),
                        sfx_id: sfx_id::BODY_DROP,
                        pos,
                        volume: 0.9,
                        tick,
                    });
                }
                _ => {}
            },
            ActionEvent::Whistled { by, .. } => {
                if let Some(pos) = sprite_pos(scene, by) {
                    self.pending.push(PendingTrigger::ActionSfx {
                        sprite: Some(by),
                        sfx_id: sfx_id::WHISTLE,
                        pos,
                        volume: 1.0,
                        tick,
                    });
                }
            }
            ActionEvent::Healed { target, .. } => {
                if let Some(pos) = sprite_pos(scene, target) {
                    self.pending.push(PendingTrigger::Bark {
                        sprite: target,
                        global_sit: pc_sit::HEALED,
                        pos,
                        priority: BarkPriority::Normal,
                        is_hero: true,
                        tick,
                    });
                }
            }
            ActionEvent::Stole { by, .. } => {
                if let Some(pos) = sprite_pos(scene, by) {
                    self.pending.push(PendingTrigger::ActionSfx {
                        sprite: Some(by),
                        sfx_id: sfx_id::PURSE_LAND,
                        pos,
                        volume: 0.65,
                        tick,
                    });
                    self.pending.push(PendingTrigger::Bark {
                        sprite: by,
                        global_sit: pc_sit::LOOT_BODY,
                        pos,
                        priority: BarkPriority::Normal,
                        is_hero: true,
                        tick,
                    });
                }
            }
            ActionEvent::Hit { target, hit, .. } => {
                let is_hero = scene.actions.heroes.contains_key(&target);
                if let Some(pos) = sprite_pos(scene, target) {
                    if is_hero {
                        let sit = if hit.health > 25 {
                            pc_sit::HIT_HEAVY
                        } else {
                            pc_sit::HIT_LIGHT
                        };
                        self.pending.push(PendingTrigger::Bark {
                            sprite: target,
                            global_sit: sit,
                            pos,
                            priority: BarkPriority::Normal,
                            is_hero: true,
                            tick,
                        });
                    } else if let Some(code) = self.actor_code(target)
                        && let Some(cat) = BarkCategory::from_code(code)
                    {
                        let sit = match cat {
                            BarkCategory::Soldier => Some(npc_sit::SD_OUCH),
                            BarkCategory::Vip => Some(npc_sit::VP_HIT),
                            _ => None,
                        };
                        if let Some(global_sit) = sit {
                            self.pending.push(PendingTrigger::Bark {
                                sprite: target,
                                global_sit,
                                pos,
                                priority: BarkPriority::Normal,
                                is_hero: false,
                                tick,
                            });
                        }
                    }
                }
            }
            ActionEvent::KnockedOut { target, .. } => {
                if scene.actions.heroes.contains_key(&target)
                    && let Some(pos) = sprite_pos(scene, target)
                {
                    self.pending.push(PendingTrigger::Bark {
                        sprite: target,
                        global_sit: pc_sit::DOWNED,
                        pos,
                        priority: BarkPriority::High,
                        is_hero: true,
                        tick,
                    });
                }
            }
            _ => {}
        }
    }

    /// Play all queued triggers through `audio`, applying cooldowns, deduplication, and 2D
    /// range checks. Returns the number of voices started.
    pub fn flush(&mut self, audio: &mut Audio) -> usize {
        let triggers = std::mem::take(&mut self.pending);
        let mut played = 0usize;

        for tr in triggers {
            match tr {
                PendingTrigger::FrameSfx { sfx_id, material, pos } => {
                    if !audio.is_audible(pos) {
                        continue;
                    }
                    if let Ok(Some(_)) = audio.play_sfx_material(sfx_id, material, Some(pos)) {
                        played += 1;
                    }
                }
                PendingTrigger::ActionSfx { sprite, sfx_id, pos, volume, tick } => {
                    // Skip if an animation frame flag already triggered this exact SFX recently.
                    if let Some(si) = sprite
                        && self
                            .recent_frame_sfx
                            .get(&(si, sfx_id))
                            .is_some_and(|&t| tick.saturating_sub(t) <= ACTION_SFX_DEDUP_TICKS)
                    {
                        continue;
                    }
                    if !audio.is_audible(pos) {
                        continue;
                    }
                    if let Ok(Some(_)) = audio.play_sfx_scaled(sfx_id, Some(pos), volume) {
                        played += 1;
                    }
                }
                PendingTrigger::WeaponClash { kind, weapon_a, weapon_b, pos } => {
                    if !audio.is_audible(pos) {
                        continue;
                    }
                    if let Ok(Some(_)) = audio.play_weapon_clash(kind, weapon_a, weapon_b, Some(pos)) {
                        played += 1;
                    }
                }
                PendingTrigger::ArmorImpact { heavy, weapon, armor, pos } => {
                    if !audio.is_audible(pos) {
                        continue;
                    }
                    if let Ok(Some(_)) = audio.play_armor_impact(heavy, weapon, armor, Some(pos)) {
                        played += 1;
                    }
                }
                PendingTrigger::Bark { sprite, global_sit, pos, priority, is_hero, tick } => {
                    if self.try_play_bark(audio, sprite, global_sit, pos, priority, is_hero, tick) {
                        played += 1;
                    }
                }
            }
        }
        played
    }

    /// Observe one tick and immediately flush triggers to `audio`.
    pub fn step(
        &mut self,
        scene: &Scene,
        tick: u64,
        action_events: &[ActionEvent],
        audio: &mut Audio,
    ) -> usize {
        self.observe_tick(scene, tick, action_events);
        self.flush(audio)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_play_bark(
        &mut self,
        audio: &mut Audio,
        sprite: usize,
        global_sit: usize,
        pos: (f32, f32),
        priority: BarkPriority,
        is_hero: bool,
        tick: u64,
    ) -> bool {
        if !is_hero
            && self
                .forbidden_remarks
                .get(&sprite)
                .is_some_and(|list| list.contains(&(global_sit as i32)))
        {
            return false;
        }
        let Some(code) = self.actor_code(sprite).map(str::to_string) else {
            return false;
        };
        // Non-hero barks must be audible at current camera before consuming cooldown.
        let bark_pos = if is_hero { Some(pos) } else {
            if !audio.is_audible(pos) {
                return false;
            }
            Some(pos)
        };

        // Check global cooldown.
        if is_hero {
            if let Some(last) = self.last_global_hero_bark
                && tick.saturating_sub(last) < GLOBAL_HERO_BARK_COOLDOWN
                && priority < BarkPriority::High
            {
                return false;
            }
        } else {
            let min_gap = if priority >= BarkPriority::High {
                GLOBAL_ALERT_BARK_COOLDOWN
            } else {
                GLOBAL_NPC_BARK_COOLDOWN
            };
            if let Some(last) = self.last_global_npc_bark
                && tick.saturating_sub(last) < min_gap
            {
                return false;
            }
        }

        // Check per-actor cooldown.
        let per_actor_gap = if is_hero {
            PER_HERO_BARK_COOLDOWN
        } else {
            PER_NPC_BARK_COOLDOWN
        };
        if let Some(&(last_t, prev_vid)) = self.last_actor_bark.get(&sprite) {
            if tick.saturating_sub(last_t) < per_actor_gap && priority < BarkPriority::High {
                return false;
            }
            if audio.is_voice_playing(prev_vid) {
                if priority < BarkPriority::High {
                    return false;
                }
                audio.stop_voice(prev_vid);
            }
        }

        match audio.play_bark_global(&code, global_sit, bark_pos) {
            Ok(Some(vid)) => {
                if is_hero {
                    self.last_global_hero_bark = Some(tick);
                } else {
                    self.last_global_npc_bark = Some(tick);
                }
                self.last_actor_bark.insert(sprite, (tick, vid));
                true
            }
            _ => false,
        }
    }
}

/// Look up the spoken dialogue WAV filename for `(mission, dialog_idx, line_idx)` from `.red` + `Level.res`.
pub fn resolve_dialog_wav(
    sys: &TextSystem,
    mission: &str,
    dialog_idx: usize,
    line_idx: usize,
) -> Option<String> {
    let code = mission_to_red_code(mission)?;
    let briefing = sys.briefing(code)?;
    let dlg = briefing.dialogs.get(dialog_idx)?;
    sys.level_res.wave(dlg.wave_id)?.get(line_idx).cloned()
}

/// Play audio for a script [`UiEvent`] (`Speech` or `Dialog`) through the dialogue channel.
///
/// - `UiEvent::Dialog { text }` plays the matching `2047/data/Text/Dialogues/*.wav` line.
/// - `UiEvent::Speech { speaker, text }`:
///   - If `text >= 0xf4240`, resolves `text` directly as a `Level.res` `WAVE` ID.
///   - Otherwise plays the speaker's `NEUF` bark (`RecordSpeak` `0x572ef0` passes global NPC ID `< 120`;
///     `RecordSpeakPC` `0x5730b0` passes PC ID `0..31`), falling back to mission dialogue WAVs if needed.
pub fn play_script_ui_event(
    audio: &mut Audio,
    sys: &TextSystem,
    scene: &Scene,
    script: Option<&ScriptRuntime>,
    triggers: &GameplayAudio,
    ev: &UiEvent,
) -> Option<VoiceId> {
    match *ev {
        UiEvent::Dialog { text } => {
            if text < 0 {
                return None;
            }
            let wav = if text >= 0xf4240 {
                sys.level_res.wave(text as u32).and_then(|w| w.first()).cloned()
            } else {
                resolve_dialog_wav(sys, &scene.mission_name, text as usize, 0)
            }?;
            audio.play_dialog_wav(&wav).ok().flatten()
        }
        UiEvent::Speech { speaker, text } => {
            if text < 0 {
                return None;
            }
            // Direct Level.res WAVE ID?
            if text >= 0xf4240
                && let Some(wav) = sys.level_res.wave(text as u32).and_then(|w| w.first())
            {
                return audio.play_dialog_wav(wav).ok().flatten();
            }
            // Scripted actor bark (`RecordSpeak` / `RecordSpeakPC`).
            if let Some(ent_idx) = speaker
                && let Some(rt) = script
                && let Some(ent) = rt.host.world.entities.get(ent_idx)
                && let Some(si) = ent.sprite
                && let Some(code) = triggers.actor_code(si)
            {
                let pos = sprite_pos(scene, si);
                if let Ok(Some(vid)) = audio.play_bark_global(code, text as usize, pos) {
                    return Some(vid);
                }
            }
            // Fallback: spoken mission dialogue line from `2047/data/Text/Dialogues/`.
            let idx = text as usize;
            let wav = resolve_dialog_wav(sys, &scene.mission_name, idx, 0)
                .or_else(|| resolve_dialog_wav(sys, &scene.mission_name, 0, idx))?;
            audio.play_dialog_wav(&wav).ok().flatten()
        }
        _ => None,
    }
}

fn sprite_pos(scene: &Scene, sprite_idx: usize) -> Option<(f32, f32)> {
    let sp = scene.sprites.get(sprite_idx)?;
    if let Some(m) = sp.motion.as_deref() {
        Some(m.pos)
    } else {
        Some((sp.pos.0 as f32, sp.pos.1 as f32))
    }
}

fn current_anim_frame(sp: &Sprite, tick: u64) -> Option<(usize, usize)> {
    if let Some(m) = sp.motion.as_deref().filter(|m| m.is_moving()) {
        let g = sp.object().groups.get(m.group)?;
        if g.frames.is_empty() {
            return None;
        }
        return Some((m.group, m.frame.min(g.frames.len() - 1)));
    }
    let (gi, t) = match sp.walk_state(tick) {
        Some(w) => (w.group, tick + sp.walk.as_ref().map_or(0, |w| w.offset)),
        None => (sp.group, tick.saturating_sub(sp.anim_start)),
    };
    let g = sp.object().groups.get(gi)?;
    let fi = if sp.anim_hold && t >= anim::group_ticks(g) {
        g.frames.len().checked_sub(1)?
    } else {
        anim::frame_index_at(g, t)?
    };
    Some((gi, fi))
}

fn snapshot_npc(scene: &Scene, npc: &ai::Npc) -> NpcSnapshot {
    let si = npc.sprite;
    let netted = npc.sub == sub::UNDER_NET
        || scene.actions.npcs.get(&si).is_some_and(|n| n.netted.is_some());
    let stung = scene
        .sprites
        .get(si)
        .is_some_and(|s| s.anim == actions::ids::STUNG);
    NpcSnapshot {
        main: npc.main,
        sub: npc.sub,
        netted,
        stung,
    }
}

fn resolve_scene_actor_meta(scene: &Scene, profiles: Option<&Profiles>) -> Vec<ActorMeta> {
    // Map lowercase .rhs stem -> actor 4-letter code from profile.cpf.
    let mut rhs_to_code: HashMap<String, String> = HashMap::new();
    if let Some(p) = profiles {
        for entry in p.pcs.iter().chain(&p.soldiers).chain(&p.civilians) {
            if !entry.code.is_empty() {
                rhs_to_code
                    .entry(entry.rhs.to_ascii_lowercase())
                    .or_insert_with(|| entry.code.clone());
            }
        }
    }

    // Build sprite -> actor index map from `scene.ai.npcs`.
    let mut sprite_to_actor: HashMap<usize, usize> = HashMap::new();
    for npc in &scene.ai.npcs {
        sprite_to_actor.insert(npc.sprite, npc.actor);
    }

    let mut out = Vec::with_capacity(scene.sprites.len());
    for (si, sp) in scene.sprites.iter().enumerate() {
        let (code, stem) = match sp.kind {
            SpriteKind::Hero => {
                let stem = sp.label.split(" (").next().unwrap_or(&sp.label);
                let code = rhs_to_code
                    .get(&stem.to_ascii_lowercase())
                    .cloned()
                    .or_else(|| fallback_pc_code(stem));
                (code, stem.to_string())
            }
            SpriteKind::Actor => {
                let actor_entry = sprite_to_actor
                    .get(&si)
                    .and_then(|&ai| scene.actors.get(ai));
                let stem = actor_entry
                    .and_then(|a| a.rhs.clone())
                    .unwrap_or_else(|| {
                        sp.label
                            .split_once(' ')
                            .map_or(sp.label.as_str(), |(_, rest)| rest)
                            .to_string()
                    });
                let code = actor_entry
                    .and_then(|a| a.class_code.clone())
                    .filter(|c| !c.is_empty() && BarkCategory::from_code(c).is_some())
                    .or_else(|| {
                        let first = sp.label.split_whitespace().next().unwrap_or("");
                        BarkCategory::from_code(first).map(|_| first.to_string())
                    })
                    .or_else(|| rhs_to_code.get(&stem.to_ascii_lowercase()).cloned());
                (code, stem)
            }
            _ => (None, String::new()),
        };
        let weapon = infer_weapon(code.as_deref(), &stem);
        let armor = infer_armor(code.as_deref(), &stem);
        out.push(ActorMeta { code, weapon, armor });
    }
    out
}

fn fallback_pc_code(stem: &str) -> Option<String> {
    let lower = stem.to_ascii_lowercase();
    let code = if lower.starts_with("robin") {
        "PCRH"
    } else if lower.starts_with("littlejohn") {
        "PCLJ"
    } else if lower.starts_with("will") {
        "PCWS"
    } else if lower.starts_with("friar") || lower.contains("tuck") {
        "PCFT"
    } else if lower.starts_with("stute") {
        "PCST"
    } else if lower.starts_with("lady") || lower.contains("marian") {
        "PCLM"
    } else if lower == "merrymana" {
        "PCMA"
    } else if lower == "merrymanb" {
        "PCMB"
    } else if lower == "merrymanc" {
        "PCMC"
    } else {
        return None;
    };
    Some(code.to_string())
}

/// Infer melee weapon material class (`wo`/`st`/`ci`/`sw`) from actor code / `.rhs` stem **[inf]**.
fn infer_weapon(code: Option<&str>, stem: &str) -> WeaponKind {
    let lower = stem.to_ascii_lowercase();
    match code.unwrap_or("") {
        "PCLJ" | "PCFT" | "PCMC" | "SDMD" | "SDTM" => WeaponKind::Wood,
        "SDHL" | "SDLN" => WeaponKind::Steel,
        "PCST" | "PCWS" | "PCMB" => WeaponKind::Club,
        _ if lower.contains("staff") || lower.contains("tuck") || lower.contains("littlejohn") => {
            WeaponKind::Wood
        }
        _ if lower.contains("guard") => WeaponKind::Steel,
        _ => WeaponKind::Sword,
    }
}

/// Infer armor class (`lt`/`cm`/`pl`) from actor code / `.rhs` stem **[inf]**.
fn infer_armor(code: Option<&str>, stem: &str) -> ArmorKind {
    let lower = stem.to_ascii_lowercase();
    match code.unwrap_or("") {
        "SDRD" | "SDKN" | "VPGG" | "VPPJ" | "VPGL" | "VPSK" => ArmorKind::Plate,
        "SDSW" | "SDOF" | "SDCB" | "VPSN" => ArmorKind::Chainmail,
        _ if lower.contains("knight") => ArmorKind::Plate,
        _ if lower.contains("soldier") || lower.contains("officier") => ArmorKind::Chainmail,
        _ => ArmorKind::Leather,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::Hit;
    use crate::audio::FRAMES_PER_TICK;
    use crate::gamedata::test_game_data;

    #[test]
    fn resolves_actor_codes_and_triggers_hero_barks_with_cooldowns() {
        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut audio = Audio::new_offline(&gd).unwrap();
        let mut trig = GameplayAudio::new(&gd, &scene);

        let heroes = scene.heroes();
        assert!(!heroes.is_empty());
        let robin = heroes[0];
        assert_eq!(trig.actor_code(robin), Some("PCRH"));
        let pos = sprite_pos(&scene, robin).unwrap();
        audio.set_camera_center(pos);

        // At least some soldiers & civilians in H01 resolve to SD* / CV* codes.
        let npc_codes: Vec<&str> = scene
            .ai
            .npcs
            .iter()
            .filter_map(|n| trig.actor_code(n.sprite))
            .collect();
        assert!(npc_codes.iter().any(|c| c.starts_with("SD")), "expected SD* guards in H01");
        assert!(npc_codes.iter().any(|c| c.starts_with("CV")), "expected CV* civilians in H01");

        // Hero selection bark plays immediately.
        trig.on_hero_selected(&scene, robin, 10);
        assert_eq!(trig.flush(&mut audio), 1);

        // Immediate second command within cooldown is rate-limited.
        trig.on_hero_move(&scene, robin, true, 12);
        assert_eq!(trig.flush(&mut audio), 0);

        // After per-hero cooldown expires (and previous voice finishes), attack/heal/item barks play.
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        trig.on_hero_order(&scene, robin, Order::Shoot, true, 100);
        assert_eq!(trig.flush(&mut audio), 1);

        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        trig.on_hero_order(&scene, robin, Order::ThrowPurse, true, 200);
        assert_eq!(trig.flush(&mut audio), 1);
    }

    #[test]
    fn triggers_npc_ai_transition_barks_with_cooldowns() {
        let Some(gd) = test_game_data() else { return };
        let mut scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut audio = Audio::new_offline(&gd).unwrap();
        let mut trig = GameplayAudio::new(&gd, &scene);

        // Pick a guard with a valid SD* code and center camera on them.
        let guard_idx = scene
            .ai
            .npcs
            .iter()
            .position(|n| trig.actor_code(n.sprite).is_some_and(|c| c.starts_with("SD")))
            .expect("guard in H01");
        let guard_sp = scene.ai.npcs[guard_idx].sprite;
        let gpos = sprite_pos(&scene, guard_sp).unwrap();
        audio.set_camera_center(gpos);

        // Transition: DEFAULT -> WONDERING_WATCHING (suspicious).
        scene.ai.npcs[guard_idx].main = main_state::WONDERING;
        scene.ai.npcs[guard_idx].sub = sub::WONDERING_WATCHING;
        assert!(trig.step(&scene, 10, &[], &mut audio) >= 1, "suspicious bark should play");

        // Transition: immediately to SEEKPOINT within cooldown -> suppressed by per-actor cooldown.
        scene.ai.npcs[guard_idx].main = main_state::SEEKING;
        scene.ai.npcs[guard_idx].sub = sub::SEEKPOINT;
        assert_eq!(trig.step(&scene, 15, &[], &mut audio), 0, "cooldown should suppress spam");

        // High-priority transition: stung by wasps (anim 166) overrides per-actor cooldown after global alert gap.
        scene.sprites[guard_sp].anim = actions::ids::STUNG;
        assert!(trig.step(&scene, 30, &[], &mut audio) >= 1, "wasps bark should play");

        // Transition: caught under net after cooldown.
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        scene.ai.npcs[guard_idx].sub = sub::UNDER_NET;
        assert!(trig.step(&scene, 200, &[], &mut audio) >= 1, "netted bark should play");

        // Transition: noticing ale, coins, body, alarm.
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        scene.ai.npcs[guard_idx].sub = sub::ALE_REACTIONTIME;
        assert!(trig.step(&scene, 400, &[], &mut audio) >= 1, "ale bark should play");

        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        scene.ai.npcs[guard_idx].sub = sub::MONEY_REACTIONTIME;
        assert!(trig.step(&scene, 600, &[], &mut audio) >= 1, "coins bark should play");

        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        scene.ai.npcs[guard_idx].sub = sub::LOOKING_DEAD_BODY;
        assert!(trig.step(&scene, 800, &[], &mut audio) >= 1, "body bark should play");

        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        scene.ai.npcs[guard_idx].sub = sub::RUN_TO_ALERT_SOLDIERS;
        assert!(trig.step(&scene, 1000, &[], &mut audio) >= 1, "alarm bark should play");
    }

    #[test]
    fn triggers_frame_flag_footsteps_and_combat_item_sfx() {
        let Some(gd) = test_game_data() else { return };
        let mut scene = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        let mut audio = Audio::new_offline(&gd).unwrap();
        let mut trig = GameplayAudio::new(&gd, &scene);

        let robin = scene.heroes()[0];
        let start = sprite_pos(&scene, robin).unwrap();
        audio.set_camera_center(start);
        assert_eq!(scene.order_move(&[robin], (start.0 + 160.0, start.1 + 30.0), false), 1);

        let mut footsteps = 0usize;
        for t in 1..=35 {
            scene.step(t);
            let evs = scene.drain_action_events();
            footsteps += trig.step(&scene, t, &evs, &mut audio);
        }
        assert!(footsteps >= 2, "expected walking footsteps from frame flags, got {footsteps}");

        let target = *scene.actions.npcs.keys().next().unwrap();
        let combat_events = vec![
            ActionEvent::ArrowShot { tick: 40, by: robin, target },
            ActionEvent::ArrowLanded { tick: 41, pos: start, hit: Some(target) },
            ActionEvent::ArrowLanded { tick: 42, pos: start, hit: None },
            ActionEvent::MissileLanded { tick: 43, kind: Missile::Stone, pos: start, hit: None },
            ActionEvent::MissileLanded { tick: 44, kind: Missile::Purse, pos: start, hit: None },
            ActionEvent::MissileLanded { tick: 45, kind: Missile::Nest, pos: start, hit: None },
            ActionEvent::MissileLanded { tick: 46, kind: Missile::Net, pos: start, hit: None },
            ActionEvent::Strike { tick: 47, by: robin, target, slot: 0, health: 20, ko: 0, parried: true },
            ActionEvent::Strike { tick: 48, by: robin, target, slot: 0, health: 20, ko: 0, parried: false },
            ActionEvent::Noise { tick: 49, pos: start, kind: NoiseKind::Punch, radius: 150.0, source: robin },
            ActionEvent::Whistled { tick: 50, by: robin },
            ActionEvent::Healed { tick: 51, target: robin, by: robin, amount: 75 },
            ActionEvent::Hit { tick: 52, target: robin, source: Some(target), hit: Hit { health: 10, ko: 0 } },
        ];
        let played = trig.step(&scene, 52, &combat_events, &mut audio);
        assert!(played >= 10, "expected combat & item SFX to play, got {played}");
        let mix = audio.render_frames(FRAMES_PER_TICK * 5);
        assert!(mix.iter().any(|&s| s.abs() > 0.01));
    }

    #[test]
    fn resolves_and_plays_spoken_mission_dialogues() {
        let Some(gd) = test_game_data() else { return };
        let mut sys = TextSystem::load(&gd).unwrap();
        sys.set_mission("H05_Lin_EC");
        let scene = Scene::load(&gd, "H05_Lin_EC").unwrap();
        let mut audio = Audio::new_offline(&gd).unwrap();
        let trig = GameplayAudio::new(&gd, &scene);

        // H05 dialog 0 has 4 spoken lines under 2047/data/Text/Dialogues/.
        for line in 0..4 {
            let wav = resolve_dialog_wav(&sys, "H05_Lin_EC", 0, line).expect("dialog wav");
            assert!(audio.resolve_dialogue_path(&wav).is_some(), "missing {wav}");
        }

        // UiEvent::Dialog plays line 0 through the dialogue channel.
        let v_dlg = play_script_ui_event(
            &mut audio,
            &sys,
            &scene,
            None,
            &trig,
            &UiEvent::Dialog { text: 0 },
        );
        assert!(v_dlg.is_some());

        // UiEvent::Speech with no speaker falls back to mission dialogue WAV.
        let v_sp = play_script_ui_event(
            &mut audio,
            &sys,
            &scene,
            None,
            &trig,
            &UiEvent::Speech { speaker: None, text: 0 },
        );
        assert!(v_sp.is_some());
    }

    #[test]
    fn forbid_npc_remark_blocks_only_forbidden_id() {
        use crate::script::ScriptRuntime;
        use crate::script::world::{EntityKind, handle, tag};
        use rhvm::{ArgKind, NativeArg, NativeHost};

        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "Emb01_FoA_EC").unwrap();
        let mut rt = ScriptRuntime::load(&gd, &scene).unwrap().expect("Emb01 script");
        let mut audio = Audio::new_offline(&gd).unwrap();
        let mut trig = GameplayAudio::new(&gd, &scene);

        let (npc_ent, npc_sprite) = rt
            .host
            .world
            .entities
            .iter()
            .enumerate()
            .find_map(|(i, e)| {
                let s = e.sprite.filter(|&sp| trig.actor_code(sp).is_some())?;
                (e.kind == EntityKind::Soldier).then_some((i, s))
            })
            .expect("Emb01 soldier entity");
        let pos = sprite_pos(&scene, npc_sprite).unwrap();
        audio.set_camera_center(pos);

        let npc_h = handle(tag::ACTOR, npc_ent);
        rt.host
            .call(
                264,
                &[
                    NativeArg::Handle(ArgKind::Actor, npc_h),
                    NativeArg::Int(npc_sit::SD_WHAT as i32),
                    NativeArg::Int(1),
                ],
            )
            .unwrap();
        trig.sync_forbidden_remarks(Some(&rt));

        assert!(
            !trig.try_play_bark(&mut audio, npc_sprite, npc_sit::SD_WHAT, pos, BarkPriority::Normal, false, 10),
            "forbidden remark must not play"
        );
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        assert!(
            trig.try_play_bark(&mut audio, npc_sprite, npc_sit::SD_HALT, pos, BarkPriority::Normal, false, 200),
            "other remarks for the same NPC must still play"
        );

        // Lifting the forbid mask re-enables the remark.
        rt.host
            .call(
                264,
                &[
                    NativeArg::Handle(ArgKind::Actor, npc_h),
                    NativeArg::Int(npc_sit::SD_WHAT as i32),
                    NativeArg::Int(0),
                ],
            )
            .unwrap();
        trig.sync_forbidden_remarks(Some(&rt));
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        assert!(
            trig.try_play_bark(&mut audio, npc_sprite, npc_sit::SD_WHAT, pos, BarkPriority::Normal, false, 400),
            "clearing ForbidNPCRemark should allow the remark again"
        );
    }

    /// P3-3 regression: `on_npc_remark` maps priority `0` (`BARK_PAID_OUT`) to `BarkPriority::Low`
    /// and positive priority (`10`) to `BarkPriority::High`.
    #[test]
    fn paid_out_beggar_bark_uses_low_priority() {
        let Some(gd) = crate::gamedata::test_game_data() else { return };
        let scene = Scene::load(&gd, "H12_Not_MP").unwrap();
        let beggar = scene.world.beggars.beggars.first().expect("H12 beggar").sprite;
        let mut trig = GameplayAudio::new(&gd, &scene);
        trig.on_npc_remark(
            &scene,
            beggar,
            crate::world::beggars::BARK_PAID_OUT as usize,
            crate::world::BEGGAR_PAID_OUT_PRIORITY,
            10,
        );
        trig.on_npc_remark(
            &scene,
            beggar,
            crate::world::beggars::BARK_REVEALED_MORE as usize,
            crate::world::BEGGAR_BARK_PRIORITY,
            11,
        );
        assert_eq!(trig.pending.len(), 2);
        assert!(matches!(
            trig.pending[0],
            PendingTrigger::Bark { priority: BarkPriority::Low, .. }
        ));
        assert!(matches!(
            trig.pending[1],
            PendingTrigger::Bark { priority: BarkPriority::High, .. }
        ));
    }
}
