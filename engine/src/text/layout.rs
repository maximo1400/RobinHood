//! Pure-Rust word wrapping and measurement for [`BitmapFont`].

use crate::formats::bfn::BitmapFont;

/// Break `text` into lines that fit within `max_width` pixels using `font`.
///
/// Respects explicit `\n` (and `\r\n`) line breaks and wraps on ASCII spaces; a single word wider
/// than `max_width` is split by characters so it still stays inside the box.
pub fn wrap_text(font: &BitmapFont, text: &str, max_width: i32) -> Vec<String> {
    if max_width <= 0 {
        return text.split('\n').map(|s| s.trim_end_matches('\r').to_string()).collect();
    }
    let space_w = font.advance(' ');
    let mut lines = Vec::new();
    for raw_para in text.split('\n') {
        let para = raw_para.trim_end_matches('\r');
        if para.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        let mut cur_w = 0i32;
        for word in para.split(' ') {
            if word.is_empty() {
                if !cur.is_empty() && cur_w + space_w <= max_width {
                    cur.push(' ');
                    cur_w += space_w;
                }
                continue;
            }
            let ww = font.measure_line(word);
            if cur.is_empty() {
                if ww <= max_width {
                    cur.push_str(word);
                    cur_w = ww;
                } else {
                    push_broken_word(font, word, max_width, &mut lines, &mut cur, &mut cur_w);
                }
            } else if cur_w + space_w + ww <= max_width {
                cur.push(' ');
                cur.push_str(word);
                cur_w += space_w + ww;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur_w = 0;
                if ww <= max_width {
                    cur.push_str(word);
                    cur_w = ww;
                } else {
                    push_broken_word(font, word, max_width, &mut lines, &mut cur, &mut cur_w);
                }
            }
        }
        lines.push(cur);
    }
    lines
}

fn push_broken_word(
    font: &BitmapFont,
    word: &str,
    max_width: i32,
    lines: &mut Vec<String>,
    cur: &mut String,
    cur_w: &mut i32,
) {
    for ch in word.chars() {
        let cw = font.advance(ch);
        if !cur.is_empty() && *cur_w + cw > max_width {
            lines.push(std::mem::take(cur));
            *cur_w = 0;
        }
        cur.push(ch);
        *cur_w += cw;
    }
}

/// Measure total height of `lines` rendered with `font` and `line_gap`.
pub fn block_height(font: &BitmapFont, line_count: usize, line_gap: i32) -> i32 {
    if line_count == 0 {
        return 0;
    }
    let lh = font.height as i32;
    line_count as i32 * lh + (line_count as i32 - 1) * line_gap
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formats::bfn::BitmapFont;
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
            assert!(
                font.measure_line(line) <= 300,
                "line {:?} exceeded 300px: {}",
                line,
                font.measure_line(line)
            );
        }
    }
}
