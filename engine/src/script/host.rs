//! `EngineHost`: the [`NativeHost`] that maps the 265 script natives onto the [`World`].
//!
//! Natives that change or read engine state the engine models are implemented ("real", see
//! [`is_real`]); the others return a neutral default and are counted in [`EngineHost::stub_calls`].
//! `Record*` natives only return success here: the VM turns them into [`Sequence`]s that the
//! [`super::player`] plays.

use super::world::{Entity, EntityKind, Movement, Objective, World, handle, tag, unhandle};
use rhvm::{ArgKind, HostError, NativeArg, NativeHost, RecordedAction, Sequence, Value, native_sig};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// A queued `ProcessMessage(msg, a1, a2)` call. `target` = entity index, `None` = StartUp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message {
    pub target: Option<usize>,
    pub msg: i32,
    pub a1: i32,
    pub a2: i32,
}

/// What a popup / speech line says (ids are mission text indices, see `notes/script-runtime.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiEvent {
    /// `DisplayPopupText` / `RecordDisplayPopupText`: hint popup `text` (blocks a sequence until closed).
    Popup { text: i32 },
    /// `RecordSpeak` / `RecordSpeakPC`: `speaker` (entity index) says `text`.
    Speech { speaker: Option<usize>, text: i32 },
    /// `RecordPlayDialog`: briefing-style dialog `text`.
    Dialog { text: i32 },
    ObjectiveAdded { text: i32, primary: bool },
    ObjectiveDone { text: i32 },
}

/// Changes to scene world objects that natives request; [`super::ScriptRuntime`] applies them to
/// the [`crate::scene::Scene`] after each tick (the host itself has no scene access).
#[derive(Debug, Clone, PartialEq)]
pub enum WorldOp {
    /// `ActivatePatch` (`active: true`, `Scene::activate_patch`) / `DeactivatePatch`
    /// (`active: false`, `Scene::set_patch_active(.., false)`) (#145/#146): the call, not its result.
    Patch { patch: usize, active: bool },
    /// `SetPatchAnimationActive` (#244).
    PatchAnim { patch: usize, active: bool },
    /// `SetPatchFlagC` (#254).
    PatchFlagC { patch: usize, value: bool },
    /// `SetDoorActivation` (#191): `Scene::set_gate_open`.
    Door { gate: usize, open: bool },
    /// `SetScrollStatus` (#194): scroll `slot`, status 0..3 (anim 190 + status).
    ScrollStatus { scroll: usize, status: u8 },
    /// `MakeNoise` (#137): a noise the AI hears (`Scene::actions.stimuli`).
    Noise { pos: (f32, f32), area: i16, layer: u16, radius: f32 },
    /// `StareAtActor` / `StareAtLocation` (#130/#131): entity looks at `at` for `ticks`.
    Stare { entity: usize, at: (f32, f32), ticks: u64 },
    /// `SwitchToAlertPath` (#220).
    AlertPath { entity: usize },
}

/// Sound requests of scripts, for the audio layer (`crate::audio`); taken with
/// [`super::ScriptRuntime::take_sound_events`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoundEvent {
    /// `PlaySoundSource` (#149): LOUD source index (`GetSoundSource` #7, `FUN_005b4e00`).
    Play(usize),
    /// `StopSoundSource` (#150).
    Stop(usize),
    /// `DestroySoundSource` (#151).
    Destroy(usize),
    /// `StopAllScriptSounds` (#147).
    StopAll,
    /// `RestartAmbientSounds` (#148).
    RestartAmbient,
    /// A game sound effect: 0xc0 scroll taken. (Patch `0x94`/`0x95`/`0x96` passed to
    /// `FUN_005b76e0` in `0x550070`/`0x550150` are `SetAnimation` ids, not sounds.)
    Effect { id: u32, pos: Option<(f32, f32)> },
    /// `PlayJingle6` (#251, `FUN_005a88e0(n)`): play `jingle_{n:02}.wav`.
    Jingle(u8),
}

/// Camera requests from scripts. The engine animates `target` and reports arrival via
/// [`CameraState::pos`].
#[derive(Debug, Clone, Default)]
pub struct CameraState {
    /// Where the script last put (or is moving) the camera; `None` until a script touches it.
    pub pos: Option<(f32, f32)>,
    /// Destination and pixels per tick of a scroll/move in progress.
    pub moving: Option<((f32, f32), f32)>,
    /// Entity the camera follows (`RecordLockCameraOn`).
    pub lock: Option<usize>,
    pub zoom: Option<f32>,
    /// Number of jumps (instant moves) so far.
    pub jumps: u32,
}

/// A repulsive point created by `CreateRepulsivePoint` (#224) and removed by
/// `RemoveRepulsivePoint` (#227).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RepulsivePoint {
    pub pos: (f32, f32),
    pub radius: f32,
    pub strength: f32,
    pub kind: i32,
}

/// Mission result from `CheckVictoryCondition` (1 victory, 2 defeat).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Victory,
    Defeat,
}

/// What happens after the victory flag (`game+0x4a50`) is set **[bin]**: `FUN_004e3220(show)` sets
/// `+0x4a50 = 1`, `+0x4a51 = show`. With `show` the level tick `FUN_004c6ef0` asks "You've won the
/// mission. Do you want to leave now?" (`Level.res TEXT 0xf443b[0xeb]`) as soon as no PC is held by
/// an enemy (`FUN_004e3cd0`: some PC `+0x5e8`); without it (`0x4e3235`, ambush 3 / tactical 6
/// missions) it only enables the HUD's "leave" button (`+0x27d0`, `DEFAULT.RES BTTN 0x119`,
/// `FUN_0050eca0(1)`). Both also turn off the "abort" button (`+0x28bc`, `BTTN 0x11a`,
/// `FUN_0050eb80(0)`). The popup (`FUN_0050ea80(text, 0x2a, 1)`) belongs to the leave button: it
/// disables it while open and enables it again when it closes (`0x5367de` / `0x536975`), so after
/// "no" the player keeps playing and leaves later with that button, which opens the same question
/// (`0x510ac9`). "Yes" posts game message `0x2a` → `FUN_004e3260` (`0x4dcd0a`); any later end
/// (party down, script result 2) also goes through `FUN_004e3260`, which sees `+0x4a50` and
/// counts the mission as won.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VictoryGate {
    /// `FUN_004e3220` ran for this victory (the engine's latch; Game.exe calls it once because
    /// its callers test `+0x4a50 == 0`).
    pub reached: bool,
    /// `+0x4a51`: ask "leave now?" on the next tick with no PC held.
    pub ask: bool,
    /// The "leave now?" popup is open (modal).
    pub prompt: bool,
    /// The HUD's leave button (`+0x27d0`, flag `+0x3558`) is enabled.
    pub leave_button: bool,
    /// "Yes": game message `0x2a` → `FUN_004e3260`; the mission ends as won.
    pub leave: bool,
    /// Script `CheckVictoryCondition` returned 2 after the flag (`0x4c7201` → `FUN_004e3260`).
    pub end: bool,
}

impl VictoryGate {
    /// `FUN_004e3220(show)`: once per mission.
    pub fn reach(&mut self, show: bool) {
        if std::mem::replace(&mut self.reached, true) {
            return;
        }
        if show {
            self.ask = true;
        } else {
            self.leave_button = true;
        }
    }

    /// Level tick (`0x4c6fbe`): open the pending question unless a PC is held. Returns whether
    /// the popup opened now.
    pub fn open_pending(&mut self, pc_held: bool) -> bool {
        if !self.ask || pc_held || self.prompt {
            return false;
        }
        self.ask = false;
        self.prompt = true;
        self.leave_button = false;
        true
    }

    /// The leave button was clicked (`0x510a8b`): ask again.
    pub fn press_leave(&mut self) -> bool {
        if !self.leave_button || self.prompt {
            return false;
        }
        self.prompt = true;
        self.leave_button = false;
        true
    }

    /// Answer the popup: "yes" leaves, "no" keeps playing with the leave button enabled.
    pub fn answer(&mut self, yes: bool) {
        if !self.prompt {
            return;
        }
        self.prompt = false;
        self.leave_button = true;
        self.leave |= yes;
    }

    pub fn serialize(&self, w: &mut crate::save::codec::BinWriter) {
        for b in [self.reached, self.ask, self.prompt, self.leave_button, self.leave, self.end] {
            w.bool(b);
        }
    }

    pub fn restore(r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<Self> {
        Ok(Self {
            reached: r.bool()?,
            ask: r.bool()?,
            prompt: r.bool()?,
            leave_button: r.bool()?,
            leave: r.bool()?,
            end: r.bool()?,
        })
    }
}

/// State test of the PC-list action natives (#210 / #253 / #255).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PcTest {
    /// #210 `HasAnyPCAction` (`0x57a4c0`): no state test.
    Any,
    /// #253 (`0x57b800`) **[bin]**: the PC is alive — PC vtable (`0x677dfc`) `+0x48` = `0x470160`,
    /// `health (vfunc +0xcc) < 1`, so a knocked-out PC still counts — **or** it is a dead merry man
    /// who can still be replaced: not named (`vfunc +0xf8` = `0x48f9e0`, profile `+0x35`), his
    /// portrait (`+0x4ec`) still in the HUD's portrait list (`+0xca9`, set by `FUN_0055e710` /
    /// cleared by `FUN_0055eb30`) and the band (`campaign+0x118`) holding an undeployed member
    /// (`+0x44 == 0`) of his profile (`FUN_00456ce0(+0x5fc)`). Such a member is what the
    /// reinforcement `FUN_004e2390` (game message kind 2 code `0x28`, `0x4dc956`, or console
    /// `0x45eb44`) brings in for the dead PC (`FUN_00452130` picks an undeployed unnamed member,
    /// same profile first; it sets `+0x44 = 1` and hides the dead PC's portrait). The engine has no
    /// reinforcements, so that branch is never true **[eng]**; "alive" is on the map and not dead
    /// **[eng mapping]**.
    NotOut,
    /// #255 (`0x57a6d0`): `+0x4e8 != 0`, the "alive" flag `game::party_down` reads [bin]; on the map
    /// and not dead **[inf]**.
    Alive,
}

