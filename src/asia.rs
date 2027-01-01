//! How addresses are written in Asia: joined without spaces and largest part first in China, Japan and Taiwan
//! (`臺北市松山區惠民街10號`), with streets that are named by numbers (`Jalan 13/39`, `Street 163`, `شارع 7`) and with
//! house numbers that begin with a letter or a label (`C10/21`, `House-39`) further south and west.

use std::borrow::Cow;

/// The ASCII digit of a decimal digit of the scripts of Asia (`۵`, `৫`, `५`, `๕`, `၅`, `៥`), other characters as they are.
pub fn ascii_digit(c: char) -> char {
    const ZEROS: [u32; 17] = [
        0x0660, 0x06F0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x17E0,
        0x1810,
    ];
    if (c as u32) < 0x0660 || c as u32 > 0x1819 {
        return c;
    }
    ZEROS.iter().find_map(|z| char::from_digit((c as u32).checked_sub(*z)?, 10)).unwrap_or(c)
}

fn is_han(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x3040..=0x30FF)
}

/// The last character of the name of a province, city, district, town or village.
fn ends_area(c: char) -> bool {
    matches!(c, '省' | '市' | '縣' | '县' | '県' | '區' | '区' | '鄉' | '乡' | '鎮' | '镇' | '郡' | '町' | '村' | '里' | '府' | '都' | '道')
}

/// The words of a joined address, apart: `臺北市松山區惠民街` as `臺北市 松山區 惠民街`. A joined text is searched by its
/// pairs of characters, and the pair across two names (`市松`) is in no name. A cut inside a name (`武蔵村山市`) only
/// takes one pair of it away.
fn push_areas(out: &mut String, t: &str) {
    let cs: Vec<char> = t.chars().collect();
    let mut start = 0;
    for i in 0..cs.len() {
        out.push(cs[i]);
        let (len, left) = (i + 1 - start, cs.len() - i - 1);
        // (都, 府 and 道 end only the name of a prefecture, which comes first)
        let area = ends_area(cs[i]) && (!matches!(cs[i], '府' | '都' | '道') || (start == 0 && len == 3));
        let prefecture = start == 0 && len >= 3 && matches!(cs[i], '府' | '都' | '道' | '県');
        // ("柏市柏", but "岩村田" and "原町田" are one name)
        let least = if matches!(cs[i], '市' | '区') { 1 } else { 2 };
        if area && len >= 2 && left >= least && (prefecture || !ends_area(cs[i + 1])) && is_han(cs[i + 1]) {
            out.push(' ');
            start = i + 1;
        }
    }
}

/// Where the house number of a joined address begins and ends (bytes), and where the floor after it ends: `10號`,
/// `49之2號`, `10號四樓`, `568号`, `27号楼`.
fn han_number(t: &str) -> Option<(usize, usize)> {
    let cs: Vec<(usize, char)> = t.char_indices().collect();
    let at = |i: usize| cs.get(i).map_or(t.len(), |c| c.0);
    let last = |marks: &[char]| cs.iter().rposition(|c| marks.contains(&c.1)).filter(|&i| i > 0 && cs[i - 1].1.is_ascii_alphanumeric());
    let mark = last(&['號', '号']).or_else(|| last(&['幢', '栋']))?;
    let mut from = mark;
    while from > 0 && (cs[from - 1].1.is_ascii_alphanumeric() || (from < mark && matches!(cs[from - 1].1, '-' | '之' | '/'))) {
        from -= 1;
    }
    let digit = (from..mark).find(|&i| cs[i].1.is_ascii_digit())?;
    // ("A25号" is a number, the end of a Latin name before it is not)
    if digit - from > 2 {
        from = digit;
    }
    // ("国道266号" is a road, "梓东大道24号" a house, and what follows a house number is a floor or a room)
    let rest: String = cs[mark + 1..].iter().map(|c| c.1).collect();
    let part = rest.strip_prefix('之').unwrap_or(&rest);
    let whole = !part.is_empty() && part.len() <= 4 && part.bytes().all(|b| b.is_ascii_digit());
    let building = rest.starts_with(['楼', '院', '栋', '幢']);
    let after = rest.trim_start_matches(['楼', '院', '栋', '幢']);
    let room =
        after.is_empty() || after.chars().any(|c| c.is_ascii_digit() || matches!(c, '樓' | '楼' | '室' | '層' | '层' | '座' | '单' | '單'));
    let before = |n: usize| from.checked_sub(n).map(|i| cs[i].1);
    let road = match before(1) {
        Some('线' | '線' | '国') => true,
        Some('道') => matches!(before(2), Some('国' | '國' | '省' | '县' | '県' | '縣' | '府' | '都')),
        _ => false,
    };
    // ("1号133" and "49號之2" are numbers with a part, not a house and its room)
    let to = if whole { t.len() } else { at(mark + 1 + building as usize) };
    (room && !road).then(|| (at(from), to))
}

