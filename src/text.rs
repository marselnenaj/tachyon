//! How names and typed text become comparable words.
//!
//! Every name and every query goes through the same steps: lower case, accents off, a few letters written out
//! (ß as ss, æ as ae), anything that is not a letter or a digit becomes a space. Scripts without spaces between
//! words (Chinese, Japanese, Thai, Khmer, Lao, Burmese) are cut into overlapping pairs of characters. On top of
//! that a shard can turn on rules of the languages spoken in its country: abbreviations ("Str." is "Straße",
//! "Street" is "St"), umlauts written out ("oe" as "ö"), and compound street names split before their last part.
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

pub const DE: u64 = 1 << 0;
pub const EN: u64 = 1 << 1;
pub const FR: u64 = 1 << 2;
pub const NL: u64 = 1 << 3;
pub const ES: u64 = 1 << 4;
pub const PT: u64 = 1 << 5;
pub const IT: u64 = 1 << 6;
pub const PL: u64 = 1 << 7;
pub const CS: u64 = 1 << 8;
pub const SK: u64 = 1 << 9;
pub const RU: u64 = 1 << 10;
pub const UK: u64 = 1 << 11;
pub const KK: u64 = 1 << 12;
pub const TR: u64 = 1 << 13;
pub const BG: u64 = 1 << 14;
pub const YU: u64 = 1 << 15;
pub const RO: u64 = 1 << 16;
pub const HU: u64 = 1 << 17;
pub const EL: u64 = 1 << 18;
pub const SV: u64 = 1 << 19;
pub const NO: u64 = 1 << 20;
pub const DA: u64 = 1 << 21;
pub const FI: u64 = 1 << 22;
pub const LT: u64 = 1 << 23;
pub const LV: u64 = 1 << 24;
pub const ET: u64 = 1 << 25;
pub const ID: u64 = 1 << 26;
pub const VI: u64 = 1 << 27;
pub const AR: u64 = 1 << 28;
pub const HE: u64 = 1 << 29;
pub const UZ: u64 = 1 << 30;
pub const AZ: u64 = 1 << 31;
pub const IS: u64 = 1 << 32;
pub const SQ: u64 = 1 << 33;
pub const KA: u64 = 1 << 34;
pub const HY: u64 = 1 << 35;
pub const FA: u64 = 1 << 36;
pub const TH: u64 = 1 << 37;
pub const KO: u64 = 1 << 38;
pub const TL: u64 = 1 << 39;

/// Languages whose built-in rules strictly expand abbreviations to full OSM words (never shortening or
/// altering full words), so they can safely be activated at query time on existing shards built with `langs = 0`.
pub const EXPAND_ONLY_LANGS: u64 = PL
    | CS
    | SK
    | RU
    | UK
    | KK
    | TR
    | BG
    | YU
    | RO
    | HU
    | EL
    | SV
    | NO
    | DA
    | FI
    | LT
    | LV
    | ET
    | ID
    | VI
    | AR
    | HE
    | UZ
    | AZ
    | IS
    | SQ
    | KA
    | HY
    | FA
    | TH
    | KO
    | TL;

/// All built-in language flags combined.
pub const ALL_LANGS: u64 = DE | EN | FR | NL | ES | PT | IT | EXPAND_ONLY_LANGS;

/// The language rules a country's shard turns on.
pub fn country_langs(cc: &str) -> u64 {
    match cc {
        "de" | "at" | "li" => DE,
        "ch" => DE | FR | IT,
        "lu" => DE | FR,
        "be" => NL | FR,
        "nl" | "sr" => NL,
        "fr" | "mc" | "sn" | "ci" | "ml" | "bf" | "ne" | "tg" | "bj" | "ga" | "cg" | "cd" | "mg" | "ht" | "gn" | "cf" | "bi" | "km" => FR,
        "cm" | "rw" | "mu" | "sc" => EN | FR,
        "gb" | "ie" | "us" | "au" | "nz" | "za" | "in" | "ng" | "gh" | "ke" | "jm" | "im" | "gg" | "je" | "zw" | "zm" | "tz" | "ug"
        | "bw" | "na" | "sl" | "lr" | "mw" | "sz" | "ls" | "gm" | "ss" | "et" | "so" | "sh" => EN,
        "ag" | "ai" | "bb" | "bm" | "bs" | "dm" | "gd" | "gi" | "kn" | "ky" | "lc" | "ms" | "tc" | "tt" | "vc" | "vg" => EN,
        "bz" => EN | ES,
        // (streets in English beside those of the country's own language)
        "bd" | "bt" | "kh" | "lk" | "mm" | "mv" | "np" | "pk" | "cn" | "tw" => EN,
        // (the island states of the Pacific)
        "fj" | "pg" | "sb" | "ws" | "to" | "fm" | "mh" | "pw" | "ki" | "nr" | "tv" | "ck" | "nu" | "tk" | "pn" => EN,
        "vu" => EN | FR,
        "ph" => EN | TL,
        "ca" => EN | FR,
        "es" | "mx" | "ar" | "cl" | "co" | "pe" | "ve" | "ec" | "bo" | "py" | "uy" | "cr" | "pa" | "gt" | "hn" | "ni" | "sv" | "do"
        | "cu" | "gq" => ES,
        "pt" | "br" | "ao" | "mz" | "cv" | "gw" | "st" => PT,
        "it" | "sm" | "va" => IT,
        "pl" => PL,
        "cz" => CS,
        "sk" => SK,
        "ru" | "by" | "kg" | "tj" => RU,
        "ua" => UK,
        "kz" => KK | RU,
        "tr" => TR,
        "bg" => BG,
        "rs" | "hr" | "ba" | "me" | "si" | "mk" => YU,
        "ro" | "md" => RO,
        "hu" => HU,
        "gr" => EL,
        "cy" => EL | TR,
        "se" => SV,
        "no" => NO,
        "dk" | "fo" | "gl" => DA,
        "fi" => FI | SV,
        "lt" => LT,
        "lv" => LV,
        "ee" => ET,
        "id" => ID,
        "my" | "bn" | "sg" => ID | EN,
        "vn" => VI,
        "sa" | "ae" | "jo" | "lb" | "kw" | "qa" | "bh" | "om" => AR | EN,
        "eg" | "iq" | "ye" | "sy" | "ly" | "ps" | "sd" => AR,
        "ma" | "dz" | "tn" | "mr" | "td" | "dj" => AR | FR,
        "il" => HE | AR,
        "uz" => UZ | RU,
        "az" => AZ,
        "is" => IS,
        "al" | "xk" => SQ,
        "ge" => KA,
        "am" => HY,
        "ir" | "af" => FA,
        "th" => TH,
        "kr" => KO,
        _ => 0,
    }
}

pub fn is_ngram_script(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0EFF      // Thai, Lao
        | 0x1000..=0x109F    // Burmese
        | 0x1780..=0x17FF    // Khmer
        | 0x3040..=0x30FF    // Hiragana, Katakana
        | 0xFF66..=0xFF9F    // Half-width Katakana
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F // Han
    )
}

/// Half-width katakana (U+FF66..=U+FF9D) mapped to hiragana (U+FF70 is the long-vowel bar, dropped).
const HALFWIDTH_KANA: [char; 56] = [
    'を', 'ぁ', 'ぃ', 'ぅ', 'ぇ', 'ぉ', 'ゃ', 'ゅ', 'ょ', 'っ', 'ー', 'あ', 'い', 'う', 'え', 'お', 'か', 'き', 'く', 'け', 'こ', 'さ',
    'し', 'す', 'せ', 'そ', 'た', 'ち', 'つ', 'て', 'と', 'な', 'に', 'ぬ', 'ね', 'の', 'は', 'ひ', 'ふ', 'へ', 'ほ', 'ま', 'み', 'む',
    'め', 'も', 'や', 'ゆ', 'よ', 'ら', 'り', 'る', 'れ', 'ろ', 'わ', 'ん',
];

const APOSTROPHES: [char; 6] = ['\'', '`', '\u{2bb}', '\u{2bc}', '\u{2018}', '\u{2019}'];

const ASCII_FOLD: [u8; 128] = {
    let mut t = [0u8; 128];
    let mut i = 0usize;
    while i < 128 {
        let b = i as u8;
        t[i] = if b.is_ascii_digit() || b.is_ascii_lowercase() {
            b
        } else if b.is_ascii_uppercase() {
            b + 32
        } else {
            0
        };
        i += 1;
    }
    t
};

/// Direct folding table for U+0080..=U+017F (Latin-1 Supplement + Latin Extended-A, both cases).
/// Values: `b'a'..=b'z'` = ASCII byte; `1` = `"ss"`; `2` = `"ae"`; `3` = `"oe"`; `4` = `"th"`;
/// `5` = separator; `0` = rare fallback (`fold_char_slow`).
const LATIN_FOLD: [u8; 256] = [
    5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 0, 5, 5,
    5, 5, 5, 5, 5, 0, 0, 5, 0, 5, 5, 5, 0, 0, 5, 0, 0, 0, 5, b'a', b'a', b'a', b'a', b'a', b'a', 2, b'c', b'e', b'e', b'e', b'e', b'i',
    b'i', b'i', b'i', b'd', b'n', b'o', b'o', b'o', b'o', b'o', 5, b'o', b'u', b'u', b'u', b'u', b'y', 4, 1, b'a', b'a', b'a', b'a', b'a',
    b'a', 2, b'c', b'e', b'e', b'e', b'e', b'i', b'i', b'i', b'i', b'd', b'n', b'o', b'o', b'o', b'o', b'o', 5, b'o', b'u', b'u', b'u',
    b'u', b'y', 4, b'y', b'a', b'a', b'a', b'a', b'a', b'a', b'c', b'c', b'c', b'c', b'c', b'c', b'c', b'c', b'd', b'd', b'd', b'd', b'e',
    b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'g', b'g', b'g', b'g', b'g', b'g', b'g', b'g', b'h', b'h', b'h', b'h', b'i',
    b'i', b'i', b'i', b'i', b'i', b'i', b'i', b'i', b'i', 0, 0, b'j', b'j', b'k', b'k', 0, b'l', b'l', b'l', b'l', b'l', b'l', 0, 0, b'l',
    b'l', b'n', b'n', b'n', b'n', b'n', b'n', 0, 0, 0, b'o', b'o', b'o', b'o', b'o', b'o', 3, 3, b'r', b'r', b'r', b'r', b'r', b'r', b's',
    b's', b's', b's', b's', b's', b's', b's', b't', b't', b't', b't', b't', b't', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u',
    b'u', b'u', b'u', b'w', b'w', b'y', b'y', b'y', b'z', b'z', b'z', b'z', b'z', b'z', 0,
];

/// Direct folding table for U+1E00..=U+1EFF (Latin Extended Additional: Vietnamese, German `ẞ`, Welsh, romanized Indic/Arabic).
/// Values: `b'a'..=b'z'` = ASCII byte; `1` = `"ss"`; `0` = rare fallback (`fold_char_slow`).
const LATIN_EXT_ADD_FOLD: [u8; 256] = [
    b'a', b'a', b'b', b'b', b'b', b'b', b'b', b'b', b'c', b'c', b'd', b'd', b'd', b'd', b'd', b'd', b'd', b'd', b'd', b'd', b'e', b'e',
    b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'f', b'f', b'g', b'g', b'h', b'h', b'h', b'h', b'h', b'h', b'h', b'h', b'h', b'h',
    b'i', b'i', b'i', b'i', b'k', b'k', b'k', b'k', b'k', b'k', b'l', b'l', b'l', b'l', b'l', b'l', b'l', b'l', b'm', b'm', b'm', b'm',
    b'm', b'm', b'n', b'n', b'n', b'n', b'n', b'n', b'n', b'n', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'p', b'p', b'p', b'p',
    b'r', b'r', b'r', b'r', b'r', b'r', b'r', b'r', b's', b's', b's', b's', b's', b's', b's', b's', b's', b's', b't', b't', b't', b't',
    b't', b't', b't', b't', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'v', b'v', b'v', b'v', b'w', b'w', b'w', b'w',
    b'w', b'w', b'w', b'w', b'w', b'w', b'x', b'x', b'x', b'x', b'y', b'y', b'z', b'z', b'z', b'z', b'z', b'z', b'h', b't', b'w', b'y', 0,
    0, 0, 0, 1, 0, b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a', b'a',
    b'a', b'a', b'a', b'a', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'e', b'i', b'i',
    b'i', b'i', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o', b'o',
    b'o', b'o', b'o', b'o', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'u', b'y', b'y', b'y', b'y',
    b'y', b'y', b'y', b'y', 0, 0, 0, 0, 0, 0,
];

/// Direct folding table for Greek U+0386..=U+03CE (lowercase, tonos/dialytika stripped, `ς -> σ`).
/// Values: `1..=25` = `char::from_u32(0x03B0 + v)`; `100` = separator.
const GREEK_FOLD: [u8; 73] = [
    1, 100, 5, 7, 9, 100, 15, 100, 21, 25, 9, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 100, 19, 20, 21, 22, 23, 24, 25,
    9, 21, 1, 5, 7, 9, 21, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 19, 19, 20, 21, 22, 23, 24, 25, 9, 21, 15, 21, 25,
];

/// Canonical NFD base offset for Hiragana U+3041..=U+3096 (`0` = unchanged, else `0x3040 + v`).
const HIRAGANA_BASE: [u8; 86] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x0d, 0x00, 0x0f, 0x00, 0x11, 0x00, 0x13, 0x00, 0x15,
    0x00, 0x17, 0x00, 0x19, 0x00, 0x1b, 0x00, 0x1d, 0x00, 0x1f, 0x00, 0x21, 0x00, 0x00, 0x24, 0x00, 0x26, 0x00, 0x28, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x2f, 0x2f, 0x00, 0x32, 0x32, 0x00, 0x35, 0x35, 0x00, 0x38, 0x38, 0x00, 0x3b, 0x3b, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00,
];

#[cold]
#[inline(never)]
fn fold_char_slow(raw: char, out: &mut String, prev_space: &mut bool) {
    let put = |c: char, out: &mut String, prev_space: &mut bool| match c {
        'ß' => {
            out.push_str("ss");
            *prev_space = false;
        }
        'æ' => {
            out.push_str("ae");
            *prev_space = false;
        }
        'œ' => {
            out.push_str("oe");
            *prev_space = false;
        }
        'þ' => {
            out.push_str("th");
            *prev_space = false;
        }
        'ø' => {
            out.push('o');
            *prev_space = false;
        }
        'ł' => {
            out.push('l');
            *prev_space = false;
        }
        'đ' | 'ð' => {
            out.push('d');
            *prev_space = false;
        }
        'ı' => {
            out.push('i');
            *prev_space = false;
        }
        // (Azerbaijani, which people type as e)
        'ə' => {
            out.push('e');
            *prev_space = false;
        }
        // (Taiwan writes both)
        '臺' => {
            out.push('台');
            *prev_space = false;
        }
        'ħ' => {
            out.push('h');
            *prev_space = false;
        }
        'ŧ' => {
            out.push('t');
            *prev_space = false;
        }
        // Arabic and Persian letters written several ways
        'ى' | 'ی' => {
            out.push('ي');
            *prev_space = false;
        }
        'ة' => {
            out.push('ه');
            *prev_space = false;
        }
        'ک' => {
            out.push('ك');
            *prev_space = false;
        }
        'ـ' => {}
        // Greek final sigma
        'ς' => {
            out.push('σ');
            *prev_space = false;
        }
        c if c.is_alphanumeric() => {
            out.push(c);
            *prev_space = false;
        }
        // marks that belong to the letter in Indic and South-East Asian scripts (exclude Unicode variation selectors)
        c if c as u32 >= 0x900 && !matches!(c as u32, 0xFE00..=0xFE0F | 0xE0100..=0xE01EF) && is_combining_mark(c) => {
            out.push(c);
            *prev_space = false;
        }
        _ => {
            if !*prev_space {
                out.push(' ');
                *prev_space = true;
            }
        }
    };
    for c in raw.to_lowercase() {
        if matches!(c as u32, 0xFF9E | 0xFF9F) {
            continue;
        }
        let c = match c as u32 {
            0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            0x3000 | 0xFF65 => ' ',
            0x30A1..=0x30F6 => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            0xFF66..=0xFF9D => HALFWIDTH_KANA[(c as u32 - 0xFF66) as usize],
            _ => c,
        };
        if c == 'ー' || c == '〒' {
            continue;
        }
        if matches!(c as u32, 0x3041..=0x3096) {
            if let Some(base) = std::iter::once(c).nfd().next() {
                put(base, out, prev_space);
            }
            continue;
        }
        let c = if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c };
        if c.is_ascii() {
            put(c, out, prev_space);
        } else if (c as u32) < 0x900 || matches!(c as u32, 0x1E00..=0x1FFF) {
            for d in std::iter::once(c).nfd() {
                if !is_combining_mark(d) {
                    put(d, out, prev_space);
                }
            }
        } else {
            put(c, out, prev_space);
        }
    }
}

/// Lower case, accents off, anything but letters and digits a space, single spaces.
pub fn fold(t: &str) -> String {
    let bytes = t.as_bytes();
    let len = bytes.len();
    if t.is_ascii() {
        let mut out = String::with_capacity(len);
        let mut prev_space = true;
        for &b in bytes {
            let f = ASCII_FOLD[(b & 0x7F) as usize];
            if f != 0 {
                out.push((f & 0x7F) as char);
                prev_space = false;
            } else if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        }
        if prev_space && !out.is_empty() {
            out.pop();
        }
        return out;
    }
    let mut out = String::with_capacity(len);
    let mut prev_space = true;
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b < 0x80 {
            let f = ASCII_FOLD[b as usize];
            if f != 0 {
                out.push((f & 0x7F) as char);
                prev_space = false;
            } else if !prev_space {
                out.push(' ');
                prev_space = true;
            }
            i += 1;
            continue;
        }
        if b < 0xE0 && i + 1 < len {
            let u = ((b as u32 & 0x1F) << 6) | (bytes[i + 1] as u32 & 0x3F);
            i += 2;
            if matches!(u, 0x80..=0x17F) {
                match LATIN_FOLD[(u - 0x80) as usize] {
                    0 => {
                        if let Some(c) = char::from_u32(u) {
                            fold_char_slow(c, &mut out, &mut prev_space);
                        }
                    }
                    1 => {
                        out.push_str("ss");
                        prev_space = false;
                    }
                    2 => {
                        out.push_str("ae");
                        prev_space = false;
                    }
                    3 => {
                        out.push_str("oe");
                        prev_space = false;
                    }
                    4 => {
                        out.push_str("th");
                        prev_space = false;
                    }
                    5 => {
                        if !prev_space {
                            out.push(' ');
                            prev_space = true;
                        }
                    }
                    f => {
                        out.push((f & 0x7F) as char);
                        prev_space = false;
                    }
                }
                continue;
            }
            if matches!(u, 0x410..=0x44F) {
                let l = if u <= 0x42F { u + 32 } else { u };
                let l = if l == 0x439 { 0x438 } else { l };
                if let Some(c) = char::from_u32(l) {
                    out.push(c);
                    prev_space = false;
                }
                continue;
            }
            if matches!(u, 0x386..=0x3CE) {
                match GREEK_FOLD[(u - 0x386) as usize] {
                    100 => {
                        if !prev_space {
                            out.push(' ');
                            prev_space = true;
                        }
                    }
                    v => {
                        if let Some(c) = char::from_u32(0x03B0 + v as u32) {
                            out.push(c);
                            prev_space = false;
                        }
                    }
                }
                continue;
            }
            match u {
                0x0218 | 0x0219 => {
                    out.push('s');
                    prev_space = false;
                }
                0x021A | 0x021B => {
                    out.push('t');
                    prev_space = false;
                }
                0x0401 | 0x0451 => {
                    out.push('е');
                    prev_space = false;
                }
                0x0404 | 0x0454 => {
                    out.push('є');
                    prev_space = false;
                }
                0x0406 | 0x0456 | 0x0407 | 0x0457 => {
                    out.push('і');
                    prev_space = false;
                }
                0x0490 | 0x0491 => {
                    out.push('ґ');
                    prev_space = false;
                }
                0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7 => {}
                0x05D0..=0x05EA => {
                    if let Some(c) = char::from_u32(u) {
                        out.push(c);
                        prev_space = false;
                    }
                }
                0x0640 | 0x064B..=0x065F | 0x0670 => {}
                0x0622 | 0x0623 | 0x0625 => {
                    out.push('ا');
                    prev_space = false;
                }
                0x0624 => {
                    out.push('و');
                    prev_space = false;
                }
                0x0626 | 0x0649 | 0x06CC => {
                    out.push('ي');
                    prev_space = false;
                }
                0x0629 => {
                    out.push('ه');
                    prev_space = false;
                }
                0x06A9 => {
                    out.push('ك');
                    prev_space = false;
                }
                0x0621 | 0x0627 | 0x0628 | 0x062A..=0x063A | 0x0641..=0x0648 | 0x064A => {
                    if let Some(c) = char::from_u32(u) {
                        out.push(c);
                        prev_space = false;
                    }
                }
                _ => {
                    if let Some(c) = char::from_u32(u) {
                        fold_char_slow(c, &mut out, &mut prev_space);
                    }
                }
            }
            continue;
        }
        if b < 0xF0 && i + 2 < len {
            let u = ((b as u32 & 0x0F) << 12) | ((bytes[i + 1] as u32 & 0x3F) << 6) | (bytes[i + 2] as u32 & 0x3F);
            i += 3;
            if matches!(u, 0x4E00..=0x9FFF) {
                if u == 0x81FA {
                    out.push('台');
                } else if let Some(c) = char::from_u32(u) {
                    out.push(c);
                }
                prev_space = false;
                continue;
            }
            if matches!(u, 0x3400..=0x4DBF | 0xAC00..=0xD7A3) {
                if let Some(c) = char::from_u32(u) {
                    out.push(c);
                    prev_space = false;
                }
                continue;
            }
            if matches!(u, 0x1E00..=0x1EFF) {
                match LATIN_EXT_ADD_FOLD[(u - 0x1E00) as usize] {
                    0 => {
                        if let Some(c) = char::from_u32(u) {
                            fold_char_slow(c, &mut out, &mut prev_space);
                        }
                    }
                    1 => {
                        out.push_str("ss");
                        prev_space = false;
                    }
                    f => {
                        out.push((f & 0x7F) as char);
                        prev_space = false;
                    }
                }
                continue;
            }
            if matches!(u, 0x3041..=0x3096 | 0x30A1..=0x30F6 | 0xFF66..=0xFF9D) {
                let h = if u <= 0x3096 {
                    u
                } else if u <= 0x30F6 {
                    u - 0x60
                } else {
                    let hc = HALFWIDTH_KANA[(u - 0xFF66) as usize];
                    if hc == 'ー' {
                        continue;
                    }
                    hc as u32
                };
                let base = HIRAGANA_BASE[(h - 0x3041) as usize];
                if let Some(c) = char::from_u32(if base != 0 { 0x3040 + base as u32 } else { h }) {
                    out.push(c);
                    prev_space = false;
                }
                continue;
            }
            if matches!(u, 0xFF01..=0xFF5E) {
                let f = ASCII_FOLD[(u - 0xFEE0) as usize];
                if f != 0 {
                    out.push((f & 0x7F) as char);
                    prev_space = false;
                } else if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
                continue;
            }
            match u {
                0x30FC | 0x3012 | 0xFF9E | 0xFF9F => {}
                0x3000 | 0xFF65 => {
                    if !prev_space {
                        out.push(' ');
                        prev_space = true;
                    }
                }
                _ => {
                    if let Some(c) = char::from_u32(u) {
                        fold_char_slow(c, &mut out, &mut prev_space);
                    }
                }
            }
            continue;
        }
        let Some(c) = t[i..].chars().next() else { break };
        i += c.len_utf8();
        fold_char_slow(c, &mut out, &mut prev_space);
    }
    if prev_space && !out.is_empty() {
        out.pop();
    }
    out
}

// (written, canonical): both sides of a search are rewritten the same way
const ABBR_DE: &[(&str, &str)] = &[
    ("str", "strasse"),
    ("st", "sankt"),
    ("hbf", "hauptbahnhof"),
    ("bhf", "bahnhof"),
    ("pl", "platz"),
    ("dr", "doktor"),
    ("prof", "professor"),
];
const ABBR_EN: &[(&str, &str)] = &[
    ("street", "st"),
    ("saint", "st"),
    ("road", "rd"),
    ("avenue", "ave"),
    ("av", "ave"),
    ("boulevard", "blvd"),
    ("bvd", "blvd"),
    ("drive", "dr"),
    ("doctor", "dr"),
    ("lane", "ln"),
    ("court", "ct"),
    ("square", "sq"),
    ("highway", "hwy"),
    ("place", "pl"),
    ("mount", "mt"),
    ("station", "stn"),
];
/// English cardinal and intercardinal directional aliases (`n` <-> `north`, `nw` <-> `northwest`, etc.).
/// Expanded at query time rather than folded at index time so existing shards work without rebuilding,
/// `'s` possessives stay separate from `south`, and literal letter streets (`Avenue N`, `E Street`) keep
/// exact priority over `North`/`East`.
pub const DIR_EN: &[(&str, &str)] = &[
    ("n", "north"),
    ("s", "south"),
    ("e", "east"),
    ("w", "west"),
    ("ne", "northeast"),
    ("nw", "northwest"),
    ("se", "southeast"),
    ("sw", "southwest"),
];

/// US and Canadian street suffixes and their postal abbreviations (USPS Publication 28, appendix C1), and those of
/// Australia and New Zealand (AS/NZS 4819: `Cct`, `Cl`, `Pde`, `Tce`), other than those `ABBR_EN` folds. Address registers write either form, so both are looked up beside the literal word.
fn suffix_alts_en(w: &str) -> &'static [&'static str] {
    match w {
        "alley" => &["aly"],
        "annex" => &["anx"],
        "bayou" => &["byu"],
        "beach" => &["bch"],
        "bend" => &["bnd"],
        "bluff" => &["blf"],
        "bottom" => &["btm"],
        "branch" => &["br"],
        "bridge" => &["brg"],
        "brook" => &["brk"],
        "bypass" => &["byp"],
        "canyon" => &["cyn"],
        "cape" => &["cpe"],
        "causeway" => &["cswy"],
        "center" => &["ctr"],
        "circle" => &["cir"],
        "circuit" => &["cct"],
        "cliffs" => &["clfs"],
        "close" => &["cl"],
        "corner" => &["cor"],
        "corners" => &["cors"],
        "course" => &["crse"],
        "cove" => &["cv"],
        "creek" => &["crk"],
        "crescent" => &["cres"],
        "crossing" => &["xing"],
        "crossroad" => &["xrd"],
        "dale" => &["dl"],
        "esplanade" => &["esp"],
        "estate" => &["est"],
        "estates" => &["ests"],
        "expressway" => &["expy"],
        "extension" => &["ext"],
        "falls" => &["fls"],
        "ferry" => &["fry"],
        "field" => &["fld"],
        "fields" => &["flds"],
        "flats" => &["flts"],
        "ford" => &["frd"],
        "forest" => &["frst"],
        "forge" => &["frg"],
        "fork" => &["frk"],
        "forks" => &["frks"],
        "fort" => &["ft"],
        "freeway" => &["fwy"],
        "garden" => &["gdn"],
        "gardens" => &["gdns"],
        "gateway" => &["gtwy"],
        "glen" => &["gln"],
        "green" => &["grn"],
        "grove" => &["grv", "gr"],
        "harbor" => &["hbr"],
        "haven" => &["hvn"],
        "heights" => &["hts"],
        "hill" => &["hl"],
        "hills" => &["hls"],
        "hollow" => &["holw"],
        "inlet" => &["inlt"],
        "islands" => &["iss"],
        "junction" => &["jct"],
        "knoll" => &["knl"],
        "knolls" => &["knls"],
        "lake" => &["lk"],
        "lakes" => &["lks"],
        "landing" => &["lndg"],
        "light" => &["lgt"],
        "lock" => &["lck"],
        "lodge" => &["ldg"],
        "manor" => &["mnr"],
        "meadow" => &["mdw"],
        "meadows" => &["mdws"],
        "mills" => &["mls"],
        "mission" => &["msn"],
        "motorway" => &["mtwy"],
        "mountain" => &["mtn"],
        "neck" => &["nck"],
        "orchard" => &["orch"],
        "overpass" => &["opas"],
        "parade" => &["pde"],
        "parkway" => &["pkwy", "pky", "pwy"],
        "pine" => &["pne"],
        "pines" => &["pnes"],
        "plain" => &["pln"],
        "plains" => &["plns"],
        "plaza" => &["plz"],
        "point" => &["pt"],
        "points" => &["pts"],
        "port" => &["prt"],
        "ranch" => &["rnch"],
        "rapids" => &["rpds"],
        "ridge" => &["rdg"],
        "ridges" => &["rdgs"],
        "river" => &["riv"],
        "route" => &["rte", "rt"],
        "shoal" => &["shl"],
        "shoals" => &["shls"],
        "shore" => &["shr"],
        "shores" => &["shrs"],
        "skyway" => &["skwy"],
        "spring" => &["spg"],
        "springs" => &["spgs"],
        "stream" => &["strm"],
        "summit" => &["smt"],
        "terrace" => &["ter", "terr", "tce"],
        "throughway" => &["trwy"],
        "trace" => &["trce"],
        "track" => &["trak"],
        "trafficway" => &["trfy"],
        "trail" => &["trl"],
        "tunnel" => &["tunl"],
        "turnpike" => &["tpke"],
        "underpass" => &["upas"],
        "valley" => &["vly"],
        "view" => &["vw"],
        "views" => &["vws"],
        "village" => &["vlg"],
        "vista" => &["vis"],
        "wells" => &["wls"],
        "promenade" => &["prom"],
        "quay" => &["qy"],
        "aly" => &["alley"],
        "anx" => &["annex"],
        "byu" => &["bayou"],
        "bch" => &["beach"],
        "bnd" => &["bend"],
        "blf" => &["bluff"],
        "btm" => &["bottom"],
        "br" => &["branch"],
        "brg" => &["bridge"],
        "brk" => &["brook"],
        "byp" => &["bypass"],
        "cyn" => &["canyon"],
        "cpe" => &["cape"],
        "cswy" => &["causeway"],
        "ctr" => &["center"],
        "cir" => &["circle"],
        "clfs" => &["cliffs"],
        "cor" => &["corner"],
        "cors" => &["corners"],
        "crse" => &["course"],
        "cv" => &["cove"],
        "crk" => &["creek"],
        "cres" => &["crescent"],
        "xing" => &["crossing"],
        "xrd" => &["crossroad"],
        "dl" => &["dale"],
        "est" => &["estate"],
        "ests" => &["estates"],
        "expy" => &["expressway"],
        "ext" => &["extension"],
        "fls" => &["falls"],
        "fry" => &["ferry"],
        "fld" => &["field"],
        "flds" => &["fields"],
        "flts" => &["flats"],
        "frd" => &["ford"],
        "frst" => &["forest"],
        "frg" => &["forge"],
        "frk" => &["fork"],
        "frks" => &["forks"],
        "ft" => &["fort"],
        "fwy" => &["freeway"],
        "gdn" => &["garden"],
        "gdns" => &["gardens"],
        "gtwy" => &["gateway"],
        "gln" => &["glen"],
        "grn" => &["green"],
        "grv" => &["grove"],
        "hbr" => &["harbor"],
        "hvn" => &["haven"],
        "hts" => &["heights"],
        "hl" => &["hill"],
        "hls" => &["hills"],
        "holw" => &["hollow"],
        "inlt" => &["inlet"],
        "iss" => &["islands"],
        "jct" => &["junction"],
        "knl" => &["knoll"],
        "knls" => &["knolls"],
        "lk" => &["lake"],
        "lks" => &["lakes"],
        "lndg" => &["landing"],
        "lgt" => &["light"],
        "lck" => &["lock"],
        "ldg" => &["lodge"],
        "mnr" => &["manor"],
        "mdw" => &["meadow"],
        "mdws" => &["meadows"],
        "mls" => &["mills"],
        "msn" => &["mission"],
        "mtwy" => &["motorway"],
        "mtn" => &["mountain"],
        "nck" => &["neck"],
        "orch" => &["orchard"],
        "opas" => &["overpass"],
        "pkwy" => &["parkway"],
        "pky" => &["parkway"],
        "pne" => &["pine"],
        "pnes" => &["pines"],
        "pln" => &["plain"],
        "plns" => &["plains"],
        "plz" => &["plaza"],
        "pt" => &["point"],
        "pts" => &["points"],
        "prt" => &["port"],
        "rnch" => &["ranch"],
        "rpds" => &["rapids"],
        "rdg" => &["ridge"],
        "rdgs" => &["ridges"],
        "riv" => &["river"],
        "rte" => &["route"],
        "rt" => &["route"],
        "shl" => &["shoal"],
        "shls" => &["shoals"],
        "shr" => &["shore"],
        "shrs" => &["shores"],
        "skwy" => &["skyway"],
        "spg" => &["spring"],
        "spgs" => &["springs"],
        "strm" => &["stream"],
        "smt" => &["summit"],
        "ter" => &["terrace"],
        "terr" => &["terrace"],
        "trwy" => &["throughway"],
        "trce" => &["trace"],
        "trak" => &["track"],
        "trfy" => &["trafficway"],
        "trl" => &["trail"],
        "tunl" => &["tunnel"],
        "tpke" => &["turnpike"],
        "upas" => &["underpass"],
        "vly" => &["valley"],
        "vw" => &["view"],
        "vws" => &["views"],
        "vlg" => &["village"],
        "vis" => &["vista"],
        "wls" => &["wells"],
        "cct" => &["circuit"],
        "cl" => &["close"],
        "esp" => &["esplanade"],
        "gr" => &["grove"],
        "pde" => &["parade"],
        "prom" => &["promenade"],
        "pwy" => &["parkway"],
        "qy" => &["quay"],
        "tce" => &["terrace"],
        _ => &[],
    }
}