/// A sparring bout between a PC and the camp's combat trainer, started by `sherwood.scb`
/// `MakeRandomSwordTraining` (`RecordAction(pc, 5, trainer)`, ended by `RecordAction(pc, 6)` 50 ticks
/// later). Script action 5 is element `0x32` (`RecordAction` `0x573450`): the human accept case
/// (`FUN_00472070` → `0x472d6e`) engages the antagonist (`0x47c420`, vfunc `+0x118`) in the sword
/// stance (order 54), whose tick `FUN_0047dc00` alternates the fighters' turns: a PC posts a low
/// strike 59 / 60 and then the matching duck 61 / 62, a soldier a strike from `FUN_00485240`
/// (anims 67..75) **[bin]**. The trainer's sword record is all zeros and `+0x496` keeps its health,
/// so nobody is hurt and no experience is earned (in-mission XP needs a kill) **[bin]**. The engine
/// plays the exchange as script animations only **[eng]**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spar {
    pub opponent: usize,
    /// Next exchange step (`0` PC strike, `1` PC duck, `2` trainer strike).
    pub phase: u8,
    /// Tick the current step ends.
    pub until: u64,
    /// Low strike of the PC's last turn (59 or 60), for the matching duck.
    pub strike: u16,
}

pub struct EngineHost {
    pub world: World,
    pub camera: CameraState,
    /// Script globals (#0..#2, engine+0x4c5c).
    pub globals: Vec<i32>,
    pub campaign: HashMap<i32, i32>,
    pub objectives: Vec<Objective>,
    pub messages: VecDeque<Message>,
    /// Sequences submitted by `EndSequence`, taken by the runtime each tick.
    pub new_sequences: Vec<Sequence>,
    /// Popups / speech / objective changes not consumed yet.
    pub ui_events: Vec<UiEvent>,
    /// Open popups `(serial, text)` (FIFO; the first is shown).
    pub popups: VecDeque<(u64, i32)>,
    popup_serial: u64,
    pub mission_end_state: i32,
    /// #29: check victory on the next Hourglass second.
    pub end_check_requested: bool,
    /// `Some(Victory)` is the victory flag (`game+0x4a50`); the mission then ends through
    /// [`VictoryGate`]. `Some(Defeat)` ends it at once.
    pub outcome: Option<Outcome>,
    /// After the victory flag: the "leave now?" question and the leave button.
    pub victory: VictoryGate,
    pub user_locked: bool,
    pub frozen: bool,
    pub debrief_requested: bool,
    pub ransom: i32,
    pub blazons: HashMap<usize, bool>,
    /// Entity the current handler is about (#74).
    pub context: Option<usize>,
    /// Entity of the class whose handler runs (#192).
    pub self_object: Option<usize>,
    pub current_handler: String,
    pub tick: u64,
    /// Calls per native index.
    pub calls: BTreeMap<u16, u64>,
    /// Calls to natives that are stubs (index → count).
    pub stub_calls: BTreeMap<u16, u64>,
    /// Script mistakes / unexpected handles (kept short).
    pub diagnostics: Vec<String>,
    pub diagnostic_count: usize,
    /// Typed handle arguments whose target has the wrong kind: (native, expected, got).
    pub kind_mismatches: Vec<(u16, ArgKind, String)>,
    /// Scene changes for the runtime to apply ([`WorldOp`]).
    pub world_ops: Vec<WorldOp>,
    pub sound_events: Vec<SoundEvent>,
    /// Money taken by `ConfiscateMoney` (#229 → `FUN_00450b60(1, n)`, the campaign purse).
    pub purse: i32,
    /// Pending `ConfiscateMoney` (#229) delta not yet mirrored into `Scene::actions.purse`.
    pub(crate) confiscated_purse: i32,
    /// Campaign / game values the game shell sets (`crate::campaign` owns them): #172 the
    /// current campaign value (`campaign+0x17c` list head), #261 `campaign+0x1c0`, #173 game
    /// option `+0x57`. Default 0 / false.
    pub campaign_current: i32,
    pub campaign_flag_1c0: bool,
    pub game_flag_57: bool,
    /// `SetEngineFlag4d84` (#139).
    pub engine_flag_4d84: bool,
    /// Campaign / HQ state for the team natives (#163–#171, #174, #232, #241, #242), set by the game
    /// shell (`GameFlow::link_script`) and read back when the mission ends.
    pub hq: crate::campaign::HqLink,
    /// `SetProductionZone` / `AddProductionZonePoint` (#199/#200, Sherwood): sector index `0..13` →
    /// `(sector_location_handle, rate, spawn_point_handles)` (`FUN_00456a10`: `campaign+0x78 + i*0x34`).
    pub production: BTreeMap<i32, (u32, i32, Vec<u32>)>,
    /// `#239 Debrief` (`0x57b160` → `0x5a1c30` → `0x53a000`): Sherwood's `Production_Rapport_800001a2`
    /// scroll requested the production report dialog **[bin]**.
    pub production_report_requested: bool,
    /// `ScreenEffect262(n)` (#262): fade the screen out and back in, `n` frames each (`FUN_0057bff0`);
    /// (start tick, n).
    pub screen_effect: Option<(u64, u32)>,
    /// `ShowDialogBox(i)` (#17, `FUN_0052b070`): dialog requests not shown yet.
    pub dialog_boxes: Vec<i32>,
    rng: u32,
    repulsors: usize,
    /// `AddAsSubordinate` (chief, man) and `RemoveAllSubordinates` (chief, `None`) calls of this tick,
    /// taken by the AI (`ai::patrol`).
    pub squad_changes: Vec<(usize, Option<usize>)>,
    selected: i32,
    beam_me: HashMap<i32, u32>,
    repulsive_points: BTreeMap<usize, RepulsivePoint>,
    picked_up_bonuses: BTreeSet<usize>,
    pc_tables: BTreeMap<usize, ([u32; 3], [u32; 4])>,
    disabled_actions: BTreeMap<usize, BTreeSet<i32>>,
    armed_pcs: i32,
    current_actions: BTreeMap<usize, i32>,
    /// `SetProperty(actor, 2 | 3, v)` writes (life / concussion) for the runtime to push into the
    /// scene's combat state; drained every tick, so never saved.
    pub vital_writes: Vec<(usize, i32, i32)>,
    /// `SetAIState(npc, state)` (#125) requests, applied to the AI by the runtime after the
    /// handlers of the tick ran (`crate::ai::Ai::script_set_state`); transient.
    pub ai_state_writes: Vec<(usize, i32)>,
    anim_replacements: BTreeMap<(usize, u16), u16>,
    carried_corpses: BTreeMap<usize, usize>,
    /// Running sparring bouts with a `DeclareAsCombatTrainer` soldier, by PC entity (see
    /// [`Spar`]). Cosmetic and not saved: a restored mission simply drops them **[eng]**.
    pub spars: BTreeMap<usize, Spar>,
    map_displayed: Option<i32>,
    logged_stubs: BTreeSet<u16>,
    logged_record_actions: BTreeSet<i32>,
    /// Pending `#186..#189 SetGateFlag8c..8f` updates applied by `ScriptRuntime::apply_world_ops`.
    gate_flag_ops: Vec<(usize, usize, bool)>,
    /// Pending `#247 TransformHandleTargetToTakeTarget` target slot toggles applied by
    /// `ScriptRuntime::apply_world_ops`.
    target_take_ops: Vec<usize>,
    /// `#263 LinkTargetToPatch` (`0x57c500`): target entity → linked anim/patch entities.
    linked_target_patches: BTreeMap<usize, Vec<usize>>,
}

/// Natives with a real implementation (state the engine models, or a no-op in Game.exe too).
/// The others are listed with the reason in `notes/scripts.md`.
pub fn is_real(index: u16) -> bool {
    !is_stub(index)
}

/// Natives still stubbed (neutral default), see `notes/scripts.md`.
pub fn is_stub(index: u16) -> bool {
    matches!(index,
        22 | 23 | 25 | 104..=108 | 136 | 141 | 153 | 154 | 157 | 176 | 190 | 225 | 238
    )
}

impl EngineHost {
    pub fn new(world: World) -> EngineHost {
        EngineHost {
            world,
            camera: CameraState::default(),
            globals: Vec::new(),
            campaign: HashMap::new(),
            objectives: Vec::new(),
            messages: VecDeque::new(),
            new_sequences: Vec::new(),
            ui_events: Vec::new(),
            popups: VecDeque::new(),
            popup_serial: 0,
            mission_end_state: 0,
            end_check_requested: false,
            outcome: None,
            victory: VictoryGate::default(),
            user_locked: false,
            frozen: false,
            debrief_requested: false,
            ransom: 0,
            blazons: HashMap::new(),
            context: None,
            self_object: None,
            current_handler: String::new(),
            tick: 0,
            calls: BTreeMap::new(),
            stub_calls: BTreeMap::new(),
            diagnostics: Vec::new(),
            diagnostic_count: 0,
            kind_mismatches: Vec::new(),
            world_ops: Vec::new(),
            sound_events: Vec::new(),
            purse: 0,
            confiscated_purse: 0,
            campaign_current: 0,
            campaign_flag_1c0: false,
            game_flag_57: false,
            engine_flag_4d84: false,
            hq: Default::default(),
            production: BTreeMap::new(),
            production_report_requested: false,
            screen_effect: None,
            dialog_boxes: Vec::new(),
            rng: 0x1234_5678,
            repulsors: 0,
            squad_changes: Vec::new(),
            selected: 31,
            beam_me: HashMap::new(),
            repulsive_points: BTreeMap::new(),
            picked_up_bonuses: BTreeSet::new(),
            pc_tables: BTreeMap::new(),
            disabled_actions: BTreeMap::new(),
            armed_pcs: 0,
            current_actions: BTreeMap::new(),
            vital_writes: Vec::new(),
            ai_state_writes: Vec::new(),
            anim_replacements: BTreeMap::new(),
            carried_corpses: BTreeMap::new(),
            spars: BTreeMap::new(),
            map_displayed: None,
            logged_stubs: BTreeSet::new(),
            logged_record_actions: BTreeSet::new(),
            gate_flag_ops: Vec::new(),
            target_take_ops: Vec::new(),
            linked_target_patches: BTreeMap::new(),
        }
    }

    pub fn diag(&mut self, msg: String) {
        self.diagnostic_count += 1;
        if self.diagnostics.len() < 200 {
            self.diagnostics.push(format!("[{}] {msg}", self.current_handler));
        }
    }

    // Keep other runtime errors countable. Only known redundant data calls use this path.
    fn data_diag_once(&mut self, msg: &str) {
        let line = format!("[{}] {msg}", self.current_handler);
        if self.diagnostics.len() < 200 && !self.diagnostics.contains(&line) {
            self.diagnostics.push(line);
            self.diagnostic_count += 1;
        }
    }

    fn ent(&mut self, h: u32, what: &str) -> Option<usize> {
        match unhandle(h, tag::ACTOR).filter(|&i| i < self.world.entities.len()) {
            Some(i) => Some(i),
            None => {
                if h != 0 {
                    self.diag(format!("{what}: bad actor handle {h:#x}"));
                }
                None
            }
        }
    }

