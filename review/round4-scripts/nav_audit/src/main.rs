use rhviewer::formats::level::Level;
use rhviewer::gamedata::GameData;
use rhviewer::nav::{LinkKind, NavArea, NavMesh, PathPoint, Vec2};
use rhviewer::orders::group_targets;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

const LEVELS: [&str; 9] = [
    "Croisement01",
    "Croisement02",
    "Croisement03",
    "derby",
    "leicester",
    "lincoln",
    "nottingham",
    "sherwood",
    "york",
];

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() as f64 / u32::MAX as f64) as f32)
    }
}

fn random_free(nav: &NavMesh, a: usize, rng: &mut Lcg) -> Option<Vec2> {
    let ar = &nav.areas[a];
    for _ in 0..800 {
        let p = (rng.range(ar.bbox.0, ar.bbox.2).round(), rng.range(ar.bbox.1, ar.bbox.3).round());
        if ar.point_free(p, nav.half) {
            return Some(p);
        }
    }
    None
}

fn reachable(nav: &NavMesh, a: usize) -> Vec<bool> {
    let mut seen = vec![false; nav.areas.len()];
    let mut stack = vec![a];
    seen[a] = true;
    while let Some(x) = stack.pop() {
        for &li in &nav.areas[x].links {
            let l = &nav.links[li];
            let to = if l.a.area == x {
                Some(l.b.area)
            } else if !l.oneway {
                Some(l.a.area)
            } else {
                None
            };
            if let Some(t) = to.filter(|&t| !seen[t]) {
                seen[t] = true;
                stack.push(t);
            }
        }
    }
    seen
}

/// Check that every point along segment a->b (sampled densely) is inside `area.contains`,
/// and check `segment_free` with `box_half`.
fn check_path_strict(
    nav: &NavMesh,
    path: &[PathPoint],
) -> Result<(usize, usize), String> {
    let mut half_fail = 0;
    let mut poly_fail = 0;
    for w in path.windows(2) {
        let (p, q) = (w[0], w[1]);
        if let Some(li) = p.link {
            let l = &nav.links[li];
            let fwd = l.a.area == p.area && l.b.area == q.area;
            let bwd = !l.oneway && l.b.area == p.area && l.a.area == q.area;
            if !fwd && !bwd {
                return Err(format!("invalid link {li} ({l:?}) for {} -> {}", p.area, q.area));
            }
        } else {
            if p.area != q.area {
                return Err(format!("area jump {} -> {} without link", p.area, q.area));
            }
            let a: &NavArea = &nav.areas[p.area];
            if !a.contains(p.pos) || !a.contains(q.pos) {
                poly_fail += 1;
            }
            let dist = (q.pos.0 - p.pos.0).hypot(q.pos.1 - p.pos.1);
            let steps = (dist / 2.0).ceil().max(1.0) as usize;
            for s in 1..steps {
                let t = s as f32 / steps as f32;
                let m = (p.pos.0 + (q.pos.0 - p.pos.0) * t, p.pos.1 + (q.pos.1 - p.pos.1) * t);
                if !a.contains(m) {
                    poly_fail += 1;
                    break;
                }
            }
            if !a.segment_free(p.pos, q.pos, nav.half) {
                half_fail += 1;
            }
        }
    }
    Ok((poly_fail, half_fail))
}

fn scc_count(nav: &NavMesh) -> usize {
    let n = nav.areas.len();
    let mut reach = vec![Vec::new(); n];
    for i in 0..n {
        reach[i] = reachable(nav, i);
    }
    let mut comp = vec![usize::MAX; n];
    let mut c = 0;
    for i in 0..n {
        if comp[i] != usize::MAX {
            continue;
        }
        for j in 0..n {
            if reach[i][j] && reach[j][i] {
                comp[j] = c;
            }
        }
        c += 1;
    }
    c
}

