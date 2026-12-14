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
use crate::formats::actors::ActorKind;
use crate::formats::profile::Profiles;
use crate::gamedata::GameData;
use crate::scene::{Scene, Sprite, SpriteKind};
use crate::script::ScriptRuntime;
use crate::script::host::UiEvent;
use crate::text::{TextSystem, mission_to_red_code};
use std::collections::HashMap;

/// Player character bark situation indices (`0..32`) verified in `Game.exe`
/// (`RHelementactorpc` `vtable+0x104` → `0x49bfd0`, all 37 callers decoded) **[obs]**.
pub mod pc_sit {
    /// Draw sword / enter combat stance (PC order 52, `0x49ad47`) **[obs]**.
    pub const DRAW_WEAPON: usize = 0;
    /// Hit taken reaction (orders 40/104/111 `0x49adfd`, order 96 `0x49ad6e`) **[obs]**.
    pub const HIT_TAKEN: usize = 1;
    /// Heavy blow landed on enemy (`damage > 50`, `0x47361d`) **[obs]**.
    pub const BLOW_HEAVY: usize = 2;
    /// Low/light sword strike swing (orders 59/60/63/64, 50% chance, `0x49ada2`) **[obs]**.
    pub const STRIKE_LOW: usize = 3;
    /// Heavy/power sword strike swing (orders 71/72/75, 50% chance, `0x49add6`) **[obs]**.
    pub const STRIKE_HEAVY: usize = 4;
    /// Light blow landed on enemy (`damage <= 50`, `0x47362e`, `0x4737be`) **[obs]**.
    pub const BLOW_LIGHT: usize = 5;
    /// Special combat order acknowledged (element `0x52`, `0x49bf03`) **[obs]**.
    pub const SPECIAL_ATTACK_ORDER: usize = 6;
    /// Enemy killed / defeated (`0x473656`) **[obs]**.
    pub const ENEMY_DOWNED: usize = 7;
    /// Heavy wound taken (`> 20` HP lost in one hit, `0x49b9ac`) **[obs]**.
    pub const WOUNDED: usize = 8;
    /// Dying / dropped to 0 HP without clover (`0x49b98c`) **[obs]**.
    pub const DYING: usize = 10;
    /// Hero selected (`0x4dc0cb`) **[obs]**.
    pub const SELECTED: usize = 11;
    /// Move / general order acknowledged (`0x4df04a`, `0x4d7b1c`, `0x4bb59c`) **[obs]**.
    pub const MOVE_ORDER: usize = 12;
    /// Attack / combat order acknowledged (element `0x51`, `0x49bed0`) **[obs]**.
    pub const ATTACK_ORDER: usize = 13;
    /// Order impossible / unreachable (`0x4df199`, `0x467d07`, `0x4cb280`, …) **[obs]**.
    pub const IMPOSSIBLE: usize = 14;
    /// Hidden in bush / stealth posture `0x10` (`0x4a0b90`, `0x4a0c39`) **[obs]**.
    pub const HIDDEN_BUSH: usize = 15;
    /// Throw / drop carried body (PC order 125, `0x49a4f5`) **[obs]**.
    pub const DROP_BODY: usize = 16;
    /// Four-leaved clover recovery (`0x4a05c8` in `FUN_004a05a0`) **[obs]**.
    pub const CLOVER_REVIVE: usize = 19;
    /// Special action / item use (`0x497ad1`) **[obs]**.
    pub const ITEM_USE: usize = 20;
    /// Loot / pickpocket body (`0x497d37`, `PCRH` & `PCLM`) **[obs]**.
    pub const LOOT_BODY: usize = 21;
    /// Healed by teammate or self (`0x497eac`, +75 HP) **[obs]**.
    pub const HEALED: usize = 22;
    /// Freed / woken up from KO or net (`0x477a25`) **[obs]**.
    pub const REVIVED: usize = 23;
    /// Last item charge / ammo exhausted (`0x49f5a9` in `use_item` `0x49f520`) **[obs]**.
    pub const OUT_OF_AMMO: usize = 24;
    /// Hit / event reaction (`0x4744e7`) **[obs]**.
    pub const STUNNED_EVENT: usize = 25;
}

/// Global NPC bark situation indices (`0..119`) verified against all 115 callers of
/// `FUN_00418c40` and the label table `0x420d40` / `0x6ab3d8`
/// (`0..77` Soldiers `SD*`, `78..105` Civilians `CV*`, `106..119` VIPs `VP*`).
pub mod npc_sit {
    // Soldiers (SD E00..E77)
    /// "Ca va?" — checking a downed body (`0x4345b8`) **[obs]**.
    pub const SD_CHECK_BODY: usize = 0;
    /// "Leve-toi!" — waking a knocked-out comrade (`0x4276ac`, `sub::AWAKENING_SLEEPER`) **[obs]**.
    pub const SD_WAKE_BODY: usize = 1;
    /// "Il est mort!" — inspecting a dead body (`0x4277ae`) **[obs]**.
    pub const SD_BODY_DEAD: usize = 2;
    /// "Declinez votre identite!" — questioning disguised beggar (`0x433374`) **[obs]**.
    pub const SD_IDENTIFY: usize = 3;
    /// "Halte!" — spotting a hero (`0x4327ff`, `0x43dd37`) **[obs]**.
    pub const SD_HALT: usize = 4;
    /// "Defends-toi !" — soldier entering the swordfight (`FUN_0042fe00` `0x42ff40`; armoured VIPs
    /// say [`VP_CRUSH`] instead) [bin].
    pub const SD_DEFEND: usize = 5;
    /// "Hahaaaaa!" — landing a hit on a hero in combat (`0x42e01f`) **[obs]**.
    pub const SD_HIT_HERO: usize = 7;
    /// "A l'assaut!" — charging / pressing weak hero (`0x42f657`, `0x43e972`, `0x44bc28`) **[obs]**.
    pub const SD_ATTACK: usize = 9;
    /// "Un de moins!" — downing a hero in combat (`0x42e063`, `0x42aeb5`) **[obs]**.
    pub const SD_HERO_DOWN: usize = 10;
    /// "Il est trop fort !" — retreating from strong foe (`0x432097`) **[obs]**.
    pub const SD_TOO_STRONG: usize = 11;
    /// "Sire, un cadavre, Sire!" — soldier reporting body to officer (`0x0d`, `0x60`) **[obs]**.
    pub const SD_REPORT_BODY: usize = 13;
    /// "Sire, des ennemis, Sire!" — soldier reporting enemies to officer (`0x0e`, `0x60`) **[obs]**.
    pub const SD_REPORT_ENEMY: usize = 14;
    /// "Sire, un probleme, Sire !" — soldier reporting problem to officer (`0x0f`, `0x60`) **[obs]**.
    pub const SD_REPORT_PROBLEM: usize = 15;
    /// "Sire, un garde manque a l'appel, Sire!" — soldier reporting missing comrade (`0x10`, `0x60`) **[obs]**.
    pub const SD_REPORT_MISSING: usize = 16;
    /// "Sire, la-bas, Sire!" — soldier pointing during report (`0x11`, `0x61`) **[obs]**.
    pub const SD_REPORT_THERE: usize = 17;
    /// "Où est-il?" — starting search (`0x4444fb`, `sub::SEEKPOINT`) **[obs]**.
    pub const SD_WHERE: usize = 21;
    /// "Je ne le trouve pas!" — search failed (`0x43ceca`) **[obs]**.
    pub const SD_NOT_FOUND: usize = 22;
    /// "Bon sang de guepe!" — stung by wasps (`0x4a3ed9`) **[obs]**.
    pub const SD_WASPS: usize = 25;
    /// "Au secours! Sortez-moi d'ici!" — caught under a net (`0x4781fe`, order 133) **[obs]**.
    pub const SD_NETTED: usize = 26;
    /// "Aidons-les!" — discovering multiple downed bodies (`0x4345b4`) **[obs]**.
    pub const SD_HELP_BODIES: usize = 27;
    /// "Qu'est-ce ?" — suspicious / shadow (`0x4271c0`, `0x4272d5`, `0x433d36`) **[obs]**.
    pub const SD_WHAT: usize = 28;
    /// "Ouille!" — hit while alive (`0x48ed57`, `flags = 0x02`) **[obs]**.
    pub const SD_OUCH: usize = 29;
    /// "Ahhhh..." — killed (`0x48ed57`, `flags = 0x02`) **[obs]**.
    pub const SD_DIE: usize = 30;
    /// "Mohfefour!" — strangled / gagged (`0x49a6c4`) **[obs]**.
    pub const SD_STRANGLED: usize = 32;
    /// "Qu'est-ce que c'est?" — suspicious object / noise (`0x4347c7`, `0x43491f`) **[obs]**.
    pub const SD_WHAT_IS_IT: usize = 33;
    /// "Hmm! Ca c'est gentil!" — noticing ale (`0x4255cd`) **[obs]**.
    pub const SD_ALE_NOTICE: usize = 34;
    /// "On ne boit pas en service !" — refusing ale (`0x425691`) **[obs]**.
    pub const SD_ALE_REFUSE: usize = 35;
    /// "HUPS On ne boit pas..." — drinking ale (`0x434cf9`) **[obs]**.
    pub const SD_ALE_DRINK: usize = 36;
    /// "Ah, de l'or!" — noticing coins / purse (`0x425a77`) **[obs]**.
    pub const SD_GOLD: usize = 40;
    /// "Cet argent ne m'appartient pas!" — refusing gold (`0x425b43`) **[obs]**.
    pub const SD_GOLD_REFUSE: usize = 41;
    /// "Il faut que je retourne a mon poste..." — search ended (`0x43d6e3`) **[obs]**.
    pub const SD_RETURN_POST: usize = 45;
    /// "Allons chercher des secours!" — fleeing to fetch help (`0x413538`, `0x432097`) **[obs]**.
    pub const SD_GET_HELP: usize = 46;
    /// "Qui va la?..." — heard footsteps / whistle (`0x4339be`, `0x433aa4`, `0x433bc4`, `0x433c99`) **[obs]**.
    pub const SD_WHO_GOES: usize = 47;
    /// "Alerte!!! Alerte!!!" — raising alarm (`0x44a38f`) **[obs]**.
    pub const SD_ALARM: usize = 51;
    /// "Montrez-moi ce que vous savez faire!" — officer spotting hero (`0x431b42`) **[obs]**.
    pub const SD_OFFICER_SPOT: usize = 55;
    /// "A moi, la garde!" — officer raising alarm / calling search group (`0x43`, `0x43bf61`) **[obs]**.
    pub const SD_OFFICER_ALARM: usize = 67;
    /// "Examinez les alentours! Execution!" — officer instructing group (`0x44`, `0x68`) **[obs]**.
    pub const SD_OFFICER_SEARCH: usize = 68;
    /// "Trouvez-moi ce tire au flanc! Execution!" — officer instructing missing-comrade search (`0x45`, `0x68`) **[obs]**.
    pub const SD_OFFICER_FIND_MISSING: usize = 69;