    fn with_ent<T>(&mut self, h: u32, what: &str, f: impl FnOnce(&mut Entity) -> T) -> Option<T> {
        let i = self.ent(h, what)?;
        Some(f(&mut self.world.entities[i]))
    }

    /// PC entity index of handle `h` (SCOT hero or TOTO PC).
    fn pc_entity(&mut self, h: u32) -> Option<usize> {
        let e = self.ent(h, "PC")?;
        self.world.entities[e].kind.is_pc().then_some(e)
    }

    /// PC profile index (`campaign::PC_PROFILES`) of a PC entity handle.
    fn pc_profile(&mut self, h: u32) -> Option<u32> {
        let e = self.pc_entity(h)?;
        self.world.entities[e].profile.as_deref().and_then(crate::campaign::pc_index)
    }

    /// Band index (`0..hq.band_profiles.len()`) paired with HQ SCOT hero entity `entity`
    /// (`pc+0x5f8`, same band-order pairing as `Campaign::hq_member_for_hero`) [bin].
    fn pc_band_member(&self, entity: usize) -> Option<usize> {
        if self.hq.band_profiles.is_empty() {
            return None;
        }
        let mut used = Vec::new();
        for (i, en) in self.world.entities.iter().enumerate() {
            if en.kind != EntityKind::Hero || en.sprite.is_none() || en.removed {
                continue;
            }
            let Some(p) = en.profile.as_deref().and_then(crate::campaign::pc_index) else {
                continue;
            };
            let Some(b) = (0..self.hq.band_profiles.len())
                .find(|&b| !used.contains(&b) && crate::campaign::same_pc(self.hq.band_profiles[b], p))
            else {
                continue;
            };
            if i == entity {
                return Some(b);
            }
            used.push(b);
        }
        None
    }

    /// The HQ PC entity of band member `member` (`0x5791f0` → `0x4e3020`, `pc+0x5f8 == member`) [bin].
    fn pc_of_member(&self, member: usize) -> Option<usize> {
        if member >= self.hq.band_profiles.len() {
            return None;
        }
        let mut used = Vec::new();
        for (i, en) in self.world.entities.iter().enumerate() {
            if en.kind != EntityKind::Hero || en.sprite.is_none() || en.removed {
                continue;
            }
            let Some(p) = en.profile.as_deref().and_then(crate::campaign::pc_index) else {
                continue;
            };
            let Some(b) = (0..self.hq.band_profiles.len())
                .find(|&b| !used.contains(&b) && crate::campaign::same_pc(self.hq.band_profiles[b], p))
            else {
                continue;
            };
            if b == member {
                return Some(i);
            }
            used.push(b);
        }
        None
    }

    /// The PC entity of profile `p` on the map (`FUN_004e3090`).
    fn pc_of_profile(&self, p: u32) -> Option<usize> {
        self.world.pcs.iter().copied().find(|&e| {
            self.world.entities.get(e).and_then(|en| en.profile.as_deref()).and_then(crate::campaign::pc_index).is_some_and(|q| q == p || (q <= 1 && p <= 1))
        })
    }

    fn actor_handle(i: Option<usize>) -> Value {
        Value::from_u32(i.map_or(0, |i| handle(tag::ACTOR, i)))
    }

    pub(crate) fn random(&mut self, n: i32) -> i32 {
        self.rng = self.rng.wrapping_mul(1_103_515_245).wrapping_add(12345);
        if n <= 0 { 0 } else { ((self.rng >> 16) % n as u32) as i32 }
    }

    fn class_target(&mut self, h: u32) -> Option<Option<usize>> {
        if h == 0 {
            return Some(None);
        }
        self.ent(h, "SendMessage").map(Some)
    }

