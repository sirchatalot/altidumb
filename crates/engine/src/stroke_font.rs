//! Letters made of lines, for board text.
//!
//! The letters are our own, drawn on a grid of 6 units from baseline to capital height. Their
//! widths follow measurements of centered labels in real boards, where a letter with its gap takes
//! about as much room as the text is high.

/// Units from the baseline to the top of a capital.
const HEIGHT: f32 = 6.0;
/// Units between letters.
const GAP: f32 = 2.0;
/// Lines of text are this far apart, as a multiple of the text height.
const LINE_SPACING: f32 = 1.6;

/// Width, then lines. Each pair of digits is a point: X, then Y with the baseline at 2, the top of
/// a small letter at 6 and the top of a capital at 8. Semicolons lift the pen.
fn glyph(letter: char) -> Option<(f32, &'static str)> {
    Some(match letter {
        ' ' => (4.0, ""),
        'A' => (4.0, "0206284642;0444"),
        'B' => (4.0, "02083847463505;3544433202"),
        'C' => (4.0, "4738180703123243"),
        'D' => (4.0, "02082846442202"),
        'E' => (4.0, "42020848;0535"),
        'F' => (4.0, "020848;0535"),
        'G' => (4.0, "473818070312324345;4525"),
        'H' => (4.0, "0208;4248;0545"),
        'I' => (2.0, "0222;1218;0828"),
        'J' => (3.0, "3833221203"),
        'K' => (4.0, "0208;4804;1542"),
        'L' => (4.0, "080242"),
        'M' => (4.0, "0208254842"),
        'N' => (4.0, "02084248"),
        'O' | '0' => (4.0, "180703123243473818"),
        'P' => (4.0, "02083847463505"),
        'Q' => (4.0, "180703123243473818;2442"),
        'R' => (4.0, "02083847463505;2542"),
        'S' => (4.0, "473818070615354443321203"),
        'T' => (4.0, "2228;0848"),
        'U' => (4.0, "080312324348"),
        'V' => (4.0, "082248"),
        'W' => (4.0, "0812253248"),
        'X' => (4.0, "0248;0842"),
        'Y' => (4.0, "082548;2522"),
        'Z' => (4.0, "08480242"),
        '1' => (2.0, "071812;0222"),
        '2' => (4.0, "07183847460242"),
        '3' => (4.0, "071838474635;15354443321203"),
        '4' => (4.0, "32380444"),
        '5' => (4.0, "480805354443321203"),
        '6' => (4.0, "473818070312324344351504"),
        '7' => (4.0, "084822"),
        '8' => (4.0, "15060718384746351504031232434435"),
        '9' => (4.0, "031232434738180706153546"),
        'a' => (3.0, "3632;3526160503122233"),
        'b' => (3.0, "0802;0516263533221203"),
        'c' => (3.0, "3526160503122233"),
        'd' => (3.0, "3832;3526160503122233"),
        'e' => (3.0, "043435261605031232"),
        'f' => (2.0, "28181712;0626"),
        'g' => (3.0, "36312010;3526160503122233"),
        'h' => (3.0, "0802;0516263532"),
        'i' => (0.0, "0206;0808"),
        'j' => (1.0, "161100;1818"),
        'k' => (3.0, "0802;3603;1432"),
        'l' => (0.0, "0802"),
        'm' => (4.0, "0206;05162522;25364542"),
        'n' => (3.0, "0206;0516263532"),
        'o' => (3.0, "160503122233352616"),
        'p' => (3.0, "0600;0516263533221203"),
        'q' => (3.0, "3630;3526160503122233"),
        'r' => (2.0, "0206;051626"),
        's' => (3.0, "35261605142433221203"),
        't' => (2.0, "181322;0626"),
        'u' => (3.0, "0603122233;3632"),
        'v' => (4.0, "062246"),
        'w' => (4.0, "0612243246"),
        'x' => (3.0, "0632;0236"),
        'y' => (4.0, "0622;4610"),
        'z' => (3.0, "06360232"),
        '.' => (0.0, "0202"),
        ',' => (1.0, "1201"),
        ':' => (0.0, "0202;0505"),
        ';' => (1.0, "1201;1515"),
        '!' => (0.0, "0804;0202"),
        '?' => (3.0, "07182837362514;1212"),
        '"' => (2.0, "0806;2826"),
        '\'' => (0.0, "0806"),
        '`' => (1.0, "0817"),
        '#' => (4.0, "1218;3238;0444;0646"),
        '$' => (4.0, "46371706153544331304;2822"),
        '%' => (4.0, "0248;0707;4343"),
        '&' => (4.0, "4206071827260403122244"),
        '(' => (1.0, "18060412"),
        ')' => (1.0, "08161402"),
        '[' => (1.0, "18080212"),
        ']' => (1.0, "08181202"),
        '{' => (2.0, "28171605141322"),
        '}' => (2.0, "08171625141302"),
        '*' => (4.0, "2327;0446;0644"),
        '+' => (4.0, "0545;2327"),
        '-' => (3.0, "0535"),
        '=' => (3.0, "0434;0636"),
        '<' => (3.0, "370533"),
        '>' => (3.0, "073503"),
        '/' => (3.0, "0238"),
        '\\' => (3.0, "0832"),
        '|' => (0.0, "0800"),
        '^' => (2.0, "071827"),
        '~' => (4.0, "05163445"),
        '_' => (4.0, "0141"),
        '@' => (4.0, "35261514233436344447381807031242"),
        '\u{b5}' | '\u{3bc}' => (3.0, "0600;0603122233;3632"),
        '\u{3a9}' | '\u{2126}' => (4.0, "021214060718384746343242"),
        '\u{b0}' => (2.0, "1807162718"),
        '\u{b1}' => (4.0, "0646;2428;0343"),
        _ => return None,
    })
}

