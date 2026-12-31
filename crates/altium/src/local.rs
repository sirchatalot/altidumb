//! Which 8-bit encoding a text without a mark was written in. Old files have texts in the encoding of the machine that
//! wrote them, and don't say which one that was, so it has to be seen from the text itself.
//!
//! Chinese, Korean, Russian, Ukrainian and Japanese are found. What could be anything stays Windows-1252, as most files
//! have it. Standard Korean syllables share bytes with common Chinese characters, so Korean is chosen when the active
//! language is Korean.

use std::sync::atomic::{AtomicBool, Ordering};

use encoding_rs::{EUC_KR, Encoding, GBK, SHIFT_JIS, WINDOWS_1251, WINDOWS_1252};

static PREFER_KOREAN: AtomicBool = AtomicBool::new(false);

/// Prefer Korean (EUC-KR) over Chinese (GBK) for ambiguous 8-bit bytes in legacy files.
pub fn set_prefer_korean(prefer: bool) {
    PREFER_KOREAN.store(prefer, Ordering::Relaxed);
}

/// The encoding that a text was most likely written in.
pub fn guess(bytes: &[u8]) -> &'static Encoding {
    guess_with(bytes, PREFER_KOREAN.load(Ordering::Relaxed))
}

/// The same, with an explicit Korean preference for ambiguous bytes.
pub fn guess_with(bytes: &[u8], prefer_korean: bool) -> &'static Encoding {
    let is_chinese = is_chinese(bytes);
    let is_korean = prefer_korean && is_korean(bytes);
    match cyrillic(bytes) {
        Cyrillic::Surely => WINDOWS_1251,
        Cyrillic::Maybe if !is_chinese && !is_korean => WINDOWS_1251,
        _ if is_korean => EUC_KR,
        _ if is_chinese => GBK,
        _ if is_japanese(bytes) => SHIFT_JIS,
        _ => WINDOWS_1252,
    }
}

/// A text as old files have it.
#[derive(Debug, Clone)]
pub struct Old {
    pub bytes: Vec<u8>,
    encoding: &'static Encoding,
}

impl Old {
    /// Another text in the same encoding.
    pub fn encode(&self, text: &str) -> Vec<u8> {
        self.encoding.encode(text).0.into_owned()
    }
}

/// How a text can stand in old files, in each encoding that it is read in again.
pub fn encode(text: &str) -> Vec<Old> {
    encode_with(text, PREFER_KOREAN.load(Ordering::Relaxed))
}

fn encode_with(text: &str, prefer_korean: bool) -> Vec<Old> {
    let encoded = [GBK, EUC_KR, WINDOWS_1251, SHIFT_JIS]
        .into_iter()
        .filter_map(|encoding| {
            let (bytes, _, has_others) = encoding.encode(text);
            let bytes = bytes.into_owned();
            (!has_others && guess_with(&bytes, prefer_korean) == encoding)
                .then_some(Old { bytes, encoding })
        });
    encoded.collect()
}

/// All bytes above ASCII have to form pairs, and at least two of the pairs have to be common characters (the first level
/// of GB 2312, which is in the order of pronunciation). In Windows-1252 that would be four accented letters or signs in
/// pairs, all from a small range.
fn is_chinese(bytes: &[u8]) -> bool {
    let mut common = 0;
    let mut rest = bytes;
    while let Some((&first, after)) = rest.split_first() {
        rest = after;
        if first.is_ascii() {
            continue;
        }
        let Some((&second, after)) = rest.split_first() else {
            return false;
        };
        rest = after;
        match (first, second) {
            (0xB0..=0xD7, 0xA1..=0xFE) => common += 1,
            // Punctuation, full-width letters, and less common characters.
            (0xA1..=0xA3 | 0xD8..=0xF7, 0xA1..=0xFE) => {}
            _ => return false,
        }
    }
    common >= 2
}

enum Cyrillic {
    No,
    /// It looks like words, but it could be Chinese by chance.
    Maybe,
    /// Its letters also follow each other as they do in real words.
    Surely,
}