/// Street types, titles and directions that Latin American registers and maps write in full or abbreviated ("C."
/// and "Calle", Colombian "KR" and "Carrera", "Cel." and "Coronel"), looked up beside the literal word.
fn name_alts_es(w: &str) -> &'static [&'static str] {
    match w {
        "cll" => &["calle"],
        "calle" => &["cll", "clle"],
        "clle" => &["calle"],
        "c" => &["calle"],
        "kr" => &["carrera"],
        "carrera" => &["kr", "kra", "krr"],
        "kra" => &["carrera"],
        "cr" => &["carrera"],
        "krr" => &["carrera"],
        "carr" => &["carretera"],
        "carretera" => &["carr"],
        "cda" => &["cerrada"],
        "cerrada" => &["cda"],
        "priv" => &["privada"],
        "privada" => &["priv"],
        "and" => &["andador"],
        "prol" => &["prolongacion"],
        "prolongacion" => &["prol", "prolg"],
        "prolg" => &["prolongacion"],
        "calz" => &["calzada"],
        "calzada" => &["calz"],
        "blvd" => &["boulevard", "bulevar"],
        "boulevard" => &["blvd", "bv", "bvar", "bulevar"],
        "bulevar" => &["blvd", "blvr", "bv", "bvar", "boulevard"],
        "blvr" => &["bulevar", "boulevard"],
        "bv" => &["bulevar", "boulevard"],
        "bvar" => &["bulevar", "boulevard"],
        "circ" => &["circuito"],
        "circuito" => &["circ", "cto"],
        "cto" => &["circuito"],
        "ret" => &["retorno"],
        "cjon" => &["callejon"],
        "callejon" => &["cjon", "cllon"],
        "cllon" => &["callejon"],
        "jr" => &["jiron"],
        "jiron" => &["jr"],
        "psj" => &["pasaje"],
        "pasaje" => &["psj", "pj"],
        "pj" => &["pasaje"],
        "col" => &["colonia"],
        "colonia" => &["col"],
        "fracc" => &["fraccionamiento"],
        "fraccionamiento" => &["fracc"],
        "ote" => &["oriente"],
        "oriente" => &["ote"],
        "pte" => &["poniente", "presidente"],
        "poniente" => &["pte"],
        "presidente" => &["pte", "pres"],
        "pres" => &["presidente"],
        "cno" => &["camino"],
        "camino" => &["cno"],
        "nte" => &["norte"],
        "norte" => &["nte"],
        "cnel" => &["coronel"],
        "coronel" => &["cnel"],
        "tte" => &["teniente"],
        "teniente" => &["tte"],
        "cap" => &["capitan"],
        "capitan" => &["cap"],
        "sgto" => &["sargento"],
        "sargento" => &["sgto"],
        "cmte" => &["comandante"],
        "comandante" => &["cmte", "cte"],
        "cte" => &["comandante"],
        "alte" => &["almirante"],
        "almirante" => &["alte"],
        "gob" => &["gobernador"],
        "gobernador" => &["gob"],
        "ing" => &["ingeniero"],
        "ingeniero" => &["ing"],
        "lic" => &["licenciado"],
        "licenciado" => &["lic"],
        "prof" => &["profesor"],
        "profesor" => &["prof"],
        "pbro" => &["presbitero"],
        "presbitero" => &["pbro"],
        "mons" => &["monsenor"],
        "monsenor" => &["mons"],
        "sto" => &["santo"],
        "santo" => &["sto"],
        "hnos" => &["hermanos"],
        "hermanos" => &["hnos"],
        "vda" => &["vereda"],
        "vereda" => &["vda"],
        "tr" => &["transversal"],
        "trv" => &["transversal"],
        "transversal" => &["trv", "trans"],
        "trans" => &["transversal"],
        _ => &[],
    }
}

fn name_alts_pt(w: &str) -> &'static [&'static str] {
    match w {
        "trv" => &["travessa"],
        "travessa" => &["trv"],
        "tr" => &["travessa"],
        "est" => &["estrada"],
        "cel" => &["coronel"],
        "coronel" => &["cel"],
        "gen" => &["general"],
        "general" => &["gen", "gal"],
        "gal" => &["general"],
        "cap" => &["capitao"],
        "capitao" => &["cap"],
        "ten" => &["tenente"],
        "tenente" => &["ten"],
        "sgt" => &["sargento"],
        "sargento" => &["sgt"],
        "prof" => &["professor"],
        "professor" => &["prof"],
        "profa" => &["professora"],
        "professora" => &["profa"],
        "eng" => &["engenheiro"],
        "engenheiro" => &["eng"],
        "pres" => &["presidente"],
        "presidente" => &["pres"],
        "sen" => &["senador"],
        "senador" => &["sen"],
        "dep" => &["deputado"],
        "deputado" => &["dep"],
        "ver" => &["vereador"],
        "vereador" => &["ver"],
        "pe" => &["padre"],
        "padre" => &["pe"],
        "mal" => &["marechal"],
        "marechal" => &["mal"],
        "alm" => &["almirante"],
        "almirante" => &["alm"],
        "gov" => &["governador"],
        "governador" => &["gov"],
        "visc" => &["visconde"],
        "visconde" => &["visc"],
        "jd" => &["jardim"],
        "jardim" => &["jd"],
        "pq" => &["parque"],
        "parque" => &["pq"],
        "vl" => &["vila"],
        "vila" => &["vl"],
        "qd" => &["quadra"],
        "quadra" => &["qd"],
        "lt" => &["lote"],
        "cons" => &["conselheiro"],
        "conselheiro" => &["cons"],
        "des" => &["desembargador"],
        "desembargador" => &["des"],
        "com" => &["comendador"],
        "st" => &["santo"],
        "sto" => &["santo"],
        "santo" => &["sto"],
        _ => &[],
    }
}

/// A word that says which part of a street is meant ("north", "nw", "sur", "oriente"), in `langs`.
pub fn is_direction(w: &str, langs: u64) -> bool {
    (langs & EN != 0 && DIR_EN.iter().any(|&(short, long)| w == short || w == long))
        || (langs & ES != 0
            && matches!(w, "norte" | "nte" | "sur" | "este" | "oeste" | "oriente" | "ote" | "poniente" | "pte" | "bis" | "diagonal"))
        || (langs & PT != 0 && matches!(w, "norte" | "sul" | "leste" | "oeste"))
}

pub fn directional_alt(w: &str, langs: u64) -> Option<&'static str> {
    directional_alts(w, langs).first().copied()
}

pub fn directional_alts(w: &str, langs: u64) -> &'static [&'static str] {
    if langs == 0 || w.len() > 14 {
        return &[];
    }
    // (before English: "Spg 61" is a simpang of Brunei, not a spring)
    if langs & ID != 0 {
        match w {
            "jl" | "jln" => return &["jalan"],
            "jalan" => return &["jl"],
            "gg" => return &["gang"],
            "gang" => return &["gg"],
            "lrg" | "lor" => return &["lorong"],
            "lorong" => return &["lrg", "lor"],
            "spg" => return &["simpang"],
            "simpang" => return &["spg"],
            _ => {}
        }
    }
    if langs & EN != 0 && w.len() <= 9 {
        match w {
            "n" => return &["north"],
            "north" => return &["n"],
            "s" => return &["south"],
            "south" => return &["s"],
            "e" => return &["east"],
            "east" => return &["e"],
            "w" => return &["west"],
            "west" => return &["w"],
            "ne" => return &["northeast"],
            "northeast" => return &["ne"],
            "nw" => return &["northwest"],
            "northwest" => return &["nw"],
            "se" => return &["southeast"],
            "southeast" => return &["se"],
            "sw" => return &["southwest"],
            "southwest" => return &["sw"],
            _ => {}
        }
    }
    if langs & EN != 0 {
        let alts = suffix_alts_en(w);
        if !alts.is_empty() {
            return alts;
        }
    }
    if langs & ES != 0 {
        let alts = name_alts_es(w);
        if !alts.is_empty() {
            return alts;
        }
    }
    if langs & PT != 0 {
        let alts = name_alts_pt(w);
        if !alts.is_empty() {
            return alts;
        }
    }
    // Countries where OSM itself mixes abbreviated ("Jl.", "g.") and full ("Jalan", "gatvė") street types:
    // expand bidirectionally at query time so both forms match on existing shards without rebuilding.
    if langs & LT != 0 {
        match w {
            "g" => return &["gatve"],
            "gatve" => return &["g"],
            "pr" => return &["prospektas"],
            "prospektas" => return &["pr"],
            "al" => return &["aleja"],
            "aleja" => return &["al"],
            "pl" => return &["plentas"],
            "plentas" => return &["pl"],
            _ => {}
        }
    }
    // Danish street-name prefix abbreviations (DAWA / OSM / Dansk Sprognævn): expand bidirectionally at
    // query time alongside the literal token so existing shards work without rebuilding (#70).
    if langs & DA != 0 {
        let alts: &'static [&'static str] = match w {
            "gl" | "gml" => &["gammel", "gamle"],
            "gammel" | "gamle" => &["gl"],
            "hf" => &["haveforeningen", "haveforening"],
            "haveforeningen" | "haveforening" => &["hf"],
            "sct" | "skt" => &["sankt"],
            "sankt" => &["skt", "sct"],
            "chr" => &["christian", "christians"],
            "christian" | "christians" => &["chr"],
            "dr" => &["doktor", "dronning", "dronningens"],
            "doktor" | "dronning" | "dronningens" => &["dr"],
            "nr" => &["norre"],
            "norre" => &["nr"],
            "sdr" => &["sonder", "sondre"],
            "sonder" | "sondre" => &["sdr"],
            "kgs" => &["kongens"],
            "kongens" => &["kgs"],
            "ll" => &["lille"],
            "lille" => &["ll"],
            "st" => &["store", "sankt"],
            "store" => &["st"],
            "bgm" | "borgm" => &["borgmester"],
            "borgmester" => &["borgm"],
            "prof" => &["professor"],
            "professor" => &["prof"],
            "kgl" => &["kongelig", "kongelige"],
            "kongelig" | "kongelige" => &["kgl"],
            "kapt" => &["kaptajn"],
            "kaptajn" => &["kapt"],
            "fr" => &["frederik", "frederiks"],
            _ => &[],
        };
        if !alts.is_empty() {
            return alts;
        }
    }
    // French postal/AFNOR NF Z 10-011 street abbreviations that can also appear as ordinary words (e.g.
    // English "all"/"pass"/"lot"/"car" on bilingual CA shards or English-named POIs in FR/BE): expand at
    // query time alongside the literal token so existing shards work without rebuilding and literal words stay intact.
    if langs & FR != 0 && w.len() <= 4 {
        let alts: &'static [&'static str] = match w {
            "r" => &["rue"],
            "che" => &["chemin"],
            "all" => &["allee"],
            "sq" => &["square"],
            "res" => &["residence"],
            "pas" | "pass" => &["passage"],
            "crs" => &["cours"],
            "prom" => &["promenade"],
            "esp" => &["esplanade"],
            "rle" => &["ruelle"],
            "sen" | "sent" => &["sentier"],
            "lot" => &["lotissement"],
            "ham" => &["hameau"],
            "mte" => &["montee"],
            "tra" => &["traverse"],
            "qua" | "quar" => &["quartier"],
            "dom" => &["domaine"],
            "ven" => &["venelle"],
            "fbg" => &["faubourg"],
            "vla" => &["villa"],
            "vge" => &["village"],
            "car" => &["carrefour"],
            _ => &[],
        };
        if !alts.is_empty() {
            return alts;
        }
    }
    // Multilingual shards (CH, LU, BE, CA) where two enabled language tables canonicalize the same abbreviation
    // in opposite directions (e.g. FR "place"->"pl" vs NL "pl"->"plein" / DE "pl"->"platz", EN "boulevard"->"blvd"
    // vs FR "boul"->"bd"): bridge both forms at query time so existing shards match without rebuilding.
    if langs & (DE | FR) == (DE | FR) {
        let alts: &'static [&'static str] = match w {
            "platz" => &["pl"],
            "pl" => &["platz"],
            "sankt" => &["st"],
            "st" => &["sankt"],
            "doktor" => &["dr"],
            "dr" => &["doktor"],
            _ => &[],
        };
        if !alts.is_empty() {
            return alts;
        }
    }
    if langs & (NL | FR) == (NL | FR) {
        let alts: &'static [&'static str] = match w {
            "plein" => &["pl"],
            "pl" => &["plein"],
            "sint" => &["st"],
            "st" => &["sint"],
            "dokter" => &["dr"],
            "dr" => &["dokter"],
            _ => &[],
        };
        if !alts.is_empty() {
            return alts;
        }
    }
    if langs & (EN | FR) == (EN | FR) {
        match w {
            "blvd" => return &["bd"],
            "bd" => return &["blvd"],
            _ => {}
        }
    }
    &[]
}
const ABBR_FR: &[(&str, &str)] = &[
    ("avenue", "av"),
    ("boulevard", "bd"),
    ("boul", "bd"),
    ("saint", "st"),
    ("sainte", "ste"),
    ("place", "pl"),
    ("docteur", "dr"),
    ("general", "gal"),
    // Expanded to full OSM form so existing shards work without rebuilding
    ("fg", "faubourg"),
    ("imp", "impasse"),
    ("ch", "chemin"),
    ("rte", "route"),
];
const ABBR_NL: &[(&str, &str)] = &[
    ("str", "straat"),
    ("st", "sint"),
    ("dr", "dokter"),
    // Expanded to full OSM form so existing shards work without rebuilding
    ("ln", "laan"),
    ("pl", "plein"),
    ("gr", "gracht"),
    ("wg", "weg"),
    ("kd", "kade"),
];
const ABBR_ES: &[(&str, &str)] = &[
    ("avenida", "av"),
    ("avda", "av"),
    ("doctor", "dr"),
    ("santa", "sta"),
    // Expanded to full OSM form so existing v3 shards work without rebuilding
    ("cl", "calle"),
    ("cra", "carrera"),
    ("crr", "carrera"),
    ("pza", "plaza"),
    ("plz", "plaza"),
    ("pje", "pasaje"),
    ("psje", "pasaje"),
    ("cam", "camino"),
    ("rbla", "rambla"),
    ("glta", "glorieta"),
    ("ctra", "carretera"),
    ("diag", "diagonal"),
    ("dg", "diagonal"),
    ("transv", "transversal"),
    ("tv", "transversal"),
    ("mz", "manzana"),
    ("urb", "urbanizacion"),
    ("gral", "general"),
    ("pdte", "presidente"),
];
const ABBR_PT: &[(&str, &str)] = &[
    ("avenida", "av"),
    ("doutor", "dr"),
    ("rua", "r"),
    ("santa", "sta"),
    ("tv", "travessa"),
    ("trav", "travessa"),
    ("estr", "estrada"),
    ("al", "alameda"),
    ("pc", "praca"),
    ("pca", "praca"),
    ("lgo", "largo"),
    ("rod", "rodovia"),
];
const ABBR_IT: &[(&str, &str)] = &[
    ("piazza", "pza"),
    ("pzz", "pza"),
    ("santa", "sta"),
    ("dottor", "dr"),
    ("vle", "viale"),
    ("cso", "corso"),
    ("lgo", "largo"),
    ("ple", "piazzale"),
    ("vic", "vicolo"),
    ("str", "strada"),
];
// Expanded strictly to full folded OSM forms so existing shards with `langs = 0` work without rebuilding (#45).
const ABBR_PL: &[(&str, &str)] = &[
    ("ul", "ulica"),
    ("al", "aleja"),
    ("pl", "plac"),
    ("os", "osiedle"),
    ("bulw", "bulwar"),
    ("skw", "skwer"),
    ("wyb", "wybrzeze"),
    ("gen", "generala"),
    ("ks", "ksiedza"),
    ("sw", "swietego"),
];
const ABBR_CS: &[(&str, &str)] = &[("ul", "ulice"), ("nam", "namesti"), ("tr", "trida"), ("nabr", "nabrezi"), ("sidl", "sidliste")];
const ABBR_SK: &[(&str, &str)] = &[("ul", "ulica"), ("nam", "namestie"), ("tr", "trieda"), ("nabr", "nabrezie"), ("sidl", "sidlisko")];
const ABBR_RU: &[(&str, &str)] = &[
    ("ул", "улица"),
    ("пер", "переулок"),
    ("пр", "проспект"),
    ("просп", "проспект"),
    ("прт", "проспект"),
    ("наб", "набережная"),
    ("бул", "бульвар"),
    ("бр", "бульвар"),
    ("пл", "площадь"),
    ("ш", "шоссе"),
    ("шос", "шоссе"),
    ("туп", "тупик"),
    ("прд", "проезд"),
    ("прзд", "проезд"),
    ("ал", "аллея"),
    ("кв", "квартал"),
    ("квл", "квартал"),
    ("мкр", "микрораион"),
    ("мкрн", "микрораион"),
];
const ABBR_UK: &[(&str, &str)] = &[
    ("вул", "вулиця"),
    ("ул", "вулиця"),
    ("пров", "провулок"),
    ("пер", "провулок"),
    ("пр", "проспект"),
    ("просп", "проспект"),
    ("наб", "набережна"),
    ("бул", "бульвар"),
    ("пл", "площа"),
    ("ш", "шосе"),
    ("туп", "тупик"),
];
const ABBR_KK: &[(&str, &str)] = &[
    ("көш", "көшесі"),
    ("кош", "көшесі"),
    ("даңғ", "даңғылы"),
    ("данг", "даңғылы"),
    ("орам", "орамы"),
    ("шағ", "шағынауданы"),
    ("тұи", "тұиығы"),
];
const ABBR_TR: &[(&str, &str)] = &[
    ("cad", "caddesi"),
    ("cd", "caddesi"),
    ("sok", "sokak"),
    ("sk", "sokak"),
    ("blv", "bulvari"),
    ("bulv", "bulvari"),
    ("mah", "mahallesi"),
    ("mh", "mahallesi"),
];
const ABBR_BG: &[(&str, &str)] = &[("ул", "улица"), ("бул", "булевард"), ("пл", "площад")];
const ABBR_YU: &[(&str, &str)] = &[("ul", "ulica"), ("bul", "bulevar"), ("ул", "улица"), ("бул", "булевар")];
const ABBR_RO: &[(&str, &str)] = &[
    ("str", "strada"),
    ("bd", "bulevardul"),
    ("bvd", "bulevardul"),
    ("blvd", "bulevardul"),
    ("sos", "soseaua"),
    ("cal", "calea"),
    ("al", "aleea"),
    ("pta", "piata"),
    ("intr", "intrarea"),
    ("spl", "splaiul"),
];
const ABBR_HU: &[(&str, &str)] =
    &[("u", "utca"), ("krt", "korut"), ("rkp", "rakpart"), ("sgt", "sugarut"), ("stny", "setany"), ("ltp", "lakotelep")];
const ABBR_EL: &[(&str, &str)] = &[("λεωφ", "λεωφοροσ"), ("πλ", "πλατεια"), ("οδ", "οδοσ"), ("παρ", "παροδοσ"), ("leof", "leoforos")];
const ABBR_SV: &[(&str, &str)] = &[("gt", "gatan"), ("vg", "vagen"), ("pl", "platsen"), ("gr", "grand")];
const ABBR_NO: &[(&str, &str)] = &[("gt", "gata"), ("vn", "veien"), ("pl", "plass")];
const ABBR_DA: &[(&str, &str)] = &[("gd", "gade"), ("blvd", "boulevard"), ("pl", "plads"), ("aqquserna", "aqq"), ("aqqusernga", "aqq")];
const ABBR_FI: &[(&str, &str)] = &[("kt", "katu"), ("pk", "polku"), ("kj", "kuja"), ("rn", "ranta")];
const ABBR_LT: &[(&str, &str)] = &[("aik", "aikste"), ("skg", "skersgatvis")];
const ABBR_LV: &[(&str, &str)] =
    &[("iel", "iela"), ("bulv", "bulvaris"), ("pr", "prospekts"), ("gat", "gatve"), ("lauk", "laukums"), ("al", "aleja")];
const ABBR_ET: &[(&str, &str)] = &[("tn", "tanav"), ("mnt", "maantee"), ("pst", "puiestee"), ("pl", "plats")];
const ABBR_ID: &[(&str, &str)] = &[("psn", "persiaran"), ("lbh", "lebuh"), ("lbr", "lebuhraya"), ("kp", "kampung"), ("kg", "kampung")];
const ABBR_VI: &[(&str, &str)] = &[("dg", "duong")];
const ABBR_AR: &[(&str, &str)] = &[("ش", "شارع"), ("ط", "طريق")];
const ABBR_HE: &[(&str, &str)] = &[("רח", "רחוב"), ("שד", "שדרות"), ("דר", "דרך"), ("ככר", "כיכר")];
const ABBR_UZ: &[(&str, &str)] = &[("koch", "kochasi"), ("kuch", "kochasi"), ("куч", "кучаси")];
const ABBR_AZ: &[(&str, &str)] = &[("kuc", "kucesi"), ("pr", "prospekti"), ("dong", "dongesi"), ("meyd", "meydani")];
const ABBR_IS: &[(&str, &str)] = &[("gt", "gata"), ("br", "braut"), ("vg", "vegur")];
const ABBR_SQ: &[(&str, &str)] = &[("rr", "rruga"), ("blv", "bulevardi"), ("sh", "sheshi")];
const ABBR_KA: &[(&str, &str)] = &[("ქ", "ქუჩა"), ("გამზ", "გამზირი"), ("ჩიხ", "ჩიხი"), ("შეს", "შესახვევი")];
const ABBR_HY: &[(&str, &str)] = &[("փ", "փողոց"), ("պ", "պողոտա"), ("պող", "պողոտա"), ("նրբ", "նրբանցք")];
const ABBR_FA: &[(&str, &str)] = &[("خ", "خيابان"), ("ك", "كوچه")];
const ABBR_TH: &[(&str, &str)] = &[];
const ABBR_KO: &[(&str, &str)] = &[];
const ABBR_TL: &[(&str, &str)] = &[("brgy", "barangay"), ("bgy", "barangay"), ("subd", "subdivision")];

const ABBR_TABLES: [&[(&str, &str)]; 40] = [
    ABBR_DE, ABBR_EN, ABBR_FR, ABBR_NL, ABBR_ES, ABBR_PT, ABBR_IT, ABBR_PL, ABBR_CS, ABBR_SK, ABBR_RU, ABBR_UK, ABBR_KK, ABBR_TR, ABBR_BG,
    ABBR_YU, ABBR_RO, ABBR_HU, ABBR_EL, ABBR_SV, ABBR_NO, ABBR_DA, ABBR_FI, ABBR_LT, ABBR_LV, ABBR_ET, ABBR_ID, ABBR_VI, ABBR_AR, ABBR_HE,
    ABBR_UZ, ABBR_AZ, ABBR_IS, ABBR_SQ, ABBR_KA, ABBR_HY, ABBR_FA, ABBR_TH, ABBR_KO, ABBR_TL,
];

/// Calls `f` for each abbreviation table enabled in `langs` in O(popcount(langs)) steps.
#[inline(always)]
fn for_each_abbr_table(mut langs: u64, mut f: impl FnMut(&'static [(&'static str, &'static str)]) -> bool) {
    while langs != 0 {
        let idx = langs.trailing_zeros() as usize;
        langs &= langs - 1;
        if let Some(&t) = ABBR_TABLES.get(idx) {
            if !f(t) {
                return;
            }
        }
    }
}

/// "oe" written for "ö": both sides the same way, so Schoenbrunn, Schönbrunn and Schonbrunn are one word.
fn umlaut(w: &str) -> String {
    if !(w.contains("ae") || w.contains("oe") || w.contains("ue")) {
        return w.to_string();
    }
    w.replace("ae", "a").replace("oe", "o").replace("ue", "u")
}

/// A folded word as the index keeps it.
pub fn canon(w: &str, langs: u64) -> String {
    canon_inner(w, langs, true)
}

/// Canonicalizes `w` for `langs`. When `expand_short` is false, short->long abbreviation rules (`from.len() < to.len()`,
/// e.g. `ch -> chemin`, `str -> strasse`, `ul -> ulica`) are skipped so a live autocomplete prefix at the end of a
/// query keeps matching literal words (`7000 Ch` -> `Chur`, `01067 Dr` -> `Dresden`), while long->short canonical
/// forms (`avenue -> av`, `street -> st`) and German umlaut folding still apply.
fn canon_inner(w: &str, langs: u64, expand_short: bool) -> String {
    if langs != 0 {
        let mut hit: Option<&'static str> = None;
        for_each_abbr_table(langs, |t| {
            if let Some(&(from, to)) = t.iter().find(|(from, _)| *from == w) {
                if expand_short || from.len() >= to.len() {
                    hit = Some(to);
                }
                return false;
            }
            true
        });
        if let Some(to) = hit {
            return if langs & DE != 0 { umlaut(to) } else { to.to_string() };
        }
        if langs & DE != 0 {
            // "Hauptstr" is "Hauptstraße"
            if w.len() > 5 && w.ends_with("str") {
                return umlaut(&format!("{w}asse"));
            }
            return umlaut(w);
        }
        // "Kalverstr" is "Kalverstraat" (only when not a live autocomplete prefix such as "Maastr" -> "Maastricht")
        if expand_short && langs & NL != 0 && w.len() > 5 && w.ends_with("str") {
            return format!("{w}aat");
        }
    }
    w.to_string()
}

/// If `w` is a short->long abbreviation (`from.len() < to.len()`, e.g. `hbf -> hauptbahnhof`, `ch -> chemin`,
/// `str -> strasse`) in `langs`, returns its canonical expanded form. Used on live prefix tokens so abbreviations
/// remain searchable alongside literal prefix matches.
pub fn short_abbr_expansion(w: &str, langs: u64) -> Option<String> {
    if langs == 0 {
        return None;
    }
    if langs & NL != 0 && w.len() > 5 && w.len() <= 32 && w.ends_with("str") {
        return Some(format!("{w}aat"));
    }
    if w.len() > 12 {
        return None;
    }
    let mut hit: Option<&'static str> = None;
    for_each_abbr_table(langs, |t| {
        if let Some(&(from, to)) = t.iter().find(|(from, _)| *from == w) {
            if from.len() < to.len() {
                hit = Some(to);
            }
            return false;
        }
        true
    });
    hit.map(|to| if langs & DE != 0 { umlaut(to) } else { to.to_string() })
}

/// While a word is still being typed: the canonical words whose written form it begins ("stree" begins
/// "street", which the index keeps as "st").
pub fn prefix_alts(w: &str, langs: u64) -> Vec<&'static str> {
    let mut out = Vec::new();
    if langs == 0 || w.len() < 2 {
        return out;
    }
    for_each_abbr_table(langs, |t| {
        for (from, to) in t {
            if from.len() > w.len() && from.starts_with(w) && !to.starts_with(w) && !out.contains(to) {
                out.push(*to);
            }
        }
        true
    });
    if langs & EN != 0 {
        for &(short, long) in DIR_EN {
            if long.len() > w.len() && long.starts_with(w) && !short.starts_with(w) && !out.contains(&short) {
                out.push(short);
            }
        }
    }
    out
}

/// Rewrites standalone Cyrillic hyphenated street abbreviations (`пр-т`, `б-р`, `пр-д`) before `fold`
/// splits on `-`, so no stray 1-letter suffix token (`т`, `р`, `д`) is left behind.
fn normalize_cyrillic_hyphen_abbr(t: &str) -> String {
    let mut out = String::with_capacity(t.len() + 16);
    for (i, part) in t.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let clean = part.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
        let lower = clean.to_lowercase();
        let repl = match lower.as_str() {
            "пр-т" => Some("проспект"),
            "б-р" => Some("бульвар"),
            "пр-д" => Some("проезд"),
            // Kazakh and Mongolian
            "к-сі" => Some("көшесі"),
            "д-лы" => Some("даңғылы"),
            "гдж" => Some("гудамж"),
            _ => None,
        };
        if let Some(r) = repl {
            out.push_str(r);
        } else {
            out.push_str(part);
        }
    }
    out
}

/// The words of a name or a query, in the index's form.
pub fn words(t: &str, langs: u64) -> Vec<String> {
    words_query(t, langs, false)
}

/// Like `words`, optionally keeping the last word unexpanded across short->long abbreviation rules
/// (`preserve_last_short`) so live autocomplete prefixes (`7000 Ch` -> `Chur`) are not rewritten into street types.
pub fn words_query(t: &str, langs: u64, preserve_last_short: bool) -> Vec<String> {
    // (the turned comma of Uzbek is a part of the letter: "koʻchasi", which people write "ko'chasi")
    let joined;
    let t = if langs & UZ != 0 && t.contains(APOSTROPHES) {
        joined = t.replace(APOSTROPHES, "");
        joined.as_str()
    } else {
        t
    };
    // (full-width digits, dashes between digits, and Japanese block numbers written in kanji)
    let folded = if t.is_ascii() {
        fold(t)
    } else if (langs & (RU | UK | KK | BG) != 0 && t.contains('-'))
        || (t.as_bytes().contains(&0xD0) && t.contains(['г', 'Г']) && (t.contains("гдж") || t.to_lowercase().contains("гдж")))
    {
        let h = normalize_cyrillic_hyphen_abbr(t);
        fold(&normalize_numbers_cow(&h))
    } else {
        fold(&normalize_numbers_cow(t))
    };
    let mut out = Vec::new();
    let mut parts = folded.split(' ').filter(|w| !w.is_empty()).peekable();
    while let Some(w) = parts.next() {
        let expand_short = !(preserve_last_short && parts.peek().is_none());
        if w.as_bytes().iter().all(|&b| b < 0xE0) || !w.chars().any(is_ngram_script) {
            out.push(canon_inner(w, langs, expand_short));
            continue;
        }
        // runs of a script without spaces become overlapping pairs; the rest stay words
        let chars: Vec<char> = w.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let ng = is_ngram_script(chars[i]) || (chars[i] as u32 >= 0x900 && is_combining_mark(chars[i]));
            let mut j = i;
            while j < chars.len() && (is_ngram_script(chars[j]) || (chars[j] as u32 >= 0x900 && is_combining_mark(chars[j]))) == ng {
                j += 1;
            }
            let run = &chars[i..j];
            if !ng {
                let run_expand = expand_short || j < chars.len();
                out.push(canon_inner(&run.iter().collect::<String>(), langs, run_expand));
            } else if run.len() == 1 {
                if langs & TH != 0 && expand_short {
                    match run[0] {
                        'ถ' => {
                            out.push("ถน".to_string());
                            out.push("นน".to_string());
                        }
                        'ซ' => {
                            out.push("ซอ".to_string());
                            out.push("อย".to_string());
                        }
                        c => out.push(c.to_string()),
                    }
                } else {
                    out.push(run[0].to_string());
                }
            } else {
                for p in run.windows(2) {
                    out.push(p.iter().collect());
                }
            }
            i = j;
        }
    }
    out
}

/// A query as the search reads it: the text, and the house numbers apart from it.
#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    /// the query without its house numbers: its words, and numbers that are part of a name (`266` in `国道266号`,
    /// `101` in `US-101`), are all required
    pub text: String,
    /// house numbers as normalised for the index (`norm_num`), and how many digits lead
    pub nums: Vec<(String, usize)>,
    /// byte offset in `text` where the first `,` segment ended, when the query contained a comma
    pub comma_at: Option<usize>,
    /// the length of `text` at the last house number of a query without a comma ("Via Mascali 77 Roma"), when
    /// words stand on both sides of it
    pub num_at: Option<usize>,
    /// a house number stands before the first comma: the street comes first ("Dol 8, Stari trg ob Kolpi")
    pub house_before_comma: bool,
    /// a number appeared before the first comma alongside text (including 4-digit houses like "Uruguay 4502, Salto")
    pub has_pre_comma_num: bool,
    /// bitmask of `nums[k]` indices (for `k < 32`) that appeared after the first comma
    pub num_after_comma_mask: u32,
    /// true when a two-token leading bare number + street-kind query (`"100 avenue"`, `"52 st"`) was kept in
    /// `text` as a potential English numbered street, leaving it ambiguous with `<housenumber> <street_type>`
    /// during live autocomplete (#80)
    pub ambiguous_leading_num: bool,
    /// Australia, New Zealand: the house number of `nums` that was written with a unit, and the two as written ("4",
    /// "40/4"), because many of these units have a point of their own on the map
    pub unit: Option<(String, String)>,
}

const KANJI_DIGITS: &str = "〇一二三四五六七八九";

/// Kanji numerals up to 99 written as digits ("二十三" as "23"); None when `t` is not such a numeral.
fn kanji_number(t: &[char]) -> Option<u32> {
    let d = |c: char| KANJI_DIGITS.chars().position(|k| k == c).map(|v| v as u32);
    match t {
        [a] => d(*a).or((*a == '十').then_some(10)),
        ['十', b] => d(*b).map(|v| 10 + v),
        [a, '十'] => d(*a).map(|v| v * 10),
        [a, '十', b] => Some(d(*a)? * 10 + d(*b)?),
        _ => None,
    }
}

/// True iff `q` contains any code point that `normalize_numbers` can rewrite (non-ASCII digits handled by
/// `asia::ascii_digit`, full-width ASCII, Unicode dashes, or Japanese block markers `丁`/`番`/`号`/`条`/`段`).
#[inline]
fn needs_number_norm(q: &str) -> bool {
    if q.as_bytes().iter().all(|&b| b < 0xD9) {
        return false;
    }
    q.chars().any(|c| {
        let u = c as u32;
        matches!(u, 0x2010..=0x2015 | 0x2212 | 0x30FC | 0xFF01..=0xFF5E | 0xFF70)
            || matches!(c, '丁' | '番' | '号' | '条' | '段')
            || crate::asia::ascii_digit(c) != c
    })
}

fn normalize_numbers_cow(q: &str) -> std::borrow::Cow<'_, str> {
    if !needs_number_norm(q) {
        std::borrow::Cow::Borrowed(q)
    } else {
        std::borrow::Cow::Owned(normalize_numbers_inner(q))
    }
}

/// Numbers as people type them anywhere: full-width digits and letters as plain ones, the dashes between digits
/// as `-`; Japanese block numbers in their written forms (`三丁目` as `3丁目`, `604番3号` and `604番地3` as `604-3`).
pub fn normalize_numbers(q: &str) -> String {
    normalize_numbers_cow(q).into_owned()
}

