//! What moves: animals, flags, carts, rolling logs and falling rocks. Thousands of frames, too many to paint. Drawn from the HD pack if there is one,
//! whatever its options say, with a softened outline.

use crate::formats::bank::SpriteBank;
use crate::{hdcharacters, hdpack};
use std::ops::RangeInclusive;

/// Bank frames of butterflies, hens, cows and their flies, ducks, pigs, pigeons, frogs and crows, and of flags, carts,
/// rolling logs and falling rocks: the day's, up to [`LAST_BY_DAY`], then those for fog and night [data].
const FRAMES: [RangeInclusive<u32>; 36] = [
    0..=1393, 1425..=2414, 2543..=2602, 2720..=2839, 3297..=3662, 3895..=4159, 4313..=4372, 4548..=4578, 4870..=4904,
    4926..=4970, 5068..=5552, 5728..=6024, 7159..=7248, 7601..=7700, 8168..=8203, 8240..=8276, 8601..=8646,
    8693..=8729, 9496..=9515, 9617..=9982, 12594..=12653, 12940..=12999, 13175..=13205, 13497..=13531, 13553..=13597,
    13761..=13850, 14280..=14299, 14401..=14682, 14687..=14770, 14868..=14927, 15502..=15867, 16253..=16312,
    16779..=16813, 16835..=16879, 17154..=17243, 17673..=17692,
];
const LAST_BY_DAY: u32 = 9982;

pub(in crate::render) fn has(frame: u32) -> bool {
    FRAMES.iter().any(|r| r.contains(&frame))
}

/// Whether it was made for daylight. Where a town has no other, the original shows it as it is in fog and at night;
/// here it gets the tint of the people.
pub(in crate::render) fn by_day(frame: u32) -> bool {
    frame <= LAST_BY_DAY
}

/// The frame at twice its size, if the pack has it.
pub(in crate::render) fn doubled(bank: &SpriteBank, frame: u32) -> Option<(u32, u32, Vec<u16>)> {
    hdpack::default_root().and_then(|root| hdcharacters::load(&root, bank, frame).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::rhs::Rhs;
    use crate::gamedata::test_game_data;

    #[test]
    fn the_frames_are_all_that_moves_and_nothing_else() {
        const NAMES: [&str; 14] = ["papillon", "poule", "vache", "mouches", "canard", "cochon", "pigeon", "grenouille", "corbeau", "drapeau",
            "chariot", "rocher01_b", "buche01_b", "buches01_b"];
        let Some(gd) = test_game_data() else { return };
        let mut seen = 0;
        for time in ["Day", "Fog", "Night"] {
            for file in std::fs::read_dir(gd.find(&["DATA", "Animations", time]).unwrap()).unwrap().flatten() {
                let Ok(rhs) = Rhs::parse(&std::fs::read(file.path()).unwrap()) else { continue };
                for o in &rhs.objects {
                    let name = o.name.to_lowercase();
                    let moves = NAMES.iter().any(|n| name.contains(n));
                    for f in o.groups.iter().flat_map(|g| &g.frames) {
                        assert_eq!(has(f.bank_frame), moves, "{time} {name} {}", f.bank_frame);
                        assert!(!moves || by_day(f.bank_frame) == (time == "Day"), "{time} {name} {}", f.bank_frame);
                        seen += usize::from(moves);
                    }
                }
            }
        }
        assert!(seen > 5000, "{seen}");
    }
}