    /// Characters on the map inside sector `zone`.
    fn inside(&self, zone: u32) -> Vec<usize> {
        let Some(loc) = self.world.sector(zone) else { return Vec::new() };
        self.world
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| e.kind.is_character() && e.present() && loc.contains(e.pos))
            .map(|(i, _)| i)
            .collect()
    }

    fn living_pcs(&self) -> impl Iterator<Item = usize> + '_ {
        self.world.pcs.iter().copied().filter(|&i| {
            let e = &self.world.entities[i];
            e.present() && !e.dead
        })
    }

    fn handle_index(h: u32, t: u32) -> i32 {
        unhandle(h, t).map_or(-1, |i| i as i32)
    }

    /// Run native `index` with integer arguments (handles as their raw value). For tests.
    #[cfg(test)]
    pub fn call_native_for_test(&mut self, index: u16, args: &[i32]) -> i32 {
        let a: Vec<NativeArg> = args.iter().map(|&v| NativeArg::Int(v)).collect();
        self.dispatch(index, &a).as_i32()
    }

    fn dispatch(&mut self, index: u16, a: &[NativeArg]) -> Value {
        let i = |n: usize| a.get(n).map_or(0, |v| v.as_i32());
        let h = |n: usize| a.get(n).map_or(0, |v| v.as_handle());
        let b = |n: usize| a.get(n).is_some_and(|v| v.as_bool());
        let f = |n: usize| a.get(n).map_or(0.0, |v| v.as_f32());
        let w = &mut self.world;
        let n_ent = w.entities.len();
        match index {
            // --- script globals
            0 | 1 => {
                let (id, v) = (i(0), i(1));
                if id >= 0 {
                    let id = id as usize;
                    if id >= self.globals.len() {
                        if index == 1 {
                            self.diag(format!("SetScriptGlobal({id}) before InitScriptGlobal"));
                        }
                        self.globals.resize(id + 1, 0);
                    }
                    self.globals[id] = v;
                }
                Value::ZERO
            }
            2 => Value::from_i32(usize::try_from(i(0)).ok().and_then(|id| self.globals.get(id)).copied().unwrap_or(0)),

            // --- handles by index
            3 => {
                let idx = i(0);
                if idx == -1 {
                    Value::NULL
                } else if (0..n_ent as i32).contains(&idx) {
                    Value::from_u32(handle(tag::ACTOR, idx as usize))
                } else {
                    self.diag(format!("GetActor({idx}) out of range ({n_ent})"));
                    Value::NULL
                }
            }
            4 => self.indexed(tag::GATE, i(0), self.world.gates.len(), "GetGate"),
            5 => self.indexed(tag::PATCH, i(0), self.world.patches.len(), "GetPatch"),
            6 => self.indexed(tag::LOCATION, i(0), self.world.locations.len(), "GetLocation"),
            7 => self.indexed(tag::SOUND, i(0), usize::MAX >> 8, "GetSoundSource"),
            8 => self.indexed(tag::BUILDING, i(0), self.world.building_count.max(1) + 64, "GetBuilding"),
            9 => self.indexed(tag::PATH, i(0), self.world.path_count, "GetPath"),
            10 => Value::from_i32(Self::handle_index(h(0), tag::ACTOR)),
            11 => Value::from_i32(Self::handle_index(h(0), tag::GATE)),
            12 => Value::from_i32(Self::handle_index(h(0), tag::PATCH)),
            13 => Value::from_i32(Self::handle_index(h(0), tag::LOCATION)),
            14 => Value::from_i32(Self::handle_index(h(0), tag::SOUND)),
            15 => Value::from_i32(Self::handle_index(h(0), tag::BUILDING)),
            16 => Value::from_i32(Self::handle_index(h(0), tag::PATH)),

            // --- camera (immediate versions)
            18..=20 => match w.location_pos(h(0)) {
                Some(p) => {
                    let speed = match index {
                        18 => Some(SCROLL_SPEED),
                        19 => Some(f(1).max(0.1) * CAMERA_SPEED_UNIT),
                        _ => None,
                    };
                    self.camera_to(p, speed);
                    Value::ONE
                }
                None => {
                    self.diag("Trying to move the camera to NULL".into());
                    Value::ZERO
                }
            },
            21 => {
                self.camera.zoom = Some(f(0));
                Value::ONE
            }
            24 => {
                self.with_ent(h(0), "SetMinimapDisplay", |e| e.minimap = i(1));
                Value::ZERO
            }

            // --- objectives / mission end
            26 => {
                let (text, primary) = (i(0), b(1));
                if !self.objectives.iter().any(|o| o.text == text) {
                    self.objectives.push(Objective { text, primary, done: false });
                    self.ui_events.push(UiEvent::ObjectiveAdded { text, primary });
                }
                Value::ZERO
            }
            27 => {
                // Only the transition to done is reported: H02 and Str01 complete the same
                // objective every second (review B6) **[eng]**.
                let text = i(0);
                let newly = match self.objectives.iter_mut().find(|o| o.text == text) {
                    Some(o) => !std::mem::replace(&mut o.done, true),
                    None => {
                        self.objectives.push(Objective { text, primary: false, done: true });
                        true
                    }
                };
                if newly {
                    self.ui_events.push(UiEvent::ObjectiveDone { text });
                }
                Value::ZERO
            }
            28 => {
                self.mission_end_state = i(0);
                Value::ZERO
            }
            29 => {
                self.end_check_requested = true;
                Value::ZERO
            }

            // --- sequences: the VM builds them; level is reported 1-based like 0x6c0fa4
            30 | 31 => Value::ONE,
            32 => Value::ONE,
            33..=57 | 59..=66 | 69..=71 | 212 | 243 => Value::ONE,
            67 | 68 | 72 | 73 => Value::ONE,
            203 | 226 => Value::ZERO,
            // No-ops in Game.exe: #58 (`0x6390a0`), #155 (`0x578c50`), #129 SetAILevel (`0x575f70`);
            // #127 SetAIAttitude (`0x575ee0`) only reports "obsolete".
            58 | 155 | 129 => Value::ZERO,
            127 => {
                self.diag("SetAIAttitude is obsolete".into());
                Value::ZERO
            }

            // --- context / type queries
            74 => Self::actor_handle(self.context),
            75 => Value::from_i32(n_ent as i32),
            76..=84 => {
                let k = w.entity(h(0)).map(|e| e.kind);
                Value::from_bool(k.is_some_and(|k| match index {
                    76 => matches!(k, EntityKind::Element | EntityKind::Patch),
                    77 => k.is_object(),
                    78 => k.is_character(),
                    79 => k.is_pc(),
                    80 => k.is_npc(),
                    81 => k == EntityKind::Soldier,
                    82 => k == EntityKind::Civilian,
                    83 => false,
                    _ => k == EntityKind::Cart,
                }))
            }
            85 => Value::from_bool(h(0) == 0),
            86 => Value::from_bool(a.first().map(|v| v.raw_u32()) == a.get(1).map(|v| v.raw_u32())),
            87 => Value::from_bool(w.entity(h(0)).is_some_and(|e| e.dead)),
            88 => Value::from_bool(w.entity(h(0)).is_some_and(|e| e.ko)),
            89 => Value::from_bool(w.entity(h(0)).is_some_and(|e| e.tied)),
            90 => Value::from_bool(w.entity(h(0)).is_some_and(|e| e.hs())),
            91 => Value::from_i32(w.entity(h(0)).map_or(0, |e| e.posture)),
            92 => {
                self.with_ent(h(0), "SetPosture", |e| e.posture = i(1));
                Value::ZERO
            }
            93 => Value::from_i32(w.entity(h(0)).map_or(0, |e| e.dir as i32)),
            94 => {
                let d = i(1);
                Value::from_bool(
                    self.with_ent(h(0), "SetActorDirection", |e| {
                        if d >= 0 {
                            e.dir = (d & 15) as u8;
                            e.scripted = true;
                        }
                    })
                    .is_some(),
                )
            }
            95 => match w.entity(h(0)).map(|e| (e.pos, e.layer)) {
                Some((p, layer)) => Value::from_u32(self.world.temp_location(p, layer)),
                None => {
                    self.diag(format!("GetActorLocation({:#x})", h(0)));
                    Value::NULL
                }
            },
            96 => {
                let target = if h(1) == 0 { None } else { w.location_pos(h(1)) };
                if h(1) != 0 && target.is_none() {
                    self.diag(format!("SetActorLocation: bad location {:#x}", h(1)));
                    return Value::ZERO;
                }
                Value::from_bool(
                    self.with_ent(h(0), "SetActorLocation", |e| {
                        match target {
                            None => {
                                e.active = false;
                                e.removed = true;
                            }
                            Some(p) => {
                                if e.removed {
                                    e.active = true;
                                    e.removed = false;
                                }
                                e.pos = p;
                                e.moving = None;
                            }
                        }
                        e.scripted = true;
                    })
                    .is_some(),
                )
            }
            97 => {
                let inside = match (w.entity(h(0)), w.sector(h(1))) {
                    (Some(e), Some(z)) => e.present() && z.contains(e.pos),
                    _ => false,
                };
                Value::from_bool(inside)
            }
            98 => {
                let want = unhandle(h(1), tag::BUILDING);
                // `0x577cf0`: building 0 = the actor's area has bit 13 (any building), else the area
                // is that building **[bin]**.
                Value::from_bool(w.entity(h(0)).is_some_and(|e| {
                    let b = e.building.or(e.area_building);
                    b.is_some() && (want.is_none() || b == want)
                }))
            }
            99 => {
                let mut was = false;
                self.with_ent(h(0), "UnBlip", |e| {
                    was = e.blipped;
                    e.blipped = false;
                });
                Value::from_bool(was)
            }
            100 => Value::from_bool(w.entity(h(0)).is_some_and(|e| {
                e.action_state == 3 || e.action_state == 9 || e.moving.is_some_and(|m| m.speed > WALK_SPEED)
            })),
            101 => Value::from_i32(
                unhandle(h(0), tag::ACTOR)
                    .and_then(|e| self.current_actions.get(&e).copied())
                    .unwrap_or(0),
            ),
            102 => {
                let (dmg, _) = (i(1), b(2));
                self.with_ent(h(0), "InflictPain", |e| {
                    let life = e.properties.entry(2).or_insert(100);
                    *life -= dmg;
                    if *life <= 0 {
                        e.dead = true;
                    }
                });
                Value::ZERO
            }
            103 => Value::from_bool(self.with_ent(h(0), "StopActor", |e| e.moving = None).is_some()),

            // --- messages
            109 | 110 => {
                if let Some(target) = self.class_target(h(0)) {
                    let (a1, a2) = if index == 110 { (i(2), i(3)) } else { (0, 0) };
                    self.messages.push_back(Message { target, msg: i(1), a1, a2 });
                }
                Value::ZERO
            }
            111 | 159 => Value::NULL,
            112 => {
                self.selected = i(0);
                Value::ONE
            }

            // --- activation / properties
            113 | 114 => Value::from_bool(
                self.with_ent(h(0), "Activate", |e| {
                    e.active = index == 114;
                    if e.active {
                        e.removed = false;
                    }
                })
                .is_some(),
            ),
            115 => match self.ent(h(0), "SetActionAvailable") {
                Some(e) if self.world.entities[e].kind.is_pc() => {
                    self.set_action_available(e, i(1), b(2));
                    Value::ONE
                }
                Some(_) => {
                    self.diag(format!("SetActionAvailable on a non-PC {:#x}", h(0)));
                    Value::ZERO
                }
                None => Value::ZERO,
            },
            116 => Value::from_bool(self.with_ent(h(0), "SetCharacterAvailable", |e| e.character_available = b(1)).is_some()),
            // Property 1 = the NPC's money (+0x4f0, `FUN_00571fb0`), shared with ConfiscateMoney.
            117 if i(1) == 1 => Value::from_bool(self.with_ent(h(0), "SetProperty", |e| e.money = i(2)).is_some()),
            118 if i(1) == 1 => Value::from_i32(w.entity(h(0)).map_or(-1, |e| e.money)),
            117 => {
                let set = self.with_ent(h(0), "SetProperty", |e| e.properties.insert(i(1), i(2))).is_some();
                // Property 2 = life (human vfunc `+0xd4(v, 0, 0)`), 3 = concussion / KO meter
                // (`+0xdc(v, 0, 1)`) in `FUN_00572300` [bin]: the character's real combat state.
                if set
                    && matches!(i(1), 2 | 3)
                    && let Some(e) = unhandle(h(0), tag::ACTOR)
                {
                    self.vital_writes.push((e, i(1), i(2)));
                }
                Value::from_bool(set)
            }
            118 => Value::from_i32(w.entity(h(0)).and_then(|e| e.properties.get(&i(1)).copied()).unwrap_or(0)),
            119 | 120 => {
                let k = if index == 119 { EntityKind::Civilian } else { EntityKind::Soldier };
                Value::from_bool(w.entities.iter().any(|e| e.kind == k && e.dead))
            }
            121 | 122 => {
                let k = if index == 121 { EntityKind::Soldier } else { EntityKind::Civilian };
                Value::from_i32(w.entities.iter().filter(|e| e.kind == k && e.present()).map(|e| e.alert).max().unwrap_or(0))
            }
            123 => Value::from_bool(self.with_ent(h(0), "SetAlertState", |e| e.alert = i(1)).is_some()),
            124 => Value::from_i32(w.entity(h(0)).map_or(0, |e| e.alert)),
            125 => Value::from_bool(self.set_ai_state(h(0), i(1))),
            126 => Value::from_i32(w.entity(h(0)).map_or(0, |e| e.ai_state)),
            // GetAttitude (`FUN_00575f00`): humans only; 1 when the actor's vfunc +0x130 returns 1, else 0.
            // That is the side: enemy soldiers and the sheriff's civilians 1, everybody else 0 [bin].
            // Victory checks such as Tac04's `AreAllSoldiersHSorInHoles` count attitude-1 soldiers.
            128 => Value::from_bool(w.entity(h(0)).is_some_and(|e| e.sheriff_civilian || e.kind == EntityKind::Soldier && !e.ally)),
            132 => {
                let p = unhandle(h(1), tag::PATH).map(|p| p as u16);
                self.with_ent(h(0), "SetPatrolPath", |e| e.path = p);
                Value::ZERO
            }
            133 => {
                let p = w.location_pos(h(1));
                let d = (i(2) & 15) as u8;
                self.with_ent(h(0), "SetPost", |e| e.post = p.map(|p| (p, d)));
                Value::ZERO
            }
            134 => {
                self.with_ent(h(0), "LockAI", |e| (e.ai_locked, e.ai_lock_queues) = (true, b(1)));
                Value::ZERO
            }
            135 => {
                self.with_ent(h(0), "UnlockAI", |e| {
                    e.ai_locked = false;
                    e.release_to_ai();
                });
                Value::ZERO
            }
            138 => {
                self.with_ent(h(0), "Freeze", |e| (e.ai_locked, e.ai_lock_queues) = (b(1), false));
                Value::ZERO
            }
            140 => {
                self.with_ent(h(0), "SetPathWalkingStyle", |e| e.walk_style = i(1));
                Value::ZERO
            }
            142 => Value::from_bool(w.entity(h(0)).is_some_and(|e| e.active)),
            143 => Value::from_bool(self.with_ent(h(0), "SetAnimationState", |e| e.active = b(1)).is_some()),
            144 => Value::from_bool(unhandle(h(0), tag::PATCH).and_then(|p| w.patches.get(p)).is_some_and(|p| p.active)),
            145 | 146 => self.set_patch(h(0), index == 145),
            130 | 131 => {
                // StareAtActor(npc, actor, ticks) / StareAtLocation(npc, location, ticks): humans
                // only (`(type & 0xf) == 4`, `FUN_00575fc0`).
                let at = if index == 130 { w.entity(h(1)).map(|e| e.pos) } else { w.location_pos(h(1)) };
                match (self.npc_index(h(0), "StareAt"), at) {
                    (Some(e), Some(at)) => self.world_ops.push(WorldOp::Stare { entity: e, at, ticks: i(2).max(0) as u64 }),
                    _ => self.diag(format!("StareAt: bad npc {:#x} or target {:#x}", h(0), h(1))),
                }
                Value::ZERO
            }
            137 => {
                // MakeNoise(location, 0|1) → noise type 0xb / 0xc (`FUN_00571160` -> `FUN_0048ce80`),
                // hearing radius 400 / 500 (`FUN_0048cc20`).
                let at = w.location_pos_area_layer(h(0));
                let radius = match i(1) {
                    0 => 400.0,
                    1 => 500.0,
                    n => {
                        self.diag(format!("Illegal noise ID {n}"));
                        400.0
                    }
                };
                match at {
                    Some((pos, area, layer)) => self.world_ops.push(WorldOp::Noise { pos, area, layer, radius }),
                    None => self.diag("MakeNoise at NULL".into()),
                }
                Value::ZERO
            }
            139 => {
                self.engine_flag_4d84 = b(0);
                Value::ZERO
            }
            147 => {
                self.sound_events.push(SoundEvent::StopAll);
                Value::ONE
            }
            148 => {
                self.sound_events.push(SoundEvent::RestartAmbient);
                Value::ONE
            }
            149..=151 => {
                if let Some(src) = unhandle(h(0), tag::SOUND) {
                    self.sound_events.push(match index {
                        149 => SoundEvent::Play(src),
                        150 => SoundEvent::Stop(src),
                        _ => SoundEvent::Destroy(src),
                    });
                }
                Value::ONE
            }
            162 => {
                self.diag(format!("DebugPrint {}", i(0)));
                Value::ZERO
            }
            // --- HQ / campaign team (RHScript.cpp 0x579210..0x5795b0, `notes/campaign.md`)
            165 | 166 => {
                let add = index == 165;
                match self.pc_entity(h(0)) {
                    Some(e) => {
                        if let Some(b) = self.pc_band_member(e) {
                            if add {
                                if !self.hq.team.contains(&b) {
                                    self.hq.team.push(b);
                                }
                            } else {
                                self.hq.team.retain(|&x| x != b);
                            }
                        }
                    }
                    None => self.diag(format!("{}: not a PC {:#x}", if add { "AddPCToNextMissionTeam" } else { "RemovePCFromNextMissionTeam" }, h(0))),
                }
                Value::ZERO
            }
            167 => Value::from_i32(self.hq.required.len() as i32),
            168 => {
                let want = usize::try_from(i(0)).ok().and_then(|k| self.hq.required.get(k).copied());
                if want.is_none() {
                    self.diag(format!("GetMissionTeamPC({}) out of range", i(0)));
                }
                Self::actor_handle(want.and_then(|p| self.pc_of_profile(p)))
            }
            169 => {
                let p = self.pc_profile(h(0));
                Value::from_bool(p.is_some_and(|p| self.hq.required.contains(&p)))
            }
            170 => Value::from_bool(self.hq.team_valid()),
            171 => Value::from_i32(self.hq.previous),
            174 => {
                if self.hq.in_hq {
                    Value::from_i32(self.hq.hq_method)
                } else if w.is_hq {
                    // Standalone Sherwood has no chosen mission. Keep #163/#164
                    // on the scene PC list and use the same limit as Campaign::hq_link.
                    Value::from_i32(crate::campaign::MAX_TEAM as i32)
                } else {
                    self.diag("HQMissionMethod outside the HQ mission".into());
                    Value::ZERO
                }
            }
            199 => {
                // `SetProductionZone(sector, zone_location, rate)` (`0x5799d0` → `0x456a10` → `0x580330`) [bin].
                let sector = i(0);
                if (0..crate::campaign::PRODUCTION_SECTOR_COUNT as i32).contains(&sector) {
                    let e = self.production.entry(sector).or_default();
                    e.0 = h(1);
                    e.1 = i(2);
                } else {
                    self.diag(format!("SetProductionZone: sector {sector} out of range"));
                }
                Value::ZERO
            }
            200 => {
                // `AddProductionZonePoint(sector, point_location)` (`0x579a00` → `0x456a10` → `0x580220`) [bin].
                let sector = i(0);
                if (0..crate::campaign::PRODUCTION_SECTOR_COUNT as i32).contains(&sector) {
                    self.production.entry(sector).or_default().2.push(h(1));
                } else {
                    self.diag(format!("AddProductionZonePoint: sector {sector} out of range"));
                }
                Value::ZERO
            }
            241 => {
                self.hq.recruits.push((i(0), i(1), i(2)));
                Value::ZERO
            }
            242 => {
                match self.pc_profile(h(0)) {
                    Some(p) => self.hq.experiences.push((p, i(1), i(2))),
                    None => self.diag(format!("SetExperiences: not a PC {:#x}", h(0))),
                }
                Value::ZERO
            }
            257 => {
                // SelectPC(pc|NULL, add) (`FUN_0057bdb0`): UI command 0x12 (select) or 0xd (add);
                // NULL = deselect all. Selection bits per PC slot as #112.
                if h(0) == 0 {
                    self.selected = 0;
                } else if let Some(k) = self.ent(h(0), "SelectPC").and_then(|e| self.world.pcs.iter().position(|&x| x == e)) {
                    let bit = 1i32 << k.min(30);
                    self.selected = if b(1) { self.selected | bit } else { bit };
                }
                Value::ZERO
            }
            // HasAnyActionSelected(pc) (`FUN_0057bed0`): the PC's HUD action slot +0xa2.
            258 => {
                let armed = unhandle(h(0), tag::ACTOR)
                    .and_then(|e| self.world.pcs.iter().position(|&x| x == e))
                    .is_some_and(|k| (self.armed_pcs & (1i32 << k.min(30))) != 0);
                Value::from_bool(armed)
            }
            17 => {
                self.dialog_boxes.push(i(0));
                Value::ZERO
            }
            262 => {
                self.screen_effect = Some((self.tick, i(0).max(0) as u32));
                Value::ZERO
            }
            172 => Value::from_i32(self.campaign_current),
            173 => Value::from_bool(self.game_flag_57),
            261 => Value::from_bool(self.campaign_flag_1c0),
            214 => {
                if let Some(e) = self.soldier_index(h(0), "DeclareAsCombatTrainer") {
                    self.world.entities[e].combat_trainer = true;
                }
                Value::ZERO
            }
            215 => {
                // Active object with subtype 0x1a + i (i = 0..6) from the object list (`FUN_0057a950`).
                let want = match i(0) {
                    k @ 0..=6 => 0x1a + k as u16,
                    _ => return Value::NULL,
                };
                Self::actor_handle(
                    w.entities.iter().position(|e| e.kind == EntityKind::Bonus && e.present() && e.subtype == want),
                )
            }
            220 => {
                if let Some(e) = self.soldier_index(h(0), "SwitchToAlertPath") {
                    self.world_ops.push(WorldOp::AlertPath { entity: e });
                }
                Value::ZERO
            }
            // IsActorRider: soldiers whose vfunc +0xf4 says rider (`FUN_0057ad90`); the rider profile
            // class is `SDRD` **[I]**. NULL or non-soldiers: false.
            221 => Value::from_bool(
                w.entity(h(0)).is_some_and(|e| e.kind == EntityKind::Soldier && e.class_code.as_deref() == Some("SDRD")),
            ),
            247 => {
                // Target type 9 only (`FUN_0057b450`): toggles target+0x168 bits 0x404.
                match self.world.entity_mut(h(0)) {
                    Some(e) if e.kind == EntityKind::Target => {
                        e.take_target = !e.take_target;
                        let slot = e.slot;
                        self.target_take_ops.push(slot);
                    }
                    _ => self.diag(format!("TransformHandleTargetToTakeTarget: not a target {:#x}", h(0))),
                }
                Value::ZERO
            }
            263 => {
                // LinkTargetToPatch(target, anim) (`FUN_0057c500`): appends an anim/patch actor
                // (`type & 3 == 1`) to `[target+0x16c]`.
                let t = unhandle(h(0), tag::ACTOR)
                    .filter(|&e| self.world.entities.get(e).is_some_and(|en| en.kind == EntityKind::Target));
                let a = unhandle(h(1), tag::ACTOR).filter(|&e| {
                    self.world
                        .entities
                        .get(e)
                        .is_some_and(|en| matches!(en.kind, EntityKind::Element | EntityKind::Patch))
                });
                match (t, a) {
                    (Some(ti), Some(ai)) => {
                        let list = self.linked_target_patches.entry(ti).or_default();
                        if !list.contains(&ai) {
                            list.push(ai);
                        }
                    }
                    _ => self.diag(format!("LinkTargetToPatch: bad handles {:#x}, {:#x}", h(0), h(1))),
                }
                Value::ZERO
            }
            // Three tests over the PC list (`game +0x493c`) for a PC with skill/item `action + 1`
            // (`FUN_0049d4f0` / `FUN_0049d560`), each with its own state test [bin]:
            210 => Value::from_bool(self.any_pc_has_action(i(0), PcTest::Any)),
            253 => Value::from_bool(self.any_pc_has_action(i(0), PcTest::NotOut)),
            255 => Value::from_bool(self.any_pc_has_action(i(0), PcTest::Alive)),
            256 => match w.entity(h(0)) {
                Some(e) if e.kind.is_pc() => Value::from_i32(pc_type(e.profile.as_deref().unwrap_or(""))),
                _ => {
                    self.diag(format!("GetPCType on a non-PC {:#x}", h(0)));
                    Value::from_i32(-1)
                }
            },
            264 => {
                // ForbidNPCRemark(npc, id < 120, forbid) (`FUN_00573010` → `FUN_00419a40`).
                let (id, on) = (i(1), b(2));
                if !(0..120).contains(&id) {
                    self.diag(format!("ForbidNPCRemark id {id} >= 120"));
                } else if let Some(e) = self.npc_index(h(0), "ForbidNPCRemark") {
                    let r = &mut self.world.entities[e].forbidden_remarks;
                    r.retain(|&x| x != id);
                    if on {
                        r.push(id);
                    }
                }
                Value::ZERO
            }
            152 => Value::from_bool(self.with_ent(h(0), "RemoveActorFromBuilding", |e| e.building = None).is_some()),
            156 => {
                let bld = unhandle(h(1), tag::BUILDING).unwrap_or(0);
                self.with_ent(h(0), "PutActorInBuilding", |e| e.building = Some(bld));
                Value::ZERO
            }
            158 => Self::actor_handle(self.inside(h(0)).first().copied()),
            160 => {
                let (p, q) = (w.location_pos(h(0)), w.location_pos(h(1)));
                Value::from_i32(match (p, q) {
                    (Some(p), Some(q)) => ((p.0 - q.0).hypot(p.1 - q.1)) as i32,
                    _ => 0,
                })
            }
            161 => {
                let n = i(0);
                Value::from_i32(self.random(n))
            }
            // In the HQ the "gang" is the next mission team (`campaign+0x1b4`, 0x5791d0 / 0x5791f0).
            163 if self.hq.in_hq => Value::from_i32(self.hq.team.len() as i32),
            164 if self.hq.in_hq => {
                let b = usize::try_from(i(0)).ok().and_then(|k| self.hq.team.get(k).copied());
                Self::actor_handle(b.and_then(|b| self.pc_of_member(b)))
            }
            163 => Value::from_i32(w.pcs.len() as i32),
            164 | 217 => {
                let k = i(0);
                Self::actor_handle(usize::try_from(k).ok().and_then(|k| self.world.pcs.get(k).copied()))
            }
            250 => {
                let found = usize::try_from(i(0)).ok().and_then(|want| {
                    self.world
                        .pcs
                        .iter()
                        .enumerate()
                        .filter(|&(k, &e)| (self.selected & (1i32 << k.min(30))) != 0 && self.world.entities[e].present())
                        .nth(want)
                        .map(|(_, &e)| e)
                });
                Self::actor_handle(found)
            }
            175 => {
                self.beam_me.insert(i(0), h(1));
                Value::ZERO
            }
            201 => Value::from_u32(self.beam_me.get(&i(0)).copied().unwrap_or(0)),
            177 => {
                self.with_ent(h(0), "SetAlwaysAttentive", |e| e.attentive = b(1));
                Value::ZERO
            }
            178 | 179 => {
                if let Some(e) = self.ent(h(0), "WinBlazon") {
                    self.blazons.insert(e, index == 178);
                }
                Value::ZERO
            }
            223 => Value::from_bool(unhandle(h(0), tag::ACTOR).and_then(|e| self.blazons.get(&e)).copied().unwrap_or(false)),
            234 => Value::from_bool(!self.blazons.is_empty() && self.blazons.values().all(|&v| v)),
            180 => {
                self.with_ent(h(0), "SetInvisible", |e| e.invisible = b(1));
                Value::ZERO
            }
            181 => Value::from_bool(w.entity(h(0)).is_some_and(|e| e.invisible)),
            182..=189 => {
                // 182/186 +0x8c, 183/187 +0x8f, 184/188 +0x8e, 185/189 +0x8d
                let slot = [0usize, 3, 2, 1][((index - 182) % 4) as usize];
                let Some(gate_idx) = unhandle(h(0), tag::GATE).filter(|&g| g < self.world.gates.len()) else {
                    self.diag(format!("gate flag on bad gate {:#x}", h(0)));
                    return Value::ZERO;
                };
                if index >= 186 {
                    let val = b(1);
                    self.world.gates[gate_idx].flags[slot] = val;
                    self.gate_flag_ops.push((gate_idx, slot, val));
                    Value::ZERO
                } else {
                    Value::from_bool(self.world.gates[gate_idx].flags[slot])
                }
            }
            191 => {
                // SetDoorActivation(on, gate): door+0xac → +0x34 (`FUN_005787f0`).
                match unhandle(h(1), tag::GATE).filter(|&g| g < self.world.gates.len()) {
                    Some(g) => {
                        self.world.gates[g].activation = b(0);
                        self.world_ops.push(WorldOp::Door { gate: g, open: b(0) });
                    }
                    None => self.diag("Door for activation not found".into()),
                }
                Value::ZERO
            }
            192 => Self::actor_handle(self.self_object),
            193 => Value::from_i32(w.entity(h(0)).map_or(0, |e| e.scroll_status)),
            194 => {
                let st = i(1).clamp(0, 3);
                match self.ent(h(0), "SetScrollStatus") {
                    Some(e) if self.world.entities[e].kind == EntityKind::Scroll => {
                        let en = &mut self.world.entities[e];
                        en.scroll_status = st;
                        let scroll = en.slot;
                        self.world_ops.push(WorldOp::ScrollStatus { scroll, status: st as u8 });
                    }
                    Some(_) => self.diag(format!("SetScrollStatus on a non-scroll {:#x}", h(0))),
                    None => {}
                }
                Value::ZERO
            }
            195 => Value::from_i32(self.campaign.get(&i(0)).copied().unwrap_or(0)),
            196 => {
                self.campaign.insert(i(0), i(1));
                Value::ZERO
            }
            197 => Value::from_i32(w.entity(h(0)).and_then(|e| e.custom.get(&i(1)).copied()).unwrap_or(0)),
            198 => {
                self.with_ent(h(0), "SetNPCCustomValue", |e| e.custom.insert(i(1), i(2)));
                Value::ZERO
            }
            202 => {
                self.open_popup(UiEvent::Popup { text: i(0) });
                Value::ZERO
            }
            204 => Value::from_i32(self.inside(h(0)).len() as i32),
            205 => {
                let v = self.inside(h(0));
                Self::actor_handle(usize::try_from(i(1)).ok().and_then(|k| v.get(k).copied()))
            }
            206 => Value::from_i32(i(0) & i(1)),
            207 => Value::from_i32(i(0) | i(1)),
            208 => Value::from_i32(i(0) ^ i(1)),
            209 => {
                let has = unhandle(h(0), tag::ACTOR).is_some_and(|e| {
                    let en = &self.world.entities[e];
                    en.kind.is_pc()
                        && en.present()
                        && !en.dead
                        && !en.tied
                        && en.character_available
                        && self.pc_has_action(e, i(1))
                });
                Value::from_bool(has)
            }
            211 => Self::actor_handle(self.living_pcs().next().or_else(|| self.world.pcs.first().copied())),
            213 => match (w.location_pos_area_layer(h(0)), w.location_pos(h(1))) {
                (Some((p, _, layer)), Some(q)) => {
                    let t = f(2);
                    Value::from_u32(self.world.temp_location((p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t), layer))
                }
                _ => Value::NULL,
            },
            216 => Value::from_i32(w.pcs.len() as i32),
            218 => {
                // AddAsSubordinate(chief, subordinate): the thunk (0x406e20) passes the first pushed
                // NATIVEPARAM as the first argument of `FUN_0057aa70`, which appends its *second*
                // argument to the first one's subordinate list (+0x79c) — scripts' order is right.
                // Both must be NPC humans; the subordinate may not be a chief or subordinate itself.
                let (c, s) = (self.npc_index(h(0), "AddAsSubordinate"), self.npc_index(h(1), "AddAsSubordinate"));
                if let (Some(c), Some(s)) = (c, s) {
                    let w = &self.world;
                    if c == s {
                        self.diag("AddAsSubordinate: a guard cannot be his own subordinate".into());
                    } else if w.entities[c].subordinates.contains(&s) {
                        self.data_diag_once("AddAsSubordinate: ignored duplicate squad membership");
                    } else if !w.entities[s].subordinates.is_empty() || w.entities.iter().any(|e| e.subordinates.contains(&s)) {
                        self.diag("AddAsSubordinate: the subordinate already is a chief or subordinate".into());
                    } else if w.entities.iter().any(|e| e.subordinates.contains(&c)) {
                        self.diag("AddAsSubordinate: the chief is a subordinate".into());
                    } else {
                        self.world.entities[c].subordinates.push(s);
                        self.squad_changes.push((c, Some(s)));
                    }
                }
                Value::ZERO
            }
            219 => {
                if let Some(c) = self.npc_index(h(0), "RemoveAllSubordinates") {
                    self.world.entities[c].subordinates.clear();
                    self.squad_changes.push((c, None));
                }
                Value::ZERO
            }
            222 => Value::from_bool(w.entity(h(0)).is_some_and(|e| !e.blipped)),
            224 => {
                let Some(pos) = w.location_pos(h(0)) else {
                    self.diag(format!("CreateRepulsivePoint: bad location {:#x}", h(0)));
                    return Value::NULL;
                };
                self.repulsors += 1;
                let id = self.repulsors;
                self.repulsive_points.insert(id, RepulsivePoint { pos, radius: f(1), strength: f(2), kind: i(3) });
                Value::from_u32(handle(tag::REPULSOR, id))
            }
            227 => {
                if h(0) != 0 {
                    match unhandle(h(0), tag::REPULSOR) {
                        Some(id) if self.repulsive_points.remove(&id).is_some() => {}
                        _ => self.diag(format!("RemoveRepulsivePoint: bad repulsor {:#x}", h(0))),
                    }
                }
                Value::ZERO
            }
            228 => {
                self.with_ent(h(0), "SetEmoticon", |e| e.emoticon = Some((i(1), i(2))));
                Value::ZERO
            }
            229 => {
                // ConfiscateMoney (`FUN_005729a0`): humans only ((type & 7) == 4), otherwise a script
                // error and nothing happens (Tac03/Tac21 pass BOOM targets). PCs keep their money;
                // an NPC's money (+0x4f0) goes to the purse (`FUN_00450b60(1, n)`) and is zeroed.
                match w.entity(h(0)).map(|e| e.kind) {
                    Some(k) if k.is_pc() => {}
                    Some(k) if k.is_character() => {
                        let e = &mut self.world.entities[unhandle(h(0), tag::ACTOR).unwrap()];
                        let taken = std::mem::take(&mut e.money);
                        self.purse += taken;
                        self.confiscated_purse += taken;
                    }
                    Some(EntityKind::Target) => self.data_diag_once("ConfiscateMoney: ignored BOOM target"),
                    _ => self.diag(format!("Trying to confiscate money from a non-human {:#x}", h(0))),
                }
                Value::ZERO
            }
            230 | 246 => {
                let Some(z) = self.world.sector(h(0)).cloned() else { return Value::ZERO };
                let all = self.living_pcs().all(|p| z.contains(self.world.entities[p].pos));
                Value::from_bool(all)
            }
            231 => {
                let Some(z) = self.world.sector(h(0)).cloned() else { return Value::ZERO };
                let ok = self
                    .world
                    .entities
                    .iter()
                    .filter(|e| e.kind == EntityKind::Soldier && e.present() && z.contains(e.pos))
                    .all(|e| e.hs());
                Value::from_bool(ok)
            }
            232 => {
                if let Some(e) = self.ent(h(0), "AddPCToGang") {
                    if !self.world.pcs.contains(&e) {
                        self.world.pcs.push(e);
                    }
                    // The campaign band gains the member (`FUN_004522e0`).
                    if let Some(p) = self.world.entities[e].profile.as_deref().and_then(crate::campaign::pc_index)
                        && !self.hq.gang_added.contains(&p)
                    {
                        self.hq.gang_added.push(p);
                    }
                }
                Value::ZERO
            }
            233 => {
                // AttachScrollToNPC(npc, scroll|NULL) (`FUN_005785f0` → `FUN_0048ec00`): the NPC carries
                // the scroll; it is dropped where the NPC goes down **[I: the drop]**.
                let scroll = match unhandle(h(1), tag::ACTOR).filter(|_| h(1) != 0) {
                    None => None,
                    Some(s) if w.entities.get(s).is_some_and(|e| e.kind == EntityKind::Scroll) => Some(s),
                    Some(_) => {
                        self.diag(format!("Trying to attach a non-scroll {:#x}", h(1)));
                        return Value::ZERO;
                    }
                };
                if let Some(e) = self.npc_index(h(0), "AttachScrollToNPC") {
                    for en in &mut self.world.entities {
                        if scroll.is_some() && en.carried_scroll == scroll {
                            en.carried_scroll = None;
                        }
                    }
                    self.world.entities[e].carried_scroll = scroll;
                }
                Value::ZERO
            }
            235 => match self.ent(h(0), "IsBonusItemPickedUp") {
                Some(e) if self.world.entities[e].kind == EntityKind::Bonus => {
                    Value::from_bool(self.picked_up_bonuses.contains(&e))
                }
                Some(_) => {
                    self.diag(format!("IsBonusItemPickedUp on a non-bonus {:#x}", h(0)));
                    Value::ZERO
                }
                None => Value::ZERO,
            },
            236 => Value::from_i32(self.ransom),
            237 => {
                self.ransom = i(0);
                Value::ZERO
            }
            239 => {
                // `Debrief()` (`0x57b160` → `0x5a1c30` → `0x53a000`): opens the Sherwood production
                // report dialog (`Production_Rapport_800001a2` IsTaken) **[bin]**.
                self.debrief_requested = true;
                self.production_report_requested = true;
                Value::ZERO
            }
            240 => Value::from_bool(w.entity(h(0)).is_some_and(|e| e.active && !e.removed)),
            244 => {
                if let Some(pi) = unhandle(h(0), tag::PATCH).filter(|&p| p < self.world.patches.len()) {
                    self.world.patches[pi].anim_active = b(1);
                    self.world_ops.push(WorldOp::PatchAnim { patch: pi, active: b(1) });
                }
                Value::ZERO
            }
            254 => {
                if let Some(pi) = unhandle(h(0), tag::PATCH).filter(|&p| p < self.world.patches.len()) {
                    self.world.patches[pi].flag_c = b(1);
                    self.world_ops.push(WorldOp::PatchFlagC { patch: pi, value: b(1) });
                }
                Value::ZERO
            }
            245 => Value::from_i32(self.living_pcs().count() as i32),
            248 => {
                let sel = unhandle(h(0), tag::ACTOR)
                    .and_then(|e| self.world.pcs.iter().position(|&x| x == e))
                    .is_some_and(|k| {
                        (self.selected & (1i32 << k.min(30))) != 0 && self.world.entities[self.world.pcs[k]].present()
                    });
                Value::from_bool(sel)
            }
            249 => {
                let n = self
                    .world
                    .pcs
                    .iter()
                    .enumerate()
                    .filter(|&(k, &e)| (self.selected & (1i32 << k.min(30))) != 0 && self.world.entities[e].present())
                    .count();
                Value::from_i32(n as i32)
            }
            251 => {
                self.sound_events.push(SoundEvent::Jingle(6));
                Value::ZERO
            }
            252 => {
                self.with_ent(h(0), "MakePCCrouched", |e| e.posture = 2);
                Value::ZERO
            }
            259 => Value::from_i32(w.entity(h(0)).map_or(0, |e| e.action_state)),
            260 => {
                self.with_ent(h(0), "SetActionState", |e| e.action_state = i(1));
                Value::ZERO
            }
            // Stubs: neutral defaults.
            _ => Value::ZERO,
        }
    }

    fn indexed(&mut self, t: u32, idx: i32, len: usize, what: &str) -> Value {
        if idx == -1 {
            return Value::NULL;
        }
        if idx < 0 || idx as usize >= len {
            self.diag(format!("{what}({idx}) out of range ({len})"));
            return Value::NULL;
        }
        Value::from_u32(handle(t, idx as usize))
    }

    /// Entity index of an NPC human (civilian or soldier; `(type & 0xf) == 4`), else a diagnostic.
    fn npc_index(&mut self, h: u32, what: &str) -> Option<usize> {
        let e = self.ent(h, what)?;
        if self.world.entities[e].kind.is_npc() {
            Some(e)
        } else {
            self.diag(format!("{what}: not an NPC human {h:#x}"));
            None
        }
    }

    /// Entity index of a soldier (`(type & 0x1f) == 0x14`), else a diagnostic.
    fn soldier_index(&mut self, h: u32, what: &str) -> Option<usize> {
        let e = self.ent(h, what)?;
        if self.world.entities[e].kind == EntityKind::Soldier {
            Some(e)
        } else {
            self.diag(format!("{what}: not a soldier {h:#x}"));
            None
        }
    }

    fn set_patch(&mut self, h: u32, on: bool) -> Value {
        match unhandle(h, tag::PATCH).filter(|&p| p < self.world.patches.len()) {
            Some(pi) => {
                // `ActivatePatch` (`0x570e30 -> 0x550150`): on if off; an active patch toggles
                // off only when repeatable (`flags[0] != 0`), else the call is ignored.
                // `DeactivatePatch` (`0x570e50 -> 0x550220`) always switches it off.
                // `IsPatchActive` (`patch+0`) only changes once an `a1` patch's group 149 has
                // played (`FUN_004aa2f0` → `FUN_00550070`); the scene's `PatchSystem` runs the
                // call and the mirror is re-synced from it every tick.
                let repeatable = self.world.patch_repeatable.get(pi).copied().unwrap_or(false);
                let animates = self.world.patch_animates.get(pi).copied().unwrap_or(false);
                let p = &mut self.world.patches[pi];
                if !on {
                    p.active = false;
                } else if !animates {
                    p.active = crate::world::patches::activate_result(p.active, repeatable);
                }
                self.world_ops.push(WorldOp::Patch { patch: pi, active: on });
                Value::ONE
            }
            None => {
                self.diag(format!("patch {h:#x}"));
                Value::ZERO
            }
        }
    }

    /// Records a typed handle argument that does not name an object of that kind.
    fn check_kind(&mut self, index: u16, a: NativeArg) {
        let NativeArg::Handle(k, h) = a else { return };
        if h == 0 {
            return;
        }
        let w = &self.world;
        let ok = match k {
            ArgKind::Pc => w.entity(h).is_some_and(|e| e.kind.is_pc()),
            ArgKind::Npc => w.entity(h).is_some_and(|e| e.kind.is_npc()),
            ArgKind::Soldier => w.entity(h).is_some_and(|e| e.kind == EntityKind::Soldier),
            ArgKind::Human => w.entity(h).is_some_and(|e| e.kind.is_character()),
            ArgKind::Scroll => w.entity(h).is_some_and(|e| e.kind == EntityKind::Scroll),
            ArgKind::Target => w.entity(h).is_some_and(|e| e.kind == EntityKind::Target),
            ArgKind::Anim => w.entity(h).is_some_and(|e| matches!(e.kind, EntityKind::Element | EntityKind::Patch)),
            ArgKind::Actor | ArgKind::Object => w.entity(h).is_some(),
            ArgKind::Zone => w.sector(h).is_some(),
            ArgKind::Location => w.location_pos(h).is_some(),
            ArgKind::Gate => unhandle(h, tag::GATE).is_some(),
            ArgKind::Patch => unhandle(h, tag::PATCH).is_some(),
            ArgKind::Path => unhandle(h, tag::PATH).is_some(),
            _ => true,
        };
        if !ok {
            let got = match w.entity(h) {
                Some(e) => format!("{:?}", e.kind),
                None => format!("{h:#x}"),
            };
            if self.kind_mismatches.len() < 1000 {
                self.kind_mismatches.push((index, k, got));
            }
        }
    }

    /// Show a popup / dialog; returns its serial (it stays open until [`Self::close_popup`]).
    pub fn open_popup(&mut self, ev: UiEvent) -> u64 {
        let text = match ev {
            UiEvent::Popup { text } | UiEvent::Dialog { text } => text,
            _ => -1,
        };
        self.popup_serial += 1;
        self.popups.push_back((self.popup_serial, text));
        self.ui_events.push(ev);
        self.popup_serial
    }

    /// Close the popup on screen (player click or auto-close).
    pub fn close_popup(&mut self) -> Option<i32> {
        self.popups.pop_front().map(|p| p.1)
    }

    /// Start a camera move (speed px/tick) or jump (`None`).
    pub fn camera_to(&mut self, p: (f32, f32), speed: Option<f32>) {
        match speed {
            Some(s) if self.camera.pos.is_some() => self.camera.moving = Some((p, s)),
            _ => {
                self.camera.pos = Some(p);
                self.camera.moving = None;
                self.camera.jumps += 1;
            }
        }
        self.camera.lock = None;
    }

    /// Records a `Record*` call that arrived outside a sequence (Game.exe: script error, dropped).
    fn unsequenced(&mut self, action: &RecordedAction) {
        self.diag(format!("Record* outside a sequence (dropped, as Game.exe): {action:?}"));
    }
}

