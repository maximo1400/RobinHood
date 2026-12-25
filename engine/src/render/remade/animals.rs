//! Animals and butterflies: some thousands of small frames, too many to paint. Drawn from the HD pack if there is one,
//! whatever its options say, with a softened outline.

use crate::formats::bank::SpriteBank;
use crate::{hdcharacters, hdpack};
use std::ops::RangeInclusive;

/// Bank frames of butterflies, hens, cows and their flies, ducks, pigs, pigeons, frogs and crows: the day's, up to
/// [`LAST_BY_DAY`], then those for fog and night [data].
const FRAMES: [RangeInclusive<u32>; 13] = [
    1097..=1393, 1425..=2414, 2720..=2839, 3327..=3662, 3895..=4159, 4548..=4578, 5068..=5532, 5728..=6024, 9617..=9982,
    13175..=13205, 14401..=14682, 14687..=14770, 15532..=15867,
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
    fn the_frames_are_all_animals_and_nothing_else() {
        const NAMES: [&str; 9] = ["papillon", "poule", "vache", "mouches", "canard", "cochon", "pigeon", "grenouille", "corbeau"];
        let Some(gd) = test_game_data() else { return };
        let mut seen = 0;
        for time in ["Day", "Fog", "Night"] {
            for file in std::fs::read_dir(gd.find(&["DATA", "Animations", time]).unwrap()).unwrap().flatten() {
                let Ok(rhs) = Rhs::parse(&std::fs::read(file.path()).unwrap()) else { continue };
                for o in &rhs.objects {
                    let name = o.name.to_lowercase();
                    let animal = NAMES.iter().any(|n| name.contains(n));
                    for f in o.groups.iter().flat_map(|g| &g.frames) {
                        assert_eq!(has(f.bank_frame), animal, "{time} {name} {}", f.bank_frame);
                        assert!(!animal || by_day(f.bank_frame) == (time == "Day"), "{time} {name} {}", f.bank_frame);
                        seen += usize::from(animal);
                    }
                }
            }
        }
        assert!(seen > 3000, "{seen}");
    }
}
