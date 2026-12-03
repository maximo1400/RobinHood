//! Native host dispatch trait and the tracing default implementation (`TraceHost`).

use core::fmt;
use std::collections::HashMap;

use crate::error::HostError;
use crate::natives_table::{ReturnKind, ThunkReturn, native_sig};
use crate::sequence::{RecordedAction, Sequence};
use crate::value::{NativeArg, Value};

/// Host callback interface implemented by the game engine (or [`TraceHost`] for headless runs).
pub trait NativeHost {
    /// Dispatches native `index` (0..265) with its typed argument slice.
    fn call(&mut self, index: u16, args: &[NativeArg]) -> Result<Value, HostError>;

    /// Receives a completed [`Sequence`] when `EndSequence` (#31) runs.
    fn submit_sequence(&mut self, _sequence: Sequence) -> Result<(), HostError> {
        Ok(())
    }

    /// Receives a [`RecordedAction`] if a `Record*` native is called with no active sequence.
    fn on_unsequenced_record(&mut self, _action: RecordedAction) -> Result<(), HostError> {
        Ok(())
    }

    /// Notifies the host when execution enters a top-level script handler.
    fn enter_handler(&mut self, _class_name: &str, _object_id: Option<u32>, _handler_name: &str) {}
}

/// One logged native call recorded by [`TraceHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct TraceEntry {
    pub class_name: String,
    pub handler_name: String,
    pub index: u16,
    pub name: &'static str,
    pub args: Vec<NativeArg>,
    pub ret: Value,
}

impl fmt::Display for TraceEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}.{}] #{:03} {}(", self.class_name, self.handler_name, self.index, self.name)?;
        for (i, arg) in self.args.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{arg}")?;
        }
        write!(f, ")")?;
        if let Some(sig) = native_sig(self.index) {
            match sig.returns {
                ReturnKind::Void => {}
                ReturnKind::Kind(k) => {
                    let formatted = NativeArg::from_raw(k, self.ret.as_u32());
                    write!(f, " -> {formatted}")?;
                }
            }
        }
        Ok(())
    }
}

/// Synthetic handle tag encoding for [`TraceHost`].
const TAG_ACTOR: u32 = 0x01;
const TAG_GATE: u32 = 0x02;
const TAG_PATCH: u32 = 0x03;
const TAG_LOCATION: u32 = 0x04;
const TAG_SOUND: u32 = 0x05;
const TAG_BUILDING: u32 = 0x06;
const TAG_PATH: u32 = 0x07;
const TAG_REPULSOR: u32 = 0x08;
const TAG_TEMP_LOCATION: u32 = 0x09;

const SUB_PC: u32 = 0x0010_0000;
const SUB_SPECIAL: u32 = 0x0020_0000;
const SUB_GANG: u32 = 0x0030_0000;
const SUB_TEAM: u32 = 0x0040_0000;

fn make_handle(tag: u32, sub: u32, index: i32) -> u32 {
    if index < 0 {
        0
    } else {
        (tag << 24) | sub | ((index as u32) & 0x0000_ffff)
    }
}

fn decode_index(handle: u32, expected_tag: u32) -> i32 {
    if handle == 0 || (handle >> 24) != expected_tag || (handle & 0x00ff_0000) != 0 {
        -1
    } else {
        (handle & 0x0000_ffff) as i32
    }
}

/// Default [`NativeHost`] that records every native call and maintains minimal stateful defaults.
#[derive(Debug, Clone)]
pub struct TraceHost {
    pub log: Vec<TraceEntry>,
    pub sequences: Vec<Sequence>,
    pub unsequenced_records: Vec<RecordedAction>,
    pub script_globals: Vec<i32>,
    pub campaign_values: HashMap<i32, i32>,
    pub npc_custom_values: HashMap<(u32, i32), i32>,
    pub actor_properties: HashMap<(u32, i32), i32>,
    pub scroll_status: HashMap<u32, i32>,
    pub gate_flags: HashMap<(u32, u8), bool>,
    pub active_actors: HashMap<u32, bool>,
    pub invisible_actors: HashMap<u32, bool>,
    pub unblipped_actors: HashMap<u32, bool>,
    pub active_anims: HashMap<u32, bool>,
    pub active_patches: HashMap<u32, bool>,
    pub blazons: HashMap<i32, bool>,
    pub objectives: HashMap<i32, bool>,
    pub postures: HashMap<u32, i32>,
    pub directions: HashMap<u32, i32>,
    pub alert_states: HashMap<u32, i32>,
    pub ai_states: HashMap<u32, i32>,
    pub action_states: HashMap<u32, i32>,
    pub beam_me_locations: HashMap<i32, u32>,
    pub ransom_money: i32,
    pub mission_end_state: i32,
    pub num_actors: i32,
    pub num_pcs: i32,
    pub num_gang_members: i32,
    pub num_selected_pcs: i32,
    current_class: String,
    current_object_id: Option<u32>,
    current_handler: String,
    seq_level: i32,
    next_temp_id: i32,
    next_repulsor_id: i32,
}