/// Text cut into lines, with the bottom left of its box at (0, 0).
pub(crate) struct Strokes {
    pub lines: Vec<Vec<[f32; 2]>>,
}

/// Lays out `text` with capitals `height` high. `None` if a letter isn't in the font.
pub(crate) fn layout(text: &str, height: f32) -> Option<Strokes> {
    let unit = height / HEIGHT;
    let rows: Vec<_> = text.split('\n').map(|r| r.trim_end_matches('\r')).collect();
    let mut lines = Vec::new();
    for (row, content) in rows.iter().enumerate() {
        let mut x = 0.0;
        let y = (rows.len() - 1 - row) as f32 * height * LINE_SPACING;
        for letter in content.chars() {
            let (advance, strokes) = glyph(letter)?;
            for stroke in strokes.split(';').filter(|s| !s.is_empty()) {
                let digits: Vec<_> = stroke.bytes().filter(u8::is_ascii_digit).collect();
                let points = digits.as_chunks::<2>().0.iter().map(|p| {
                    let (px, py) = (f32::from(p[0] - b'0'), f32::from(p[1] - b'0') - 2.0);
                    [(x + px) * unit, y + py * unit]
                });
                lines.push(points.collect());
            }
            x += advance + GAP;
        }
    }
    Some(Strokes { lines })
}

/// How wide a line of text is. Letters that aren't in the font count as wide ones.
pub(crate) fn width(text: &str, height: f64) -> f64 {
    let letters = text
        .chars()
        .map(|l| glyph(l).map_or(4.0, |(width, _)| width) + GAP);
    f64::from((letters.sum::<f32>() - GAP).max(0.0) / HEIGHT) * height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_printable_letter_is_drawn_inside_its_width() {
        for letter in ('!'..='~').chain("\u{b5}\u{3a9}\u{b0}\u{b1}".chars()) {
            let (width, strokes) = glyph(letter).unwrap_or_else(|| panic!("{letter} is missing"));
            let digits: Vec<_> = strokes.bytes().filter(u8::is_ascii_digit).collect();
            assert!(!digits.is_empty() && digits.len() % 2 == 0, "{letter}");
            for point in digits.chunks(2) {
                assert!(f32::from(point[0] - b'0') <= width, "{letter} is too wide");
                assert!(point[1] <= b'8', "{letter} is too high");
            }
        }
    }

    #[test]
    fn sizes_follow_the_text_height() {
        let top = |text| {
            let strokes = layout(text, 60.0).unwrap();
            strokes
                .lines
                .iter()
                .flatten()
                .fold(0.0f32, |top, p| top.max(p[1]))
        };
        assert_eq!(top("H"), 60.0);
        assert_eq!(top("H\r\nH"), 60.0 * (1.0 + LINE_SPACING));
        assert!(layout("\u{4e2d}", 60.0).is_none());
    }
}