    // Civilians (CV E00..E27 -> global 78..105)
    /// "Oh, le pauvre!" — finding downed body (`0x40d863`) **[obs]**.
    pub const CV_POOR_BODY: usize = 78;
    /// "Mais il est mort!" — finding dead body (paired with `78` at `0x41950a`) **[obs]**.
    pub const CV_DEAD_BODY: usize = 79;
    /// "Eh, le garde!" — running to alert guards (`0x40cd8e`) **[obs]**.
    pub const CV_CALL_GUARD: usize = 80;
    /// "Qu'il est beau!" — admiring hero (`0x40d4ee`) **[obs]**.
    pub const CV_ADMIRE: usize = 82;
    /// "A l'aide!" — fleeing in panic (`0x40c28b`, `0x40c308`, `0x40d289`, `0x40d589`, `0x40e7b2`, `0x413538`) **[obs]**.
    pub const CV_HELP: usize = 83;
    /// "Pitie!" — civilian hit while alive (`0x48ed16`, `flags = 0x02`) **[obs]**.
    pub const CV_MERCY: usize = 84;
    /// "hennnfff" — civilian killed (`0x48ed16`, `flags = 0x02`) **[obs]**.
    pub const CV_DIE: usize = 85;
    /// "Une bonne chopine..." — civilian ale line: label only (`0x420d40` debug-name table); no
    /// `FUN_00418c40` caller pushes `0x58` and civilians never take the ale reaction, so Game.exe
    /// never plays it [bin: call-site scan]. Kept for the table; the engine does not trigger it.
    pub const CV_ALE: usize = 88;
    /// "Mais qui a fait ca?" — civilian caught under a net (`0x478212`, order 133) **[obs]**.
    pub const CV_NETTED: usize = 91;
    /// "Au secours, des guepes!" — stung by wasps **[obs]**.
    pub const CV_WASPS: usize = 93;
    /// "Oh! Quelle chance!" — civilian coin line: label only (`0x420d40`); no `FUN_00418c40` caller
    /// pushes `0x60`, so Game.exe never plays it [bin: call-site scan]. Not triggered by the engine.
    pub const CV_GOLD: usize = 96;