impl Default for TraceHost {
    fn default() -> Self {
        Self {
            log: Vec::new(),
            sequences: Vec::new(),
            unsequenced_records: Vec::new(),
            script_globals: Vec::new(),
            campaign_values: HashMap::new(),
            npc_custom_values: HashMap::new(),
            actor_properties: HashMap::new(),
            scroll_status: HashMap::new(),
            gate_flags: HashMap::new(),
            active_actors: HashMap::new(),
            invisible_actors: HashMap::new(),
            unblipped_actors: HashMap::new(),
            active_anims: HashMap::new(),
            active_patches: HashMap::new(),
            blazons: HashMap::new(),
            objectives: HashMap::new(),
            postures: HashMap::new(),
            directions: HashMap::new(),
            alert_states: HashMap::new(),
            ai_states: HashMap::new(),
            action_states: HashMap::new(),
            beam_me_locations: HashMap::new(),
            ransom_money: 0,
            mission_end_state: 0,
            num_actors: 0,
            num_pcs: 1,
            num_gang_members: 1,
            num_selected_pcs: 1,
            current_class: String::new(),
            current_object_id: None,
            current_handler: String::new(),
            seq_level: 0,
            next_temp_id: 1,
            next_repulsor_id: 1,
        }
    }
}

impl TraceHost {
    pub fn new() -> Self {
        Self::default()
    }