/// `GetPCType` (#256, `FUN_0057ba60`) from the PC's profile name: RobinHood / RobinTown 0,
/// LittleJohn 1, Friar Tuck 2, Stuteley 3, WillScarlet 4, LadyMarian 5, MerryManA/B/C 6/7/8; -1 unknown.
pub fn pc_type(profile: &str) -> i32 {
    let p = profile.to_ascii_lowercase().replace(' ', "");
    const NAMES: [(&str, i32); 10] = [
        ("robinhood", 0),
        ("robintown", 0),
        ("littlejohn", 1),
        ("friartuck", 2),
        ("stuteley", 3),
        ("willscarlet", 4),
        ("ladymarian", 5),
        ("merrymana", 6),
        ("merrymanb", 7),
        ("merrymanc", 8),
    ];
    NAMES.iter().find(|(n, _)| p.starts_with(n)).map_or(-1, |&(_, t)| t)
}

/// Camera scroll speed of #18 / `RecordScrollCameraTo` in px per tick **[I]** (Game.exe passes 2.0).
pub const SCROLL_SPEED: f32 = 20.0;
/// px per tick for one unit of the #19 / `RecordMoveCameraTo` speed argument **[I]**.
pub const CAMERA_SPEED_UNIT: f32 = 10.0;

/// Walk / run speed in px per tick (frame `extra` of anims 6 and 10).
pub const WALK_SPEED: f32 = 4.0;
pub const RUN_SPEED: f32 = 7.0;