/// The house numbers among the words of a query of China, Japan or Taiwan that `split_joined` has set apart.
pub fn han_roles(segs: &[Vec<&str>]) -> Vec<Vec<Role>> {
    let mut found = false;
    segs.iter()
        .map(|seg| {
            let mut after_name = false;
            seg.iter()
                .map(|t| {
                    let b = t.trim_end_matches(['號', '号', '院', '楼', '幢', '栋']);
                    let marked = b.len() < t.len() || b.contains(['號', '号']);
                    let letters = b.bytes().take_while(u8::is_ascii_alphabetic).count();
                    let chars = b.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | '之' | '號' | '号'));
                    let number = has_digit(b) && chars && letters <= 2 && b.len() <= 16 && (marked || (after_name && letters > 0));
                    after_name = t.chars().any(is_han);
                    if !number || found {
                        return Role::Any;
                    }
                    found = true;
                    Role::Number(crate::build::norm_num(t), t.bytes().take_while(u8::is_ascii_digit).count())
                })
                .collect()
        })
        .collect()
}

/// A floor or a room on its own: `四樓`, `6樓之3`, `301室`.
fn is_floor(t: &str) -> bool {
    let n = t.chars().take_while(|c| c.is_ascii_digit() || "一二三四五六七八九十".contains(*c)).count();
    n > 0 && t.chars().nth(n).is_some_and(|c| matches!(c, '樓' | '楼' | '室' | '層' | '层'))
}

/// A query of China, Japan or Taiwan with its parts apart.
pub fn split_joined(q: &str) -> Cow<'_, str> {
    if !q.chars().any(is_han) {
        return Cow::Borrowed(q);
    }
    let mut out = String::with_capacity(q.len() + 16);
    let mut numbered = false;
    for (i, piece) in q.split_inclusive(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '，' | '、')).enumerate() {
        let t = piece.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '，' | '、'));
        let end = &piece[t.len()..];
        if !t.chars().any(is_han) || (i > 0 && !numbered && t.chars().count() < 5 && han_number(t).is_none()) {
            out.push_str(t);
        } else if numbered && is_floor(t) {
            // (the map knows no floors)
        } else if let Some((from, to)) = han_number(t) {
            push_areas(&mut out, &t[..from]);
            if from > 0 {
                out.push(' ');
            }
            out.push_str(&t[from..to]);
            numbered = true;
        } else {
            let run = t.bytes().rev().take_while(|b| b.is_ascii_alphanumeric() || *b == b'-').count();
            let letters = t.as_bytes()[t.len() - run..].iter().take_while(|b| b.is_ascii_alphabetic()).count();
            // ("拥军路F28A", but not the letters of a Latin name)
            let lettered = run < t.len() && (1..=2).contains(&letters) && has_digit(&t[t.len() - run..]);
            let digits = if lettered { run } else { t.bytes().rev().take_while(|b| b.is_ascii_digit() || *b == b'-').count() };
            let text = &t[..t.len() - digits];
            if digits > 0 || text.chars().count() >= 7 {
                push_areas(&mut out, text);
            } else {
                out.push_str(text);
            }
            if lettered {
                out.push(' ');
            }
            out.push_str(&t[t.len() - digits..]);
        }
        out.push_str(if end.contains(['，', '、']) { ", " } else { end });
    }
    Cow::Owned(out)
}

