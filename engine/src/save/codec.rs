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

    pub fn put<T: Bin>(&mut self, v: &T) {
        v.write(self);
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

    pub fn get<T: Bin>(&mut self) -> Result<T> {
        T::read(self)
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

/// One layout for both directions.
pub trait Bin: Sized {
    fn write(&self, w: &mut BinWriter);
    fn read(r: &mut BinReader<'_>) -> Result<Self>;
}

/// The saved part of a value that already exists (the scene supplies the rest).
pub trait Part {
    fn save(&self, w: &mut BinWriter);
    fn load(&mut self, r: &mut BinReader<'_>) -> Result<()>;
}

/// [`Part`] from a field list, in file order.
macro_rules! part {
    ($t:ty { $($($f:ident).+),* $(,)? }) => {
        impl Part for $t {
            fn save(&self, w: &mut BinWriter) {
                $(w.put(&self.$($f).+);)*
            }
            fn load(&mut self, r: &mut BinReader<'_>) -> Result<()> {
                $(self.$($f).+ = r.get()?;)*
                Ok(())
            }
        }
    };
}

/// [`Bin`] for a struct (or one-variant enum) from its field list, in file order. `name since N = old` is a field
/// added in save version N.
macro_rules! record {
    ($t:ty { $($body:tt)* }) => { record!($t => Self { $($body)* }); };
    ($t:ty => $($p:ident)::+ { $($f:ident $(since $v:literal = $old:expr)?),* $(,)? }) => {
        impl Bin for $t {
            fn write(&self, w: &mut BinWriter) {
                let $($p)::+ { $($f),* } = self;
                $(record!(@write w, $f $(, $v)?);)*
            }
            fn read(r: &mut BinReader<'_>) -> Result<Self> {
                Ok($($p)::+ { $($f: record!(@read r $(, $v, $old)?)),* })
            }
        }
    };
    (@write $w:ident, $f:ident) => { $w.put($f) };
    (@write $w:ident, $f:ident, $v:literal) => { $w.since($v, |w| w.put($f)) };
    (@read $r:ident) => { $r.get()? };
    (@read $r:ident, $v:literal, $old:expr) => { $r.since($v, |r| r.get())?.unwrap_or($old) };
}

/// [`Bin`] for an enum: a `u8` tag, then the variant's fields.
macro_rules! tagged {
    ($t:ty, $name:literal { $($tag:literal => $v:ident $({ $($f:ident),* })? $(($($a:ident),*))?),* $(,)? }) => {
        impl Bin for $t {
            fn write(&self, w: &mut BinWriter) {
                match self {
                    $(Self::$v $({ $($f),* })? $(($($a),*))? => {
                        w.u8($tag);
                        $($(w.put($f);)*)?
                        $($(w.put($a);)*)?
                    })*
                }
            }
            fn read(r: &mut BinReader<'_>) -> Result<Self> {
                Ok(match r.u8()? {
                    $($tag => Self::$v $({ $($f: r.get()?),* })? $(($(tagged!(@get r $a)),*))?,)*
                    t => bail!(concat!("unknown ", $name, " tag {}"), t),
                })
            }
        }
    };
    (@get $r:ident $a:ident) => {{
        let $a = $r.get()?;
        $a
    }};
}
pub(super) use {part, record, tagged};

macro_rules! bin_primitive {
    ($($t:ident)*) => {$(
        impl Bin for $t {
            fn write(&self, w: &mut BinWriter) {
                w.$t(*self);
            }
            fn read(r: &mut BinReader<'_>) -> Result<Self> {
                r.$t()
            }
        }
    )*};
}
bin_primitive!(bool u8 u16 i16 u32 i32 u64 usize f32 f64);

macro_rules! bin_tuple {
    ($($t:ident $i:tt),*) => {
        impl<$($t: Bin),*> Bin for ($($t,)*) {
            fn write(&self, w: &mut BinWriter) {
                $(self.$i.write(w);)*
            }
            fn read(r: &mut BinReader<'_>) -> Result<Self> {
                Ok(($($t::read(r)?,)*))
            }
        }
    };
}
bin_tuple!(A 0, B 1);
bin_tuple!(A 0, B 1, C 2);
bin_tuple!(A 0, B 1, C 2, D 3);

impl<T: Bin + Copy + Default, const N: usize> Bin for [T; N] {
    fn write(&self, w: &mut BinWriter) {
        self.iter().for_each(|v| v.write(w));
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        let mut out = [T::default(); N];
        for v in &mut out {
            *v = T::read(r)?;
        }
        Ok(out)
    }
}

impl Bin for String {
    fn write(&self, w: &mut BinWriter) {
        w.str(self);
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        r.str()
    }
}

impl<T: Bin> Bin for Box<T> {
    fn write(&self, w: &mut BinWriter) {
        T::write(self, w);
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        T::read(r).map(Box::new)
    }
}

impl<T: Bin> Bin for Option<T> {
    fn write(&self, w: &mut BinWriter) {
        w.opt(self.as_ref(), |w, v| v.write(w));
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        r.opt(T::read)
    }
}

impl<T: Bin> Bin for Vec<T> {
    fn write(&self, w: &mut BinWriter) {
        w.vec(self, |w, v| v.write(w));
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        r.vec(T::read)
    }
}

impl<T: Bin> Bin for VecDeque<T> {
    fn write(&self, w: &mut BinWriter) {
        w.deque(self, |w, v| v.write(w));
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        r.deque(T::read)
    }
}

impl<T: Bin + Ord> Bin for BTreeSet<T> {
    fn write(&self, w: &mut BinWriter) {
        w.btree_set(self, |w, v| v.write(w));
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        r.btree_set(T::read)
    }
}

impl<K: Bin + Ord, V: Bin> Bin for BTreeMap<K, V> {
    fn write(&self, w: &mut BinWriter) {
        w.btree_map(self, |w, k| k.write(w), |w, v| v.write(w));
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        r.btree_map(K::read, V::read)
    }
}

/// Written in key order.
impl<K: Bin + Ord + Clone + Hash, V: Bin + Clone> Bin for HashMap<K, V> {
    fn write(&self, w: &mut BinWriter) {
        w.hash_map_sorted(self, |w, k| k.write(w), |w, v| v.write(w));
    }
    fn read(r: &mut BinReader<'_>) -> Result<Self> {
        r.hash_map(K::read, V::read)
    }
}

record!(Sequence { steps });
record!(SequenceStep { level, action });
tagged!(RecordedAction, "RecordedAction" {
    0 => ScrollCameraTo { location },
    1 => JumpCameraTo { location },
    2 => SetZoom { zoom },
    3 => DisplayMap { state },
    4 => ActionAvailable { pc, action, available },
    5 => CharacterAvailable { pc, available },
    6 => LockCameraOn { actor },
    7 => ClearCameraLock,
    8 => PlayDialog { text_id },
    9 => MoveCameraTo { location, speed },
    10 => SendMessage { target, msg },
    11 => SendMessageWithArguments { target, msg, arg1, arg2 },
    12 => Move { actor, location, style },
    13 => EnterGame { actor, location, dir, style },
    14 => MoveAndFace { actor, location, dir, style },
    15 => TurnTo { actor, location },
    16 => PlayAnim { actor, anim_id },
    17 => PlayAnimLoop { actor, anim_id },
    18 => PlayAnimFreeze { actor, anim_id },
    19 => LockAI { actor },
    20 => UnlockAI { actor },
    21 => LockUser,
    22 => UnlockUser,
    23 => Timer { ticks },
    24 => SeekActor { actor, target, style, distance },
    25 => Action { actor, action, arg },
    26 => ReplaceAnim { actor, old_anim_id, new_anim_id },
    27 => RestoreAnim { actor, anim_id },
    28 => SpeakPC { pc, text_id, arg },
    29 => TakeCorpse { pc, corpse, run },
    30 => EnterBuilding { actor, location, style },
    31 => LeaveCorpse { pc },
    32 => RestartAnimation { anim },
    33 => StartMobileElement { id },
    34 => StopMobileElement { id },
    35 => Speak { human, text_id },
    36 => SeekActorMessage { actor, target, style, distance, msg_target, msg },
    37 => SeekActorMessageWithArguments { actor, target, style, distance, msg_target, msg, arg1, arg2 },
    38 => ActiveMobileElement { id },
    39 => DeactivateMobileElement { id },
    40 => DisplayPopupText { text_id },
    41 => MoveNear { actor, location, style, distance },
    42 => FreezeAll { freeze },
    43 => UnBlip { actor },
});

pub fn write_sequence(w: &mut BinWriter, seq: &Sequence) {
    seq.write(w);
}

pub fn read_sequence(r: &mut BinReader<'_>) -> Result<Sequence> {
    Sequence::read(r)
}