    // VIPs (VP E00..E13 -> global 106..119)
    /// "Qu'on l'echarpe!" — spotting hero (`0x431b20`) **[obs]**.
    pub const VP_ATTACK: usize = 106;
    /// "Ahhh! Poussez-vous, bande d'incapables!" — VIP stepping in (`0x42a823`) **[obs]**.
    pub const VP_PUSH_ASIDE: usize = 107;
    /// "Je vais t'ecraser!" — armoured VIP entering the swordfight (`FUN_0042fe00` `0x42ff35`:
    /// `vfunc +0xf8` ? `0x6c` : `0x05`, then `(4, 0xa0)`, timer 20) [bin].
    pub const VP_CRUSH: usize = 108;
    /// "Argh!" — VIP hit while alive (`0x48ed08`/`0x48ed49`, `flags = 0x02`) **[obs]**.
    pub const VP_HIT: usize = 109;
    /// "Noir tout est si noir" — VIP killed (`0x48ed08`/`0x48ed49`, `flags = 0x02`) **[obs]**.
    pub const VP_DIE: usize = 110;
    /// "Ca fait mal, hein?" — VIP landing a hit on a hero (`0x42e00b`) **[obs]**.
    pub const VP_HIT_HERO: usize = 111;
    /// VIP special strike / pressing weak adversary (`0x70` at `0x43e961` in `FUN_0043db20`) **[obs]**.
    pub const VP_SPECIAL_STRIKE: usize = 112;
    /// "Pff trop facile" — VIP downing a hero (`0x42e052`) **[obs]**.
    pub const VP_HERO_DOWN: usize = 113;
    /// "De la biere Tiede!..." — noticing ale (`0x425698`) **[obs]**.
    pub const VP_ALE: usize = 115;
    /// "Des guepes?..." — stung by wasps (`0x4bcd0e`) **[obs]**.
    pub const VP_WASPS: usize = 118;
    /// "Hmm Si un serviteur la ramasse..." — noticing coins (`0x425b39`) **[obs]**.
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
    /// A missile lost in water (`0x1d6`, `fx_0470.wav`, `FUN_004b8860(…, 1)`) [bin].
    pub const SPLASH: u32 = 470;
    /// Arrow hitting a character (`0x1fe`, the arrow's `vfunc +0x74` = `0x4a6ff0`) [bin]; apples and
    /// stones play their landing sound (`0x4a6370`, `0x4ba970`).
    pub const ARROW_HIT: u32 = 510;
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

/// Global minimum ticks between any two PC barks (`DAT_006c08f2 = 0x19` at `0x49c1a7`, 1.0 s) **[obs]**.
pub const GLOBAL_HERO_BARK_COOLDOWN: u64 = 25;
/// Per-hero cooldown for `E11` (hero selected) (`0x96` at `0x49c14f`, 6.0 s) **[obs]**.
pub const PER_HERO_SELECTED_COOLDOWN: u64 = 150;
/// Per-hero per-situation cooldown for all other PC barks (`0x4b` at `0x49c14c`, 3.0 s) **[obs]**.
pub const PER_HERO_SIT_COOLDOWN: u64 = 75;
/// Standard NPC remark cooldown (`0xc8` at `0x419502`/`0x41950c`/`0x419516`, 8.0 s) **[obs]**.
pub const NPC_STANDARD_BARK_COOLDOWN: u64 = 200;
/// Short cooldown for `SD_OUCH` (`29`) (`0x0a` at `0x4194fa`, 0.4 s) **[obs]**.
pub const NPC_OUCH_BARK_COOLDOWN: u64 = 10;
/// Long per-actor cooldown for `SD_ALE_DRINK` (`36`) (`0x3e8` at `0x419526`, 40.0 s) **[obs]**.
pub const NPC_DRUNK_BARK_COOLDOWN: u64 = 1000;

/// Bark flags matching `FUN_00418c40` (`0x418d51..0x418dc3`) and `0x49bfd0` (`0x49c012..0x49c102`) **[obs]**.
pub const BARK_FLAG_ALLOW_INCAPACITATED: u16 = 0x01;
/// Stop and interrupt any currently playing bark of this actor (`0x418db0`, `0x49c0f2`) **[obs]**.
pub const BARK_FLAG_INTERRUPT: u16 = 0x02;
/// Bypass cooldown checks (`0x418d51`, `0x49c012`) **[obs]**.
pub const BARK_FLAG_BYPASS_COOLDOWN: u16 = 0x08;
/// `FUN_00418c40` flag `0x100`: post event `0x3b` (end of bark) to the speaker when the voice ends;
/// only the radio report bark (`0x60`, `push 0x102` at `0x4295fb`) uses it [bin]. Surfaced through
/// [`GameplayAudio::drain_bark_ends`].
pub const BARK_FLAG_END_EVENT: u16 = 0x100;
/// Bark length assumed for an end-event bark playing a stream of unknown length: the `0x60`
/// timeout (`push 0x96`) **[eng]**.
const BARK_END_FALLBACK_TICKS: u64 = 150;

/// NPC cooldown scope bitmask matching `FUN_00419970` / `FUN_00419b20` (`0x419bd6..0x419c29`) **[obs]**.
const COOLDOWN_SCOPE_SAME_VOICE: u8 = 0x01;
const COOLDOWN_SCOPE_ALL_CIVILIANS: u8 = 0x02;
const COOLDOWN_SCOPE_ALL_SOLDIERS: u8 = 0x04;
const COOLDOWN_SCOPE_ALL_NPCS: u8 = COOLDOWN_SCOPE_ALL_CIVILIANS | COOLDOWN_SCOPE_ALL_SOLDIERS;
const COOLDOWN_SCOPE_SAME_ACTOR: u8 = 0x08;

/// Cap on simultaneous frame-flag SFX triggered on a single tick to prevent crowd flood **[inf]**.
const MAX_FRAME_SFX_PER_TICK: usize = 6;
/// Dedup window (ticks) between animation frame-flag SFX and matching `ActionEvent` SFX.
const ACTION_SFX_DEDUP_TICKS: u64 = 6;

/// Whether PC bark situation `sit` (`0..32`) is allowed at `comments_frequency` (`0..=9`),
/// decoded directly from the cascading switch at `Game.exe` `0x49c029` (`0x49c1d8..0x49c269`) **[obs]**.
pub fn pc_bark_allowed_at_frequency(sit: usize, freq: u8) -> bool {
    if freq == 0 {
        return false;
    }
    if freq >= 9 {
        return true;
    }
    let min_freq: u8 = match sit {
        11 => 9,
        12 => 8,
        13 => 7,
        1 | 4 | 6 | 17..=21 => 6,
        22 | 23 => 5,
        2 | 5 | 7 | 9 | 15 => 4,
        3 | 16 | 24 | 25 => 3,
        0 | 8 | 10 | 14 => 2,
        _ => 1, // 26..=31
    };
    freq >= min_freq
}

/// Decoded `Game.exe` `0x41955c` / `0x419570` NPC cooldown entries `(duration_ticks, scope_flags)`
/// added to the global `0x6c07b8` list after `FUN_00418c40` plays `global_sit` (`0..120`) **[obs]**.
fn npc_bark_cooldown_entries(global_sit: usize) -> &'static [(u64, u8)] {
    match global_sit {
        // Case 1 (0x4194f8): SD_OUCH -> 10 ticks, same voice.
        29 => &[(NPC_OUCH_BARK_COOLDOWN, COOLDOWN_SCOPE_SAME_VOICE)],
        // Case 2 (0x419514): SD_ALE_DRINK -> 200 ticks same voice + 1000 ticks same actor.
        36 => &[
            (NPC_STANDARD_BARK_COOLDOWN, COOLDOWN_SCOPE_SAME_VOICE),
            (NPC_DRUNK_BARK_COOLDOWN, COOLDOWN_SCOPE_SAME_ACTOR),
        ],
        // Case 3 (0x41950a): CV_POOR_BODY / CV_DEAD_BODY -> 200 ticks across all NPCs.
        78 | 79 => &[(NPC_STANDARD_BARK_COOLDOWN, COOLDOWN_SCOPE_ALL_NPCS)],
        // Case 4 (0x419534): 41 un-throttled situations (officer dialogues, death groans, beggar answers).
        12..=24
        | 30
        | 31
        | 50
        | 57..=60
        | 62..=72
        | 77
        | 84
        | 85
        | 98..=102
        | 109
        | 110 => &[],
        // Case 0 (0x419500): remaining 75 situations in 0..120 -> 200 ticks, same voice.
        0..=119 => &[(NPC_STANDARD_BARK_COOLDOWN, COOLDOWN_SCOPE_SAME_VOICE)],
        _ => &[],
    }
}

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

#[derive(Debug, Clone)]
struct NpcBarkCooldown {
    global_sit: usize,
    scope: u8,
    actor_code: String,
    is_soldier: bool,
    sprite: usize,
    until_tick: u64,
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
        /// `Game.exe` `FUN_00418c40` / `0x49bfd0` flag bitmask (`BARK_FLAG_*`).
        flags: u16,
        is_hero: bool,
        tick: u64,
    },
}

