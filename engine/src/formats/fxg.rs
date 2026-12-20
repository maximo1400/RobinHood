//! `.fxg` sound-effect banks (magic `FXBK`, `0x5ab960`): a pre-order node list, types 0/1 groups (`param`, child
//! count), 2 samples (`name`). Group and sample IDs share one namespace; `Robin Hood.fxg` type-0 groups are 8
//! ground materials, type-1 groups random variations.

use super::reader::Reader;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub enum FxgNode {
    Group(FxgGroup),
    Sample(FxgSample),
}

#[derive(Debug, Clone)]
pub struct FxgGroup {
    pub id: u32,
    /// `0` or `1`.
    pub kind: u32,
    pub unk: u16,
    /// Observed values: `0`, `3`, `5`, `7`.
    pub param: u16,
    pub children: Vec<FxgNode>,
}

#[derive(Debug, Clone)]
pub struct FxgSample {
    pub id: u32,
    pub unk: u16,
    /// Sample name (e.g. `"fx_0005"`).
    pub name: String,
}

impl FxgSample {
    /// Filename with `.wav` appended when `name` has no extension (`FUN_005ab960`).
    pub fn filename(&self) -> String {
        if self.name.contains('.') {
            self.name.clone()
        } else {
            format!("{}.wav", self.name)
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FxgBank {
    pub roots: Vec<FxgNode>,
    by_id: HashMap<u32, FxgNode>,
}

impl FxgBank {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        if r.bytes(4)? != b"FXBK" {
            bail!("not an FXBK file");
        }
        let _unk1 = r.u32()?;
        let _unk2 = r.u32()?;
        let total_nodes = r.u32()? as usize;

        let mut seen = 0usize;
        let mut roots = Vec::new();
        let mut by_id = HashMap::with_capacity(total_nodes);
        while seen < total_nodes {
            let n = read_node(&mut r, &mut seen, total_nodes)?;
            index_node(&n, &mut by_id);
            roots.push(n);
        }
        r.expect_end("FXBK")?;
        Ok(FxgBank { roots, by_id })
    }

    pub fn node(&self, id: u32) -> Option<&FxgNode> {
        self.by_id.get(&id)
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Child `index` of group `id`, when it is a sample: how a caller reads a type-0 group (`0x5ae56d`).
    pub fn child(&self, id: u32, index: usize) -> Option<&FxgSample> {
        match self.by_id.get(&id)? {
            FxgNode::Group(g) => match g.children.get(index)? {
                FxgNode::Sample(s) => Some(s),
                FxgNode::Group(_) => None,
            },
            FxgNode::Sample(_) => None,
        }
    }

    /// Pick a sample for `id` (direct sample, or random child if `id` is a group).
    pub fn pick_sample(&self, id: u32, mut rng_u64: u64) -> Option<&FxgSample> {
        let mut cur = self.by_id.get(&id)?;
        loop {
            match cur {
                FxgNode::Sample(s) => return Some(s),
                FxgNode::Group(g) => {
                    if g.children.is_empty() {
                        return None;
                    }
                    let idx = (rng_u64 as usize) % g.children.len();
                    // Mix state in case of nested groups.
                    rng_u64 = rng_u64.wrapping_mul(6364136223846793005).wrapping_add(1);
                    cur = &g.children[idx];
                }
            }
        }
    }

    /// Pick a sample using `material` (0..8) when `id` is a type-0 group, otherwise randomly.
    pub fn pick_sample_for_material(&self, id: u32, material: usize, rng_u64: u64) -> Option<&FxgSample> {
        match self.by_id.get(&id)? {
            FxgNode::Sample(s) => Some(s),
            FxgNode::Group(g) if g.kind == 0 && !g.children.is_empty() => {
                let idx = material.min(g.children.len() - 1);
                match &g.children[idx] {
                    FxgNode::Sample(s) => Some(s),
                    FxgNode::Group(sub) => self.pick_sample(sub.id, rng_u64),
                }
            }
            FxgNode::Group(_) => self.pick_sample(id, rng_u64),
        }
    }

    pub fn all_samples(&self) -> Vec<&FxgSample> {
        let mut out = Vec::new();
        fn collect<'a>(nodes: &'a [FxgNode], out: &mut Vec<&'a FxgSample>) {
            for n in nodes {
                match n {
                    FxgNode::Sample(s) => out.push(s),
                    FxgNode::Group(g) => collect(&g.children, out),
                }
            }
        }
        collect(&self.roots, &mut out);
        out
    }

    pub fn all_groups(&self) -> Vec<&FxgGroup> {
        let mut out = Vec::new();
        fn collect<'a>(nodes: &'a [FxgNode], out: &mut Vec<&'a FxgGroup>) {
            for n in nodes {
                if let FxgNode::Group(g) = n {
                    out.push(g);
                    collect(&g.children, out);
                }
            }
        }
        collect(&self.roots, &mut out);
        out
    }
}

fn index_node(node: &FxgNode, map: &mut HashMap<u32, FxgNode>) {
    match node {
        FxgNode::Sample(s) => {
            map.insert(s.id, node.clone());
        }
        FxgNode::Group(g) => {
            map.insert(g.id, node.clone());
            for c in &g.children {
                index_node(c, map);
            }
        }
    }
}

fn read_node(r: &mut Reader, seen: &mut usize, total: usize) -> Result<FxgNode> {
    if *seen >= total {
        bail!("FXBK node count exceeded header count ({total})");
    }
    let typ = r.u32()?;
    let id = r.u32()?;
    let unk = r.u16()?;
    *seen += 1;
    if typ == 2 {
        let name = r.str16().with_context(|| format!("FXBK sample {id}"))?;
        Ok(FxgNode::Sample(FxgSample { id, unk, name }))
    } else if typ == 0 || typ == 1 {
        let param = r.u16()?;
        let child_count = r.u32()? as usize;
        let mut children = Vec::with_capacity(child_count);
        for _ in 0..child_count {
            children.push(read_node(r, seen, total)?);
        }
        Ok(FxgNode::Group(FxgGroup { id, kind: typ, unk, param, children }))
    } else {
        bail!("unknown FXBK node type {typ} on id {id}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_fxg_banks() {
        let gd = game_data!();

        let rh = FxgBank::parse(&gd.read(&["DATA", "Sounds", "Robin Hood.fxg"]).unwrap()).unwrap();
        assert_eq!(rh.len(), 417);
        assert_eq!(rh.all_groups().len(), 50);
        assert_eq!(rh.all_samples().len(), 367);
        // Group 150 is a type-0 footstep group with 8 children.
        let s = rh.pick_sample(150, 3).unwrap();
        assert!(s.filename().starts_with("fx_"));
        let mat0 = rh.pick_sample_for_material(150, 0, 0).unwrap();
        assert_eq!(mat0.filename(), "fx_0151.wav");

        let menu = FxgBank::parse(&gd.read(&["DATA", "Sounds", "Menu", "menu.fxg"]).unwrap()).unwrap();
        assert_eq!(menu.len(), 12);
        assert_eq!(menu.all_groups().len(), 4);
        assert_eq!(menu.all_samples().len(), 8);
        // The groups the widget classes name, each with a click (child 0) and a hover (child 1) sample.
        for (group, first) in [(2, "fx_0003.wav"), (11, "fx_0012.wav"), (20, "fx_0021.wav"), (42, "fx_0043.wav")] {
            assert_eq!(menu.child(group, 0).unwrap().filename(), first);
            assert!(menu.child(group, 1).is_some() && menu.child(group, 2).is_none());
        }
    }
}
