//! Little-endian binary codec and IEEE CRC32 checksum for versioned mission saves.

use anyhow::{Context, Result, bail};
use rhvm::{RecordedAction, Sequence, SequenceStep};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::hash::Hash;

/// IEEE 802.3 CRC32 checksum (deterministic, catches truncation or corruption).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Sequential little-endian binary writer.
#[derive(Debug, Default)]
pub struct BinWriter {
    buf: Vec<u8>,
    /// Older layout to write, for the compatibility tests; `None` = the current one.
    layout: Option<u16>,
}

impl BinWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Writer that leaves out what [`Self::since`] marks as newer than save version `layout`.
    pub fn with_layout(layout: u16) -> Self {
        BinWriter { buf: Vec::new(), layout: Some(layout) }
    }

    /// Counterpart of [`BinReader::since`]: a field added in version `introduced`.
    pub fn since(&mut self, introduced: u16, write: impl FnOnce(&mut Self)) {
        if self.layout.is_none_or(|v| v >= introduced) {
            write(self);
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    pub fn raw(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }

    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn i16(&mut self, v: i16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }

    pub fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }

    pub fn f64(&mut self, v: f64) {
        self.u64(v.to_bits());
    }

    pub fn f32_pair(&mut self, p: (f32, f32)) {
        self.f32(p.0);
        self.f32(p.1);
    }

    pub fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.buf.extend_from_slice(s.as_bytes());
    }

    pub fn opt<T>(&mut self, v: Option<&T>, mut f: impl FnMut(&mut Self, &T)) {
        match v {
            Some(x) => {
                self.u8(1);
                f(self, x);
            }
            None => self.u8(0),
        }
    }

    pub fn vec<T>(&mut self, slice: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.u32(slice.len() as u32);
        for item in slice {
            f(self, item);
        }
    }

    pub fn deque<T>(&mut self, dq: &VecDeque<T>, mut f: impl FnMut(&mut Self, &T)) {
        self.u32(dq.len() as u32);
        for item in dq {
            f(self, item);
        }
    }

    pub fn btree_set<T>(&mut self, set: &BTreeSet<T>, mut f: impl FnMut(&mut Self, &T)) {
        self.u32(set.len() as u32);
        for item in set {
            f(self, item);
        }
    }

    pub fn hash_map_sorted<K: Ord + Clone, V: Clone>(
        &mut self,
        map: &HashMap<K, V>,
        mut fk: impl FnMut(&mut Self, &K),
        mut fv: impl FnMut(&mut Self, &V),
    ) {
        let mut entries: Vec<(&K, &V)> = map.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        self.u32(entries.len() as u32);
        for (k, v) in entries {
            fk(self, k);
            fv(self, v);
        }
    }

    pub fn btree_map<K, V>(
        &mut self,
        map: &BTreeMap<K, V>,
        mut fk: impl FnMut(&mut Self, &K),
        mut fv: impl FnMut(&mut Self, &V),
    ) {
        self.u32(map.len() as u32);
        for (k, v) in map {
            fk(self, k);
            fv(self, v);
        }
    }
}

/// Sequential little-endian binary reader.
pub struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
    version: u16,
}