/// Thai addresses in villages write "ม. 18" for "หมู่ 18". Names are searched by pairs of characters, so the one letter
/// is written out.
pub fn write_out_moo(q: &str) -> Cow<'_, str> {
    let moo = |i: usize| {
        let after = q[i..].trim_start_matches(['ม', '.']).trim_start();
        after.starts_with(|c: char| c.is_ascii_digit()) && q[..i].chars().next_back().is_none_or(|c| !c.is_alphabetic())
    };
    match q.match_indices("ม.").map(|m| m.0).find(|&i| moo(i)) {
        Some(i) => Cow::Owned(format!("{}หมู่ {}", &q[..i], q[i + "ม.".len()..].trim_start())),
        None => Cow::Borrowed(q),
    }
}

/// What a token of an address is.
#[derive(Clone, Debug, PartialEq)]
pub enum Role {
    /// read by the rules of every country
    Any,
    /// a part of a name, a number too
    Text,
    /// the house number, normalised, and how many digits lead
    Number(String, usize),
    Skip,
}

pub(crate) fn clean(t: &str) -> &str {
    t.trim_matches(|c: char| !c.is_alphanumeric())
}

pub(crate) fn has_digit(t: &str) -> bool {
    t.bytes().any(|b| b.is_ascii_digit())
}

/// `House`, `No.`, `Plot` before a number.
pub(crate) fn is_label(t: &str) -> bool {
    const LABELS: &[&str] = &[
        "no",
        "h.no",
        "hno",
        "nr",
        "house",
        "plot",
        "lot",
        "villa",
        "shop",
        "room",
        "bldg",
        "building",
        "casa",
        "local",
        "lote",
        "منزل",
        "بنايه",
        "بناية",
        "مبنى",
        "پلاک",
        "số",
    ];
    let t = clean(t).to_lowercase();
    LABELS.contains(&t.as_str())
}

/// `12`, `12a`, `13/39`, `21-B`, but not `3rd`, `5-tor` or `1-ին`, which are parts of a name.
pub(crate) fn is_number(t: &str) -> bool {
    let t = clean(t);
    // (Cambodia: "52Eo", "16AE0", "6EEo" are a house and its floor)
    let tail = t.trim_start_matches(|c: char| c.is_ascii_digit());
    let khmer = (2..=4).contains(&tail.len())
        && tail.len() < t.len()
        && tail
            .bytes()
            .enumerate()
            .all(|(i, b)| matches!(b.to_ascii_lowercase(), b'a'..=b'e') || (i > 0 && matches!(b.to_ascii_lowercase(), b'o' | b'0' | b'z')));
    if khmer {
        return true;
    }
    let mut run = 0;
    let short = t.chars().all(|c| {
        run = if c.is_alphabetic() { run + 1 } else { 0 };
        run <= 1 && (c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | '.' | '&' | '+'))
    });
    t.starts_with(|c: char| c.is_ascii_digit()) && short && t.len() <= 16
}

/// `C10/21`, `R735`, `B-71`, `XI/547`, `House-39`.
pub(crate) fn is_lettered(t: &str) -> bool {
    let t = clean(t);
    let letters = t.bytes().take_while(u8::is_ascii_alphabetic).count();
    let rest = &t[letters..];
    let sep = rest.trim_start_matches(['-', '/', '.', '#']);
    t.is_ascii()
        && t.len() <= 16
        && ((1..=3).contains(&letters) || (letters > 0 && sep.len() < rest.len() && (letters <= 4 || is_label(&t[..letters]))))
        && has_digit(rest)
        && rest.bytes().filter(u8::is_ascii_alphabetic).count() <= 3
}

/// Digits enough for a postcode: `54570`, `71797-57316`.
pub(crate) fn is_postcode(t: &str) -> bool {
    let t = clean(t);
    t.len() >= 5 && t.bytes().all(|b| b.is_ascii_digit() || b == b'-') && t.bytes().take_while(u8::is_ascii_digit).count() >= 5
}