    fn dispatch(&mut self, index: u16, args: &[NativeArg]) -> Value {
        let a0 = |i: usize| args.get(i).copied();
        match index {
            // Script globals
            0 | 1 => {
                let id = a0(0).map_or(0, |a| a.as_i32());
                let val = a0(1).map_or(0, |a| a.as_i32());
                if id >= 0 {
                    let uid = id as usize;
                    if uid >= self.script_globals.len() {
                        self.script_globals.resize(uid + 1, 0);
                    }
                    self.script_globals[uid] = val;
                }
                Value::ZERO
            }
            2 => {
                let id = a0(0).map_or(0, |a| a.as_i32());
                let val = if id >= 0 {
                    self.script_globals.get(id as usize).copied().unwrap_or(0)
                } else {
                    0
                };
                Value::from_i32(val)
            }

            // Level handle lookups
            3 => Value::from_u32(make_handle(TAG_ACTOR, 0, a0(0).map_or(-1, |a| a.as_i32()))),
            4 => Value::from_u32(make_handle(TAG_GATE, 0, a0(0).map_or(-1, |a| a.as_i32()))),
            5 => Value::from_u32(make_handle(TAG_PATCH, 0, a0(0).map_or(-1, |a| a.as_i32()))),
            6 => Value::from_u32(make_handle(TAG_LOCATION, 0, a0(0).map_or(-1, |a| a.as_i32()))),
            7 => Value::from_u32(make_handle(TAG_SOUND, 0, a0(0).map_or(-1, |a| a.as_i32()))),
            8 => Value::from_u32(make_handle(TAG_BUILDING, 0, a0(0).map_or(-1, |a| a.as_i32()))),
            9 => Value::from_u32(make_handle(TAG_PATH, 0, a0(0).map_or(-1, |a| a.as_i32()))),

            // Reverse handle lookups
            10 => Value::from_i32(decode_index(a0(0).map_or(0, |a| a.as_handle()), TAG_ACTOR)),
            11 => Value::from_i32(decode_index(a0(0).map_or(0, |a| a.as_handle()), TAG_GATE)),
            12 => Value::from_i32(decode_index(a0(0).map_or(0, |a| a.as_handle()), TAG_PATCH)),
            13 => Value::from_i32(decode_index(a0(0).map_or(0, |a| a.as_handle()), TAG_LOCATION)),
            14 => Value::from_i32(decode_index(a0(0).map_or(0, |a| a.as_handle()), TAG_SOUND)),
            15 => Value::from_i32(decode_index(a0(0).map_or(0, |a| a.as_handle()), TAG_BUILDING)),
            16 => Value::from_i32(decode_index(a0(0).map_or(0, |a| a.as_handle()), TAG_PATH)),

            // Camera / UI / Objectives / Mission state
            18..=22 => Value::ONE,
            26 => {
                if let Some(id) = a0(0).map(|a| a.as_i32()) {
                    self.objectives.entry(id).or_insert(false);
                }
                Value::ZERO
            }
            27 => {
                if let Some(id) = a0(0).map(|a| a.as_i32()) {
                    self.objectives.insert(id, true);
                }
                Value::ZERO
            }
            28 => {
                self.mission_end_state = a0(0).map_or(0, |a| a.as_i32());
                Value::ZERO
            }

            // Sequences
            30 => {
                self.seq_level = 0;
                Value::ONE
            }
            31 => Value::ONE,
            32 => {
                self.seq_level += 1;
                Value::from_i32(self.seq_level)
            }
            33..=57 | 59..=66 | 69..=71 | 212 | 243 => Value::ONE,
            58 => Value::ZERO,

            // Context / actor queries
            74 => Value::from_u32(self.current_object_id.unwrap_or_else(|| make_handle(TAG_ACTOR, SUB_PC, 0))),
            75 => Value::from_i32(self.num_actors),
            79 => {
                let h = a0(0).map_or(0, |a| a.as_handle());
                Value::from_bool((h >> 24) == TAG_ACTOR && (h & 0x00ff_0000) == SUB_PC)
            }
            80..=82 => {
                let h = a0(0).map_or(0, |a| a.as_handle());
                Value::from_bool((h >> 24) == TAG_ACTOR && (h & 0x00ff_0000) == 0)
            }
            85 => Value::from_bool(a0(0).is_none_or(|a| a.as_handle() == 0)),
            86 => Value::from_bool(a0(0).map_or(0, |a| a.raw_u32()) == a0(1).map_or(0, |a| a.raw_u32())),

            // Posture / direction / temp location
            91 => Value::from_i32(self.postures.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(0)),
            92 => {
                if let (Some(h), Some(p)) = (a0(0), a0(1)) {
                    self.postures.insert(h.as_handle(), p.as_i32());
                }
                Value::ZERO
            }
            93 => Value::from_i32(self.directions.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(0)),
            94 => {
                if let (Some(h), Some(d)) = (a0(0), a0(1)) {
                    self.directions.insert(h.as_handle(), d.as_i32());
                }
                Value::ONE
            }
            95 | 213 => {
                let id = self.next_temp_id;
                self.next_temp_id += 1;
                Value::from_u32(make_handle(TAG_TEMP_LOCATION, 0, id))
            }
            96 => Value::ONE,
            99 => {
                if let Some(h) = a0(0) {
                    self.unblipped_actors.insert(h.as_handle(), true);
                }
                Value::ONE
            }

            // Null handles
            111 | 159 => Value::NULL,

            // Activation / properties
            113 => {
                if let Some(h) = a0(0) {
                    self.active_actors.insert(h.as_handle(), false);
                }
                Value::ONE
            }
            114 => {
                if let Some(h) = a0(0) {
                    self.active_actors.insert(h.as_handle(), true);
                }
                Value::ONE
            }
            115 | 116 => Value::ONE,
            117 => {
                if let (Some(h), Some(p), Some(v)) = (a0(0), a0(1), a0(2)) {
                    self.actor_properties.insert((h.as_handle(), p.as_i32()), v.as_i32());
                }
                Value::ONE
            }
            118 => {
                let v = match (a0(0), a0(1)) {
                    (Some(h), Some(p)) => {
                        self.actor_properties.get(&(h.as_handle(), p.as_i32())).copied().unwrap_or(0)
                    }
                    _ => 0,
                };
                Value::from_i32(v)
            }

            // Alert / AI states
            123 => {
                if let (Some(h), Some(v)) = (a0(0), a0(1)) {
                    self.alert_states.insert(h.as_handle(), v.as_i32());
                }
                Value::ONE
            }
            124 => Value::from_i32(self.alert_states.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(0)),
            125 => {
                if let (Some(h), Some(v)) = (a0(0), a0(1)) {
                    self.ai_states.insert(h.as_handle(), v.as_i32());
                }
                Value::ONE
            }
            126 => Value::from_i32(self.ai_states.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(0)),

            // Animations & patches
            142 => Value::from_bool(self.active_anims.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(false)),
            143 => {
                if let (Some(h), Some(v)) = (a0(0), a0(1)) {
                    self.active_anims.insert(h.as_handle(), v.as_bool());
                }
                Value::ONE
            }
            144 => Value::from_bool(self.active_patches.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(false)),
            145 => {
                if let Some(h) = a0(0) {
                    self.active_patches.insert(h.as_handle(), true);
                }
                Value::ONE
            }
            146 => {
                if let Some(h) = a0(0) {
                    self.active_patches.insert(h.as_handle(), false);
                }
                Value::ONE
            }

            // Sounds & sectors
            147..=154 => Value::ONE,
            161 => Value::ZERO, // deterministic Random -> 0
            163 => Value::from_i32(self.num_gang_members),
            164 => Value::from_u32(make_handle(TAG_ACTOR, SUB_GANG, a0(0).map_or(-1, |a| a.as_i32()))),
            168 => Value::from_u32(make_handle(TAG_ACTOR, SUB_TEAM, a0(0).map_or(-1, |a| a.as_i32()))),

            // BeamMe
            175 => {
                if let (Some(idx), Some(loc)) = (a0(0), a0(1)) {
                    self.beam_me_locations.insert(idx.as_i32(), loc.as_handle());
                }
                Value::ZERO
            }
            201 => Value::from_u32(
                self.beam_me_locations.get(&a0(0).map_or(0, |a| a.as_i32())).copied().unwrap_or(0),
            ),

            // Blazons / Invisibility
            178 => {
                if let Some(b) = a0(0) {
                    self.blazons.insert(b.as_i32(), true);
                }
                Value::ZERO
            }
            179 => {
                if let Some(b) = a0(0) {
                    self.blazons.insert(b.as_i32(), false);
                }
                Value::ZERO
            }
            180 => {
                if let (Some(h), Some(v)) = (a0(0), a0(1)) {
                    self.invisible_actors.insert(h.as_handle(), v.as_bool());
                }
                Value::ZERO
            }
            181 => Value::from_bool(self.invisible_actors.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(false)),

            // Gate flags
            182..=185 => {
                let flag = (index - 182) as u8;
                let v = self.gate_flags.get(&(a0(0).map_or(0, |a| a.as_handle()), flag)).copied().unwrap_or(false);
                Value::from_bool(v)
            }
            186..=189 => {
                let flag = (index - 186) as u8;
                if let (Some(h), Some(v)) = (a0(0), a0(1)) {
                    self.gate_flags.insert((h.as_handle(), flag), v.as_bool());
                }
                Value::ZERO
            }

            // Self object & scrolls
            192 => Value::from_u32(self.current_object_id.unwrap_or_else(|| make_handle(TAG_ACTOR, 0, 0))),
            193 => Value::from_i32(self.scroll_status.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(0)),
            194 => {
                if let (Some(h), Some(v)) = (a0(0), a0(1)) {
                    self.scroll_status.insert(h.as_handle(), v.as_i32());
                }
                Value::ZERO
            }

            // Campaign & NPC custom values
            195 => Value::from_i32(self.campaign_values.get(&a0(0).map_or(0, |a| a.as_i32())).copied().unwrap_or(0)),
            196 => {
                if let (Some(k), Some(v)) = (a0(0), a0(1)) {
                    self.campaign_values.insert(k.as_i32(), v.as_i32());
                }
                Value::ZERO
            }
            197 => {
                let v = match (a0(0), a0(1)) {
                    (Some(h), Some(s)) => {
                        self.npc_custom_values.get(&(h.as_handle(), s.as_i32())).copied().unwrap_or(0)
                    }
                    _ => 0,
                };
                Value::from_i32(v)
            }
            198 => {
                if let (Some(h), Some(s), Some(v)) = (a0(0), a0(1), a0(2)) {
                    self.npc_custom_values.insert((h.as_handle(), s.as_i32()), v.as_i32());
                }
                Value::ZERO
            }

            // Bitwise ops
            206 => Value::from_u32(a0(0).map_or(0, |a| a.raw_u32()) & a0(1).map_or(0, |a| a.raw_u32())),
            207 => Value::from_u32(a0(0).map_or(0, |a| a.raw_u32()) | a0(1).map_or(0, |a| a.raw_u32())),
            208 => Value::from_u32(a0(0).map_or(0, |a| a.raw_u32()) ^ a0(1).map_or(0, |a| a.raw_u32())),

            // PCs & special items
            211 => Value::from_u32(make_handle(TAG_ACTOR, SUB_PC, 0)),
            215 => Value::from_u32(make_handle(TAG_ACTOR, SUB_SPECIAL, a0(0).map_or(-1, |a| a.as_i32()))),
            216 => Value::from_i32(self.num_pcs),
            217 => Value::from_u32(make_handle(TAG_ACTOR, SUB_PC, a0(0).map_or(-1, |a| a.as_i32()))),
            222 => Value::from_bool(self.unblipped_actors.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(false)),
            223 => Value::from_bool(self.blazons.get(&a0(0).map_or(0, |a| a.as_i32())).copied().unwrap_or(false)),
            224 => {
                let id = self.next_repulsor_id;
                self.next_repulsor_id += 1;
                Value::from_u32(make_handle(TAG_REPULSOR, 0, id))
            }
            234 => Value::from_bool(!self.blazons.is_empty() && self.blazons.values().all(|&won| won)),
            236 => Value::from_i32(self.ransom_money),
            237 => {
                self.ransom_money = a0(0).map_or(0, |a| a.as_i32());
                Value::ZERO
            }
            240 => {
                let h = a0(0).map_or(0, |a| a.as_handle());
                Value::from_bool(h != 0 && self.active_actors.get(&h).copied().unwrap_or(true))
            }
            245 => Value::from_i32(self.num_pcs),
            249 => Value::from_i32(self.num_selected_pcs),
            250 => Value::from_u32(make_handle(TAG_ACTOR, SUB_PC, a0(0).map_or(-1, |a| a.as_i32()))),
            259 => Value::from_i32(self.action_states.get(&a0(0).map_or(0, |a| a.as_handle())).copied().unwrap_or(0)),
            260 => {
                if let (Some(h), Some(v)) = (a0(0), a0(1)) {
                    self.action_states.insert(h.as_handle(), v.as_i32());
                }
                Value::ZERO
            }

            // Everything else defaults to 0/false.
            _ => Value::ZERO,
        }
    }
}