impl Movement {
    pub fn new(target: (f32, f32), style: i32, arrival: super::world::Arrival) -> Movement {
        let run = style == 1;
        Movement {
            target,
            near: 0.0,
            speed: if run { RUN_SPEED } else { WALK_SPEED },
            anim: if run { crate::anim::ids::RUN } else { crate::anim::ids::WALK },
            arrival,
            delegated: false,
        }
    }
}

impl NativeHost for EngineHost {
    fn call(&mut self, index: u16, args: &[NativeArg]) -> Result<Value, HostError> {
        native_sig(index).ok_or_else(|| HostError::new(format!("unknown native #{index}")))?;
        *self.calls.entry(index).or_default() += 1;
        if !is_real(index) {
            *self.stub_calls.entry(index).or_default() += 1;
            if self.logged_stubs.insert(index) {
                let name = native_sig(index).map_or("?", |s| s.name);
                self.diag(format!("stub native #{index} ({name}) called"));
            }
        }
        for a in args {
            self.check_kind(index, *a);
        }
        Ok(self.dispatch(index, args))
    }

    fn submit_sequence(&mut self, sequence: Sequence) -> Result<(), HostError> {
        if sequence.is_empty() {
            self.diag("launching an empty sequence".into());
        } else {
            self.new_sequences.push(sequence);
        }
        Ok(())
    }