pub(crate) fn number(t: &str) -> Role {
    let t = clean(t);
    Role::Number(crate::build::norm_num(t), t.bytes().take_while(u8::is_ascii_digit).count())
}

/// The roles of the tokens of an address, segment by segment (`segs` are the parts between commas).
pub fn roles(segs: &[Vec<&str>]) -> Vec<Vec<Role>> {
    let mut out: Vec<Vec<Role>> = segs.iter().map(|s| vec![Role::Any; s.len()]).collect();
    let numbered = |t: &&str| has_digit(t) && !is_postcode(t);
    let Some(si) = segs.iter().position(|s| s.iter().any(numbered)) else { return out };
    let s = &segs[si];
    let words = |from: usize| s[from.min(s.len())..].iter().any(|t| clean(t).chars().any(char::is_alphabetic) && !is_number(t));
    let house = |t: &str| (is_number(t) || is_lettered(t)) && !is_postcode(t);
    let label = (s.len() > 1 && is_label(s[0]) && house(s[1])) as usize;
    let first = &s[label..];

    // "<number> <street>": every other number up to the comma belongs to the street
    let mut street = 0;
    if first.len() >= 2 && house(first[0]) && (words(label + 1) || (first.len() == 2 && segs.len() > si + 1 && has_digit(first[1]))) {
        if label == 1 {
            out[si][0] = Role::Skip;
        }
        street = label + 1;
        let two = first.len() >= 3
            && words(label + 2)
            && ((is_lettered(first[0]) && is_lettered(first[1]))
                || (!is_lettered(first[0]) && first[1].contains('/') && !clean(first[0]).ends_with(|c: char| c.is_ascii_digit())));
        if two {
            out[si][label] = number(&format!("{}{}", clean(first[0]), clean(first[1])));
            out[si][label + 1] = Role::Skip;
            street += 1;
        } else if first.len() < 3 || clean(first[1]).chars().count() > 1 {
            // (the letter of "12 A Main Road" is read by the rules of every country)
            out[si][label] = number(first[0]);
        }
    } else if first.len() >= 3
        && clean(first[0]).len() == 1
        && first[0].is_ascii()
        && is_number(first[1])
        && words(label + 2)
        && !has_digit(first[0])
    {
        // "D 5 North Nazimabad Block B"
        out[si][label] = number(&format!("{}{}", clean(first[0]), clean(first[1])));
        out[si][label + 1] = Role::Skip;
        street = label + 2;
    }
    if street > 0 {
        for i in street..s.len() {
            let t = clean(s[i]);
            // (the last number may be a postcode of three or four digits, when the town stands in the same segment)
            let last = segs.len() == si + 1
                && i + 1 == s.len()
                && (si > 0 || i > street + 1)
                && t.len() >= 3
                && t.bytes().all(|b| b.is_ascii_digit());
            let unit = i > 0 && crate::text::is_unit_label(clean(s[i - 1]));
            if has_digit(t) && !is_postcode(t) && !last && !unit {
                out[si][i] = Role::Text;
            }
        }
        return out;
    }

    // "<street>, <number>, <town>"
    if let Some(n) = segs.get(si + 1).filter(|n| !n.is_empty()) {
        let label = (n.len() > 1 && is_label(n[0])) as usize;
        if house(n[label]) && !(n.len() > label + 1 && is_label(n[label + 1])) {
            for (r, t) in out[si].iter_mut().zip(s) {
                if has_digit(t) {
                    *r = Role::Text;
                }
            }
            if label == 1 {
                out[si + 1][0] = Role::Skip;
            }
            out[si + 1][label] = number(n[label]);
            return out;
        }
    }

    // "<street>, B-33, <town>"
    if si > 0 && s.len() == 1 && is_lettered(s[0]) && !is_postcode(s[0]) {
        out[si][0] = number(s[0]);
        return out;
    }

    // "<street> no. H5 <town>"
    if let Some(i) = (1..s.len() - 1).find(|&i| is_label(s[i]) && is_lettered(s[i + 1]) && !is_postcode(s[i + 1])) {
        out[si][i] = Role::Skip;
        out[si][i + 1] = number(s[i + 1]);
        return out;
    }

    // "<street> <number>", where the street has a number too, and "<street> No. C10"
    let last = s.len() - 1;
    if last >= 2 && words(0) && house(s[last]) {
        let named = is_label(s[last - 1]);
        if named && is_lettered(s[last]) {
            out[si][last - 1] = Role::Skip;
            out[si][last] = number(s[last]);
        } else if last >= 3 && is_label(s[last - 2]) && s[last - 1].is_ascii() && clean(s[last - 1]).len() <= 4 && !named {
            // "Dayana Blok DC No. DC 58"
            out[si][last - 2] = Role::Skip;
            out[si][last - 1] = number(&format!("{}{}", clean(s[last - 1]), clean(s[last])));
            out[si][last] = Role::Skip;
        }
        if (named || is_number(s[last])) && s[..last].iter().any(|t| has_digit(t)) {
            for i in 0..last {
                if has_digit(s[i]) && !is_postcode(s[i]) {
                    out[si][i] = Role::Text;
                }
            }
        }
    }
    out
}