/// Stateful observer that converts scene ticks, AI transitions, animation frame flags, and
/// hero orders into rate-limited SFX and comments-bus voice barks.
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
    /// Global PC bark cooldown expiry tick (`DAT_006c08f2`, 25 ticks) **[obs]**.
    hero_global_cooldown_until: u64,
    /// Characters killed or knocked out by this tick's action events: their `Died` / `KnockedOut`
    /// bark owns the moment, so the same tick's `Hit` bark is not queued in front of it.
    downed_this_tick: Vec<usize>,
    /// Per-hero per-situation cooldown expiry ticks (`[hero+0x560]`, 150 ticks for E11, 75 otherwise) **[obs]**.
    hero_sit_cooldowns: HashMap<(usize, usize), u64>,
    /// Global active NPC cooldown entries (`0x6c07b8` in `FUN_00419970` / `FUN_00419b20`) **[obs]**.
    npc_cooldowns: Vec<NpcBarkCooldown>,
    /// Currently playing bark voice per sprite (for `BARK_FLAG_INTERRUPT` / overlap check).
    active_actor_voice: HashMap<usize, VoiceId>,
    /// Barks queued with [`BARK_FLAG_END_EVENT`]: speaker and the sim tick the bark ends (its start
    /// tick plus the WAV length in 40 ms ticks; the start tick when it did not start, which is
    /// reported as ended at once **[unk]**). Taken from the file length rather than the mixer so
    /// AI timing does not depend on frame pacing; drained every frame, so never saved **[eng]**.
    bark_end_watch: Vec<(usize, u64)>,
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
            hero_global_cooldown_until: 0,
            downed_this_tick: Vec::new(),
            hero_sit_cooldowns: HashMap::new(),
            npc_cooldowns: Vec::new(),
            active_actor_voice: HashMap::new(),
            bark_end_watch: Vec::new(),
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
        // A dropped end-event bark never starts: its speaker hears "ended" at once.
        for p in self.pending.drain(..) {
            if let PendingTrigger::Bark { sprite, flags, tick, .. } = p
                && flags & BARK_FLAG_END_EVENT != 0
            {
                self.bark_end_watch.push((sprite, tick));
            }
        }
    }

    /// Queue a hero selection bark (`PC E11`, `Game.exe` `0x4dc0cb`) **[obs]**.
    pub fn on_hero_selected(&mut self, scene: &Scene, hero: usize, tick: u64) {
        if let Some(pos) = sprite_pos(scene, hero) {
            self.pending.push(PendingTrigger::Bark {
                sprite: hero,
                global_sit: pc_sit::SELECTED,
                pos,
                flags: 0,
                is_hero: true,
                tick,
            });
        }
    }

    /// Queue a scripted-style NPC remark with `Game.exe`'s global NPC id (`FUN_00418c40(id, flags)`),
    /// e.g. a beggar's answer after being paid (99..102, `crate::world::BeggarEvent::Paid`) **[obs]**.
    /// `flags` is `Game.exe`'s bitmask (`0x02` interrupt, `0x08` bypass cooldown; e.g. `10 = 0x0a`).
    pub fn on_npc_remark(
        &mut self,
        scene: &Scene,
        npc: usize,
        global_sit: usize,
        flags: u8,
        tick: u64,
    ) {
        if let Some(pos) = sprite_pos(scene, npc) {
            self.pending.push(PendingTrigger::Bark {
                sprite: npc,
                global_sit,
                pos,
                flags: flags as u16,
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
                flags: 0,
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
                | Order::Finish
                | Order::Carry
                | Order::Search
                | Order::Pickpocket => pc_sit::MOVE_ORDER,
            }
        };
        self.pending.push(PendingTrigger::Bark {
            sprite: hero,
            global_sit: sit,
            pos,
            flags: 0,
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

            if let Some((sit, flags)) =
                self.classify_npc_transition(cat, &code, prev, cur)
            {
                self.pending.push(PendingTrigger::Bark {
                    sprite: si,
                    global_sit: sit,
                    pos,
                    flags,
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
                            flags: BARK_FLAG_INTERRUPT,
                            is_hero: false,
                            tick,
                        });
                    }
                }
                AiEvent::Detected { npc: si, .. } => {
                    if let Some(code) = self.actor_code(si).map(str::to_string)
                        && let Some(cat) = BarkCategory::from_code(&code)
                    {
                        let pos = sprite_pos(scene, si).unwrap_or((0.0, 0.0));
                        let sit = match cat {
                            BarkCategory::Soldier => {
                                if code.eq_ignore_ascii_case("SDOF") {
                                    npc_sit::SD_OFFICER_SPOT
                                } else {
                                    self.pick_sd_spot()
                                }
                            }
                            BarkCategory::Civilian => npc_sit::CV_ADMIRE,
                            BarkCategory::Vip => npc_sit::VP_ATTACK,
                            BarkCategory::Pc => continue,
                        };
                        self.pending.push(PendingTrigger::Bark {
                            sprite: si,
                            global_sit: sit,
                            pos,
                            flags: 0,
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
                            flags: 0,
                            is_hero: false,
                            tick,
                        });
                    }
                }
                AiEvent::SearchNothingFound { npc: si } => {
                    // `FUN_0043d530` (`0x43d6ca..0x43d6ee`): seek queue exhausted without quick or
                    // quiet flags (`(flags & 0x18) == 0`) → `FUN_00418c40(0x2d, 0)` [obs].
                    if let Some(code) = self.actor_code(si)
                        && matches!(BarkCategory::from_code(code), Some(BarkCategory::Soldier))
                    {
                        let pos = sprite_pos(scene, si).unwrap_or((0.0, 0.0));
                        self.pending.push(PendingTrigger::Bark {
                            sprite: si,
                            global_sit: npc_sit::SD_RETURN_POST,
                            pos,
                            flags: 0,
                            is_hero: false,
                            tick,
                        });
                    }
                }
                _ => {}
            }
        }

        // 2c. Radio / officer report barks (`0x0d..=0x11`, `0x43..=0x45`, `ai/radio.rs`) [obs] and those of
        // civilians reporting to a soldier (`0x50`, `0x51`, `0x53`, `ai/informer.rs`) [bin].
        for rb in &scene.ai.radio_barks {
            if let Some(code) = self.actor_code(rb.sprite)
                && matches!(BarkCategory::from_code(code), Some(BarkCategory::Soldier | BarkCategory::Civilian))
            {
                let pos = sprite_pos(scene, rb.sprite).unwrap_or((0.0, 0.0));
                self.pending.push(PendingTrigger::Bark {
                    sprite: rb.sprite,
                    global_sit: rb.bark as usize,
                    pos,
                    flags: rb.flags,
                    is_hero: false,
                    tick,
                });
            } else if rb.flags & BARK_FLAG_END_EVENT != 0 {
                // Not a voiced soldier: the report bark never starts, so it ends at once.
                self.bark_end_watch.push((rb.sprite, tick));
            }
        }

        // 3. Action / combat / item events.
        self.downed_this_tick.clear();
        self.downed_this_tick.extend(action_events.iter().filter_map(|ev| match *ev {
            ActionEvent::Died { target, .. } | ActionEvent::KnockedOut { target, .. } => Some(target),
            _ => None,
        }));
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
                        flags: 0,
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

    fn classify_npc_transition(
        &mut self,
        cat: BarkCategory,
        code: &str,
        prev: NpcSnapshot,
        cur: NpcSnapshot,
    ) -> Option<(usize, u16)> {
        // Stung by wasps (anim 166): `0x4a3ed9` SD 25, CV 93, `0x4bcd0e` VP 118 [obs].
        if cur.stung && !prev.stung {
            let sit = match cat {
                BarkCategory::Soldier => npc_sit::SD_WASPS,
                BarkCategory::Civilian => npc_sit::CV_WASPS,
                BarkCategory::Vip => npc_sit::VP_WASPS,
                BarkCategory::Pc => return None,
            };
            return Some((sit, BARK_FLAG_INTERRUPT));
        }

        // Caught under a net (order 133): `0x4781fe` SD 26, `0x478212` CV 91 [obs].
        if cur.netted && !prev.netted {
            let sit = match cat {
                BarkCategory::Soldier => npc_sit::SD_NETTED,
                BarkCategory::Civilian => npc_sit::CV_NETTED,
                BarkCategory::Vip => npc_sit::VP_HIT,
                BarkCategory::Pc => return None,
            };
            return Some((sit, BARK_FLAG_INTERRUPT));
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
                    Some((sit, BARK_FLAG_INTERRUPT))
                }
                sub::ATTACKING_REACTIONTIME
                | sub::ATTACKING_REACTIONTIME_TURNING
                | sub::RUNNING_TO_ENEMY
                    if prev.main != main_state::ATTACKING =>
                {
                    let sit = if code.eq_ignore_ascii_case("SDOF") {
                        npc_sit::SD_OFFICER_SPOT
                    } else {
                        self.pick_sd_spot()
                    };
                    Some((sit, 0))
                }
                // `FUN_0042fe00` (`0x42ff40`): entering `(4, 0xa0)` SWORDFIGHT -> speech 5 [bin].
                sub::SWORDFIGHT if prev.sub != sub::SWORDFIGHT => Some((npc_sit::SD_DEFEND, 0)),
                sub::BODY_REACTIONTIME | sub::SEEKING_BODY => {
                    Some((npc_sit::SD_CHECK_BODY, 0))
                }
                sub::LOOKING_DEAD_BODY => Some((npc_sit::SD_BODY_DEAD, 0)),
                sub::AWAKENING_SLEEPER => Some((npc_sit::SD_WAKE_BODY, 0)),
                sub::ALE_REACTIONTIME => Some((npc_sit::SD_ALE_NOTICE, 0)),
                sub::DRINKING_ALE => Some((npc_sit::SD_ALE_DRINK, 0)),
                sub::MONEY_REACTIONTIME => Some((npc_sit::SD_GOLD, 0)),
                sub::SEEKPOINT if prev.main != main_state::SEEKING => {
                    Some((npc_sit::SD_WHERE, 0))
                }
                sub::SEEKPOINT_WATCHING => Some((npc_sit::SD_NOT_FOUND, 0)),
                sub::SEEKING_HEARDSTEPS_PRE_REACTIONTIME
                    if prev.main == main_state::DEFAULT =>
                {
                    // `0x433aa4`: heard footsteps / whistle -> SD_WHO_GOES (47) [obs].
                    Some((npc_sit::SD_WHO_GOES, 0))
                }
                sub::LOOKING_SHADOW | sub::WONDERING_WATCHING
                    if prev.main == main_state::DEFAULT =>
                {
                    // `0x4271c0`/`0x4272d5`/`0x433d36`: shadow / wondering -> SD_WHAT (28) [obs].
                    Some((npc_sit::SD_WHAT, 0))
                }
                sub::SEEKING_JUST_WATCHING if prev.main == main_state::DEFAULT => {
                    // `0x4347c7`/`0x43491f`: suspicious noise/object -> SD_WHAT_IS_IT (33) [obs].
                    Some((npc_sit::SD_WHAT_IS_IT, 0))
                }
                sub::SEEKPOINT_IDENTIFYING_BEGGAR_1 => {
                    // `0x433374`: questioning beggar -> SD_IDENTIFY (3) [obs].
                    Some((npc_sit::SD_IDENTIFY, 0))
                }
                sub::FLEEING_PANIC => {
                    // `0x413538`: fleeing soldier -> SD_GET_HELP (46) [obs].
                    Some((npc_sit::SD_GET_HELP, 0))
                }
                sub::GOTOROUTE if prev.main == main_state::ATTACKING => {
                    Some((npc_sit::SD_RETURN_POST, 0))
                }
                sub::GOT_HIT => Some((npc_sit::SD_OUCH, BARK_FLAG_INTERRUPT)),
                _ => None,
            },
            BarkCategory::Civilian => match cur.sub {
                sub::CIVILIAN_ADMIRING_HERO => Some((npc_sit::CV_ADMIRE, 0)),
                // After a sighting or a report the barks come from `ai::informer`, through `radio_barks`.
                sub::RUN_TO_DOOR | sub::FLEEING_PANIC
                    if !matches!(prev.sub, sub::CIVILIAN_ENEMY_REACTIONTIME | sub::CIVILIAN_BODY_REACTIONTIME)
                        && !(sub::CIVILIAN_RUNNING_TO_SOLDIER..=sub::CIVILIAN_REPORT_END).contains(&prev.sub) =>
                {
                    // `0x40d289`/`0x40d589` -> CV_HELP (83) [obs].
                    Some((npc_sit::CV_HELP, 0))
                }
                sub::CIVILIAN_BODY_REACTIONTIME => Some((npc_sit::CV_POOR_BODY, 0)),
                sub::LOOKING_DEAD_BODY => Some((npc_sit::CV_DEAD_BODY, 0)),
                // `CV_ALE` / `CV_GOLD` have no caller in Game.exe [bin]: civilians stay silent.
                _ => None,
            },
            BarkCategory::Vip => match cur.sub {
                sub::ATTACKING_REACTIONTIME
                | sub::ATTACKING_REACTIONTIME_TURNING
                | sub::RUNNING_TO_ENEMY
                    if prev.main != main_state::ATTACKING =>
                {
                    // `0x431b20` VP_ATTACK (106) / `0x42a823` VP_PUSH_ASIDE (107) [obs].
                    let sit = if self.next_rand() & 1 == 0 {
                        npc_sit::VP_ATTACK
                    } else {
                        npc_sit::VP_PUSH_ASIDE
                    };
                    Some((sit, 0))
                }
                // `FUN_0042fe00` (`0x42ff35`): armoured VIP entering SWORDFIGHT -> 0x6c [bin].
                sub::SWORDFIGHT if prev.sub != sub::SWORDFIGHT => Some((npc_sit::VP_CRUSH, 0)),
                sub::GOT_HIT => Some((npc_sit::VP_HIT, BARK_FLAG_INTERRUPT)),
                sub::ALE_REACTIONTIME => Some((npc_sit::VP_ALE, 0)),
                sub::MONEY_REACTIONTIME => Some((npc_sit::VP_GOLD, 0)),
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
                    sfx_id::ARROW_HIT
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
            ActionEvent::Splash { pos, .. } => self.pending.push(PendingTrigger::ActionSfx {
                sprite: None,
                sfx_id: sfx_id::SPLASH,
                pos,
                volume: 1.0,
                tick,
            }),
            ActionEvent::MissileLanded { kind, pos, hit, .. } => {
                let (sfx, vol) = if hit.is_some() && kind == Missile::Arrow {
                    (sfx_id::ARROW_HIT, 1.0)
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
                // `0x49ada2`/`0x49add6`: 50% chance for hero sword swing grunt (`E03` low / `E04` heavy) [obs].
                if scene.actions.heroes.contains_key(&by)
                    && (self.next_rand() & 1) == 0
                    && let Some(hpos) = sprite_pos(scene, by)
                {
                    let sit = if health >= 15 {
                        pc_sit::STRIKE_HEAVY
                    } else {
                        pc_sit::STRIKE_LOW
                    };
                    self.pending.push(PendingTrigger::Bark {
                        sprite: by,
                        global_sit: sit,
                        pos: hpos,
                        flags: 0,
                        is_hero: true,
                        tick,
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
                        flags: 0,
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
                        flags: 0,
                        is_hero: true,
                        tick,
                    });
                }
            }
            ActionEvent::Dropped { by, .. } => {
                // `0x49a4f5` (PC case 17, order 125): throwing/dropping a carried body -> `E16` [obs].
                if scene.actions.heroes.contains_key(&by)
                    && let Some(pos) = sprite_pos(scene, by)
                {
                    self.pending.push(PendingTrigger::Bark {
                        sprite: by,
                        global_sit: pc_sit::DROP_BODY,
                        pos,
                        flags: 0,
                        is_hero: true,
                        tick,
                    });
                }
            }
            ActionEvent::WokeUp { target, .. } => {
                // `0x477a25`: hero woken up / freed from KO or net -> `E23` [obs].
                if scene.actions.heroes.contains_key(&target)
                    && let Some(pos) = sprite_pos(scene, target)
                {
                    self.pending.push(PendingTrigger::Bark {
                        sprite: target,
                        global_sit: pc_sit::REVIVED,
                        pos,
                        flags: 0,
                        is_hero: true,
                        tick,
                    });
                }
            }
            ActionEvent::Hit { target, source, hit, .. } => {
                let target_is_hero = scene.actions.heroes.contains_key(&target);
                // A fatal / knock-out blow: the `Died` / `KnockedOut` event voices the victim.
                let downed_now = self.downed_this_tick.contains(&target);
                if !downed_now
                    && let Some(pos) = sprite_pos(scene, target)
                {
                    if target_is_hero {
                        // `0x49b9ac` (> 20 HP lost -> E08) / `0x49adfd` (hit reaction -> E01) [obs].
                        let sit = if hit.health > 20 {
                            pc_sit::WOUNDED
                        } else {
                            pc_sit::HIT_TAKEN
                        };
                        self.pending.push(PendingTrigger::Bark {
                            sprite: target,
                            global_sit: sit,
                            pos,
                            flags: 0,
                            is_hero: true,
                            tick,
                        });
                    } else if let Some(code) = self.actor_code(target)
                        && let Some(cat) = BarkCategory::from_code(code)
                    {
                        // `0x48ed08..0x48ed57`: alive hit bark with `flags = 0x02` (interrupt) [obs].
                        let dead = scene.actions.npcs.get(&target).is_some_and(|n| n.health <= 0);
                        let sit = match cat {
                            BarkCategory::Soldier => {
                                Some(if dead { npc_sit::SD_DIE } else { npc_sit::SD_OUCH })
                            }
                            BarkCategory::Civilian => {
                                Some(if dead { npc_sit::CV_DIE } else { npc_sit::CV_MERCY })
                            }
                            BarkCategory::Vip => {
                                Some(if dead { npc_sit::VP_DIE } else { npc_sit::VP_HIT })
                            }
                            BarkCategory::Pc => None,
                        };
                        if let Some(global_sit) = sit {
                            self.pending.push(PendingTrigger::Bark {
                                sprite: target,
                                global_sit,
                                pos,
                                flags: BARK_FLAG_INTERRUPT,
                                is_hero: false,
                                tick,
                            });
                        }
                    }
                }
                // Attacker bark on landing a damaging blow (`0x473608..0x473632` PC, `0x42dfe2..0x42e026` NPC) [obs].
                if let Some(by) = source
                    && hit.health > 0
                    && let Some(apos) = sprite_pos(scene, by)
                {
                    if scene.actions.heroes.contains_key(&by) && !target_is_hero {
                        let dead = scene.actions.npcs.get(&target).is_some_and(|n| n.health <= 0);
                        let sit = if dead {
                            pc_sit::ENEMY_DOWNED
                        } else if hit.health > 50 {
                            pc_sit::BLOW_HEAVY
                        } else {
                            pc_sit::BLOW_LIGHT
                        };
                        self.pending.push(PendingTrigger::Bark {
                            sprite: by,
                            global_sit: sit,
                            pos: apos,
                            flags: 0,
                            is_hero: true,
                            tick,
                        });
                    } else if target_is_hero
                        && let Some(code) = self.actor_code(by)
                        && let Some(cat) = BarkCategory::from_code(code)
                    {
                        let hero_down = scene.actions.heroes.get(&target).is_some_and(|h| h.health <= 0);
                        let sit = match cat {
                            BarkCategory::Soldier => Some(if hero_down {
                                npc_sit::SD_HERO_DOWN
                            } else {
                                npc_sit::SD_HIT_HERO
                            }),
                            BarkCategory::Vip => Some(if hero_down {
                                npc_sit::VP_HERO_DOWN
                            } else {
                                npc_sit::VP_HIT_HERO
                            }),
                            BarkCategory::Civilian | BarkCategory::Pc => None,
                        };
                        if let Some(global_sit) = sit {
                            self.pending.push(PendingTrigger::Bark {
                                sprite: by,
                                global_sit,
                                pos: apos,
                                flags: 0,
                                is_hero: false,
                                tick,
                            });
                        }
                    }
                }
            }
            ActionEvent::Died { target, .. } => {
                if let Some(pos) = sprite_pos(scene, target) {
                    if scene.actions.heroes.contains_key(&target) {
                        // `0x49b98c`: hero dropped to 0 HP without clover -> `E10` [obs].
                        self.pending.push(PendingTrigger::Bark {
                            sprite: target,
                            global_sit: pc_sit::DYING,
                            pos,
                            // Never swallowed by a just-played hit/comment cooldown.
                            flags: BARK_FLAG_INTERRUPT | BARK_FLAG_BYPASS_COOLDOWN,
                            is_hero: true,
                            tick,
                        });
                    } else if let Some(code) = self.actor_code(target)
                        && let Some(cat) = BarkCategory::from_code(code)
                    {
                        // `0x48ed08..0x48ed57`: NPC killed (`flags = 0x02`) [obs].
                        let sit = match cat {
                            BarkCategory::Soldier => Some(npc_sit::SD_DIE),
                            BarkCategory::Civilian => Some(npc_sit::CV_DIE),
                            BarkCategory::Vip => Some(npc_sit::VP_DIE),
                            BarkCategory::Pc => None,
                        };
                        if let Some(global_sit) = sit {
                            self.pending.push(PendingTrigger::Bark {
                                sprite: target,
                                global_sit,
                                pos,
                                flags: BARK_FLAG_INTERRUPT,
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
                        global_sit: pc_sit::WOUNDED,
                        pos,
                        flags: BARK_FLAG_INTERRUPT | BARK_FLAG_BYPASS_COOLDOWN,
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
        // One bark per `(actor, situation, tick)`: several sources (state transition + AI event,
        // hit + death) may queue the same line, and the second would interrupt the first.
        let mut barked: Vec<(usize, usize, u64)> = Vec::new();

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
                PendingTrigger::Bark { sprite, global_sit, pos, flags, is_hero, tick } => {
                    if barked.contains(&(sprite, global_sit, tick)) {
                        continue;
                    }
                    let ok = self.try_play_bark(audio, sprite, global_sit, pos, flags, is_hero, tick);
                    if ok {
                        barked.push((sprite, global_sit, tick));
                        played += 1;
                    }
                    if flags & BARK_FLAG_END_EVENT != 0 {
                        let len = if ok {
                            self.active_actor_voice
                                .get(&sprite)
                                .and_then(|&v| audio.voice_duration_secs(v))
                                .map_or(BARK_END_FALLBACK_TICKS, |secs| (secs / 0.04).ceil() as u64)
                        } else {
                            0
                        };
                        self.bark_end_watch.push((sprite, tick + len));
                    }
                }
            }
        }
        played
    }

    /// Speakers of the [`BARK_FLAG_END_EVENT`] barks flushed (or dropped) since the last call, with
    /// the sim tick each bark ends: the caller forwards them as event `0x3b`
    /// (`Ai::radio_bark_ended`), which clamps the reporter's `0x60` timer to that tick.
    pub fn drain_bark_ends(&mut self) -> Vec<(usize, u64)> {
        std::mem::take(&mut self.bark_end_watch)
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

    fn is_npc_on_cooldown(
        &mut self,
        sprite: usize,
        code: &str,
        is_soldier: bool,
        global_sit: usize,
        tick: u64,
    ) -> bool {
        // Expire elapsed cooldown entries (`FUN_00419b20` at `0x419b5d`).
        self.npc_cooldowns.retain(|cd| cd.until_tick > tick);
        self.npc_cooldowns.iter().any(|cd| {
            if cd.global_sit != global_sit {
                return false;
            }
            if (cd.scope & COOLDOWN_SCOPE_SAME_VOICE) != 0
                && cd.is_soldier == is_soldier
                && cd.actor_code.eq_ignore_ascii_case(code)
            {
                return true;
            }
            if (cd.scope & COOLDOWN_SCOPE_SAME_ACTOR) != 0 && cd.sprite == sprite {
                return true;
            }
            if is_soldier {
                (cd.scope & COOLDOWN_SCOPE_ALL_SOLDIERS) != 0
            } else {
                (cd.scope & COOLDOWN_SCOPE_ALL_CIVILIANS) != 0
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn try_play_bark(
        &mut self,
        audio: &mut Audio,
        sprite: usize,
        global_sit: usize,
        pos: (f32, f32),
        flags: u16,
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

        let bypass_cooldown = (flags & BARK_FLAG_BYPASS_COOLDOWN) != 0;
        let interrupt = (flags & BARK_FLAG_INTERRUPT) != 0;

        if is_hero {
            // `0x49c005..0x49c015`: check PC cooldown (`0x49c4b0`) unless `BARK_FLAG_BYPASS_COOLDOWN` (0x08).
            if !bypass_cooldown {
                if tick < self.hero_global_cooldown_until {
                    return false;
                }
                if self
                    .hero_sit_cooldowns
                    .get(&(sprite, global_sit))
                    .is_some_and(|&until| tick < until)
                {
                    return false;
                }
            }
            // `0x49c029`: PC comments frequency tier filter (`RHSoundConfig+0x08`, 0..=9) [obs].
            if !pc_bark_allowed_at_frequency(global_sit, audio.comments_frequency()) {
                return false;
            }
        } else {
            // Non-hero barks must be within 2D bark range (`0x5b2f30`, 240..640 px at zoom 1.0).
            if !audio.is_bark_audible(pos) {
                return false;
            }
            let is_soldier = matches!(BarkCategory::from_code(&code), Some(BarkCategory::Soldier));
            // `0x418d51..0x418d60`: check NPC cooldown (`0x419b20`) unless `BARK_FLAG_BYPASS_COOLDOWN` (0x08).
            if !bypass_cooldown
                && self.is_npc_on_cooldown(sprite, &code, is_soldier, global_sit, tick)
            {
                return false;
            }
        }

        // `0x418da7..0x418dc3` / `0x49c0e7..0x49c102`: overlap handling for the same actor.
        if let Some(&prev_vid) = self.active_actor_voice.get(&sprite)
            && audio.is_voice_playing(prev_vid)
        {
            if !interrupt {
                return false;
            }
            audio.stop_voice(prev_vid);
        }

        match audio.play_bark_global(&code, global_sit, Some(pos)) {
            Ok(Some(vid)) => {
                if is_hero {
                    // `0x49c141..0x49c1ae`: global 25 ticks; E11 -> 150 ticks, other PC sit -> 75 ticks [obs].
                    let sit_cd = if global_sit == pc_sit::SELECTED {
                        PER_HERO_SELECTED_COOLDOWN
                    } else {
                        PER_HERO_SIT_COOLDOWN
                    };
                    self.hero_global_cooldown_until = tick.saturating_add(GLOBAL_HERO_BARK_COOLDOWN);
                    self.hero_sit_cooldowns
                        .insert((sprite, global_sit), tick.saturating_add(sit_cd));
                } else {
                    // `0x4194eb..0x419534`: add scoped cooldown entries to `0x6c07b8` [obs].
                    let is_soldier =
                        matches!(BarkCategory::from_code(&code), Some(BarkCategory::Soldier));
                    for &(dur, scope) in npc_bark_cooldown_entries(global_sit) {
                        self.npc_cooldowns.push(NpcBarkCooldown {
                            global_sit,
                            scope,
                            actor_code: code.clone(),
                            is_soldier,
                            sprite,
                            until_tick: tick.saturating_add(dur),
                        });
                    }
                }
                self.active_actor_voice.insert(sprite, vid);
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
        // `vtable+0x110/+0x114` read the actor's profile record [bin] (see `ProfileEntry::weapon_class`);
        // civilians return 0/0 (`0x486790`). Inference only without profile data.
        let classes = profiles.and_then(|p| match sp.kind {
            SpriteKind::Hero => p
                .pcs
                .iter()
                .find(|e| e.rhs.eq_ignore_ascii_case(&stem))
                .map(|e| (e.weapon_class, e.armor_class)),
            SpriteKind::Actor => {
                let a = sprite_to_actor.get(&si).and_then(|&ai| scene.actors.get(ai))?;
                match a.kind {
                    ActorKind::Civilian => Some((0, 0)),
                    ActorKind::Soldier => p
                        .soldiers
                        .get(a.type_idx? as usize)
                        .map(|e| (e.weapon_class, e.armor_class)),
                    ActorKind::Pc | ActorKind::Hero => p
                        .pcs
                        .get(a.type_idx? as usize)
                        .map(|e| (e.weapon_class, e.armor_class)),
                    _ => None,
                }
            }
            _ => None,
        });
        let (weapon, armor) = match classes {
            Some((w, a)) => (weapon_from_class(w), armor_from_class(a)),
            None => (infer_weapon(code.as_deref(), &stem), infer_armor(code.as_deref(), &stem)),
        };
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

/// Profile weapon class → impact-table row (`0=wo 1=st 2=ci 3=sw`, `0x6b8128` / `0x6b793c`) [bin].
fn weapon_from_class(c: u32) -> WeaponKind {
    match c {
        1 => WeaponKind::Steel,
        2 => WeaponKind::Club,
        3 => WeaponKind::Sword,
        _ => WeaponKind::Wood,
    }
}

/// Profile armor class → impact-table column (`0=lt 1=cm 2=pl`, `0x6b797c`) [bin].
fn armor_from_class(c: u32) -> ArmorKind {
    match c {
        1 => ArmorKind::Chainmail,
        2 => ArmorKind::Plate,
        _ => ArmorKind::Leather,
    }
}

/// Fallback without `profile.cpf`: weapon class guessed from actor code / `.rhs` stem **[inf]**.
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

/// Fallback without `profile.cpf`: armor class guessed from actor code / `.rhs` stem **[inf]**.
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
            !trig.try_play_bark(&mut audio, npc_sprite, npc_sit::SD_WHAT, pos, 0, false, 10),
            "forbidden remark must not play"
        );
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        assert!(
            trig.try_play_bark(&mut audio, npc_sprite, npc_sit::SD_HALT, pos, 0, false, 200),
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
            trig.try_play_bark(&mut audio, npc_sprite, npc_sit::SD_WHAT, pos, 0, false, 400),
            "clearing ForbidNPCRemark should allow the remark again"
        );
    }

    /// P3-3 / P2-7 regression: `on_npc_remark` passes `Game.exe`'s bitmask verbatim:
    /// `0` (`BEGGAR_PAID_OUT_PRIORITY`) for paid-out remarks and `0x0a` (`BEGGAR_BARK_PRIORITY` =
    /// `BARK_FLAG_INTERRUPT | BARK_FLAG_BYPASS_COOLDOWN`) for info-reveal remarks.
    #[test]
    fn paid_out_beggar_bark_uses_exact_game_exe_flags() {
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
            PendingTrigger::Bark { flags: 0, .. }
        ));
        assert!(matches!(
            trig.pending[1],
            PendingTrigger::Bark { flags: 0x0a, .. }
        ));
    }

    #[test]
    fn pc_comments_frequency_matches_game_exe_tiers() {
        // Exact cumulative counts of allowed PC situations (0..32) from `0x49c029` [obs].
        let expected_counts = [0usize, 6, 10, 14, 19, 21, 29, 30, 31, 32];
        for (freq, &expected) in expected_counts.iter().enumerate() {
            let count = (0..32)
                .filter(|&sit| pc_bark_allowed_at_frequency(sit, freq as u8))
                .count();
            assert_eq!(count, expected, "freq={freq}");
        }
        // Spot-check key tier boundaries from `0x49c029` [obs].
        assert!(!pc_bark_allowed_at_frequency(pc_sit::DYING, 1));
        assert!(pc_bark_allowed_at_frequency(pc_sit::DYING, 2));
        assert!(!pc_bark_allowed_at_frequency(pc_sit::STRIKE_LOW, 2));
        assert!(pc_bark_allowed_at_frequency(pc_sit::STRIKE_LOW, 3));
        assert!(!pc_bark_allowed_at_frequency(pc_sit::HEALED, 4));
        assert!(pc_bark_allowed_at_frequency(pc_sit::HEALED, 5));
        assert!(!pc_bark_allowed_at_frequency(pc_sit::ITEM_USE, 5));
        assert!(pc_bark_allowed_at_frequency(pc_sit::ITEM_USE, 6));
        assert!(!pc_bark_allowed_at_frequency(pc_sit::ATTACK_ORDER, 6));
        assert!(pc_bark_allowed_at_frequency(pc_sit::ATTACK_ORDER, 7));
        assert!(!pc_bark_allowed_at_frequency(pc_sit::MOVE_ORDER, 7));
        assert!(pc_bark_allowed_at_frequency(pc_sit::MOVE_ORDER, 8));
        assert!(!pc_bark_allowed_at_frequency(pc_sit::SELECTED, 8));
        assert!(pc_bark_allowed_at_frequency(pc_sit::SELECTED, 9));
    }

    #[test]
    fn pc_cooldowns_and_frequency_filter_work_end_to_end() {
        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut audio = Audio::new_offline(&gd).unwrap();
        let mut trig = GameplayAudio::new(&gd, &scene);

        let robin = scene.heroes()[0];
        let pos = sprite_pos(&scene, robin).unwrap();
        audio.set_camera_center(pos);

        // Frequency 0 suppresses all PC barks.
        audio.set_comments_frequency(0);
        assert!(!trig.try_play_bark(&mut audio, robin, pc_sit::DYING, pos, 0, true, 10));

        // Frequency 5 allows E22 (HEALED) but blocks E11 (SELECTED, tier 9) and E12 (MOVE_ORDER, tier 8).
        audio.set_comments_frequency(5);
        assert!(!trig.try_play_bark(&mut audio, robin, pc_sit::SELECTED, pos, 0, true, 10));
        assert!(!trig.try_play_bark(&mut audio, robin, pc_sit::MOVE_ORDER, pos, 0, true, 10));
        assert!(trig.try_play_bark(&mut audio, robin, pc_sit::HEALED, pos, 0, true, 10));

        // Global 25-tick PC cooldown blocks another PC bark at tick 30 even if voice finished.
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        assert!(!trig.try_play_bark(&mut audio, robin, pc_sit::DYING, pos, 0, true, 30));

        // After 25 ticks (tick 35), a different allowed PC sit succeeds, while E22 is still on
        // its 75-tick per-hero cooldown until tick 85.
        assert!(!trig.try_play_bark(&mut audio, robin, pc_sit::HEALED, pos, 0, true, 80));
        assert!(trig.try_play_bark(&mut audio, robin, pc_sit::DYING, pos, 0, true, 35));

        // At frequency 9, E11 (SELECTED) uses its dedicated 150-tick per-hero cooldown (`0x49c14f`).
        audio.set_comments_frequency(9);
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        assert!(trig.try_play_bark(&mut audio, robin, pc_sit::SELECTED, pos, 0, true, 100));
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        assert!(!trig.try_play_bark(&mut audio, robin, pc_sit::SELECTED, pos, 0, true, 249));
        assert!(trig.try_play_bark(&mut audio, robin, pc_sit::SELECTED, pos, 0, true, 250));
    }

    #[test]
    fn fatal_hit_barks_once_and_dying_is_not_swallowed() {
        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut audio = Audio::new_offline(&gd).unwrap();
        let mut trig = GameplayAudio::new(&gd, &scene);
        audio.set_comments_frequency(9);
        let robin = scene.heroes()[0];
        let pos = sprite_pos(&scene, robin).unwrap();
        audio.set_camera_center(pos);
        let guard = scene
            .ai
            .npcs
            .iter()
            .map(|n| n.sprite)
            .find(|&s| trig.actor_code(s).is_some_and(|c| c.starts_with("SD")))
            .unwrap();

        // Hero: hit + death on the same tick -> DYING (E10) plays, no hit bark in front of it.
        let evs = [
            ActionEvent::Hit { tick: 10, target: robin, source: Some(guard), hit: Hit { health: 30, ko: 0 } },
            ActionEvent::Died { tick: 10, target: robin },
        ];
        trig.observe_tick(&scene, 10, &evs);
        trig.flush(&mut audio);
        assert!(trig.hero_sit_cooldowns.contains_key(&(robin, pc_sit::DYING)), "DYING swallowed by the hit bark");
        assert!(!trig.hero_sit_cooldowns.contains_key(&(robin, pc_sit::WOUNDED)));

        // Even right after another PC comment (global 25-tick cooldown), a KO still voices.
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        assert!(trig.try_play_bark(&mut audio, robin, pc_sit::HEALED, pos, 0, true, 200));
        trig.observe_tick(&scene, 201, &[ActionEvent::KnockedOut { tick: 201, target: robin, until: 400 }]);
        assert_eq!(trig.flush(&mut audio), 1, "KO bark blocked by the global PC cooldown");

        // NPC: the same death bark queued twice in one tick plays once.
        let gpos = sprite_pos(&scene, guard).unwrap();
        audio.set_camera_center(gpos);
        for _ in 0..2 {
            trig.pending.push(PendingTrigger::Bark {
                sprite: guard,
                global_sit: npc_sit::SD_DIE,
                pos: gpos,
                flags: BARK_FLAG_INTERRUPT,
                is_hero: false,
                tick: 300,
            });
        }
        assert_eq!(trig.flush(&mut audio), 1, "death bark double-fired");
    }

    #[test]
    fn npc_scoped_cooldowns_match_game_exe_table() {
        // Verify key cooldown entries directly against `0x419570` [obs].
        assert_eq!(npc_bark_cooldown_entries(npc_sit::SD_OUCH), &[(10, 0x01)]);
        assert_eq!(
            npc_bark_cooldown_entries(npc_sit::SD_ALE_DRINK),
            &[(200, 0x01), (1000, 0x08)]
        );
        assert_eq!(npc_bark_cooldown_entries(npc_sit::CV_POOR_BODY), &[(200, 0x06)]);
        assert_eq!(npc_bark_cooldown_entries(npc_sit::CV_DEAD_BODY), &[(200, 0x06)]);
        assert_eq!(npc_bark_cooldown_entries(npc_sit::SD_DIE), &[]);
        assert_eq!(npc_bark_cooldown_entries(npc_sit::CV_DIE), &[]);
        assert_eq!(npc_bark_cooldown_entries(npc_sit::VP_DIE), &[]);
        assert_eq!(npc_bark_cooldown_entries(npc_sit::SD_HALT), &[(200, 0x01)]);

        // End-to-end check on two soldiers with the same voice code vs un-throttled SD_DIE.
        let Some(gd) = test_game_data() else { return };
        let scene = Scene::load(&gd, "H01_Lin_VL").unwrap();
        let mut audio = Audio::new_offline(&gd).unwrap();
        let mut trig = GameplayAudio::new(&gd, &scene);

        let mut soldiers_by_code: HashMap<String, Vec<usize>> = HashMap::new();
        for npc in &scene.ai.npcs {
            if let Some(code) = trig.actor_code(npc.sprite)
                && code.starts_with("SD")
            {
                soldiers_by_code.entry(code.to_string()).or_default().push(npc.sprite);
            }
        }
        let pair = soldiers_by_code
            .values()
            .find(|v| v.len() >= 2)
            .expect("at least two soldiers sharing a voice code in H01");
        let (s1, s2) = (pair[0], pair[1]);
        let pos = sprite_pos(&scene, s1).unwrap();
        audio.set_camera_center(pos);

        // s1 speaks SD_HALT (200-tick same-voice cooldown).
        assert!(trig.try_play_bark(&mut audio, s1, npc_sit::SD_HALT, pos, 0, false, 10));
        // s2 with the same voice code is blocked from SD_HALT until tick 210.
        assert!(!trig.try_play_bark(&mut audio, s2, npc_sit::SD_HALT, pos, 0, false, 100));
        // s2 can still speak a different situation (e.g. SD_WHAT) at tick 100.
        assert!(trig.try_play_bark(&mut audio, s2, npc_sit::SD_WHAT, pos, 0, false, 100));
        // At tick 210, s2 can speak SD_HALT.
        let _ = audio.render_frames(FRAMES_PER_TICK * 80);
        assert!(trig.try_play_bark(&mut audio, s2, npc_sit::SD_HALT, pos, 0, false, 210));
        // SD_DIE has no cooldown and BARK_FLAG_INTERRUPT interrupts an active voice on s2.
        assert!(trig.try_play_bark(
            &mut audio,
            s2,
            npc_sit::SD_DIE,
            pos,
            BARK_FLAG_INTERRUPT,
            false,
            211,
        ));
    }
}