    fn on_unsequenced_record(&mut self, action: RecordedAction) -> Result<(), HostError> {
        self.unsequenced(&action);
        Ok(())
    }

    fn enter_handler(&mut self, class_name: &str, _object_id: Option<u32>, handler_name: &str) {
        self.current_handler = format!("{class_name}.{handler_name}");
        self.self_object = self.world.entity_by_name(class_name);
    }
}

impl EngineHost {
    /// Record `slots` and `skills` from `profile.cpf` for PC entity `entity`.
    pub fn set_pc_table(&mut self, entity: usize, slots: [u32; 3], skills: [u32; 4]) {
        self.pc_tables.insert(entity, (slots, skills));
    }

    pub fn has_pc_table(&self, entity: usize) -> bool {
        self.pc_tables.contains_key(&entity)
    }

    /// True when PC entity `entity` has item/skill `action + 1` and it is not disabled.
    pub fn pc_has_action(&self, entity: usize, action: i32) -> bool {
        if !(0..=0x1d).contains(&action) {
            return false;
        }
        if self.disabled_actions.get(&entity).is_some_and(|s| s.contains(&action)) {
            return false;
        }
        let want = (action + 1) as u32;
        self.pc_tables
            .get(&entity)
            .is_some_and(|(slots, skills)| slots.contains(&want) || skills.contains(&want))
    }