/// The roles when the numbers of the first part that has some are those of a name: "Jalan 18/2, Petaling Jaya",
/// "Mentiri, Simpang 186-13". A bare number of four digits or more may be a postcode.
pub fn name_roles(segs: &[Vec<&str>]) -> Vec<Vec<Role>> {
    let mut out: Vec<Vec<Role>> = segs.iter().map(|s| vec![Role::Any; s.len()]).collect();
    let bare = |t: &str| t.len() >= 4 && t.bytes().all(|b| b.is_ascii_digit());
    let of_name = |t: &str| has_digit(t) && !is_postcode(t) && !bare(clean(t));
    if let Some((s, r)) = segs.iter().zip(&mut out).find(|(s, _)| s.iter().any(|t| of_name(t))) {
        for (_, r) in s.iter().zip(r).filter(|(t, _)| of_name(t)) {
            *r = Role::Text;
        }
    }
    out
}

/// The short form of a Japanese address with its first number written as what it is: `浜脇2-1-13` is block 1, house 13 in
/// the second chome of 浜脇, so `浜脇2丁目1-13`. Also returns the numbers as typed (`2-1-13`). Expects `q` with its numbers
/// normalized.
pub fn with_chome(q: &str) -> Option<(String, &str)> {
    let mut before = ' ';
    for (i, c) in q.char_indices() {
        if c.is_ascii_digit() && is_han(before) && !matches!(before, '目' | '条' | '番' | '号' | '線' | '第') {
            let run = &q[i..];
            let run = &run[..run.find(|c: char| !c.is_ascii_digit() && c != '-').unwrap_or(run.len())];
            if let Some((chome, rest)) = run.split_once('-') {
                if chome.len() <= 2 && !chome.starts_with('0') && rest.starts_with(|c: char| c.is_ascii_digit()) {
                    let name = q[..i].trim_end();
                    return Some((format!("{name}{chome}丁目{}", &q[i + chome.len() + 1..]), run));
                }
            }
        }
        if !c.is_whitespace() {
            before = c;
        }
    }
    None
}

const PREFECTURES: [&str; 47] = [
    "北海道",
    "青森県",
    "岩手県",
    "宮城県",
    "秋田県",
    "山形県",
    "福島県",
    "茨城県",
    "栃木県",
    "群馬県",
    "埼玉県",
    "千葉県",
    "東京都",
    "神奈川県",
    "新潟県",
    "富山県",
    "石川県",
    "福井県",
    "山梨県",
    "長野県",
    "岐阜県",
    "静岡県",
    "愛知県",
    "三重県",
    "滋賀県",
    "京都府",
    "大阪府",
    "兵庫県",
    "奈良県",
    "和歌山県",
    "鳥取県",
    "島根県",
    "岡山県",
    "広島県",
    "山口県",
    "徳島県",
    "香川県",
    "愛媛県",
    "高知県",
    "福岡県",
    "佐賀県",
    "長崎県",
    "熊本県",
    "大分県",
    "宮崎県",
    "鹿児島県",
    "沖縄県",
];