fn normalize_numbers_inner(q: &str) -> String {
    let mut chars: Vec<char> = q
        .chars()
        .map(|c| match c as u32 {
            0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => crate::asia::ascii_digit(c),
        })
        .collect();
    // kanji numerals before 丁目, 番地, 番, 号, 条 or 段
    let mut i = 0;
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    while i < chars.len() {
        let limit = (i + 4).min(chars.len());
        let j = (i..limit).find(|&k| !(KANJI_DIGITS.contains(chars[k]) || chars[k] == '十')).unwrap_or(limit);
        if j > i && j - i <= 3 && j < chars.len() && matches!(chars[j], '丁' | '番' | '号' | '条' | '段') {
            if let Some(n) = kanji_number(&chars[i..j]) {
                out.extend(n.to_string().chars());
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    chars = out;
    let digit = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_digit());
    let mut out: Vec<char> = Vec::with_capacity(chars.len());
    let mut run_has_dash = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let prev = out.last();
        // a dash of any kind between digits
        if matches!(c, '−' | '‐' | '‑' | '‒' | '–' | '—' | 'ー' | '―' | '－' | 'ｰ') && digit(prev) && digit(chars.get(i + 1))
        {
            out.push('-');
            run_has_dash = true;
            i += 1;
            continue;
        }
        // 番地 or 番 between digits
        if c == '番' && digit(prev) {
            let skip = if chars.get(i + 1) == Some(&'地') { 2 } else { 1 };
            if digit(chars.get(i + skip)) {
                out.push('-');
                run_has_dash = true;
                i += skip;
                continue;
            }
            if chars.get(i + skip).is_none_or(|c| c.is_whitespace() || *c == ',') {
                // (the block alone: "604番地")
                i += skip;
                continue;
            }
        }
        // 号 closing a block and house ("604-3号")
        if c == '号' && digit(prev) && run_has_dash {
            i += 1;
            continue;
        }
        if c == '-' {
            run_has_dash = true;
        } else if !c.is_ascii_digit() {
            run_has_dash = false;
        }
        out.push(c);
        i += 1;
    }
    out.into_iter().collect()
}

/// A UK postcode at a token: the outward code (`G2`, `SW1A`, `CA14`, `W1D`) with the inward code (`2ND`) in the
/// next token or in the same one. Returns the postcode as `norm_num` gives it, and whether it took the next token.
fn uk_postcode(t: &str, next: Option<&str>) -> Option<(String, bool)> {
    fn outward(s: &[u8]) -> bool {
        let letters = s.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        (1..=2).contains(&letters)
            && s.len() > letters
            && s[letters].is_ascii_digit()
            && s.len() <= letters + 2
            && s[letters + 1..].iter().all(|b| b.is_ascii_alphanumeric())
    }
    fn inward(s: &[u8]) -> bool {
        s.len() == 3 && s[0].is_ascii_digit() && s[1].is_ascii_alphabetic() && s[2].is_ascii_alphabetic()
    }
    let b = t.as_bytes();
    if !t.is_ascii() {
        return None;
    }
    if outward(b) {
        if let Some(n) = next.filter(|n| n.is_ascii() && inward(n.as_bytes())) {
            return Some((crate::build::norm_num(&format!("{t}{n}")), true));
        }
        return None;
    }
    if b.len() >= 5 && b.len() <= 7 && outward(&b[..b.len() - 3]) && inward(&b[b.len() - 3..]) {
        return Some((crate::build::norm_num(t), false));
    }
    None
}

/// A Dutch postcode (`3521 CB` or `3521CB`): four digits (`1000`..=`9999`) followed by two ASCII letters
/// (excluding PostNL's unused `SA`, `SD`, `SS`). Gated to NL shards by `parse_for` so four-digit postcodes or
/// house numbers followed by two-letter words (`3100 St Pölten`, `1010 Am Graben`, `1234 NE Main St`) in other
/// countries are never eaten.
pub(crate) fn nl_postcode(t: &str, raw_next: Option<&str>) -> Option<(String, bool)> {
    fn valid_pair(p: &[u8]) -> bool {
        p.len() == 2
            && p[0].is_ascii_alphabetic()
            && p[1].is_ascii_alphabetic()
            && !matches!((p[0].to_ascii_lowercase(), p[1].to_ascii_lowercase()), (b's', b'a') | (b's', b'd') | (b's', b's'))
    }
    let b = t.as_bytes();
    if !t.is_ascii() || b.len() < 4 || !matches!(b[0], b'1'..=b'9') || !b[1..4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    if b.len() == 6 && valid_pair(&b[4..6]) {
        return Some((crate::build::norm_num(t), false));
    }
    if b.len() == 4 {
        if let Some(rn) = raw_next {
            let clean = rn.trim_end_matches([',', ';']);
            if clean.is_ascii() && valid_pair(clean.as_bytes()) {
                return Some((crate::build::norm_num(&format!("{t}{clean}")), true));
            }
        }
    }
    None
}

/// Country-specific postcode parsing mode passed to `parse_for`.
/// Unambiguous global shapes (UK `EC3R 7LP`, CA `K1A 0B1`, PT `1000-001`, BR `01310-100`) are always parsed;
/// shapes that could collide with house numbers or words in other countries are gated by shard country.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PostcodeMode {
    #[default]
    Default,
    /// Netherlands (`3521 CB` / `3521CB`)
    Nl,
    /// Ireland Eircode (`D02 X285` / `D02X285`)
    Ie,
    /// Poland (`31-019`)
    Pl,
    /// Czechia, Slovakia, Sweden, Greece (`110 00`, `811 01`, `111 22`, `113 61`)
    Spaced5,
    /// Australia, New Zealand (`3/246 Swanston St` -> unit `3`, house number `246`)
    UnitSlash,
    /// Bulgaria (block numbers `бл. 19`)
    Bg,
    /// Malta (postcodes `MLH 9064`, house numbers `E13` and `Block 4`)
    Mt,
    /// Türkiye (streets named by a number: `52-2. Sokak`)
    Tr,
    /// Spain (houses without a number: `S/N`, `S-N`)
    Es,
    /// Former Yugoslavia (houses without a number: `bb`, `бб`)
    Bb,
    /// Mexico (houses numbered by block and lot: `MZ 114 LOTE 36`)
    Mx,
    /// Colombia (`# 15-90`: the crossing street and the metres from it, `# 27 CA 14`)
    Co,
    /// United States (grid numbers `N162W19361`, half numbers `1426 1/2`, lettered streets `428 M St NW`)
    Us,
    /// Argentina (postcodes that begin with the province's letter: `B1650`, `C1408AAZ`)
    Ar,
    /// Bolivia, Guyana, Peru, Venezuela (lettered and labelled house numbers: `F-12`, `MZ 37`, `Lote 7`, `Bloque 01`)
    Andes,
    /// Ecuador (as `Andes`, and the numbers of Quito written apart: `E12 203`, `E8 - 126`)
    Ec,
    /// South and West Asia (streets named by a number, lettered and labelled house numbers: `asia::roles`)
    Asia,
    /// China, Japan, Taiwan (addresses without spaces: `asia::split_joined`)
    Han,
    /// The Caribbean, Greenland, Puerto Rico (lettered house numbers before or behind the street, postcodes of the islands)
    Caribbean,
    /// France and its overseas territories, Monaco, Haiti (`2 bis`, `17 ter`)
    Fr,
    /// Spanish-speaking Central America and Caribbean (`6a Calle 3-27`, `Calle 17 #1001`: the house number stands last)
    Central,
    /// Africa (house numbers `J132`, `MKS/KSN/2012`, streets `Rue 12.275`, Ghana's postcodes `GA-216-2036`). Not South
    /// Africa, where `R55` is a road, nor Eswatini, whose postcodes are `H100`.
    Africa,
    /// No country: the second reading of a query whose numbers may be those of a name (`Jalan 18/2`, `Simpang 50`)
    Named,
}

impl PostcodeMode {
    pub const COUNT: usize = 24;

    /// The rules for a query in the shard of `cc`. Puerto Rico is in the shard of the United States, Aruba and Curaçao in
    /// that of the Netherlands.
    #[inline]
    pub fn of(cc: &str, q: &str) -> Self {
        if cc == "us" && crate::caribbean::is_puerto_rico(q) {
            return Self::Caribbean;
        }
        if cc == "nl" && crate::caribbean::is_dutch_caribbean(q) {
            return Self::Caribbean;
        }
        Self::from_cc(cc)
    }

    #[inline]
    pub fn from_cc(cc: &str) -> Self {
        match cc {
            "nl" => Self::Nl,
            "ie" => Self::Ie,
            "pl" => Self::Pl,
            "cz" | "sk" | "se" | "gr" => Self::Spaced5,
            "au" | "nz" | "fj" => Self::UnitSlash,
            "bg" => Self::Bg,
            "mt" => Self::Mt,
            "tr" => Self::Tr,
            "es" => Self::Es,
            "mx" => Self::Mx,
            "co" => Self::Co,
            "us" => Self::Us,
            "ar" => Self::Ar,
            "bo" | "gy" | "pe" | "ve" => Self::Andes,
            "ec" => Self::Ec,
            "ba" | "hr" | "me" | "mk" | "rs" => Self::Bb,
            "ae" | "af" | "am" | "az" | "bd" | "bh" | "bn" | "id" | "in" | "iq" | "ir" | "jo" | "kh" | "kw" | "la" | "lb" | "lk" | "mm"
            | "mv" | "my" | "np" | "om" | "ph" | "pk" | "ps" | "qa" | "sa" | "sg" | "sy" | "th" | "uz" | "vn" | "ye" => Self::Asia,
            "cn" | "jp" | "tw" => Self::Han,
            "ag" | "ai" | "bb" | "bm" | "bs" | "bz" | "dm" | "gd" | "gl" | "jm" | "kn" | "ky" | "lc" | "ms" | "tc" | "tt" | "vc" | "vg" => {
                Self::Caribbean
            }
            "fr" | "ht" | "mc" => Self::Fr,
            "cr" | "cu" | "do" | "gt" | "hn" | "ni" | "pa" | "sv" => Self::Central,
            "ao" | "bf" | "bi" | "bj" | "bw" | "cd" | "cf" | "cg" | "ci" | "cm" | "cv" | "dj" | "dz" | "eg" | "er" | "et" | "ga" | "gh"
            | "gm" | "gn" | "gq" | "gw" | "ke" | "km" | "lr" | "ls" | "ly" | "ma" | "mg" | "ml" | "mr" | "mu" | "mw" | "mz" | "na"
            | "ne" | "ng" | "rw" | "sc" | "sd" | "sl" | "sn" | "so" | "ss" | "st" | "td" | "tg" | "tn" | "tz" | "ug" | "zm" | "zw" => {
                Self::Africa
            }
            _ => Self::Default,
        }
    }
}

/// A Canadian postal code (`K1A 0B1` or `K1A0B1`, format `A1A 1A1`). Unambiguous globally.
fn ca_postcode(t: &str, next: Option<&str>) -> Option<(String, bool)> {
    fn valid_letter(b: u8) -> bool {
        b.is_ascii_alphabetic() && !matches!(b.to_ascii_lowercase(), b'd' | b'f' | b'i' | b'o' | b'q' | b'u')
    }
    fn fsa(s: &[u8]) -> bool {
        s.len() == 3
            && valid_letter(s[0])
            && !matches!(s[0].to_ascii_lowercase(), b'w' | b'z')
            && s[1].is_ascii_digit()
            && valid_letter(s[2])
    }
    fn ldu(s: &[u8]) -> bool {
        s.len() == 3 && s[0].is_ascii_digit() && valid_letter(s[1]) && s[2].is_ascii_digit()
    }
    let b = t.as_bytes();
    if !t.is_ascii() {
        return None;
    }
    if fsa(b) {
        if let Some(n) = next.filter(|n| n.is_ascii() && ldu(n.as_bytes())) {
            return Some((crate::build::norm_num(&format!("{t}{n}")), true));
        }
        return None;
    }
    if b.len() == 6 && fsa(&b[..3]) && ldu(&b[3..6]) {
        return Some((crate::build::norm_num(t), false));
    }
    None
}

/// An Irish Eircode (`D02 X285`, `D6W H522`, or `D02X285`). Gated to IE shards.
fn ie_postcode(t: &str, raw_next: Option<&str>) -> Option<(String, bool)> {
    fn routing_key(s: &[u8]) -> bool {
        s.len() == 3
            && s[0].is_ascii_alphabetic()
            && s[1].is_ascii_digit()
            && (s[2].is_ascii_digit() || (s[0].eq_ignore_ascii_case(&b'd') && s[1] == b'6' && s[2].eq_ignore_ascii_case(&b'w')))
    }
    fn eircode_char(b: u8) -> bool {
        b.is_ascii_digit()
            || matches!(
                b.to_ascii_lowercase(),
                b'a' | b'c' | b'd' | b'e' | b'f' | b'h' | b'k' | b'n' | b'p' | b'r' | b't' | b'v' | b'w' | b'x' | b'y'
            )
    }
    let b = t.as_bytes();
    if !t.is_ascii() {
        return None;
    }
    if b.len() == 7 && routing_key(&b[..3]) && b[3..7].iter().all(|&c| eircode_char(c)) {
        return Some((crate::build::norm_num(t), false));
    }
    if routing_key(b) {
        if let Some(rn) = raw_next {
            let clean = rn.trim_end_matches([',', ';']);
            let nb = clean.as_bytes();
            if clean.is_ascii() && nb.len() == 4 && nb.iter().all(|&c| eircode_char(c)) && nb.iter().any(u8::is_ascii_digit) {
                return Some((crate::build::norm_num(&format!("{t}{clean}")), true));
            }
        }
    }
    None
}

/// Hyphenated numeric postcodes: Brazil (`01310-100`), Portugal (`1000-001`), and (when `pl` is true) Poland (`31-019`).
fn hyphen_postcode(t: &str, pl: bool) -> Option<String> {
    if !t.is_ascii() {
        return None;
    }
    let b = t.as_bytes();
    let is_br = b.len() == 9 && b[5] == b'-' && b[..5].iter().all(u8::is_ascii_digit) && b[6..].iter().all(u8::is_ascii_digit);
    let is_pt = b.len() == 8 && b[4] == b'-' && b[..4].iter().all(u8::is_ascii_digit) && b[5..].iter().all(u8::is_ascii_digit);
    let is_pl = pl && b.len() == 6 && b[2] == b'-' && b[..2].iter().all(u8::is_ascii_digit) && b[3..].iter().all(u8::is_ascii_digit);
    (is_br || is_pt || is_pl).then(|| crate::build::norm_num(t))
}

/// USPS ZIP+4 (`59301-3110` -> `59301`): 5 digits, hyphen, 4 digits. Unambiguous globally.
pub fn us_zip4(t: &str) -> Option<&str> {
    let b = t.as_bytes();
    (b.len() == 10 && b[5] == b'-' && b[..5].iter().all(u8::is_ascii_digit) && b[6..].iter().all(u8::is_ascii_digit)).then(|| &t[..5])
}

/// Spaced European country-prefixed 5-digit postcodes (`S-431 36`, `SE-221 85`, `CZ-110 00`, `SK-811 01`,
/// `GR-113 61`).
pub fn strip_spaced_postal_country_prefix(t: &str, raw_next: Option<&str>) -> Option<(&'static str, String)> {
    if !t.is_ascii() {
        return None;
    }
    let (prefix, head) = t.split_once('-')?;
    let hb = head.as_bytes();
    if hb.len() != 3 || !hb.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let cc = if prefix.eq_ignore_ascii_case("s") || prefix.eq_ignore_ascii_case("se") {
        "se"
    } else if prefix.eq_ignore_ascii_case("cz") {
        "cz"
    } else if prefix.eq_ignore_ascii_case("sk") {
        "sk"
    } else if prefix.eq_ignore_ascii_case("gr") {
        "gr"
    } else {
        return None;
    };
    let tail = raw_next?.trim_end_matches([',', ';']);
    let tb = tail.as_bytes();
    if tail.is_ascii() && tb.len() == 2 && tb.iter().all(u8::is_ascii_digit) {
        Some((cc, format!("{head}{tail}")))
    } else {
        None
    }
}

/// Spaced 5-digit postcodes (`110 00`, `811 01`, `111 22`, `113 61`) used in CZ, SK, SE and GR. Gated to those
/// shards.
fn spaced5_postcode(t: &str, raw_next: Option<&str>) -> Option<(String, bool)> {
    let b = t.as_bytes();
    if !t.is_ascii() || b.len() != 3 || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if let Some(rn) = raw_next {
        let clean = rn.trim_end_matches([',', ';']);
        let nb = clean.as_bytes();
        if clean.is_ascii() && nb.len() == 2 && nb.iter().all(u8::is_ascii_digit) {
            return Some((format!("{t}{clean}"), true));
        }
    }
    None
}

/// A Maltese postcode (`MLH 9064` or `MLH9064`): three letters and four digits. Gated to MT shards.
fn mt_postcode(t: &str, next: Option<&str>) -> Option<(String, bool)> {
    let letters = |s: &[u8]| s.len() == 3 && s.iter().all(u8::is_ascii_alphabetic);
    let digits = |s: &[u8]| s.len() == 4 && s.iter().all(u8::is_ascii_digit);
    let b = t.as_bytes();
    if b.len() == 7 && letters(&b[..3]) && digits(&b[3..]) {
        return Some((crate::build::norm_num(t), false));
    }
    let n = next.filter(|n| letters(b) && digits(n.as_bytes()))?;
    Some((crate::build::norm_num(&format!("{t}{n}")), true))
}

/// A number after a label ("бл. 19", "бл.19", "Block 4"): the label is the lower-case text before the digits.
/// Returns the number's text and whether it took the next token.
fn labelled_num<'a>(t: &'a str, next: Option<&'a str>, labels: &[&str]) -> Option<(&'a str, bool)> {
    let at = t.find(|c: char| c.is_ascii_digit()).unwrap_or(t.len());
    let label = t[..at].trim_end_matches('.').to_lowercase();
    if !labels.contains(&label.as_str()) {
        return None;
    }
    if at < t.len() {
        return Some((&t[at..], false));
    }
    next.filter(|n| n.starts_with(|c: char| c.is_ascii_digit())).map(|n| (n, true))
}

/// The endings of Cyrillic and Georgian ordinals in street names ("8-ми март", "5-ы завулак", "10-ї бригади",
/// "28-ма лінія", "4-го полка", "21-ე ქუჩა"). A house number has one letter after a dash ("12-Б"), so two or three
/// are an ordinal, unless they are a label.
fn is_cyrillic_ordinal_suffix(suf: &str) -> bool {
    let low = suf.to_lowercase();
    let is_letter = |c: char| c.is_alphabetic() && ('\u{0400}'..='\u{052F}').contains(&c) || ('\u{10D0}'..='\u{10FF}').contains(&c);
    match low.chars().count() {
        1 => matches!(low.as_str(), "ы" | "і" | "ї" | "ე"),
        2 | 3 => low.chars().all(is_letter) && !matches!(low.as_str(), "бл" | "вл" | "кв" | "ст" | "стр" | "лит" | "под" | "оф"),
        _ => false,
    }
}

/// Whether "1-а" at `idx` is an ordinal ("1-а Мирна вулиця 12", "вулиця 5-а Текстильна 57") and not the house "1а":
/// it begins the segment, or only a street kind is before it, and a word and then a number follow.
fn is_feminine_ordinal(tokens: &[&str], idx: usize, suf: &str) -> bool {
    let starts = |t: &&str, f: fn(char) -> bool| t.starts_with(f);
    matches!(suf, "а" | "А")
        && match idx {
            0 => true,
            1 => is_street_kind(&fold(tokens[0]), ALL_LANGS),
            _ => false,
        }
        && tokens.get(idx + 1).is_some_and(|t| starts(t, char::is_alphabetic))
        && tokens[idx + 1..].iter().any(|t| starts(t, |c| c.is_ascii_digit()))
}

/// A house number of a letter and up to three digits (`E13`, `Q1`).
fn is_lettered_num(t: &str) -> bool {
    let b = t.as_bytes();
    (2..=4).contains(&b.len()) && b[0].is_ascii_alphabetic() && b[1..].iter().all(u8::is_ascii_digit)
}

/// "Sin número" ("S/N", "S-N"), normalised: the house has no number, and the register says so in its place.
const NO_NUMBER: &str = "sn";

/// Whether a number of `Parsed::nums` says that the house has none ("S/N", "bb" for "bez broja").
pub fn is_no_number(q: &str) -> bool {
    matches!(q, NO_NUMBER | "bb" | "бб")
}

/// Whether a number of `Parsed::nums` without leading digits is a house number ("ev148", "бл19", "block4", "e13")
/// and not a postcode shape ("mlh9064", "ec3r7lp").
pub fn is_text_house_number(q: &str) -> bool {
    let labelled = ["ev", "бл", "block", "mz"]
        .iter()
        .chain(ANDEAN_LABELS)
        .any(|l| q.strip_prefix(l).is_some_and(|d| d.starts_with(|c: char| c.is_ascii_digit())));
    // ("MZ: RR-1")
    let lettered_block = q.strip_prefix("mz").is_some_and(|d| d.len() <= 4 && d.ends_with(|c: char| c.is_ascii_digit()));
    let block_lot = q.starts_with("mz") && q.contains("lote");
    labelled || lettered_block || block_lot || is_lettered_num(q) || is_block_house(q) || is_no_number(q) || is_grid_num(q)
}

/// Whether a number of `Parsed::nums` without leading digits is a house number in the country `cc`. In Africa it is one
/// that begins with a letter ("j132", "mkskns2012", "e4913", "bâtiment12"), unless it is a postcode of Ghana ("ga2162036").
pub fn is_house_number_in(q: &str, cc: &str) -> bool {
    is_text_house_number(q) || (PostcodeMode::from_cc(cc) == PostcodeMode::Africa && is_african_num(q))
}

fn is_african_num(q: &str) -> bool {
    let gh_postcode = q.is_ascii() && matches!(q.len(), 9 | 10) && q.bytes().skip(2).all(|b| b.is_ascii_digit());
    let ascii_code = q.is_ascii()
        && q.len() <= 16
        && q.starts_with(|c: char| c.is_ascii_alphabetic())
        && q.bytes().any(|b| b.is_ascii_digit())
        && !gh_postcode;
    ascii_code || q.strip_prefix("bâtiment").is_some_and(|d| d.starts_with(|c: char| c.is_ascii_digit()) && d.len() <= 8)
}

/// Whether `t` is a code of several parts: "MKS/KSN/2012", "B-H-S-52", "MNY/BWN", not "Covid-19".
fn is_code_of_parts(t: &str) -> bool {
    t.contains('/') || t.matches(['-', ':']).count() > 1
}

/// Words before a house number in Africa.
const AFRICAN_LABELS: &[&str] = &[
    "plot",
    "shop",
    "unit",
    "villa",
    "loja",
    "stand",
    "porte",
    "chalet",
    "cottage",
    "immeuble",
    "bâtiment",
    "batiment",
    "flat",
    "block",
    "blok",
    "bloc",
    "bloco",
    "house",
    "room",
];

/// Labels that also end the name of an object or a street ("Police Barracks House 4", "Makeni Villa"): a house number only
/// before the street.
fn is_part_label(t: &str) -> bool {
    let word = t.trim_end_matches(|c: char| !c.is_alphabetic()).to_lowercase();
    matches!(word.as_str(), "block" | "blok" | "bloc" | "bloco" | "house" | "room" | "villa")
}

/// The house number that `t` is in Africa, normalised: "J132", "IP48", "E49/13", "MKS/KSN/2012". Four letters or more
/// before the digits are a name ("Area25").
fn african_num(t: &str) -> Option<String> {
    let code = t.starts_with(|c: char| c.is_ascii_alphabetic())
        && t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'/' | b':' | b'.' | b'_'));
    let letters = t.bytes().take_while(u8::is_ascii_alphabetic).count();
    let norm = crate::build::norm_num(t);
    (code && (letters <= 3 || is_code_of_parts(t)) && is_african_num(&norm)).then_some(norm)
}

/// Whether a code after `t` names a road ("Road M4", "Route N1", "Estrada N2").
fn is_road_word(t: &str) -> bool {
    matches!(
        fold(t).as_str(),
        "road"
            | "rd"
            | "highway"
            | "street"
            | "rue"
            | "route"
            | "rte"
            | "autoroute"
            | "nationale"
            | "rua"
            | "estrada"
            | "avenue"
            | "avenida"
    )
}

/// Whether `t` is the number of a street of Cotonou ("Rue 12.275"), Ouagadougou or Bobo-Dioulasso ("Rue 10.73"): its
/// district, then the street.
fn is_dotted_street_number(t: &str) -> bool {
    t.split_once('.').is_some_and(|(a, b)| {
        (1..=2).contains(&a.len()) && (2..=3).contains(&b.len()) && a.bytes().chain(b.bytes()).all(|b| b.is_ascii_digit())
    })
}

/// A postcode of Ghana's digital addresses ("GA-216-2036", "E3-0905-0471").
fn is_gh_postcode(t: &str) -> bool {
    let mut parts = t.split('-');
    let digits = |p: Option<&str>, len: std::ops::RangeInclusive<usize>| {
        p.is_some_and(|p| len.contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
    };
    let region =
        parts.next().is_some_and(|p| p.len() == 2 && p.as_bytes()[0].is_ascii_alphabetic() && p.as_bytes()[1].is_ascii_alphanumeric());
    region && digits(parts.next(), 3..=4) && digits(parts.next(), 4..=4) && parts.next().is_none()
}

/// An Argentine postcode since 1998: the letter of the province, the old four digits and often three letters for the block.
fn is_ar_postcode(t: &str) -> bool {
    let b = t.as_bytes();
    matches!(b.len(), 5 | 8)
        && b[0].is_ascii_alphabetic()
        && b[1..5].iter().all(u8::is_ascii_digit)
        && b[5..].iter().all(u8::is_ascii_alphabetic)
}

/// A house number that begins with a letter ("N36-04", "Oe5-551", "F-12", "C41"), normalised.
fn andean_num(t: &str) -> Option<String> {
    let norm = crate::build::norm_num(t);
    let plain = t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '\'' | 'ñ' | 'Ñ'));
    (plain && (is_lettered_num(&norm) || is_grid_num(&norm) || (t.contains('-') && is_block_house(&norm)))).then_some(norm)
}

/// A Peruvian block and the house in it, with a letter behind or with the block Ñ ("C-1B", "H-10A", "Ñ-13"), normalised.
fn is_block_house(q: &str) -> bool {
    let Some(rest) = q.strip_prefix(|c: char| c.is_ascii_alphabetic() || c == 'ñ') else { return false };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let letter = &rest[digits..];
    (1..=3).contains(&digits)
        && letter.len() <= 1
        && letter.bytes().all(|b| b.is_ascii_alphabetic())
        && (letter.len() == 1 || q.starts_with('ñ'))
}

/// What stands in for a house number between Venezuela and Bolivia: a block, a lot, a building, a floor, a kilometre.
const ANDEAN_LABELS: &[&str] = &[
    "lote", "lot", "lt", "local", "km", "casa", "bloque", "edificio", "piso", "oficina", "galpon", "galpón", "bodega", "manzana",
    "parcela", "sector", "nivel", "aula",
];

/// A lettered or labelled house number from the first of `tokens` on ("N36-04", "N 24-275", "MZ 37", "MZ: RR-1", "Bloque 01",
/// "km180"), as the shard stores it, and how many tokens it takes. A label other than the block counts only where the
/// address has no number yet (`first`). Only `quito` joins "E8 - 126" and "E12 203": in Peru "Asentamiento E8 76" is a street.
fn andean_house_number(tokens: &[&str], first: bool, quito: bool) -> Option<(String, usize)> {
    let token = |i: usize| tokens.get(i).map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()));
    let digits = |n: &str, max: usize| (1..=max).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit());
    let t = token(0)?;
    let norm = crate::build::norm_num(t);
    let label = if norm == "mza" { "mz" } else { norm.as_str() };
    if label == "mz" || (first && ANDEAN_LABELS.contains(&label)) {
        let raw = token(1)?;
        let value = crate::build::norm_num(raw);
        let block = label == "mz" && value.len() <= 4 && value.is_ascii() && value.ends_with(|c: char| c.is_ascii_digit());
        // ("Transversal Parcela 5-6 39" is a street and its number)
        let whole = digits(&value, 5) && (label != "parcela" || !raw.contains('-'));
        return (block || whole).then(|| (format!("{label}{value}"), 2));
    }
    // ("km180", "lote001")
    let glued = |l: &str| norm.strip_prefix(l).is_some_and(|d| digits(d, 4));
    if first && (glued("mz") || ANDEAN_LABELS.iter().any(|l| glued(l))) {
        return Some((norm, 1));
    }
    // ("N 24-275" is written apart as often as together)
    if is_en_cardinal_dir(t) && t.len() == 1 || t.eq_ignore_ascii_case("oe") {
        if let Some(n) = token(1).filter(|n| n.contains('-') && n.starts_with(|c: char| c.is_ascii_digit())) {
            return andean_num(&format!("{t}{n}")).map(|n| (n, 2));
        }
    }
    let number = andean_num(t)?;
    // (the cross street, then the distance from it)
    if quito && is_quito_cross_street(&number) {
        let taken = if token(1) == Some("") { 3 } else { 2 };
        if let Some(n) = token(taken - 1).filter(|n| digits(n, 3)) {
            return Some((format!("{number}{n}"), taken));
        }
    }
    Some((number, 1))
}

/// "E12", "N17", "Oe5": a numbered cross street of Quito, normalised.
fn is_quito_cross_street(n: &str) -> bool {
    let d = n.strip_prefix("oe").or_else(|| n.strip_prefix(['n', 's', 'e']));
    d.is_some_and(|d| (1..=2).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `t` is the number of a street ("Calle 4-2 39", "Calle S-1 312"): it follows the kind of street, and the house
/// number comes after it.
fn is_andean_street_number(prev: Option<&str>, t: &str, next: Option<&str>) -> bool {
    let kind = prev.is_some_and(|p| {
        let p = p.trim_end_matches('.').to_ascii_lowercase();
        matches!(p.as_str(), "calle" | "c" | "cl" | "carrera" | "cra" | "avenida" | "ave" | "av" | "transversal" | "vereda" | "parcela")
    });
    let hyphenated = t.split_once('-').is_some_and(|(a, b)| {
        let part = |p: &str| (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric());
        part(a) && part(b) && b.bytes().all(|b| b.is_ascii_digit())
    });
    kind && hyphenated
        && next.is_some_and(|n| n.len() <= 6 && n.split('-').all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit())))
}

/// A rural house number of the American Midwest, normalised: its direction and distance from the origin of the county's
/// grid ("n9602", "w55n779").
fn is_grid_num(q: &str) -> bool {
    // (Quito writes west and east as "Oe" and "Ea")
    if let Some(d) = q.strip_prefix("oe").or_else(|| q.strip_prefix("ea")) {
        return (1..=6).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit());
    }
    let b = q.as_bytes();
    let part = |b: &[u8]| {
        let digits = b.iter().skip(1).take_while(|c| c.is_ascii_digit()).count();
        (matches!(b.first(), Some(b'n' | b's' | b'e' | b'w')) && digits >= 1).then_some(digits + 1)
    };
    let Some(first) = part(b) else { return false };
    if first == b.len() {
        return (4..=7).contains(&first);
    }
    part(&b[first..]).is_some_and(|second| first + second == b.len() && b.len() <= 12)
}

/// The start of every "SN,L42" of a Mexican query: a house without a number and what tells it from the next one.
fn sn_with_more(q: &str) -> impl Iterator<Item = usize> + '_ {
    let b = q.as_bytes();
    (1..b.len().saturating_sub(3)).filter(move |&i| {
        b[i - 1] == b' ' && b[i].eq_ignore_ascii_case(&b's') && b[i + 1].eq_ignore_ascii_case(&b'n') && b[i + 2] == b',' && b[i + 3] > b' '
    })
}
fn has_sn_with_more(q: &str) -> bool {
    sn_with_more(q).next().is_some()
}
/// "SN,L42" as one word, "SN-L42".
fn join_sn(q: &str) -> String {
    let at: Vec<usize> = sn_with_more(q).map(|i| i + 2).collect();
    q.char_indices().map(|(i, c)| if at.contains(&i) { '-' } else { c }).collect()
}
/// Whether a number of a Mexican query is a house without a number that something else names ("snl42").
pub fn is_mx_sn(q: &str) -> bool {
    q.len() > 2 && q.starts_with("sn")
}

/// A Mexican block and lot in place of a house number, from the first of `tokens` on ("MZ 114 LOTE 36", "Mza. 5A Lt. 16",
/// "MZ29 LOTE 14 B", "LOTE 4"), in the form of `mx_lot_key`, and how many tokens it takes.
fn mx_block_lot(tokens: &[&str]) -> Option<(String, usize)> {
    let word = |i: usize| tokens.get(i).map(|t| crate::build::norm_num(t));
    let is_value = |v: &str| v.len() <= 5 && (v.starts_with(|c: char| c.is_ascii_digit()) || v.len() == 1);
    // (a letter with a full stop is one of a name: "Lote 5 Gustavo A. Madero")
    let letter = |i: usize| tokens.get(i).is_some_and(|t| t.len() == 1 && t.as_bytes()[0].is_ascii_alphabetic());
    let mut out = String::new();
    let mut at = 0;
    let (mz, lote) = (("mz", &["manzana", "mza", "mz"][..]), ("lote", &["lote", "lte", "lt"][..]));
    // (some towns write the lot first, "LOTE 17 MZA 2")
    for (label, forms) in [mz, lote, mz] {
        if at > 0 && label == "mz" && out.starts_with("mz") {
            break;
        }
        let Some(w) = word(at) else { break };
        let glued = |f: &&&str| w.strip_prefix(**f).is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()) && is_value(v));
        if forms.contains(&w.as_str()) {
            let Some(value) = word(at + 1).filter(|v| is_value(v)) else { continue };
            out.push_str(label);
            out.push_str(&value);
            at += 2;
        } else if let Some(f) = forms.iter().find(glued) {
            out.push_str(label);
            out.push_str(&w[f.len()..]);
            at += 1;
        } else {
            continue;
        }
        let suffix = word(at).filter(|w| match label {
            "lote" => w == "bis" || (letter(at) && !matches!(w.as_str(), "e" | "o" | "y")),
            _ => letter(at) && word(at + 1).is_some_and(|l| l.starts_with('l')),
        });
        if let Some(suffix) = suffix {
            out.push_str(&suffix);
            at += 1;
        }
    }
    // (a block alone is no address, and "Cerrada Lote 4 54" is the house 54 of a street called "Lote 4")
    let named = !out.contains("mz") && at + 1 == tokens.len() && word(at).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
    (out.contains("lote") && !named).then_some((out, at))
}

/// A Mexican block and lot as the register writes it ("MZA 2 LOTE 6", "MANZANA 5 LT 3"), in one form ("mz2lote6").
pub fn mx_lot_key(number: &str) -> String {
    let digit = |s: &str| s.starts_with(|c: char| c.is_ascii_digit());
    let mut key = crate::build::norm_num(number);
    if let Some(rest) = key.strip_prefix("manzana").or_else(|| key.strip_prefix("mza").filter(|r| digit(r))) {
        key = format!("mz{rest}");
    }
    for (short, label) in [("lte", "lote"), ("lt", "lote"), ("manzana", "mz"), ("mza", "mz")] {
        if let Some(i) = key.find(short).filter(|i| digit(&key[i + short.len()..])) {
            key.replace_range(i..i + short.len(), label);
        }
    }
    key
}