    /// Some PC of the PC list has action `action` and passes `test` (#210 / #253 / #255). None of
    /// the three looks at `CharacterAvailable` (#38): H10 makes every PC but Robin unavailable
    /// when the duel starts and then tests #253 25/26 (review B2) [bin].
    fn any_pc_has_action(&self, action: i32, test: PcTest) -> bool {
        self.world.pcs.iter().any(|&e| {
            let en = &self.world.entities[e];
            let ok = match test {
                PcTest::Any => true,
                PcTest::NotOut => en.active && !en.removed && !en.dead,
                PcTest::Alive => en.active && !en.removed && !en.dead,
            };
            ok && self.pc_has_action(e, action)
        })
    }

    /// `SetAIState(npc, state)` (#125, `FUN_00575c80`) [bin]: humans only (type `& 0xf == 4`:
    /// soldiers and civilians); state 1 (calm / back to duty), 3 (seek around, soldiers only),
    /// 5 (flee) and 7 (`DEFAULT` + `SCRIPT-DRIVEN`) are accepted, 0 / 2 / 4 / 6 and anything else
    /// are script errors returning 0. The AI applies the request after the handler
    /// (`ai_state_writes`); `GetAIState` reads the resulting main state at once (7 → 1, 5 → 6).
    fn set_ai_state(&mut self, h: u32, state: i32) -> bool {
        let Some(e) = self.ent(h, "SetAIState") else { return false };
        let kind = self.world.entities[e].kind;
        let main = match state {
            1 | 7 if matches!(kind, EntityKind::Soldier | EntityKind::Civilian) => 1,
            3 if kind == EntityKind::Soldier => 3,
            5 if matches!(kind, EntityKind::Soldier | EntityKind::Civilian) => 6,
            _ => {
                self.diag(format!("SetAIState({h:#x}, {state}): illegal state for {kind:?}"));
                return false;
            }
        };
        self.world.entities[e].ai_state = main;
        self.ai_state_writes.push((e, state));
        true
    }

    pub fn set_action_available(&mut self, entity: usize, action: i32, available: bool) {
        if available {
            if let Some(s) = self.disabled_actions.get_mut(&entity) {
                s.remove(&action);
                if s.is_empty() {
                    self.disabled_actions.remove(&entity);
                }
            }
        } else {
            self.disabled_actions.entry(entity).or_default().insert(action);
        }
    }

    pub fn selected_mask(&self) -> i32 {
        self.selected
    }

    pub fn set_selected_mask(&mut self, mask: i32) {
        self.selected = mask;
    }

    pub fn set_armed_mask(&mut self, mask: i32) {
        self.armed_pcs = mask;
    }

    pub fn repulsive_points(&self) -> &BTreeMap<usize, RepulsivePoint> {
        &self.repulsive_points
    }

    pub fn mark_bonus_picked_up(&mut self, entity: usize) {
        self.picked_up_bonuses.insert(entity);
    }

    pub fn is_bonus_picked_up(&self, entity: usize) -> bool {
        self.picked_up_bonuses.contains(&entity)
    }

    /// Current action id of `entity` (`GetCurrentAction` #101; `None` = no element).
    pub fn current_action(&self, entity: usize) -> Option<i32> {
        self.current_actions.get(&entity).copied()
    }

    pub fn set_current_action(&mut self, entity: usize, action: i32) {
        if action == 0 {
            self.current_actions.remove(&entity);
        } else {
            self.current_actions.insert(entity, action);
        }
    }

    pub fn replace_anim(&mut self, entity: usize, from: u16, to: u16) {
        self.anim_replacements.insert((entity, from), to);
    }

    pub fn restore_anim(&mut self, entity: usize, from: u16) {
        self.anim_replacements.remove(&(entity, from));
    }

    pub fn resolve_anim(&self, entity: usize, id: u16) -> u16 {
        self.anim_replacements.get(&(entity, id)).copied().unwrap_or(id)
    }

    pub fn take_corpse(&mut self, carrier: usize, corpse: usize) {
        self.carried_corpses.insert(carrier, corpse);
    }

    pub fn leave_corpse(&mut self, carrier: usize) -> Option<usize> {
        self.carried_corpses.remove(&carrier)
    }

    pub fn carried_corpses(&self) -> &BTreeMap<usize, usize> {
        &self.carried_corpses
    }

    pub fn set_map_displayed(&mut self, show: i32) {
        self.map_displayed = Some(show);
    }

    pub fn map_displayed(&self) -> Option<i32> {
        self.map_displayed
    }

    pub fn take_map_displayed(&mut self) -> Option<i32> {
        self.map_displayed.take()
    }

    pub fn log_unknown_record_action(&mut self, action: i32) {
        if self.logged_record_actions.insert(action) {
            self.diag(format!("RecordAction: unmodelled script action {action}"));
        }
    }

    /// Drain pending `#186..#189 SetGateFlag8c..8f` updates for `ScriptRuntime::apply_world_ops`.
    pub fn take_gate_flag_ops(&mut self) -> Vec<(usize, usize, bool)> {
        std::mem::take(&mut self.gate_flag_ops)
    }

    /// Drain pending `#247 TransformHandleTargetToTakeTarget` target slot toggles for
    /// `ScriptRuntime::apply_world_ops`.
    pub fn take_target_take_ops(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.target_take_ops)
    }

    /// Anim/patch entity indices linked to a `BOOM` target via `#263 LinkTargetToPatch`.
    pub fn linked_target_patches(&self, target_entity: usize) -> &[usize] {
        self.linked_target_patches
            .get(&target_entity)
            .map_or(&[], Vec::as_slice)
    }

    pub fn serialize_private_state(&self, w: &mut crate::save::codec::BinWriter) {
        w.u64(self.popup_serial);
        w.u32(self.rng);
        w.usize(self.repulsors);
        w.i32(self.selected);
        w.hash_map_sorted(&self.beam_me, |w, &k| w.i32(k), |w, &v| w.u32(v));
        w.btree_map(&self.repulsive_points, |w, &k| w.usize(k), |w, rp| {
            w.f32_pair(rp.pos);
            w.f32(rp.radius);
            w.f32(rp.strength);
            w.i32(rp.kind);
        });
        w.btree_set(&self.picked_up_bonuses, |w, &e| w.usize(e));
        w.btree_map(&self.pc_tables, |w, &k| w.usize(k), |w, &(slots, skills)| {
            for s in slots { w.u32(s); }
            for sk in skills { w.u32(sk); }
        });
        w.btree_map(&self.disabled_actions, |w, &k| w.usize(k), |w, set| {
            w.btree_set(set, |w, &a| w.i32(a));
        });
        w.i32(self.armed_pcs);
        w.btree_map(&self.current_actions, |w, &k| w.usize(k), |w, &v| w.i32(v));
        w.btree_map(&self.anim_replacements, |w, &(e, f)| { w.usize(e); w.u16(f); }, |w, &t| w.u16(t));
        w.btree_map(&self.carried_corpses, |w, &c| w.usize(c), |w, &b| w.usize(b));
        w.opt(self.map_displayed.as_ref(), |w, &m| w.i32(m));
        w.vec(&self.gate_flag_ops, |w, &(g, s, v)| {
            w.usize(g);
            w.usize(s);
            w.bool(v);
        });
        w.vec(&self.target_take_ops, |w, &t| w.usize(t));
        w.btree_map(&self.linked_target_patches, |w, &k| w.usize(k), |w, v| w.vec(v, |w, &x| w.usize(x)));
    }

    pub fn restore_private_state(&mut self, r: &mut crate::save::codec::BinReader<'_>) -> anyhow::Result<()> {
        self.popup_serial = r.u64()?;
        self.rng = r.u32()?;
        self.repulsors = r.usize()?;
        self.selected = r.i32()?;
        self.beam_me = r.hash_map(|r| r.i32(), |r| r.u32())?;
        self.repulsive_points = r.btree_map(|r| r.usize(), |r| {
            Ok(RepulsivePoint {
                pos: r.f32_pair()?,
                radius: r.f32()?,
                strength: r.f32()?,
                kind: r.i32()?,
            })
        })?;
        self.picked_up_bonuses = r.btree_set(|r| r.usize())?;
        self.pc_tables = r.btree_map(|r| r.usize(), |r| {
            Ok(([r.u32()?, r.u32()?, r.u32()?], [r.u32()?, r.u32()?, r.u32()?, r.u32()?]))
        })?;
        self.disabled_actions = r.btree_map(|r| r.usize(), |r| r.btree_set(|r| r.i32()))?;
        self.armed_pcs = r.i32()?;
        self.current_actions = r.btree_map(|r| r.usize(), |r| r.i32())?;
        self.anim_replacements = r.btree_map(|r| Ok((r.usize()?, r.u16()?)), |r| r.u16())?;
        self.carried_corpses = r.btree_map(|r| r.usize(), |r| r.usize())?;
        self.map_displayed = r.opt(|r| r.i32())?;
        self.gate_flag_ops = r.vec(|r| Ok((r.usize()?, r.usize()?, r.bool()?)))?;
        self.target_take_ops = r.vec(|r| r.usize())?;
        self.linked_target_patches = r.btree_map(|r| r.usize(), |r| r.vec(|r| r.usize()))?;
        Ok(())
    }
}
