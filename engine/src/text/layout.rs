//! Pure-Rust word wrapping and measurement for [`BitmapFont`].

use crate::formats::bfn::BitmapFont;

pub fn wrap_text(font: &BitmapFont, text: &str, max_width: i32) -> Vec<String> {
    let paragraphs = text.split('\n').map(|s| s.trim_end_matches('\r'));
    if max_width <= 0 {
        return paragraphs.map(str::to_string).collect();
    }
    let space_w = font.advance(' ');
    let mut lines = Vec::new();
    for para in paragraphs {
        let mut cur = String::new();
        let mut cur_w = 0;
        for word in para.split(' ') {
            let word_w = font.measure_line(word);
            if !cur.is_empty() {
                if cur_w + space_w + word_w <= max_width {
                    cur.push(' ');
                    cur.push_str(word);
                    cur_w += space_w + word_w;
                    continue;
                }
                // A space that does not fit is dropped.
                if word.is_empty() {
                    continue;
                }
                lines.push(std::mem::take(&mut cur));
                cur_w = 0;
            }
            if word_w <= max_width {
                cur.push_str(word);
                cur_w = word_w;
                continue;
            }
            for ch in word.chars() {
                let w = font.advance(ch);
                if !cur.is_empty() && cur_w + w > max_width {
                    lines.push(std::mem::take(&mut cur));
                    cur_w = 0;
                }
                cur.push(ch);
                cur_w += w;
            }
        }
        lines.push(cur);
    }
    lines
}

/// Height of `lines` lines with `gap` pixels between them.
pub fn block_height(font: &BitmapFont, lines: usize, gap: i32) -> i32 {
    (lines as i32 * (font.height as i32 + gap) - gap).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gamedata::test_game_data;

    #[test]
    fn wraps_long_briefing_lines() {
        let Some(gd) = test_game_data() else { return };
        let data = gd.read(&["DATA", "Interface", "Fonts", "Scroll.bfn"]).unwrap();
        let font = BitmapFont::parse(&data).unwrap();
        let sample = "Godwin wants Robin to help him take control of Lincoln again. \
                      This will not be an easy task, but without that castle, \
                      the vassals who are loyal to Richard have no chance!";
        let lines = wrap_text(&font, sample, 300);
        assert!(lines.len() >= 3);
        for line in &lines {
            assert!(font.measure_line(line) <= 300, "{line:?}");
        }
    }
}
