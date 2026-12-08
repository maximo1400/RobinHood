use rhviewer::formats::level::Level;
use rhviewer::nav::{NavMesh, LinkKind};
fn main() {
    let gd = rhviewer::gamedata::test_game_data().unwrap();
    for name in ["derby","leicester","lincoln","nottingham","york","sherwood","Croisement01","Croisement02","Croisement03"] {
        let rhp = gd.read(&["DATA","Levels",&format!("{name}.rhp")]).unwrap();
        let lv = Level::parse(&rhp).unwrap();
        let nav = NavMesh::build(&lv, &rhp).unwrap();
        let mut di = 0usize;
        for (bi, b) in lv.buildings.iter().enumerate() {
            if !b.is_building { di += b.doors.len(); continue; }
            let mut row = Vec::new();
            for d in &b.doors {
                let l = nav.door_links[di];
                let desc = match l { None => "none".to_string(), Some(li) => { let k=&nav.links[li]; format!("{:?} a{}->b{}{}", k.kind, k.a.area, k.b.area, if nav.areas[k.b.area].interior {"(INT)"} else {""}) } };
                row.push(format!("door{di} t{} A({},{} a{} l{}) B({},{} a{} l{}) => {desc}", d.kind, d.a.0.0, d.a.0.1, d.a.1, d.a.2, d.b.0.0, d.b.0.1, d.b.1, d.b.2));
                di += 1;
            }
            println!("{name} bldg{bi} ndoors={}", b.doors.len());
            for r in row { println!("   {r}"); }
        }
    }
}
