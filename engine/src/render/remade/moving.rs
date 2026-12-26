//! What moves or turns, and signs and targets: thousands of frames, too many to paint. Drawn from the HD pack if there
//! is one, whatever its options say, with a softened outline.

use crate::formats::bank::SpriteBank;
use crate::formats::{KEY_SHADOW, KEY_TRANSPARENT, KEY_TRANSPARENT_ALT, rgb565_to_rgb888};
use crate::{hdcharacters, hdpack, occlusion};
use std::ops::RangeInclusive;

/// Bank frames of butterflies, hens, cows and their flies, ducks, pigs, pigeons, frogs, crows and woodpeckers, of flags,
/// carts, rolling logs, falling rocks and windmills, of torches, braziers, cages, signs, a rope and what is shot at: the
/// day's, up to [`LAST_BY_DAY`], then those for fog and night, and some twice more among the characters [data].
#[rustfmt::skip]
const FRAMES: [RangeInclusive<u32>; 40] = [
    0..=2445, 2522..=2602, 2720..=2839, 3257..=3662, 3895..=4159, 4278..=4372, 4548..=4578, 4790..=4819, 4870..=4970,
    5068..=5552, 5728..=6040, 7101..=7132, 7143..=7250, 7601..=7700, 8168..=8203, 8240..=8276, 8601..=8646, 8693..=8729,
    9069..=9089, 9496..=9515, 9617..=9982, 12573..=12653, 12905..=12999, 13175..=13205, 13417..=13446, 13497..=13597,
    13712..=13752, 13761..=13873, 14280..=14299, 14401..=14682, 14687..=14770, 14847..=14927, 15462..=15867,
    16218..=16312, 16699..=16728, 16779..=16879, 16978..=17114, 17122..=17266, 17673..=17692, 387_641..=387_733,
];
const LAST_BY_DAY: u32 = 9982;

pub(in crate::render) fn has(frame: u32) -> bool {
    FRAMES.iter().any(|r| r.contains(&frame))
}

/// Whether it was made for daylight. Where a town has no other, the original shows it as it is in fog and at night;
/// here it gets [`dimmed`].
pub(in crate::render) fn by_day(frame: u32) -> bool {
    frame <= LAST_BY_DAY
}

/// A daylight colour in fog or at night. Unlike the tint of the people it leaves black nearly black: these pictures
/// have their shadow painted in, which would become paler than the ground.
pub(in crate::render) fn dimmed(c: u16, mode: u32) -> u16 {
    // Share of each colour kept, in percent, and the haze added.
    let (keep, haze): ([u32; 3], [u32; 3]) = match mode {
        occlusion::MODE_FOG => ([68; 3], [27, 23, 27]),
        occlusion::MODE_NIGHT => ([55, 60, 75], [0; 3]),
        _ => return c,
    };
    if matches!(c, KEY_TRANSPARENT | KEY_TRANSPARENT_ALT | KEY_SHADOW) {
        return c;
    }
    let rgb = rgb565_to_rgb888(c);
    let [r, g, b] = std::array::from_fn(|i| (u32::from(rgb[i]) * keep[i] / 100 + haze[i]) as u8);
    // Pure green and blue are the keys: a colour that comes out as one stays what it was.
    let out = occlusion::rgb565(r, g, b);
    if matches!(out, KEY_TRANSPARENT | KEY_TRANSPARENT_ALT | KEY_SHADOW) { c } else { out }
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
        const NAMES: [&str; 25] = ["papillon", "poule", "vache", "mouches", "canard", "cochon", "pigeon", "grenouille", "corbeau", "drapeau",
            "chariot", "rocher01_b", "buche01_b", "buches01_b",
            "picvert", "moulin", "torche", "brasero", "cage", "panneau", "cible", "targets", "cordeeglise", "target_mat", "fleche"];
        let Some(gd) = test_game_data() else { return };
        let mut seen = 0;
        for time in ["Day", "Fog", "Night"] {
            for file in std::fs::read_dir(gd.find(&["DATA", "Animations", time]).unwrap()).unwrap().flatten() {
                // A person.
                if file.file_name().to_string_lossy().contains("SickChild") {
                    continue;
                }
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

    #[test]
    fn dimmed_shadows_stay_dark_and_clear_stays_clear() {
        for mode in [occlusion::MODE_FOG, occlusion::MODE_NIGHT] {
            assert!(rgb565_to_rgb888(dimmed(0, mode)).iter().all(|v| *v < 0x25));
            let [r, _, _] = rgb565_to_rgb888(dimmed(0xffff, mode));
            assert!((130..220).contains(&r));
            assert_eq!(dimmed(KEY_TRANSPARENT, mode), KEY_TRANSPARENT);
        }
        assert_eq!(dimmed(0x1234, 0), 0x1234);
    }
}