impl<'a> BinReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self::for_version(data, super::SAVE_VERSION)
    }

    pub(super) fn for_version(data: &'a [u8], version: u16) -> Self {
        Self { data, pos: 0, version }
    }

    pub(super) fn read_version(&mut self) -> Result<u16> {
        self.version = self.u16()?;
        Ok(self.version)
    }

    pub fn version(&self) -> u16 {
        self.version
    }

    /// Only older layouts omit this field. Errors in a present field always propagate.
    pub fn since<T>(&mut self, introduced: u16, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<Option<T>> {
        if self.version >= introduced {
            read(self).map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.pos.checked_add(n).is_none_or(|end| end > self.data.len()) {
            bail!("unexpected EOF at offset {} (needed {n} bytes, {} remaining)", self.pos, self.remaining());
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn bool(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            v => bail!("invalid bool byte {v:#x} at offset {}", self.pos - 1),
        }
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }

    pub fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }

    pub fn usize(&mut self) -> Result<usize> {
        let v = self.u64()?;
        usize::try_from(v).context("usize overflow")
    }

    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_bits(self.u64()?))
    }

    pub fn f32_pair(&mut self) -> Result<(f32, f32)> {
        Ok((self.f32()?, self.f32()?))
    }

    pub fn str(&mut self) -> Result<String> {
        let len = self.u32()? as usize;
        if len > 16 * 1024 * 1024 {
            bail!("string too long ({len} bytes)");
        }
        let b = self.bytes(len)?;
        String::from_utf8(b.to_vec()).context("invalid UTF-8 string")
    }

    pub fn opt<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T>) -> Result<Option<T>> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(f(self)?)),
            v => bail!("invalid option tag {v:#x}"),
        }
    }

    pub fn vec<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let n = self.u32()? as usize;
        if n > 10_000_000 {
            bail!("vec count {n} out of bounds");
        }
        let mut out = Vec::with_capacity(n.min(4096));
        for _ in 0..n {
            out.push(f(self)?);
        }
        Ok(out)
    }

    pub fn deque<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T>) -> Result<VecDeque<T>> {
        let v = self.vec(&mut f)?;
        Ok(VecDeque::from(v))
    }

    pub fn btree_set<T: Ord>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T>) -> Result<BTreeSet<T>> {
        let n = self.u32()? as usize;
        if n > 10_000_000 {
            bail!("set count {n} out of bounds");
        }
        let mut out = BTreeSet::new();
        for _ in 0..n {
            out.insert(f(self)?);
        }
        Ok(out)
    }

    pub fn hash_map<K: Eq + Hash, V>(
        &mut self,
        mut fk: impl FnMut(&mut Self) -> Result<K>,
        mut fv: impl FnMut(&mut Self) -> Result<V>,
    ) -> Result<HashMap<K, V>> {
        let n = self.u32()? as usize;
        if n > 10_000_000 {
            bail!("map count {n} out of bounds");
        }
        let mut out = HashMap::with_capacity(n.min(4096));
        for _ in 0..n {
            let k = fk(self)?;
            let v = fv(self)?;
            out.insert(k, v);
        }
        Ok(out)
    }

    pub fn btree_map<K: Ord, V>(
        &mut self,
        mut fk: impl FnMut(&mut Self) -> Result<K>,
        mut fv: impl FnMut(&mut Self, ) -> Result<V>,
    ) -> Result<BTreeMap<K, V>> {
        let n = self.u32()? as usize;
        if n > 10_000_000 {
            bail!("map count {n} out of bounds");
        }
        let mut out = BTreeMap::new();
        for _ in 0..n {
            let k = fk(self)?;
            let v = fv(self)?;
            out.insert(k, v);
        }
        Ok(out)
    }
}

pub fn write_sequence(w: &mut BinWriter, seq: &Sequence) {
    w.vec(&seq.steps, |w, step| {
        w.u32(step.level);
        write_recorded_action(w, &step.action);
    });
}

pub fn read_sequence(r: &mut BinReader<'_>) -> Result<Sequence> {
    let steps = r.vec(|r| {
        let level = r.u32()?;
        let action = read_recorded_action(r)?;
        Ok(SequenceStep { level, action })
    })?;
    Ok(Sequence { steps })
}