/// A Colombian house number after its `#` ("# 15-90", "#9 BIS-71", "# 27 CA 14"), normalised, with
/// the digits of its first part and how many tokens it takes. Without this, the parts after a label would be words and numbers of their own.
fn co_number(tokens: &[&str]) -> Option<(String, usize, usize)> {
    const LABELS: &[&str] = &["bis", "ca", "casa", "mz", "lt", "in", "int", "ap", "bl", "to", "lc", "cnt", "n", "s", "e", "o", "w"];
    let mut at = usize::from(*tokens.first()? == "#");
    let digit = |w: &str| w.starts_with(|c: char| c.is_ascii_digit());
    let word = |i: usize| tokens.get(i).map(|t| crate::build::norm_num(t));
    let mut out = word(at).filter(|w| digit(w))?;
    let first = tokens[at].trim_start_matches('#');
    let lead = first.bytes().take_while(u8::is_ascii_digit).count();
    let mut whole = first.contains('-');
    at += 1;
    while let Some(w) = word(at) {
        let label = LABELS
            .iter()
            .any(|l| w.strip_prefix(l).is_some_and(|r| if r.is_empty() { word(at + 1).is_some_and(|n| digit(&n)) } else { digit(r) }));
        if label {
            out.push_str(&w);
            at += 1;
            whole = digit(w.trim_start_matches(|c: char| c.is_alphabetic()));
        } else if !whole && digit(&w) {
            out.push_str(&w);
            at += 1;
            whole = true;
        } else {
            break;
        }
    }
    Some((out, lead, at))
}

/// Whether `t` before `next` is the number that names a Turkish street ("52-2. Sokak", "1151/2. Sokak", "10 Cadde").
fn is_tr_street_number(t: &str, next: Option<&str>) -> bool {
    let kind = next.map(fold);
    let is_kind = matches!(kind.as_deref(), Some("sokak" | "sokagi" | "sok" | "sk" | "cadde" | "caddesi" | "cad" | "cd"));
    is_kind && t.split(['-', '/']).all(|p| !p.is_empty() && (p.bytes().all(|b| b.is_ascii_digit()) || p.len() == 1))
}

/// Strips a European postal country prefix from a postcode token (`LT-19201`, `LV-3120`, `L-8224`,
/// `D-10115`, `A-1010`, `CH-8001`, `PL-00-001`, `PT-1000-001`) and returns `(iso2_cc, digits_tail)`.
/// Requires a known European postal country prefix followed by `-` and a country-appropriate 4-5 digit
/// (or PL/PT hyphenated) postal code so road/route numbers (`A-1`, `B-12`, `D-100`, `I-95`) never match.
pub fn strip_postal_country_prefix(t: &str) -> Option<(&'static str, &str)> {
    if !t.is_ascii() {
        return None;
    }
    let (prefix, tail) = t.split_once('-')?;
    let tb = tail.as_bytes();
    let is_pl_tail = tb.len() == 6 && tb[2] == b'-' && tb[..2].iter().all(u8::is_ascii_digit) && tb[3..].iter().all(u8::is_ascii_digit);
    let is_pt_tail = tb.len() == 8 && tb[4] == b'-' && tb[..4].iter().all(u8::is_ascii_digit) && tb[5..].iter().all(u8::is_ascii_digit);
    let all_digits = tb.iter().all(u8::is_ascii_digit);
    let len = tb.len();
    let mut pb = [0u8; 2];
    if prefix.is_empty() || prefix.len() > 2 || !prefix.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    for (i, &b) in prefix.as_bytes().iter().enumerate() {
        pb[i] = b.to_ascii_lowercase();
    }
    let p = std::str::from_utf8(&pb[..prefix.len()]).ok()?;
    let cc = match p {
        // 1-letter classic European postal prefixes gated to their real digit lengths
        "a" if all_digits && len == 4 => "at",
        "b" if all_digits && len == 4 => "be",
        "d" if all_digits && len == 5 => "de",
        "e" if all_digits && len == 5 => "es",
        "f" if all_digits && len == 5 => "fr",
        "i" if all_digits && len == 5 => "it",
        "l" if all_digits && len == 4 => "lu",
        "n" if all_digits && len == 4 => "no",
        "p" if (all_digits && len == 4) || is_pt_tail => "pt",
        "s" if all_digits && len == 5 => "se",
        // 2-letter ISO-2 European postal prefixes
        "al" if all_digits && len == 4 => "al",
        "at" if all_digits && len == 4 => "at",
        "ax" if all_digits && len == 5 => "ax",
        "az" if all_digits && len == 4 => "az",
        "ba" if all_digits && len == 5 => "ba",
        "be" if all_digits && len == 4 => "be",
        "bg" if all_digits && len == 4 => "bg",
        "by" if all_digits && len == 6 => "by",
        "ch" if all_digits && len == 4 => "ch",
        "cy" if all_digits && len == 4 => "cy",
        "cz" if all_digits && len == 5 => "cz",
        "de" if all_digits && len == 5 => "de",
        "dk" if all_digits && len == 4 => "dk",
        "ee" if all_digits && len == 5 => "ee",
        "es" if all_digits && len == 5 => "es",
        "fi" if all_digits && len == 5 => "fi",
        "fr" if all_digits && len == 5 => "fr",
        "gr" if all_digits && len == 5 => "gr",
        "hr" if all_digits && len == 5 => "hr",
        "hu" if all_digits && len == 4 => "hu",
        "it" if all_digits && len == 5 => "it",
        "li" if all_digits && len == 4 => "li",
        "lt" if all_digits && len == 5 => "lt",
        "lu" if all_digits && len == 4 => "lu",
        "lv" if all_digits && len == 4 => "lv",
        "mc" if all_digits && len == 5 => "mc",
        "md" if all_digits && len == 4 => "md",
        "me" if all_digits && len == 5 => "me",
        "mk" if all_digits && len == 4 => "mk",
        "no" if all_digits && len == 4 => "no",
        "pl" if (all_digits && len == 5) || is_pl_tail => "pl",
        "pt" if (all_digits && len == 4) || is_pt_tail => "pt",
        "ro" if all_digits && len == 6 => "ro",
        "rs" if all_digits && len == 5 => "rs",
        "se" if all_digits && len == 5 => "se",
        "si" if all_digits && len == 4 => "si",
        "sk" if all_digits && len == 5 => "sk",
        "sm" if all_digits && len == 5 => "sm",
        "ua" if all_digits && len == 5 => "ua",
        "va" if all_digits && len == 5 => "va",
        _ => return None,
    };
    Some((cc, tail))
}

/// Normalises a stored or queried postcode, stripping European ISO/UPU country prefixes (`LV-3120` -> `3120`,
/// `LT-19201` -> `19201`, `L-8224` -> `8224`) so both prefixed and bare forms match identically.
pub fn norm_postcode(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((_, tail)) = strip_postal_country_prefix(trimmed) {
        crate::build::norm_num(tail)
    } else {
        crate::build::norm_num(trimmed)
    }
}

/// Parses Roman numerals `I..=XXIII` (1..=23, used for city district numbering in Budapest, Vienna, etc.).
fn roman_district(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 5 || !s.is_ascii() {
        return None;
    }
    let mut buf = [0u8; 5];
    for (i, &b) in s.as_bytes().iter().enumerate() {
        buf[i] = b.to_ascii_uppercase();
    }
    match std::str::from_utf8(&buf[..s.len()]).ok()? {
        "I" => Some(1),
        "II" => Some(2),
        "III" => Some(3),
        "IV" => Some(4),
        "V" => Some(5),
        "VI" => Some(6),
        "VII" => Some(7),
        "VIII" => Some(8),
        "IX" => Some(9),
        "X" => Some(10),
        "XI" => Some(11),
        "XII" => Some(12),
        "XIII" => Some(13),
        "XIV" => Some(14),
        "XV" => Some(15),
        "XVI" => Some(16),
        "XVII" => Some(17),
        "XVIII" => Some(18),
        "XIX" => Some(19),
        "XX" => Some(20),
        "XXI" => Some(21),
        "XXII" => Some(22),
        "XXIII" => Some(23),
        _ => None,
    }
}

/// Strips a leading district-number prefix before a street address when the rest of the query already carries
/// street text and its own house number (e.g. `XIII, 13 Klapka utca 4, 1134 Budapest` or
/// `III, 03 Monostori út 29, 1031 Budapest`, or a leading zero-padded district `03 Monostori út 29`).
fn strip_leading_district_prefix(q: &str) -> &str {
    let rest_has_street_and_house = |tail: &str| -> bool {
        let mut has_alpha = false;
        let mut has_house = false;
        for raw in tail.split_whitespace() {
            let t = raw.trim_matches(|c: char| !c.is_alphanumeric());
            if t.is_empty() {
                continue;
            }
            if t.chars().any(char::is_alphabetic) && !t.starts_with(|c: char| c.is_ascii_digit()) {
                has_alpha = true;
            } else if t.starts_with(|c: char| c.is_ascii_digit()) {
                let lead = t.bytes().take_while(u8::is_ascii_digit).count();
                if (1..=3).contains(&lead) {
                    has_house = true;
                }
            }
        }
        has_alpha && has_house
    };
    let s = q.trim_start();
    let mut parts = s.split_whitespace();
    let Some(t0) = parts.next() else { return q };
    let c0 = t0.trim_matches(|c: char| !c.is_alphanumeric());
    // Case A: `<roman 1..=23>[,/.] <matching arabic 1..=23> <street + house ...>`
    if let Some(rom) = roman_district(c0) {
        if let Some(t1) = parts.next() {
            let c1 = t1.trim_matches(|c: char| !c.is_alphanumeric());
            if (1..=2).contains(&c1.len()) && c1.bytes().all(|b| b.is_ascii_digit()) && c1.parse::<u32>().ok() == Some(rom) {
                let end = (t1.as_ptr() as usize - s.as_ptr() as usize) + t1.len();
                let tail = s[end..].trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == ';');
                if rest_has_street_and_house(tail) {
                    return tail;
                }
            }
        }
    }
    // Case B: zero-padded leading district `01..=09 <street + house ...>`
    if c0.len() == 2 && c0.as_bytes()[0] == b'0' && matches!(c0.as_bytes()[1], b'1'..=b'9') {
        let end = t0.len();
        let tail = s[end..].trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == ';');
        if rest_has_street_and_house(tail) {
            return tail;
        }
    }
    q
}

/// Splits a query into its text and its house numbers. A house number stands alone (`12`, `12a`, `12 a`, `4/2`,
/// `12-14`) or closes a run of Chinese or Japanese characters (`丸の内1-9-1`); a number inside a word or a name
/// stays text.
pub fn parse(q: &str) -> Parsed {
    parse_for(q, PostcodeMode::Default)
}

/// Strips an attached house-number prefix (`N°681`, `Nº681`, `Nr.12`, `No.12`, Russian `д.59`) and returns the number tail.
fn strip_num_prefix(raw: &str) -> Option<&str> {
    if let Some(rest) = raw.strip_prefix("д.").or_else(|| raw.strip_prefix("Д.")) {
        let rest = rest.trim_matches(|c: char| !c.is_alphanumeric());
        return rest.starts_with(|c: char| c.is_ascii_digit()).then_some(rest);
    }
    let b = raw.as_bytes();
    if b.len() < 3 || !matches!(b[0], b'n' | b'N') {
        return None;
    }
    let rest = if let Some(r) = raw[1..].strip_prefix('°').or_else(|| raw[1..].strip_prefix('º')) {
        r
    } else if matches!(b[1], b'r' | b'R' | b'o' | b'O') && matches!(b.get(2), Some(b'.' | b':')) {
        &raw[3..]
    } else {
        return None;
    };
    let rest = rest.trim_matches(|c: char| !c.is_alphanumeric());
    rest.starts_with(|c: char| c.is_ascii_digit()).then_some(rest)
}

/// Trailing country name or ISO abbreviation after the last comma (`"Berlin, Germany"`, `"Zuidhrn, The Netherlands"`,
/// `"Maminigui, Ivory Coast"`, `"London, UK"`). Returns `(before_comma, iso_cc, unambiguous)` where `unambiguous` is
/// `false` for country names that also commonly appear as US states or notable cities outside that country (`Georgia`,
/// `Lebanon`, `Peru`, `Cuba`, `Mexico`, `Jordan`, `Panama`, `Armenia`, `Liberia`, `Macedonia`, `Montenegro`,
/// `San Marino`, etc.), allowing callers to merge country-shard candidates without suppressing domestic hits.
pub fn trailing_country_qualifier(q: &str) -> Option<(&str, &'static str, bool)> {
    let comma = q.rfind(',')?;
    let before = q[..comma].trim();
    if before.is_empty() || !before.chars().any(char::is_alphanumeric) {
        return None;
    }
    let after = q[comma + 1..].trim().trim_end_matches('.');
    if after.len() < 2 || after.len() > 64 {
        return None;
    }
    if let Some((_, cc)) = strip_country_qualifier(q) {
        return Some((before, cc, true));
    }
    // Fold diacritics and normalize punctuation/whitespace into a compact lowercase key.
    let folded = fold(after);
    let mut norm = String::with_capacity(folded.len());
    let mut prev_sp = true;
    for c in folded.chars() {
        if c.is_ascii_alphanumeric() {
            norm.push(c);
            prev_sp = false;
        } else if !prev_sp {
            norm.push(' ');
            prev_sp = true;
        }
    }
    let key = norm.trim();
    if key.len() < 3 {
        return None;
    }
    let (cc, unambiguous): (&'static str, bool) = match key {
        // Europe
        "germany" | "deutschland" | "allemagne" => ("de", true),
        "austria" | "osterreich" | "oesterreich" => ("at", true),
        "switzerland" | "schweiz" | "suisse" | "svizzera" => ("ch", true),
        "france" => ("fr", true),
        "italy" | "italia" => ("it", true),
        "spain" | "espana" => ("es", true),
        "portugal" => ("pt", true),
        "netherlands" | "the netherlands" | "nederland" => ("nl", true),
        "holland" => ("nl", false),
        "belgium" | "belgie" | "belgique" => ("be", true),
        "united kingdom" | "great britain" | "england" => ("gb", true),
        "scotland" | "wales" => ("gb", false),
        "ireland" => ("ie", false),
        "sweden" | "sverige" => ("se", false),
        "norway" | "norge" => ("no", false),
        "denmark" | "danmark" => ("dk", false),
        "finland" | "suomi" => ("fi", true),
        "iceland" => ("is", true),
        "poland" | "polska" => ("pl", false),
        "czech republic" | "czechia" | "cesko" => ("cz", true),
        "slovakia" | "slovensko" => ("sk", true),
        "hungary" | "magyarorszag" => ("hu", true),
        "romania" => ("ro", true),
        "bulgaria" => ("bg", true),
        "greece" => ("gr", false),
        "croatia" | "hrvatska" => ("hr", true),
        "slovenia" | "slovenija" => ("si", true),
        "serbia" | "srbija" => ("rs", true),
        "bosnia and herzegovina" | "bosnia" => ("ba", true),
        "montenegro" => ("me", false),
        "north macedonia" => ("mk", true),
        "macedonia" => ("mk", false),
        "albania" => ("al", true),
        "kosovo" => ("xk", true),
        "ukraine" => ("ua", true),
        "russia" | "russian federation" => ("ru", true),
        "belarus" => ("by", true),
        "moldova" => ("md", true),
        "estonia" | "eesti" => ("ee", true),
        "latvia" | "latvija" => ("lv", true),
        "lithuania" | "lietuva" => ("lt", true),
        "luxembourg" => ("lu", false),
        "liechtenstein" => ("li", true),
        "andorra" => ("ad", false),
        "monaco" => ("mc", false),
        "san marino" => ("sm", false),
        "malta" => ("mt", false),
        "cyprus" => ("cy", false),
        "faroe islands" => ("fo", true),
        "greenland" => ("gl", true),
        "gibraltar" => ("gi", true),
        "isle of man" => ("im", true),
        "jersey" => ("je", false),
        "guernsey" => ("gg", false),
        "turkey" | "turkiye" => ("tr", true),
        // Americas
        "united states" | "united states of america" => ("us", true),
        "canada" => ("ca", true),
        "mexico" => ("mx", false),
        "argentina" => ("ar", true),
        "brazil" | "brasil" => ("br", false),
        "chile" => ("cl", false),
        "colombia" => ("co", false),
        "venezuela" => ("ve", true),
        "peru" => ("pe", false),
        "ecuador" => ("ec", true),
        "bolivia" => ("bo", false),
        "paraguay" => ("py", true),
        "uruguay" => ("uy", true),
        "guyana" => ("gy", true),
        "suriname" => ("sr", true),
        "french guiana" => ("gf", true),
        "costa rica" => ("cr", true),
        "panama" => ("pa", false),
        "guatemala" => ("gt", true),
        "honduras" => ("hn", true),
        "el salvador" => ("sv", true),
        "nicaragua" => ("ni", true),
        "belize" => ("bz", false),
        "cuba" => ("cu", false),
        "dominican republic" => ("do", true),
        "puerto rico" => ("pr", true),
        "haiti" => ("ht", true),
        "jamaica" => ("jm", false),
        "trinidad and tobago" => ("tt", true),
        "bahamas" | "the bahamas" => ("bs", true),
        "barbados" => ("bb", false),
        "antigua and barbuda" => ("ag", true),
        "saint lucia" => ("lc", true),
        "grenada" => ("gd", false),
        "dominica" => ("dm", false),
        "saint kitts and nevis" => ("kn", true),
        "saint vincent and the grenadines" => ("vc", true),
        "guadeloupe" => ("gp", true),
        "martinique" => ("mq", true),
        "curacao" => ("cw", true),
        "aruba" => ("aw", true),
        "bermuda" => ("bm", true),
        "cayman islands" => ("ky", true),
        "turks and caicos islands" => ("tc", true),
        "british virgin islands" => ("vg", true),
        "u s virgin islands" | "us virgin islands" => ("vi", true),
        "falkland islands" => ("fk", true),
        // Asia & Middle East
        "japan" => ("jp", true),
        "south korea" | "republic of korea" => ("kr", true),
        "north korea" => ("kp", true),
        "china" => ("cn", false),
        "taiwan" => ("tw", true),
        "hong kong" => ("hk", true),
        "macau" | "macao" => ("mo", true),
        "vietnam" | "viet nam" => ("vn", true),
        "thailand" => ("th", true),
        "indonesia" => ("id", true),
        "malaysia" => ("my", true),
        "philippines" => ("ph", true),
        "singapore" => ("sg", true),
        "india" => ("in", true),
        "pakistan" => ("pk", true),
        "bangladesh" => ("bd", true),
        "sri lanka" => ("lk", true),
        "nepal" => ("np", true),
        "bhutan" => ("bt", true),
        "maldives" => ("mv", true),
        "myanmar" | "burma" => ("mm", true),
        "cambodia" => ("kh", true),
        "laos" => ("la", true),
        "brunei" => ("bn", true),
        "timor leste" | "east timor" => ("tl", true),
        "mongolia" => ("mn", true),
        "kazakhstan" => ("kz", true),
        "uzbekistan" => ("uz", true),
        "kyrgyzstan" => ("kg", true),
        "tajikistan" => ("tj", true),
        "turkmenistan" => ("tm", true),
        "afghanistan" => ("af", true),
        "iran" => ("ir", true),
        "iraq" => ("iq", true),
        "syria" => ("sy", true),
        "lebanon" => ("lb", false),
        "jordan" => ("jo", false),
        "israel" => ("il", true),
        "palestinian territory" | "occupied palestinian territory" => ("ps", true),
        "palestine" => ("ps", false),
        "saudi arabia" => ("sa", true),
        "united arab emirates" => ("ae", true),
        "qatar" => ("qa", true),
        "bahrain" => ("bh", true),
        "kuwait" => ("kw", true),
        "oman" => ("om", false),
        "yemen" => ("ye", true),
        "georgia" => ("ge", false),
        "armenia" => ("am", false),
        "azerbaijan" => ("az", true),
        // Africa
        "egypt" => ("eg", false),
        "morocco" => ("ma", true),
        "algeria" => ("dz", true),
        "tunisia" => ("tn", true),
        "libya" => ("ly", true),
        "western sahara" => ("eh", true),
        "sudan" => ("sd", true),
        "south sudan" => ("ss", true),
        "ethiopia" => ("et", true),
        "eritrea" => ("er", true),
        "djibouti" => ("dj", true),
        "somalia" => ("so", true),
        "kenya" => ("ke", true),
        "tanzania" => ("tz", true),
        "uganda" => ("ug", true),
        "rwanda" => ("rw", true),
        "burundi" => ("bi", true),
        "nigeria" => ("ng", true),
        "ghana" => ("gh", true),
        "ivory coast" | "cote d ivoire" => ("ci", true),
        "senegal" => ("sn", true),
        "gambia" | "the gambia" => ("gm", true),
        "guinea bissau" => ("gw", true),
        "guinea" => ("gn", false),
        "sierra leone" => ("sl", true),
        "liberia" => ("lr", false),
        "burkina faso" => ("bf", true),
        "mali" => ("ml", false),
        "mauritania" => ("mr", true),
        "niger" => ("ne", false),
        "chad" => ("td", false),
        "togo" => ("tg", false),
        "benin" => ("bj", false),
        "cameroon" => ("cm", true),
        "central african republic" => ("cf", true),
        "equatorial guinea" => ("gq", true),
        "gabon" => ("ga", true),
        "republic of the congo" | "congo republic" => ("cg", true),
        "democratic republic of the congo" | "dr congo" | "drc" => ("cd", true),
        "angola" => ("ao", true),
        "zambia" => ("zm", true),
        "zimbabwe" => ("zw", true),
        "malawi" => ("mw", true),
        "mozambique" => ("mz", true),
        "madagascar" => ("mg", true),
        "namibia" => ("na", true),
        "botswana" => ("bw", true),
        "south africa" => ("za", true),
        "lesotho" => ("ls", true),
        "eswatini" | "swaziland" => ("sz", true),
        "cabo verde" | "cape verde" => ("cv", true),
        "mauritius" => ("mu", true),
        "reunion" => ("re", true),
        "mayotte" => ("yt", true),
        "comoros" => ("km", true),
        "seychelles" => ("sc", true),
        "sao tome and principe" => ("st", true),
        // Oceania
        "australia" => ("au", true),
        "new zealand" => ("nz", true),
        "papua new guinea" => ("pg", true),
        "fiji" => ("fj", false),
        "solomon islands" => ("sb", true),
        "vanuatu" => ("vu", true),
        "new caledonia" => ("nc", true),
        "french polynesia" => ("pf", true),
        "samoa" => ("ws", false),
        "american samoa" => ("as", true),
        "tonga" => ("to", false),
        "kiribati" => ("ki", true),
        "micronesia" => ("fm", true),
        "marshall islands" => ("mh", true),
        "palau" => ("pw", true),
        "nauru" => ("nr", true),
        "tuvalu" => ("tv", true),
        "guam" => ("gu", true),
        "northern mariana islands" => ("mp", true),
        "cook islands" => ("ck", true),
        "niue" => ("nu", true),
        _ => return None,
    };
    Some((before, cc, unambiguous))
}

/// Strips an unambiguous trailing comma-separated country abbreviation (`", UK"`, `", US"`, `", USA"`, `", GB"`,
/// `", AU"`, `", NZ"`, `", UAE"` and dotted variants) and returns the remaining query text together with its
/// ISO-3166-1 alpha-2 country code. Only matches when non-empty alphanumeric text precedes the comma, so bare
/// queries (`"UK"`, `"HSBC UK"`) stay untouched. None of these codes collide with US/CA/AU state abbreviations.
pub fn strip_country_qualifier(q: &str) -> Option<(&str, &'static str)> {
    let comma = q.rfind(',')?;
    let before = q[..comma].trim();
    if before.is_empty() || !before.chars().any(char::is_alphanumeric) {
        return None;
    }
    let after = q[comma + 1..].trim();
    if after.len() < 2 || after.len() > 6 || !after.is_ascii() {
        return None;
    }
    let mut compact = [0u8; 6];
    let mut n = 0usize;
    for b in after.bytes() {
        if b == b'.' {
            continue;
        }
        if !b.is_ascii_alphabetic() || n >= compact.len() {
            return None;
        }
        compact[n] = b.to_ascii_lowercase();
        n += 1;
    }
    let cc = match &compact[..n] {
        b"uk" | b"gb" => "gb",
        b"us" | b"usa" => "us",
        b"au" => "au",
        b"nz" => "nz",
        b"uae" => "ae",
        _ => return None,
    };
    Some((before, cc))
}

/// Standalone house-number prefix (`N° 681`, `Nº 681`, `Nr. 12`, `No. 12`, Russian `д. 59`) immediately before a number token.
fn is_standalone_num_prefix(raw: &str, seg_has_text: bool) -> bool {
    let clean = raw.trim_end_matches([',', ';']);
    clean == "д."
        || clean == "Д."
        || clean.eq_ignore_ascii_case("n°")
        || clean.eq_ignore_ascii_case("nº")
        || clean.eq_ignore_ascii_case("nr.")
        || clean.eq_ignore_ascii_case("nr")
        || clean.eq_ignore_ascii_case("no.")
        || clean.eq_ignore_ascii_case("no:")
        || (seg_has_text && clean.eq_ignore_ascii_case("no"))
}

/// Apartment / unit designator (`Depto 503`, `Apt 4`, `Top 5`, `Stiege 2`, `Tür 12`, `Whg 4`, `Suite 200`,
/// `Ste 400`, `Ste G`, `Unit 5`, `Piso 3`, `Of 204`, Swedish `Lgh 1302`, Russian `оф. 140`/`пом. 1008`/`кв. 5`/
/// `стр. 20`, Brazilian `Loja A`/`Sala 204`) stripped only after a house number was already seen in the query.
pub(crate) fn is_unit_label(t: &str) -> bool {
    t.eq_ignore_ascii_case("depto")
        || t.eq_ignore_ascii_case("dpto")
        || t.eq_ignore_ascii_case("dept")
        || t.eq_ignore_ascii_case("apt")
        || t.eq_ignore_ascii_case("apto")
        || t.eq_ignore_ascii_case("suite")
        || t.eq_ignore_ascii_case("ste")
        || t.eq_ignore_ascii_case("unit")
        || t.eq_ignore_ascii_case("lgh")
        || t.eq_ignore_ascii_case("loja")
        || t.eq_ignore_ascii_case("sala")
        || t.eq_ignore_ascii_case("top")
        || t.eq_ignore_ascii_case("stiege")
        || t.eq_ignore_ascii_case("tuer")
        || t == "tür"
        || t == "Tür"
        || t == "TÜR"
        || t.eq_ignore_ascii_case("whg")
        || t.eq_ignore_ascii_case("wohnung")
        || t.eq_ignore_ascii_case("piso")
        || t.eq_ignore_ascii_case("of")
        || t.eq_ignore_ascii_case("oficina")
        || matches!(t, "оф" | "Оф" | "ОФ" | "пом" | "Пом" | "ПОМ" | "кв" | "Кв" | "КВ" | "стр" | "Стр" | "СТР")
}

/// Whether `n` is a short unit/suite identifier (`400`, `1A`, `G`, `B2`, `F13`) rather than a street/saint name
/// (e.g. `Ste Catherine` or `Ste Anne` in French stays untouched).
fn is_unit_value(n: &str) -> bool {
    let b = n.as_bytes();
    if b.is_empty() || b.len() > 6 || !n.is_ascii() {
        return false;
    }
    if b[0].is_ascii_digit() {
        let d = b.iter().take_while(|c| c.is_ascii_digit()).count();
        return d <= 4 && b.len() - d <= 2;
    }
    if b.len() == 1 && b[0].is_ascii_alphabetic() {
        return true;
    }
    b[0].is_ascii_alphabetic() && b.len() <= 4 && b[1..].iter().all(u8::is_ascii_digit)
}

/// Like `parse`, with country-specific postcode merging enabled according to `mode`
/// (e.g. NL `3521 CB`, IE `D02 X285`, PL `31-019`, CZ/SK/SE/GR `110 00`).
/// Recognises a block/building suffix attached after a house number with a space, such as Latvian
/// `k-56`, `k-8`, `k-34`, `k-2a` (korpuss) or Cyrillic `к-2`: one alphabetic letter, `-` or `/`,
/// 1..=3 ASCII digits, and an optional trailing ASCII letter. Russian `к2` (корпус) and `с2` (строение) need no dash. Capped at 3 digits so it can never
/// match a 4- or 5-digit country-prefixed postcode (e.g. `A-1010`, `D-10117`).
fn is_block_suffix(t: &str) -> bool {
    let mut chars = t.chars();
    let Some(first) = chars.next() else { return false };
    if !first.is_alphabetic() {
        return false;
    }
    let dashless = matches!(first, 'к' | 'К' | 'с' | 'С') && chars.as_str().starts_with(|c: char| c.is_ascii_digit());
    if !dashless && !matches!(chars.next(), Some('-' | '/')) {
        return false;
    }
    let rest = chars.as_str().as_bytes();
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    if !(1..=3).contains(&digits) {
        return false;
    }
    let tail = &rest[digits..];
    tail.is_empty() || (tail.len() == 1 && tail[0].is_ascii_alphabetic())
}

/// Strips tight comma-chained secondary house numbers like `"Doctor Martín C. Martínez 1675,1675 BIS, Montevideo"`
/// or `"Calle Foo 2645,2647,2645 BIS, Montevideo"` down to the primary house number (`1675`, `2645`) while leaving
/// decimal coordinate pairs (`"52.52,13.40"`) and normal comma-separated segments untouched.
fn strip_tight_multi_housenumbers(q: &str) -> std::borrow::Cow<'_, str> {
    let b = q.as_bytes();
    let mut trigger = false;
    for i in 1..b.len().saturating_sub(1) {
        if b[i] == b',' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit() {
            trigger = true;
            break;
        }
    }
    if !trigger {
        return std::borrow::Cow::Borrowed(q);
    }
    let mut out = String::with_capacity(q.len());
    let mut i = 0usize;
    let mut saw_alpha = false;
    let mut changed = false;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() || b[i] >= 0x80 {
            saw_alpha = true;
        }
        if saw_alpha && i > 0 && i + 1 < b.len() && b[i] == b',' && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit() {
            // Ensure the preceding token is an integer house number, not a decimal coordinate (`52.52,13.40`).
            let mut k = i - 1;
            while k > 0 && b[k - 1].is_ascii_digit() {
                k -= 1;
            }
            if k == 0 || b[k - 1] != b'.' {
                let first_num: Option<u32> = q[k..i].parse().ok();
                // Consume one or more tight `,1675` / `,1675 BIS` / `,2647` secondary house numbers up to the next
                // `, ` (space after comma) or end of string. Reject postcodes (`12,10115`, `12,90210 CA`,
                // `10,1012 NX`, `10,00-001`, `10,01310-100`) by capping secondary leading digits to <= 4,
                // rejecting hyphenated `NN-NNN+` patterns, allowing at most one `bis`/`ter`/`quater` or single-letter
                // suffix, and requiring either >= 2 chained numbers or numeric proximity (`|n2 - n1| <= 10`).
                let mut j = i;
                let mut valid = true;
                let mut count = 0usize;
                let mut close_to_first = false;
                while j < b.len() && b[j] == b',' && j + 1 < b.len() && b[j + 1].is_ascii_digit() {
                    let d_start = j + 1;
                    let mut p = d_start;
                    while p < b.len() && b[p].is_ascii_digit() {
                        p += 1;
                    }
                    let d_len = p - d_start;
                    if d_len == 0 || d_len > 4 {
                        valid = false;
                        break;
                    }
                    if let (Some(n1), Ok(n2)) = (first_num, q[d_start..p].parse::<u32>()) {
                        if n1.abs_diff(n2) <= 10 {
                            close_to_first = true;
                        }
                    }
                    let mut space_suffixes = 0u8;
                    while p < b.len() && b[p] != b',' {
                        if b[p] == b' ' {
                            if space_suffixes >= 1 {
                                valid = false;
                                break;
                            }
                            let rest = &q[p + 1..];
                            let tok = rest.split(|c: char| c == ',' || c.is_whitespace()).next().unwrap_or("");
                            if tok.eq_ignore_ascii_case("bis")
                                || tok.eq_ignore_ascii_case("ter")
                                || tok.eq_ignore_ascii_case("quater")
                                || (tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphabetic())
                            {
                                p += 1 + tok.len();
                                space_suffixes += 1;
                                continue;
                            }
                            valid = false;
                            break;
                        }
                        if b[p] == b'-' {
                            // Reject hyphenated postcodes (`00-001`, `100-0001`, `01310-100`).
                            let mut h = p + 1;
                            while h < b.len() && b[h].is_ascii_digit() {
                                h += 1;
                            }
                            if h - (p + 1) >= 3 {
                                valid = false;
                                break;
                            }
                            p += 1;
                        } else if b[p].is_ascii_alphanumeric() || b[p] == b'/' {
                            p += 1;
                        } else {
                            valid = false;
                            break;
                        }
                    }
                    if !valid {
                        break;
                    }
                    count += 1;
                    j = p;
                }
                if valid
                    && count > 0
                    && (count >= 2 || close_to_first)
                    && j > i
                    && (j == b.len() || (b[j] == b',' && b.get(j + 1).is_some_and(|c| c.is_ascii_whitespace())))
                {
                    i = j;
                    changed = true;
                    continue;
                }
            }
        }
        let Some(ch) = q[i..].chars().next() else { break };
        out.push(ch);
        i += ch.len_utf8();
    }
    if changed {
        std::borrow::Cow::Owned(out)
    } else {
        std::borrow::Cow::Borrowed(q)
    }
}

/// General-purpose lexical alternates not covered by orthographic folding:
/// English `territory`/`territories`, Malay `kampung`/`kampong`, and BGN/PCGN vs ISO Cyrillic romanization
/// suffixes (`-oye` -> `-oe`, `-iye` -> `-ie`, `-iya` -> `-ia`).
pub fn lexical_alt(w: &str) -> Option<String> {
    match w {
        "territory" => return Some("territories".to_string()),
        "territories" => return Some("territory".to_string()),
        "kampong" => return Some("kampung".to_string()),
        "kampung" => return Some("kampong".to_string()),
        _ => {}
    }
    if w.is_ascii() && w.len() >= 6 && (w.ends_with("oye") || w.ends_with("iye") || w.ends_with("iya")) {
        let mut alt = String::with_capacity(w.len() - 1);
        alt.push_str(&w[..w.len() - 2]);
        alt.push(w.as_bytes()[w.len() - 1] as char);
        return Some(alt);
    }
    None
}

/// Whether `t` is a simple fractional house-number suffix (`1/2`, `1/4`, `3/4`, `1/5`, `1/3`).
fn is_simple_fraction(t: &str) -> bool {
    let Some((a, b)) = t.split_once('/') else { return false };
    (1..=2).contains(&a.len())
        && (1..=2).contains(&b.len())
        && a.bytes().all(|c| c.is_ascii_digit())
        && b.bytes().all(|c| c.is_ascii_digit())
}