/// Letters that often follow each other in Russian and Ukrainian.
const PAIRS: &str = "ст пр тр ер ор ен ан но на то ко ка ра ро ре ри ли ло ла ль ни не ос ол од от ов по пе па та те ти \
    ть до да де ди во ва ве ви се си со сх ма ме ми мо об ок он ом ел ем ес ет ей ав ал ам ар ас ат ак ад из ил им ин ис \
    ит ик ии ия ие ый ая ой ое ые ых ны ры ты вы бы ся ск кт нт нс нд рт рм рн рв рк лю бл бо ба бе бу гр го га гн зе за \
    зо зи зъ ъе ъё фи фо кв вх хо ход жд же жи ше чи че ча чн ци це ще щи ус ут ум ул ук ун ур уд ую яж як ят яз эл ле \
    кл кр кс сл см сп св зн зр др дв бр вл вр ві рі ні ті пі лі мі ді сі кі хі ід ір іс ін ія ії ів ік іл єм ек эк кн пк \
    лк оз оп ог ож ьн ьт лл нн сс зе ем мл шт та аб ка ат ту уш шк ап по ке ув";

/// Units, which have no vowels or are written in their own way.
const UNITS: [&str; 11] = [
    "МГц", "кГц", "ГГц", "мкФ", "мкГн", "мГн", "нГн", "кОм", "МОм", "мВт", "кВт",
];

/// Whether all that isn't ASCII is whole words of Cyrillic letters, written small, large, or with a capital first.
/// Accented letters of other languages stand between plain ones.
fn cyrillic(bytes: &[u8]) -> Cyrillic {
    let text = WINDOWS_1251.decode_without_bom_handling(bytes).0;
    let is_letter = |c: char| matches!(c, 'А'..='я') || "ЁёІіЇїЄєҐґ".contains(c);
    let mut words = 0;
    let mut is_sure = true;
    let pieces = text.split(|c: char| !is_letter(c));
    for piece in pieces.filter(|w| !w.is_empty() && !UNITS.contains(w)) {
        let letters: Vec<char> = piece.chars().collect();
        let small: Vec<char> = piece.to_lowercase().chars().collect();
        let is_written = letters[1..] == small[1..] || piece.to_uppercase() == piece;
        if !is_written {
            return Cyrillic::No;
        }
        if letters.len() < 3 {
            continue;
        }
        let vowels = small
            .iter()
            .filter(|c| "аеиоуыэюяёіїє".contains(**c))
            .count();
        let has = |some: &str| small.iter().any(|c| some.contains(*c));
        if vowels == 0 || vowels == small.len() || has("ыэъё") && has("іїєґ") {
            return Cyrillic::No;
        }
        let known = |pair: &&[char]| {
            PAIRS
                .split_whitespace()
                .any(|p| p.chars().eq(pair.iter().copied()))
        };
        let known = small.windows(2).filter(known).count();
        is_sure &= known * 10 >= (small.len() - 1) * 6;
        words += 1;
    }
    let mut others = 0;
    let mut following = text.chars().skip(1);
    for sign in text.chars() {
        let next = following.next();
        match sign {
            _ if sign.is_ascii() || is_letter(sign) => continue,
            '«' | '»' | '–' | '—' | '“' | '”' | '„' | '…' | '\u{a0}' => {}
            // They belong to numbers.
            '°' | '±' | 'µ' | '№' if !next.is_some_and(is_letter) => {}
            _ => return Cyrillic::No,
        }
        others += 1;
    }
    match words {
        0 => Cyrillic::No,
        _ if is_sure && others == 0 => Cyrillic::Surely,
        _ => Cyrillic::Maybe,
    }
}

/// Whether the bytes are pairs as in Shift JIS, with at least two characters in a row. They have to be letters or common
/// characters, because Altium itself puts single signs from the same range between the parts of a parameter.
fn is_japanese(bytes: &[u8]) -> bool {
    let (_, has_errors) = SHIFT_JIS.decode_without_bom_handling(bytes);
    if has_errors {
        return false;
    }
    let mut in_row = 0;
    let mut longest = 0;
    let mut rest = bytes;
    while let Some((&first, after)) = rest.split_first() {
        rest = after;
        match first {
            0x81..=0x9F | 0xE0..=0xEF => {
                rest = rest.get(1..).unwrap_or_default();
                in_row += usize::from(matches!(first, 0x82 | 0x83 | 0x88..=0x8D | 0x8F..=0x97));
                longest = longest.max(in_row);
            }
            // Letters of half the width stand where other languages have accented ones.
            0xA1..=0xDF => return false,
            _ => in_row = 0,
        }
    }
    longest >= 2
}