fn write_recorded_action(w: &mut BinWriter, a: &RecordedAction) {
    use RecordedAction as A;
    match *a {
        A::ScrollCameraTo { location } => { w.u8(0); w.u32(location); }
        A::JumpCameraTo { location } => { w.u8(1); w.u32(location); }
        A::SetZoom { zoom } => { w.u8(2); w.f32(zoom); }
        A::DisplayMap { state } => { w.u8(3); w.i32(state); }
        A::ActionAvailable { pc, action, available } => { w.u8(4); w.u32(pc); w.i32(action); w.bool(available); }
        A::CharacterAvailable { pc, available } => { w.u8(5); w.u32(pc); w.bool(available); }
        A::LockCameraOn { actor } => { w.u8(6); w.u32(actor); }
        A::ClearCameraLock => { w.u8(7); }
        A::PlayDialog { text_id } => { w.u8(8); w.i32(text_id); }
        A::MoveCameraTo { location, speed } => { w.u8(9); w.u32(location); w.i32(speed); }
        A::SendMessage { target, msg } => { w.u8(10); w.u32(target); w.i32(msg); }
        A::SendMessageWithArguments { target, msg, arg1, arg2 } => {
            w.u8(11); w.u32(target); w.i32(msg); w.i32(arg1); w.i32(arg2);
        }
        A::Move { actor, location, style } => { w.u8(12); w.u32(actor); w.u32(location); w.i32(style); }
        A::EnterGame { actor, location, dir, style } => {
            w.u8(13); w.u32(actor); w.u32(location); w.i32(dir); w.i32(style);
        }
        A::MoveAndFace { actor, location, dir, style } => {
            w.u8(14); w.u32(actor); w.u32(location); w.i32(dir); w.i32(style);
        }
        A::TurnTo { actor, location } => { w.u8(15); w.u32(actor); w.u32(location); }
        A::PlayAnim { actor, anim_id } => { w.u8(16); w.u32(actor); w.i32(anim_id); }
        A::PlayAnimLoop { actor, anim_id } => { w.u8(17); w.u32(actor); w.i32(anim_id); }
        A::PlayAnimFreeze { actor, anim_id } => { w.u8(18); w.u32(actor); w.i32(anim_id); }
        A::LockAI { actor } => { w.u8(19); w.u32(actor); }
        A::UnlockAI { actor } => { w.u8(20); w.u32(actor); }
        A::LockUser => { w.u8(21); }
        A::UnlockUser => { w.u8(22); }
        A::Timer { ticks } => { w.u8(23); w.i32(ticks); }
        A::SeekActor { actor, target, style, distance } => {
            w.u8(24); w.u32(actor); w.u32(target); w.i32(style); w.f32(distance);
        }
        A::Action { actor, action, arg } => { w.u8(25); w.u32(actor); w.i32(action); w.i32(arg); }
        A::ReplaceAnim { actor, old_anim_id, new_anim_id } => {
            w.u8(26); w.u32(actor); w.i32(old_anim_id); w.i32(new_anim_id);
        }
        A::RestoreAnim { actor, anim_id } => { w.u8(27); w.u32(actor); w.i32(anim_id); }
        A::SpeakPC { pc, text_id, arg } => { w.u8(28); w.u32(pc); w.i32(text_id); w.i32(arg); }
        A::TakeCorpse { pc, corpse, run } => { w.u8(29); w.u32(pc); w.u32(corpse); w.bool(run); }
        A::EnterBuilding { actor, location, style } => { w.u8(30); w.u32(actor); w.u32(location); w.i32(style); }
        A::LeaveCorpse { pc } => { w.u8(31); w.u32(pc); }
        A::RestartAnimation { anim } => { w.u8(32); w.u32(anim); }
        A::StartMobileElement { id } => { w.u8(33); w.i32(id); }
        A::StopMobileElement { id } => { w.u8(34); w.i32(id); }
        A::Speak { human, text_id } => { w.u8(35); w.u32(human); w.i32(text_id); }
        A::SeekActorMessage { actor, target, style, distance, msg_target, msg } => {
            w.u8(36); w.u32(actor); w.u32(target); w.i32(style); w.f32(distance); w.u32(msg_target); w.i32(msg);
        }
        A::SeekActorMessageWithArguments { actor, target, style, distance, msg_target, msg, arg1, arg2 } => {
            w.u8(37); w.u32(actor); w.u32(target); w.i32(style); w.f32(distance); w.u32(msg_target); w.i32(msg);
            w.i32(arg1); w.i32(arg2);
        }
        A::ActiveMobileElement { id } => { w.u8(38); w.i32(id); }
        A::DeactivateMobileElement { id } => { w.u8(39); w.i32(id); }
        A::DisplayPopupText { text_id } => { w.u8(40); w.i32(text_id); }
        A::MoveNear { actor, location, style, distance } => {
            w.u8(41); w.u32(actor); w.u32(location); w.i32(style); w.i32(distance);
        }
        A::FreezeAll { freeze } => { w.u8(42); w.bool(freeze); }
        A::UnBlip { actor } => { w.u8(43); w.u32(actor); }
    }
}