/// Whether a middle comma segment (after a house number already appeared in segment 0) is purely a Korean
/// floor/unit annotation like `"2층"`, `"B1층"`, `"B165호 (용두동, ...)"`.
fn is_korean_floor_unit_seg(seg: &str) -> bool {
    let s = seg.trim();
    if s.is_empty() {
        return false;
    }
    let first = s.split_whitespace().next().unwrap_or("");
    let head = first.trim_matches(|c: char| !c.is_alphanumeric());
    if let Some(stem) = head.strip_suffix('층').or_else(|| head.strip_suffix('호')) {
        let tail = s[first.len()..].trim_start();
        !stem.is_empty()
            && stem.len() <= 6
            && stem.bytes().any(|b| b.is_ascii_digit())
            && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && (tail.is_empty() || tail.starts_with('('))
    } else {
        false
    }
}

pub fn parse_for(q: &str, mode: PostcodeMode) -> Parsed {
    // "1.mája 12" is the street "1. mája" and the house 12, not the house 1 (Slovak, Czech, German date names)
    let spaced;
    let q = if has_ordinal_without_space(q) {
        spaced = space_after_ordinal(q);
        spaced.as_str()
    } else {
        q
    };
    let tight_clean = strip_tight_multi_housenumbers(q);
    let q = tight_clean.as_ref();
    let q = normalize_numbers_cow(q);
    let q = strip_leading_district_prefix(&q);
    let apart;
    let q = if mode == PostcodeMode::Han {
        apart = crate::asia::split_joined(q);
        &*apart
    } else if mode == PostcodeMode::Asia {
        apart = crate::asia::write_out_moo(q);
        &*apart
    } else if mode == PostcodeMode::Central || (mode == PostcodeMode::Caribbean && crate::caribbean::is_puerto_rico(q)) {
        apart = crate::caribbean::write_out(q);
        &*apart
    } else {
        q
    };
    let joined;
    let q = if mode == PostcodeMode::Mx && has_sn_with_more(q) {
        joined = join_sn(q);
        joined.as_str()
    } else {
        q
    };
    let is_text = |q: &str| is_text_house_number(q) || (mode == PostcodeMode::Africa && is_african_num(q));
    let mut out = Parsed::default();
    let mut num_at = None;
    let mut n_nums = 0;
    let roles =
        if matches!(mode, PostcodeMode::Asia | PostcodeMode::Han | PostcodeMode::Caribbean | PostcodeMode::Central | PostcodeMode::Named) {
            let segs: Vec<Vec<&str>> =
                q.split_inclusive([',', ';']).map(|s| s.trim_end_matches([',', ';']).split_whitespace().collect()).collect();
            match mode {
                PostcodeMode::Han => crate::asia::han_roles(&segs),
                PostcodeMode::Asia => crate::asia::roles(&segs),
                PostcodeMode::Named => crate::asia::name_roles(&segs),
                _ => crate::caribbean::roles(&segs, mode == PostcodeMode::Central),
            }
        } else {
            Vec::new()
        };
    for (seg_no, raw_seg) in q.split_inclusive([',', ';']).enumerate() {
        let ends_comma = raw_seg.ends_with(',');
        let seg = raw_seg.trim_end_matches([',', ';']);
        if seg_no > 0 && ends_comma && (out.house_before_comma || out.has_pre_comma_num) && is_korean_floor_unit_seg(seg) {
            continue;
        }
        let seg_nums_start = out.nums.len();
        let tokens: Vec<&str> = seg.split_whitespace().collect();
        let mut attach_letter = false;
        let mut attach_block = false;
        let mut seg_has_text = false;
        let mut skip_next = false;
        let mut skip_to = 0;
        let mut last_hn_idx: Option<usize> = None;
        for (idx, &raw) in tokens.iter().enumerate() {
            if idx < skip_to {
                continue;
            }
            if mode == PostcodeMode::Co && raw.starts_with('#') && seg_has_text {
                if let Some((number, lead, n)) = co_number(&tokens[idx..]) {
                    out.nums.push((number, lead));
                    skip_to = idx + n;
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
            }
            // (the number that the token before pushed, unless it is a postcode)
            if out.nums.len() > n_nums {
                n_nums = out.nums.len();
                if out.nums.last().is_some_and(|(q, lead)| (1..=3).contains(lead) || is_text(q)) {
                    num_at = Some(out.text.len());
                }
            }
            if skip_next {
                skip_next = false;
                continue;
            }
            let t = raw.trim_matches(|c: char| !c.is_alphanumeric());
            if t.is_empty() {
                attach_letter = false;
                attach_block = false;
                continue;
            }
            match roles.get(seg_no).and_then(|r| r.get(idx)) {
                Some(crate::asia::Role::Text) => {
                    out.text.push_str(raw);
                    out.text.push(' ');
                    seg_has_text = true;
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
                Some(crate::asia::Role::Number(n, lead)) => {
                    out.nums.push((n.clone(), *lead));
                    last_hn_idx = Some(idx);
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
                Some(crate::asia::Role::Skip) => continue,
                _ => {}
            }
            // A UK postcode ("G2 2ND", "SW1A 2AA", "G22ND") is a postcode, not a word: its outward code starts
            // with a letter, and as a word it is in no entry, so no address that holds it would match.
            let raw_next = tokens.get(idx + 1).copied();
            let next = raw_next.map(|n| n.trim_matches(|c: char| !c.is_alphanumeric()));
            if mode == PostcodeMode::Africa {
                if is_gh_postcode(t) {
                    out.nums.push((crate::build::norm_num(t), 0));
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
                // ("3.258 Hill Rogue" is a house, "1.069 402, Yaoundé" is number 402 on the street "1.069")
                if is_dotted_street_number(t) && (idx > 0 || next.is_none_or(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))) {
                    out.text.push_str(t);
                    out.text.push(' ');
                    seg_has_text = true;
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
                // ("Plot 16 Okodi Road", "Via Luanda Sul, Loja 104")
                if let Some((n, two)) = labelled_num(t, next, AFRICAN_LABELS).filter(|_| out.nums.is_empty()) {
                    let after = tokens.len() - idx - 1 - usize::from(two);
                    let alone = after == 0 && idx == 0 && out.comma_at.is_some_and(|at| at == out.text.len());
                    if (idx == 0 && after > 1) || (idx > 1 && seg_has_text && !is_part_label(t)) || alone {
                        let label: String = t.chars().take_while(|c| c.is_alphabetic()).collect();
                        out.nums.push((crate::build::norm_num(&format!("{label}{n}")), 0));
                        skip_next = two;
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                // ("MNY/BWN 371 Bwawani")
                let two =
                    next.filter(|n| t.contains('/') && !t.ends_with(|c: char| c.is_ascii_digit()) && n.bytes().all(|b| b.is_ascii_digit()));
                let num = match two {
                    Some(n) => african_num(&format!("{t}{n}")),
                    None => african_num(t),
                };
                let parts = is_code_of_parts(t);
                let after = tokens.len() - idx - 1 - usize::from(two.is_some());
                // ("Rock Art Site no.5" is a name)
                let is_house = (idx == 0 || !t.contains(['.', '_']))
                    && out.nums.iter().all(|n| n.1 > 0)
                    && match out.comma_at {
                        // (a short code may name a road: "A1 Nairobi", "Road M4")
                        None if idx == 0 => {
                            (after > 0 && parts) || (after > 1 && (t.len() > 4 || !next.is_some_and(is_en_numbered_street_kind)))
                        }
                        None => {
                            // ("Rua 49 E72 Luanda" and "Kuanza F30 Luanda", but "Rua A12 Luanda" and "Block A12 Market Road")
                            let before_town = after > 0
                                && !t.contains('-')
                                && !next.is_some_and(|n| is_en_numbered_street_kind(n) || n.contains(|c: char| c.is_ascii_digit()));
                            seg_has_text
                                && (before_town || (after == 0 && (parts || ends_comma || idx > 1)))
                                && !is_road_word(tokens[idx - 1])
                        }
                        // ("Rua Direita, A12, Luanda")
                        Some(at) => tokens.len() == 1 && at == out.text.len(),
                    };
                if let Some(num) = num.filter(|_| is_house) {
                    skip_next = two.is_some();
                    out.nums.push((num, 0));
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
            }
            if let Some(pc) = uk_postcode(t, next).or_else(|| ca_postcode(t, next)) {
                skip_next = pc.1;
                out.nums.push((pc.0, 0));
                attach_letter = false;
                attach_block = false;
                continue;
            }
            if let Some(pc) = hyphen_postcode(t, mode == PostcodeMode::Pl) {
                out.nums.push((pc, 0));
                attach_letter = false;
                attach_block = false;
                continue;
            }
            if let Some(zip5) = us_zip4(t) {
                out.nums.push((zip5.to_string(), 5));
                attach_letter = false;
                attach_block = false;
                continue;
            }
            if let Some((_, tail)) = strip_postal_country_prefix(t) {
                let norm = crate::build::norm_num(tail);
                let lead = if tail.contains('-') { 0 } else { norm.len() };
                out.nums.push((norm, lead));
                attach_letter = false;
                attach_block = false;
                continue;
            }
            if let Some((_, pc)) = strip_spaced_postal_country_prefix(t, raw_next) {
                out.nums.push((pc, 5));
                skip_next = true;
                attach_letter = false;
                attach_block = false;
                continue;
            }
            match mode {
                PostcodeMode::Nl => {
                    if let Some(pc) = nl_postcode(t, raw_next) {
                        skip_next = pc.1;
                        out.nums.push((pc.0, 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Ie => {
                    if let Some(pc) = ie_postcode(t, raw_next) {
                        skip_next = pc.1;
                        out.nums.push((pc.0, 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Spaced5 => {
                    if let Some(pc) = spaced5_postcode(t, raw_next) {
                        skip_next = pc.1;
                        out.nums.push((pc.0, 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Bg => {
                    // "бл. 19" and "блок 19" are one number, as the shard stores it
                    if let Some((n, two)) = labelled_num(t, next, &["бл", "блок"]) {
                        skip_next = two;
                        out.nums.push((format!("бл{}", crate::build::norm_num(n)), 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Mt => {
                    // the number stands before or after the street ("E13 Għadira Caravan Site")
                    let starts_letter = |n: &str| n.starts_with(char::is_alphabetic);
                    let num = mt_postcode(t, next)
                        .or_else(|| labelled_num(t, next, &["block"]).map(|(n, two)| (format!("block{}", crate::build::norm_num(n)), two)))
                        .or_else(|| {
                            (is_lettered_num(t) && (seg_has_text || next.is_some_and(starts_letter)))
                                .then(|| (crate::build::norm_num(t), false))
                        });
                    if let Some(num) = num {
                        skip_next = num.1;
                        out.nums.push((num.0, 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Es => {
                    if seg_has_text && (t.eq_ignore_ascii_case("s/n") || t.eq_ignore_ascii_case("s-n")) {
                        out.nums.push((NO_NUMBER.to_string(), 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Bb => {
                    let norm = crate::build::norm_num(raw);
                    if seg_has_text && is_no_number(&norm) {
                        out.nums.push((norm, 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Tr => {
                    if is_tr_street_number(t, next) {
                        out.text.push_str(t);
                        out.text.push(' ');
                        seg_has_text = true;
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Mx => {
                    // ("24 BIS", "530 (C)")
                    // but not of the street's own number: "Avenida 65 BIS (Norte)", "Calle 20 BIS Norte"
                    let street_number = idx > 1 && MX_NUMBERED.contains(&fold(tokens[idx - 2].trim_end_matches('.')).as_str());
                    let follows = !street_number && last_hn_idx.is_some_and(|i| i + 1 == idx);
                    let suffix = t.eq_ignore_ascii_case("bis")
                        || (raw.starts_with('(') && raw.ends_with(')') && t.len() <= 2 && t.bytes().all(|b| b.is_ascii_alphabetic()));
                    if let Some((num, _)) = out.nums.last_mut().filter(|_| follows && suffix) {
                        num.push_str(&crate::build::norm_num(t));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                    if seg_has_text && raw.len() > 3 && raw.is_char_boundary(3) && raw[..3].eq_ignore_ascii_case("sn-") {
                        out.nums.push((crate::build::norm_num(raw), 0));
                        continue;
                    }
                    if let Some((lot, n)) = mx_block_lot(&tokens[idx..]).filter(|_| seg_has_text) {
                        out.nums.push((lot, 0));
                        skip_to = idx + n;
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Default
                | PostcodeMode::Pl
                | PostcodeMode::Co
                | PostcodeMode::Asia
                | PostcodeMode::Han
                | PostcodeMode::Caribbean
                | PostcodeMode::Central
                | PostcodeMode::Named
                | PostcodeMode::Fr => {}
                // Australian land without a house number yet has the number of its lot ("Lot 4 Marion Road")
                PostcodeMode::UnitSlash => {
                    let lot = next.map(|n| n.trim_matches(|c: char| !c.is_alphanumeric())).filter(|n| {
                        let digits = n.bytes().take_while(u8::is_ascii_digit).count();
                        (1..=5).contains(&digits) && n.len() <= digits + 2 && n.is_ascii()
                    });
                    // ("Lot 19, Castlemaine" and "Lot 21 Sydney" are places of that name: no street follows)
                    let street_follows = tokens.len() > idx + 3 && !raw_next.is_some_and(|n| n.ends_with(','));
                    if let Some(lot) =
                        lot.filter(|_| street_follows && out.nums.is_empty() && !seg_has_text && t.eq_ignore_ascii_case("lot"))
                    {
                        out.nums.push((crate::build::norm_num(&format!("lot{lot}")), 0));
                        skip_to = idx + 2;
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Ar => {
                    // ("1308 (O) Avenida Córdoba" in San Juan: the side of the town is a part of the number)
                    let side = last_hn_idx.is_some_and(|i| i + 1 == idx) && t.len() == 1 && raw.starts_with('(') && raw.ends_with(')');
                    if let Some((num, _)) = out.nums.last_mut().filter(|_| side) {
                        num.push_str(&crate::build::norm_num(t));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                    // ("Comuna 7" is a district of Buenos Aires, not a house)
                    let district = idx > 0 && tokens[idx - 1].eq_ignore_ascii_case("comuna") && t.bytes().all(|b| b.is_ascii_digit());
                    if district && out.comma_at.is_some() {
                        out.text.push_str(t);
                        out.text.push(' ');
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                    if is_ar_postcode(t) {
                        out.nums.push((crate::build::norm_num(t), 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Andes | PostcodeMode::Ec => {
                    if seg_has_text && out.comma_at.is_none() {
                        if is_andean_street_number(idx.checked_sub(1).map(|i| tokens[i]), t, next) {
                            out.text.push_str(t);
                            out.text.push(' ');
                            attach_letter = false;
                            attach_block = false;
                            continue;
                        }
                        if let Some((number, n)) = andean_house_number(&tokens[idx..], out.nums.is_empty(), mode == PostcodeMode::Ec) {
                            out.nums.push((number, 0));
                            skip_to = idx + n;
                            attach_letter = false;
                            attach_block = false;
                            continue;
                        }
                    }
                }
                PostcodeMode::Us => {
                    if !seg_has_text
                        && next.is_some_and(|n| n.starts_with(char::is_alphanumeric))
                        && is_grid_num(&crate::build::norm_num(t))
                    {
                        out.nums.push((crate::build::norm_num(t), 0));
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                    if attach_letter && matches!(t, "1/2" | "1/4" | "3/4") {
                        if let Some((num, _)) = out.nums.last_mut() {
                            num.push_str(&crate::build::norm_num(t));
                        }
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                PostcodeMode::Africa => {}
            }
            // "2 bis", "17 ter", "900 bis": a house of its own beside number 2, as the shard stores it ("2bis", "900bis").
            // Do not swallow "bis"/"ter"/"quater" when another numeric house number immediately follows (e.g.
            // `"Cortada 34 bis 1338, Las Parejas"`, where `"34 bis"` is part of the street name and `1338` is the house).
            // Also attach simple fractional house suffixes ("20 1/5", "12 1/2") when immediately following a house number.
            let numbered_twice = ["bis", "ter", "quater"].iter().any(|b| t.eq_ignore_ascii_case(b));
            let next_starts_digit = next.is_some_and(|n| n.as_bytes().first().is_some_and(u8::is_ascii_digit));
            if attach_letter
                && ((numbered_twice
                    && !next_starts_digit
                    && (mode == PostcodeMode::Fr || mode == PostcodeMode::Ar || (seg_has_text && mode == PostcodeMode::Default)))
                    || (is_simple_fraction(t) && !next.is_some_and(|n| n.starts_with(char::is_alphabetic))))
            {
                if let Some((num, _)) = out.nums.last_mut() {
                    num.push_str(&crate::build::norm_num(t));
                }
                attach_letter = false;
                attach_block = false;
                continue;
            }
            // Trailing alphanumeric building/block suffix right after a numeric house number before a comma
            // (e.g. `"Drumul Dealu Bradului 87 D7, București"`): record `"87d7"` as an optional exact unit match
            // while keeping bare `"87"` in `nums` so streets without the block code still match `"87"`.
            if attach_letter
                && seg_has_text
                && out.comma_at.is_none()
                && ends_comma
                && idx + 1 == tokens.len()
                && idx >= 2
                && out.unit.is_none()
                && !is_road_word(tokens[idx - 2])
                && out.nums.last().is_some_and(|(n, d)| *d > 0 && *d == n.len() && *d <= 4)
            {
                let b = t.as_bytes();
                if (2..=3).contains(&b.len()) && b[0].is_ascii_alphabetic() && b[1..].iter().all(u8::is_ascii_digit) {
                    if let Some((house, _)) = out.nums.last() {
                        out.unit = Some((house.clone(), format!("{house}{}", t.to_ascii_lowercase())));
                    }
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
            }
            // Letter-dash-digit (`E-20`, `D-5`) and Asia letter-digit (`B123`, `L92`) trailing house numbers right
            // before a comma after a street name (`"Pasaje Reimu E-20, Puerto Varas"`, `"Block 10 B123, Karachi"`),
            // never matching highway/route designations (`"Route A1"`, `"Autobahn A-2"`).
            if seg_has_text && out.comma_at.is_none() && ends_comma && idx + 1 == tokens.len() && idx >= 1 && !is_road_word(tokens[idx - 1])
            {
                let b = t.as_bytes();
                let letter_dash_num =
                    b.len() >= 3 && b.len() <= 5 && b[0].is_ascii_alphabetic() && b[1] == b'-' && b[2..].iter().all(u8::is_ascii_digit);
                let asia_letter_num = mode == PostcodeMode::Asia
                    && b.len() >= 3
                    && b.len() <= 4
                    && b[0].is_ascii_alphabetic()
                    && b[1..].iter().all(u8::is_ascii_digit);
                if letter_dash_num || asia_letter_num {
                    out.nums.push((crate::build::norm_num(t), 0));
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
            }
            // Building / block suffixes immediately after a house number ("11 k-56", "20 k-8", "8 k-34",
            // "11A k-2", or spaced "11 k 56" / "11 k. 56") attach onto the house number so they match the
            // shard's normalized house number ("11k56") instead of becoming stray text words (#70).
            if attach_block && is_block_suffix(t) {
                if let Some((num, _)) = out.nums.last_mut() {
                    num.push_str(&crate::build::norm_num(t));
                }
                attach_letter = false;
                attach_block = false;
                continue;
            }
            if attach_block && (t.eq_ignore_ascii_case("k") || t == "к" || t == "К") {
                if let Some(n) = next.filter(|n| {
                    let b = n.as_bytes();
                    let d = b.iter().take_while(|c| c.is_ascii_digit()).count();
                    (1..=3).contains(&d) && (d == b.len() || (d + 1 == b.len() && b[d].is_ascii_alphabetic()))
                }) {
                    if let Some((num, _)) = out.nums.last_mut() {
                        num.push_str(&crate::build::norm_num(t));
                        num.push_str(&crate::build::norm_num(n));
                    }
                    skip_next = true;
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
            }
            // "79 А": a Cyrillic letter after the number, when nothing but numbers follow
            if attach_letter && next.is_none_or(|n| n.starts_with(|c: char| c.is_ascii_digit())) {
                let mut cs = t.chars();
                if let (Some(c @ '\u{0400}'..='\u{04FF}'), None) = (cs.next(), cs.next()) {
                    if let Some((num, _)) = out.nums.last_mut() {
                        num.extend(c.to_lowercase());
                    }
                    attach_letter = false;
                    continue;
                }
            }
            if attach_letter && raw.len() == 1 && raw.as_bytes()[0].is_ascii_alphabetic() {
                let is_dir = matches!(raw.as_bytes()[0].to_ascii_lowercase(), b'n' | b's' | b'e' | b'w');
                let street_after = if is_dir {
                    let tail = &tokens[idx + 1..];
                    let mut count = 0usize;
                    for (j, tok) in tail.iter().enumerate() {
                        let s = tok.trim_matches(|c: char| !c.is_alphanumeric());
                        if s.is_empty() {
                            break;
                        }
                        let is_street_tok = s.chars().next().is_some_and(char::is_alphabetic)
                            || is_english_ordinal(s)
                            || ((is_bare_street_num(s) || (mode == PostcodeMode::Us && is_grid_street_num(s)))
                                && tail
                                    .get(j + 1)
                                    .map(|n| n.trim_matches(|c: char| !c.is_alphanumeric()))
                                    .is_some_and(|n| is_en_numbered_street_kind(n) || is_en_cardinal_dir(n)));
                        if is_street_tok {
                            count += 1;
                        } else {
                            break;
                        }
                    }
                    count
                } else {
                    0
                };
                // Keep cardinal directionals (N/S/E/W) separate when followed by street words or numbered
                // streets ("350 N State St", "123 W 42nd St", "500 N 3rd St", "123 W 42 St",
                // "Salt Lake City, 350 N State St"), while preserving European house-number suffixes
                // ("12 e", "12 e, Wien", "Hauptstraße 12 e Wien", "12 A Hauptstraße").
                let directional_prefix = is_dir && ((!seg_has_text && street_after >= 1) || street_after >= 2);
                // ("428 M St NW" is house 428 of M Street)
                let lettered_street = mode == PostcodeMode::Us && !seg_has_text && next.is_some_and(is_en_numbered_street_kind);
                if !directional_prefix && !lettered_street {
                    if let Some((num, _)) = out.nums.last_mut() {
                        num.push(raw.as_bytes()[0].to_ascii_lowercase() as char);
                    }
                    attach_letter = false;
                    continue;
                }
            }
            attach_letter = false;
            attach_block = false;
            // Standalone house-number prefix before a digit token ("N° 681", "Nr. 12", "No. 12", Russian "д. 59")
            if is_standalone_num_prefix(raw, seg_has_text) && next.is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit())) {
                continue;
            }
            // Russian city prefix ("г. Пермь", "г. Москва") before a Cyrillic settlement word
            if matches!(raw.trim_end_matches([',', ';']), "г." | "Г.")
                && next.is_some_and(|n| n.chars().count() >= 2 && n.chars().next().is_some_and(|c| ('\u{0400}'..='\u{04FF}').contains(&c)))
            {
                continue;
            }
            // Trailing apartment / unit designator + value after a house number ("DEPTO 503", "Top 5", "Apt 4",
            // "Ste 400", "Ste G", "Unit 1A", "Lgh 1302", "оф. 140", "пом. 1008", "Loja A"), attached dotted
            // forms ("оф.140", "стр.20", "Ste.400"), and trailing "#29" / "#4B" after street text.
            if !out.nums.is_empty() {
                if is_unit_label(t) && next.is_some_and(is_unit_value) {
                    skip_next = true;
                    continue;
                }
                if let Some((lbl, val)) = t.split_once('.') {
                    if is_unit_label(lbl) && is_unit_value(val) {
                        continue;
                    }
                }
                if seg_has_text && raw.starts_with('#') && is_unit_value(t) {
                    continue;
                }
            }
            // A Czech evidence number written out ("ev.148", "ev. 148") stays one number with its letters,
            // as the shard stores it: the digits alone may be another house on the same street.
            if mode == PostcodeMode::Spaced5 {
                let starts_digit = |s: &&str| s.starts_with(|c: char| c.is_ascii_digit());
                if raw.eq_ignore_ascii_case("ev.") {
                    if let Some(n) = next.filter(starts_digit) {
                        out.nums.push((format!("ev{}", crate::build::norm_num(n)), 0));
                        skip_next = true;
                        continue;
                    }
                }
                let attached = t.get(..3).filter(|p| p.eq_ignore_ascii_case("ev.")).and_then(|_| t.get(3..));
                if let Some(n) = attached.filter(starts_digit) {
                    out.nums.push((format!("ev{}", crate::build::norm_num(n)), 0));
                    continue;
                }
            }
            let prefixed_num = strip_num_prefix(raw);
            let num_tok = prefixed_num.or_else(|| t.starts_with(|c: char| c.is_ascii_digit()).then_some(t));
            if let Some(ntok) = num_tok {
                let lead = ntok.bytes().take_while(u8::is_ascii_digit).count();
                // Hyphenated ordinal street words ("3-ioji", "3-oji", "1-asis", "5-th", "3-я"): keep both
                // the number and ordinal suffix in `out.text` (matching how `words()` indexes street names)
                // so the ordinal number is never mistaken for a house number (#64).
                if (1..=3).contains(&lead) && ntok.as_bytes().get(lead) == Some(&b'-') {
                    let suf = &ntok[lead + 1..];
                    if is_hyphen_ordinal_suffix(suf) || is_cyrillic_ordinal_suffix(suf) || is_feminine_ordinal(&tokens, idx, suf) {
                        out.text.push_str(&ntok[..lead]);
                        out.text.push(' ');
                        out.text.push_str(suf);
                        out.text.push(' ');
                        seg_has_text = true;
                        attach_letter = false;
                        continue;
                    }
                }
                // English ordinal street tokens ("52nd St", "W 42nd St", "3rd Ave", "14th St NW", "30th Rd"):
                // keep the ordinal in `out.text` so it is matched as a required street word rather than
                // consumed as an extra house number (#75).
                if prefixed_num.is_none() && is_english_ordinal(ntok) {
                    out.text.push_str(ntok);
                    out.text.push(' ');
                    seg_has_text = true;
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
                // "610 25 1/2 Road, Grand Junction", "3479 10 1/2 Sur, Talca": the half belongs to the street
                let halved = next.is_some_and(|n| matches!(n, "1/2" | "1/4" | "3/4"))
                    && tokens.get(idx + 2).is_some_and(|n| n.starts_with(char::is_alphabetic));
                // (and in "20 1/2 Sur 88, Talca", where the number follows)
                let chilean =
                    tokens.get(idx + 2).is_some_and(|n| ["sur", "norte", "oriente", "poniente"].iter().any(|d| n.eq_ignore_ascii_case(d)));
                if halved && (chilean || last_hn_idx.is_some_and(|i| i + 1 == idx)) && t.len() <= 3 && t.bytes().all(|b| b.is_ascii_digit())
                {
                    out.text.push_str(t);
                    out.text.push(' ');
                    out.text.push_str(next.unwrap_or_default());
                    out.text.push(' ');
                    seg_has_text = true;
                    skip_next = true;
                    attach_letter = false;
                    attach_block = false;
                    continue;
                }
                // Bare (suffix-less) numbered street ("746 52 St", "123 West 42 Street Manhattan",
                // "52 St, Brooklyn", "52 St 746", "W 42 St New York", "14 St NW", "350 S 400 E"):
                // keep the street number in `out.text` without disturbing prefix street forms
                // ("746 St Marks Ave", "5 Avenue Victor Hugo", "5 Boulevard Haussmann",
                // "12 St. Pöltner Straße", "12 ter Rue de la Paix").
                let long_grid = mode == PostcodeMode::Us
                    && is_grid_street_num(ntok)
                    && next.is_some_and(is_en_cardinal_dir)
                    && idx.checked_sub(1).is_some_and(|i| is_en_cardinal_dir(tokens[i]));
                if prefixed_num.is_none() && (is_bare_street_num(ntok) || long_grid) {
                    let prev = idx.checked_sub(1).map(|i| tokens[i].trim_matches(|c: char| !c.is_alphanumeric()));
                    let next2 = tokens.get(idx + 2).map(|s| s.trim_matches(|c: char| !c.is_alphanumeric()));
                    let prev_dir = prev.is_some_and(is_en_cardinal_dir);
                    let preceded_by_hn = last_hn_idx.is_some_and(|p| p + 1 == idx || (p + 2 == idx && prev_dir));
                    let is_kind_next = next.is_some_and(is_en_numbered_street_kind);
                    let is_grid_street = preceded_by_hn && prev_dir && next.is_some_and(is_en_cardinal_dir);
                    // ("411 Road 6480" is house 411 of Road 6480)
                    let numbered_road = next.is_some_and(|n| n.eq_ignore_ascii_case("road") || n.eq_ignore_ascii_case("rd"))
                        && next2.is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()));
                    let street_first = is_kind_next
                        && !(numbered_road && idx == 0 && mode == PostcodeMode::Us)
                        && (next2.is_none()
                            || next2.is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()) || is_en_any_dir(s))
                            || prev_dir
                            || next.is_some_and(|n| n.eq_ignore_ascii_case("street")));
                    if (is_kind_next && preceded_by_hn) || street_first || is_grid_street {
                        if idx == 0 && !preceded_by_hn && !prev_dir && next2.is_none() {
                            out.ambiguous_leading_num = true;
                        }
                        out.text.push_str(ntok);
                        out.text.push(' ');
                        seg_has_text = true;
                        attach_letter = false;
                        attach_block = false;
                        continue;
                    }
                }
                // Australian / New Zealand unit/housenumber notation ("3/246 Swanston St", "4/227-229 Old Cleveland Rd"):
                // strip the unit prefix before `/` so house lookup matches street number `246` instead of range `1-7`.
                let ntok = if mode == PostcodeMode::UnitSlash {
                    if let Some((unit, hnr)) = ntok.split_once('/') {
                        let ub = unit.as_bytes();
                        let hb = hnr.as_bytes();
                        if (1..=4).contains(&ub.len())
                            && ub.iter().all(u8::is_ascii_alphanumeric)
                            && !hb.is_empty()
                            && hb[0].is_ascii_digit()
                        {
                            out.unit = Some((crate::build::norm_num(hnr), ntok.to_ascii_lowercase()));
                            hnr
                        } else {
                            ntok
                        }
                    } else {
                        ntok
                    }
                } else {
                    ntok
                };
                let lead = ntok.bytes().take_while(u8::is_ascii_digit).count();
                let norm = crate::build::norm_num(ntok);
                // Attach a following single ASCII letter ("12 a" -> "12a") when the token ends with a digit
                // and is not a standalone postcode before any street or place text.
                let trailing_digit = norm.bytes().last().is_some_and(|b| b.is_ascii_digit());
                let postcode_like = lead >= 5 || (lead == 4 && out.text.is_empty() && mode != PostcodeMode::Us);
                attach_letter = trailing_digit && !postcode_like;
                attach_block = !postcode_like;
                last_hn_idx = Some(idx);
                out.nums.push((norm, lead));
                // (a word after a dash stays text: "3-chome")
                for part in ntok.split(['-', '/', '.']).skip(1) {
                    if part.chars().count() >= 2 && part.chars().all(char::is_alphabetic) {
                        out.text.push_str(part);
                        out.text.push(' ');
                        seg_has_text = true;
                        attach_letter = false;
                        attach_block = false;
                    }
                }
                continue;
            }
            // Missing space after abbreviation dot before house number ("Giesbergstr.27", "Hauptstr.12a")
            if let Some((left, right)) = t.rsplit_once('.') {
                let lead = right.bytes().take_while(u8::is_ascii_digit).count();
                if left.len() >= 3
                    && left.chars().last().is_some_and(char::is_alphabetic)
                    && (1..=4).contains(&lead)
                    && right.len() - lead <= 2
                    && right[lead..].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                {
                    out.text.push_str(left);
                    out.text.push(' ');
                    out.nums.push((crate::build::norm_num(right), lead));
                    seg_has_text = true;
                    continue;
                }
            }
            // a number at the end of a run of characters without spaces: digits, then dashes and digits
            if !t.is_ascii() && t.as_bytes().last().is_some_and(u8::is_ascii_digit) {
                let cs: Vec<(usize, char)> = t.char_indices().collect();
                let mut k = cs.len();
                while k > 0 && (cs[k - 1].1.is_ascii_digit() || (cs[k - 1].1 == '-' && k < cs.len() && cs[k].1.is_ascii_digit())) {
                    k -= 1;
                }
                if k > 0 && k < cs.len() && cs[k].1.is_ascii_digit() && is_ngram_script(cs[k - 1].1) {
                    let num = &t[cs[k].0..];
                    let lead = num.bytes().take_while(u8::is_ascii_digit).count();
                    out.nums.push((crate::build::norm_num(num), lead));
                    out.text.push_str(&t[..cs[k].0]);
                    out.text.push(' ');
                    seg_has_text = true;
                    continue;
                }
            }
            out.text.push_str(raw);
            out.text.push(' ');
            seg_has_text = true;
        }
        if out.comma_at.is_some() {
            for (k, &(_, lead)) in out.nums.iter().enumerate().take(32).skip(seg_nums_start) {
                // Keep standalone `, <house>,` segments (`"Graben, 5, Wien"`, `"Broadway, 1200, New York"`)
                // associated with the pre-comma street, while keeping text-bearing post-comma segments
                // (`"Wien, Graben 5"`, `"Wien, 5 Graben"`) and 5+ digit postcodes marked post-comma.
                if seg_has_text || lead >= 5 {
                    out.num_after_comma_mask |= 1u32 << k;
                }
            }
        }
        if ends_comma && out.comma_at.is_none() {
            out.comma_at = Some(out.text.len());
            // (four bare digits may be a postcode, "1160/12" is a house)
            let is_house = |(q, lead): &(String, usize)| match lead {
                1..=3 => true,
                4 => q.len() > 4,
                _ => is_text(q),
            };
            out.house_before_comma = out.nums.iter().any(is_house);
            let trailing_pre_num = tokens.last().is_some_and(|lt| lt.as_bytes().first().is_some_and(u8::is_ascii_digit));
            // Only accept 4-digit trailing numbers here (not 5+ digit postcodes like `"Berlin 10115, ..."`);
            // `search.rs` additionally requires no post-comma number so `"Wien 1010, Graben 5"` is never inverted.
            out.has_pre_comma_num =
                seg_has_text && (out.house_before_comma || (trailing_pre_num && out.nums.iter().any(|(_, lead)| *lead == 4)));
        }
    }
    if out.text.ends_with(' ') {
        out.text.pop();
    }
    if let Some(at) = out.comma_at.as_mut() {
        *at = (*at).min(out.text.len());
    }
    out.num_at = num_at.filter(|&at| out.comma_at.is_none() && at > 0 && at < out.text.len());
    out
}

/// Cyrillic and Greek words in Latin letters, as people type them on a Latin keyboard. None when the word has
/// no such letters.
pub fn translit(w: &str) -> Option<String> {
    if w.is_ascii() {
        return None;
    }
    let mut out = String::with_capacity(w.len());
    let mut any = false;
    let mut chars = w.chars().peekable();
    while let Some(c) = chars.next() {
        // Greek pairs that are one sound
        let pair = match (c, chars.peek().copied()) {
            ('ο', Some('υ')) => Some("ou"),
            ('α', Some('υ')) => Some("av"),
            ('ε', Some('υ')) => Some("ev"),
            ('γ', Some('γ')) => Some("ng"),
            ('μ', Some('π')) => Some("b"),
            _ => None,
        };
        if let Some(p) = pair {
            chars.next();
            any = true;
            out.push_str(p);
            continue;
        }
        let t = match c {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'е' => "e",
            'ж' => "zh",
            'з' => "z",
            'и' => "i",
            'й' => "i",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "kh",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "shch",
            'ъ' => "",
            'ы' => "y",
            'ь' => "",
            'э' => "e",
            'ю' => "yu",
            'я' => "ya",
            'і' => "i",
            'ї' => "i",
            'є' => "ye",
            'ґ' => "g",
            'ў' => "u",
            'ј' => "j",
            'љ' => "lj",
            'њ' => "nj",
            'ћ' => "c",
            'ђ' => "dj",
            'џ' => "dz",
            'ѕ' => "dz",
            'ќ' => "k",
            'ѓ' => "g",
            'ә' => "a",
            'ғ' => "g",
            'қ' => "k",
            'ң' => "n",
            'ө' => "o",
            'ұ' => "u",
            'ү' => "u",
            'һ' => "h",
            'α' => "a",
            'β' => "v",
            'γ' => "g",
            'δ' => "d",
            'ε' => "e",
            'ζ' => "z",
            'η' => "i",
            'θ' => "th",
            'ι' => "i",
            'κ' => "k",
            'λ' => "l",
            'μ' => "m",
            'ν' => "n",
            'ξ' => "x",
            'ο' => "o",
            'π' => "p",
            'ρ' => "r",
            'σ' => "s",
            'τ' => "t",
            'υ' => "y",
            'φ' => "f",
            'χ' => "ch",
            'ψ' => "ps",
            'ω' => "o",
            _ => {
                out.push(c);
                continue;
            }
        };
        any = true;
        out.push_str(t);
    }
    if any && !out.is_empty() {
        Some(out)
    } else {
        None
    }
}

/// Ukrainian Cyrillic words in official Latin romanization (Cabinet of Ministers of Ukraine Resolution 55:
/// `г -> h`, `зг -> zgh`, `и -> y`, `є/ї/й/ю/я` initial vs medial). Returns `None` when the word has no
/// Cyrillic letters.
pub fn translit_uk(w: &str) -> Option<String> {
    if w.is_ascii() {
        return None;
    }
    let mut out = String::with_capacity(w.len());
    let mut any = false;
    let mut chars = w.chars().peekable();
    let mut initial = true;
    while let Some(c) = chars.next() {
        if c == 'з' && chars.peek() == Some(&'г') {
            chars.next();
            out.push_str("zgh");
            any = true;
            initial = false;
            continue;
        }
        let t = match c {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "h",
            'ґ' => "g",
            'д' => "d",
            'е' => "e",
            'є' => {
                if initial {
                    "ye"
                } else {
                    "ie"
                }
            }
            'ж' => "zh",
            'з' => "z",
            'и' => "y",
            'і' => "i",
            'ї' => {
                if initial {
                    "yi"
                } else {
                    "i"
                }
            }
            'й' => {
                if initial {
                    "y"
                } else {
                    "i"
                }
            }
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "kh",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "shch",
            'ь' | 'ъ' => "",
            'ю' => {
                if initial {
                    "yu"
                } else {
                    "iu"
                }
            }
            'я' => {
                if initial {
                    "ya"
                } else {
                    "ia"
                }
            }
            'ы' => "y",
            'э' => "e",
            _ => {
                out.push(c);
                initial = !c.is_alphanumeric();
                continue;
            }
        };
        any = true;
        out.push_str(t);
        initial = false;
    }
    if any && !out.is_empty() {
        Some(out)
    } else {
        None
    }
}

/// Maps official Ukrainian Latin romanization (Resolution 55: `h` for `г`, `zgh` for `зг`, `y` for `и`,
/// medial `ie`/`iu`/`ia`) back to the general `translit` form (`g`, `zg`, `i`, `ye`/`yu`/`ya`) so queries like
/// "Horodotska 100, Lviv" and "Lychakivska 100, Lviv" match existing shards immediately without a rebuild.
pub fn uk_latin_to_translit(w: &str, langs: u64) -> Option<String> {
    if langs & UK == 0 || w.len() < 3 || !w.is_ascii() || !w.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let b = w.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    let mut changed = false;
    while i < b.len() {
        if b[i..].starts_with(b"zgh") {
            out.push_str("zg");
            i += 3;
            changed = true;
            continue;
        }
        if b[i..].starts_with(b"kh")
            || b[i..].starts_with(b"zh")
            || b[i..].starts_with(b"ch")
            || b[i..].starts_with(b"sh")
            || b[i..].starts_with(b"th")
            || b[i..].starts_with(b"ph")
        {
            out.push(b[i] as char);
            out.push(b[i + 1] as char);
            i += 2;
            continue;
        }
        if b[i] == b'h' {
            out.push('g');
            i += 1;
            changed = true;
            continue;
        }
        if i == 0 && b[i..].starts_with(b"yi") {
            out.push('i');
            i += 2;
            changed = true;
            continue;
        }
        if i > 0 && (b[i..].starts_with(b"ie") || b[i..].starts_with(b"iu") || b[i..].starts_with(b"ia")) {
            out.push('y');
            out.push(b[i + 1] as char);
            i += 2;
            changed = true;
            continue;
        }
        if b[i] == b'y' && !matches!(b.get(i + 1), Some(b'a' | b'e' | b'u')) {
            out.push('i');
            i += 1;
            changed = true;
            continue;
        }
        out.push(b[i] as char);
        i += 1;
    }
    changed.then_some(out)
}

/// Kölner Phonetik (Postel 1969): German sounds as digits, so "Thalia" and "Dalia" are the same code.
pub fn koeln(word: &str) -> String {
    let s: Vec<u8> = word.bytes().filter(u8::is_ascii_lowercase).collect();
    let mut out: Vec<u8> = Vec::with_capacity(s.len() + 2);
    for i in 0..s.len() {
        let c = s[i];
        let p = if i > 0 { s[i - 1] } else { 0 };
        let n = if i + 1 < s.len() { s[i + 1] } else { 0 };
        let has = |set: &[u8], x: u8| x != 0 && set.contains(&x);
        match c {
            b'a' | b'e' | b'i' | b'j' | b'o' | b'u' | b'y' => out.push(b'0'),
            b'h' => {}
            b'b' => out.push(b'1'),
            b'p' => out.push(if n == b'h' { b'3' } else { b'1' }),
            b'd' | b't' => out.push(if has(b"csz", n) { b'8' } else { b'2' }),
            b'f' | b'v' | b'w' => out.push(b'3'),
            b'g' | b'k' | b'q' => out.push(b'4'),
            b'c' => out.push(if i == 0 {
                if has(b"ahkloqrux", n) {
                    b'4'
                } else {
                    b'8'
                }
            } else if has(b"sz", p) {
                b'8'
            } else if has(b"ahkoqux", n) {
                b'4'
            } else {
                b'8'
            }),
            b'x' => {
                if has(b"ckq", p) {
                    out.push(b'8')
                } else {
                    out.push(b'4');
                    out.push(b'8')
                }
            }
            b'l' => out.push(b'5'),
            b'm' | b'n' => out.push(b'6'),
            b'r' => out.push(b'7'),
            b's' | b'z' => out.push(b'8'),
            _ => {}
        }
    }
    let mut res = String::with_capacity(out.len());
    for (i, &d) in out.iter().enumerate() {
        if (i == 0 || out[i - 1] != d) && (i == 0 || d != b'0') {
            res.push(d as char);
        }
    }
    res
}

/// A stable 32-bit hash of a phonetic code (FNV-1a).
pub fn code_hash(code: &str) -> u32 {
    code.bytes().fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x01000193))
}

const SUFFIX_DE: &[&str] = &[
    "strasse",
    "gasse",
    "platz",
    "weg",
    "allee",
    "ring",
    "gurtel",
    "kai",
    "ufer",
    "markt",
    "berg",
    "hof",
    "bahnhof",
    "brucke",
    "steig",
    "zeile",
    "promenade",
    "park",
    "siedlung",
    "kirche",
    "graben",
    "steg",
    "stiege",
    "kogel",
    "damm",
    "chaussee",
];
const SUFFIX_NL: &[&str] = &["straat", "laan", "weg", "plein", "gracht", "kade", "dijk", "singel", "steeg"];

const STREET_KIND_DE: &[&str] = &[
    "strasse",
    "gasse",
    "weg",
    "allee",
    "platz",
    "ring",
    "gurtel",
    "kai",
    "ufer",
    "steig",
    "zeile",
    "promenade",
    "damm",
    "chaussee",
    "pfad",
    "steg",
    "stiege",
];
const STREET_KIND_NL: &[&str] = &["straat", "laan", "weg", "plein", "gracht", "kade", "dijk", "singel", "steeg", "pad", "dreef"];
const STREET_KIND_EN: &[&str] =
    &["st", "rd", "ave", "blvd", "dr", "ln", "ct", "sq", "pl", "way", "terrace", "crescent", "close", "parkway", "pkwy", "hwy"];
const STREET_KIND_FR: &[&str] = &["rue", "av", "bd", "pl", "allee", "chemin", "impasse", "quai", "cours", "route", "passage", "faubourg"];
/// Mexican streets that have a number for a name ("Avenida 65 BIS", "Privada 5").
const MX_NUMBERED: &[&str] =
    &["avenida", "av", "calle", "c", "andador", "and", "privada", "priv", "cerrada", "cda", "retorno", "circuito", "calzada"];
const STREET_KIND_ES: &[&str] =
    &["calle", "av", "plaza", "paseo", "pasaje", "camino", "carrera", "ronda", "carrer", "passeig", "rambla", "calzada", "bulevar"];
const STREET_KIND_IT: &[&str] = &["via", "viale", "pza", "corso", "largo", "vicolo", "strada"];
const STREET_KIND_PT: &[&str] = &["r", "av", "praca", "travessa", "estrada", "alameda", "largo", "calcada", "rodovia"];
const STREET_KIND_PL: &[&str] =
    &["ulica", "aleja", "aleje", "plac", "osiedle", "rynek", "bulwar", "skwer", "rondo", "droga", "szosa", "wybrzeze", "trakt", "pasaz"];
const STREET_KIND_CS: &[&str] = &["ulice", "namesti", "trida", "nabrezi", "sidliste", "cesta", "alej", "sad", "sady", "pasaz"];
const STREET_KIND_SK: &[&str] = &["ulica", "namestie", "trieda", "nabrezie", "sidlisko", "cesta", "alej"];
const STREET_KIND_RU: &[&str] = &[
    "улица",
    "переулок",
    "проспект",
    "набережная",
    "бульвар",
    "площадь",
    "шоссе",
    "тупик",
    "проезд",
    "аллея",
    "тракт",
    "линия",
    "вал",
    "спуск",
];
const STREET_KIND_UK: &[&str] =
    &["вулиця", "провулок", "проспект", "набережна", "бульвар", "площа", "шосе", "тупик", "проізд", "алея", "узвіз", "маидан"];
const STREET_KIND_KK: &[&str] = &["көшесі", "даңғылы", "орамы", "алаңы", "тасжолы", "жолы", "тұиығы"];
const STREET_KIND_TR: &[&str] = &["caddesi", "cadde", "sokak", "sokagi", "bulvari", "bulvar", "meydani", "yolu"];
const STREET_KIND_BG: &[&str] = &["улица", "булевард", "площад"];
const STREET_KIND_YU: &[&str] = &["ulica", "bulevar", "trg", "cesta", "улица", "булевар"];
const STREET_KIND_RO: &[&str] =
    &["strada", "stradela", "bulevardul", "soseaua", "calea", "aleea", "piata", "intrarea", "splaiul", "drumul", "pasajul"];
const STREET_KIND_HU: &[&str] = &["utca", "ut", "ter", "korut", "rakpart", "sugarut", "setany", "koz", "sor", "fasor", "dulo"];
const STREET_KIND_EL: &[&str] = &["οδοσ", "λεωφοροσ", "πλατεια", "παροδοσ", "παραλια", "ακτη", "leoforos", "odos"];
const STREET_KIND_SV: &[&str] = &["gatan", "vagen", "platsen", "torget", "grand", "allen", "stigen", "esplanaden"];
const STREET_KIND_NO: &[&str] = &["gata", "gate", "veien", "vei", "vegen", "plass", "torget", "alle"];
const STREET_KIND_DA: &[&str] = &["gade", "vej", "alle", "boulevard", "plads", "torv", "strade", "sti"];
const STREET_KIND_FI: &[&str] = &["katu", "tie", "polku", "kuja", "tori", "aukio", "raitti", "bulevardi", "ranta"];
const STREET_KIND_LT: &[&str] = &["gatve", "g", "prospektas", "pr", "aleja", "al", "plentas", "aikste", "skersgatvis", "takas", "kelias"];
const STREET_KIND_LV: &[&str] = &["iela", "bulvaris", "prospekts", "gatve", "laukums", "aleja", "dambis", "krastmala"];
const STREET_KIND_ET: &[&str] = &["tanav", "maantee", "puiestee", "tee", "plats", "valjak"];
const STREET_KIND_ID: &[&str] = &["jalan", "jl", "jln", "gang", "gg", "lorong", "persiaran", "lebuh", "lebuhraya", "taman"];
const STREET_KIND_VI: &[&str] = &["duong", "pho", "ngo", "hem", "ngach"];
const STREET_KIND_AR: &[&str] = &["شارع", "طريق", "ميدان", "جاده", "زقاق", "ساحه"];
const STREET_KIND_HE: &[&str] = &["רחוב", "שדרות", "דרך", "סמטה", "כיכר", "כביש"];
const STREET_KIND_UZ: &[&str] = &["kochasi", "kuchasi", "shohkochasi", "кучаси"];
const STREET_KIND_AZ: &[&str] = &["kucesi", "prospekti", "dongesi", "meydani", "yolu"];
const STREET_KIND_IS: &[&str] = &["gata", "braut", "vegur", "stigur", "torg"];
const STREET_KIND_SQ: &[&str] = &["rruga", "bulevardi", "sheshi", "lagjja"];
const STREET_KIND_KA: &[&str] = &["ქუჩა", "გამზირი", "ჩიხი", "შესახვევი", "მოედანი"];
const STREET_KIND_HY: &[&str] = &["փողոց", "պողոտա", "նրբանցք", "հրապարակ"];
const STREET_KIND_FA: &[&str] = &["خيابان", "كوچه", "بلوار", "ميدان", "بزرگراه"];
const STREET_KIND_TH: &[&str] = &[];
const STREET_KIND_KO: &[&str] = &["대로", "로", "길"];
const STREET_KIND_TL: &[&str] = &["barangay", "subdivision", "kalye"];

const STREET_KIND_TABLES: [&[&str]; 40] = [
    STREET_KIND_DE,
    STREET_KIND_EN,
    STREET_KIND_FR,
    STREET_KIND_NL,
    STREET_KIND_ES,
    STREET_KIND_PT,
    STREET_KIND_IT,
    STREET_KIND_PL,
    STREET_KIND_CS,
    STREET_KIND_SK,
    STREET_KIND_RU,
    STREET_KIND_UK,
    STREET_KIND_KK,
    STREET_KIND_TR,
    STREET_KIND_BG,
    STREET_KIND_YU,
    STREET_KIND_RO,
    STREET_KIND_HU,
    STREET_KIND_EL,
    STREET_KIND_SV,
    STREET_KIND_NO,
    STREET_KIND_DA,
    STREET_KIND_FI,
    STREET_KIND_LT,
    STREET_KIND_LV,
    STREET_KIND_ET,
    STREET_KIND_ID,
    STREET_KIND_VI,
    STREET_KIND_AR,
    STREET_KIND_HE,
    STREET_KIND_UZ,
    STREET_KIND_AZ,
    STREET_KIND_IS,
    STREET_KIND_SQ,
    STREET_KIND_KA,
    STREET_KIND_HY,
    STREET_KIND_FA,
    STREET_KIND_TH,
    STREET_KIND_KO,
    STREET_KIND_TL,
];

/// Whether `w` (in canonical index form) is a generic thoroughfare kind word for `langs` (e.g. `strasse`,
/// `gasse`, `weg`, `allee`, `platz`, `promenade` in German, `ulica` in Polish, `улица`/`переулок` in Russian,
/// `көшесі` in Kazakh, `jalan` in Indonesian/Malay, `شارع` in Arabic, `רחוב` in Hebrew).
pub fn is_street_kind(w: &str, mut langs: u64) -> bool {
    if langs == 0 || w.len() > 24 {
        return false;
    }
    while langs != 0 {
        let idx = langs.trailing_zeros() as usize;
        langs &= langs - 1;
        if let Some(&t) = STREET_KIND_TABLES.get(idx) {
            if t.contains(&w) {
                return true;
            }
        }
    }
    false
}

/// Whether a raw (uncanonicalized) word `w` is an unambiguous >= 3-char street-kind token across any supported
/// language (`"Avenue"`, `"Street"`, `"Road"`, `"Boulevard"`, `"Rua"`, `"Avenida"`, `"Straße"`, `"Strada"`,
/// `"Stradela"`, `"Carrer"`, `"Calle"`, `"Rue"`, `"Piazza"`, ...), folding diacritics and excluding short or
/// polysemous words (`"St."`, `"Grand"`, `"Gate"`, `"Ring"`, `"Way"`, `"Close"`, `"Place"`, `"Park"`, `"Court"`).
pub fn is_street_kind_raw(w: &str) -> bool {
    let f = fold(w);
    if f.len() < 3 || is_polysemous_street_kind(&f) {
        return false;
    }
    is_street_kind(&f, ALL_LANGS) || words(&f, EN | FR | ES | PT | IT).iter().any(|cw| is_street_kind(cw, ALL_LANGS))
}

/// Polysemous street-kind words that frequently appear in non-street names or cross-language landmarks
/// (`"Grand Hotel"`, `"Golden Gate"`, `"100 Rockefeller Plaza"`, `"10 Promenade des Anglais"`).
pub fn is_polysemous_street_kind(w: &str) -> bool {
    matches!(
        w,
        "grand"
            | "gate"
            | "ring"
            | "way"
            | "close"
            | "ter"
            | "sor"
            | "pad"
            | "tee"
            | "tie"
            | "sti"
            | "gang"
            | "plaza"
            | "promenade"
            | "place"
            | "court"
            | "park"
            | "drive"
            | "row"
            | "walk"
            | "hill"
            | "green"
            | "field"
            | "view"
            | "lane"
            | "cross"
            | "pass"
            | "point"
            | "loop"
            | "oval"
            | "link"
            | "rise"
            | "run"
            | "turn"
            | "end"
            | "berg"
            | "hof"
            | "feld"
            | "bach"
            | "tal"
            | "wald"
            | "see"
            | "markt"
            | "dom"
    )
}

/// Administrative settlement/municipality type qualifiers that official address registers often append after a
/// town name (`Rakvere linn`, `Narva linn`, `Schöppenstedt, Stadt`, `Gelvonų mstl.`). Language-gated so words
/// like Estonian `linn` or Lithuanian `mstl` never affect unrelated countries.
const ADMIN_QUAL_DE: &[&str] = &[
    "stadt",
    "gemeinde",
    "markt",
    "marktgemeinde",
    "stadtgemeinde",
    "ortsteil",
    "stadtteil",
    "samtgemeinde",
    "verbandsgemeinde",
    "landkreis",
    "kreis",
];
const ADMIN_QUAL_ET: &[&str] = &["linn", "vald", "alev", "alevik", "kula", "asula", "linnaosa"];
/// English ordinal suffix (`"st"`, `"nd"`, `"rd"`, `"th"`) for a positive integer `n`.
fn english_ordinal_suffix(n: u32) -> &'static str {
    match n % 100 {
        11..=13 => "th",
        _ => match n % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        },
    }
}

/// Whether `s` is an English ordinal number (`1st`, `2nd`, `3rd`, `4th`, `14th`, `42nd`, `52nd`, `125th`, ...).
pub fn is_english_ordinal(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 3 || b.len() > 6 || !b[0].is_ascii_digit() || b[0] == b'0' {
        return false;
    }
    let digits = b.len() - 2;
    if !b[..digits].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let Ok(n) = s[..digits].parse::<u32>() else { return false };
    n > 0 && s[digits..].eq_ignore_ascii_case(english_ordinal_suffix(n))
}

/// Query-time English cardinal -> ordinal alias (`"52"` -> `"52nd"`, `"1"` -> `"1st"`, `"42"` -> `"42nd"`),
/// gated to English shards so suffix-less numbered street queries (`"746 52 St"`, `"123 West 42 Street"`)
/// match indexed ordinal streets (`"52nd Street"`, `"West 42nd Street"`) on existing shards without
/// rebuilding (#75). Intentionally one-way (cardinal -> ordinal only) so ordinal queries (`"3rd Ave"`) do
/// not pull in unrelated bare numbers (`"Community Board 3"`, `"Ward 3"`, `"Route 3"`).
pub fn ordinal_alt(w: &str, langs: u64) -> Option<String> {
    if langs & EN == 0 {
        return None;
    }
    let b = w.as_bytes();
    if b.is_empty() || b.len() > 3 || b[0] == b'0' || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n: u32 = w.parse().ok()?;
    let suf = english_ordinal_suffix(n);
    let mut out = String::with_capacity(b.len() + 2);
    out.push_str(w);
    out.push_str(suf);
    Some(out)
}

/// The number of a street in a Utah grid, four or five digits ("8950" in "3057 S 8950 W").
fn is_grid_street_num(s: &str) -> bool {
    (4..=5).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_bare_street_num(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=3).contains(&b.len()) && b[0] != b'0' && b.iter().all(u8::is_ascii_digit)
}

fn is_en_numbered_street_kind(s: &str) -> bool {
    if s.len() < 2 || s.len() > 9 || !s.is_ascii() {
        return false;
    }
    const KINDS: &[&str] = &[
        "st",
        "street",
        "ave",
        "av",
        "avenue",
        "rd",
        "road",
        "blvd",
        "boulevard",
        "pl",
        "place",
        "ln",
        "lane",
        "dr",
        "drive",
        "ct",
        "court",
        "terrace",
        "way",
        "pkwy",
        "parkway",
        "cir",
        "circle",
        "sq",
        "square",
    ];
    KINDS.iter().any(|k| s.eq_ignore_ascii_case(k))
}

fn is_en_cardinal_dir(s: &str) -> bool {
    const DIRS: &[&str] = &["n", "s", "e", "w", "north", "south", "east", "west"];
    s.len() <= 5 && DIRS.iter().any(|d| s.eq_ignore_ascii_case(d))
}

fn is_en_any_dir(s: &str) -> bool {
    const INTER: &[&str] = &["ne", "nw", "se", "sw", "northeast", "northwest", "southeast", "southwest"];
    is_en_cardinal_dir(s) || (s.len() <= 9 && INTER.iter().any(|d| s.eq_ignore_ascii_case(d)))
}

/// Query-time Swedish compound street-suffix abbreviation expansions (`Götabergsg.` -> `gotabergsgatan`,
/// `Östersnäsv.` -> `ostersnasvagen`, `Centrumv.` -> `centrumvagen`, `...gr.` -> `...grand`/`...granden`,
/// `...pl.` -> `...platsen`/`...plan`), gated to Swedish shards (`langs & SV != 0`) and called only when
/// `w` is not itself an exact dictionary word so existing shards work without rebuilding.
pub fn sv_street_suffix_alts(w: &str, langs: u64) -> Vec<String> {
    if langs & SV == 0 || w.len() < 4 || !w.is_ascii() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if w.ends_with("gr") && w.len() >= 5 {
        out.push(format!("{w}and"));
        out.push(format!("{w}anden"));
    } else if w.ends_with("pl") && w.len() >= 5 {
        out.push(format!("{w}atsen"));
        out.push(format!("{w}an"));
    } else if w.ends_with('g') {
        out.push(format!("{w}atan"));
    } else if w.ends_with('v') {
        out.push(format!("{w}agen"));
    }
    out
}

/// When a misspelled street-type word (`boulvard`, `avenu`, `stret`, `piaza`, `avenda`) is within 1 edit
/// of a long form that `words()` canonicalizes to a short token (`boulevard -> bd`, `street -> st`,
/// `piazza -> pza`, `avenida -> av`), return the short canonical token(s) so typo expansion still reaches it
/// even though the long form is not stored in the shard dictionary (#76).
/// Short long-forms (`<= 5` bytes like `place`, `road`, `drive`) only trigger when `w` is absent from the
/// dictionary (`exact_missing`) so real words like French `plage` or English `plate` never turn into `pl`.
pub fn typo_abbr_canons(w: &str, langs: u64, exact_missing: bool) -> Vec<&'static str> {
    if langs == 0 || w.chars().count() < 4 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut rem = langs;
    while rem != 0 {
        let bit = rem.trailing_zeros() as usize;
        rem &= rem - 1;
        if let Some(&table) = ABBR_TABLES.get(bit) {
            for &(from, to) in table {
                if from.len() >= 4
                    && to.len() < from.len()
                    && (from.len() >= 6 || exact_missing)
                    && word_distance(w, from, 1) == Some(1)
                    && !out.contains(&to)
                {
                    out.push(to);
                }
            }
        }
    }
    out
}

/// French `-ic` -> `-ique` spelling bridge (`republic -> republique`, `atlantic -> atlantique`,
/// `olympic -> olympique`, `public -> publique`, `clinic -> clinique`) for Pass-2 typo expansion (#76).
pub fn fr_ic_ique_alt(w: &str, langs: u64) -> Option<String> {
    if langs & FR != 0 && w.len() >= 5 && w.is_ascii() && w.ends_with("ic") {
        let mut out = String::with_capacity(w.len() + 2);
        out.push_str(&w[..w.len() - 1]);
        out.push_str("que");
        Some(out)
    } else {
        None
    }
}

/// Short articles and prepositions inside street names (`Place du Capitole`, `Rue de la République`,
/// `Avenue des Champs-Élysées`, `Straße des 17. Juni`, `Via della Pace`) that do not identify a street
/// on their own when combined only with a generic street-kind word (#76).
pub fn is_street_connector(w: &str) -> bool {
    matches!(
        w,
        "de" | "du"
            | "des"
            | "la"
            | "le"
            | "les"
            | "d"
            | "l"
            | "au"
            | "aux"
            | "et"
            | "of"
            | "the"
            | "and"
            | "der"
            | "die"
            | "das"
            | "dem"
            | "den"
            | "am"
            | "an"
            | "im"
            | "in"
            | "zu"
            | "zum"
            | "zur"
            | "von"
            | "vom"
            | "di"
            | "del"
            | "della"
            | "delle"
            | "dei"
            | "degli"
            | "da"
            | "do"
            | "dos"
            | "el"
            | "los"
            | "las"
            | "van"
            | "het"
    )
}

// (state codes of address registers, spelled out as OSM names the states)
const STATES_US: &[(&str, &str)] = &[
    ("AL", "Alabama"),
    ("AK", "Alaska"),
    ("AZ", "Arizona"),
    ("AR", "Arkansas"),
    ("CA", "California"),
    ("CO", "Colorado"),
    ("CT", "Connecticut"),
    ("DC", "District of Columbia"),
    ("DE", "Delaware"),
    ("FL", "Florida"),
    ("GA", "Georgia"),
    ("HI", "Hawaii"),
    ("ID", "Idaho"),
    ("IL", "Illinois"),
    ("IN", "Indiana"),
    ("IA", "Iowa"),
    ("KS", "Kansas"),
    ("KY", "Kentucky"),
    ("LA", "Louisiana"),
    ("ME", "Maine"),
    ("MD", "Maryland"),
    ("MA", "Massachusetts"),
    ("MI", "Michigan"),
    ("MN", "Minnesota"),
    ("MS", "Mississippi"),
    ("MO", "Missouri"),
    ("MT", "Montana"),
    ("NE", "Nebraska"),
    ("NV", "Nevada"),
    ("NH", "New Hampshire"),
    ("NJ", "New Jersey"),
    ("NM", "New Mexico"),
    ("NY", "New York"),
    ("NC", "North Carolina"),
    ("ND", "North Dakota"),
    ("OH", "Ohio"),
    ("OK", "Oklahoma"),
    ("OR", "Oregon"),
    ("PA", "Pennsylvania"),
    ("PR", "Puerto Rico"),
    ("RI", "Rhode Island"),
    ("SC", "South Carolina"),
    ("SD", "South Dakota"),
    ("TN", "Tennessee"),
    ("TX", "Texas"),
    ("UT", "Utah"),
    ("VT", "Vermont"),
    ("VA", "Virginia"),
    ("WA", "Washington"),
    ("WV", "West Virginia"),
    ("WI", "Wisconsin"),
    ("WY", "Wyoming"),
];
const STATES_AU: &[(&str, &str)] = &[
    ("NSW", "New South Wales"),
    ("VIC", "Victoria"),
    ("QLD", "Queensland"),
    ("WA", "Western Australia"),
    ("SA", "South Australia"),
    ("TAS", "Tasmania"),
    ("ACT", "Australian Capital Territory"),
    ("NT", "Northern Territory"),
    // (Norfolk Island, Christmas Island, the Cocos Islands and Jervis Bay in the address register)
    ("OT", "Other Territories"),
];
const STATES_CA: &[(&str, &str)] = &[
    ("AB", "Alberta"),
    ("BC", "British Columbia"),
    ("MB", "Manitoba"),
    ("NB", "New Brunswick"),
    ("NL", "Newfoundland and Labrador"),
    ("NS", "Nova Scotia"),
    ("NT", "Northwest Territories"),
    ("NU", "Nunavut"),
    ("ON", "Ontario"),
    ("PE", "Prince Edward Island"),
    ("QC", "Québec"),
    ("SK", "Saskatchewan"),
    ("YT", "Yukon"),
];
const STATES_BR: &[(&str, &str)] = &[
    ("AC", "Acre"),
    ("AL", "Alagoas"),
    ("AP", "Amapá"),
    ("AM", "Amazonas"),
    ("BA", "Bahia"),
    ("CE", "Ceará"),
    ("DF", "Distrito Federal"),
    ("ES", "Espírito Santo"),
    ("GO", "Goiás"),
    ("MA", "Maranhão"),
    ("MT", "Mato Grosso"),
    ("MS", "Mato Grosso do Sul"),
    ("MG", "Minas Gerais"),
    ("PA", "Pará"),
    ("PB", "Paraíba"),
    ("PR", "Paraná"),
    ("PE", "Pernambuco"),
    ("PI", "Piauí"),
    ("RJ", "Rio de Janeiro"),
    ("RN", "Rio Grande do Norte"),
    ("RS", "Rio Grande do Sul"),
    ("RO", "Rondônia"),
    ("RR", "Roraima"),
    ("SC", "Santa Catarina"),
    ("SP", "São Paulo"),
    ("SE", "Sergipe"),
    ("TO", "Tocantins"),
];
const STATES_CO: &[(&str, &str)] = &[
    ("AMA", "Amazonas"),
    ("ANT", "Antioquia"),
    ("ARA", "Arauca"),
    ("ATL", "Atlántico"),
    ("BOL", "Bolívar"),
    ("BOY", "Boyacá"),
    ("CAL", "Caldas"),
    ("CAQ", "Caquetá"),
    ("CAS", "Casanare"),
    ("CAU", "Cauca"),
    ("CO", "Bogotá, Distrito Capital"),
    ("CES", "Cesar"),
    ("CHO", "Chocó"),
    ("COR", "Córdoba"),
    ("CUN", "Cundinamarca"),
    ("GUA", "Guainía"),
    ("GUV", "Guaviare"),
    ("HUI", "Huila"),
    ("LAG", "La Guajira"),
    ("MAG", "Magdalena"),
    ("MET", "Meta"),
    ("NAR", "Nariño"),
    ("NSA", "Norte de Santander"),
    ("PUT", "Putumayo"),
    ("QUI", "Quindío"),
    ("RIS", "Risaralda"),
    ("SAN", "Santander"),
    ("SAP", "San Andrés y Providencia"),
    ("SUC", "Sucre"),
    ("TOL", "Tolima"),
    ("VAC", "Valle del Cauca"),
    ("VAU", "Vaupés"),
    ("VID", "Vichada"),
];

/// The name of a state, province or department that a register gives as a code ("TX" -> "Texas").
pub fn state_code_name(cc: &str, code: &str) -> Option<&'static str> {
    let table = match cc.to_ascii_lowercase().as_str() {
        "us" => STATES_US,
        "au" => STATES_AU,
        "ca" => STATES_CA,
        "br" => STATES_BR,
        "co" => STATES_CO,
        _ => return None,
    };
    table.iter().find(|(c, _)| code.eq_ignore_ascii_case(c)).map(|&(_, name)| name)
}

/// Full folded state/province names for standard postal abbreviations in US, AU, CA, and BR.
/// Matched against `adm.state` at query time so addresses using 2-3 letter postal codes (`CA`,
/// `NSW`, `QLD`, `ON`, `SP`) match OSM streets whose admin boundaries store full state names
/// (`California`, `New South Wales`, `Queensland`, `Ontario`, `São Paulo`) without rebuilding shards.
pub fn state_abbr_names(cc: &str, abbr: &str) -> Option<&'static [&'static str]> {
    match cc {
        "us" => match abbr {
            "al" => Some(&["alabama"]),
            "ak" => Some(&["alaska"]),
            "az" => Some(&["arizona"]),
            "ar" => Some(&["arkansas"]),
            "ca" => Some(&["california"]),
            "co" => Some(&["colorado"]),
            "ct" => Some(&["connecticut"]),
            "dc" => Some(&["district of columbia"]),
            "de" => Some(&["delaware"]),
            "fl" => Some(&["florida"]),
            "ga" => Some(&["georgia"]),
            "hi" => Some(&["hawaii"]),
            "id" => Some(&["idaho"]),
            "il" => Some(&["illinois"]),
            "in" => Some(&["indiana"]),
            "ia" => Some(&["iowa"]),
            "ks" => Some(&["kansas"]),
            "ky" => Some(&["kentucky"]),
            "la" => Some(&["louisiana"]),
            "me" => Some(&["maine"]),
            "md" => Some(&["maryland"]),
            "ma" => Some(&["massachusetts"]),
            "mi" => Some(&["michigan"]),
            "mn" => Some(&["minnesota"]),
            "ms" => Some(&["mississippi"]),
            "mo" => Some(&["missouri"]),
            "mt" => Some(&["montana"]),
            "ne" => Some(&["nebraska"]),
            "nv" => Some(&["nevada"]),
            "nh" => Some(&["new hampshire"]),
            "nj" => Some(&["new jersey"]),
            "nm" => Some(&["new mexico"]),
            "ny" => Some(&["new york"]),
            "nc" => Some(&["north carolina"]),
            "nd" => Some(&["north dakota"]),
            "oh" => Some(&["ohio"]),
            "ok" => Some(&["oklahoma"]),
            "or" => Some(&["oregon"]),
            "pa" => Some(&["pennsylvania"]),
            "pr" => Some(&["puerto rico"]),
            "ri" => Some(&["rhode island"]),
            "sc" => Some(&["south carolina"]),
            "sd" => Some(&["south dakota"]),
            "tn" => Some(&["tennessee"]),
            "tx" => Some(&["texas"]),
            "ut" => Some(&["utah"]),
            "vt" => Some(&["vermont"]),
            "va" => Some(&["virginia"]),
            "wa" => Some(&["washington"]),
            "wv" => Some(&["west virginia"]),
            "wi" => Some(&["wisconsin"]),
            "wy" => Some(&["wyoming"]),
            _ => None,
        },
        "au" => match abbr {
            "nsw" => Some(&["new south wales"]),
            "vic" => Some(&["victoria"]),
            "qld" => Some(&["queensland"]),
            "wa" => Some(&["western australia"]),
            "sa" => Some(&["south australia"]),
            "tas" => Some(&["tasmania"]),
            "act" => Some(&["australian capital territory"]),
            "nt" => Some(&["northern territory"]),
            _ => None,
        },
        "ca" => match abbr {
            "ab" => Some(&["alberta"]),
            "bc" => Some(&["british columbia", "colombie britannique"]),
            "mb" => Some(&["manitoba"]),
            "nb" => Some(&["new brunswick", "nouveau brunswick"]),
            "nl" => Some(&["newfoundland and labrador", "terre neuve et labrador"]),
            "ns" => Some(&["nova scotia", "nouvelle ecosse"]),
            "nt" => Some(&["northwest territories", "territoires du nord ouest"]),
            "nu" => Some(&["nunavut"]),
            "on" => Some(&["ontario"]),
            "pe" => Some(&["prince edward island", "ile du prince edouard"]),
            "qc" => Some(&["quebec"]),
            "sk" => Some(&["saskatchewan"]),
            "yt" => Some(&["yukon"]),
            _ => None,
        },
        "br" => match abbr {
            "ac" => Some(&["acre"]),
            "al" => Some(&["alagoas"]),
            "ap" => Some(&["amapa"]),
            "am" => Some(&["amazonas"]),
            "ba" => Some(&["bahia"]),
            "ce" => Some(&["ceara"]),
            "df" => Some(&["distrito federal"]),
            "es" => Some(&["espirito santo"]),
            "go" => Some(&["goias"]),
            "ma" => Some(&["maranhao"]),
            "mt" => Some(&["mato grosso"]),
            "ms" => Some(&["mato grosso do sul"]),
            "mg" => Some(&["minas gerais"]),
            "pa" => Some(&["para"]),
            "pb" => Some(&["paraiba"]),
            "pr" => Some(&["parana"]),
            "pe" => Some(&["pernambuco"]),
            "pi" => Some(&["piaui"]),
            "rj" => Some(&["rio de janeiro"]),
            "rn" => Some(&["rio grande do norte"]),
            "rs" => Some(&["rio grande do sul"]),
            "ro" => Some(&["rondonia"]),
            "rr" => Some(&["roraima"]),
            "sc" => Some(&["santa catarina"]),
            "sp" => Some(&["sao paulo"]),
            "se" => Some(&["sergipe"]),
            "to" => Some(&["tocantins"]),
            _ => None,
        },
        _ => None,
    }
}

pub fn state_abbr_matches(cc: &str, abbr: &str, state_name: &str) -> bool {
    let Some(targets) = state_abbr_names(cc, abbr) else {
        return false;
    };
    // ("New Brunswick;Nouveau-Brunswick")
    if state_name.contains(';') {
        return state_name.split(';').any(|name| state_abbr_matches(cc, abbr, name.trim()));
    }
    if state_name.is_ascii() && !state_name.contains('-') {
        targets.iter().any(|&t| state_name.eq_ignore_ascii_case(t))
    } else {
        let folded = fold(state_name);
        targets.iter().any(|&t| folded == t)
    }
}

/// Whether `suf` after `<digits>-` is an ordinal suffix used in numbered street names (Lithuanian `3-ioji`,
/// `3-oji`, `1-asis`, `3-iasis`, `1-osios`; Polish `15-go`; English `1-st`, `2-nd`, `3-rd`, `4-th`; French `1-er`, `2-eme`; Cyrillic
/// `3-я`, `2-й`, `3-ая`, `2-ой`). Excludes nouns like Japanese `3-chome` and numeric ranges like `12-14`.
fn is_hyphen_ordinal_suffix(suf: &str) -> bool {
    if suf.is_empty() || suf.len() > 8 {
        return false;
    }
    let low = fold(suf);
    matches!(
        low.as_str(),
        "oji"
            | "ioji"
            | "asis"
            | "iasis"
            | "osios"
            | "iosios"
            | "go"
            | "st"
            | "nd"
            | "rd"
            | "th"
            | "er"
            | "re"
            | "eme"
            | "me"
            | "te"
            | "ste"
            | "я"
            | "и"
            | "е"
            | "ая"
            | "ии"
            | "ое"
            | "ои"
            | "ыи"
    )
}

const ADMIN_QUAL_LT: &[&str] =
    &["mstl", "miestelis", "miestas", "m", "kaimas", "k", "seniunija", "sen", "raj", "rajonas", "savivaldybe", "sav"];
const ADMIN_QUAL_LV: &[&str] = &["novads", "pagasts", "pilseta", "ciems", "nov", "pag"];
const ADMIN_QUAL_PL: &[&str] = &["gmina", "gm", "miasto", "wies", "powiat"];
const ADMIN_QUAL_CS: &[&str] = &["obec", "mesto", "okres"];
const ADMIN_QUAL_SK: &[&str] = &["obec", "mesto", "okres"];
const ADMIN_QUAL_HU: &[&str] = &["varos", "kozseg", "nagykozseg", "kerulet", "ker"];
const ADMIN_QUAL_FR: &[&str] = &["commune", "arrondissement"];
const ADMIN_QUAL_NL: &[&str] = &["gemeente"];
const ADMIN_QUAL_IT: &[&str] = &["comune", "frazione"];
const ADMIN_QUAL_ES: &[&str] = &["municipio", "ayuntamiento"];
const ADMIN_QUAL_PT: &[&str] = &["freguesia", "concelho", "municipio"];
const ADMIN_QUAL_SV: &[&str] = &["kommun"];
const ADMIN_QUAL_NO: &[&str] = &["kommune"];
const ADMIN_QUAL_DA: &[&str] = &["kommune"];
const ADMIN_QUAL_FI: &[&str] = &["kunta", "kaupunki"];
const ADMIN_QUAL_YU: &[&str] = &["obcina", "opcina", "opstina", "grad"];
const ADMIN_QUAL_RO: &[&str] = &["comuna", "municipiul", "oras", "sat"];

/// Whether `w` (in canonical index form) is a trailing administrative settlement qualifier for `langs`.
pub fn is_admin_qualifier(w: &str, langs: u64) -> bool {
    if langs == 0 || w.len() > 20 {
        return false;
    }
    (langs & DE != 0 && ADMIN_QUAL_DE.contains(&w))
        || (langs & ET != 0 && ADMIN_QUAL_ET.contains(&w))
        || (langs & LT != 0 && ADMIN_QUAL_LT.contains(&w))
        || (langs & LV != 0 && ADMIN_QUAL_LV.contains(&w))
        || (langs & PL != 0 && ADMIN_QUAL_PL.contains(&w))
        || (langs & CS != 0 && ADMIN_QUAL_CS.contains(&w))
        || (langs & SK != 0 && ADMIN_QUAL_SK.contains(&w))
        || (langs & HU != 0 && ADMIN_QUAL_HU.contains(&w))
        || (langs & FR != 0 && ADMIN_QUAL_FR.contains(&w))
        || (langs & NL != 0 && ADMIN_QUAL_NL.contains(&w))
        || (langs & IT != 0 && ADMIN_QUAL_IT.contains(&w))
        || (langs & ES != 0 && ADMIN_QUAL_ES.contains(&w))
        || (langs & PT != 0 && ADMIN_QUAL_PT.contains(&w))
        || (langs & SV != 0 && ADMIN_QUAL_SV.contains(&w))
        || (langs & NO != 0 && ADMIN_QUAL_NO.contains(&w))
        || (langs & DA != 0 && ADMIN_QUAL_DA.contains(&w))
        || (langs & FI != 0 && ADMIN_QUAL_FI.contains(&w))
        || (langs & YU != 0 && ADMIN_QUAL_YU.contains(&w))
        || (langs & RO != 0 && ADMIN_QUAL_RO.contains(&w))
}

/// Maximum custom street-type synonym pairs stored in one shard's metadata.
pub const MAX_SYNONYMS: usize = 4096;

/// Looks up `w` in sorted custom `(abbr, canonical)` synonyms and returns either the canonical target or `w`.
/// Zero heap allocations and zero cost when `synonyms` is empty.
#[inline]
pub fn synonym_of<'a>(w: &'a str, synonyms: &'a [(String, String)]) -> &'a str {
    if synonyms.is_empty() {
        return w;
    }
    match synonyms.binary_search_by(|(from, _)| from.as_str().cmp(w)) {
        Ok(i) => synonyms[i].1.as_str(),
        Err(_) => w,
    }
}

/// Applies sorted custom `(abbr, canonical)` synonyms in place. Zero cost when `synonyms` is empty.
#[inline]
pub fn apply_synonyms(words: &mut [String], synonyms: &[(String, String)]) {
    if synonyms.is_empty() {
        return;
    }
    for w in words.iter_mut() {
        if let Ok(i) = synonyms.binary_search_by(|(from, _)| from.as_str().cmp(w.as_str())) {
            w.clone_from(&synonyms[i].1);
        }
    }
}

/// Loads custom street-type synonyms from a TSV file for `tachyon build --street-synonyms <file.tsv>`.
/// Each non-empty, non-`#` line has either:
/// - `abbr<TAB>canonical` (applies to every shard via key `"*"`)
/// - `cc<TAB>abbr<TAB>canonical` (applies only to country `cc`, or `"*"` for all shards)
pub fn load_synonyms(path: &std::path::Path) -> Result<std::collections::BTreeMap<String, Vec<(String, String)>>, String> {
    const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{}: file exceeds 4 MB limit", path.display()));
    }
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut by_cc: std::collections::BTreeMap<String, Vec<(String, String)>> = std::collections::BTreeMap::new();
    for (lineno, line) in raw.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').map(str::trim).collect();
        let (cc, raw_from, raw_to) = match cols.as_slice() {
            [a, b] => ("*".to_string(), *a, *b),
            [c, a, b] => (c.to_ascii_lowercase(), *a, *b),
            _ => return Err(format!("{}:{}: expected 2 or 3 tab-separated columns", path.display(), lineno + 1)),
        };
        let from = fold(raw_from);
        let to = fold(raw_to);
        if from.is_empty() || to.is_empty() || from.contains(' ') || to.contains(' ') {
            return Err(format!("{}:{}: synonym keys and targets must be single words", path.display(), lineno + 1));
        }
        if from == to {
            continue;
        }
        let entry = by_cc.entry(cc).or_default();
        if entry.len() >= MAX_SYNONYMS {
            return Err(format!("{}: exceeds {MAX_SYNONYMS} synonyms for one country", path.display()));
        }
        entry.push((from, to));
    }
    for list in by_cc.values_mut() {
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list.dedup_by(|a, b| a.0 == b.0);
    }
    Ok(by_cc)
}

/// Merges wildcard `"*"` and country-specific synonyms into one sorted, deduplicated list for `cc`.
pub fn synonyms_for_cc(map: &std::collections::BTreeMap<String, Vec<(String, String)>>, cc: &str) -> Vec<(String, String)> {
    let mut merged: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    if let Some(global) = map.get("*") {
        for (k, v) in global {
            merged.insert(k.clone(), v.clone());
        }
    }
    if let Some(local) = map.get(cc) {
        for (k, v) in local {
            merged.insert(k.clone(), v.clone());
        }
    }
    merged.into_iter().take(MAX_SYNONYMS).collect()
}

/// The last part of a compound street or place name: "mariahilferstrasse" is ("mariahilfer", "strasse").
pub fn split_suffix(w: &str, langs: u64) -> Option<(&str, &'static str)> {
    for (l, list) in [(DE, SUFFIX_DE), (NL, SUFFIX_NL)] {
        if langs & l == 0 {
            continue;
        }
        for s in list {
            if w.len() >= s.len() + 3 && w.ends_with(s) && w.is_char_boundary(w.len() - s.len()) {
                return Some((&w[..w.len() - s.len()], s));
            }
        }
    }
    None
}

/// The letters a word has, one bit each: a word missing more of the query's letters than the typos allowed
/// cannot be a match, and that takes one AND and one popcount to know.
pub fn mask(w: &str) -> u64 {
    let mut m = 0u64;
    for c in w.chars() {
        m |= match c {
            'a'..='z' => 1 << (c as u8 - b'a'),
            '0'..='9' => 1 << (26 + c as u8 - b'0'),
            c => 1 << (36 + (c as u32 % 28)),
        };
    }
    m
}

/// `mask` folded onto 32 bits (a v4 shard of layout revision 2 stores this). Each folded bit stands for one or two
/// letters, so a word passes the letter test folded whenever it passes it whole: the filter lets through as many
/// words or more, never fewer.
pub fn fold_mask(m: u64) -> u32 {
    (m | m >> 32) as u32
}

/// The pairs of neighbouring letters a word has, hashed onto 64 bits. One typo destroys at most three pairs, so
/// a word that lacks more of the query's pairs than that is no match; this sieve passes far fewer words than
/// the letters alone.
pub fn pairs(w: &str) -> u64 {
    let mut m = 0u64;
    let mut prev = None;
    for c in w.chars() {
        if let Some(p) = prev {
            let h = (p as u32).wrapping_mul(0x9E37_79B1) ^ (c as u32).wrapping_mul(0x85EB_CA6B);
            m |= 1 << ((h.wrapping_mul(0xC2B2_AE35) >> 26) & 63);
        }
        prev = Some(c);
    }
    m
}

/// Optimal string alignment distance (a swapped pair of letters is one typo), or None beyond `max`.
/// Works on the stack; words longer than 63 units are never close.
pub fn osa<T: Copy + PartialEq>(a: &[T], b: &[T], max: usize) -> Option<usize> {
    let (n, m) = (a.len(), b.len());
    if n.abs_diff(m) > max {
        return None;
    }
    if n == 0 || m == 0 {
        return (n.max(m) <= max).then_some(n.max(m));
    }
    const W: usize = 64;
    if m + 1 > W {
        return None;
    }
    let mut pp = [0usize; W];
    let mut p = [0usize; W];
    for (j, x) in p.iter_mut().enumerate().take(m + 1) {
        *x = j;
    }
    let mut c = [0usize; W];
    for i in 1..=n {
        c[0] = i;
        let mut row_min = c[0];
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (p[j] + 1).min(c[j - 1] + 1).min(p[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(pp[j - 2] + 1);
            }
            c[j] = v;
            row_min = row_min.min(v);
        }
        if row_min > max {
            return None;
        }
        std::mem::swap(&mut pp, &mut p);
        std::mem::swap(&mut p, &mut c);
    }
    (p[m] <= max).then_some(p[m])
}

/// `osa` on two words: bytes when both are ASCII, characters otherwise.
pub fn word_distance(a: &str, b: &str, max: usize) -> Option<usize> {
    if a.is_ascii() && b.is_ascii() {
        return osa(a.as_bytes(), b.as_bytes(), max);
    }
    let mut x = [' '; 64];
    let mut y = [' '; 64];
    let (mut n, mut m) = (0, 0);
    for c in a.chars().take(64) {
        x[n] = c;
        n += 1;
    }
    for c in b.chars().take(64) {
        y[m] = c;
        m += 1;
    }
    osa(&x[..n], &y[..m], max)
}

/// "1.mája" → "1. mája": a space after a number's dot when a letter follows it directly.
pub fn space_after_ordinal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    let mut chars = s.chars().peekable();
    let mut prev_digit = false;
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '.' && prev_digit && chars.peek().is_some_and(|n| n.is_alphabetic()) {
            out.push(' ');
        }
        prev_digit = c.is_ascii_digit();
    }
    out
}

fn has_ordinal_without_space(s: &str) -> bool {
    if !s.as_bytes().contains(&b'.') {
        return false;
    }
    let mut prev_digit = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '.' && prev_digit && chars.peek().is_some_and(|n| n.is_alphabetic()) {
            return true;
        }
        prev_digit = c.is_ascii_digit();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asian_short_forms_and_letters() {
        assert_eq!(words("Замчдын гдж", 0), words("Замчдын гудамж", 0));
        assert_eq!(words("Игілік к-сі", KK), words("Игілік көшесі", KK));
        // letters with two marks (U+1E00 to U+1FFF), the Azerbaijani ə, the Uzbek ʻ
        assert_eq!(words("Đường Nguyễn Huệ", VI), words("duong nguyen hue", VI));
        assert_eq!(words("Əhməd Rəcəbli", AZ), words("Ehmed Recebli", AZ));
        assert_eq!(words("Navoiy koʻchasi", UZ), words("Navoiy ko'chasi", UZ));
        assert_eq!(directional_alts("spg", ID | EN), &["simpang"]);
    }

    #[test]
    fn parses_uk_postcodes() {
        let p = parse("227 West George Street, G2 2ND Glasgow");
        assert_eq!(p.nums, vec![("227".to_string(), 3), ("g22nd".to_string(), 0)]);
        assert_eq!(words(&p.text, EN), vec!["west", "george", "st", "glasgow"]);
        let p = parse("10 Downing Street, London SW1A 2AA");
        assert_eq!(p.nums, vec![("10".to_string(), 2), ("sw1a2aa".to_string(), 0)]);
        let p = parse("3 Oxford Street, CA14 2AL Workington");
        assert_eq!(p.nums, vec![("3".to_string(), 1), ("ca142al".to_string(), 0)]);
        let p = parse("Kenmure Drive, G642RQ Glasgow");
        assert_eq!(p.nums, vec![("g642rq".to_string(), 0)]);
        // an outward code alone, or a word of that shape, stays text
        let p = parse("A1 Road, Newark");
        assert!(p.nums.is_empty());
    }

    #[test]
    fn parses_nl_postcodes_and_street_kinds() {
        let p = parse_for("Croeselaan 18 3521 CB Utrecht Nederland", PostcodeMode::Nl);
        assert_eq!(p.nums, vec![("18".to_string(), 2), ("3521cb".to_string(), 0)]);
        assert_eq!(words(&p.text, NL), vec!["croeselaan", "utrecht", "nederland"]);
        let p = parse_for("Croeselaan 18 3521cb Utrecht", PostcodeMode::Nl);
        assert_eq!(p.nums, vec![("18".to_string(), 2), ("3521cb".to_string(), 0)]);
        // PostNL excludes SA, SD, SS; punctuated abbreviations ("St.") stay text
        let p = parse_for("3521 SS Utrecht", PostcodeMode::Nl);
        assert_eq!(p.nums, vec![("3521".to_string(), 4)]);
        let p = parse_for("3521 St. Utrecht", PostcodeMode::Nl);
        assert_eq!(p.nums, vec![("3521".to_string(), 4)]);
        // Non-NL shards never merge 4-digit + 2-letter tokens ("3100 St Pölten", "1010 Am Graben", "1234 NE Main St")
        let p = parse("3100 St Pölten");
        assert_eq!(p.nums, vec![("3100".to_string(), 4)]);
        assert_eq!(words(&p.text, DE), vec!["sankt", "polten"]);
        let p = parse("1010 Am Graben");
        assert_eq!(p.nums, vec![("1010".to_string(), 4)]);
        assert_eq!(words(&p.text, DE), vec!["am", "graben"]);
        let p = parse("1234 NE Main St");
        assert_eq!(p.nums, vec![("1234".to_string(), 4)]);
        assert_eq!(words(&p.text, EN), vec!["ne", "main", "st"]);
        // Generic street kinds are language-gated
        assert!(is_street_kind("strasse", DE));
        assert!(is_street_kind("gasse", DE));
        assert!(is_street_kind("weg", DE));
        assert!(is_street_kind("allee", DE));
        assert!(!is_street_kind("kohler", DE));
        assert!(!is_street_kind("gasse", EN));
        assert!(is_street_kind("laan", NL));
    }

    #[test]
    fn a_date_street_without_a_space_is_not_a_house_number() {
        let (a, b) = (parse("9.mája 1788/26, Banská Bystrica"), parse("9. mája 1788/26, Banská Bystrica"));
        assert_eq!((a.text, a.nums, a.comma_at), (b.text, b.nums, b.comma_at));
        assert_eq!(space_after_ordinal("1.mája"), "1. mája");
        assert_eq!(space_after_ordinal("Nr.12 a 3.5"), "Nr.12 a 3.5");
    }

    #[test]
    fn parses_numbers() {
        let p = parse("Mariahilfer Straße 120, Wien");
        assert_eq!(p.nums, vec![("120".to_string(), 3)]);
        assert_eq!(words(&p.text, DE), vec!["mariahilfer", "strasse", "wien"]);
        let p = parse("国道266号, 熊本市");
        assert!(p.nums.is_empty());
        assert_eq!(words(&p.text, 0), vec!["国道", "266", "号", "熊本", "本市"]);
        let p = parse("丸の内１−９−１");
        assert_eq!(p.nums, vec![("191".to_string(), 1)]);
        assert_eq!(words(&p.text, 0), vec!["丸の", "の内"]);
        let p = parse("佐久市岩村田604番3号");
        assert_eq!(p.nums, vec![("6043".to_string(), 3)]);
        let p = parse("上小口一丁目3-54");
        assert_eq!(p.nums, vec![("354".to_string(), 1)]);
        assert_eq!(words(&p.text, 0), vec!["上小", "小口", "1", "丁目"]);
        let p = parse("US-101");
        assert_eq!(words(&p.text, EN), vec!["us", "101"]);
        assert_eq!(normalize_numbers("二十三番地"), "23");
        let p = parse("Sakuragaoka 3-chome");
        assert_eq!(words(&p.text, 0), vec!["sakuragaoka", "chome"]);
        assert_eq!(normalize_numbers("A23"), "A23");
        // spaced house-number letter suffixes ("12 a" -> "12a"), without merging across commas, abbreviations or postcodes
        let p = parse("Mariahilfer Straße 12 a, Wien");
        assert_eq!(p.nums, vec![("12a".to_string(), 2)]);
        assert_eq!(words(&p.text, DE), vec!["mariahilfer", "strasse", "wien"]);
        let p = parse("12 A Hauptstraße");
        assert_eq!(p.nums, vec![("12a".to_string(), 2)]);
        assert_eq!(words(&p.text, DE), vec!["hauptstrasse"]);
        let p = parse("Hauptstraße 12-14 b");
        assert_eq!(p.nums, vec![("1214b".to_string(), 2)]);
        let p = parse("Hauptstraße 12, a");
        assert_eq!(p.nums, vec![("12".to_string(), 2)]);
        assert_eq!(words(&p.text, DE), vec!["hauptstrasse", "a"]);
        let p = parse("1010 a");
        assert_eq!(p.nums, vec![("1010".to_string(), 4)]);
        assert_eq!(words(&p.text, DE), vec!["a"]);
        let p = parse("Hauptstraße 12 a. M.");
        assert_eq!(p.nums, vec![("12".to_string(), 2)]);
        assert_eq!(words(&p.text, DE), vec!["hauptstrasse", "a", "m"]);
        // cardinal directional prefixes after house numbers stay text ("350 N State St"), while trailing
        // house-number letters ("Hauptstraße 12 e", "12 e, Wien", "Hauptstraße 12 e Wien") still attach
        let p = parse("350 N State St Salt Lake City");
        assert_eq!(p.nums, vec![("350".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["n", "state", "st", "salt", "lake", "city"]);
        let p = parse("Salt Lake City, 350 N State St");
        assert_eq!(p.nums, vec![("350".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["salt", "lake", "city", "n", "state", "st"]);
        let p = parse("Salt Lake City 350 N State St");
        assert_eq!(p.nums, vec![("350".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["salt", "lake", "city", "n", "state", "st"]);
        let p = parse("Hauptstraße 12 e");
        assert_eq!(p.nums, vec![("12e".to_string(), 2)]);
        let p = parse("Hauptstraße 12 e, Wien");
        assert_eq!(p.nums, vec![("12e".to_string(), 2)]);
        let p = parse("Hauptstraße 12 e Wien");
        assert_eq!(p.nums, vec![("12e".to_string(), 2)]);
        let p = parse("12 e, Wien");
        assert_eq!(p.nums, vec![("12e".to_string(), 2)]);
        assert_eq!(p.comma_at, Some(0));
        // comma_at records the exact byte split after the first comma
        let p = parse("Am Graben 5, Wesel am Rhein");
        let at = p.comma_at.unwrap();
        assert_eq!(words(&p.text[..at], DE), vec!["am", "graben"]);
        assert_eq!(words(&p.text[at..], DE), vec!["wesel", "am", "rhein"]);
        let p = parse("Berlin, 10115");
        let at = p.comma_at.unwrap();
        assert_eq!(words(&p.text[..at], DE), vec!["berlin"]);
        assert!(words(&p.text[at..], DE).is_empty());
        assert_eq!(parse("Stephansplatz Wien").comma_at, None);
        // house-number prefixes (N°/Nº/Nr./No.), unit/apartment designators after a house number,
        // and missing space after abbreviation dot before house number
        let p = parse("PJE. LAS ACACIAS N°681 DEPTO 503, Santiago");
        assert_eq!(p.nums, vec![("681".to_string(), 3)]);
        assert_eq!(words(&p.text, ES), vec!["pasaje", "las", "acacias", "santiago"]);
        let p = parse("Gral. Baquedano Nº 42 Piso 3");
        assert_eq!(p.nums, vec![("42".to_string(), 2)]);
        assert_eq!(words(&p.text, ES), vec!["general", "baquedano"]);
        let p = parse("Pdte. Riesco 5561 Of 204");
        assert_eq!(p.nums, vec![("5561".to_string(), 4)]);
        assert_eq!(words(&p.text, ES), vec!["presidente", "riesco"]);
        let p = parse("Mariahilfer Straße 120 Top 5, 1070 Wien");
        assert_eq!(p.nums, vec![("120".to_string(), 3), ("1070".to_string(), 4)]);
        assert_eq!(words(&p.text, DE), vec!["mariahilfer", "strasse", "wien"]);
        let p = parse("Hauptstraße Nr. 12 Tür 4");
        assert_eq!(p.nums, vec![("12".to_string(), 2)]);
        assert_eq!(words(&p.text, DE), vec!["hauptstrasse"]);
        // unit word before any house number stays street name
        let p = parse("Top Street 5");
        assert_eq!(p.nums, vec![("5".to_string(), 1)]);
        assert_eq!(words(&p.text, EN), vec!["top", "st"]);
        // missing space after abbreviation dot before house number
        let p = parse("Giesbergstr.27, 34117 Kassel");
        assert_eq!(p.nums, vec![("27".to_string(), 2), ("34117".to_string(), 5)]);
        assert_eq!(words(&p.text, DE), vec!["giesbergstrasse", "kassel"]);
    }

    #[test]
    fn parses_us_numbered_and_ordinal_streets() {
        // Ordinal streets with leading/trailing house numbers and directional prefixes (#75)
        let p = parse("746 52nd St, Brooklyn, NY 11220");
        assert_eq!(p.nums, vec![("746".to_string(), 3), ("11220".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["52nd", "st", "brooklyn", "ny"]);

        let p = parse("746 52 St, Brooklyn, NY 11220");
        assert_eq!(p.nums, vec![("746".to_string(), 3), ("11220".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["52", "st", "brooklyn", "ny"]);

        let p = parse("123 W 42nd St, New York");
        assert_eq!(p.nums, vec![("123".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["w", "42nd", "st", "new", "york"]);

        let p = parse("123 West 42 Street Manhattan");
        assert_eq!(p.nums, vec![("123".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["west", "42", "st", "manhattan"]);

        let p = parse("123 W 42 St, New York");
        assert_eq!(p.nums, vec![("123".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["w", "42", "st", "new", "york"]);

        let p = parse("500 N 3rd St, Phoenix, AZ");
        assert_eq!(p.nums, vec![("500".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["n", "3rd", "st", "phoenix", "az"]);

        let p = parse("1350 14th St NW, Washington, DC 20005");
        assert_eq!(p.nums, vec![("1350".to_string(), 4), ("20005".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["14th", "st", "nw", "washington", "dc"]);

        let p = parse("14-33 30th Rd, Queens, NY 11102");
        assert_eq!(p.nums, vec![("1433".to_string(), 2), ("11102".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["30th", "rd", "queens", "ny"]);

        let p = parse("W 42nd St 123, New York");
        assert_eq!(p.nums, vec![("123".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["w", "42nd", "st", "new", "york"]);

        let p = parse("52nd St 746, 11220 Brooklyn");
        assert_eq!(p.nums, vec![("746".to_string(), 3), ("11220".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["52nd", "st", "brooklyn"]);

        let p = parse("52 St 746, 11220 Brooklyn");
        assert_eq!(p.nums, vec![("746".to_string(), 3), ("11220".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["52", "st", "brooklyn"]);

        let p = parse("350 S 400 E, Salt Lake City");
        assert_eq!(p.nums, vec![("350".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["s", "400", "e", "salt", "lake", "city"]);

        // Prefix street names and European house numbers must never be mistaken for numbered streets
        let p = parse("746 St Marks Ave, Brooklyn");
        assert_eq!(p.nums, vec![("746".to_string(), 3)]);
        assert_eq!(words(&p.text, EN), vec!["st", "marks", "ave", "brooklyn"]);

        let p = parse("5 Avenue Victor Hugo, Paris");
        assert_eq!(p.nums, vec![("5".to_string(), 1)]);
        assert_eq!(words(&p.text, FR), vec!["av", "victor", "hugo", "paris"]);

        let p = parse("5 Boulevard Haussmann, Paris");
        assert_eq!(p.nums, vec![("5".to_string(), 1)]);
        assert_eq!(words(&p.text, FR), vec!["bd", "haussmann", "paris"]);

        let p = parse("12 ter Rue de la Paix, Paris");
        assert_eq!(p.nums, vec![("12".to_string(), 2)]);

        let p = parse("12 St. Pöltner Straße, Wien");
        assert_eq!(p.nums, vec![("12".to_string(), 2)]);
        assert_eq!(words(&p.text, DE), vec!["sankt", "poltner", "strasse", "wien"]);

        let p = parse("10 Dr. Karl Renner Ring, Wien");
        assert_eq!(p.nums, vec![("10".to_string(), 2)]);

        let p = parse("Hauptstraße 12 e 1010 Wien");
        assert_eq!(p.nums, vec![("12e".to_string(), 2), ("1010".to_string(), 4)]);

        // UK postcodes ending in ordinal-like inward codes still parse as postcodes
        let p = parse("G2 2ND");
        assert_eq!(p.nums, vec![("g22nd".to_string(), 0)]);
        assert!(p.text.is_empty());

        // One-way cardinal -> ordinal expansion on English shards only
        assert_eq!(ordinal_alt("1", EN).as_deref(), Some("1st"));
        assert_eq!(ordinal_alt("2", EN).as_deref(), Some("2nd"));
        assert_eq!(ordinal_alt("3", EN).as_deref(), Some("3rd"));
        assert_eq!(ordinal_alt("11", EN).as_deref(), Some("11th"));
        assert_eq!(ordinal_alt("12", EN).as_deref(), Some("12th"));
        assert_eq!(ordinal_alt("13", EN).as_deref(), Some("13th"));
        assert_eq!(ordinal_alt("21", EN).as_deref(), Some("21st"));
        assert_eq!(ordinal_alt("52", EN).as_deref(), Some("52nd"));
        assert_eq!(ordinal_alt("52", DE), None);
        assert_eq!(ordinal_alt("3rd", EN), None);
        assert_eq!(ordinal_alt("0", EN), None);
        assert_eq!(ordinal_alt("1000", EN), None);
    }

    #[test]
    fn parses_zip4_units_sv_ru_and_au_unit_slash() {
        // US ZIP+4 normalizes to 5-digit ZIP
        let p = parse("16 N 7TH ST, MILES CITY, MT 59301-3110");
        assert_eq!(p.nums, vec![("16".to_string(), 2), ("59301".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["n", "7th", "st", "miles", "city", "mt"]);

        // Trailing ", Us" / ", GB" / ", AU" / ", NZ" stripped, while US states stay untouched
        assert_eq!(strip_country_qualifier("2201 18th St S, Fargo, Nd, Us"), Some(("2201 18th St S, Fargo, Nd", "us")));
        assert_eq!(strip_country_qualifier("10 Downing St, London, GB"), Some(("10 Downing St, London", "gb")));
        assert_eq!(strip_country_qualifier("10 George St, Sydney, AU"), Some(("10 George St, Sydney", "au")));
        assert_eq!(strip_country_qualifier("10 Queen St, Auckland, NZ"), Some(("10 Queen St, Auckland", "nz")));
        assert_eq!(strip_country_qualifier("100 Main St, Sacramento, CA"), None);
        assert_eq!(strip_country_qualifier("100 Main St, Newark, DE"), None);

        // US/CA/SE/RU/BR suite & unit labels (digits, single letters, alphanumeric, #unit, dotted)
        let p = parse("1809 Canton Rd, Ste 400, Marietta, GA 30066");
        assert_eq!(p.nums, vec![("1809".to_string(), 4), ("30066".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["canton", "rd", "marietta", "ga"]);

        let p = parse("1119 S Milliken Ave Ste G, Ontario, CA 91761");
        assert_eq!(p.nums, vec![("1119".to_string(), 4), ("91761".to_string(), 5)]);
        assert_eq!(words(&p.text, EN), vec!["s", "milliken", "ave", "ontario", "ca"]);

        let p = parse("3810 Taschereau Blvd #29, Greenfield Park, QC J4V 2H9");
        assert_eq!(p.nums, vec![("3810".to_string(), 4), ("j4v2h9".to_string(), 0)]);
        assert_eq!(words(&p.text, EN | FR), vec!["taschereau", "blvd", "greenfield", "park", "qc"]);

        // French "Ste Catherine" / "Ste Anne" must NOT be stripped as a suite label
        let p = parse("5 Rue Ste Catherine, Bordeaux");
        assert_eq!(p.nums, vec![("5".to_string(), 1)]);
        assert_eq!(words(&p.text, FR), vec!["rue", "ste", "catherine", "bordeaux"]);
        let p = parse("5 Rue Ste Anne, Paris");
        assert_eq!(words(&p.text, FR), vec!["rue", "ste", "anne", "paris"]);

        // Spaced European country-prefixed postcodes (SE/S/CZ/SK) and Swedish Lgh
        let p = parse_for("Tegelformsgatan 10, S-431 36 Mölndal, Sweden", PostcodeMode::Spaced5);
        assert_eq!(p.nums, vec![("10".to_string(), 2), ("43136".to_string(), 5)]);
        assert_eq!(words(&p.text, SV), vec!["tegelformsgatan", "molndal", "sweden"]);

        let p = parse_for("Nedre Vagen 100 SE-975 92, Lulea", PostcodeMode::Spaced5);
        assert_eq!(p.nums, vec![("100".to_string(), 3), ("97592".to_string(), 5)]);
        assert_eq!(words(&p.text, SV), vec!["nedre", "vagen", "lulea"]);

        let p = parse_for("Lerbrannarg 5 A Lgh 1302, Gothenburg, 43148", PostcodeMode::Spaced5);
        assert_eq!(p.nums, vec![("5a".to_string(), 1), ("43148".to_string(), 5)]);
        assert_eq!(words(&p.text, SV), vec!["lerbrannarg", "gothenburg"]);

        assert_eq!(sv_street_suffix_alts("gotabergsg", SV), vec!["gotabergsgatan"]);
        assert_eq!(sv_street_suffix_alts("ostersnasv", SV), vec!["ostersnasvagen"]);
        assert!(sv_street_suffix_alts("gotabergsg", DE).is_empty());

        // Postal state/province abbreviations (US, AU, CA, BR)
        assert!(state_abbr_matches("us", "ca", "California"));
        assert!(state_abbr_matches("us", "nd", "North Dakota"));
        assert!(state_abbr_matches("us", "dc", "District of Columbia"));
        assert!(!state_abbr_matches("us", "nc", "South Carolina"));
        assert!(state_abbr_matches("au", "nsw", "New South Wales"));
        assert!(state_abbr_matches("au", "qld", "Queensland"));
        assert!(state_abbr_matches("ca", "qc", "Québec"));
        assert!(state_abbr_matches("ca", "pe", "Île-du-Prince-Édouard"));
        assert!(state_abbr_matches("br", "sp", "São Paulo"));
        assert!(!state_abbr_matches("de", "ca", "California"));

        // Misspelled canonicalized street kinds & French -ic/-ique bridge (#76)
        assert_eq!(typo_abbr_canons("boulvard", FR, false), vec!["bd"]);
        assert_eq!(typo_abbr_canons("avenu", FR, false), vec!["av"]);
        assert!(typo_abbr_canons("plage", FR, false).is_empty());
        assert_eq!(typo_abbr_canons("plce", FR, true), vec!["pl"]);
        assert_eq!(typo_abbr_canons("stret", EN, false), vec!["st"]);
        assert_eq!(fr_ic_ique_alt("republic", FR).as_deref(), Some("republique"));
        assert!(fr_ic_ique_alt("republic", EN).is_none());
        assert!(is_street_connector("du"));
        assert!(!is_street_connector("capitole"));

        // Russian г. city prefix, д. house prefix, оф./пом./стр. units
        let p = parse("г. Пермь, ул. Ленина, д. 59");
        assert_eq!(p.nums, vec![("59".to_string(), 2)]);
        assert_eq!(words(&p.text, RU), vec!["пермь", "улица", "ленина"]);

        let p = parse("Руставели ул., 13А, оф.140, Санкт-Петербург, 195253");
        assert_eq!(p.nums, vec![("13а".to_string(), 2), ("195253".to_string(), 6)]);
        assert_eq!(words(&p.text, RU), vec!["руставели", "улица", "санкт", "петербург"]);

        // Australian/NZ unit/housenumber slash stripping (gated to PostcodeMode::UnitSlash)
        let p = parse_for("3/246 Swanston St, Melbourne, VIC 3000", PostcodeMode::UnitSlash);
        assert_eq!(p.nums, vec![("246".to_string(), 3), ("3000".to_string(), 4)]);
        assert_eq!(words(&p.text, EN), vec!["swanston", "st", "melbourne", "vic"]);
        assert_eq!(p.unit, Some(("246".into(), "3/246".into())));
        // the lot of land without a house number yet
        let p = parse_for("Lot 4 Marion Road, North Plympton SA 5037", PostcodeMode::UnitSlash);
        assert_eq!(p.nums, vec![("lot4".to_string(), 0), ("5037".to_string(), 4)]);
        for place in ["Lot 19, Castlemaine, Victoria, Australia", "Lot 21 Sydney"] {
            assert!(!parse_for(place, PostcodeMode::UnitSlash).nums.iter().any(|(n, _)| n.starts_with("lot")), "{place}");
        }
        let p = parse_for("Lot 21 Wasawasa Road, Nadi", PostcodeMode::from_cc("fj"));
        assert_eq!(p.nums.first().map(|n| n.0.as_str()), Some("lot21"));
        let p = parse_for("Parking Lot 4, Perth", PostcodeMode::UnitSlash);
        assert_eq!(p.nums, vec![("4".to_string(), 1)]);
        assert!(directional_alts("cct", EN).contains(&"circuit") && directional_alts("terrace", EN).contains(&"tce"));
        // On non-AU/NZ shards, 3/246 remains untouched
        let p_de = parse_for("Hauptstraße 3/246, Wien", PostcodeMode::Default);
        assert_eq!(p_de.nums, vec![("3246".to_string(), 1)]);
    }
    #[test]
    fn folds() {
        assert_eq!(fold("Mariahilfer Straße 12"), "mariahilfer strasse 12");
        assert_eq!(fold("  Café  Central!"), "cafe central");
        assert_eq!(fold("Maria-Theresien-Straße"), "maria theresien strasse");
        assert_eq!(fold("Łódź"), "lodz");
        assert_eq!(fold("Ærøskøbing"), "aeroskobing");
        assert_eq!(fold("Москва́"), "москва");
        assert_eq!(fold("Αθήνα"), "αθηνα");
        assert_eq!(fold("الْقَاهِرَة"), "القاهره");
        assert_eq!(fold("서울특별시"), "서울특별시");
        assert_eq!(fold("दिल्ली"), "दिल्ली");
        // ASCII fast path handles punctuation, leading/trailing spaces, digits and case identically
        assert_eq!(fold("  --Stephans-Platz 12/A!!  "), "stephans platz 12 a");
        assert_eq!(fold("   "), "");
        assert_eq!(fold("ABC123"), "abc123");
        // Taiwan 臺 -> 台 must never be bypassed by CJK fast paths
        assert_eq!(fold("臺北市"), "台北市");
        assert_eq!(fold("臺中市 峰谷路360巷"), "台中市 峰谷路360巷");
    }
    #[test]
    fn fold_matches_reference_for_all_unicode_scalars() {
        // Independent pre-optimization reference implementation.
        fn fold_reference(t: &str) -> String {
            let mut out = String::with_capacity(t.len());
            let put = |c: char, out: &mut String| match c {
                'ß' => out.push_str("ss"),
                'æ' => out.push_str("ae"),
                'œ' => out.push_str("oe"),
                'þ' => out.push_str("th"),
                'ø' => out.push('o'),
                'ł' => out.push('l'),
                'đ' | 'ð' => out.push('d'),
                'ı' => out.push('i'),
                'ə' => out.push('e'),
                '臺' => out.push('台'),
                'ħ' => out.push('h'),
                'ŧ' => out.push('t'),
                'ى' | 'ی' => out.push('ي'),
                'ة' => out.push('ه'),
                'ک' => out.push('ك'),
                'ـ' => {}
                'ς' => out.push('σ'),
                c if c.is_alphanumeric() => out.push(c),
                c if c as u32 >= 0x900 && !matches!(c as u32, 0xFE00..=0xFE0F | 0xE0100..=0xE01EF) && is_combining_mark(c) => out.push(c),
                _ => {
                    if !out.ends_with(' ') && !out.is_empty() {
                        out.push(' ');
                    }
                }
            };
            for c in t.chars().flat_map(char::to_lowercase) {
                if matches!(c as u32, 0xFF9E | 0xFF9F) {
                    continue;
                }
                let c = match c as u32 {
                    0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
                    0x3000 | 0xFF65 => ' ',
                    0x30A1..=0x30F6 => char::from_u32(c as u32 - 0x60).unwrap_or(c),
                    0xFF66..=0xFF9D => HALFWIDTH_KANA[(c as u32 - 0xFF66) as usize],
                    _ => c,
                };
                if c == 'ー' || c == '〒' {
                    continue;
                }
                if matches!(c as u32, 0x3041..=0x3096) {
                    if let Some(base) = std::iter::once(c).nfd().next() {
                        put(base, &mut out);
                    }
                    continue;
                }
                let c = if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c };
                if c.is_ascii() {
                    put(c, &mut out);
                } else if (c as u32) < 0x900 || matches!(c as u32, 0x1E00..=0x1FFF) {
                    for d in std::iter::once(c).nfd() {
                        if !is_combining_mark(d) {
                            put(d, &mut out);
                        }
                    }
                } else {
                    put(c, &mut out);
                }
            }
            while out.ends_with(' ') {
                out.pop();
            }
            out
        }
        let mut s = String::with_capacity(8);
        let mut ctx = String::with_capacity(16);
        for cp in 0..=0x10FFFFu32 {
            let Some(c) = char::from_u32(cp) else { continue };
            s.clear();
            s.push(c);
            assert_eq!(fold(&s), fold_reference(&s), "standalone mismatch at U+{cp:04X} ({c:?})");
            for (label, pre, post) in [("ab", "a", "b"), ("sp_mid", "a ", " b"), ("sp_lead", "a ", ""), ("sp_trail", "a", " b")] {
                ctx.clear();
                ctx.push_str(pre);
                ctx.push(c);
                ctx.push_str(post);
                assert_eq!(fold(&ctx), fold_reference(&ctx), "{label} mismatch at U+{cp:04X} ({c:?})");
            }
            // Exercise the non-ASCII loop's inline ASCII branch for all 128 ASCII bytes.
            if cp < 0x80 {
                for (label, pre, post) in [("u_ab", "é", "é"), ("u_sp_mid", "é ", " é"), ("u_sp_lead", "é ", ""), ("u_sp_trail", "é", " é")]
                {
                    ctx.clear();
                    ctx.push_str(pre);
                    ctx.push(c);
                    ctx.push_str(post);
                    assert_eq!(fold(&ctx), fold_reference(&ctx), "{label} mismatch at U+{cp:04X} ({c:?})");
                }
            }
            // Prove every byte-level guard in words_query/normalize_numbers is sound across all scalars.
            let triggers_num_norm = matches!(cp, 0xFF01..=0xFF5E)
                || crate::asia::ascii_digit(c) != c
                || matches!(c, '丁' | '番' | '号' | '条' | '段' | '−' | '‐' | '‑' | '‒' | '–' | '—' | 'ー' | '―' | '－' | 'ｰ');
            assert_eq!(needs_number_norm(&s), triggers_num_norm, "needs_number_norm mismatch at U+{cp:04X} ({c:?})");
            if is_ngram_script(c) {
                assert!(s.as_bytes().iter().any(|&b| b >= 0xE0), "ngram byte guard missed U+{cp:04X} ({c:?})");
            }
        }
        assert!("г".as_bytes().contains(&0xD0) && "Г".as_bytes().contains(&0xD0));
        // Digitless non-ASCII scripts must bypass normalize_numbers without allocating.
        for s in ["Mariahilfer Straße 120", "दिल्ली", "ถนนสุขุมวิท", "თბილისი", "تهران خیابان ولیعصر"]
        {
            assert!(!needs_number_norm(s), "false positive in needs_number_norm for {s:?}");
        }
    }
    #[test]
    fn german_rules() {
        assert_eq!(words("Mariahilfer Str. 12", DE), vec!["mariahilfer", "strasse", "12"]);
        assert_eq!(words("Schoenbrunn", DE), words("Schönbrunn", DE));
        assert_eq!(words("St. Pölten", DE), vec!["sankt", "polten"]);
        assert_eq!(words("Hauptstr", DE), vec!["hauptstrasse"]);
        assert_eq!(split_suffix("mariahilferstrasse", DE), Some(("mariahilfer", "strasse")));
        assert_eq!(split_suffix("mariahilferstrasse", EN), None);
    }
    #[test]
    fn english_rules() {
        assert_eq!(words("Baker Street", EN), vec!["baker", "st"]);
        assert_eq!(words("St. James's Square", EN), vec!["st", "james", "s", "sq"]);
        assert_eq!(prefix_alts("stree", EN), vec!["st"]);
        assert!(prefix_alts("northw", EN).contains(&"nw"));
        assert_eq!(directional_alt("n", EN), Some("north"));
        assert_eq!(directional_alt("north", EN), Some("n"));
        assert_eq!(directional_alt("nw", EN), Some("northwest"));
        assert_eq!(directional_alt("northwest", EN), Some("nw"));
        assert_eq!(directional_alt("n", DE), None);
        assert_eq!(words("Rue Saint-Honoré", 0), vec!["rue", "saint", "honore"]);
        assert_eq!(strip_country_qualifier("Cambridge, UK"), Some(("Cambridge", "gb")));
        assert_eq!(strip_country_qualifier("Cambridge, U.K."), Some(("Cambridge", "gb")));
        assert_eq!(strip_country_qualifier("10 Downing St, London, UK"), Some(("10 Downing St, London", "gb")));
        assert_eq!(strip_country_qualifier("Austin, USA"), Some(("Austin", "us")));
        assert_eq!(strip_country_qualifier("Austin, U.S.A."), Some(("Austin", "us")));
        assert_eq!(strip_country_qualifier("Dubai, UAE"), Some(("Dubai", "ae")));
        assert_eq!(strip_country_qualifier("HSBC UK"), None);
        assert_eq!(strip_country_qualifier("UK"), None);
        assert_eq!(strip_country_qualifier(", UK"), None);
        assert_eq!(strip_country_qualifier("Berlin, DE"), None);
    }
    #[test]
    fn scripts_without_spaces() {
        assert_eq!(words("東京タワー", 0), vec!["東京", "京た", "たわ"]);
        assert_eq!(words("とうきょう　１２３", 0), words("トウキョウ 123", 0));
        assert_eq!(words("ｲﾍﾞﾝﾄﾊﾞｰ", 0), words("イベントバー", 0));
        assert_eq!(words("東北たﾞへﾞさ", 0), words("東北だべさ", 0));
        assert_eq!(fold("がっこう"), fold("かっこう"));
        assert_eq!(words("東", 0), vec!["東"]);
        assert_eq!(words("Tokyo 東京", 0), vec!["tokyo", "東京"]);
        assert_eq!(words("ถนนสุขุมวิท", 0).len(), 10);
        assert!(is_ngram_script('東'));
        assert!(is_ngram_script('ｱ'));
        assert!(!is_ngram_script('ö'));
        assert!(!is_ngram_script('а'));
    }
    #[test]
    fn transliterates() {
        assert_eq!(translit("москва").as_deref(), Some("moskva"));
        assert_eq!(translit("αθηνα").as_deref(), Some("athina"));
        assert_eq!(translit("ερμου").as_deref(), Some("ermou"));
        assert_eq!(translit("wien"), None);
    }
    #[test]
    fn koeln_codes() {
        assert_eq!(koeln("thalia"), koeln("dalia"));
        assert_eq!(koeln("weyringer"), koeln("weiringer"));
        assert_eq!(koeln("mullerludenscheidt"), "65752682");
    }
    #[test]
    fn distances() {
        assert_eq!(osa(b"salzbrug", b"salzburg", 1), Some(1));
        assert_eq!(osa(b"innsbruk", b"innsbruck", 1), Some(1));
        assert_eq!(osa(b"stefansplatz", b"stephansplatz", 2), Some(2));
        assert_eq!(osa(b"abc", b"xyz", 1), None);
        assert_eq!(word_distance("москва", "мосвка", 1), Some(1));
    }
    #[test]
    fn parses_international_postcodes() {
        // Canada (unconditional)
        let p = parse("24 Sussex Dr, Ottawa K1A 0A2");
        assert_eq!(p.nums, vec![("24".to_string(), 2), ("k1a0a2".to_string(), 0)]);
        assert_eq!(p.text, "Sussex Dr Ottawa");
        let p = parse("K1A0B1");
        assert_eq!(p.nums, vec![("k1a0b1".to_string(), 0)]);
        // Ireland Eircode (gated to IE)
        let p = parse_for("15 Grafton Street, D02 X285", PostcodeMode::Ie);
        assert_eq!(p.nums, vec![("15".to_string(), 2), ("d02x285".to_string(), 0)]);
        assert_eq!(p.text, "Grafton Street");
        let p = parse_for("D6W H522 Dublin", PostcodeMode::Ie);
        assert_eq!(p.nums, vec![("d6wh522".to_string(), 0)]);
        // Does not swallow ordinary 4-letter English word after routing-key-like token
        let p = parse_for("D02 Park Dublin", PostcodeMode::Ie);
        assert!(p.nums.is_empty());
        // Brazil & Portugal hyphenated postcodes (unconditional)
        let p = parse("Av. Paulista 1000, 01310-100 São Paulo");
        assert_eq!(p.nums, vec![("1000".to_string(), 4), ("01310100".to_string(), 0)]);
        let p = parse("Rua Augusta 10, 1100-053 Lisboa");
        assert_eq!(p.nums, vec![("10".to_string(), 2), ("1100053".to_string(), 0)]);
        // Poland NN-NNN (gated to PL)
        let p = parse_for("ul. Floriańska 1, 31-019 Kraków", PostcodeMode::Pl);
        assert_eq!(p.nums, vec![("1".to_string(), 1), ("31019".to_string(), 0)]);
        // CZ/SK/SE spaced NNN NN (gated to Spaced5)
        let p = parse_for("Václavské náměstí 12, 110 00 Praha", PostcodeMode::Spaced5);
        assert_eq!(p.nums, vec![("12".to_string(), 2), ("11000".to_string(), 0)]);
        let p = parse_for("Sveavägen 50, 111 22 Stockholm", PostcodeMode::Spaced5);
        assert_eq!(p.nums, vec![("50".to_string(), 2), ("11122".to_string(), 0)]);
    }
    #[test]
    fn south_american_postcodes_and_lettered_house_numbers() {
        let nums = |q: &str, cc: &str| parse_for(q, PostcodeMode::from_cc(cc)).nums.into_iter().map(|n| n.0).collect::<Vec<_>>();
        // Argentina: the province's letter belongs to the postcode
        assert_eq!(nums("Cabo Domingo 748, V9420 Río Grande", "ar"), ["748", "v9420"]);
        assert_eq!(nums("Cosquín 982, C1408AAZ Buenos Aires", "ar"), ["982", "c1408aaz"]);
        // San Juan adds the side of the town, and "Comuna 7" is a district of Buenos Aires
        assert_eq!(nums("Avenida Córdoba 1308 (O), J5402AFN San Juan", "ar"), ["1308o", "j5402afn"]);
        assert_eq!(nums("José Martí 946, Comuna 7, Ciudad Autónoma de Buenos Aires", "ar"), ["946"]);
        // Mexico: a suffix after the number or the lot
        assert_eq!(nums("Calle Felipe Villanueva 24 BIS, 06220 Cuauhtémoc", "mx")[0], "24bis");
        assert_eq!(nums("Avenida Aztecas Mz 60 Lote 21 BIS, Coyoacán", "mx")[0], "mz60lote21bis");
        assert_eq!(nums("557 AVENIDA 65 BIS (NORTE), 77622 Cozumel", "mx"), ["557", "65", "77622"]);
        assert_eq!(nums("AV. 65 BIS 24 BIS, 77622 Cozumel", "mx"), ["65", "24bis", "77622"]);
        assert_eq!(nums("CALLE HISPANA MZA 2 LOTE 6, Ecatepec de Morelos", "mx")[0], "mz2lote6");
        assert_eq!(nums("CALLE DURAZNO MZ29 LOTE 14, Álvaro Obregón", "mx")[0], "mz29lote14");
        assert_eq!(nums("calle san francisco de asis mz 89 lote 2 a gustavo a. madero 07188", "mx")[0], "mz89lote2a");
        assert_eq!(nums("Avenida Lázaro Cárdenas MZ 99 C LOTE 24, Iztapalapa", "mx")[0], "mz99clote24");
        assert_eq!(nums("calle cobalto mz k lote 4 iztapalapa 09858", "mx")[0], "mzklote4");
        assert_eq!(nums("C. LAUREL LOTE 17 MZA 2, 56335 Chimalhuacán", "mx")[0], "lote17mz2");
        assert_eq!(nums("CERRADA LOTE 4 54, 54933 Tultitlán", "mx"), ["4", "54", "54933"]);
        assert_eq!(nums("CALLE NINGUNO LOTE 5 Y 6, Xochimilco", "mx")[0], "lote5");
        assert_eq!(nums("CALLE PASEO DE LA ROSA SN,L42, Tlalpan", "mx"), ["snl42"]);
        assert_eq!(
            ["MZA 2 LOTE 6", "MANZANA 5 LT 3", "MZ A LOTE 5", "LOTE 17 MZA 2"].map(mx_lot_key),
            ["mz2lote6", "mz5lote3", "mzalote5", "lote17mz2"]
        );
        // Chile and Colorado have streets between two numbers
        assert_eq!(nums("3479 10 1/2 Sur, Talca", "cl"), ["3479"]);
        assert_eq!(nums("20 1/2 SUR 88, TALCA, MAULE", "cl"), ["88"]);
        assert_eq!(nums("610 25 1/2 Rd, Grand Junction, CO", "us"), ["610"]);
        // Peru: a block, the house in it and its letter
        assert_eq!(nums("Los Siete Ensayos D-46B, 08002 San Sebastián", "pe")[0], "d46b");
        assert_eq!(nums("Calca Ñ-15, Wanchaq", "pe")[0], "ñ15");
        // Quito counts from its axes, with or without a space
        assert_eq!(nums("Eduardo Salazar Gomez N36-04, 170504 Quito", "ec")[0], crate::build::norm_num("N36-04"));
        assert_eq!(nums("Mallorca N 24-275, 170408 Quito", "ec")[0], crate::build::norm_num("N24-275"));
        assert_eq!(nums("Paraiso Oe5-551, 170120 Pomasqui", "ec")[0], crate::build::norm_num("Oe5-551"));
        assert_eq!(nums("Jirón Progreso F-12, 06002 Cajamarca", "pe")[0], crate::build::norm_num("F-12"));
        // a lot stands in for the number, but not next to one
        assert_eq!(nums("Goodrick street Lot 7, Corriverton", "gy"), ["lot7"]);
        assert_eq!(nums("Calle Colón 12 Local 3, Lima", "pe")[0], "12");
        for (q, cc, want) in [
            ("Avenida Río Coca E8 - 126, 170501 Quito", "ec", "e8126"),
            ("Versalles N17 -190, 170401 Quito", "ec", "n17190"),
            ("Madrid E12 203, 170525 Quito", "ec", "e12203"),
            ("Rodrigo Chávez González MZ: RR-1, 090507 Guayaquil", "ec", "mzrr1"),
            ("Via Alóag Latacunga lote001, 170350 Machachi", "ec", "lote001"),
            ("Carrera Caverres Bloque 01, 8051 Ciudad Guayana", "ve", "bloque01"),
            ("Avenida Aragua Galpón 183, 2104 Maracay", "ve", "galpón183"),
        ] {
            assert_eq!(nums(q, cc)[0], want, "{q}");
            assert!(is_text_house_number(want) || want.starts_with(|c: char| c.is_ascii_digit()), "{want}");
        }
        // the number of a street is part of its name
        assert_eq!(nums("Asentamiento E8 76, 04110 Majes", "pe"), ["e8", "76", "04110"]);
        assert_eq!(nums("Calle 1 casa 5-08, 5001 Zorca", "ve")[0], "1");
        assert_eq!(nums("Avenida Luis Tufiño Oe. 3-98, 170103 Quito", "ec")[0], "oe398");
        for q in [
            "C. 4-2 39, 2015 Guacara",
            "Calle 4-2 39, 2015 Guacara",
            "Calle S-1 39, 130214 Manta",
            "Calle Transversal Parcela 5-6 39, 2115 Turmero",
        ] {
            let cc = if q.contains("Manta") { "ec" } else { "ve" };
            assert_eq!(nums(q, cc)[0], "39", "{q}");
        }
        assert_eq!(nums("Calle Sucre 5-12, 3001 Barquisimeto", "ve")[0], "512");
        assert_eq!(nums("Carrera 5-12 3001 Barquisimeto", "ve")[0], "512");
    }
    #[test]
    fn extended_global_languages() {
        assert_eq!(words("Borgartun gt.", IS), vec!["borgartun", "gata"]);
        assert_eq!(words("Rr. Myslym Shyri", SQ), vec!["rruga", "myslym", "shyri"]);
        assert_eq!(words("Blv. Dëshmorët", SQ), vec!["bulevardi", "deshmoret"]);
        assert_eq!(words("ქ. რუსთაველის გამზ.", KA), vec!["ქუჩა", "რუსთაველის", "გამზირი"]);
        assert_eq!(words("Աբովյան փ.", HY), vec!["աբովյան", "փողոց"]);
        assert_eq!(words("خ. ولیعصر", FA), vec!["خيابان", "وليعصر"]);
        assert_eq!(words("ถ. สุขุมวิท", TH)[..2], ["ถน", "นน"]);
        assert_eq!(words("ซ. ทองหล่อ", TH)[..2], ["ซอ", "อย"]);
        assert_eq!(words("Brgy. San Antonio", TL), vec!["barangay", "san", "antonio"]);
        assert_eq!(words("Diag. 74 Transv. 12 Mz. 5", ES), vec!["diagonal", "74", "transversal", "12", "manzana", "5"]);
        assert_eq!(country_langs("ph"), EN | TL);
        assert_eq!(country_langs("ir"), FA);
        assert_eq!(country_langs("is"), IS);
        assert_eq!(country_langs("al"), SQ);
        assert_eq!(country_langs("ge"), KA);
        assert_eq!(country_langs("am"), HY);
        assert_eq!(country_langs("th"), TH);
        assert_eq!(country_langs("kr"), KO);
    }

    #[test]
    fn african_labels_and_numbers_before_the_town() {
        for (query, number) in [
            ("Plot 16 Okodi Road, Soroti", "plot16"),
            ("Lugard Road Plot 5, Fort Portal", "plot5"),
            ("Via Luanda Sul, Loja 104, Talatona", "loja104"),
            ("rua 49 e72 luanda", "e72"),
            ("kuanza f30 luanda", "f30"),
            ("Villa 12 Rue de Thiong, Dakar", "villa12"),
            ("Bâtiment 12 Rue de Thiong, Dakar", "bâtiment12"),
            ("Batiment 12 Rue de Thiong, Dakar", "batiment12"),
        ] {
            let nums: Vec<_> = parse_for(query, PostcodeMode::Africa).nums.into_iter().map(|n| n.0).collect();
            assert!(nums.iter().any(|n| n == number), "{query}: {nums:?}");
        }
        assert!(is_house_number_in("bâtiment12", "sn"));
        assert!(is_house_number_in("batiment12", "sn"));
        for name in [
            "Class Room Block 1, Dar es Salaam",
            "Makeni Villa 184/16, Lusaka",
            "KN 5 Road, Kigali",
            "KG 9 Ave Kigali",
            "Hann Maristes HB-242 A22",
        ] {
            let nums: Vec<_> = parse_for(name, PostcodeMode::Africa).nums.into_iter().map(|n| n.0).collect();
            assert!(!nums.iter().any(|n| ["block1", "villa18416", "kn5", "kg9", "hb242"].contains(&n.as_str())), "{name}: {nums:?}");
        }
    }

    #[test]
    fn african_house_numbers_streets_and_postcodes() {
        let parsed = |q: &str, mode| {
            let p = parse_for(q, mode);
            (p.text, p.nums.into_iter().map(|n| n.0).collect::<Vec<_>>().join(" "))
        };
        let africa = |q: &str| parsed(q, PostcodeMode::Africa);
        let is = |text: &str, nums: &str| (text.to_string(), nums.to_string());
        assert_eq!(africa("J132 Chitungwiza Road, Chitungwiza"), is("Chitungwiza Road Chitungwiza", "j132"));
        assert_eq!(africa("SD22B Road 5, Galadimawa").1, "sd22b 5");
        assert_eq!(africa("MKS/KSN/2012 Kisiwani, 33385 Dar es Salaam"), is("Kisiwani Dar es Salaam", "mksksn2012 33385"));
        assert_eq!(africa("MNY/BWN 371 Bwawani, Dar es Salaam"), is("Bwawani Dar es Salaam", "mnybwn371"));
        assert_eq!(africa("B-H-S-52 PTP Refugee Camp Road, Zwedru").1, "bhs52");
        assert_eq!(africa("Rua Direita, A12, Luanda"), is("Rua Direita Luanda", "a12"));
        assert_eq!(africa("181 Rue 12.275, Cotonou"), is("Rue 12.275 Cotonou", "181"));
        assert_eq!(africa("Rue 10.73 9, Bobo-Dioulasso"), is("Rue 10.73 Bobo-Dioulasso", "9"));
        assert_eq!(africa("1.069 402, Yaoundé"), is("1.069 Yaoundé", "402"));
        assert_eq!(africa("12 Capybara Street, Accra GD-110-6313"), is("Capybara Street Accra", "12 gd1106313"));
        // roads and quarters named by a code stay in the text
        for q in ["A1 Nairobi", "Road M4, Lusaka", "A1 Road, Gaborone", "Route N1, Dakar", "Area25 Lilongwe", "Covid-19 Centre"] {
            assert_eq!(africa(q).1, "", "{q}");
        }
        assert_eq!(africa("Mphunzi Rock Art Site no.5").1, "5");
        assert!(is_house_number_in("mksksn2012", "tz") && is_house_number_in("e4913", "gh"));
        assert!(!is_house_number_in("ga2162036", "gh") && !is_house_number_in("mlh9064", "mt") && !is_house_number_in("ec3r7lp", "gb"));
        // elsewhere nothing changes
        assert_eq!(parsed("MKS/KSN/2012 Kisiwani", PostcodeMode::Default).1, "");
        assert_eq!(PostcodeMode::from_cc("za"), PostcodeMode::Default);
    }

    #[test]
    fn nl_live_prefix_preserves_maastr() {
        assert_eq!(words_query("Maastr", NL, true), vec!["maastr"]);
        assert_eq!(words_query("Kalverstr. 10", NL, false), vec!["kalverstraat", "10"]);
        assert_eq!(short_abbr_expansion("kalverstr", NL).as_deref(), Some("kalverstraat"));
    }

    #[test]
    fn ukrainian_resolution_55_transliteration() {
        assert_eq!(translit_uk("городоцька").as_deref(), Some("horodotska"));
        assert_eq!(translit_uk("личаківська").as_deref(), Some("lychakivska"));
        assert_eq!(translit_uk("гоголівська").as_deref(), Some("hoholivska"));
        assert_eq!(translit_uk("згурівка").as_deref(), Some("zghurivka"));
        assert_eq!(translit_uk("київ").as_deref(), Some("kyiv"));
        assert_eq!(translit_uk("євгена").as_deref(), Some("yevhena"));
        assert_eq!(translit_uk("запоріжжя").as_deref(), Some("zaporizhzhia"));
        assert_eq!(translit_uk("kyiv"), None);
        assert_eq!(uk_latin_to_translit("horodotska", UK).as_deref(), Some("gorodotska"));
        assert_eq!(uk_latin_to_translit("lychakivska", UK).as_deref(), Some("lichakivska"));
        assert_eq!(uk_latin_to_translit("hoholivska", UK).as_deref(), Some("gogolivska"));
        assert_eq!(uk_latin_to_translit("zghurivka", UK).as_deref(), Some("zgurivka"));
        assert_eq!(uk_latin_to_translit("kyiv", UK).as_deref(), Some("kiiv"));
        assert_eq!(uk_latin_to_translit("zaporizhzhia", UK).as_deref(), Some("zaporizhzhya"));
        assert_eq!(uk_latin_to_translit("shevchenka", UK), None);
        assert_eq!(uk_latin_to_translit("horodotska", EN), None);
    }

    #[test]
    fn trailing_country_qualifier_safety() {
        // Unambiguous full names & ISO codes
        assert_eq!(trailing_country_qualifier("Berlin, Germany"), Some(("Berlin", "de", true)));
        assert_eq!(trailing_country_qualifier("Zuidhrn, The Netherlands"), Some(("Zuidhrn", "nl", true)));
        assert_eq!(trailing_country_qualifier("Maminigui, Ivory Coast"), Some(("Maminigui", "ci", true)));
        assert_eq!(trailing_country_qualifier("London, UK"), Some(("London", "gb", true)));
        assert_eq!(trailing_country_qualifier("Reykjavik, Iceland"), Some(("Reykjavik", "is", true)));
        assert_eq!(trailing_country_qualifier("Skopje, North Macedonia"), Some(("Skopje", "mk", true)));
        // Ambiguous names colliding with states or notable foreign cities must never be unambiguous
        for (q, cc) in [
            ("Atlanta, Georgia", "ge"),
            ("123 Main St, Lebanon", "lb"),
            ("Diez de Octubre, Cuba", "cu"),
            ("Rua X, Montenegro", "me"),
            ("Main St, Macedonia", "mk"),
            ("Huntington Dr, San Marino", "sm"),
            ("Carrera 14, Armenia", "am"),
            ("Calle 1, Liberia", "lr"),
        ] {
            assert_eq!(trailing_country_qualifier(q).map(|(_, c, u)| (c, u)), Some((cc, false)), "{q}");
        }
        // Generic English word "Island" must never route to Iceland
        assert_eq!(trailing_country_qualifier("Manhattan, Island"), None);
        assert_eq!(trailing_country_qualifier("Staten, Island"), None);
        // Bare country names or empty prefixes stay untouched
        assert_eq!(trailing_country_qualifier("Germany"), None);
        assert_eq!(trailing_country_qualifier(", Germany"), None);
    }
}