impl NativeHost for TraceHost {
    fn call(&mut self, index: u16, args: &[NativeArg]) -> Result<Value, HostError> {
        let sig = native_sig(index)
            .ok_or_else(|| HostError::new(format!("unknown native #{index}")))?;
        let raw_ret = self.dispatch(index, args);
        let ret = match sig.thunk_return {
            ThunkReturn::Void => Value::ZERO,
            ThunkReturn::Bool => Value::from_u32(raw_ret.as_u32() & 0xff),
            ThunkReturn::Int => raw_ret,
        };
        self.log.push(TraceEntry {
            class_name: self.current_class.clone(),
            handler_name: self.current_handler.clone(),
            index,
            name: sig.name,
            args: args.to_vec(),
            ret,
        });
        Ok(ret)
    }

    fn submit_sequence(&mut self, sequence: Sequence) -> Result<(), HostError> {
        self.sequences.push(sequence);
        Ok(())
    }

    fn on_unsequenced_record(&mut self, action: RecordedAction) -> Result<(), HostError> {
        self.unsequenced_records.push(action);
        Ok(())
    }

    fn enter_handler(&mut self, class_name: &str, object_id: Option<u32>, handler_name: &str) {
        self.current_class = class_name.to_string();
        self.current_object_id = object_id;
        self.current_handler = handler_name.to_string();
    }
}