fn read_recorded_action(r: &mut BinReader<'_>) -> Result<RecordedAction> {
    use RecordedAction as A;
    Ok(match r.u8()? {
        0 => A::ScrollCameraTo { location: r.u32()? },
        1 => A::JumpCameraTo { location: r.u32()? },
        2 => A::SetZoom { zoom: r.f32()? },
        3 => A::DisplayMap { state: r.i32()? },
        4 => A::ActionAvailable { pc: r.u32()?, action: r.i32()?, available: r.bool()? },
        5 => A::CharacterAvailable { pc: r.u32()?, available: r.bool()? },
        6 => A::LockCameraOn { actor: r.u32()? },
        7 => A::ClearCameraLock,
        8 => A::PlayDialog { text_id: r.i32()? },
        9 => A::MoveCameraTo { location: r.u32()?, speed: r.i32()? },
        10 => A::SendMessage { target: r.u32()?, msg: r.i32()? },
        11 => A::SendMessageWithArguments { target: r.u32()?, msg: r.i32()?, arg1: r.i32()?, arg2: r.i32()? },
        12 => A::Move { actor: r.u32()?, location: r.u32()?, style: r.i32()? },
        13 => A::EnterGame { actor: r.u32()?, location: r.u32()?, dir: r.i32()?, style: r.i32()? },
        14 => A::MoveAndFace { actor: r.u32()?, location: r.u32()?, dir: r.i32()?, style: r.i32()? },
        15 => A::TurnTo { actor: r.u32()?, location: r.u32()? },
        16 => A::PlayAnim { actor: r.u32()?, anim_id: r.i32()? },
        17 => A::PlayAnimLoop { actor: r.u32()?, anim_id: r.i32()? },
        18 => A::PlayAnimFreeze { actor: r.u32()?, anim_id: r.i32()? },
        19 => A::LockAI { actor: r.u32()? },
        20 => A::UnlockAI { actor: r.u32()? },
        21 => A::LockUser,
        22 => A::UnlockUser,
        23 => A::Timer { ticks: r.i32()? },
        24 => A::SeekActor { actor: r.u32()?, target: r.u32()?, style: r.i32()?, distance: r.f32()? },
        25 => A::Action { actor: r.u32()?, action: r.i32()?, arg: r.i32()? },
        26 => A::ReplaceAnim { actor: r.u32()?, old_anim_id: r.i32()?, new_anim_id: r.i32()? },
        27 => A::RestoreAnim { actor: r.u32()?, anim_id: r.i32()? },
        28 => A::SpeakPC { pc: r.u32()?, text_id: r.i32()?, arg: r.i32()? },
        29 => A::TakeCorpse { pc: r.u32()?, corpse: r.u32()?, run: r.bool()? },
        30 => A::EnterBuilding { actor: r.u32()?, location: r.u32()?, style: r.i32()? },
        31 => A::LeaveCorpse { pc: r.u32()? },
        32 => A::RestartAnimation { anim: r.u32()? },
        33 => A::StartMobileElement { id: r.i32()? },
        34 => A::StopMobileElement { id: r.i32()? },
        35 => A::Speak { human: r.u32()?, text_id: r.i32()? },
        36 => A::SeekActorMessage {
            actor: r.u32()?,
            target: r.u32()?,
            style: r.i32()?,
            distance: r.f32()?,
            msg_target: r.u32()?,
            msg: r.i32()?,
        },
        37 => A::SeekActorMessageWithArguments {
            actor: r.u32()?,
            target: r.u32()?,
            style: r.i32()?,
            distance: r.f32()?,
            msg_target: r.u32()?,
            msg: r.i32()?,
            arg1: r.i32()?,
            arg2: r.i32()?,
        },
        38 => A::ActiveMobileElement { id: r.i32()? },
        39 => A::DeactivateMobileElement { id: r.i32()? },
        40 => A::DisplayPopupText { text_id: r.i32()? },
        41 => A::MoveNear { actor: r.u32()?, location: r.u32()?, style: r.i32()?, distance: r.i32()? },
        42 => A::FreezeAll { freeze: r.bool()? },
        43 => A::UnBlip { actor: r.u32()? },
        tag => bail!("unknown RecordedAction tag {tag}"),
    })
}