/// Whether all bytes above ASCII form EUC-KR pairs (`0xA1..=0xFE`) with at least two Hangul syllables.
/// Restricting both bytes to `0xA1..=0xFE` prevents ASCII sequences after Latin-1 signs (like `°C`)
/// from being mistaken for CP949 Hangul.
fn is_korean(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while let Some((&first, after)) = rest.split_first() {
        rest = after;
        if first.is_ascii() {
            continue;
        }
        let Some((&second, after)) = rest.split_first() else {
            return false;
        };
        rest = after;
        if !matches!((first, second), (0xA1..=0xFE, 0xA1..=0xFE)) {
            return false;
        }
    }
    let (decoded, has_errors) = EUC_KR.decode_without_bom_handling(bytes);
    if has_errors {
        return false;
    }
    decoded
        .chars()
        .filter(|c| matches!(*c, '\u{AC00}'..='\u{D7A3}'))
        .count()
        >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, encoding: &'static Encoding) -> String {
        let (bytes, _, has_others) = encoding.encode(text);
        assert!(!has_others, "{text}");
        let guessed = guess(&bytes);
        guessed.decode_without_bom_handling(&bytes).0.into_owned()
    }

    #[test]
    fn russian_and_ukrainian() {
        for text in [
            "Резистор",
            "КОНДЕНСАТОР",
            "Диод",
            "ДИОД",
            "Лист",
            "ЛИСТ",
            "РАЗЪЕМ",
            "№ докум.",
            "Разраб.",
            "Н.контр.",
            "Стабилизатор напряжения 5В",
            "Схема электрическая принципиальная",
            "Роз'єм живлення",
            "Вхід",
            "Світлодіод",
            "Плата керування",
            "Кварц 8МГц ±30ppm",
            "Катушка",
            "Земля",
            "GND Земля",
        ] {
            assert_eq!(read(text, WINDOWS_1251), text);
        }
    }

    #[test]
    fn japanese() {
        for text in [
            "抵抗",
            "コンデンサ",
            "電源",
            "表面実装 0603",
            "10kΩ抵抗",
            "水晶発振子",
            "入力",
            "ダイオード",
        ] {
            assert_eq!(read(text, SHIFT_JIS), text);
        }
    }

    #[test]
    fn chinese() {
        for text in [
            "电阻",
            "输出",
            "滤波",
            "稳压管",
            "普通",
            "日期",
            "规格",
            "屏蔽罩",
            "贴片电容，10uF",
            "发光二极管",
            "模拟地",
            "原理图",
            "审核",
            "有限公司",
            "标题",
            "长宽高",
            "磁珠",
            "晶振",
            "接口",
        ] {
            assert_eq!(read(text, GBK), text);
        }
    }

    #[test]
    fn languages_with_accents() {
        for text in [
            "Größe",
            "créée",
            "Widerstände, gewählt",
            "Résistance",
            "ÄÖ",
            "ÜBERGRÖSSE",
            "Señal",
            "ligação",
            "±10%",
            "µ",
            "-55°C ~ 125°C",
            "¦&¦",
            "½ µF é",
            "?LENGTH\u{17d}L=@LENGTH\u{17d}",
            "@MODEL \u{17d}L\u{17d}M",
            "©®",
            "«à»",
        ] {
            assert_eq!(read(text, WINDOWS_1252), text);
        }
    }

    #[test]
    fn texts_get_the_bytes_they_were_read_from() {
        for (text, encoding) in [
            ("电阻", GBK),
            ("Резистор", WINDOWS_1251),
            ("コンデンサ", SHIFT_JIS),
        ] {
            let found: Vec<_> = encode(text).into_iter().map(|old| old.bytes).collect();
            assert_eq!(found, [encoding.encode(text).0]);
        }
        // Written the same in both countries.
        assert_eq!(encode("抵抗").len(), 2);
        assert!(encode_with("Größe", false).is_empty() && encode_with("저항", false).is_empty());
        assert_eq!(encode_with("저항", true).len(), 1);
    }

    #[test]
    fn korean() {
        for text in [
            "저항",
            "커패시터",
            "전원",
            "다이오드",
            "회로도",
            "발광다이오드",
            "10kΩ 저항",
            "접지",
        ] {
            let (bytes, _, has_others) = EUC_KR.encode(text);
            assert!(!has_others, "{text}");
            let guessed = guess_with(&bytes, true);
            assert_eq!(guessed, EUC_KR, "{text}");
            assert_eq!(guessed.decode_without_bom_handling(&bytes).0, text);
        }
        // Latin-1 signs followed by ASCII letters (like °C) stay Windows-1252 even in Korean mode.
        for text in ["-55°C ~ 125°C", "±10%", "130 µA", "Größe"] {
            let (bytes, _, has_others) = WINDOWS_1252.encode(text);
            assert!(!has_others, "{text}");
            assert_eq!(guess_with(&bytes, true), WINDOWS_1252, "{text}");
        }
    }
}