fn main() {
    let gd = GameData::new(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../game"))).unwrap();
    let mut rng = Lcg(0xCAFEBABE);

    println!("=== 1. Per-level STAT & NavMesh statistics ===");
    for name in LEVELS {
        let rhp = gd.read(&["DATA", "Levels", &format!("{name}.rhp")]).unwrap();
        let lv = Level::parse(&rhp).unwrap();
        let nav = NavMesh::build(&lv, &rhp).unwrap();

        let n_layers = lv.walk.layers.len();
        let n_areas = nav.areas.len();
        let static_holes: usize = nav.areas.iter().map(|a| a.holes.len()).sum();
        let switch_holes: usize = nav.areas.iter().map(|a| a.switch_holes.len()).sum();
        let wps: usize = nav.areas.iter().map(|a| a.waypoints.len()).sum();
        let free_wps: usize = nav
            .areas
            .iter()
            .map(|a| a.waypoints.iter().filter(|&&w| a.point_free(w, nav.half)).count())
            .sum();
        let dir_edges: usize = nav.areas.iter().map(|a| a.adj.iter().map(|v| v.len()).sum::<usize>()).sum();
        let bad_edges_half: usize = nav
            .areas
            .iter()
            .map(|a| {
                a.adj
                    .iter()
                    .enumerate()
                    .flat_map(|(u, v)| v.iter().map(move |&(w, _)| (u, w as usize)))
                    .filter(|&(u, w)| !a.segment_free(a.waypoints[u], a.waypoints[w], nav.half))
                    .count()
            })
            .sum();
        let mut lkinds: BTreeMap<String, usize> = BTreeMap::new();
        let mut oneways = 0;
        for l in &nav.links {
            *lkinds.entry(format!("{:?}", l.kind)).or_default() += 1;
            if l.oneway {
                oneways += 1;
            }
        }
        let sccs = scc_count(&nav);
        println!(
            "{name:12}: layers={n_layers:2} areas={n_areas:3} flat={} static_holes={static_holes:3} switch_holes={switch_holes:2} wps={wps:4} (free={free_wps:4}) adj_entries={dir_edges:5} (blocked_half={bad_edges_half:2}) links={} (oneway={oneways}, {lkinds:?}) sccs={sccs}",
            nav.flat.len(),
            nav.links.len()
        );
    }

    println!("\n=== 2. Random walkable pair sampling across all 9 levels ===");
    let mut total_poly_fail = 0usize;
    let mut total_half_fail = 0usize;
    let mut total_false_reachable = 0usize;
    let mut total_unreach_ok = 0usize;
    let mut total_unreach_unexpected = 0usize;

    for name in LEVELS {
        let rhp = gd.read(&["DATA", "Levels", &format!("{name}.rhp")]).unwrap();
        let lv = Level::parse(&rhp).unwrap();
        let nav = NavMesh::build(&lv, &rhp).unwrap();

        // Precompute free samples per area
        let mut samples: Vec<Vec<Vec2>> = vec![Vec::new(); nav.areas.len()];
        for a in 0..nav.areas.len() {
            for _ in 0..20 {
                if let Some(p) = random_free(&nav, a, &mut rng) {
                    samples[a].push(p);
                }
            }
        }
        let non_empty: Vec<usize> = (0..nav.areas.len()).filter(|&a| !samples[a].is_empty()).collect();

        // Same-area pairs: up to 500
        let (mut same_ok, mut same_none, mut poly_f, mut half_f) = (0, 0, 0, 0);
        let mut same_none_examples = Vec::new();
        for _ in 0..500 {
            let a = non_empty[rng.next() as usize % non_empty.len()];
            let p = samples[a][rng.next() as usize % samples[a].len()];
            let q = samples[a][rng.next() as usize % samples[a].len()];
            match nav.find_path(a, p, a, q) {
                Some(path) => {
                    same_ok += 1;
                    let (pf, hf) = check_path_strict(&nav, &path).unwrap_or_else(|e| panic!("{name}: {e}"));
                    poly_f += pf;
                    half_f += hf;
                }
                None => {
                    same_none += 1;
                    same_none_examples.push((a, p, q));
                }
            }
        }

        // Cross-area pairs: 1000 random pairs (both reachable and unreachable)
        let (mut x_reach_ok, mut x_reach_none, mut x_unreach_none, mut x_unreach_ok) = (0, 0, 0, 0);
        let reach_cache: Vec<Vec<bool>> = (0..nav.areas.len()).map(|a| reachable(&nav, a)).collect();
        let mut x_none_examples = Vec::new();
        for _ in 0..1000 {
            let a = non_empty[rng.next() as usize % non_empty.len()];
            let b = non_empty[rng.next() as usize % non_empty.len()];
            if a == b {
                continue;
            }
            let p = samples[a][rng.next() as usize % samples[a].len()];
            let q = samples[b][rng.next() as usize % samples[b].len()];
            let link_reach = reach_cache[a][b];
            match nav.find_path(a, p, b, q) {
                Some(path) => {
                    let (pf, hf) = check_path_strict(&nav, &path).unwrap_or_else(|e| panic!("{name}: {e}"));
                    poly_f += pf;
                    half_f += hf;
                    if link_reach {
                        x_reach_ok += 1;
                    } else {
                        x_unreach_ok += 1;
                    }
                }
                None => {
                    if link_reach {
                        x_reach_none += 1;
                        if x_none_examples.len() < 3 {
                            x_none_examples.push((a, p, b, q));
                        }
                    } else {
                        x_unreach_none += 1;
                    }
                }
            }
        }

        total_poly_fail += poly_f;
        total_half_fail += half_f;
        total_false_reachable += x_reach_none;
        total_unreach_ok += x_unreach_none;
        total_unreach_unexpected += x_unreach_ok;

        println!(
            "{name:12}: same(ok={same_ok:3}, none={same_none:2}) cross_reach(ok={x_reach_ok:3}, none={x_reach_none:2}) cross_unreach(none={x_unreach_none:3}, unexpected_ok={x_unreach_ok}) | poly_fail={poly_f} half_fail={half_f}"
        );
        for (a, p, q) in &same_none_examples {
            let ar = &nav.areas[*a];
            let p_free = ar.point_free(*p, nav.half);
            let q_free = ar.point_free(*q, nav.half);
            let direct = ar.segment_free(*p, *q, nav.half);
            let p_wps: Vec<usize> = ar.waypoints.iter().enumerate().filter(|&(_, &w)| ar.segment_free(*p, w, nav.half)).map(|(i,_)| i).collect();
            let q_wps: Vec<usize> = ar.waypoints.iter().enumerate().filter(|&(_, &w)| ar.segment_free(*q, w, nav.half)).map(|(i,_)| i).collect();
            let nf_p = ar.nearest_free(*p, nav.half, 16);
            let nf_q = ar.nearest_free(*q, nav.half, 24);
            // BFS inside ar.adj from p_wps to see how many wps and if any q_wps are reachable
            let mut seen_wp = HashSet::new();
            let mut st = p_wps.clone();
            for &w in &st { seen_wp.insert(w); }
            while let Some(u) = st.pop() {
                for &(v, _) in &ar.adj[u] {
                    if seen_wp.insert(v as usize) {
                        st.push(v as usize);
                    }
                }
            }
            let overlap = q_wps.iter().any(|w| seen_wp.contains(w));
            println!("    same-none area {a}: {p:?}->{q:?} p_free={p_free} q_free={q_free} direct={direct} p_wps={p_wps:?} q_wps={q_wps:?} (seen_from_p={}, total_wps={}, overlap={overlap}) nf_p={nf_p:?} nf_q={nf_q:?}", seen_wp.len(), ar.waypoints.len());
            for &wi in &p_wps {
                println!("      p_wp[{wi}]={:?} deg={}", ar.waypoints[wi], ar.adj[wi].len());
            }
            for &wi in &q_wps {
                println!("      q_wp[{wi}]={:?} deg={}", ar.waypoints[wi], ar.adj[wi].len());
            }
        }
        if !x_none_examples.is_empty() {
            for (a, p, b, q) in &x_none_examples {
                println!("    reach-fail example: area {a} {p:?} -> area {b} {q:?}");
            }
        }
    }

    println!(
        "\nTOTALS: poly_fail={total_poly_fail}, half_fail={total_half_fail}, link_reach_but_no_path={total_false_reachable}, unreach_ok={total_unreach_ok}, unreach_unexpected={total_unreach_unexpected}"
    );

    // Check group_targets staying inside area and reachable
    println!("\n=== 3. Check group_targets & jump links ===");
    let mut gt_outside = 0;
    for name in LEVELS {
        let rhp = gd.read(&["DATA", "Levels", &format!("{name}.rhp")]).unwrap();
        let lv = Level::parse(&rhp).unwrap();
        let nav = NavMesh::build(&lv, &rhp).unwrap();
        for a in 0..nav.areas.len() {
            if let Some(p) = random_free(&nav, a, &mut rng) {
                let ts = group_targets(&nav, a, p, 5);
                for &(ta, tp) in &ts {
                    if !nav.areas[ta].point_free(tp, nav.half) {
                        gt_outside += 1;
                    }
                }
            }
        }
        // Check jump links: verify a.pos and b.pos against area polygons
        let mut jump_bad_end = 0;
        for l in &nav.links {
            if matches!(l.kind, LinkKind::Jump { .. }) {
                if !nav.areas[l.a.area].contains(l.a.pos) || !nav.areas[l.b.area].contains(l.b.pos) {
                    jump_bad_end += 1;
                }
            }
        }
        if jump_bad_end > 0 {
            println!("  {name}: {jump_bad_end} jump links have endpoints outside area polygon");
        }
    }
    println!("  group_targets non-free count: {gt_outside}");
}