/// A Japanese address without the prefecture that it begins with.
pub fn without_prefecture(q: &str) -> Option<&str> {
    let q = q.trim_start();
    PREFECTURES.iter().find_map(|p| q.strip_prefix(p)).map(str::trim_start).filter(|rest| !rest.is_empty())
}

/// A house number of the map that does not begin with a digit of ours, without its label: `No. 153`, `৫৭`, `Building 27`.
pub fn number_key(n: &str) -> String {
    let n = n.trim();
    let n = match n.split_once([' ', '.', '-', ':', '#']) {
        Some((l, r)) if is_label(l) => r,
        _ => n,
    };
    crate::build::norm_num(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(q: &str) -> (Vec<String>, String) {
        let p = crate::text::parse_for(q, crate::text::PostcodeMode::Asia);
        (p.nums.into_iter().map(|n| n.0).collect(), p.text)
    }

    #[test]
    fn short_japanese_numbers() {
        assert_eq!(with_chome("別府市浜脇2-1-13"), Some(("別府市浜脇2丁目1-13".into(), "2-1-13")));
        assert_eq!(with_chome("東京都 渋谷区 神宮前 1-6-10 101号室"), Some(("東京都 渋谷区 神宮前1丁目6-10 101号室".into(), "1-6-10")));
        assert_eq!(with_chome("〒874-0947 浜脇2-1"), Some(("〒874-0947 浜脇2丁目1".into(), "2-1")));
        // the chome is there already, a postcode, a block of four digits, one number
        for q in ["浜脇2丁目1-13", "874-0947 別府市", "天王町1002-3", "竹迫町1901", "Jingumae 1-6-10"] {
            assert_eq!(with_chome(q), None, "{q}");
        }
        assert_eq!(without_prefecture("島根県 浜田市竹迫町1901"), Some("浜田市竹迫町1901"));
        assert_eq!(without_prefecture("浜田市竹迫町1901"), None);
        assert_eq!(without_prefecture("島根県"), None);
    }

    #[test]
    fn writes_out_the_thai_village_number() {
        assert_eq!(write_out_moo("113 ม. 18, บ้านทุ่งสว่าง 33210"), "113 หมู่ 18, บ้านทุ่งสว่าง 33210");
        assert_eq!(write_out_moo("224/7 ม.5 ซอย 3"), "224/7 หมู่ 5 ซอย 3");
        assert_eq!(write_out_moo("64/65 ม.บ้านศิลาทอง"), "64/65 ม.บ้านศิลาทอง");
    }

    #[test]
    fn numbers_of_joined_addresses() {
        for (q, num) in [
            ("惠州市东升三路1号133", ("1133", 1)),
            ("宿迁市鄱阳湖路36幢", ("36幢", 2)),
            ("东营市西六路B6号", ("b6", 0)),
            ("港口区拥军路F28A", ("f28a", 0)),
        ] {
            let p = crate::text::parse_for(q, crate::text::PostcodeMode::Han);
            assert_eq!(p.nums, vec![(num.0.to_string(), num.1)], "{q}");
        }
    }

    #[test]
    fn splits_joined_addresses() {
        for (q, want) in [
            ("臺北市松山區惠民街10號", "臺北市 松山區 惠民街 10號"),
            ("高雄市路竹區平海路33號四樓", "高雄市 路竹區 平海路 33號"),
            ("苗栗縣頭屋鄉北坑49之2號", "苗栗縣 頭屋鄉 北坑 49之2號"),
            ("浙江省宁波市新马路268弄7号", "浙江省 宁波市 新马路268弄 7号"),
            ("愛知県名古屋市熱田区古新町2丁目85", "愛知県 名古屋市 熱田区 古新町2丁目85"),
            ("四日市市諏訪町1-5", "四日市市 諏訪町1-5"),
            ("東京都府中市宮町1-2", "東京都 府中市 宮町1-2"),
            ("国道266号", "国道266号"),
            ("東京タワー", "東京タワー"),
            ("千葉県柏市柏1154", "千葉県 柏市 柏1154"),
            ("長野県佐久市岩村田2208-6", "長野県 佐久市 岩村田2208-6"),
            ("济南市梓东大道24号", "济南市 梓东大道 24号"),
            ("惠州市东升三路1号133", "惠州市 东升三路 1号133"),
            ("宿迁市鄱阳湖路36幢", "宿迁市 鄱阳湖路 36幢"),
            ("东营市西六路B6号", "东营市 西六路 B6号"),
            ("港口区拥军路F28A", "港口区 拥军路 F28A"),
        ] {
            assert_eq!(split_joined(q), want, "{q}");
        }
    }

    #[test]
    fn keeps_the_number_of_a_street() {
        for (q, nums, text) in [
            ("46 Jalan 13/39, 52000 Kuala Lumpur", vec!["46", "52000"], "Jalan 13/39 Kuala Lumpur"),
            ("46 jalan 13/39 kuala lumpur 52000", vec!["46", "52000"], "jalan 13/39 kuala lumpur"),
            ("شارع 7, 13, 03200 النسيم", vec!["13", "03200"], "شارع 7 النسيم"),
            ("նալբանդյան փողոց, 31 երևան 0001", vec!["31", "0001"], "նալբանդյան փողոց երևան"),
            ("کارمندی, B-33, میانکوه", vec!["b33"], "کارمندی میانکوه"),
            ("505-73, 9, بغداد 10064", vec!["9", "10064"], "505-73 بغداد"),
            ("21 611-1, بغداد", vec!["21"], "611-1 بغداد"),
            ("18 Uzumzor 1-ko'chasi, Namangan 160104", vec!["18", "160104"], "Uzumzor 1-ko'chasi Namangan"),
            ("1-ին փողոց, 31, 0817 Նոր Խարբերդ", vec!["31", "0817"], "1-ին փողոց Նոր Խարբերդ"),
        ] {
            assert_eq!(read(q), (nums.iter().map(|n| n.to_string()).collect(), text.to_string()), "{q}");
        }
    }

    #[test]
    fn reads_lettered_house_numbers() {
        for (q, num, text) in [
            ("R735 FB Area Block 9, Karachi", "r735", "FB Area Block 9 Karachi"),
            ("C10/21 Tenjo City Metropolis, Tenjo", "c1021", "Tenjo City Metropolis Tenjo"),
            ("D 5 North Nazimabad Block B, Karachi", "d5", "North Nazimabad Block B Karachi"),
            ("B7 L30 Kensington Avenue, General Trias", "b7l30", "Kensington Avenue General Trias"),
            ("4D 8/3 Nazimabad 4, Karachi", "4d83", "Nazimabad 4 Karachi"),
            ("House-39 Road 7, Dhaka", "house39", "Road 7 Dhaka"),
            ("6EEo Street 178, Phnom Penh", "6eeo", "Street 178 Phnom Penh"),
            ("Dayana Blok DC No. DC 58, Bandung", "dc58", "Dayana Blok DC Bandung"),
            ("Puri Delta No. BC/50, Cikuya", "bc50", "Puri Delta Cikuya"),
            ("sultan residence no. h5 cirebon", "h5", "sultan residence cirebon"),
            ("Villa 5 Baylasun Avenue, Rabigh", "5", "Baylasun Avenue Rabigh"),
            ("No. 153 Kannar Street, Yangon", "153", "Kannar Street Yangon"),
        ] {
            assert_eq!(read(q), (vec![num.to_string()], text.to_string()), "{q}");
        }
        assert_eq!(number_key("No. 153"), "153");
        assert_eq!(number_key("৫৭"), "57");
        assert_eq!(read("329 Way 1805"), (vec!["329".to_string()], "Way 1805".to_string()));
        assert_eq!(read("12 A Main Road, Karachi").0, vec!["12a"]);
        let p = crate::text::parse_for("65/126 Lake Road, Kandy", crate::text::PostcodeMode::Asia);
        assert_eq!(p.nums, vec![("65126".to_string(), 2)]);
        // a road by its number is a road
        assert_eq!(read("Street 102, Dekwaneh").1, "Street Dekwaneh");
    }
}
