use rhviewer::formats::level::Level;
use rhviewer::nav::{NavMesh, Caps};
use std::collections::BTreeSet;
fn reach(n: usize, adj: &Vec<Vec<usize>>, s: usize) -> Vec<bool> {
    let mut v = vec![false; n]; let mut st = vec![s]; v[s] = true;
    while let Some(u) = st.pop() { for &w in &adj[u] { if !v[w] { v[w] = true; st.push(w); } } }
    v
}
fn main() {
    let gd = rhviewer::gamedata::test_game_data().unwrap();
    for name in ["derby","leicester","lincoln","nottingham","york","sherwood"] {
        let rhp = gd.read(&["DATA","Levels",&format!("{name}.rhp")]).unwrap();
        let lv = Level::parse(&rhp).unwrap();
        let nav = NavMesh::build(&lv, &rhp).unwrap();
        let na = nav.areas.len();
        // building door link set
        let mut bdoor_links = BTreeSet::new();
        let mut di = 0; let mut extra: Vec<(usize, usize)> = Vec::new(); // (area, building node)
        let mut nb = 0;
        for b in &lv.buildings {
            if b.is_building {
                let node = na + nb; nb += 1;
                for d in &b.doors {
                    if let Some(l) = nav.door_links[di] { bdoor_links.insert(l); }
                    let p = (d.a.0.0 as f32, d.a.0.1 as f32);
                    if let Some(a) = nav.area_of(p, d.a.1 as i32, d.a.2) { extra.push((a, node)); }
                    di += 1;
                }
            } else { di += b.doors.len(); }
        }
        let n = na + nb;
        let caps = Caps::NPC;
        let mut ge = vec![Vec::new(); n]; let mut gb = vec![Vec::new(); n];
        for (li, l) in nav.links.iter().enumerate() {
            if !caps.allows(l.kind) { continue; }
            for side in 0..2 {
                if !caps.can_enter(l, side) { continue; }
                let (f, t) = if side == 0 { (l.a.area, l.b.area) } else { (l.b.area, l.a.area) };
                ge[f].push(t);
                if !bdoor_links.contains(&li) { gb[f].push(t); }
            }
        }
        for &(a, b) in &extra { gb[a].push(b); gb[b].push(a); }
        let stat: Vec<usize> = (0..na).filter(|&a| !nav.areas[a].interior).collect();
        let mut gained = 0; let mut lost = 0; let mut ex_g = Vec::new(); let mut ex_l = Vec::new();
        for &s in &stat {
            let re = reach(n, &ge, s); let rb = reach(n, &gb, s);
            for &t in &stat { if s == t { continue; }
                if re[t] && !rb[t] { gained += 1; if ex_g.len() < 12 { ex_g.push((s, nav.areas[s].layer, t, nav.areas[t].layer)); } }
                if !re[t] && rb[t] { lost += 1; if ex_l.len() < 12 { ex_l.push((s, nav.areas[s].layer, t, nav.areas[t].layer)); } }
            }
        }
        // Route sampling: one free point per STAT area, all pairs.
        let pts: Vec<(usize,(f32,f32))> = stat.iter().filter_map(|&a| { let ar=&nav.areas[a]; let c=((ar.bbox.0+ar.bbox.2)/2.0,(ar.bbox.1+ar.bbox.3)/2.0); let w = ar.waypoints.first().copied().unwrap_or(c); ar.nearest_free(w, nav.half, 40).map(|q| (a,q)) }).collect();
        let (mut tot, mut bogus, mut interior) = (0,0,0);
        let mut bog_links = std::collections::BTreeMap::new();
        for &(a,p) in &pts { for &(b,q) in &pts { if a==b {continue;}
            if let Some(path) = nav.find_path_caps(a,p,b,q,Caps::NPC) { tot+=1;
                let mut ub=false; let mut ui=false;
                for pp in &path { if let Some(l)=pp.link { if bdoor_links.contains(&l) { if nav.areas[nav.links[l].b.area].interior { ui=true } else { ub=true; *bog_links.entry(l).or_insert(0)+=1; } } } }
                if ub {bogus+=1} if ui {interior+=1}
            } } }
        let names: Vec<String> = bog_links.keys().map(|l| { let d = nav.door_links.iter().position(|x| *x==Some(*l)).unwrap(); let k=&nav.links[*l]; format!("link{l}=door{d}(a{} l{} -> a{} l{})", k.a.area, nav.areas[k.a.area].layer, k.b.area, nav.areas[k.b.area].layer) }).collect();
        println!("{name}: {names:?}");
        println!("{name}: sampled NPC routes {tot}; through a non-binary building-door link {bogus}; through an interior {interior}; bogus links used {:?}", bog_links);
        println!("{name}: areas {} ; NPC ordered pairs reachable in engine but not in Game.exe model: {gained}; reachable in Game.exe model but not engine: {lost}", stat.len());
        println!("   engine-only e.g. (from,layer,to,layer) {ex_g:?}");
        println!("   binary-only e.g. {ex_l:?}");
    }
}
