//! One query against one shard.
//!
//! The query's words are each expanded to the dictionary words they may mean: the word itself, the words it
//! begins while it is still being typed, words one or two typos away, words that sound the same. The entries
//! those words name are gathered from the posting lists, each is checked against every word of the query and
//! scored.
//!
//! What keeps this fast, after flea's file search (github.com/thisisgm/flea): a word's letters are one 64-bit
//! mask, so a dictionary word missing more letters than the typos allowed is passed over without an edit
//! distance; the query's words are marked once by their dictionary numbers and an entry is then checked by its
//! word numbers alone, never by its text; entries are numbered by rank, so a word too common to gather in full
//! gives its most important entries first, and the entries around the map's centre cell by cell.
use crate::build::norm_num;
use crate::format::{Masks, Shard, ATYPE, NONE, PFX_MIN_WORDS};
use crate::memo::{Key, Memo};
use crate::scan;
use crate::stage::{self, Stage};
use crate::text;
use crate::world::{ent_atype, Filter};
use std::cell::RefCell;
use std::sync::Arc;

/// Words a query is read with at most (pairs of characters count one each: a Japanese address needs 16).
pub const MAX_WORDS: usize = 16;
/// A word whose entries (by name and by place) take more than this many bytes of posting lists is too common to
/// look at every one of them.
const CAP_BYTES: usize = 16_000;
/// When every word is common, another word's lists are walked up to this many bytes.
const COMMON_WALK: usize = 150_000;
/// Maximum `AdmMem` byte sum for which `Gather` will ever walk a word's `AdmWords` place list (`2 * COMMON_WALK`).
/// `build.rs` prunes oversized country/state words down to the smallest subset exceeding this threshold.
pub(crate) const ADM_WORDS_WALK_CAP: usize = 2 * COMMON_WALK;
/// How many entries of a common word are held as a set to meet another word's entries.
const SET_IDS: usize = 60_000;
/// A word's posting lists are walked in full to meet another word's places up to this many bytes.
const WALK_BYTES: usize = 400_000;
/// A place with at most this many bytes of entries is looked at whole.
const SMALL_PLACE: usize = 6_000;
/// How many entries a query looks at, at most: the most important ones, and those around the centre of the map.
const MAX_CANDIDATES: usize = 6_000;
/// How much a word counts that names the county, state or country an object or a street lies in (a town or a
/// part of a town: 0.7): "Kirchengasse 4, Bruck an der Leitha" is the street in the town, not in its county.
const FAR_ROLE: f32 = 0.4;
const MARKS: usize = 1 << 13;

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub q: String,
    pub lon: Option<f64>,
    pub lat: Option<f64>,
    pub limit: usize,
    /// west, south, east, north
    pub bbox: Option<[f64; 4]>,
    /// false: only the words as typed and what they begin
    pub typos: bool,
    /// the map's zoom (as Photon's `zoom`): how far the view around `lon`, `lat` reaches
    pub zoom: Option<f64>,
    /// optional Photon `osm_tag` / `layer` / `country` filter applied inside search scoring
    pub filter: Option<Arc<Filter>>,
    /// opt-in linear interpolation between bracketing house numbers when an exact number is unmapped
    pub interpolate: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub shard: u16,
    pub ent: u32,
    /// which of the street's house numbers, or NONE
    pub num: u32,
    /// interpolated numeric house number (0 when not interpolated)
    pub interp: u32,
    pub score: f32,
    pub x: i32,
    pub y: i32,
}

impl Hit {
    /// True when this hit represents a house number on a street (exact or interpolated).
    #[inline]
    pub fn is_street_house(&self) -> bool {
        self.num != NONE || self.interp != 0
    }
}

/// Internal per-hit scoring metadata carried within `search.rs` so `search_shard`'s stored-number pass
/// preserves `run()`'s eligibility, typo damping, exactness, and postcode-conflict invariants without
/// altering `pub struct Hit`.
const HF_ALLOW_STORED: u8 = 1 << 0;
const HF_TYPO_DAMP: u8 = 1 << 1;
const HF_EXACT_HOUSE: u8 = 1 << 2;
const HF_PC_MISMATCH: u8 = 1 << 3;

#[derive(Clone, Copy)]
struct RankedHit {
    hit: Hit,
    flags: u8,
}

// the dictionary words of this query, by word number: how well each query word means it
struct Marks {
    key: Vec<u32>,
    /// 16-bit epoch stamps (16 KB total, fits in L1 cache; misses never touch `key`)
    stamp: Vec<u16>,
    /// active query-word bitmask per slot (16 KB; skips scanning inactive words in `row`)
    mask: Vec<u16>,
    /// 2048-bit L1-resident bit-filter: rejects >95% of non-matching candidate tokens in ~1 ns
    bloom: [u64; 32],
    row: Vec<[f32; MAX_WORDS]>,
    epoch: u16,
    used: usize,
}
impl Marks {
    fn new() -> Marks {
        Marks {
            key: vec![0; MARKS],
            stamp: vec![0; MARKS],
            mask: vec![0; MARKS],
            bloom: [0; 32],
            row: vec![[0.0; MAX_WORDS]; MARKS],
            epoch: 0,
            used: 0,
        }
    }
    fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.stamp.fill(0);
            self.epoch = 1;
        }
        self.bloom = [0; 32];
        self.used = 0;
    }
    #[inline(always)]
    fn slot(&self, id: u32, h: u32) -> (usize, bool) {
        let mut i = (h >> 19) as usize & (MARKS - 1);
        let ep = self.epoch;
        loop {
            if self.stamp[i] != ep {
                return (i, false);
            }
            if self.key[i] == id {
                return (i, true);
            }
            i = (i + 1) & (MARKS - 1);
        }
    }
    fn add(&mut self, id: u32, word: usize, score: f32) -> bool {
        let h = id.wrapping_mul(0x9E37_79B1);
        let (i, found) = self.slot(id, h);
        if !found {
            if self.used >= MARKS / 2 {
                return false;
            }
            self.used += 1;
            self.stamp[i] = self.epoch;
            self.key[i] = id;
            self.mask[i] = 0;
            let b = (h >> 21) as usize & 2047;
            self.bloom[b >> 6] |= 1u64 << (b & 63);
            self.row[i] = [0.0; MAX_WORDS];
        }
        if score > 0.0 {
            self.mask[i] |= 1u16 << word;
            let r = &mut self.row[i][word];
            *r = r.max(score);
        }
        true
    }
    #[inline(always)]
    fn get(&self, id: u32) -> Option<(u16, &[f32; MAX_WORDS])> {
        let h = id.wrapping_mul(0x9E37_79B1);
        let b = (h >> 21) as usize & 2047;
        if (self.bloom[b >> 6] & (1u64 << (b & 63))) == 0 {
            return None;
        }
        let (i, found) = self.slot(id, h);
        found.then(|| (self.mask[i], &self.row[i]))
    }
}
// a set of entry numbers, emptied by raising a counter
struct IdSet {
    key: Vec<u32>,
    /// 16-bit epoch stamps (256 KB vs 512 KB u32; 32 stamps per cache line, misses never touch `key`)
    stamp: Vec<u16>,
    epoch: u16,
    used: usize,
}
const SET: usize = 1 << 17;
const SET_MAX: usize = SET - SET / 4;
impl IdSet {
    fn new() -> IdSet {
        IdSet { key: vec![0; SET], stamp: vec![0; SET], epoch: 0, used: 0 }
    }
    fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.stamp.fill(0);
            self.epoch = 1;
        }
        self.used = 0;
    }
    #[inline(always)]
    fn slot(&self, id: u32) -> (usize, bool) {
        let mut i = (id.wrapping_mul(0x9E37_79B1) >> 15) as usize & (SET - 1);
        let ep = self.epoch;
        loop {
            if self.stamp[i] != ep {
                return (i, false);
            }
            if self.key[i] == id {
                return (i, true);
            }
            i = (i + 1) & (SET - 1);
        }
    }
    #[inline]
    fn add(&mut self, id: u32) {
        if self.used >= SET_MAX {
            return;
        }
        let (i, found) = self.slot(id);
        if !found {
            self.stamp[i] = self.epoch;
            self.key[i] = id;
            self.used += 1;
        }
    }
    #[inline(always)]
    fn has(&self, id: u32) -> bool {
        self.slot(id).1
    }
}
const ADM_CACHE: usize = 512;
#[derive(Clone, Copy)]
struct AdmMeta {
    stamp: u16,
    nb_mask: u16,
    fb_mask: u16,
    near_exact: u16,
    all_exact: u16,
    /// Query-word mask (`& !last_bit`) of an `adm.near`/`adm.far` token that also prefix-matches `last_bit`:
    /// applied at score time only when the entry's own name already satisfied those earlier query word(s)
    /// (e.g. `"Berlin, Ber"`), preventing single-field double-counting (`"800 Pasaje P"`).
    nb_dup_mask: u16,
    fb_dup_mask: u16,
    /// 1 when the query has every word of the city's name
    city_named: u16,
    adm: u32,
}
impl Default for AdmMeta {
    fn default() -> Self {
        AdmMeta { stamp: 0, nb_mask: 0, fb_mask: 0, near_exact: 0, all_exact: 0, nb_dup_mask: 0, fb_dup_mask: 0, city_named: 0, adm: NONE }
    }
}
#[derive(Clone, Copy)]
struct AdmScores {
    nb: [f32; MAX_WORDS],
    fb: [f32; MAX_WORDS],
    nb_dup_pfx: f32,
    fb_dup_pfx: f32,
}
impl Default for AdmScores {
    fn default() -> Self {
        AdmScores { nb: [0.0; MAX_WORDS], fb: [0.0; MAX_WORDS], nb_dup_pfx: 0.0, fb_dup_pfx: 0.0 }
    }
}
const CLS_CACHE_CAP: usize = 4096;
struct ClsCache {
    stamp: Vec<u16>,
    any: Vec<u8>,
    cm: Vec<u32>,
    cb: Vec<[f32; MAX_WORDS]>,
    epoch: u16,
}
impl ClsCache {
    fn new() -> ClsCache {
        ClsCache { stamp: Vec::new(), any: Vec::new(), cm: Vec::new(), cb: Vec::new(), epoch: 0 }
    }
    fn reset(&mut self, n: usize) {
        let cap = n.min(CLS_CACHE_CAP);
        if self.stamp.len() < cap {
            self.stamp.resize(cap, 0);
            self.any.resize(cap, 0);
            self.cm.resize(cap, 0);
            self.cb.resize(cap, [0.0; MAX_WORDS]);
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.stamp.fill(0);
            self.epoch = 1;
        }
    }
}
struct AdmCache {
    /// 8 KB L1-resident metadata table; misses and non-matching towns never load `scores`
    meta: Vec<AdmMeta>,
    scores: Vec<AdmScores>,
    epoch: u16,
}
impl AdmCache {
    fn new() -> AdmCache {
        AdmCache { meta: vec![AdmMeta::default(); ADM_CACHE], scores: vec![AdmScores::default(); ADM_CACHE], epoch: 0 }
    }
    fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            for m in &mut self.meta {
                m.stamp = 0;
            }
            self.epoch = 1;
        }
    }
}
type PostcodeMap = std::collections::HashMap<u32, String, std::hash::BuildHasherDefault<crate::memo::Fx>>;
struct Scratch {
    marks: Marks,
    set: IdSet,
    cands: Vec<u32>,
    near: Vec<u32>,
    /// (ranked hit, name, kind, class tier)
    hits: Vec<(RankedHit, u32, u8, i8)>,
    postcodes: PostcodeMap,
    class_ok: Vec<u8>,
    cls_cache: ClsCache,
    adm_cache: AdmCache,
}
impl Scratch {
    fn new() -> Scratch {
        Scratch {
            marks: Marks::new(),
            set: IdSet::new(),
            cands: Vec::with_capacity(2048),
            near: Vec::with_capacity(512),
            hits: Vec::with_capacity(256),
            postcodes: Default::default(),
            class_ok: Vec::new(),
            cls_cache: ClsCache::new(),
            adm_cache: AdmCache::new(),
        }
    }
}
thread_local! {
    static TRACE: bool = std::env::var_os("TACHYON_TRACE").is_some() || std::env::var_os("ORTOLAN_TRACE").is_some();
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::new());
}

/// What a typed word may mean in a shard's dictionary.
#[derive(Default)]
pub struct Expansion {
    /// (word number, how well), the best first
    pub(crate) ids: Vec<(u32, f32)>,
    /// the words it begins, as a range of word numbers
    pub(crate) range: (u32, u32),
    pub(crate) chars: f32,
    pub(crate) bytes: usize,
    /// the place tuples the word names
    pub(crate) places: Vec<u32>,
    pub(crate) place_bytes: usize,
}

/// An expansion as one query uses it: the words the query's marks could hold, of the expansion (perhaps
/// remembered and shared).
struct Ex {
    x: Arc<Expansion>,
    ids: Vec<(u32, f32)>,
}
impl std::ops::Deref for Ex {
    type Target = Expansion;
    fn deref(&self) -> &Expansion {
        &self.x
    }
}

/// Score of a prefix of `typed` characters on a word of `len`: by coverage up to 5 characters, close to exact
/// (below 0.999) from 10, blended between.
fn prefix_score(typed: f32, len: f32) -> f32 {
    let r = typed / len;
    let short = 0.72 + 0.25 * r;
    let long = 0.88 + 0.10 * r;
    let t = ((typed - 5.0) / 5.0).clamp(0.0, 1.0);
    short + t * (long - short)
}

/// How many typos a word may have.
fn max_typos(nchars: usize) -> usize {
    if nchars <= 7 {
        1
    } else {
        2
    }
}

/// The words of the dictionary one to `maxd` typos away from `w`, the first letter taken as right.
fn words_near(s: &Shard, w: &str, maxd: usize, passed: &mut Vec<u32>, mut found: impl FnMut(u32, usize)) {
    let Some(first) = w.chars().next() else { return };
    let nchars = w.chars().count();
    let dict = s.dict();
    let (qm, qp) = (text::mask(w), text::pairs(w));
    let (masks, lens, pairs) = (s.masks(), s.lens(), s.pairs());
    let (lo, hi) = dict.prefix_range(&w[..first.len_utf8()]);
    // (the lengths first: a byte a word, and most words are too short or too long; then the letters and the
    // pairs: a word of the same letters in another order passes the letters, the pairs and the distance decide)
    let (lo_len, hi_len) = (nchars.saturating_sub(maxd) as u8, (nchars + maxd).min(255) as u8);
    passed.clear();
    match masks {
        Masks::Wide(m) => scan::typo(lens, m, pairs, lo as usize, hi as usize, lo_len, hi_len, qm, qp, maxd, passed),
        Masks::Folded(m) => {
            scan::typo(lens, m, pairs, lo as usize, hi as usize, lo_len, hi_len, text::fold_mask(qm) as u64, qp, maxd, passed)
        }
    }
    let mut buf = String::new();
    dict.walk(passed, &mut buf, |i, word| {
        if let Some(d) = text::word_distance(w, word, maxd).filter(|&d| d > 0) {
            found(i, d);
        }
    });
}

/// The dictionary words that `w` may be a misspelling of, for choosing the shards to ask; a word too short or a
/// number has none. Capped to at most 16 highest-posting-weight word IDs so downstream `place_weight` checks
/// stay strictly bounded even on 2-edit scans over large dictionaries.
pub(crate) fn misspelling_of(s: &Shard, w: &str) -> Vec<u32> {
    const MAX_SCAN: usize = 256;
    const MAX_OUT: usize = 16;
    let nchars = w.chars().count();
    let mut out = Vec::new();
    if (4..64).contains(&nchars) && !w.starts_with(char::is_numeric) {
        words_near(s, w, max_typos(nchars), &mut Vec::new(), |i, _| {
            if out.len() < MAX_SCAN {
                out.push(i);
            }
        });
        if out.len() > MAX_OUT {
            out.select_nth_unstable_by(MAX_OUT, |&a, &b| s.post_bytes(b, b + 1).cmp(&s.post_bytes(a, a + 1)));
            out.truncate(MAX_OUT);
        }
    }
    out
}

/// `strict`: in a query of several words, a word that is in use as typed is left as typed.
fn expand(s: &Shard, w: &str, prefix: bool, typos: bool, strict: bool) -> Expansion {
    let t_all = std::time::Instant::now();
    let x = expand_inner(s, w, prefix, typos, strict);
    stage::add(Stage::Expand, t_all);
    x
}

fn is_subseq(short: &str, long: &str) -> bool {
    let mut it = long.chars();
    short.chars().all(|c| it.any(|lc| lc == c))
}

fn expand_inner(s: &Shard, w: &str, prefix: bool, typos: bool, strict: bool) -> Expansion {
    let dict = s.dict();
    let mut x = Expansion { chars: w.chars().count() as f32, ..Default::default() };
    let nchars = x.chars as usize;
    let exact = dict.find(w);
    if let Some(i) = exact {
        x.ids.push((i, 1.0));
    }
    let langs = s.effective_langs();
    for &alt in text::directional_alts(w, langs) {
        if let Some(i) = dict.find(alt) {
            x.ids.push((i, 0.999));
        }
    }
    if let Some(alt) = text::ordinal_alt(w, langs) {
        if let Some(i) = dict.find(&alt) {
            x.ids.push((i, 0.999));
        }
    }
    if exact.is_none() {
        for alt in text::sv_street_suffix_alts(w, langs) {
            if let Some(i) = dict.find(&alt) {
                x.ids.push((i, 0.99));
            }
        }
    }
    let uk_alt = text::uk_latin_to_translit(w, langs);
    if let Some(ref alt) = uk_alt {
        if let Some(i) = dict.find(alt) {
            x.ids.push((i, 0.99));
        }
    }
    if let Some(alt) = text::lexical_alt(w) {
        if let Some(i) = dict.find(&alt) {
            x.ids.push((i, 0.99));
        }
    }
    if prefix {
        x.range = dict.prefix_range(w);
        if x.range.0 == x.range.1 {
            if let Some(ref alt) = uk_alt {
                let r = dict.prefix_range(alt);
                if r.0 < r.1 {
                    x.range = r;
                    x.chars = alt.chars().count() as f32;
                }
            }
        }
        for alt in text::prefix_alts(w, langs) {
            if let Some(i) = dict.find(alt) {
                x.ids.push((i, 0.9));
            }
        }
        // Keep literal prefix matching intact when a live trailing token is also a short->long street abbreviation
        // (e.g. `7000 Ch` -> `Chur`, `01067 Dr` -> `Dresden`), while still matching non-prefix expansions (`Wien Hbf`
        // -> `Hauptbahnhof`, `3100 St` -> `Sankt Pölten`) and multi-word street kinds (`Mariahilfer Str`).
        if let Some(long) = text::short_abbr_expansion(w, langs) {
            if !long.starts_with(w) || strict {
                if let Some(i) = dict.find(&long) {
                    x.ids.push((i, 0.95));
                }
            }
        }
        let syn_target = text::synonym_of(w, &s.meta.synonyms);
        if syn_target != w && (!syn_target.starts_with(w) || strict) {
            if let Some(i) = dict.find(syn_target) {
                x.ids.push((i, 0.95));
            }
        }
    }
    // (a common word typed in full, "Straße", "Wien": its typos would add only other common words, and the scan
    // costs the most of all; a rarer word, even one that exists, "Stefansplatz", still gets them)
    let common = exact.is_some_and(|i| s.post_bytes(i, i + 1) > if strict { 300 } else { 4000 });
    let Some(first) = w.chars().next() else { return x };
    if typos && (4..64).contains(&nchars) && !first.is_numeric() {
        // O(1) bridges for misspelled canonicalized street kinds ("boulvard" -> "bd", "avenu" -> "av",
        // "stret" -> "st") and French `-ic` -> `-ique` ("republic" -> "republique"), allowed up to 2 KB
        // exact postings so rare foreign/typo words in large national shards still resolve (#76).
        if exact.is_none_or(|i| s.post_bytes(i, i + 1) <= 2000) {
            for canon in text::typo_abbr_canons(w, langs, exact.is_none()) {
                if let Some(i) = dict.find(canon) {
                    x.ids.push((i, 0.70));
                }
            }
            if let Some(alt) = text::fr_ic_ique_alt(w, langs) {
                if let Some(i) = dict.find(&alt) {
                    x.ids.push((i, 0.70));
                }
            }
        }
    }
    if typos && (4..64).contains(&nchars) && !first.is_numeric() && !common {
        let maxd = max_typos(nchars);
        let qm = text::mask(w);
        let qm_folded = text::fold_mask(qm) as u64;
        let qp = text::pairs(w);
        let (masks, lens, pairs) = (s.masks(), s.lens(), s.pairs());
        let (lo, hi) = dict.prefix_range(&w[..first.len_utf8()]);
        let mut buf = String::new();
        let t_scan = std::time::Instant::now();
        let mut passed: Vec<u32> = Vec::new();
        words_near(s, w, maxd, &mut passed, |i, d| x.ids.push((i, 0.85 - 0.15 * d as f32)));
        // For 7-char words (`belcour` -> `bellecour`, `catrine` -> `catherine`), also match pure 2-letter
        // deletions onto 9-char words: every character of `w` must appear in order in `word`, so `(m & qm) == qm`
        // rejects >99.9% of candidates in one bitwise check without opening noisy 2-edit substitutions (#76).
        if nchars == 7 {
            passed.clear();
            let (l_idx, h_idx) = (lo as usize, (hi as usize).min(lens.len()));
            match masks {
                Masks::Wide(m) => {
                    for i in l_idx..h_idx.min(m.len()) {
                        if lens[i] == 9 && (m[i] & qm) == qm {
                            passed.push(i as u32);
                        }
                    }
                }
                Masks::Folded(m) => {
                    let qmf = qm_folded as u32;
                    for i in l_idx..h_idx.min(m.len()) {
                        if lens[i] == 9 && (m[i] & qmf) == qmf {
                            passed.push(i as u32);
                        }
                    }
                }
            }
            dict.walk(&passed, &mut buf, |i, word| {
                if is_subseq(w, word) {
                    x.ids.push((i, 0.55));
                }
            });
        }
        stage::add(Stage::Typo, t_scan);
        // a typo in what is still being typed: a word whose beginning is one typo away
        let t_scan = std::time::Instant::now();
        if prefix && nchars >= 5 {
            let second = first.len_utf8() + w[first.len_utf8()..].chars().next().map_or(0, char::len_utf8);
            let (lo, hi) = dict.prefix_range(&w[..second]);
            if hi - lo <= 200_000 {
                let longer = nchars.min(254) as u8;
                passed.clear();
                match masks {
                    Masks::Wide(m) => scan::prefix(lens, m, pairs, lo as usize, hi as usize, longer, qm, qp, &mut passed),
                    Masks::Folded(m) => scan::prefix(lens, m, pairs, lo as usize, hi as usize, longer, qm_folded, qp, &mut passed),
                }
                dict.walk(&passed, &mut buf, |i, word| {
                    let cut = word.char_indices().nth(nchars).map_or(word.len(), |c| c.0);
                    let head = &word[..cut];
                    // (the last letter typed is taken as right: a typo there is every word that begins like
                    // the letters before it)
                    if head != w && head.chars().next_back() == w.chars().next_back() && text::word_distance(w, head, 1).is_some() {
                        x.ids.push((i, 0.5));
                    }
                });
            }
            stage::add(Stage::TypoPrefix, t_scan);
        }
        let t_scan = std::time::Instant::now();
        // the same sound, only for a word that is not itself in the dictionary: "Weiringergasse" is the
        // Weyringergasse, "Daliastraße" the Thaliastraße (a first letter wrong, which the typos above never
        // reach), but "Mödling" stays Mödling and does not become Meidling
        if s.meta.langs & text::DE != 0 && exact.is_none() && w.bytes().all(|b| b.is_ascii_lowercase()) {
            let code = text::koeln(w);
            if code.len() >= 3 {
                let mut same = Vec::new();
                s.phon(text::code_hash(&code), |i| same.push(i));
                if same.len() <= 400 {
                    for i in same {
                        if text::koeln(dict.get(i, &mut buf)) == code {
                            x.ids.push((i, 0.55));
                        }
                    }
                }
            }
            stage::add(Stage::Sounds, t_scan);
        }
    }
    x.ids.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
    x.ids.dedup_by_key(|x| x.0);
    if x.ids.len() > 600 {
        x.ids.sort_by(|a, b| b.1.total_cmp(&a.1));
        x.ids.truncate(600);
    }
    x.bytes = x.ids.iter().map(|&(i, _)| s.post_bytes(i, i + 1)).sum::<usize>() + s.post_bytes(x.range.0, x.range.1);
    // (the best first, should there be more than a query's marks hold; a stable sort, so equals stay in word order)
    x.ids.sort_by(|a, b| b.1.total_cmp(&a.1));
    // the places it names: a town, a district, a county
    let begun = s.adm_with(x.range.0, x.range.1);
    if begun.len() > 4096 {
        x.place_bytes = usize::MAX / 4;
    } else {
        x.places.extend(begun.iter().map(|&p| p as u32));
        for &(i, _) in &x.ids {
            x.places.extend(s.adm_with(i, i + 1).iter().map(|&p| p as u32));
        }
        x.places.sort_unstable();
        x.places.dedup();
        x.place_bytes = x.places.iter().map(|&a| s.adm_member_bytes(a)).sum();
    }
    x
}

/// The entries of a set that lie around a point: cell by cell outwards until there are enough.
fn around(s: &Shard, lon: f64, lat: f64, set: &IdSet, cap: usize, cands: &mut Vec<u32>) {
    let (unit, cell) = (s.unit(), s.cell_units());
    let (cx, cy) = (crate::format::wrap_grid_x(((lon * unit) as i32).div_euclid(cell)), ((lat * unit) as i32).div_euclid(cell));
    let grid = s.grid_view();
    let start = cands.len();
    grid.cell(cx, cy, |id| {
        if set.has(id) {
            cands.push(id);
        }
    });
    if cands.len() - start >= cap {
        return;
    }
    for r in 1..=15i32 {
        // Left and right vertical columns of ring `r` are contiguous in `GridKeys` (1 binary search each).
        let mut push = |id: u32| {
            if set.has(id) {
                cands.push(id);
            }
        };
        grid.col_range(crate::format::wrap_grid_x(cx - r), cy - r, cy + r, &mut push);
        grid.col_range(crate::format::wrap_grid_x(cx + r), cy - r, cy + r, &mut push);
        for dx in (-r + 1)..r {
            let wx = crate::format::wrap_grid_x(cx + dx);
            grid.cell(wx, cy - r, &mut push);
            grid.cell(wx, cy + r, &mut push);
        }
        if cands.len() - start >= cap {
            return;
        }
    }
}

/// Inverted `around` used only when a mega-word (e.g. "church", "court", "river") overflowed `IdSet`
/// (`held >= SET_IDS`): fills `set` with raw `u32` entry IDs from grid cells around `(lon, lat)` (zero
/// random entity reads) and then sequentially scans `exp`'s posting list against `set`.
#[allow(clippy::too_many_arguments)]
fn around_mega(
    s: &Shard,
    lon: f64,
    lat: f64,
    post_off: &[u32],
    post_data: &[u8],
    ex: &Ex,
    set: &mut IdSet,
    cap: usize,
    cands: &mut Vec<u32>,
) {
    let (unit, cell) = (s.unit(), s.cell_units());
    let (cx, cy) = (crate::format::wrap_grid_x(((lon * unit) as i32).div_euclid(cell)), ((lat * unit) as i32).div_euclid(cell));
    let grid = s.grid_view();
    set.clear();
    let mut cell_ids = 0usize;
    for r in 0..=10i32 {
        let mut add = |id: u32| {
            if cell_ids < SET_IDS {
                set.add(id);
                cell_ids += 1;
            }
        };
        if r == 0 {
            grid.cell(cx, cy, &mut add);
        } else {
            grid.col_range(crate::format::wrap_grid_x(cx - r), cy - r, cy + r, &mut add);
            grid.col_range(crate::format::wrap_grid_x(cx + r), cy - r, cy + r, &mut add);
            for dx in (-r + 1)..r {
                let wx = crate::format::wrap_grid_x(cx + dx);
                grid.cell(wx, cy - r, &mut add);
                grid.cell(wx, cy + r, &mut add);
            }
        }
        if cell_ids >= SET_IDS {
            break;
        }
    }
    if cell_ids == 0 {
        return;
    }
    let start = cands.len();
    walk_names(post_off, post_data, ex, |e| {
        if set.has(e) {
            cands.push(e);
        }
        cands.len() - start < cap
    });
}

/// Entries inside a bounding box (including antimeridian-crossing boxes where `b[0] > b[2]`):
/// for boxes up to 256 grid cells, walk the cells directly and match against `set` (or accept cell
/// entries up to a cap if `set` overflowed on a tiny box); for larger boxes, fall back to `around`
/// at the map centre or box centre.
fn in_bbox(s: &Shard, b: [f64; 4], center: Option<(f64, f64)>, set: &IdSet, complete: bool, cands: &mut Vec<u32>) {
    let (unit, cell) = (s.unit(), s.cell_units());
    let x0 = ((b[0] * unit).floor() as i32).div_euclid(cell);
    let x1 = ((b[2] * unit).ceil() as i32).div_euclid(cell);
    let y0 = ((b[1] * unit).floor() as i32).div_euclid(cell);
    let y1 = ((b[3] * unit).ceil() as i32).div_euclid(cell);
    let wraps = b[0] > b[2];
    let nx = if wraps { (18_000 - x0).max(0) as u64 + (x1 - (-18_000) + 1).max(0) as u64 } else { (x1 - x0 + 1).max(0) as u64 };
    let ny = (y1 - y0 + 1).max(0) as u64;
    let cells = nx.saturating_mul(ny);
    if cells > 256 {
        let default_center = if wraps {
            let span = (180.0 - b[0]) + (b[2] + 180.0);
            let mut mid_lon = b[0] + span * 0.5;
            if mid_lon > 180.0 {
                mid_lon -= 360.0;
            }
            (mid_lon, (b[1] + b[3]) * 0.5)
        } else {
            ((b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5)
        };
        let (lon, lat) = center.unwrap_or(default_center);
        around(s, lon, lat, set, 300, cands);
        return;
    }
    let scan_all = !complete && cells <= 9;
    let cap = if scan_all { 4000 } else { 1000 };
    let grid = s.grid_view();
    let mut found = 0usize;
    let mut visit_col = |cx: i32| -> bool {
        grid.col_range(cx, y0, y1, |id| {
            if found < cap && (scan_all || set.has(id)) {
                cands.push(id);
                found += 1;
            }
        });
        found >= cap
    };
    if wraps {
        for cx in x0..18_000 {
            if visit_col(cx) {
                return;
            }
        }
        for cx in -18_000..=x1 {
            if visit_col(cx) {
                return;
            }
        }
    } else {
        for cx in x0..=x1 {
            if visit_col(cx) {
                return;
            }
        }
    }
}

pub(crate) fn eq_norm_num(raw: &str, norm: &str) -> bool {
    crate::build::num_chars(raw).eq(norm.chars())
}

/// Whether the street of the query has no word of its own, only its kind and directions ("Calle 42", "N 3525 W",
/// "County Road 400 N"). Without a comma nothing separates the town from the street, so up to three other words may be it.
fn kind_or_dir_only(words: &[&str], langs: u64, kind_mask: u32, after_comma_mask: u32) -> bool {
    let own = words.iter().enumerate().take(32).filter(|&(i, w)| {
        kind_mask & (1 << i) == 0
            && after_comma_mask & (1 << i) == 0
            && w.chars().count() > 2
            && !text::is_direction(w, langs)
            && !matches!(*w, "county" | "state" | "township")
    });
    own.count() <= if after_comma_mask == 0 { 3 } else { 0 }
}

/// The block ("22б") of a Bulgarian block number, typed or stored ("бл. 22Б", "Блок 22Б"), normalised.
fn bg_block(num: &str) -> Option<String> {
    let n = norm_num(num);
    let rest = n.strip_prefix("блок").or_else(|| n.strip_prefix("бл"))?;
    rest.starts_with(|c: char| c.is_ascii_digit()).then(|| rest.to_string())
}

/// How many characters at the end of a country-shaped postcode name the place within its area: UK (`EC3R 7LP`,
/// 3-char inward), NL (`3521 CB`, 2-char letter tail), CA (`K1A 0B1`, 3-char LDU), IE Eircode (`D02 X285`, 4-char
/// unique ID after a 3-char routing key), MT (`MLH 9064`, 4 digits after the town's letters), PL/CZ/SK/SE/GR
/// (`31019`, 3-char local tail), PT (`1000001`, 3-char tail), BR (`01310100`, 3-char tail).
fn postcode_tail(q: &str) -> usize {
    let b = q.as_bytes();
    if b.len() == 6 && b[..4].iter().all(u8::is_ascii_digit) {
        2
    } else if b.len() == 7 && b[0].is_ascii_alphabetic() && (b[1].is_ascii_digit() || b[3..].iter().all(u8::is_ascii_digit)) {
        4
    } else {
        3
    }
}

/// A Czech evidence number ("ev.148", číslo evidenční) for the typed number `norm`.
fn eq_evidence_num(raw: &str, norm: &str) -> bool {
    let mut chars = raw.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase());
    chars.next() == Some('e') && chars.next() == Some('v') && chars.eq(norm.chars())
}

/// Countries that write a house as "1081/10": the number unique in the town (súpisné / popisné číslo), then the
/// position on the street (orientačné / orientační číslo). Elsewhere the part after the slash is a flat or a stair.
pub(crate) fn has_orientation_numbers(cc: &str) -> bool {
    matches!(cc, "sk" | "cz")
}

/// Whether `norm` ("10") is the orientation number of the house number `raw` ("1081/10").
pub(crate) fn eq_orientation_num(raw: &str, norm: &str) -> bool {
    raw.split_once('/').is_some_and(|(_, o)| eq_norm_num(o, norm))
}

fn in_range(rest: &str, a: u32, n: u32) -> bool {
    let Some(b) = rest.strip_prefix('-') else { return false };
    let b = b.trim_start();
    let end = b.bytes().take_while(u8::is_ascii_digit).count();
    if end == 0 {
        return false;
    }
    match b[..end].parse::<u32>() {
        Ok(b) => a <= n && n <= b && ((n - a).is_multiple_of(2) || n == b),
        Err(_) => false,
    }
}

#[inline]
pub fn metres(lon1: f64, lat1: f64, lon2: f64, lat2: f64) -> f64 {
    let mut dlon = lon1 - lon2;
    if dlon.abs() > 360.0 {
        dlon %= 360.0;
    }
    if dlon > 180.0 {
        dlon -= 360.0;
    } else if dlon < -180.0 {
        dlon += 360.0;
    }
    let dx = dlon * 111_320.0 * lat1.to_radians().cos();
    let dy = (lat1 - lat2) * 110_540.0;
    (dx * dx + dy * dy).sqrt()
}

/// Fast planar distance when `kx = 111_320.0 * lat1.to_radians().cos()` is already precomputed for a query.
#[inline(always)]
fn metres_kx(lon1: f64, lat1: f64, lon2: f64, lat2: f64, kx: f64) -> f64 {
    let mut dlon = lon1 - lon2;
    if dlon > 180.0 {
        dlon -= 360.0;
    } else if dlon < -180.0 {
        dlon += 360.0;
    }
    let dx = dlon * kx;
    let dy = (lat1 - lat2) * 110_540.0;
    (dx * dx + dy * dy).sqrt()
}

/// The best entries of one shard for a query. `shard` is only written into the hits.
pub fn search(s: &Shard, shard: u16, p: &Query) -> Vec<Hit> {
    search_full(s, shard, p).0
}

/// The best entries of one shard, and whether one of them has every word of the query (as typed, or with
/// typos when they are tried).
pub fn search_full(s: &Shard, shard: u16, p: &Query) -> (Vec<Hit>, bool) {
    search_memo(s, shard, p, None)
}

/// `search_full` with the expansions of its words remembered in `memo` (the same answers).
pub fn search_memo(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>) -> (Vec<Hit>, bool) {
    let (h, f, _) = search_typed(s, shard, p, memo);
    (h, f)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchPass {
    /// Complete single-shard execution (Phase A exact + Phase B typo/partial fallback).
    Full,
    /// Multi-shard Pass 1: executes Phase A verbatim (including Step-36 `speculative_exact = true`
    /// pre-intersection, `is_unfound_pc_house`, `SplitMode::Exact`, and `kind_best`) without entering Phase B.
    ExactOnly,
    /// Single-pass non-typo probe without `without_words` / `without_comma_segments` (used for `world.idx`
    /// multi-word digit queries so valid `nums.len() >= 2` or `unmatched == 1` places are never discarded).
    NoPartial,
    /// Multi-shard Pass 2 on shards whose Pass 1 returned `exact_done == false`: skips repeating Phase A.
    Pass2,
}

/// `search_memo`, and whether an answer with every word was found with the words as typed (two words or more,
/// no typo needed).
pub fn search_typed(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>) -> (Vec<Hit>, bool, bool) {
    let t = std::time::Instant::now();
    let (h, f, typed, _) = search_shard_opts(s, shard, p, memo.filter(|m| m.enabled()), SearchPass::Full);
    stage::add(Stage::Shard, t);
    (h, f, typed)
}

/// Multi-shard Pass 1 exact-only probe: runs Phase A verbatim (`speculative_exact = true`, `SplitMode::Exact`,
/// `kind_best`, `is_unfound_pc_house`, and `stored::Typed` improvement) without entering typo scans or partial
/// word-dropping (`without_words`). Returns `(hits, full, exact_done)` where `exact_done == true` guarantees
/// `search_memo` would have returned this exact result without entering Phase B.
pub(crate) fn search_memo_pass1(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>) -> (Vec<Hit>, bool, bool) {
    let t = std::time::Instant::now();
    let (h, f, _, exact_done) = search_shard_opts(s, shard, p, memo.filter(|m| m.enabled()), SearchPass::ExactOnly);
    stage::add(Stage::Shard, t);
    (h, f, exact_done)
}

/// Multi-shard Pass 2 fallback for shards whose `search_memo_pass1` returned `exact_done == false`:
/// skips repeating Phase A and goes straight to typo/split/partial fallback.
pub(crate) fn search_memo_pass2(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>) -> (Vec<Hit>, bool) {
    let t = std::time::Instant::now();
    let (h, f, _, _) = search_shard_opts(s, shard, p, memo.filter(|m| m.enabled()), SearchPass::Pass2);
    stage::add(Stage::Shard, t);
    (h, f)
}

/// Single-pass non-typo probe for `world.idx` multi-word digit queries: disables typo scans and
/// `without_words` / `without_comma_segments` without discarding `nums.len() >= 2` or `unmatched == 1` places.
pub(crate) fn search_memo_exact(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>) -> (Vec<Hit>, bool) {
    let t = std::time::Instant::now();
    let plain = Query { typos: false, ..p.clone() };
    let (h, f, _, _) = search_shard_opts(s, shard, &plain, memo.filter(|m| m.enabled()), SearchPass::NoPartial);
    stage::add(Stage::Shard, t);
    (h, f)
}

type WordsEntry = (u64, std::rc::Rc<Vec<String>>, Option<usize>);
struct WordsSlot {
    q: String,
    comma_at: Option<usize>,
    preserve_last: bool,
    entries: Vec<WordsEntry>,
}
struct WordsCache {
    slots: Vec<WordsSlot>,
    next: usize,
}
struct ParsedCache {
    q: String,
    slots: [Option<std::rc::Rc<text::Parsed>>; text::PostcodeMode::COUNT],
}

thread_local! {
    /// Cached word splits for the active query: holds up to 4 inputs so `p.q` and `parsed.text`
    /// do not evict each other across shards of a multi-shard query.
    static WORDS: RefCell<WordsCache> = const { RefCell::new(WordsCache { slots: Vec::new(), next: 0 }) };
    static PARSED: RefCell<ParsedCache> = const { RefCell::new(ParsedCache { q: String::new(), slots: [const { None }; text::PostcodeMode::COUNT] }) };
}

/// `text::parse_for`, remembered for the last query of this thread.
pub fn parse_of(q: &str, mode: text::PostcodeMode) -> std::rc::Rc<text::Parsed> {
    PARSED.with(|c| {
        let mut c = c.borrow_mut();
        if c.q != q || c.q.is_empty() {
            c.q.clear();
            if c.q.capacity() > 4096 && q.len() <= 1024 {
                c.q.shrink_to(1024);
            }
            c.q.push_str(q);
            c.slots = [const { None }; text::PostcodeMode::COUNT];
        }
        c.slots[mode as usize].get_or_insert_with(|| std::rc::Rc::new(text::parse_for(q, mode))).clone()
    })
}

fn words_cached(q: &str, comma_at: Option<usize>, langs: u64, preserve_last: bool) -> (std::rc::Rc<Vec<String>>, Option<usize>) {
    const CAP: usize = 4;
    WORDS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(slot) = c.slots.iter_mut().find(|s| s.q == q && s.comma_at == comma_at && s.preserve_last == preserve_last) {
            if let Some((_, w, cw)) = slot.entries.iter().find(|x| x.0 == langs) {
                return (w.clone(), *cw);
            }
            let (w, cw) = split_words_at(q, comma_at, langs, preserve_last);
            let w = std::rc::Rc::new(w);
            slot.entries.push((langs, w.clone(), cw));
            return (w, cw);
        }
        let (w, cw) = split_words_at(q, comma_at, langs, preserve_last);
        let w = std::rc::Rc::new(w);
        if c.slots.len() < CAP {
            c.slots.push(WordsSlot { q: q.to_string(), comma_at, preserve_last, entries: vec![(langs, w.clone(), cw)] });
        } else {
            let idx = c.next % CAP;
            c.next = (idx + 1) % CAP;
            let slot = &mut c.slots[idx];
            slot.q.clear();
            if slot.q.capacity() > 4096 && q.len() <= 1024 {
                slot.q.shrink_to(1024);
            }
            slot.q.push_str(q);
            slot.comma_at = comma_at;
            slot.preserve_last = preserve_last;
            slot.entries.clear();
            slot.entries.push((langs, w.clone(), cw));
        }
        (w, cw)
    })
}

/// In "Via Mascali 77 Roma" the house number parts the street from the town as a comma would: the index of the
/// first word after it. Only when a street kind and a name stand before it ("Via 4 Novembre" has no name there)
/// and no street kind after it.
fn num_word(parsed: &text::Parsed, words: &[&str], langs: u64) -> Option<usize> {
    let at = split_words_at(&parsed.text, Some(parsed.num_at?), langs, false).1?;
    let (before, after) = (words.get(..at)?, words.get(at..)?);
    let is_kind = |w: &&str| text::is_street_kind(w, langs);
    let is_name = |w: &&str| !text::is_street_kind(w, langs) && !text::is_street_connector(w);
    (before.iter().any(is_kind) && before.iter().any(is_name) && !after.is_empty() && !after.iter().any(is_kind)).then_some(at)
}

fn split_words_at(q: &str, comma_at: Option<usize>, langs: u64, preserve_last: bool) -> (Vec<String>, Option<usize>) {
    let (mut w, cw) = match comma_at {
        Some(at) => {
            let tail = text::words_query(&q[at..], langs, preserve_last);
            let mut w = text::words_query(&q[..at], langs, preserve_last && tail.is_empty());
            let cw = w.len();
            w.extend(tail);
            (w, Some(cw))
        }
        None => (text::words_query(q, langs, preserve_last), None),
    };
    let cw = leave_out_pairs(&mut w, cw);
    let cw = keep_numbers(&mut w, cw);
    (w, cw)
}

/// The pairs of a name without spaces overlap ("กร", "รุ", "ุง"), so of a query with more than `MAX_WORDS` words every
/// other one can go and each character is still asked for: the town of a long street's name, and the street behind a
/// long town's ("กรุงเทพมหานคร, ถนนนางลิ้นจี่"), would be cut off otherwise.
fn leave_out_pairs(w: &mut Vec<String>, comma_word: Option<usize>) -> Option<usize> {
    let more = w.len().saturating_sub(MAX_WORDS);
    if more == 0 {
        return comma_word;
    }
    let is_pair = |t: &str| t.chars().count() > 1 && t.chars().all(text::is_ngram_script);
    let overlap = |a: &str, b: &str| is_pair(a) && is_pair(b) && a.chars().next_back() == b.chars().next();
    let mut spare: Vec<usize> = Vec::new();
    for i in 1..w.len() - 1 {
        if Some(i) != comma_word
            && Some(i + 1) != comma_word
            && spare.last() != Some(&(i - 1))
            && overlap(&w[i - 1], &w[i])
            && overlap(&w[i], &w[i + 1])
        {
            spare.push(i);
        }
    }
    let n = spare.len();
    // (spread over the query when not all of them have to go)
    let mut out: Vec<usize> = if n > more { (0..more).map(|k| spare[k * n / more]).collect() } else { spare };
    let before = |c: usize| c - out.iter().filter(|&&i| i < c).count();
    let comma_word = comma_word.map(before);
    while let Some(i) = out.pop() {
        w.remove(i);
    }
    comma_word
}

/// A long Thai or Khmer name alone can be more pairs than `MAX_WORDS`, and then the number that tells its lanes
/// apart ("ซอยประชาสงเคราะห์ 33 แยก 8") would be cut off. It takes the place of a pair of the name.
fn keep_numbers(w: &mut Vec<String>, comma_word: Option<usize>) -> Option<usize> {
    let digit = |t: &String| !t.is_empty() && t.is_ascii() && t.len() <= 4 && t.as_bytes()[0].is_ascii_digit();
    let mut comma_word = comma_word;
    let mut i = MAX_WORDS;
    while i < w.len() {
        if !digit(&w[i]) {
            i += 1;
        } else {
            let Some(j) = w[..MAX_WORDS].iter().rposition(|t| !t.is_ascii()) else { break };
            let number = w.remove(i);
            w.remove(j);
            w.insert(MAX_WORDS - 1, number);
            if comma_word.is_some_and(|c| j < c && c < MAX_WORDS) {
                comma_word = comma_word.map(|c| c - 1);
            }
        }
    }
    comma_word
}

/// `text::words`, remembered for the current query of this thread.
pub fn words_of(q: &str, langs: u64) -> std::rc::Rc<Vec<String>> {
    words_cached(q, None, langs, false).0
}

/// Like `words_of`, keeping a live trailing prefix unexpanded across short->long abbreviations when `preserve_last` is true.
pub fn words_query_of(q: &str, langs: u64, preserve_last: bool) -> std::rc::Rc<Vec<String>> {
    words_cached(q, None, langs, preserve_last).0
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SplitMode {
    /// Split compound words only when every resulting token exists in `s`'s dictionary (allowing a prefix on
    /// the last token when `last_text` is true). Skips typo queries in ~100 ns with zero wasted search passes.
    Exact,
    /// Split only words absent from `s`'s dictionary, used as a fast fallback after a typo scan still failed.
    UnknownOnly,
}

fn word_in_dict(dict: crate::format::Fc<'_>, w: &str, prefix: bool) -> bool {
    if prefix {
        let (a, b) = dict.prefix_range(w);
        b > a
    } else {
        dict.find(w).is_some()
    }
}

/// Splits compound German/Dutch street words inside a multi-word query (e.g. `["maria", "theresienstrasse"]`
/// -> `["maria", "theresien", "strasse"]`) so half-hyphenated queries match hyphenated street names without
/// changing the shard format.
fn split_compound_words<'a>(
    s: &Shard,
    words: &[&'a str],
    langs: u64,
    after_comma_mask: u32,
    last_text: bool,
    mode: SplitMode,
) -> Option<(Vec<&'a str>, u32)> {
    if words.len() < 2 || langs & (text::DE | text::NL) == 0 {
        return None;
    }
    let nt = words.len();
    // Fast pre-check: avoid touching the dictionary unless at least one word has a splittable street suffix.
    if !words.iter().any(|&w| text::split_suffix(w, langs).is_some()) {
        return None;
    }
    let dict = s.dict();
    let mut parts: [Option<(&'a str, &'static str)>; MAX_WORDS] = [None; MAX_WORDS];
    let mut extra = 0usize;
    for (i, &w) in words.iter().enumerate() {
        let is_last = last_text && i + 1 == nt;
        match mode {
            SplitMode::Exact => {
                if let Some((stem, suffix)) = text::split_suffix(w, langs) {
                    if dict.find(stem).is_some() && word_in_dict(dict, suffix, is_last) {
                        parts[i] = Some((stem, suffix));
                        extra += 1;
                        continue;
                    }
                }
                if !word_in_dict(dict, w, is_last) {
                    return None;
                }
            }
            SplitMode::UnknownOnly => {
                if !word_in_dict(dict, w, is_last) {
                    if let Some((stem, suffix)) = text::split_suffix(w, langs) {
                        parts[i] = Some((stem, suffix));
                        extra += 1;
                    } else {
                        // Another non-splittable word is also absent from this shard (e.g. a foreign city in
                        // World search): skip the fallback typo pass on irrelevant shards.
                        return None;
                    }
                }
            }
        }
    }
    if extra == 0 || nt + extra > MAX_WORDS {
        return None;
    }
    let mut out = Vec::with_capacity(nt + extra);
    let mut mask = 0u32;
    for (i, &w) in words.iter().enumerate() {
        let after = i < 32 && (after_comma_mask & (1 << i)) != 0;
        if let Some((stem, suffix)) = parts[i] {
            if after && out.len() < 32 {
                mask |= 1 << out.len();
            }
            out.push(stem);
            if after && out.len() < 32 {
                mask |= 1 << out.len();
            }
            out.push(suffix);
        } else {
            if after && out.len() < 32 {
                mask |= 1 << out.len();
            }
            out.push(w);
        }
    }
    Some((out, mask))
}

fn merge_split_hits(base: &mut Vec<RankedHit>, extra: Vec<RankedHit>, limit: usize) {
    for mut h in extra {
        h.hit.score -= 0.02;
        if let Some(ex) = base.iter_mut().find(|x| x.hit.ent == h.hit.ent && x.hit.num == h.hit.num) {
            if h.hit.score > ex.hit.score {
                ex.hit.score = h.hit.score;
                ex.flags = h.flags;
            }
        } else {
            base.push(h);
        }
    }
    base.sort_by(|a, b| b.hit.score.total_cmp(&a.hit.score));
    base.truncate(limit);
}

/// On a full exact hit without house numbers, only consider a split pass when a trailing word (`words[1..]`,
/// e.g. `"Maria Theresienstraße"`) is a splittable compound whose stem exists in `s`, and either the top hit is
/// weak (`score < 4.0`) or only a single rare street matched (`hits.len() == 1 && post_bytes < 64`). Normal
/// `<street> <city>` queries have their compound at `words[0]` and return `false` without touching the dictionary.
fn should_merge_full_split(s: &Shard, words: &[&str], hits: &[RankedHit], langs: u64) -> bool {
    if hits.len() > 2 || langs & (text::DE | text::NL) == 0 || words.len() < 2 {
        return false;
    }
    let weak = hits.first().is_none_or(|h| h.hit.score < 4.0);
    if !weak && hits.len() > 1 {
        return false;
    }
    let mut dict_opt = None;
    for &w in &words[1..] {
        let Some((stem, _)) = text::split_suffix(w, langs) else {
            continue;
        };
        let dict = *dict_opt.get_or_insert_with(|| s.dict());
        if dict.find(stem).is_none() {
            continue;
        }
        if weak || dict.find(w).is_none_or(|id| s.post_bytes(id, id + 1) < 64) {
            return true;
        }
    }
    false
}

/// Drops German abbreviated place prepositions (`Limburg a d Lahn`, `Bad Homburg v d Hoehe`, `Au i d Hallertau`,
/// `Altdorf b. Nuernberg`, `Gmund a. Tegernsee`), post-comma city-qualifier prepositions (`Wesel am Rhein`,
/// `Bad Wildbad im Schwarzwald`), and municipal spa/resort prefixes (`Kurort Oybin`, `Ostseebad Boltenhagen`)
/// in multi-word queries so streets inside those towns are not rejected or outscored by city nodes / POIs that
/// happen to repeat the abbreviation literally. Zero allocations when no trigger word is present.
fn strip_de_place_qualifiers(words: &mut Vec<&str>, after_comma_mask: &mut u32) {
    let n = words.len();
    if n < 3 {
        return;
    }
    let is_spa = |w: &str| matches!(w, "kurort" | "luftkurort" | "ostseebad" | "nordseebad" | "seebad" | "heilbad" | "kneippkurort");
    let is_post_prep = |w: &str| matches!(w, "a" | "b" | "i" | "am" | "an" | "im" | "in" | "der" | "dem" | "den" | "vor" | "bei" | "auf");
    // Fast pre-check so normal German queries return in ~10 ns without touching anything.
    let mut maybe = false;
    for &w in words.iter() {
        if w.len() <= 3
            && matches!(w, "a" | "b" | "d" | "i" | "v" | "am" | "an" | "im" | "in" | "der" | "dem" | "den" | "vor" | "bei" | "auf")
            || is_spa(w)
        {
            maybe = true;
            break;
        }
    }
    if !maybe {
        return;
    }
    let mask = *after_comma_mask;
    let after = |i: usize| i < 32 && (mask & (1 << i)) != 0;
    let mut drop = [false; MAX_WORDS];
    let mut dropped = 0usize;
    let mut i = 0;
    while i < n {
        // Two-token abbreviated German place prepositions ("a d", "v d", "i d") between words: works with or
        // without a comma ("Limburg a d Lahn", "Bad Homburg v d Hoehe", "Au i d Hallertau", "Wörth a.d.Isar").
        if n >= 4 && i > 0 && i + 2 < n && matches!((words[i], words[i + 1]), ("a" | "v" | "i", "d")) {
            drop[i] = true;
            drop[i + 1] = true;
            dropped += 2;
            i += 2;
            continue;
        }
        // Municipal spa/resort prefixes before a town name ("Hauptstr., 02797 Kurort Oybin",
        // "Ostseeallee, 23946 Ostseebad Boltenhagen"): keep if the query only names the town itself (`n < 3`).
        if is_spa(words[i]) && i + 1 < n && (after(i) || i > 0) {
            drop[i] = true;
            dropped += 1;
            i += 1;
            continue;
        }
        // Prepositions strictly between two post-comma place words ("Wesel am Rhein", "Altdorf b. Nuernberg",
        // "Gmund a. Tegernsee", "Bad Wildbad im Schwarzwald"): never triggers on street prefixes like
        // "Wien, Am Graben" because `i - 1` is before the comma.
        if i > 0 && i + 1 < n && after(i - 1) && after(i) && after(i + 1) && is_post_prep(words[i]) {
            drop[i] = true;
            dropped += 1;
        }
        i += 1;
    }
    if dropped == 0 || n - dropped < 2 {
        return;
    }
    let mut new_mask = 0u32;
    let mut out_idx = 0usize;
    for idx in 0..n {
        if drop[idx] {
            continue;
        }
        if after(idx) && out_idx < 32 {
            new_mask |= 1 << out_idx;
        }
        words[out_idx] = words[idx];
        out_idx += 1;
    }
    words.truncate(out_idx);
    *after_comma_mask = new_mask;
}

/// How many of a shard's answers are looked at for a house number that is only on one of several streets of a name.
const STORED_LIMIT: usize = 48;

/// A shard's answer. When it has no house of that number, the numbers of the streets it found are compared with the
/// query as the map writes them ("Edif 17", "SK49"), respecting `p.filter`, `p.bbox`, street eligibility, typo damping,
/// and postcode conflicts.
fn search_shard_opts(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>, pass: SearchPass) -> (Vec<Hit>, bool, bool, bool) {
    let strip = |(hits, full, kind_full, exact_done): (Vec<RankedHit>, bool, bool, bool)| -> (Vec<Hit>, bool, bool, bool) {
        (hits.into_iter().map(|r| r.hit).collect(), full, kind_full, exact_done)
    };
    let mut out = search_shard_read(s, shard, p, memo, pass);
    let Some(first) = out.0.first() else { return strip(out) };
    if !p.q.contains(|c: char| c.is_numeric()) || p.filter.as_deref().is_some_and(|f| !f.allows_house_number()) {
        return strip(out);
    }
    let typed = crate::stored::Typed::new(&p.q);
    let already_exact = (first.flags & HF_EXACT_HOUSE) != 0;
    if already_exact && !typed.has_label() {
        return strip(out);
    }
    let mode = text::PostcodeMode::of(&s.meta.cc, &p.q);
    let read = parse_of(&p.q, mode);
    let han = mode == text::PostcodeMode::Han;
    let asia = matches!(mode, text::PostcodeMode::Asia | text::PostcodeMode::Caribbean | text::PostcodeMode::Central);
    let query_pcs: Vec<Vec<char>> = read
        .nums
        .iter()
        .filter_map(|(q, digits)| {
            let is_brunei_pc =
                q.len() == 6 && q.as_bytes()[..2].iter().all(u8::is_ascii_alphabetic) && q.as_bytes()[2..].iter().all(u8::is_ascii_digit);
            let lettered_house = (asia || han) && !is_brunei_pc && !crate::caribbean::is_norm_island_postcode(q, &s.meta.cc);
            let is_country_pc =
                *digits == 0 && !lettered_house && !text::is_house_number_in(q, &s.meta.cc) && !(s.meta.cc == "mx" && text::is_mx_sn(q));
            is_country_pc.then(|| crate::build::num_chars(q).collect())
        })
        .collect();
    let improve = |hits: &mut Vec<RankedHit>, skip_ents: &[u32], upgrade_exact: bool| {
        let mut any = false;
        let scan_lim = if upgrade_exact { hits.len().min(5) } else { STORED_LIMIT };
        for r in hits.iter_mut().take(scan_lim) {
            if r.hit.interp != 0
                || (r.flags & HF_ALLOW_STORED) == 0
                || (r.flags & HF_PC_MISMATCH) != 0
                || (!upgrade_exact && (r.flags & HF_EXACT_HOUSE) != 0)
                || skip_ents.contains(&r.hit.ent)
            {
                continue;
            }
            let e = s.ent(r.hit.ent);
            let Some((num, x, y, len)) = typed.house(s, &e, p.bbox, &query_pcs) else { continue };
            if r.hit.num != NONE && s.num(&e, r.hit.num).is_some_and(|(n, ..)| crate::build::num_chars(&n).count() >= len) {
                continue;
            }
            // (a house that only begins with the number has 0.8 of the 1.2 already; damp on typo streets)
            let raw = if r.hit.num == NONE {
                1.2
            } else if (r.flags & HF_EXACT_HOUSE) != 0 {
                0.25
            } else {
                0.4
            };
            r.hit.score += if (r.flags & HF_TYPO_DAMP) != 0 { raw * 0.4 } else { raw };
            (r.hit.num, r.hit.x, r.hit.y) = (num, x, y);
            r.flags |= HF_EXACT_HOUSE;
            any = true;
        }
        if any {
            hits.sort_by(|a, b| b.hit.score.total_cmp(&a.hit.score));
        }
        any
    };
    if !improve(&mut out.0, &[], already_exact)
        && !already_exact
        && (p.typos || p.q.contains(','))
        && typed.has_label()
        && out.0.len() >= p.limit
        && p.limit < STORED_LIMIT
    {
        let checked_ents: Vec<u32> = out.0.iter().map(|r| r.hit.ent).collect();
        let mut more = search_shard_read(s, shard, &Query { limit: STORED_LIMIT, ..p.clone() }, memo, pass);
        if improve(&mut more.0, &checked_ents, false) {
            more.0.truncate(p.limit);
            return strip(more);
        }
    }
    strip(out)
}

/// A shard's hits, whether they have every word, whether words were misspelled, and whether an exact search was enough.
type ShardAnswer = (Vec<RankedHit>, bool, bool, bool);

fn search_shard_read(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>, pass: SearchPass) -> ShardAnswer {
    if s.meta.cc != "jp" || !p.q.contains(|c: char| c.is_numeric()) {
        return search_shard_read_named(s, shard, p, memo, pass);
    }
    let q = text::normalize_numbers(&p.q);
    let chome_alt = crate::asia::with_chome(&q);
    // When `with_chome` rewrites the query into two sub-searches, upgrade `Pass2` to `Full` on both so neither
    // sub-search skips Phase A when the other triggered Pass 2.
    let eff_pass = if pass == SearchPass::Pass2 && chome_alt.is_some() { SearchPass::Full } else { pass };
    let out = search_shard_read_in_prefecture(s, shard, p, memo, eff_pass);
    let Some((written, typed)) = chome_alt else { return out };
    // The map has "浜脇" with the number "2-1-13" as well as "浜脇二丁目" with "1-13"
    let is_typed = |h: &RankedHit| {
        h.hit.is_street_house() && s.num(&s.ent(h.hit.ent), h.hit.num).is_some_and(|(n, ..)| text::normalize_numbers(&n) == typed)
    };
    if out.0.first().is_some_and(is_typed) {
        return out;
    }
    let chome = search_shard_read_in_prefecture(s, shard, &Query { q: written, ..p.clone() }, memo, eff_pass);
    let exact_done = out.3 && chome.3;
    if pass == SearchPass::ExactOnly && !exact_done {
        return (Vec::new(), false, false, false);
    }
    if chome.1 && !chome.0.is_empty() {
        (chome.0, chome.1, chome.2, exact_done)
    } else {
        (out.0, out.1, out.2, exact_done)
    }
}

/// The address register of Japan has no prefectures, so "島根県浜田市竹迫町1901" is only the town for it and
/// "浜田市竹迫町1901" the house. Cities of the same name are told apart by where the town is.
fn search_shard_read_in_prefecture(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>, pass: SearchPass) -> ShardAnswer {
    let rest = crate::asia::without_prefecture(&p.q);
    let eff_pass = if pass == SearchPass::Pass2 && rest.is_some() { SearchPass::Full } else { pass };
    let out = search_shard_read_as_address(s, shard, p, memo, eff_pass);
    let house = |h: &RankedHit| h.hit.is_street_house() || (h.flags & HF_EXACT_HOUSE) != 0;
    let Some(town) = out.0.first().filter(|h| !house(h)).map(|h| h.hit) else { return out };
    let Some(rest) = rest else { return out };
    let more = Query { q: rest.to_string(), limit: if p.limit == 0 { 0 } else { p.limit.max(8) }, ..p.clone() };
    let mut hits = search_shard_read_as_address(s, shard, &more, memo, eff_pass);
    let exact_done = out.3 && hits.3;
    if pass == SearchPass::ExactOnly && !exact_done {
        return (Vec::new(), false, false, false);
    }
    let at = |v: i32| v as f64 / s.unit();
    let typed_compact: String = text::normalize_numbers(rest).chars().filter(|c| !c.is_whitespace()).collect();
    let is_named = |h: &RankedHit| {
        s.str(s.ent(h.hit.ent).name).is_some_and(|n| {
            let n = text::normalize_numbers(&n);
            let stripped = n.trim_start_matches("大字");
            !stripped.is_empty() && typed_compact.contains(stripped)
        })
    };
    hits.0.retain(|h| house(h) && metres(at(town.x), at(town.y), at(h.hit.x), at(h.hit.y)) < SAME_TOWN && (hits.1 || is_named(h)));
    if hits.0.is_empty() {
        return (out.0, out.1, out.2, exact_done);
    }
    hits.1 = true;
    hits.3 = exact_done;
    hits.0.truncate(p.limit);
    hits
}

/// How far a house may be from the middle of its town, in metres.
const SAME_TOWN: f64 = 30_000.0;

fn search_shard_read_named(s: &Shard, shard: u16, p: &Query, memo: Option<&Memo>, pass: SearchPass) -> ShardAnswer {
    if !has_numbered_names(&s.meta.cc) || !p.q.contains(|c: char| c.is_numeric()) {
        return search_shard_read_as_address(s, shard, p, memo, pass);
    }
    // "Jalan 18/2, Petaling Jaya" and "Simpang 50, Gadong" are streets. The number read as a house is on any "Jalan" or
    // "Simpang" of the town, so unless the house is on a street that the query names, a street or an object that has the
    // number in its name and every other word of the query comes first.
    let named = text::PostcodeMode::Named;
    let (read, read_named) = (parse_of(&p.q, text::PostcodeMode::of(&s.meta.cc, &p.q)), parse_of(&p.q, named));
    let differs = read.nums != read_named.nums || read.text != read_named.text;
    let eff_pass = if pass == SearchPass::Pass2 && differs { SearchPass::Full } else { pass };
    let out = search_shard_read_as_address(s, shard, p, memo, eff_pass);
    if !differs || is_named_house(s, p, &read, out.0.first()) {
        return out;
    }
    let langs = s.effective_langs();
    let numbers: Vec<String> =
        text::words(&read_named.text, langs).into_iter().filter(|w| w.starts_with(|c: char| c.is_ascii_digit())).collect();
    // Never award `NUMBER_FOUND` or run a duplicate named search when `read_named.text` contains no numeric token
    // (e.g. `"Building 12345, Victoria"` or Thai `"113 ม. 18"` where `12345` stayed a postcode/number).
    if numbers.is_empty() {
        return out;
    }
    // (more than asked for, as "Street 3 Lane 1" and "Street 1 Lane 3" have the same words)
    let more = Query { limit: p.limit.max(8), ..p.clone() };
    let mut hits = search_shard_as(s, shard, if p.limit == 0 { p } else { &more }, memo, named, eff_pass);
    let exact_done = out.3 && hits.3;
    if pass == SearchPass::ExactOnly && !exact_done {
        return (Vec::new(), false, false, false);
    }
    let parts: Vec<Vec<String>> = p.q.split(',').map(|t| text::words(t, langs)).collect();
    // (without a comma the town stands before or behind it)
    let is_typed = |h: &RankedHit| {
        s.str(s.ent(h.hit.ent).name).is_some_and(|n| {
            let n = text::words(&n, langs);
            parts.contains(&n) || (parts.len() == 1 && !n.is_empty() && (parts[0].starts_with(&n) || parts[0].ends_with(&n)))
        })
    };
    hits.0.retain(|h| {
        s.str(s.ent(h.hit.ent).name).is_some_and(|n| {
            let n = text::words(&n, langs);
            numbers.iter().all(|w| n.contains(w))
        })
    });
    // (the number is found, as that of a house is: the town alone does not come before "831-32, بغداد")
    for h in &mut hits.0 {
        h.hit.score += NUMBER_FOUND + if is_typed(h) { 0.2 } else { 0.0 };
    }
    hits.0.sort_by(|a, b| b.hit.score.total_cmp(&a.hit.score));
    // (a house that was found gives way only to the very name that was typed)
    let house = out.0.first().is_some_and(|h| h.hit.is_street_house() || (h.flags & HF_EXACT_HOUSE) != 0);
    if hits.1 && hits.0.first().is_some_and(|h| !h.hit.is_street_house() && (!house || is_typed(h))) {
        hits.0.truncate(p.limit);
        return (hits.0, hits.1, hits.2, exact_done);
    }
    (out.0, out.1, out.2, exact_done)
}

/// What an exact house number adds to the score of its street.
const NUMBER_FOUND: f32 = 1.2;

/// Countries where many streets have no other name than a number (excluding `jp`, which uses `Han` +
/// `with_chome`/`without_prefecture` directly without multiplying `Mode::Named` probes).
fn has_numbered_names(cc: &str) -> bool {
    text::PostcodeMode::from_cc(cc) == text::PostcodeMode::Asia
        || matches!(cc, "bt" | "cn" | "kg" | "kp" | "kr" | "kz" | "mn" | "tj" | "tl" | "tm" | "tw")
}

/// A house with the number of the query on a street that the query names: every word of the street but its kind is in
/// the query ("Simpang 126" is not in "Simpang 50", nor "Street 1 Lane 1" in "Street 1 Lane 3"), and every word before
/// the first comma is in the name ("Ngách 604/158 đường Ngọc Thụy" is a lane, not a number on "Đường Ngọc Thụy").
fn is_named_house(s: &Shard, p: &Query, read: &text::Parsed, hit: Option<&RankedHit>) -> bool {
    let Some(h) = hit else { return false };
    let e = s.ent(h.hit.ent);
    let street_sid = if h.hit.is_street_house() {
        e.name
    } else if e.kind == 2 && (h.flags & HF_EXACT_HOUSE) != 0 && e.street != NONE {
        e.street
    } else {
        return false;
    };
    let Some(name) = s.str(street_sid) else { return false };
    let langs = s.effective_langs();
    let syn = &s.meta.synonyms;
    let name: Vec<String> = text::words(&name, langs).into_iter().map(|w| text::synonym_of(&w, syn).to_string()).collect();
    let mut typed: Vec<String> = text::words(&p.q, langs).into_iter().map(|w| text::synonym_of(&w, syn).to_string()).collect();
    let is_kind = |w: &str| text::is_street_kind(w, langs) || text::is_street_connector(w);
    let named = name.iter().all(|w| match typed.iter().position(|t| t == w) {
        Some(i) => {
            typed.swap_remove(i);
            true
        }
        None => is_kind(w),
    });
    let before = read.comma_at.map_or("", |at| &read.text[..at]);
    named
        && text::words(before, langs).iter().all(|w| {
            let sw = text::synonym_of(w, syn);
            name.iter().any(|nw| nw == sw) || is_kind(sw)
        })
}

fn search_shard_read_as_address(
    s: &Shard,
    shard: u16,
    p: &Query,
    memo: Option<&Memo>,
    pass: SearchPass,
) -> (Vec<RankedHit>, bool, bool, bool) {
    let mode = text::PostcodeMode::of(&s.meta.cc, &p.q);
    use text::PostcodeMode as Mode;
    let dual_mode = matches!(mode, Mode::Asia | Mode::Han | Mode::Caribbean | Mode::Central);
    // For dual-mode Asia/Caribbean shards in Pass 2, run `SearchPass::Full` when `mode` and `Default` parse
    // differently so the comparison between both interpretations stays bit-for-bit identical to single-pass search.
    let eff_pass = if pass == SearchPass::Pass2 && dual_mode {
        let (read, read_plain) = (parse_of(&p.q, mode), parse_of(&p.q, Mode::Default));
        if read.nums != read_plain.nums || read.text != read_plain.text {
            SearchPass::Full
        } else {
            pass
        }
    } else {
        pass
    };
    let out = search_shard_as(s, shard, p, memo, mode, eff_pass);
    if !dual_mode {
        return out;
    }
    // "Building 38, Tegal" and "No.1 Basic Education Primary School" are names of objects. When the number read as
    // a house is on no street, the query is read by the rules of every country too, and the better answer counts.
    let house = |r: &RankedHit| r.hit.is_street_house() || (r.flags & HF_EXACT_HOUSE) != 0;
    if out.0.first().is_some_and(house) {
        return out;
    }
    let (read, read_plain) = (parse_of(&p.q, mode), parse_of(&p.q, text::PostcodeMode::Default));
    if read.nums == read_plain.nums && read.text == read_plain.text {
        return out;
    }
    // ("Calle 19 51, San José" is no. 51 of a numbered street; read as two numbers it is anything with one of them)
    if matches!(mode, Mode::Caribbean | Mode::Central) && (1..read_plain.nums.len()).contains(&read.nums.len()) {
        return out;
    }
    let mut p = std::borrow::Cow::Borrowed(p);
    if mode == Mode::Central && p.q.contains(crate::caribbean::ORDINALS) {
        crate::caribbean::plain_ordinals(&mut p.to_mut().q);
    }
    let plain = search_shard_as(s, shard, &p, memo, text::PostcodeMode::Default, eff_pass);
    let both_done = out.3 && plain.3;
    if pass == SearchPass::ExactOnly && !both_done {
        return (Vec::new(), false, false, false);
    }
    // (an object that has the "number" as a word of its name has more of the query than a town without the number)
    let as_word = read_plain.nums.len() < read.nums.len();
    // Towns of the Caribbean and Central America have names that stand in many countries, and a town without the number
    // would come before "Casa 13, San José" and "B20, San Rafael" themselves.
    let label = || read.text.split_whitespace().count() < read_plain.text.split_whitespace().count();
    if matches!(mode, Mode::Caribbean | Mode::Central) && !plain.0.is_empty() && (as_word || label()) {
        return (plain.0, plain.1, plain.2, both_done);
    }
    let score = |r: &[RankedHit]| r.first().map_or(f32::NEG_INFINITY, |h| h.hit.score);
    if plain.1 && !plain.0.is_empty() && (as_word || score(&plain.0) > score(&out.0)) {
        (plain.0, plain.1, plain.2, both_done)
    } else {
        (out.0, out.1, out.2, both_done)
    }
}

/// A shard's answer when the house numbers and postcodes of the query are read by the rules of `mode`.
/// Returns `(hits, full, typed, exact_done)` where `exact_done` is `true` whenever Phase A resolved the shard
/// cleanly and Phase B (typo scans / `without_words`) would never have run.
fn search_shard_as(
    s: &Shard,
    shard: u16,
    p: &Query,
    memo: Option<&Memo>,
    mode: text::PostcodeMode,
    pass: SearchPass,
) -> (Vec<RankedHit>, bool, bool, bool) {
    let langs = s.effective_langs();
    let all = words_of(&p.q, langs);
    if all.is_empty() || s.n_ents == 0 {
        return (vec![], false, false, true);
    }
    let digit = |w: &str| w.as_bytes()[0].is_ascii_digit();
    let mut last_text = all.last().is_none_or(|w| !digit(w));
    // House numbers are read from the query as typed, so "4/2" and "12-14" stay one house number: its digits and
    // letters, and how many of them are the leading number. A number inside a name ("国道266号", "US-101") is a
    // word of the text like any other.
    let parsed = parse_of(&p.q, mode);
    let mut nums: Vec<(String, usize)> = parsed.nums.iter().take(32).cloned().collect();
    let trailing_ws = p.q.ends_with(char::is_whitespace);
    let preserve_last = last_text && !trailing_ws && !p.q.trim_end().ends_with('.');
    let (text, comma_word) = words_cached(&parsed.text, parsed.comma_at, langs, preserve_last);
    let syn = &s.meta.synonyms;
    let n_text = text.len().min(MAX_WORDS);
    let mut words: Vec<&str> = text
        .iter()
        .take(n_text)
        .enumerate()
        .map(|(i, w)| if preserve_last && i + 1 == n_text { w.as_str() } else { text::synonym_of(w.as_str(), syn) })
        .collect();
    let mut after_comma_mask: u32 = 0;
    let stripped_words;
    if words.is_empty() {
        // only numbers (or a standalone country-prefixed postcode like "LT-19201", "LV-3120", "D-10115", "L-8224",
        // "PL-00-001", "PT-1000-001"): answer only from that country's shard using the stripped postcode tokens so
        // unrelated countries never pollute.
        if let Some((cc, tail)) = text::strip_postal_country_prefix(p.q.trim()) {
            if !s.meta.cc.is_empty() && s.meta.cc != cc {
                return (vec![], false, false, true);
            }
            stripped_words = words_of(tail, langs);
            words = stripped_words.iter().take(MAX_WORDS).map(|w| text::synonym_of(w.as_str(), syn)).collect();
        } else {
            words = all.iter().take(MAX_WORDS).map(|w| text::synonym_of(w.as_str(), syn)).collect();
        }
        nums.clear();
        last_text = true;
    } else if let Some(cw) = comma_word.or_else(|| num_word(&parsed, &words, langs)) {
        for i in cw..words.len().min(32) {
            after_comma_mask |= 1 << i;
        }
    }
    if langs & text::DE != 0 && words.len() >= 3 {
        strip_de_place_qualifiers(&mut words, &mut after_comma_mask);
    }
    // Two-token `<1..3 digits> <street_kind>` ("100 avenue", "100 boulevard", "100 place", "52 st") is
    // ambiguous between an English numbered street ("52nd St") and a live-typed `<housenumber> <street_type>`.
    // On non-English shards (`ch`, `fr`, `de`, ...), always treat it as house number + street type directly;
    // on English shards, try the numbered street first and fall back to house number + street type on miss (#80).
    let ambiguous_hn_street = parsed.ambiguous_leading_num && nums.is_empty() && words.len() == 2;
    if ambiguous_hn_street && langs & text::EN == 0 {
        let num = words.remove(0);
        nums.push((num.to_string(), num.len()));
        after_comma_mask >>= 1;
    }
    SCRATCH.with(|m| {
        let sc = &mut *m.borrow_mut();
        // Phase A: Most queries are spelled right. From two words on, the words are first taken as typed with
        // Step-36 pre-intersection (`speculative_exact = true`); only when Phase A does not resolve the shard
        // are Phase B typo scans, `SplitMode::UnknownOnly`, and `without_words` tried.
        let run_phase_a = words.len() >= 2 && (p.typos || pass == SearchPass::ExactOnly) && pass != SearchPass::Pass2;
        if run_phase_a {
            let (mut hits, full, kind_full) =
                run(s, shard, p, mode, &words, &nums, after_comma_mask, last_text, false, true, None, sc, memo);
            let is_unfound_pc_house = |hs: &[RankedHit]| {
                nums.len() >= 2
                    && hs.first().is_some_and(|h| {
                        if h.hit.is_street_house() {
                            return false;
                        }
                        let e = s.ent(h.hit.ent);
                        e.kind != 2 || e.hnr == NONE
                    })
            };
            let unfound_pc_house = is_unfound_pc_house(&hits);
            if full {
                if nums.is_empty() && should_merge_full_split(s, &words, &hits, langs) {
                    if let Some((sw, smask)) =
                        split_compound_words(s, &words, langs, after_comma_mask, last_text && !trailing_ws, SplitMode::Exact)
                    {
                        let (shits, sfull, _) = run(s, shard, p, mode, &sw, &nums, smask, last_text, false, true, None, sc, memo);
                        if sfull && !shits.is_empty() {
                            merge_split_hits(&mut hits, shits, p.limit);
                        }
                    }
                }
                if !unfound_pc_house {
                    return (hits, true, true, true);
                }
            }
            let mut kind_best = (kind_full && !unfound_pc_house).then_some(hits);
            // Before falling back to typo scans, try splitting compound street words when every resulting token
            // exists in the shard ("Franz Josefskai", "Kurt Schumacherstraße", "Sankt Veitgasse"): exact hits
            // here are both more accurate and faster than a typo scan.
            if let Some((sw, smask)) = split_compound_words(s, &words, langs, after_comma_mask, last_text && !trailing_ws, SplitMode::Exact)
            {
                let (shits, sfull, skind_full) = run(s, shard, p, mode, &sw, &nums, smask, last_text, false, true, None, sc, memo);
                if sfull && !is_unfound_pc_house(&shits) {
                    return (shits, true, true, true);
                }
                if skind_full && kind_best.is_none() && !is_unfound_pc_house(&shits) {
                    kind_best = Some(shits);
                }
            }
            if let Some(khits) = kind_best {
                return (khits, false, false, true);
            }
            if pass == SearchPass::ExactOnly {
                return (Vec::new(), false, false, false);
            }
        } else if pass == SearchPass::ExactOnly {
            // Single text word (`words.len() == 1`, e.g. `"19 Philipp"` or `"Praha 1"`): probe exact-only;
            // if `p.typos` is true, report `exact_done = false` so Pass 2 can still run typo matching if needed.
            let (hits, full, _) = run(s, shard, p, mode, &words, &nums, after_comma_mask, last_text, false, false, None, sc, memo);
            return (hits, full, false, !p.typos);
        } else if words.len() == 1 && p.typos && p.limit > 0 && pass != SearchPass::Pass2 {
            // Single-word exact/prefix-first fast path: avoids scanning `DictMask`/`DictPairs`/`DictData` for
            // typos on correctly-spelled cities/towns, live town-prefixes (`"Arat"`, `"Gost"`, `"Toky"`), or exact
            // house-numbered street queries (`"85 Fairfield"`), while still running typos for unknown words
            // (`"Lndon"`) and non-settlement street typos (`"Stefansplatz"`).
            // For live prefixes under 6 characters (`"Arat"`, `"Gost"`, `"Ashai"`, `"Avar"`), never let unrelated
            // whole-word typos override real prefix settlement matches; from 6+ characters on (`"Dresdne"`,
            // `"Cincinatti"`), only let a famous settlement (`imp >= 140`) replace a pure prefix hit.
            let w0 = words[0];
            let w0_chars = w0.chars().count();
            if w0_chars >= 3 {
                let dict = s.dict();
                let is_exact = dict.find(w0).is_some();
                let is_live_pfx = !is_exact && last_text && !trailing_ws && {
                    let (a, b) = dict.prefix_range(w0);
                    b > a
                };
                if is_exact || is_live_pfx {
                    let (hits, full, _) = run(s, shard, p, mode, &words, &nums, after_comma_mask, last_text, false, false, None, sc, memo);
                    if full && !hits.is_empty() {
                        let hv = s.hot_view();
                        let ent_of = |id: u32| match &hv {
                            Some(h) => h.ent_hot(id, None).0,
                            None => s.ent(id),
                        };
                        let strong_settlements = hits
                            .iter()
                            .take(5)
                            .filter(|h| {
                                let ent = ent_of(h.hit.ent);
                                ent.kind == 0 && ent.imp >= 40
                            })
                            .count();
                        let definitive = if !nums.is_empty() {
                            p.lon.is_none() && hits.first().is_some_and(|h| h.hit.is_street_house() && (h.flags & HF_PC_MISMATCH) == 0)
                        } else if last_text && !trailing_ws && w0_chars < 6 && s.meta.cc == "world" {
                            // Short global live prefix on `world.idx` (`"Arat"`, `"Gost"`): keep prefix settlement
                            // matches without scanning 8 shards for unrelated whole-word typos.
                            hits.len() >= p.limit.clamp(1, 3) || hits.iter().take(5).any(|h| ent_of(h.hit.ent).kind == 0)
                        } else if is_exact {
                            strong_settlements >= p.limit.clamp(1, 3)
                                || hits.first().is_some_and(|h| {
                                    h.hit.score >= 5.2 && {
                                        let ent = ent_of(h.hit.ent);
                                        ent.kind == 0 && (ent.imp >= 64 || (w0_chars >= 6 && ent.imp >= 25))
                                    }
                                })
                        } else {
                            strong_settlements >= p.limit.clamp(1, 3)
                                || hits.first().is_some_and(|h| {
                                    let ent = ent_of(h.hit.ent);
                                    ent.kind == 0 && ent.imp >= 76
                                })
                        };
                        if definitive {
                            return (hits, true, true, true);
                        }
                        // For >= 6-char pure live prefixes that fell through (`"Dresdne"`, `"Sandav"`), try typos
                        // but keep the prefix hits unless the top typo hit is a genuinely famous place (`imp >= 140`).
                        if nums.is_empty() && is_live_pfx && w0_chars >= 6 {
                            let (thits, tfull, _) =
                                run(s, shard, p, mode, &words, &nums, after_comma_mask, last_text, true, false, None, sc, memo);
                            let famous_typo = thits.first().is_some_and(|h| {
                                let ent = ent_of(h.hit.ent);
                                ent.kind == 0 && ent.imp >= 140
                            });
                            if famous_typo {
                                return (thits, tfull, false, true);
                            }
                            return (hits, true, true, true);
                        }
                    }
                }
            }
        }
        let (mut hits, mut full, mut kind_full) =
            run(s, shard, p, mode, &words, &nums, after_comma_mask, last_text, p.typos, false, None, sc, memo);
        if words.len() >= 2 {
            if full && !p.typos && nums.is_empty() && should_merge_full_split(s, &words, &hits, langs) {
                if let Some((sw, smask)) =
                    split_compound_words(s, &words, langs, after_comma_mask, last_text && !trailing_ws, SplitMode::Exact)
                {
                    let (shits, sfull, _) = run(s, shard, p, mode, &sw, &nums, smask, last_text, false, false, None, sc, memo);
                    if sfull && !shits.is_empty() {
                        merge_split_hits(&mut hits, shits, p.limit);
                    }
                }
            } else if !full {
                let split_mode = if !p.typos { SplitMode::Exact } else { SplitMode::UnknownOnly };
                if let Some((sw, smask)) = split_compound_words(s, &words, langs, after_comma_mask, last_text && !trailing_ws, split_mode) {
                    let (shits, sfull, skind_full) = run(s, shard, p, mode, &sw, &nums, smask, last_text, p.typos, false, None, sc, memo);
                    if sfull {
                        return (shits, true, !p.typos, true);
                    }
                    if !shits.is_empty() {
                        merge_split_hits(&mut hits, shits, p.limit);
                        full |= sfull;
                        kind_full |= skind_full;
                    }
                }
            }
        }
        if pass != SearchPass::NoPartial && !full && !kind_full && nums.is_empty() && words.len() >= 2 {
            // Generic place-type suffix dropping on town queries without numbers (`"Agana Heights Village, Guam"`,
            // `"Dieppe Bay Town, Saint Kitts and Nevis"`): drop a trailing place-type suffix word before a comma or
            // at the end when the full query found no exact match.
            let is_place_suffix = |w: &str| {
                matches!(
                    w,
                    "village"
                        | "town"
                        | "city"
                        | "hamlet"
                        | "borough"
                        | "parish"
                        | "municipality"
                        | "township"
                        | "settlement"
                        | "cdp"
                        | "shahri"
                )
            };
            let mut kept: Vec<&str> = Vec::with_capacity(words.len());
            let mut smask = 0u32;
            let mut dropped = 0usize;
            let mut dropped_last = false;
            for (i, &w) in words.iter().enumerate() {
                let at_end = i + 1 == words.len()
                    || (i + 1 < 32 && (after_comma_mask & (1 << (i + 1))) != 0 && (i >= 32 || (after_comma_mask & (1 << i)) == 0));
                if i > 0 && at_end && (i >= 32 || (after_comma_mask & (1 << i)) == 0) && is_place_suffix(w) {
                    dropped += 1;
                    if i + 1 == words.len() {
                        dropped_last = true;
                    }
                    continue;
                }
                if i < 32 && (after_comma_mask & (1 << i)) != 0 && kept.len() < 32 {
                    smask |= 1 << kept.len();
                }
                kept.push(w);
            }
            if dropped > 0 && !kept.is_empty() {
                let (mut sh, sfull, _) =
                    run(s, shard, p, mode, &kept, &nums, smask, last_text && !dropped_last, p.typos, false, None, sc, memo);
                for r in &mut sh {
                    r.hit.score -= 0.35;
                }
                if hits.is_empty() {
                    hits = sh;
                    full |= sfull;
                } else if !sh.is_empty() {
                    merge_split_hits(&mut hits, sh, p.limit);
                    full |= sfull;
                }
            }
        }
        let is_cjk = words.iter().any(|w| w.chars().any(text::is_ngram_script));
        if pass != SearchPass::NoPartial
            && !full
            && !kind_full
            && !nums.is_empty()
            && words.len() >= MIN_WORDS_TO_LEAVE_OUT
            && (p.typos || p.q.contains(',') || is_cjk)
            && !(is_cjk && !hits.is_empty())
        {
            let partial = without_words(s, shard, p, mode, &words, &nums, after_comma_mask, last_text, sc, memo);
            if hits.is_empty() {
                hits = partial;
            } else if !partial.is_empty() {
                merge_split_hits(&mut hits, partial, p.limit);
            }
        }
        if pass != SearchPass::NoPartial && hits.is_empty() && !nums.is_empty() && p.q.contains(',') {
            hits = without_comma_segments(s, shard, p, mode, &nums, sc, memo);
        }
        if hits.is_empty() && ambiguous_hn_street && langs & text::EN != 0 {
            let hn_nums = [(words[0].to_string(), words[0].len())];
            let (hn_hits, hn_full, _) =
                run(s, shard, p, mode, &words[1..], &hn_nums, after_comma_mask >> 1, last_text, p.typos, false, None, sc, memo);
            if !hn_hits.is_empty() {
                return (hn_hits, hn_full, false, true);
            }
        }
        (hits, full, full && !p.typos && words.len() >= 2, true)
    })
}

// An address written out in full often holds words that no entry shares: a company's or a building's name before
// it ("Kelso House, 11 Burnett Street"), a county or a region after it ("West Yorkshire", "Îledefrance"). When no
// entry has every word, the entries with all but a few of them answer, each word left out costing
// `LEFT_OUT_PENALTY`, so an answer with every word still comes first wherever one exists. At most half the words
// are left out: a lone word of a foreign address ("Avinguda Picasso, Palma") names no address of this shard. Only a
// query with a number (a house number, a postcode) is an address: a miss of plain words costs no more searches.
// A partial answer (`run` with `partial`) may lack a kept word as any answer may, at the same cost and within the
// same half, and lies in the area of the query's postcode when it has one: with words left out, the postcode is
// what still ties it to the address.
const MIN_WORDS_TO_LEAVE_OUT: usize = 3;
const MAX_LEFT_OUT: usize = 3;
const MAX_LEFT_OUT_WORDS: usize = 16;
const MAX_LEFT_OUT_RUNS: usize = 12;
// (the candidates that the searches of one fallback score together: bounded so pathological messy queries
// cannot fault tens of thousands of cold blocks under tight RAM caps)
const MAX_LEFT_OUT_CANDIDATES: usize = 4_000;
// Each left-out word costs `LEFT_OUT_PENALTY`, matching `missing_cost` (2.0) in `run()` so a cross-shard
// `without_words` fallback that dropped 2 of 4 words never outscores a shard that matched 3 of 4 words (#37).
const LEFT_OUT_PENALTY: f32 = 2.0;

/// The best entries that have every word of the query but a few: the words that no entry has, and then the
/// fewest others that let an entry have the rest (at most `MAX_LEFT_OUT` of them, in at most `MAX_LEFT_OUT_RUNS`
/// searches, scoring at most `MAX_LEFT_OUT_CANDIDATES` candidates). Empty when no such set of words has an entry.
#[allow(clippy::too_many_arguments)]
fn without_words(
    s: &Shard,
    shard: u16,
    p: &Query,
    mode: text::PostcodeMode,
    words: &[&str],
    nums: &[(String, usize)],
    after_comma_mask: u32,
    last_text: bool,
    sc: &mut Scratch,
    memo: Option<&Memo>,
) -> Vec<RankedHit> {
    let n = words.len();
    if n > MAX_LEFT_OUT_WORDS {
        return Vec::new();
    }
    let dict = s.dict();
    let langs = s.effective_langs();
    let syn = &s.meta.synonyms;
    let last_prefix = last_text && !p.q.ends_with(char::is_whitespace);
    let prefix_at = |i: usize| last_prefix && i == n - 1;
    let is_known = |i: usize| {
        let w = words[i];
        word_in_dict(dict, w, prefix_at(i))
            || text::directional_alts(w, langs).iter().any(|&a| word_in_dict(dict, a, false))
            || text::short_abbr_expansion(w, langs).is_some_and(|a| word_in_dict(dict, &a, false))
            || text::uk_latin_to_translit(w, langs).is_some_and(|a| word_in_dict(dict, &a, prefix_at(i)))
            || {
                let st = text::synonym_of(w, syn);
                st != w && word_in_dict(dict, st, false)
            }
    };
    let (unknown, known): (Vec<usize>, Vec<usize>) = (0..n).partition(|&i| !is_known(i));
    let (mut runs, mut scored) = (0, 0);
    for extra in 0..=MAX_LEFT_OUT {
        let out = unknown.len() + extra;
        if out == 0 || 2 * out > n || extra > known.len() {
            continue;
        }
        let mut found: Vec<RankedHit> = Vec::new();
        // each set of `extra` known words, the first ones first: a name before the address is the likeliest
        let mut pick: Vec<usize> = (0..extra).collect();
        loop {
            if runs == MAX_LEFT_OUT_RUNS || scored >= MAX_LEFT_OUT_CANDIDATES {
                return found;
            }
            runs += 1;
            let left_out = |i: usize| unknown.contains(&i) || pick.iter().any(|&k| known[k] == i);
            let mut kept: Vec<&str> = Vec::with_capacity(n - out);
            let mut mask = 0u32;
            for (i, w) in words.iter().enumerate().filter(|(i, _)| !left_out(*i)) {
                if i < 32 && after_comma_mask & (1 << i) != 0 && kept.len() < 32 {
                    mask |= 1 << kept.len();
                }
                kept.push(w);
            }
            let spare = n / 2 - out;
            let (hits, _, _) =
                run(s, shard, p, mode, &kept, nums, mask, last_text && !left_out(n - 1), false, false, Some(spare), sc, memo);
            scored += sc.cands.len();
            if !hits.is_empty() {
                let penalised = hits.into_iter().map(|mut h| {
                    h.hit.score -= LEFT_OUT_PENALTY * out as f32;
                    h
                });
                merge_split_hits(&mut found, penalised.collect(), p.limit);
            }
            // the next set of `extra` known words, in lexicographic order
            let mut i = extra;
            while i > 0 && pick[i - 1] == known.len() - extra + i - 1 {
                i -= 1;
            }
            if i == 0 {
                break;
            }
            pick[i - 1] += 1;
            for j in i..extra {
                pick[j] = pick[j - 1] + 1;
            }
        }
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// Messy/corporate multi-clause address fallback: only called when normal passes and `without_words` all
/// returned zero hits on a comma-separated address (`3..=10` segments, e.g. leading company/building/suite
/// names or middle `z.Hd.` / legal-entity / floor clauses that exceed `MAX_LEFT_OUT = 3` words).
/// Runs at most 8 exact (`typos = false`) probes and accepts only street or house-number hits while
/// preserving any postcode from the original query so nonexistent streets never degrade into bogus city hits.
#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn without_comma_segments(
    s: &Shard,
    shard: u16,
    p: &Query,
    mode: text::PostcodeMode,
    orig_nums: &[(String, usize)],
    sc: &mut Scratch,
    memo: Option<&Memo>,
) -> Vec<RankedHit> {
    let segs: Vec<&str> = p.q.split(',').map(str::trim).filter(|seg| !seg.is_empty()).collect();
    let n = segs.len();
    if !(3..=10).contains(&n) {
        return Vec::new();
    }
    let langs = s.effective_langs();
    let syn = &s.meta.synonyms;
    let has_orig_pc = orig_nums.iter().any(|(_, d)| *d == 0 || *d >= 4);

    let is_noise_seg = |seg: &str| -> bool {
        let low = seg.to_lowercase();
        if [
            "z.hd",
            "z. hd",
            "z hd",
            "c/o",
            "e.v.",
            "s.a.",
            "s.r.l",
            "s.n.c",
            "s/n",
            "sp. z o.o",
            "b.v.",
            "centre commercial",
            "business park",
            "industrial estate",
            "bl:",
            "pt:",
            "es:",
        ]
        .iter()
        .any(|pat| low.contains(pat))
        {
            return true;
        }
        let toks = text::words(seg, langs);
        if toks.is_empty() {
            return false;
        }
        if toks.iter().any(|w| {
            matches!(
                w.as_str(),
                "gmbh"
                    | "mbh"
                    | "ag"
                    | "kg"
                    | "ohg"
                    | "ltd"
                    | "llc"
                    | "inc"
                    | "corp"
                    | "plc"
                    | "llp"
                    | "sarl"
                    | "sas"
                    | "srl"
                    | "bv"
                    | "nv"
                    | "sl"
                    | "holding"
                    | "group"
                    | "realty"
                    | "avocats"
                    | "partners"
                    | "associates"
                    | "consulting"
                    | "management"
                    | "herrn"
                    | "frau"
                    | "monsieur"
                    | "mme"
                    | "mr"
                    | "mrs"
                    | "attn"
                    | "fao"
                    | "deputy"
                    | "counsel"
                    | "snc"
            )
        }) {
            return true;
        }
        let has_street_kind = toks.iter().any(|w| text::is_street_kind(w, langs));
        !has_street_kind
            && toks.iter().any(|w| {
                matches!(
                    w.as_str(),
                    "suite"
                        | "ste"
                        | "unit"
                        | "apt"
                        | "floor"
                        | "level"
                        | "lvl"
                        | "bldg"
                        | "building"
                        | "block"
                        | "bajo"
                        | "planta"
                        | "edificio"
                        | "shop"
                        | "подв"
                        | "помещ"
                        | "пом"
                        | "ком"
                        | "офис"
                        | "оф"
                        | "эт"
                        | "этаж"
                        | "башня"
                )
            })
    };

    let full_mask: u16 = (1u16 << n) - 1;
    let mut plan: [u16; 8] = [0; 8];
    let mut n_plan = 0usize;
    let mut push_mask = |m: u16| {
        if m == 0 || m == full_mask || m.count_ones() < 2 || n_plan >= plan.len() {
            return;
        }
        if !plan[..n_plan].contains(&m) {
            plan[n_plan] = m;
            n_plan += 1;
        }
    };

    // 1. Drop explicitly noisy segments (company, attention, floor/unit/building clauses)
    let mut noise_drop = 0u16;
    for (i, seg) in segs.iter().enumerate() {
        if is_noise_seg(seg) {
            noise_drop |= 1u16 << i;
        }
    }
    if noise_drop != 0 {
        push_mask(full_mask & !noise_drop);
    }
    // 2. Drop leading company/building/unit segment(s)
    push_mask(full_mask & !1u16);
    if n >= 4 {
        push_mask(full_mask & !3u16);
    }
    // 3. Drop one middle segment (skipping segments that hold a 4+ digit postcode or a street-kind word)
    let is_street_seg = |seg: &str| text::words(seg, langs).iter().any(|w| text::is_street_kind(w, langs));
    for (k, seg) in segs.iter().enumerate().take(n - 1).skip(1) {
        let has_pc_digits = seg.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t.len() >= 4 && t.bytes().all(|b| b.is_ascii_digit()));
        if !has_pc_digits && !is_street_seg(seg) {
            push_mask(full_mask & !(1u16 << k));
        }
    }
    // 4. Keep first segment + trailing locality/postcode segment(s) when no middle segment is a street
    if n >= 4 && !segs[1..n - 1].iter().any(|seg| is_street_seg(seg)) {
        push_mask(1u16 | (1u16 << (n - 2)) | (1u16 << (n - 1)));
        push_mask(1u16 | (1u16 << (n - 1)));
    }

    let mut sub_q = String::with_capacity(p.q.len());
    for &mask in &plan[..n_plan] {
        sub_q.clear();
        for (i, seg) in segs.iter().enumerate() {
            if mask & (1u16 << i) != 0 {
                if !sub_q.is_empty() {
                    sub_q.push_str(", ");
                }
                sub_q.push_str(seg);
            }
        }
        let parsed = text::parse_for(&sub_q, mode);
        if parsed.nums.is_empty() {
            continue;
        }
        if has_orig_pc && !parsed.nums.iter().any(|(_, d)| *d == 0 || *d >= 4) {
            continue;
        }
        let (sub_text, comma_word) = split_words_at(&parsed.text, parsed.comma_at, langs, false);
        let n_text = sub_text.len().min(MAX_WORDS);
        if n_text == 0 || n_text + parsed.nums.len() < 3 {
            continue;
        }
        let mut sw: Vec<&str> = sub_text.iter().take(n_text).map(|w| text::synonym_of(w.as_str(), syn)).collect();
        let mut smask = 0u32;
        if let Some(cw) = comma_word {
            for i in cw..sw.len().min(32) {
                smask |= 1 << i;
            }
        }
        if langs & text::DE != 0 && sw.len() >= 3 {
            strip_de_place_qualifiers(&mut sw, &mut smask);
        }
        let sub_nums: Vec<(String, usize)> = parsed.nums.into_iter().take(32).collect();
        let mut sub_p_q = sub_q.clone();
        if p.q.ends_with(char::is_whitespace) || (mask & (1u16 << (n - 1))) == 0 || sub_q.as_bytes().last().is_some_and(u8::is_ascii_digit)
        {
            sub_p_q.push(' ');
        }
        let sub_p = Query { q: sub_p_q, ..p.clone() };
        let (mut found, _, _) = run(s, shard, &sub_p, mode, &sw, &sub_nums, smask, true, false, false, Some(0), sc, memo);
        found.retain(|h| {
            if h.hit.is_street_house() {
                return true;
            }
            let e = s.ent(h.hit.ent);
            e.kind == 1 || (e.kind == 2 && e.hnr != NONE)
        });
        if !found.is_empty() {
            let dropped = (n as u32).saturating_sub(mask.count_ones());
            let pen = (0.5 * dropped as f32).min(1.5);
            for h in &mut found {
                h.hit.score -= pen;
            }
            return found;
        }
    }
    Vec::new()
}

#[cold]
#[inline(never)]
fn score_class_words(
    s: &Shard,
    class_id: u32,
    nt: usize,
    last_chars: f32,
    m: &Marks,
    begins: &impl Fn(u32) -> f32,
) -> (bool, u32, [f32; MAX_WORDS]) {
    let mut cb = [0.0f32; MAX_WORDS];
    let mut cm = 0u32;
    let mut any = false;
    let last_bit: u16 = if nt > 0 { 1u16 << (nt - 1) } else { 0 };
    s.class(class_id).words(|t| {
        let pre = begins(t);
        let hit = m.get(t);
        let earlier_hit = hit.is_some_and(|(mk, _)| (mk & !last_bit) != 0);
        let mut bits = hit.map_or(0u16, |(mk, _)| mk) | if pre > 0.0 && !earlier_hit { last_bit } else { 0 };
        while bits != 0 {
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let mut r = hit.map_or(0.0, |(_, row)| row[i]);
            if i == nt - 1 {
                r = r.max(pre);
            }
            if r > 0.0 {
                any = true;
                cb[i] = cb[i].max(r * 0.8);
                if (r >= 0.85 || (i == nt - 1 && pre > 0.0 && last_chars >= 4.0)) && i < 32 {
                    cm |= 1 << i;
                }
            }
        }
    });
    (any, cm, cb)
}

#[inline(always)]
fn walk_names(post_off: &[u32], post_data: &[u8], ex: &Ex, mut each: impl FnMut(u32) -> bool) {
    for &(id, _) in &ex.ids {
        if !Shard::walk_postings_raw(post_off, post_data, id, &mut each) {
            return;
        }
    }
    for id in ex.range.0..ex.range.1 {
        if !Shard::walk_postings_raw(post_off, post_data, id, &mut each) {
            return;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    s: &Shard,
    shard: u16,
    p: &Query,
    mode: text::PostcodeMode,
    words: &[&str],
    nums: &[(String, usize)],
    after_comma_mask: u32,
    last_text: bool,
    typos: bool,
    speculative_exact: bool,
    partial: Option<usize>,
    sc: &mut Scratch,
    memo: Option<&Memo>,
) -> (Vec<RankedHit>, bool, bool) {
    let flt = p.filter.as_deref().filter(|f| !f.is_empty());
    if let Some(f) = flt.filter(|f| f.country.is_some()) {
        if !s.meta.cc.is_empty() && s.meta.cc != "world" && !f.matches_country(&s.meta.cc) {
            return (Vec::new(), false, false);
        }
    }
    let has_filter = flt.is_some();
    let parsed_meta = parse_of(&p.q, mode);
    let unit = parsed_meta.unit.clone();
    let house_before_comma = parsed_meta.house_before_comma;
    let has_pre_comma_num = parsed_meta.has_pre_comma_num;
    let num_after_comma_mask = parsed_meta.num_after_comma_mask;
    let allow_houses = flt.is_none_or(Filter::allows_house_number);
    let has_tag_filter = flt.is_some_and(|f| !f.include.is_empty() || !f.exclude.is_empty());
    let allow_atype = match flt.filter(|f| !f.layers.is_empty()) {
        None => [true; 9],
        Some(f) => {
            let mut at = [false; 9];
            for (idx, name) in ATYPE.iter().enumerate() {
                at[idx] = f.layers.iter().any(|l| l == name);
            }
            at
        }
    };
    let class_ok = &mut sc.class_ok;
    if has_tag_filter {
        class_ok.clear();
        class_ok.resize(s.n_classes(), 0);
    }
    let cls_cache = &mut sc.cls_cache;
    cls_cache.reset(s.n_classes());
    let adm_cache = &mut sc.adm_cache;
    adm_cache.reset();
    let m = &mut sc.marks;
    let set = &mut sc.set;
    let cands = &mut sc.cands;
    let near = &mut sc.near;
    let hits = &mut sc.hits;
    let postcodes = &mut sc.postcodes;
    cands.clear();
    near.clear();
    hits.clear();
    postcodes.clear();
    let langs = s.effective_langs();
    let nt = words.len();
    let mut kind_mask = 0u32;
    let mut connector_mask = 0u32;
    let mut admin_qual_mask = 0u32;
    let mut state_abbr_mask = 0u32;
    let check_state_abbr = nt >= 2 && matches!(s.meta.cc.as_str(), "us" | "au" | "ca" | "br");
    for (i, &w) in words.iter().enumerate().take(32) {
        if text::is_street_kind(w, langs)
            || text::short_abbr_expansion(w, langs).is_some_and(|e| text::is_street_kind(&e, langs))
            || s.is_custom_synonym_target(w)
        {
            kind_mask |= 1 << i;
        }
        if text::is_street_connector(w) {
            connector_mask |= 1 << i;
        }
        // Trailing administrative settlement qualifiers appended after a town name (`Rakvere linn`,
        // `Schöppenstedt, Stadt`, `Gelvonų mstl.`) in multi-word addresses (#63).
        if nt >= 3 && i >= 2 && (i == nt - 1 || (after_comma_mask & (1 << i)) != 0) && text::is_admin_qualifier(w, langs) {
            admin_qual_mask |= 1 << i;
        }
        // Postal state/province abbreviations (`CA`, `NY`, `NSW`, `QLD`, `ON`, `SP`) in state position:
        // matched against `adm.state` full names so OSM streets without `addr:state` abbreviations pass Pass 1.
        if check_state_abbr
            && i > 0
            && i < 16
            && ((after_comma_mask != 0 && (after_comma_mask & (1 << i)) != 0) || (after_comma_mask == 0 && i >= nt.saturating_sub(2)))
            && text::state_abbr_names(&s.meta.cc, w).is_some()
        {
            state_abbr_mask |= 1 << i;
        }
    }
    // "<town>, <street> <number>" ("Roma, Via San Fili 31"): the street's kind and the number stand only after the
    // comma, next to the street's own name.
    let before_comma_mask = if after_comma_mask != 0 { (((1u64 << nt.min(32)) - 1) as u32) & !after_comma_mask } else { 0 };
    let place_first = before_comma_mask != 0
        && !house_before_comma
        && kind_mask & before_comma_mask == 0
        && kind_mask & after_comma_mask != 0
        && after_comma_mask & !kind_mask & !connector_mask != 0;
    // There the qualifier of the town ends the words before the comma ("Mustamäe linnaosa, Ehitajate tee 46").
    if place_first && nt >= 3 {
        let last = 31 - before_comma_mask.leading_zeros() as usize;
        if last >= 1 && text::is_admin_qualifier(words[last], langs) {
            admin_qual_mask |= 1 << last;
        }
    }
    let trailing_ws = p.q.ends_with(char::is_whitespace);
    let last_prefix = last_text && !trailing_ws;
    let lens = s.lens();
    m.clear();
    let t0 = std::time::Instant::now();
    let mut exp: Vec<Ex> = Vec::with_capacity(nt);
    let mut overflow = false;
    for (i, w) in words.iter().enumerate() {
        let prefix = last_prefix && i == nt - 1;
        let strict = nt >= 2;
        // (only expansions with typos are remembered: the others cost little)
        let x = match memo.filter(|_| typos) {
            Some(memo) => {
                let k = Key { shard, flags: prefix as u8 | (strict as u8) << 1, word: (*w).into() };
                let st = if prefix { Stage::MemoLast } else { Stage::MemoWord };
                match memo.get(&k) {
                    Some(x) => {
                        stage::add_nanos(st, 1);
                        x
                    }
                    None => {
                        stage::add_nanos(st, 0);
                        let x = Arc::new(expand(s, w, prefix, typos, strict));
                        memo.put(k, x.clone());
                        x
                    }
                }
            }
            None => Arc::new(expand(s, w, prefix, typos, strict)),
        };
        let mut ids = Vec::with_capacity(x.ids.len());
        for &(id, sc) in &x.ids {
            if m.add(id, i, sc) {
                ids.push((id, sc));
            } else {
                overflow = true;
            }
        }
        exp.push(Ex { x, ids });
    }
    // Rare path (>4096 distinct expanded dictionary IDs across all query words): refill `Marks` with
    // exact/near-exact matches first so early-word typo expansions never evict later words' exact IDs.
    if overflow {
        m.clear();
        for e in &mut exp {
            e.ids.clear();
        }
        for (i, e) in exp.iter_mut().enumerate() {
            for &(id, sc) in &e.x.ids {
                if sc >= 0.99 && m.add(id, i, sc) {
                    e.ids.push((id, sc));
                }
            }
        }
        for (i, e) in exp.iter_mut().enumerate() {
            for &(id, sc) in &e.x.ids {
                if sc < 0.99 && m.add(id, i, sc) {
                    e.ids.push((id, sc));
                }
            }
        }
    }
    let t1 = std::time::Instant::now();
    // a number that is part of a name ("5th Avenue", "Straße des 17. Juni")
    let dict = s.dict();
    // (not the "3" at the end of "3-й провулок 3": the text has that number already, this one is the house)
    let last_short = nums.iter().rposition(|n| (1..=3).contains(&n.1));
    let is_house = |k: usize, n: &str| Some(k) == last_short && words.contains(&n);
    let num_word: Vec<u32> = nums.iter().enumerate().map(|(k, n)| dict.find(&n.0).filter(|_| !is_house(k, &n.0)).unwrap_or(NONE)).collect();
    // "Calle 27-D": the name's words are "27" and "d", the query's number is "27d"
    let num_split: Vec<(u32, u32)> = nums
        .iter()
        .map(|(n, digits)| {
            let (d, l) = n.split_at((*digits).min(n.len()));
            if d.is_empty() || l.len() != 1 || !l.as_bytes()[0].is_ascii_alphabetic() {
                return (NONE, NONE);
            }
            match (dict.find(d), dict.find(l)) {
                (Some(d), Some(l)) => (d, l),
                _ => (NONE, NONE),
            }
        })
        .collect();
    let has_num_word = num_word.iter().any(|&w| w != NONE) || num_split.iter().any(|w| w.0 != NONE);
    // Synthetic postcode postings (`\x1f<norm_pc>`): O(1) Bloom check + zero-alloc dict lookup.
    // On older shards without postcode postings this skips immediately via the Bloom filter.
    let mut pc_word: [(u8, u32); 4] = [(0, NONE); 4];
    let mut n_pc_word = 0usize;
    for (k, (q, digits)) in nums.iter().enumerate() {
        if n_pc_word >= pc_word.len() {
            break;
        }
        if (*digits == 0 || *digits >= 4) && q.len() >= 3 && q.len() <= 16 {
            let mut key = [0u8; 20];
            key[0] = 0x1f;
            key[1..1 + q.len()].copy_from_slice(q.as_bytes());
            if let Ok(ks) = std::str::from_utf8(&key[..1 + q.len()]) {
                if s.may_have_word(ks) {
                    if let Some(id) = dict.find(ks) {
                        pc_word[n_pc_word] = (k as u8, id);
                        n_pc_word += 1;
                    }
                }
            }
        }
    }
    // Synthetic house-number postings (`\x1e<norm_hn>`): O(1) Bloom check + zero-alloc dict lookup.
    // On older shards without house-number postings this skips immediately via the Bloom filter.
    // Tuple: `(num_idx, word_id, is_base_num)` so unit-only postings never mark `nums[0]` completely covered.
    let mut hn_word: [(u8, u32, bool); 4] = [(0, NONE, false); 4];
    let mut n_hn_word = 0usize;
    if allow_houses {
        let mut push_hn = |k: u8, raw: &str, is_base: bool| {
            if n_hn_word >= hn_word.len() {
                return;
            }
            let norm = norm_num(raw);
            if !norm.is_empty() && norm.len() <= 16 {
                let mut key = [0u8; 20];
                key[0] = 0x1e;
                key[1..1 + norm.len()].copy_from_slice(norm.as_bytes());
                if let Ok(ks) = std::str::from_utf8(&key[..1 + norm.len()]) {
                    if s.may_have_word(ks) {
                        if let Some(id) = dict.find(ks) {
                            if let Some(slot) = hn_word[..n_hn_word].iter_mut().find(|x| x.1 == id) {
                                slot.2 |= is_base;
                            } else {
                                hn_word[n_hn_word] = (k, id, is_base);
                                n_hn_word += 1;
                            }
                        }
                    }
                }
            }
        };
        if let Some((house, whole)) = unit.as_ref() {
            if let Some(k) = nums.iter().position(|(q, _)| q == house) {
                push_hn(k as u8, whole, false);
            }
        }
        for (k, (q, _)) in nums.iter().enumerate() {
            push_hn(k as u8, q, true);
        }
    }
    // Restrict `\x1e<hn>` street-word intersections to the street side of any comma so a post-comma city word
    // (e.g. `"baltimore"`, `"san jose"`, `"budapest"`, `"ferrara"`, `"salto"`) never intersects `\x1e<hn>` against
    // streets NAMED after that city instead of streets IN that city. Recognize post-comma compound street suffixes
    // (`"Sachsen, Hauptstraße 10"`, `"Berlin 10115, Friedrichstraße 10"`), post-comma-only house numbers
    // (`"Wien, Graben 5"`, `"Berlin, Unter den Linden 10"`, `"New York, Broadway 100"`, `"Seoul, Gangnam-gu, Teheran-ro 152"`),
    // and postcode-only prefixes (`"10115, Main St 12"`).
    let pre_has_suffix = before_comma_mask != 0
        && words.iter().enumerate().take(32).any(|(i, w)| {
            (before_comma_mask & (1 << i)) != 0 && text::split_suffix(w, langs).is_some_and(|(_, suf)| text::is_street_kind(suf, langs))
        });
    let post_has_suffix = after_comma_mask != 0
        && words.iter().enumerate().take(32).any(|(i, w)| {
            (after_comma_mask & (1 << i)) != 0 && text::split_suffix(w, langs).is_some_and(|(_, suf)| text::is_street_kind(suf, langs))
        });
    let pre_num_is_pc = pc_word[..n_pc_word].iter().any(|&(pk, _)| (num_after_comma_mask & (1u32 << pk)) == 0);
    let is_4digit_pc_cc = matches!(
        s.meta.cc.as_str(),
        "at" | "ch"
            | "be"
            | "dk"
            | "no"
            | "hu"
            | "au"
            | "nz"
            | "za"
            | "si"
            | "bg"
            | "lu"
            | "li"
            | "al"
            | "am"
            | "cy"
            | "ge"
            | "lv"
            | "mk"
            | "md"
            | "ph"
            | "tn"
            | "ve"
            | "bd"
    );
    let is_post_house_tok = |k: usize, q: &str, lead: usize| {
        k < 32
            && (num_after_comma_mask & (1 << k)) != 0
            && !pc_word[..n_pc_word].iter().any(|&(pk, _)| pk as usize == k)
            && ((1..=3).contains(&lead)
                || (lead == 4 && (q.len() > 4 || !is_4digit_pc_cc))
                || (lead == 0 && text::is_house_number_in(q, &s.meta.cc)))
    };
    let has_pre_house = house_before_comma
        || nums.iter().enumerate().any(|(k, (_, lead))| {
            k < 32
                && (num_after_comma_mask & (1 << k)) == 0
                && (1..=3).contains(lead)
                && !pc_word[..n_pc_word].iter().any(|&(pk, _)| pk as usize == k)
        });
    let has_post_house = nums.iter().enumerate().any(|(k, (q, lead))| is_post_house_tok(k, q, *lead));
    let post_only_house = !has_pre_house && (kind_mask & before_comma_mask) == 0 && !pre_has_suffix && has_post_house;
    let eff_place_first = place_first
        || (after_comma_mask != 0
            && (before_comma_mask == 0
                || post_only_house
                || (post_has_suffix && !pre_has_suffix && !house_before_comma && (kind_mask & before_comma_mask) == 0)));
    let hn_side_mask: u32 = if after_comma_mask == 0 {
        u32::MAX
    } else if eff_place_first {
        after_comma_mask
    } else {
        before_comma_mask
    };
    let hn_has_hb = exp.iter().enumerate().take(nt).any(|(i, ex)| {
        if i < 32 && (hn_side_mask & (1 << i)) == 0 {
            return false;
        }
        let is_pfx_i = last_prefix && i == nt - 1 && ex.range.1 > ex.range.0;
        let is_skip = i < 32 && (kind_mask | admin_qual_mask | state_abbr_mask | connector_mask) & (1 << i) != 0;
        let max_b = if is_skip { 512 * 1024 } else { 1024 * 1024 };
        if is_pfx_i {
            ex.bytes > 0 && ex.range.1 - ex.range.0 <= 2048 && ex.bytes <= 2 * 1024 * 1024
        } else {
            ex.bytes > 0 && ex.bytes <= max_b
        }
    });
    let hn_has_small = hn_word[..n_hn_word].iter().any(|&(nk, hid, _)| {
        !pc_word[..n_pc_word].iter().any(|&(pk, _)| pk == nk) && {
            let b = s.post_bytes(hid, hid + 1);
            b > 0 && b <= 24 * 1024
        }
    });
    let hn_can_intersect = allow_houses
        && n_hn_word > 0
        && p.lon.is_none()
        && p.bbox.is_none()
        && !has_filter
        && !typos
        && partial.is_none()
        && !p.interpolate
        && nums.len() == 1
        && hn_word[..n_hn_word].iter().any(|&(nk, hid, is_base)| {
            is_base && nk == 0 && !pc_word[..n_pc_word].iter().any(|&(pk, _)| pk == nk) && s.post_bytes(hid, hid + 1) <= 1024 * 1024
        })
        && (hn_has_hb || hn_has_small);
    let (plo, phi) = exp[nt - 1].range;
    let pchars = exp[nt - 1].chars;
    let begins = |t: u32| -> f32 {
        if t >= plo && t < phi && lens[t as usize] as f32 > pchars {
            prefix_score(pchars, lens[t as usize] as f32)
        } else {
            0.0
        }
    };

    // ---- the entries to check: every entry of a word that is not too common; else the most important ones of
    // the rarest word and those around the centre of the map
    s.begin_prefetch();
    let mut pf_budget = 24usize;
    let (post_off, post_data) = s.post_slices();
    let (adm_off, adm_data) = s.adm_mem_slices();
    // Every answer names or lies in every word of the query (all but one, from three words on). So it is enough
    // to start from the rarest word: the entries that carry it in their name, and the entries of the places it
    // names that carry another word of the query. When typos are tried the second rarest too, should the rarest
    // be the word an answer may lack.
    let cost = |i: usize| if nt == 1 { exp[i].bytes } else { exp[i].bytes.saturating_add(exp[i].place_bytes) };
    let mut order: Vec<usize> = (0..nt).collect();
    order.sort_by_key(|&i| ((i < 32 && state_abbr_mask & (1 << i) != 0) as u8, cost(i)));
    // From three words on an answer may lack one. Where words are pairs of characters (Chinese, Japanese, Thai),
    // one wrong character breaks two pairs, and a pair across the border of a town and a street ("市岩" in
    // "佐久市岩村田") is in no name: one in three may be missing.
    let is_pair: Vec<bool> = words.iter().map(|w| w.chars().any(text::is_ngram_script)).collect();
    let pairs = is_pair.iter().filter(|&&p| p).count();
    let allowed = if nt >= 3 { (pairs / 3).max(1) } else { 0 };
    // (as many words to start from as may be missing, and one: an answer has at least one of them)
    let mut pivots = if pairs >= 3 && typos {
        allowed + 1
    } else if nt >= 3 && typos {
        2
    } else {
        1
    };
    // Never let a generic street-kind word (e.g. "ulice" in Czech or "ulica" in Polish when OSM omits it from
    // street names) or trailing admin qualifier (e.g. "mstl", "linn", "Stadt") starve the distinctive street/town
    // pivot when it sorts first by posting cost (#45, #63).
    if nt >= 2 && order[0] < 32 && (kind_mask | admin_qual_mask) & (1 << order[0]) != 0 {
        pivots = pivots.max(2);
    }
    if cost(order[0]) <= CAP_BYTES {
        for &i in order.iter().take(pivots) {
            if cost(i) > CAP_BYTES || pf_budget == 0 {
                continue;
            }
            s.prefetch_postings(&exp[i].ids, exp[i].range, &mut pf_budget);
            if nt > 1 && !exp[i].places.is_empty() {
                s.prefetch_adm_members(&exp[i].places, &mut pf_budget);
                if exp[i].place_bytes > SMALL_PLACE {
                    for k in (0..nt).filter(|&k| k != i && exp[k].bytes <= WALK_BYTES) {
                        s.prefetch_postings(&exp[k].ids, exp[k].range, &mut pf_budget);
                        if pf_budget == 0 {
                            break;
                        }
                    }
                }
            }
        }
        let mut skipped_pivot = false;
        for &i in order.iter().take(pivots) {
            if cost(i) > CAP_BYTES {
                skipped_pivot = true;
                continue;
            }
            walk_names(post_off, post_data, &exp[i], |e| {
                cands.push(e);
                true
            });
            if exp[i].places.is_empty() || nt == 1 {
                continue;
            }
            if exp[i].place_bytes <= SMALL_PLACE {
                for &a in &exp[i].places {
                    Shard::walk_adm_members_raw(adm_off, adm_data, a, |e| cands.push(e));
                }
                continue;
            }
            set.clear();
            for &a in &exp[i].places {
                Shard::walk_adm_members_raw(adm_off, adm_data, a, |e| set.add(e));
            }
            for k in (0..nt).filter(|&k| k != i && exp[k].bytes <= WALK_BYTES) {
                walk_names(post_off, post_data, &exp[k], |e| {
                    if set.has(e) {
                        cands.push(e);
                    }
                    true
                });
            }
        }
        // When a rare cross-boundary CJK pair (e.g. "市本" in "仙台市本町") took order[0] and the next pivot
        // exceeded CAP_BYTES, also intersect the two rarest remaining words so valid entries are not starved.
        if skipped_pivot && pairs >= 2 && nt >= 3 {
            let mut rest: Vec<usize> = order[1..].to_vec();
            rest.sort_by_key(|&i| exp[i].bytes);
            let (a, b) = (rest[0], rest[1]);
            for (u, v, both) in [(a, b, true), (b, a, false)] {
                if !both && (exp[v].places.is_empty() || exp[v].place_bytes > 2 * COMMON_WALK) {
                    continue;
                }
                set.clear();
                let mut held = 0;
                walk_names(post_off, post_data, &exp[u], |e| {
                    set.add(e);
                    held += 1;
                    held < SET_IDS
                });
                if both && exp[v].bytes <= COMMON_WALK {
                    walk_names(post_off, post_data, &exp[v], |e| {
                        if set.has(e) {
                            cands.push(e);
                        }
                        true
                    });
                }
                if exp[v].place_bytes <= 2 * COMMON_WALK {
                    for &t in &exp[v].places {
                        Shard::walk_adm_members_raw(adm_off, adm_data, t, |e| {
                            if set.has(e) {
                                cands.push(e);
                            }
                        });
                    }
                }
            }
        }
        // Exact pass-1 pre-intersection (step 36): when every query word must match (`speculative_exact` or
        // `allowed == 0`) and `cands` is large enough that walking a small second/third word's postings pays back
        // far more in `Score` (especially under tight RAM caps where each candidate faults `EntHot`/`AdmData`)
        // than it costs in `Gather`, intersect before decoding entries. For numeric address queries (`kind_town`
        // is impossible), intersect down to 48 candidates across up to 2 exact words so `SMALL_PLACE` dumps shrink
        // from thousands of town entries to a handful of matching streets.
        let min_pre_cands = if !nums.is_empty() { 48 } else { 600 };
        if !typos
            && partial.is_none()
            && (speculative_exact || (allowed == 0 && !nums.is_empty() && nums.iter().all(|(_, d)| *d > 0 && *d <= 3)))
            && nt >= 2
            && cands.len() > min_pre_cands
        {
            let mut passes = 0usize;
            for &k in &order[1..] {
                if cands.len() <= min_pre_cands || passes >= 2 {
                    break;
                }
                let is_last_pfx = last_prefix && k == nt - 1;
                let is_skip = k < 32 && (kind_mask | admin_qual_mask | state_abbr_mask) & (1 << k) != 0;
                let max_walk = if !nums.is_empty() {
                    (cands.len().saturating_mul(48)).min(128_000)
                } else {
                    (cands.len().saturating_mul(12)).min(64_000)
                };
                if is_last_pfx || is_skip || exp[k].bytes.saturating_add(exp[k].place_bytes) > max_walk {
                    continue;
                }
                set.clear();
                walk_names(post_off, post_data, &exp[k], |e| {
                    set.add(e);
                    true
                });
                for &a in &exp[k].places {
                    Shard::walk_adm_members_raw(adm_off, adm_data, a, |e| set.add(e));
                }
                if set.used < SET_MAX {
                    cands.retain(|&e| set.has(e));
                    passes += 1;
                }
            }
        }
    } else if nt >= 2 {
        // every word is common: the entries that carry the two rarest by name, or one by name in a place the
        // other names. Demote state abbreviations and generic street-kind / connector words (`"carrer"`, `"de"`,
        // `"rue"`, `"la"`) so queries like `"40 Carrer de Sa"` or `"20 Rue de la Ju"` never waste an intersection
        // on `kind ∩ connector` dumping thousands of unrelated streets and blocking `pfx_filter`.
        order.sort_by_key(|&i| {
            let demote = if i < 32 && state_abbr_mask & (1 << i) != 0 {
                2u8
            } else if i < 32 && (kind_mask | connector_mask) & (1 << i) != 0 {
                1u8
            } else {
                0u8
            };
            ((exp[i].bytes == 0) as u8, demote, exp[i].bytes)
        });
        let (mut a, mut b) = (order[0], order[1]);
        // Never pivot an all-common fallback scan on a wide alphabetical prefix range (`"sa*"`, `"sal*"`, `"p*"`)
        // when another exact query word exists (`"carrer"`, `"strada"`, `"pasaje"`): walking a prefix range in
        // dictionary order stops inside the first 1-2 alphabetical words instead of scanning by importance.
        if last_prefix && a == nt - 1 && phi.saturating_sub(plo) > 32 && exp[b].bytes > 0 {
            std::mem::swap(&mut a, &mut b);
        }
        if after_comma_mask != 0 && a < 32 && after_comma_mask & (1 << a) != 0 {
            if let Some(&pre) =
                order.iter().find(|&&i| i < 32 && after_comma_mask & (1 << i) == 0 && kind_mask & (1 << i) == 0 && exp[i].bytes > 0)
            {
                b = a;
                a = pre;
            }
        } else if exp[a].place_bytes > 2 * COMMON_WALK {
            if let Some(&st) = order.iter().find(|&&i| {
                i != a
                    && (i >= 32 || (kind_mask | admin_qual_mask | state_abbr_mask) & (1 << i) == 0)
                    && exp[i].place_bytes <= 2 * COMMON_WALK
                    && exp[i].bytes > 0
            }) {
                b = a;
                a = st;
            }
        }
        s.prefetch_postings(&exp[a].ids, exp[a].range, &mut pf_budget);
        if exp[b].bytes <= COMMON_WALK {
            s.prefetch_postings(&exp[b].ids, exp[b].range, &mut pf_budget);
        }
        if exp[b].place_bytes <= 2 * COMMON_WALK {
            s.prefetch_adm_members(&exp[b].places, &mut pf_budget);
        }
        if exp[a].place_bytes <= 2 * COMMON_WALK {
            s.prefetch_adm_members(&exp[a].places, &mut pf_budget);
        }
        for (u, v, both) in [(a, b, true), (b, a, false)] {
            if !both && (exp[v].places.is_empty() || exp[v].place_bytes > 2 * COMMON_WALK) {
                continue;
            }
            set.clear();
            let mut held = 0;
            walk_names(post_off, post_data, &exp[u], |e| {
                set.add(e);
                held += 1;
                held < SET_IDS
            });
            if both && exp[v].bytes <= COMMON_WALK {
                walk_names(post_off, post_data, &exp[v], |e| {
                    if set.has(e) {
                        cands.push(e);
                    }
                    true
                });
            }
            if exp[v].place_bytes <= 2 * COMMON_WALK {
                for &t in &exp[v].places {
                    Shard::walk_adm_members_raw(adm_off, adm_data, t, |e| {
                        if set.has(e) {
                            cands.push(e);
                        }
                    });
                }
            } else if both && after_comma_mask != 0 && !place_first && v < 32 && (after_comma_mask & (1 << v)) != 0 {
                // Multi-word city whose individual word's `AdmMem` exceeds `2 * COMMON_WALK` (e.g. `"Saint Charles"`,
                // `"San Jose"`, `"Ciudad de la Costa"`): intersect the sorted admin-place lists of two post-comma words
                // (including `"st"`/`"saint"` which sits in `kind_mask` for English streets) so only places actually
                // containing BOTH words are walked against `set`.
                if let Some(w2) = (0..nt).find(|&k| {
                    k != v
                        && k < 32
                        && (after_comma_mask & (1 << k)) != 0
                        && (connector_mask | admin_qual_mask | state_abbr_mask) & (1 << k) == 0
                        && !exp[k].places.is_empty()
                }) {
                    let (p1, p2) = (&exp[v].places, &exp[w2].places);
                    let mut shared: Vec<u32> = Vec::new();
                    let (mut i1, mut i2) = (0usize, 0usize);
                    let mut shared_bytes = 0usize;
                    while i1 < p1.len() && i2 < p2.len() {
                        match p1[i1].cmp(&p2[i2]) {
                            std::cmp::Ordering::Less => i1 += 1,
                            std::cmp::Ordering::Greater => i2 += 1,
                            std::cmp::Ordering::Equal => {
                                let t = p1[i1];
                                shared_bytes = shared_bytes.saturating_add(s.adm_member_bytes(t));
                                shared.push(t);
                                i1 += 1;
                                i2 += 1;
                            }
                        }
                    }
                    if !shared.is_empty() && shared_bytes <= 2 * COMMON_WALK {
                        s.prefetch_adm_members(&shared, &mut pf_budget);
                        for t in shared {
                            Shard::walk_adm_members_raw(adm_off, adm_data, t, |e| {
                                if set.has(e) {
                                    cands.push(e);
                                }
                            });
                        }
                    }
                }
            }
            if both {
                // the rarer word's entries inside the bounding box or around the centre of the map, plus its
                // most important entries when no hard bbox restricts the query (so a position bias in Midtown
                // or another city never hides an explicitly named outer-borough or remote address)
                let want_num = !nums.is_empty();
                if let Some(b) = p.bbox {
                    in_bbox(s, b, p.lon.zip(p.lat), set, held < SET_IDS, near);
                } else {
                    let near_before = near.len();
                    let mut set_valid = true;
                    if let (Some(lon), Some(lat)) = (p.lon, p.lat) {
                        let cap = if want_num { 1000 } else { 300 };
                        if held >= SET_IDS && exp[u].bytes <= 1024 * 1024 {
                            around_mega(s, lon, lat, post_off, post_data, &exp[u], set, cap, near);
                            set_valid = false;
                        } else {
                            around(s, lon, lat, set, cap, near);
                        }
                    }
                    if p.lon.is_none() || want_num {
                        if hn_can_intersect {
                            // Keep a small top-64 fallback in case the queried house number is absent on the
                            // street; exact house-bearing streets are intersected in `PostData` below.
                            if cands.len() < 64 {
                                let mut n = 0usize;
                                walk_names(post_off, post_data, &exp[u], |e| {
                                    cands.push(e);
                                    n += 1;
                                    n < 64 && cands.len() < MAX_CANDIDATES
                                });
                            }
                        } else {
                            let local_found = near.len() > near_before;
                            let hot_scan = s.hot_view();
                            // When walking a street-kind word `u` (`"strada"`, `"pasaje"`, `"carrer"`, `"rue"`)
                            // in a comma-less query while the trailing word is a street-name prefix `[plo, phi)`
                            // whose postings exceeded `COMMON_WALK`:
                            // - Tier A (`set_valid && phi - plo <= 512`): stride across each word's sequential
                            //   `PostData` top entries and intersect against `set` with ZERO random `EntHot` faults.
                            // - Tier B: tightly bounded `EntHot` scan (<= 350) excluding `u`'s own word IDs so
                            //   `"Pasaje"` never self-matches `"p*"`.
                            // Never fire on non-kind `u` or post-comma queries (`"Main St, Sa"`, `"Via Roma, Mil"`)
                            // where the trailing prefix may name a city in `e.adm` rather than the street's own tokens.
                            let pfx_filter = last_prefix
                                && after_comma_mask == 0
                                && u < 32
                                && kind_mask & (1 << u) != 0
                                && plo < phi
                                && u != nt - 1
                                && cands.len() < 128
                                && exp[nt - 1].bytes > COMMON_WALK;
                            if pfx_filter {
                                let n_pfx = (phi - plo) as usize;
                                if set_valid && n_pfx <= 512 {
                                    let per_w = (1600 / n_pfx.max(1)).clamp(4, 32);
                                    for pid in plo..phi {
                                        if exp[u].ids.iter().any(|&(uid, _)| uid == pid) {
                                            continue;
                                        }
                                        let mut taken = 0usize;
                                        Shard::walk_postings_raw(post_off, post_data, pid, |e| {
                                            if set.has(e) {
                                                cands.push(e);
                                            }
                                            taken += 1;
                                            taken < per_w && cands.len() < MAX_CANDIDATES
                                        });
                                        if cands.len() >= MAX_CANDIDATES {
                                            break;
                                        }
                                    }
                                } else if set_valid && n_pfx > 512 {
                                    // Wide prefix (`"40 Carrer de Sa"`, `"2 Via Pa"`, `"54 Rue des V"`, `"3 Strada L"`):
                                    // scan `PostOff` sequentially (zero `EntHot` faults) to find the top 48 highest-
                                    // frequency words in `[plo, phi)` and intersect their top postings against `set`.
                                    let mut best_w: [(usize, u32); 48] = [(0, 0); 48];
                                    let mut n_bw = 0usize;
                                    let mut min_b = 0usize;
                                    let scan_end = phi.min(plo.saturating_add(32_768));
                                    for pid in plo..scan_end {
                                        let pb = s.post_bytes(pid, pid + 1);
                                        if pb == 0 || (n_bw == best_w.len() && pb <= min_b) {
                                            continue;
                                        }
                                        if exp[u].ids.iter().any(|&(uid, _)| uid == pid) {
                                            continue;
                                        }
                                        if n_bw < best_w.len() {
                                            best_w[n_bw] = (pb, pid);
                                            n_bw += 1;
                                            if n_bw == best_w.len() {
                                                min_b = best_w.iter().map(|x| x.0).min().unwrap_or(0);
                                            }
                                        } else if let Some(slot) = best_w.iter_mut().min_by_key(|x| x.0) {
                                            *slot = (pb, pid);
                                            min_b = best_w.iter().map(|x| x.0).min().unwrap_or(0);
                                        }
                                    }
                                    best_w[..n_bw].sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
                                    for &(_, pid) in &best_w[..n_bw] {
                                        let mut taken = 0usize;
                                        Shard::walk_postings_raw(post_off, post_data, pid, |e| {
                                            if set.has(e) {
                                                cands.push(e);
                                            }
                                            taken += 1;
                                            taken < 48 && cands.len() < MAX_CANDIDATES
                                        });
                                        if cands.len() >= MAX_CANDIDATES {
                                            break;
                                        }
                                    }
                                }
                                if cands.len() < 32 {
                                    let mut pfx_toks = [0u32; 96];
                                    let mut pfx_cursor = (usize::MAX, 0usize, 0usize);
                                    let mut n = 0usize;
                                    let mut matched = 0usize;
                                    let mut numbered = 0usize;
                                    let max_scan = if local_found { 200 } else { 350 };
                                    walk_names(post_off, post_data, &exp[u], |e| {
                                        n += 1;
                                        let (ent, ntok) = match &hot_scan {
                                            Some(h) => h.ent_hot(e, Some(&mut pfx_toks)),
                                            None => s.ent_tokens(e, &mut pfx_toks, &mut pfx_cursor),
                                        };
                                        if pfx_toks[..ntok]
                                            .iter()
                                            .any(|&t| t >= plo && t < phi && !exp[u].ids.iter().any(|&(uid, _)| uid == t))
                                        {
                                            let is_num_st = ent.kind == 1 && ent.nnum > 0;
                                            if !want_num || is_num_st || matched < 16 {
                                                cands.push(e);
                                                matched += 1;
                                                if is_num_st {
                                                    numbered += 1;
                                                }
                                            }
                                        }
                                        n < max_scan
                                            && cands.len() < MAX_CANDIDATES
                                            && if want_num { numbered < 32 && matched < 48 } else { matched < 32 }
                                    });
                                }
                            } else {
                                // If `u ∩ v` was complete (`held < SET_IDS`, `exp[v]` walked in full, and `v` is not
                                // a state abbreviation resolved via full `adm.state` name) and already yielded plenty
                                // of candidates, skip or tightly cap un-intersected single-word `u` dumps.
                                let v_complete = held < SET_IDS
                                    && (v >= 32 || state_abbr_mask & (1 << v) == 0)
                                    && exp[v].bytes <= COMMON_WALK
                                    && exp[v].place_bytes <= 2 * COMMON_WALK;
                                let skip_dump = v_complete && nt == 2 && !cands.is_empty() && (kind_mask == 0 || nums.is_empty());
                                if !skip_dump {
                                    let cityless_num_pfx =
                                        !typos && p.lon.is_none() && p.bbox.is_none() && after_comma_mask == 0 && want_num;
                                    let base_cap = if v_complete && cands.len() >= 128 {
                                        256
                                    } else if cityless_num_pfx {
                                        500
                                    } else {
                                        1500
                                    };
                                    let max_scan = if local_found || base_cap < 1500 {
                                        if cityless_num_pfx {
                                            1200
                                        } else {
                                            1000
                                        }
                                    } else {
                                        4000
                                    };
                                    let mut n = 0usize;
                                    let mut numbered = 0usize;
                                    walk_names(post_off, post_data, &exp[u], |e| {
                                        n += 1;
                                        if n <= base_cap {
                                            cands.push(e);
                                            if want_num && !local_found {
                                                let ent = match &hot_scan {
                                                    Some(h) => h.ent_hot(e, None).0,
                                                    None => s.ent(e),
                                                };
                                                if ent.kind == 1 && ent.nnum > 0 {
                                                    numbered += 1;
                                                }
                                            }
                                            n < base_cap || (want_num && !local_found && numbered < 64)
                                        } else {
                                            let ent = match &hot_scan {
                                                Some(h) => h.ent_hot(e, None).0,
                                                None => s.ent(e),
                                            };
                                            if ent.kind == 1 && ent.nnum > 0 {
                                                cands.push(e);
                                                numbered += 1;
                                            }
                                            numbered < 64 && n < max_scan && cands.len() < MAX_CANDIDATES
                                        }
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    } else {
        // one common word: its most important entries, and its entries inside the bounding box or around the map centre
        // When a Photon filter (osm_tag/layer) is active, scan deeper per word so lower-importance matching
        // POIs (e.g. `q=Wien&osm_tag=amenity:cafe`) are not crowded out by the top 40 unfiltered entries.
        // Likewise, for ultra-common street names (e.g. "Bahnhofstraße 1", "Kirchstraße 1") whose top 40
        // postings are all high-importance stations/churches/POIs sitting on that street, scan deeper to
        // collect actual streets (with house numbers when numbers were queried).
        let i = 0;
        s.prefetch_postings(&exp[i].ids, exp[i].range, &mut pf_budget);
        let per_word = if has_filter {
            2000
        } else if nums.is_empty() {
            (p.limit.saturating_mul(4)).clamp(16, 40)
        } else {
            40
        };
        let cands_cap = if has_filter {
            MAX_CANDIDATES
        } else if nums.is_empty() && p.lon.is_none() {
            1000
        } else {
            4000
        };
        let want_num = !has_filter && !nums.is_empty() && !hn_can_intersect;
        let hot_scan = s.hot_view();
        for &(id, dist) in exp[i].ids.iter().take(3000) {
            if has_filter || dist > 0.0 {
                cands.extend(s.postings(id).take(per_word));
            } else {
                let mut seen = 0usize;
                let mut places = 0usize;
                let mut streets = 0usize;
                let mut numbered = 0usize;
                for e in s.postings(id) {
                    if seen < per_word {
                        cands.push(e);
                        seen += 1;
                        let ent = match &hot_scan {
                            Some(h) => h.ent_hot(e, None).0,
                            None => s.ent(e),
                        };
                        if ent.kind == 0 {
                            places += 1;
                        } else if ent.kind == 1 {
                            streets += 1;
                            if ent.nnum > 0 {
                                numbered += 1;
                            }
                        }
                        if seen == per_word
                            && (cands.len() >= cands_cap || (want_num && numbered >= 32) || (!want_num && (places > 0 || streets >= 16)))
                        {
                            break;
                        }
                    } else if want_num {
                        seen += 1;
                        let ent = match &hot_scan {
                            Some(h) => h.ent_hot(e, None).0,
                            None => s.ent(e),
                        };
                        if ent.kind == 1 && ent.nnum > 0 {
                            cands.push(e);
                            numbered += 1;
                        }
                        if numbered >= 128 || seen >= 2500 || cands.len() >= cands_cap {
                            break;
                        }
                    } else {
                        seen += 1;
                        let ent = match &hot_scan {
                            Some(h) => h.ent_hot(e, None).0,
                            None => s.ent(e),
                        };
                        if ent.kind == 1 {
                            cands.push(e);
                            streets += 1;
                        }
                        if streets >= 32 || seen >= 2000 || cands.len() >= cands_cap {
                            break;
                        }
                    }
                }
            }
            if cands.len() >= cands_cap {
                break;
            }
        }
        let (lo, hi) = exp[i].range;
        if hi > lo && cands.len() < cands_cap {
            // `prefix_top` ranks purely by global importance (cities, schools, stations, banks — almost all with
            // `nnum == 0`). When a house number is queried (`want_num`), also pick the highest-frequency words in
            // `[lo, hi)` via sequential `PostOff` scan so major streets (`Szkolna`, `Kiefernstraße`, `Sokołowska`)
            // are never starved behind houseless POIs like `Szkoła Podstawowa`.
            let top = if !has_filter && !want_num && (hi - lo) as usize > PFX_MIN_WORDS { s.prefix_top(words[i]) } else { None };
            match top {
                Some(top) => cands.extend_from_slice(top),
                None => {
                    let n_range = (hi - lo) as usize;
                    if want_num && n_range > 256 {
                        if let Some(ptop) = s.prefix_top(words[i]) {
                            cands.extend_from_slice(ptop);
                        }
                        let mut best_w: [(usize, u32); 32] = [(0, 0); 32];
                        let mut n_bw = 0usize;
                        let mut min_b = 0usize;
                        let scan_end = hi.min(lo.saturating_add(16_384));
                        for id in lo..scan_end {
                            let pb = s.post_bytes(id, id + 1);
                            if pb == 0 || (n_bw == best_w.len() && pb <= min_b) {
                                continue;
                            }
                            if n_bw < best_w.len() {
                                best_w[n_bw] = (pb, id);
                                n_bw += 1;
                                if n_bw == best_w.len() {
                                    min_b = best_w.iter().map(|x| x.0).min().unwrap_or(0);
                                }
                            } else if let Some(slot) = best_w.iter_mut().min_by_key(|x| x.0) {
                                *slot = (pb, id);
                                min_b = best_w.iter().map(|x| x.0).min().unwrap_or(0);
                            }
                        }
                        best_w[..n_bw].sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
                        let mut total_hot_scans = 0usize;
                        for &(_, id) in &best_w[..n_bw] {
                            let mut seen = 0usize;
                            let mut numbered = 0usize;
                            for e in s.postings(id) {
                                if seen < 32 {
                                    cands.push(e);
                                    seen += 1;
                                } else {
                                    if total_hot_scans >= 400 || seen >= 256 || numbered >= 32 {
                                        break;
                                    }
                                    seen += 1;
                                    total_hot_scans += 1;
                                    let ent = match &hot_scan {
                                        Some(h) => h.ent_hot(e, None).0,
                                        None => s.ent(e),
                                    };
                                    if ent.kind == 1 && ent.nnum > 0 {
                                        cands.push(e);
                                        numbered += 1;
                                    }
                                }
                                if cands.len() >= cands_cap {
                                    break;
                                }
                            }
                            if cands.len() >= cands_cap {
                                break;
                            }
                        }
                    } else if want_num && n_range <= 256 {
                        let per_pfx = (cands_cap / n_range.max(1)).clamp(24, 64);
                        let mut total_hot_scans = 0usize;
                        for id in lo..hi {
                            let mut seen = 0usize;
                            let mut numbered = 0usize;
                            for e in s.postings(id) {
                                if seen < per_pfx {
                                    cands.push(e);
                                    seen += 1;
                                } else {
                                    if total_hot_scans >= 300 || seen >= 256 || numbered >= 48 {
                                        break;
                                    }
                                    seen += 1;
                                    total_hot_scans += 1;
                                    let ent = match &hot_scan {
                                        Some(h) => h.ent_hot(e, None).0,
                                        None => s.ent(e),
                                    };
                                    if ent.kind == 1 && ent.nnum > 0 {
                                        cands.push(e);
                                        numbered += 1;
                                    }
                                }
                                if cands.len() >= cands_cap {
                                    break;
                                }
                            }
                            if cands.len() >= cands_cap {
                                break;
                            }
                        }
                    } else {
                        for id in (lo..hi).take(3000) {
                            cands.extend(s.postings(id).take(per_word));
                            if cands.len() >= cands_cap {
                                break;
                            }
                        }
                    }
                }
            }
        }
        if p.bbox.is_some() || (p.lon.is_some() && p.lat.is_some()) {
            set.clear();
            let mut held = 0;
            walk_names(post_off, post_data, &exp[i], |e| {
                set.add(e);
                held += 1;
                held < SET_IDS
            });
            if let Some(b) = p.bbox {
                in_bbox(s, b, p.lon.zip(p.lat), set, held < SET_IDS, near);
            } else if let (Some(lon), Some(lat)) = (p.lon, p.lat) {
                around(s, lon, lat, set, if !nums.is_empty() { 1000 } else { 300 }, near);
            }
        }
    }
    let mut pc_guided_hits = false;
    let mut hn_guided_hits = false;
    // Postcode-guided candidate intersection: when the query carries an exact postcode and normal gathering
    // was large, empty, or in the typo/fallback pass (e.g. common street names like "Grande Rue 18 63460" or
    // wrong rural commune sharing the same 5-digit postcode), intersect the postcode's entries with the rarest
    // street words into `near` so village streets are never crowded out by `MAX_CANDIDATES`.
    if n_pc_word > 0 && (typos || nums.len() >= 2 || cands.len() >= 500 || cands.is_empty() || cost(order[0]) > CAP_BYTES) {
        let near_before_pc = near.len();
        let mut by_name_bytes: [usize; MAX_WORDS] = [0; MAX_WORDS];
        let mut n_by = 0usize;
        let mut skipped_street_mask: u16 = 0;
        for (i, ex) in exp.iter().enumerate().take(nt) {
            if ex.bytes > 0 && ex.bytes <= 256 * 1024 {
                by_name_bytes[n_by] = i;
                n_by += 1;
            } else if ex.bytes > 256 * 1024 && i < 16 && (kind_mask | admin_qual_mask | state_abbr_mask) & (1 << i) == 0 {
                skipped_street_mask |= 1u16 << i;
            }
        }
        by_name_bytes[..n_by].sort_by_key(|&i| {
            let is_skip = (i < 32 && (kind_mask | admin_qual_mask | state_abbr_mask) & (1 << i) != 0) as u8;
            (is_skip, exp[i].bytes)
        });
        let pc_hot = (skipped_street_mask != 0).then(|| s.hot_view()).flatten();
        let mut pc_toks = [0u32; 96];
        for &(_, pc_id) in &pc_word[..n_pc_word] {
            if s.post_bytes(pc_id, pc_id + 1) <= CAP_BYTES {
                s.prefetch_postings(&[(pc_id, 1.0)], (0, 0), &mut pf_budget);
            }
        }
        for &(_, pc_id) in &pc_word[..n_pc_word] {
            if s.post_bytes(pc_id, pc_id + 1) > CAP_BYTES {
                continue;
            }
            set.clear();
            let mut held = 0usize;
            for e in s.postings(pc_id) {
                set.add(e);
                held += 1;
                if held >= SET_IDS {
                    break;
                }
            }
            if held == 0 {
                continue;
            }
            let before = near.len();
            for &k in by_name_bytes[..n_by].iter().take(4) {
                walk_names(post_off, post_data, &exp[k], |e| {
                    if set.has(e) {
                        near.push(e);
                    }
                    true
                });
            }
            // When a distinctive street word exceeded 256 KB (e.g. "church", "park", "river", "court"),
            // filter the postcode's entries directly against `marks` instead of walking the mega-word's list.
            if skipped_street_mask != 0 && held <= 2048 {
                let mut pc_cursor = (usize::MAX, 0usize, 0usize);
                for e in s.postings(pc_id).take(2048) {
                    let n = match &pc_hot {
                        Some(h) => h.ent_hot(e, Some(&mut pc_toks)).1,
                        None => s.ent_tokens(e, &mut pc_toks, &mut pc_cursor).1,
                    };
                    if pc_toks[..n].iter().any(|&t| m.get(t).is_some_and(|(mk, _)| mk & skipped_street_mask != 0)) {
                        near.push(e);
                    }
                }
            }
            // Fallback for tiny postcodes where every street word was ultra-common (> 256 KB postings)
            if near.len() == before && held <= 512 {
                near.extend(s.postings(pc_id).take(512));
            }
        }
        pc_guided_hits = near.len() > near_before_pc;
    }
    // Selective house-number-guided gathering (`\x1e<norm_hn>`): when a shard indexes the queried house
    // number directly (up to 262,144 streets), intersect its compact sequential posting list against the
    // street word(s) using exact two-pointer streaming merge (zero `SET_IDS` truncation on single sorted lists)
    // or small-side `IdSet` hashing, tracking `hn_complete` so truncated or place-ambiguous intersections never
    // prune fallback `cands`.
    let mut hn_complete = false;
    let has_cjk = words.iter().any(|w| w.chars().any(text::is_ngram_script));
    if n_hn_word > 0 && allow_houses {
        let mut hn_by_bytes: [usize; MAX_WORDS] = [0; MAX_WORDS];
        let mut n_hb = 0usize;
        for (i, ex) in exp.iter().enumerate().take(nt) {
            if i < 32 && (hn_side_mask & (1 << i)) == 0 {
                continue;
            }
            let is_pfx_i = last_prefix && i == nt - 1 && ex.range.1 > ex.range.0;
            let is_skip = i < 32 && (kind_mask | admin_qual_mask | state_abbr_mask | connector_mask) & (1 << i) != 0;
            let max_b = if is_skip { 512 * 1024 } else { 1024 * 1024 };
            let ok = if is_pfx_i {
                ex.bytes > 0 && ex.range.1 - ex.range.0 <= 2048 && ex.bytes <= 2 * 1024 * 1024
            } else {
                ex.bytes > 0 && ex.bytes <= max_b
            };
            if ok {
                hn_by_bytes[n_hb] = i;
                n_hb += 1;
            }
        }
        let req_mask: u16 = (0..nt.min(16))
            .filter(|&i| {
                (hn_side_mask & (1u32 << i)) != 0 && (kind_mask | admin_qual_mask | state_abbr_mask | connector_mask) & (1u32 << i) == 0
            })
            .fold(0u16, |acc, i| acc | (1u16 << i));
        // Treat both non-empty `places` AND overflowed wide-prefix `place_bytes > 0` (`> 4096` admin areas)
        // as place-capable words, and apply that guard whenever `hn_side_mask` can mix city/district words
        // alongside street words (comma-less queries, multi-word street sides like `"Hauptstraße 10 Leipzig, Sachsen"`,
        // postcode-first queries, and multi-comma place-first queries).
        let has_places = |i: usize| !exp[i].places.is_empty() || exp[i].place_bytes > 0;
        let side_word_mask: u32 = hn_side_mask & if nt >= 32 { u32::MAX } else { (1u32 << nt) - 1 };
        let side_may_have_place = after_comma_mask == 0
            || side_word_mask.count_ones() >= 2
            || (eff_place_first && (before_comma_mask == 0 || p.q.matches(',').count() >= 2));
        let is_3digit_pc_cc = matches!(s.meta.cc.as_str(), "is" | "fo" | "mg" | "pg" | "ls");
        let starts_with_num0 = after_comma_mask == 0
            && !has_cjk
            && s.meta.cc != "jp"
            && nums.len() == 1
            && !nums[0].0.contains(['-', '/'])
            && n_pc_word == 0
            && !(nums[0].1 == 3 && nums[0].0.len() == 3 && is_3digit_pc_cc)
            && p.q.split_whitespace().next().is_some_and(|tok| norm_num(tok) == nums[0].0)
            && (nums[0].1 <= 3 || nums[0].0.len() > nums[0].1 || (nt >= 1 && (kind_mask & 1) != 0));
        // A word is guaranteed to belong to street `Postings` (not a detached city/district in `Places`) when:
        // - `hn_side_mask` cleanly isolates a single-word street side of a comma (`!side_may_have_place`), OR
        // - the word has no `Places` matches at all (`!has_places(i)`), OR
        // - the query has only one text word (`nt == 1`, `"11A Klon"`), OR
        // - the query starts with a leading house number (`<hn> <street...>`): either the first non-skip
        //   multi-char word immediately after `<hn>` (`"153 Sandra Cre"`, `"200 General G"`), or a pure
        //   `<hn> <street_kind> <connector...> <last_word>` prefix (`"20 Rue de la Ju"`, `"7 Rue du M"`,
        //   `"47 Calle de Vil"`, `"24 Carrer d'U"` — excluding `<hn> <street> <article-city>` like `"10 Main St Las Vegas"`).
        let pure_kind_conn_tail =
            starts_with_num0 && (kind_mask & 1) != 0 && nt >= 3 && (1..nt - 1).all(|j| j < 32 && (connector_mask & (1u32 << j)) != 0);
        let is_guaranteed_street_word = |i: usize| -> bool {
            !side_may_have_place
                || !has_places(i)
                || (after_comma_mask == 0 && nt == 1)
                || (starts_with_num0
                    && i == 0
                    && (kind_mask | admin_qual_mask | state_abbr_mask | connector_mask) & 1 == 0
                    && words[0].len() > 1)
                || (pure_kind_conn_tail && (i == 0 || i == nt - 1))
        };
        hn_by_bytes[..n_hb].sort_by_key(|&i| {
            let is_place = (!is_guaranteed_street_word(i)) as u8;
            let is_skip = (i < 32 && (kind_mask | admin_qual_mask | state_abbr_mask | connector_mask) & (1 << i) != 0) as u8;
            (is_place, is_skip, exp[i].bytes)
        });
        let hn_hot = s.hot_view();
        let mut hn_toks = [0u32; 96];
        let req_has_place = side_may_have_place && (0..nt.min(16)).any(|i| (req_mask & (1u16 << i)) != 0 && !is_guaranteed_street_word(i));
        let last_bit_h: u16 = if nt > 0 && nt <= 16 { 1u16 << (nt - 1) } else { 0 };
        let mut ran_any_hn = false;
        let mut base_hn_ran = false;
        let mut any_hn_truncated = false;
        for &(num_k, hn_id, is_base) in &hn_word[..n_hn_word] {
            // Skip numbers that already matched as a postcode token.
            if pc_word[..n_pc_word].iter().any(|&(pk, _)| pk == num_k) {
                continue;
            }
            let hn_bytes = s.post_bytes(hn_id, hn_id + 1);
            if hn_bytes == 0 || hn_bytes > 1024 * 1024 {
                any_hn_truncated = true;
                continue;
            }
            s.prefetch_postings(&[(hn_id, 1.0)], (0, 0), &mut pf_budget);
            let before = near.len();
            if n_hb > 0 {
                ran_any_hn = true;
                if is_base && num_k == 0 {
                    base_hn_ran = true;
                }
                let k = hn_by_bytes[0];
                let k_is_skip = k < 32 && (kind_mask | admin_qual_mask | state_abbr_mask | connector_mask) & (1 << k) != 0;
                if !is_guaranteed_street_word(k) {
                    // `exp[k]` can match via `Places` (`AdmMembers`) instead of street `Postings`, so
                    // intersecting `Postings(k) ∩ Postings(\x1e<hn>)` is not guaranteed complete.
                    any_hn_truncated = true;
                }
                let ex = &exp[k];
                let small_ex = ex.bytes <= hn_bytes && ex.bytes <= 256 * 1024;
                if k_is_skip && after_comma_mask == 0 {
                    // Best available sequential word is a generic street kind (`"carrer"`, `"pasaje"`, `"strada"`,
                    // `"route"`) or a prefix starting with one (`"st*"`, `"str*"`): intersect `hn_id ∩ kind` first
                    // in `PostData` (including `ex.range` for live prefixes), then filter against `req_mask` in `EntHot`.
                    // Exclude `state_abbr_mask | admin_qual_mask` from `all_side_mask` because `hn_toks` holds only
                    // name/alt/class tokens, never `adm.state`.
                    let all_side_mask: u16 = (0..nt.min(16))
                        .filter(|&i| (state_abbr_mask | admin_qual_mask) & (1u32 << i) == 0)
                        .fold(0u16, |acc, i| acc | (1u16 << i));
                    if req_has_place || (req_mask == 0 && all_side_mask == 0) {
                        any_hn_truncated = true;
                    }
                    let mut hn_cursor = (usize::MAX, 0usize, 0usize);
                    let mut checked = 0usize;
                    set.clear();
                    let mut held = 0usize;
                    if small_ex {
                        for &(id, _) in &ex.ids {
                            Shard::walk_postings_raw(post_off, post_data, id, |e| {
                                set.add(e);
                                held += 1;
                                held < SET_IDS
                            });
                            if held >= SET_IDS {
                                break;
                            }
                        }
                        if ex.range.1 > ex.range.0 && held < SET_IDS {
                            let lim = ex.range.0.saturating_add(2048);
                            if ex.range.1 > lim {
                                any_hn_truncated = true;
                            }
                            for id in ex.range.0..ex.range.1.min(lim) {
                                Shard::walk_postings_raw(post_off, post_data, id, |e| {
                                    set.add(e);
                                    held += 1;
                                    held < SET_IDS
                                });
                                if held >= SET_IDS {
                                    break;
                                }
                            }
                        }
                        if held >= SET_IDS {
                            any_hn_truncated = true;
                        }
                        if held > 0 {
                            Shard::walk_postings_raw(post_off, post_data, hn_id, |e| {
                                if !set.has(e) {
                                    return true;
                                }
                                checked += 1;
                                let n = match &hn_hot {
                                    Some(h) => h.ent_hot(e, Some(&mut hn_toks)).1,
                                    None => s.ent_tokens(e, &mut hn_toks, &mut hn_cursor).1,
                                };
                                let mut got = 0u16;
                                for &t in &hn_toks[..n] {
                                    let hit = m.get(t);
                                    let earlier = hit.is_some_and(|(mk, _)| (mk & !last_bit_h) != 0);
                                    let mk = hit.map_or(0u16, |(mk, _)| mk)
                                        | if last_prefix && t >= plo && t < phi && !earlier { last_bit_h } else { 0 };
                                    got |= mk;
                                }
                                let keep = if req_mask != 0 {
                                    (got & req_mask) != 0
                                } else if all_side_mask != 0 {
                                    (got & all_side_mask) == all_side_mask
                                } else {
                                    got != 0
                                };
                                if keep {
                                    near.push(e);
                                }
                                checked < 2048 && near.len() < MAX_CANDIDATES
                            });
                        }
                    } else {
                        for e in s.postings(hn_id) {
                            set.add(e);
                            held += 1;
                            if held >= SET_IDS {
                                any_hn_truncated = true;
                                break;
                            }
                        }
                        if held > 0 {
                            let mut check_ent = |e: u32| -> bool {
                                if !set.has(e) {
                                    return true;
                                }
                                checked += 1;
                                let n = match &hn_hot {
                                    Some(h) => h.ent_hot(e, Some(&mut hn_toks)).1,
                                    None => s.ent_tokens(e, &mut hn_toks, &mut hn_cursor).1,
                                };
                                let mut got = 0u16;
                                for &t in &hn_toks[..n] {
                                    let hit = m.get(t);
                                    let earlier = hit.is_some_and(|(mk, _)| (mk & !last_bit_h) != 0);
                                    let mk = hit.map_or(0u16, |(mk, _)| mk)
                                        | if last_prefix && t >= plo && t < phi && !earlier { last_bit_h } else { 0 };
                                    got |= mk;
                                }
                                let keep = if req_mask != 0 {
                                    (got & req_mask) != 0
                                } else if all_side_mask != 0 {
                                    (got & all_side_mask) == all_side_mask
                                } else {
                                    got != 0
                                };
                                if keep {
                                    near.push(e);
                                }
                                checked < 2048 && near.len() < MAX_CANDIDATES
                            };
                            let mut stop = false;
                            for &(id, _) in &ex.ids {
                                if !Shard::walk_postings_raw(post_off, post_data, id, &mut check_ent) {
                                    stop = true;
                                    break;
                                }
                            }
                            if !stop && ex.range.1 > ex.range.0 {
                                let lim = ex.range.0.saturating_add(2048);
                                if ex.range.1 > lim {
                                    any_hn_truncated = true;
                                }
                                for id in ex.range.0..ex.range.1.min(lim) {
                                    if !Shard::walk_postings_raw(post_off, post_data, id, &mut check_ent) {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    if checked >= 2048 || near.len() >= MAX_CANDIDATES {
                        any_hn_truncated = true;
                    }
                } else if ex.ids.len() == 1 && ex.range.0 == ex.range.1 {
                    // Exact O(|A| + |B|) streaming two-pointer merge on two ascending posting lists:
                    // zero `IdSet` usage and zero `SET_IDS` truncation even for 262k-entry house numbers.
                    let mut it_a = s.postings(ex.ids[0].0);
                    let mut it_b = s.postings(hn_id);
                    let mut a = it_a.next();
                    let mut b = it_b.next();
                    while let (Some(va), Some(vb)) = (a, b) {
                        if va == vb {
                            near.push(va);
                            if near.len() >= MAX_CANDIDATES {
                                any_hn_truncated = true;
                                break;
                            }
                            a = it_a.next();
                            b = it_b.next();
                        } else if va < vb {
                            a = it_a.next();
                        } else {
                            b = it_b.next();
                        }
                    }
                } else if small_ex {
                    // Put the smaller street-word side into `IdSet` and stream `\x1e<hn>` sequentially so
                    // common house numbers (`1`..`100` with up to 262k streets) never truncate at `SET_IDS`.
                    set.clear();
                    let mut held = 0usize;
                    for &(id, _) in &ex.ids {
                        Shard::walk_postings_raw(post_off, post_data, id, |e| {
                            set.add(e);
                            held += 1;
                            held < SET_IDS
                        });
                        if held >= SET_IDS {
                            break;
                        }
                    }
                    if ex.range.1 > ex.range.0 && held < SET_IDS {
                        let lim = ex.range.0.saturating_add(2048);
                        if ex.range.1 > lim {
                            any_hn_truncated = true;
                        }
                        for id in ex.range.0..ex.range.1.min(lim) {
                            Shard::walk_postings_raw(post_off, post_data, id, |e| {
                                set.add(e);
                                held += 1;
                                held < SET_IDS
                            });
                            if held >= SET_IDS {
                                break;
                            }
                        }
                    }
                    if held >= SET_IDS {
                        any_hn_truncated = true;
                    }
                    if held > 0 {
                        Shard::walk_postings_raw(post_off, post_data, hn_id, |e| {
                            if set.has(e) {
                                near.push(e);
                            }
                            near.len() < MAX_CANDIDATES
                        });
                        if near.len() >= MAX_CANDIDATES {
                            any_hn_truncated = true;
                        }
                    }
                } else {
                    set.clear();
                    let mut held = 0usize;
                    for e in s.postings(hn_id) {
                        set.add(e);
                        held += 1;
                        if held >= SET_IDS {
                            any_hn_truncated = true;
                            break;
                        }
                    }
                    if held > 0 {
                        for &(id, _) in &ex.ids {
                            if near.len() >= MAX_CANDIDATES {
                                any_hn_truncated = true;
                                break;
                            }
                            Shard::walk_postings_raw(post_off, post_data, id, |e| {
                                if set.has(e) {
                                    near.push(e);
                                }
                                near.len() < MAX_CANDIDATES
                            });
                            if near.len() >= MAX_CANDIDATES {
                                any_hn_truncated = true;
                                break;
                            }
                        }
                        if ex.range.1 > ex.range.0 && near.len() < MAX_CANDIDATES {
                            let lim = ex.range.0.saturating_add(2048);
                            if ex.range.1 > lim {
                                any_hn_truncated = true;
                            }
                            for id in ex.range.0..ex.range.1.min(lim) {
                                Shard::walk_postings_raw(post_off, post_data, id, |e| {
                                    if set.has(e) {
                                        near.push(e);
                                    }
                                    near.len() < MAX_CANDIDATES
                                });
                                if near.len() >= MAX_CANDIDATES {
                                    any_hn_truncated = true;
                                    break;
                                }
                            }
                        }
                    }
                }
            } else if hn_bytes <= 24 * 1024 {
                ran_any_hn = true;
                if is_base && num_k == 0 {
                    base_hn_ran = true;
                }
                if req_has_place {
                    any_hn_truncated = true;
                }
                // Every street word exceeded the sequential cap (e.g. `"800 Pasaje P"`, `"80 Strada T"`,
                // `"40 Carrer de Sa"`): scan the <= 3,072 entries carrying this house number directly against
                // `marks` / `[plo, phi)`.
                let mut hn_cursor = (usize::MAX, 0usize, 0usize);
                let mut scanned = 0usize;
                for e in s.postings(hn_id) {
                    scanned += 1;
                    if scanned > 3072 {
                        any_hn_truncated = true;
                        break;
                    }
                    let n = match &hn_hot {
                        Some(h) => h.ent_hot(e, Some(&mut hn_toks)).1,
                        None => s.ent_tokens(e, &mut hn_toks, &mut hn_cursor).1,
                    };
                    let mut got = 0u16;
                    for &t in &hn_toks[..n] {
                        let hit = m.get(t);
                        let earlier = hit.is_some_and(|(mk, _)| (mk & !last_bit_h) != 0);
                        let mk =
                            hit.map_or(0u16, |(mk, _)| mk) | if last_prefix && t >= plo && t < phi && !earlier { last_bit_h } else { 0 };
                        got |= mk;
                    }
                    if (req_mask != 0 && (got & req_mask) != 0) || (req_mask == 0 && got != 0) {
                        near.push(e);
                        if near.len() >= MAX_CANDIDATES {
                            any_hn_truncated = true;
                            break;
                        }
                    }
                }
            } else {
                any_hn_truncated = true;
            }
            if near.len() > before {
                hn_guided_hits = true;
            }
        }
        let plain_single_hn = nums.len() == 1 && !nums[0].0.contains(['-', '/']) && s.meta.cc != "jp" && !has_cjk;
        hn_complete = ran_any_hn && base_hn_ran && plain_single_hn && !any_hn_truncated;
    }
    // Two-number exact union fast path (`"7719 147A St"`, `"4 168 So"`, `"9001 150 Stre"`): when one number
    // names the street (`num_word`) and another has a selective house-number posting list (`\x1e<hn>`),
    // intersect them directly in `PostData` (smaller side in `IdSet`) instead of scanning mega street-kind lists.
    if allow_houses && has_num_word && nums.len() >= 2 && n_hn_word > 0 {
        let mut hn_union_added = false;
        for &(hn_k, hn_id, _) in &hn_word[..n_hn_word] {
            let hn_bytes = s.post_bytes(hn_id, hn_id + 1);
            if pc_word[..n_pc_word].iter().any(|&(pk, _)| pk == hn_k) || hn_bytes == 0 || hn_bytes > 1024 * 1024 {
                continue;
            }
            for (nk, &nw_id) in num_word.iter().enumerate() {
                if nk == hn_k as usize || nw_id == NONE {
                    continue;
                }
                let nw_bytes = s.post_bytes(nw_id, nw_id + 1);
                if nw_bytes == 0 || nw_bytes > 512 * 1024 {
                    continue;
                }
                let (small_id, big_id) = if nw_bytes <= hn_bytes { (nw_id, hn_id) } else { (hn_id, nw_id) };
                set.clear();
                let mut held = 0usize;
                for e in s.postings(small_id) {
                    set.add(e);
                    held += 1;
                    if held >= SET_IDS {
                        break;
                    }
                }
                if held == 0 {
                    continue;
                }
                Shard::walk_postings_raw(post_off, post_data, big_id, |e| {
                    if set.has(e) {
                        near.push(e);
                        hn_union_added = true;
                    }
                    near.len() < MAX_CANDIDATES
                });
            }
        }
        if hn_union_added {
            hn_guided_hits = true;
        }
    }
    // A street that only its number names ("Calle 42 480, Mérida", "Carrera 7 # 15-90, Bogotá", "6833 N 3525 W, Cedar
    // City"): its words are only the kind and the town, both too common to start from, so start from the entries
    // that carry the number in their name and lie in the town or have the postcode.
    if has_num_word && nums.len() >= 2 && kind_or_dir_only(words, langs, kind_mask | connector_mask, after_comma_mask) {
        let is_skip = |i: usize| i >= 32 || (kind_mask | admin_qual_mask | state_abbr_mask | connector_mask) & (1 << i) != 0;
        let town = (0..nt)
            .filter(|&i| !is_skip(i) && !exp[i].places.is_empty() && exp[i].place_bytes <= 2 * COMMON_WALK)
            .min_by_key(|&i| exp[i].place_bytes);
        let mut tried = 0usize;
        for (k, (&whole, split)) in num_word.iter().zip(&num_split).enumerate() {
            if tried >= 4 || near.len() >= MAX_CANDIDATES {
                break;
            }
            if pc_word[..n_pc_word].iter().any(|p| p.0 as usize == k) {
                continue;
            }
            set.clear();
            let mut held = false;
            for id in [whole, split.0] {
                if id != NONE && s.post_bytes(id, id + 1) <= 2 * COMMON_WALK {
                    held = true;
                    s.postings(id).take(SET_IDS / 2).for_each(|e| set.add(e));
                }
            }
            if !held {
                continue;
            }
            tried += 1;
            for &(_, pc_id) in &pc_word[..n_pc_word] {
                let rem = MAX_CANDIDATES.saturating_sub(near.len());
                if rem == 0 {
                    break;
                }
                near.extend(s.postings(pc_id).take(SET_IDS).filter(|&e| set.has(e)).take(rem));
            }
            if let Some(i) = town {
                for &a in &exp[i].places {
                    if near.len() >= MAX_CANDIDATES {
                        break;
                    }
                    Shard::walk_adm_members_raw(adm_off, adm_data, a, |e| {
                        if set.has(e) && near.len() < MAX_CANDIDATES {
                            near.push(e);
                        }
                    });
                }
            }
        }
    }
    // Issue #28 & lettered postcodes (e.g. "9490 Vaduz", "1012 AB"): a 3+ digit number that appears in the
    // dictionary (such as a `place=postcode` feature whose name is the postcode) is gathered alongside text words
    // so locality-qualified or mixed postcode queries find the postcode feature itself.
    let hot = s.hot_view();
    let strs = s.strs();
    let (mut kbuf, mut vbuf) = (String::new(), String::new());
    // Issue #62: towns (`place=city`/`town`/`village`/`suburb`) often carry no `postcode` field of their own in OSM,
    // so on `<postcode> <town-prefix>` queries (e.g. "6330 Ch", "7000 Chu") they previously got `missing += 1` (-0.8)
    // while same-named stations and POIs inside that postcode got `exact_pc` (+1.5). Collect the `(num_idx, town_sid, state_sid)`
    // pairs owned by each queried postcode from `place=postcode` entries (all shards) and `\x1f<pc>` postings (v0.2.4+ shards),
    // and ensure matching towns are present in `near` even when the typed prefix is common.
    let mut pc_towns: [(u8, u32, u32); 16] = [(0, NONE, NONE); 16];
    let mut n_pc_towns = 0usize;
    let push_pc_adm = |num_k: u8, adm_id: u32, pc_towns: &mut [(u8, u32, u32); 16], n_pc_towns: &mut usize, near_out: &mut Vec<u32>| {
        if adm_id == NONE || *n_pc_towns >= pc_towns.len() {
            return;
        }
        let a = s.adm(adm_id);
        let mut added_any = false;
        for sid in [a.city, a.district] {
            if sid == NONE || *n_pc_towns >= pc_towns.len() {
                continue;
            }
            if !pc_towns[..*n_pc_towns].iter().any(|&(pk, ts, tst)| pk == num_k && ts == sid && tst == a.state) {
                pc_towns[*n_pc_towns] = (num_k, sid, a.state);
                *n_pc_towns += 1;
                added_any = true;
            }
        }
        if added_any {
            let mut pushed_words = 0usize;
            a.near(|t| {
                if pushed_words < 4 && (m.get(t).is_some() || begins(t) > 0.0) {
                    near_out.extend(s.postings(t).take(16));
                    pushed_words += 1;
                }
            });
        }
    };
    for (k, &nw_id) in num_word.iter().enumerate() {
        if nw_id != NONE && (nums[k].1 == 0 || nums[k].1 >= 3) && s.post_bytes(nw_id, nw_id + 1) <= CAP_BYTES {
            let mut inspected = 0usize;
            for eid in s.postings(nw_id).take(512) {
                cands.push(eid);
                if nums.len() == 1
                    && partial.is_none()
                    && inspected < 8
                    && (nums[k].1 == 0 || nums[k].1 >= 4)
                    && n_pc_towns < pc_towns.len()
                {
                    inspected += 1;
                    let ent = match &hot {
                        Some(h) => h.ent_hot(eid, None).0,
                        None => s.ent(eid),
                    };
                    if ent.kind == 2 && ent.adm != NONE && ent.class != NONE {
                        let cl = s.class(ent.class);
                        if cl.key != NONE
                            && cl.value != NONE
                            && strs.get(cl.key, &mut kbuf) == "place"
                            && strs.get(cl.value, &mut vbuf) == "postcode"
                        {
                            push_pc_adm(k as u8, ent.adm, &mut pc_towns, &mut n_pc_towns, near);
                        }
                    }
                }
            }
        }
    }
    if nums.len() == 1 && partial.is_none() {
        for &(k, pc_id) in &pc_word[..n_pc_word] {
            if n_pc_towns >= pc_towns.len() {
                break;
            }
            let mut seen_adm = [NONE; 16];
            let mut n_seen = 0usize;
            for eid in s.postings(pc_id).take(64) {
                let ent = match &hot {
                    Some(h) => h.ent_hot(eid, None).0,
                    None => s.ent(eid),
                };
                if ent.adm != NONE && !seen_adm[..n_seen].contains(&ent.adm) {
                    seen_adm[n_seen] = ent.adm;
                    n_seen += 1;
                    push_pc_adm(k, ent.adm, &mut pc_towns, &mut n_pc_towns, near);
                    if n_seen >= seen_adm.len() || n_pc_towns >= pc_towns.len() {
                        break;
                    }
                }
            }
        }
    }
    // (entry numbers are ranks: the first are the most important)
    // Pass-1 exact postcode fast path: when postcode-guided intersection already found matching entries inside
    // the exact queried postcode, score only those in speculative Pass 1 (automatic Pass 2 fallback preserves
    // 100% sub-postcode-boundary recall while cutting `score` faults by >95% on postcode addresses under 512M).
    if !typos && partial.is_none() && speculative_exact && pc_guided_hits && !near.is_empty() {
        cands.clear();
        cands.extend_from_slice(near);
        cands.sort_unstable();
        cands.dedup();
    // Selective house-number fast path: keep every exact-house match in `near` plus a small top fallback
    // (preserving range/partial matches without faulting thousands of wrong-number streets). Runs on ALL
    // exact/non-typo queries (including guessed multi-word prefix shards where `speculative_exact` is false).
    // When `hn_can_intersect` already proved zero exact-house streets exist in this shard on a cityless prefix
    // (`near.is_empty()`), cap fallback scoring at 64 entries instead of decoding thousands of wrong-number streets.
    } else if p.lon.is_none()
        && p.bbox.is_none()
        && !has_filter
        && !typos
        && partial.is_none()
        && !p.interpolate
        && nums.len() == 1
        && hn_complete
        && (hn_guided_hits || (hn_can_intersect && after_comma_mask == 0))
    {
        cands.sort_unstable();
        cands.dedup();
        // Keep >= 64 fallback streets even when `near.is_empty()` so range (`"10-14"`), suffixed (`"12a"`),
        // and leading-zero (`"012"`) house matches are never crushed away by an exact-number miss.
        let fb_cap = if after_comma_mask != 0 { 256 } else { 64 };
        cands.truncate(fb_cap);
        if !near.is_empty() {
            cands.extend_from_slice(near);
            cands.sort_unstable();
            cands.dedup();
        }
    } else if !near.is_empty() && cands.len() <= MAX_CANDIDATES {
        cands.extend_from_slice(near);
        cands.sort_unstable();
        cands.dedup();
    } else {
        cands.sort_unstable();
        cands.dedup();
        cands.truncate(MAX_CANDIDATES);
        if !near.is_empty() {
            cands.extend_from_slice(near);
            cands.sort_unstable();
            cands.dedup();
        }
    }
    let t2 = std::time::Instant::now();
    stage::add_nanos(Stage::Gather, (t2 - t1).as_nanos() as u64);

    // ---- each entry checked against every word of the query
    let mut full = false;
    let mut kind_full = false;
    let (mut as_typed, mut house_of_every_word, mut any_damped, mut any_not_every_word) = (false, false, false, false);
    let mut misspelled: Vec<(f32, bool)> = Vec::new();
    let mut toks = [0u32; 96];
    let mut buf = String::new();
    let block = s.meta.cc == "jp";
    let han = mode == text::PostcodeMode::Han;
    let asia = matches!(mode, text::PostcodeMode::Asia | text::PostcodeMode::Caribbean | text::PostcodeMode::Central);
    // (in Colombia "15-90" is 90 m past the 15th street)
    let no_range = block || matches!(s.meta.cc.as_str(), "co" | "gt" | "hn");
    let mut dup_mask = 0u32;
    for i in 0..nt.min(32) {
        if words.iter().filter(|&&w| w == words[i]).count() >= 2 {
            dup_mask |= 1 << i;
        }
    }
    let letter_mask =
        (0..nt.min(32)).filter(|&i| words[i].len() == 1 && words[i].as_bytes()[0].is_ascii_alphabetic()).fold(0u32, |m, i| m | 1 << i);
    let query_mask = if nt >= 32 { u32::MAX } else { (1u32 << nt) - 1 };
    // When a comma separates `<street>, <city>` and either a street-kind token/suffix OR a house number appears
    // strictly before the comma (e.g. `"Erlangenstr. 16, 90765 Fuerth"`, `"San Lorenzo 900, Granadero Baigorria"`,
    // `"Uruguay 4502, Fray Bentos"`), a candidate street matching only post-comma words in its display name has
    // swapped street and city across the comma.
    let all_nums_mask: u32 = if nums.len() >= 32 { u32::MAX } else { (1u32 << nums.len()) - 1 };
    let no_post_comma_num = (num_after_comma_mask & all_nums_mask) == 0;
    let pre_4d_house = has_pre_comma_num && no_post_comma_num && !pre_num_is_pc && !is_4digit_pc_cc;
    let pre_has_street = before_comma_mask != 0
        && !eff_place_first
        && (kind_mask & after_comma_mask) == 0
        && !post_has_suffix
        && ((kind_mask & before_comma_mask) != 0 || (house_before_comma && !has_post_house) || pre_4d_house || pre_has_suffix);
    let block_post_comma_num_named = pre_has_street && (num_after_comma_mask & all_nums_mask) != all_nums_mask;
    let mut cursor = (usize::MAX, 0usize, 0usize);
    let last_bit: u16 = if nt > 0 { 1u16 << (nt - 1) } else { 0 };
    let pos_geo = p.lon.zip(p.lat).filter(|&(lon, lat)| lon.is_finite() && lat.is_finite()).map(|(lon, lat)| {
        let kx = 111_320.0 * lat.to_radians().cos();
        let kind_scale = (crate::world::view_km(lat, p.zoom) / 4.0).max(0.5) as f32;
        (lon, lat, kx, kind_scale)
    });
    let ncands = cands.len();
    // Exact importance upper-bound early-exit (WAND-style) for positionless queries with large candidate lists:
    // entries are numbered in descending `rank = imp + type_bonus` order (`type_bonus <= 0.30` for places,
    // `<= 0.03` for streets/POIs), so once `p.limit` distinct-location non-accessory hits exceed the maximum
    // mathematically achievable score of any remaining entry, no further candidate can enter top-k.
    // Disable when a postcode posting exists or a 3-digit token also appears in the dictionary (3-digit postcodes
    // in IS/FO/MG/PG/LS can earn `+1.5` exact_pc + `+4.0..+5.0` pc_ent_match).
    let can_early_exit = pos_geo.is_none()
        && p.limit > 0
        && p.limit <= 16
        && ncands > 32
        && n_pc_word == 0
        && (nums.is_empty() || (nums.len() == 1 && (1..=3).contains(&nums[0].1) && !(nums[0].1 == 3 && has_num_word)));
    let pure_prefix_last = last_prefix && exp[nt - 1].ids.is_empty() && (nt > 32 || state_abbr_mask & (1u32 << (nt - 1)) == 0);
    let max_pfx = prefix_score(pchars, pchars + 1.0);
    let comma_bonus = if after_comma_mask != 0 { 0.35 } else { 0.0 };
    let extra_hn_bonus = if unit.is_some() || nums.first().is_some_and(|(q, _)| q.starts_with('0') && q.len() > 1) { 0.25 } else { 0.0 };
    let extra_state = if state_abbr_mask != 0 { 0.20 } else { 0.0 };
    let starts_first_bonus = if nums.is_empty() && last_prefix && !trailing_ws { 0.15 } else { 0.0 };
    // A single-word translated city (`"Munich"` -> `e.name = "München"`, `adm_near` has `"munich"`) can earn
    // both `full_exact` and `place_hits = 1` (+0.35) when `exp[0].places` is non-empty.
    let single_place_bonus = if nt == 1 && !exp[0].places.is_empty() { 0.35 } else { 0.0 };
    let max_non_imp_score: f32 = if nums.is_empty() {
        if pure_prefix_last {
            if nt == 1 {
                3.0 * max_pfx + 1.2 + 0.60 + comma_bonus + starts_first_bonus + single_place_bonus
            } else {
                3.0 * ((nt - 1) as f32 + max_pfx) / nt as f32 + 1.2 + 0.6 + 1.40 + 0.70 + 0.60 + extra_state + starts_first_bonus
            }
        } else if nt == 1 {
            5.40 + comma_bonus + starts_first_bonus + single_place_bonus
        } else {
            7.50 + extra_state + starts_first_bonus
        }
    } else if pure_prefix_last {
        let pfx_place = if exp.iter().any(|ex| !ex.places.is_empty()) { 0.35 } else { 0.0 };
        if nt == 1 && !has_num_word {
            3.0 * max_pfx + 1.2 + 0.25 + 2.00 + pfx_place + extra_hn_bonus + comma_bonus
        } else {
            3.0 * ((nt - 1) as f32 + max_pfx) / nt as f32
                + 1.2
                + 0.6
                + 0.70
                + 0.25
                + 2.00
                + 0.10
                + extra_hn_bonus
                + if has_num_word { 0.50 } else { 0.0 }
                + extra_state
        }
    } else if nt == 1 {
        // Exact 1-word street + 1..3-digit house (`nums[0].1 <= 3`, no postcode possible):
        // 3.0 + 1.2 + 0.6 + 0.25 + 2.00 = 7.05 (+ optional unit/leading-0/num_named/comma/single_place).
        7.05 + extra_hn_bonus + if has_num_word { 0.50 } else { 0.0 } + comma_bonus + single_place_bonus
    } else {
        // Exact >=2-word street + 1..3-digit house (`nums[0].1 <= 3`, no postcode `+1.5`, no `kind_town`):
        // For `nt == 2 && dup_mask == 0 && after_comma_mask == 0`, exact max is 7.75 (`exact_name +0.70` and
        // `place_hits <= 0.35 + city_named 0.10 = 0.45` are mutually exclusive); for `nt >= 3` or dup/comma,
        // include `city_named` (+0.10) -> 7.95 + both_exact_and_place.
        let base = if nt == 2 && dup_mask == 0 && after_comma_mask == 0 { 7.75 } else { 7.95 };
        let both_exact_and_place = if dup_mask != 0 || after_comma_mask != 0 { 0.70 } else { 0.0 };
        base + both_exact_and_place + extra_hn_bonus + if has_num_word { 0.50 } else { 0.0 } + extra_state
    };
    let mut top_cells: [(i32, i32, f32); 16] = [(0, 0, f32::NEG_INFINITY); 16];
    let mut n_top = 0usize;
    let mut top_floor = f32::NEG_INFINITY;
    for (ci, &id) in cands.iter().enumerate() {
        if ncands >= 8 && (ci & 31 == 0) {
            let win = &cands[ci..(ci + 32).min(ncands)];
            let mut ent_pf_budget = 8usize;
            s.prefetch_ent_blocks(win, &mut ent_pf_budget);
        }
        if ci + 4 < ncands {
            let near_id = cands[ci + 4];
            let far_id = cands[(ci + 12).min(ncands - 1)];
            match &hot {
                Some(h) => h.prefetch(near_id, far_id),
                None => s.prefetch_ent(near_id, far_id),
            }
        }
        let (mut e, n) = match &hot {
            Some(h) => h.ent_hot(id, Some(&mut toks)),
            None => s.ent_tokens(id, &mut toks, &mut cursor),
        };
        if can_early_exit
            && ci >= 16
            && full
            && n_top >= p.limit
            && (!any_damped || as_typed)
            && (nums.is_empty() || !any_not_every_word || house_of_every_word)
        {
            // Entries are sorted by `d.imp + type_bonus` (`kind==1` all share `0.03` and `tier == 0`), so once
            // scanning streets on a numbered query (`!nums.is_empty()`), no later street can have higher `imp`,
            // ties lose strictly on ascending `ent_id`, and POIs/places have strictly lower max non-imp scores by >= 1.25.
            let tight_street = e.kind == 1 && !nums.is_empty() && !has_filter && unit.is_none();
            let max_future_imp = (e.imp as f32 / 255.0
                + if tight_street {
                    0.0
                } else if e.kind == 0 {
                    0.305
                } else {
                    0.035
                })
            .min(1.0);
            let can_break = if tight_street {
                if pure_prefix_last {
                    top_floor > max_non_imp_score + 2.5 * max_future_imp + 1e-5
                } else {
                    top_floor >= max_non_imp_score + 2.5 * max_future_imp - 2e-6
                }
            } else {
                top_floor > max_non_imp_score + 2.5 * max_future_imp + 0.05
            };
            if can_break {
                break;
            }
        }
        // Apply Photon filter before token/adm/house scoring so excluded layers and tags never crowd out
        // matching hits or waste scoring work.
        let (mut entry_ok, mut cc_ok) = (true, true);
        if let Some(flt) = flt {
            entry_ok = allow_atype[ent_atype(&e)];
            if flt.country.is_some() {
                let cc = if e.adm != NONE {
                    let cc_id = s.adm(e.adm).cc;
                    if cc_id != NONE {
                        strs.get(cc_id, &mut buf)
                    } else {
                        ""
                    }
                } else {
                    s.meta.cc.as_str()
                };
                cc_ok = flt.matches_country(cc);
                if !cc_ok {
                    continue;
                }
            }
            if entry_ok && has_tag_filter {
                let cid = e.class as usize;
                let mut cached = class_ok.get(cid).copied().unwrap_or(0);
                if cached == 0 {
                    let class = s.class(e.class);
                    let k = strs.get(class.key, &mut kbuf);
                    let v = strs.get(class.value, &mut vbuf);
                    let is = |p: &(Option<String>, Option<String>)| {
                        p.0.as_deref().is_none_or(|x| x == k) && p.1.as_deref().is_none_or(|x| x == v)
                    };
                    let ok = (flt.include.is_empty() || flt.include.iter().any(is)) && !flt.exclude.iter().any(is);
                    cached = if ok { 2 } else { 1 };
                    if let Some(slot) = class_ok.get_mut(cid) {
                        *slot = cached;
                    }
                }
                entry_ok = cached == 2;
            }
            let can_house = allow_houses && e.nnum > 0 && !nums.is_empty();
            if !entry_ok && !can_house {
                continue;
            }
        }
        if let Some(b) = p.bbox {
            if e.nnum == 0 {
                let unit = s.unit();
                let (x, y) = (e.lon(unit), e.lat(unit));
                if !crate::world::bbox_contains(b, x, y) {
                    continue;
                }
            }
        }
        let (nn, nw) = (e.nn as usize, e.nw as usize);
        let mut best = [0f32; MAX_WORDS];
        let mut by_name = false;
        let (mut covered, mut exact) = (0u32, 0u32);
        let mut split_part = false;
        let mut starts_first = false;
        let mut num_named = 0u32;
        // which query words a name names at all, exactly, non-typo (exact or live prefix), and via alternate names
        let (mut name_mask, mut exact_name_mask, mut clean_name_mask, mut alt_mask, mut alt_any_mask) = (0u32, 0u32, 0u32, 0u32, 0u32);
        let named = nn + e.nx as usize;
        for (j, &t) in toks[..n].iter().enumerate() {
            let pre = begins(t);
            let hit = m.get(t);
            if has_num_word && j < nn {
                let mut already_alt = false;
                if j >= nw {
                    for (k, &word) in num_word.iter().enumerate().take(32) {
                        if word == t && num_named & (1 << k) != 0 {
                            already_alt = true;
                            break;
                        }
                    }
                }
                if !already_alt {
                    for (k, &word) in num_word.iter().enumerate().take(32) {
                        if e.kind == 1 && block_post_comma_num_named && (num_after_comma_mask & (1 << k)) != 0 {
                            continue;
                        }
                        if word == t && num_named & (1 << k) == 0 {
                            num_named |= 1 << k;
                            if j < nw && j < 32 {
                                covered |= 1 << j;
                                exact |= 1 << j;
                            }
                            break;
                        }
                    }
                    if j + 1 < nw.min(n) {
                        for (k, &(d, l)) in num_split.iter().enumerate().take(32) {
                            if e.kind == 1 && block_post_comma_num_named && (num_after_comma_mask & (1 << k)) != 0 {
                                continue;
                            }
                            if d != NONE && d == t && l == toks[j + 1] && num_named & (1 << k) == 0 {
                                num_named |= 1 << k;
                                if j + 1 < 32 {
                                    covered |= 3 << j;
                                    exact |= 3 << j;
                                }
                                break;
                            }
                        }
                    }
                }
            }
            let earlier_hit = hit.is_some_and(|(mk, _)| (mk & !last_bit) != 0);
            let mut bits = hit.map_or(0u16, |(mk, _)| mk) | if pre > 0.0 && !earlier_hit { last_bit } else { 0 };
            if bits == 0 {
                continue;
            }
            let role = if j < nw {
                1.0
            } else if j < named {
                0.92
            } else {
                0.7
            };
            while bits != 0 {
                let i = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let mut r = hit.map_or(0.0, |(_, row)| row[i]);
                if i == nt - 1 {
                    r = r.max(pre);
                }
                if r <= 0.0 {
                    continue;
                }
                best[i] = best[i].max(r * role);
                if j >= named {
                    continue;
                }
                by_name = true;
                name_mask |= 1 << i;
                if r >= 0.999 {
                    exact_name_mask |= 1 << i;
                }
                if r >= 0.89 || (i == nt - 1 && pre > 0.0) {
                    clean_name_mask |= 1 << i;
                    if j == 0 && i == 0 {
                        starts_first = true;
                    }
                }
                if j >= nw {
                    alt_any_mask |= 1 << i;
                    if r >= 0.999 {
                        alt_mask |= 1 << i;
                    }
                }
                if j < nw && j < 32 {
                    covered |= 1 << j;
                    if r >= 0.999 {
                        exact |= 1 << j;
                    }
                }
                if j == nn && e.joined {
                    covered = u32::MAX;
                    if r >= 0.999 {
                        exact = u32::MAX;
                    }
                } else if j >= nn {
                    split_part = true;
                }
            }
        }
        // what its kind is called (decoded at most once per class per query via bounded epoch-stamped table)
        let cid = e.class as usize;
        let cls_cm: u32;
        if cid < cls_cache.stamp.len() {
            if cls_cache.stamp[cid] != cls_cache.epoch {
                let (any, cm, cb) = score_class_words(s, e.class, nt, pchars, m, &begins);
                cls_cache.stamp[cid] = cls_cache.epoch;
                cls_cache.any[cid] = any as u8;
                cls_cache.cm[cid] = cm;
                if any {
                    cls_cache.cb[cid] = cb;
                }
            }
            cls_cm = cls_cache.cm[cid];
            if cls_cache.any[cid] != 0 {
                by_name = true;
                let cb = &cls_cache.cb[cid];
                for i in 0..nt {
                    if cb[i] > 0.0 {
                        best[i] = best[i].max(cb[i]);
                    }
                }
            }
        } else {
            let (any, cm, cb) = score_class_words(s, e.class, nt, pchars, m, &begins);
            cls_cm = cm;
            if any {
                by_name = true;
                for i in 0..nt {
                    if cb[i] > 0.0 {
                        best[i] = best[i].max(cb[i]);
                    }
                }
            }
        }
        let any_cls = cls_cm != 0;
        let kind_hit = any_cls && nums.is_empty() && (cls_cm & query_mask) == query_mask;
        // the kind and a town ("Apotheke Mödling"): words for what it is, the others where it lies (not its name)
        let named_before = name_mask;
        // (a street whose name is a number, as blocks in Japan: named by a number of the query)
        if !by_name && num_named == 0 {
            continue;
        }
        let mut city_named = false;
        let mut adm_near_exact = 0u32;
        let mut adm_all_exact = 0u32;
        let mut adm_any_mask = 0u32;
        if e.adm != NONE && (nt >= 2 || best[..nt].iter().any(|&b| b <= 0.0)) {
            let slot_idx = (e.adm.wrapping_mul(0x9E37_79B1) >> 23) as usize & (ADM_CACHE - 1);
            let meta = &mut adm_cache.meta[slot_idx];
            if meta.stamp != adm_cache.epoch || meta.adm != e.adm {
                let a = s.adm(e.adm);
                let (mut nb, mut fb) = ([0.0f32; MAX_WORDS], [0.0f32; MAX_WORDS]);
                let (mut ne, mut fe) = (0u16, 0u16);
                let (mut nb_mask, mut fb_mask) = (0u16, 0u16);
                let (mut nb_dup_mask, mut fb_dup_mask) = (0u16, 0u16);
                let (mut nb_dup_pfx, mut fb_dup_pfx) = (0.0f32, 0.0f32);
                a.near(|t| {
                    let pre = begins(t);
                    let hit = m.get(t);
                    let earlier_mk = hit.map_or(0u16, |(mk, _)| mk & !last_bit);
                    if pre > 0.0 && earlier_mk != 0 && pre > nb_dup_pfx {
                        nb_dup_pfx = pre;
                        nb_dup_mask = earlier_mk;
                    }
                    let mut bits = hit.map_or(0u16, |(mk, _)| mk) | if pre > 0.0 && earlier_mk == 0 { last_bit } else { 0 };
                    while bits != 0 {
                        let i = bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        let mut r = hit.map_or(0.0, |(_, row)| row[i]);
                        if i == nt - 1 {
                            r = r.max(pre);
                        }
                        if r > 0.0 {
                            nb_mask |= 1u16 << i;
                            nb[i] = nb[i].max(r);
                            if r >= 0.999 {
                                ne |= 1u16 << i;
                            }
                        }
                    }
                });
                a.far(|t| {
                    let pre = begins(t);
                    let hit = m.get(t);
                    let earlier_mk = hit.map_or(0u16, |(mk, _)| mk & !last_bit);
                    if pre > 0.0 && earlier_mk != 0 && pre > fb_dup_pfx {
                        fb_dup_pfx = pre;
                        fb_dup_mask = earlier_mk;
                    }
                    let mut bits = hit.map_or(0u16, |(mk, _)| mk) | if pre > 0.0 && earlier_mk == 0 { last_bit } else { 0 };
                    while bits != 0 {
                        let i = bits.trailing_zeros() as usize;
                        bits &= bits - 1;
                        let mut r = hit.map_or(0.0, |(_, row)| row[i]);
                        if i == nt - 1 {
                            r = r.max(pre);
                        }
                        if r > 0.0 {
                            fb_mask |= 1u16 << i;
                            fb[i] = fb[i].max(r);
                            if r >= 0.999 {
                                fe |= 1u16 << i;
                            }
                        }
                    }
                });
                if state_abbr_mask != 0 && a.state != NONE {
                    let st_name = strs.get(a.state, &mut buf);
                    let mut sm = state_abbr_mask;
                    while sm != 0 {
                        let i = sm.trailing_zeros() as usize;
                        sm &= sm - 1;
                        if text::state_abbr_matches(&s.meta.cc, words[i], st_name) {
                            fb_mask |= 1u16 << i;
                            fb[i] = fb[i].max(1.0);
                            fe |= 1u16 << i;
                        }
                    }
                }
                meta.stamp = adm_cache.epoch;
                meta.adm = e.adm;
                meta.nb_mask = nb_mask;
                meta.fb_mask = fb_mask;
                meta.near_exact = ne;
                meta.all_exact = ne | fe;
                meta.nb_dup_mask = nb_dup_mask;
                meta.fb_dup_mask = fb_dup_mask;
                meta.city_named = 0;
                if ne != 0 && !nums.is_empty() && a.city != NONE {
                    let city = text::words(strs.get(a.city, &mut buf), langs);
                    meta.city_named = (!city.is_empty() && city.iter().all(|c| words.contains(&c.as_str()))) as u16;
                }
                if (nb_mask | fb_mask) != 0 {
                    adm_cache.scores[slot_idx] = AdmScores { nb, fb, nb_dup_pfx, fb_dup_pfx };
                }
            }
            adm_near_exact = meta.near_exact as u32;
            city_named = meta.city_named != 0;
            adm_all_exact = meta.all_exact as u32;
            adm_any_mask = (meta.nb_mask | meta.fb_mask) as u32;
            let (mut nb_m, mut fb_m) = (meta.nb_mask, meta.fb_mask);
            if (nb_m | fb_m) != 0 {
                let sc = &adm_cache.scores[slot_idx];
                while nb_m != 0 {
                    let i = nb_m.trailing_zeros() as usize;
                    nb_m &= nb_m - 1;
                    best[i] = best[i].max(sc.nb[i] * 0.7);
                }
                if fb_m != 0 {
                    let far_role = if e.kind == 0 { 0.7 } else { FAR_ROLE };
                    while fb_m != 0 {
                        let i = fb_m.trailing_zeros() as usize;
                        fb_m &= fb_m - 1;
                        best[i] = best[i].max(sc.fb[i] * far_role);
                    }
                }
                if meta.nb_dup_mask != 0 && (meta.nb_dup_mask as u32 & !name_mask) == 0 {
                    best[nt - 1] = best[nt - 1].max(sc.nb_dup_pfx * 0.7);
                    adm_any_mask |= last_bit as u32;
                }
                if meta.fb_dup_mask != 0 && (meta.fb_dup_mask as u32 & !name_mask) == 0 {
                    let far_role = if e.kind == 0 { 0.7 } else { FAR_ROLE };
                    best[nt - 1] = best[nt - 1].max(sc.fb_dup_pfx * far_role);
                    adm_any_mask |= last_bit as u32;
                }
            }
        }
        // A candidate whose name matched ONLY generic street-kind word(s) and/or short street connectors
        // (e.g. "weg" in "Hainbuchenweg" for "Wildgartenweg 7, Wien", or "pl" + "du" in "Place du Parlement"
        // for "1 place du capitol toulouse") unless those words are its entire exact display name: never hand
        // out its house numbers, never treat it as a full match, and penalize when every distinctive word only
        // matched `adm` so it cannot beat a real name match (#76).
        let nwc = (nw as u32).clamp(1, 32);
        let all_words = if nwc >= 32 { u32::MAX } else { (1u32 << nwc) - 1 };
        let only_street_kind = nt >= 2
            && kind_mask != 0
            && by_name
            && !any_cls
            && num_named == 0
            && (name_mask & !(kind_mask | connector_mask)) == 0
            && !((covered & all_words) == all_words && (exact & all_words) == all_words);
        // Soft street-kind equivalence (#34): when a street matched at least one distinctive (non-kind) word
        // in its own name, treat an unmatched generic street-kind word ("Gasse" vs "Straße", "Weg" vs "Allee")
        // as a low-weight kind mismatch rather than a missing street word.
        let mut kind_swaps = 0u32;
        if e.kind == 1 && kind_mask != 0 && (name_mask & !kind_mask) != 0 {
            for (i, b) in best.iter_mut().enumerate().take(nt.min(32)) {
                if *b <= 0.0 && (kind_mask & (1 << i) != 0) {
                    *b = 0.30;
                    kind_swaps += 1;
                }
            }
        }
        // Soft trailing admin-qualifier equivalence (#63): when a candidate already matched a distinctive
        // town/region word in its admin area (e.g. "Rakvere", "Narva", "Schöppenstedt", "Gelvonai"), treat an
        // unmatched trailing settlement qualifier ("linn", "Stadt", "mstl") as a soft qualifier mismatch instead
        // of a full missing-word penalty (-2.0), so unrelated towns whose admin string happens to contain "linn"
        // or "Stadt" cannot outrank the actual queried town.
        let mut qual_swaps = 0u32;
        if admin_qual_mask != 0 && (adm_any_mask & !kind_mask & !admin_qual_mask) != 0 {
            for (i, b) in best.iter_mut().enumerate().take(nt.min(32)) {
                // (the qualifier belongs to the word before it: "Kesklinna linnaosa, Pärnu maantee 41" is no
                // "Kesklinna sild" in the town of Pärnu)
                let town = (0..i).rev().find(|&k| admin_qual_mask & (1 << k) == 0);
                if *b <= 0.0 && admin_qual_mask & (1 << i) != 0 && town.is_some_and(|k| adm_any_mask & (1 << k) != 0) {
                    *b = 0.50;
                    qual_swaps += 1;
                }
            }
        }
        let unmatched = best[..nt].iter().filter(|&&b| b <= 0.0).count();
        let max_unmatched = partial.map_or(allowed, |spare| spare.min(allowed));
        // Issue #61: a `place=postcode` feature matching the sole queried postcode (`<postcode> <town>`) whose
        // admin area matches the queried town (either every word or a town word plus 1-letter initials like
        // "67434 NEUSTADT A. D. W"). Only inspected for the ~1 entity per postcode whose entire name is the postcode.
        let is_exact_postcode_ent = partial.is_none()
            && !by_name
            && num_named != 0
            && nums.len() == 1
            && (nums[0].1 == 0 || nums[0].1 >= 4)
            && nw == 1
            && (exact & 1) != 0
            && e.kind == 2
            && e.adm != NONE
            && adm_near_exact != 0
            && e.class != NONE
            && {
                let cl = s.class(e.class);
                cl.key != NONE && cl.value != NONE && strs.get(cl.key, &mut kbuf) == "place" && strs.get(cl.value, &mut vbuf) == "postcode"
            };
        let pc_abbrev_match = is_exact_postcode_ent && unmatched > 0 && unmatched <= 4 && {
            let all_single = (0..nt).all(|i| best[i] > 0.0 || (words[i].len() == 1 && words[i].as_bytes()[0].is_ascii_lowercase()));
            if all_single {
                let mut adm_initials = 0u64;
                s.adm(e.adm).near(|t| {
                    let w = dict.get(t, &mut buf);
                    if let Some(&b) = w.as_bytes().first() {
                        if b.is_ascii_lowercase() {
                            adm_initials |= 1u64 << (b - b'a');
                        }
                    }
                });
                (0..nt).all(|i| best[i] > 0.0 || (adm_initials & (1u64 << (words[i].as_bytes()[0] - b'a'))) != 0)
            } else {
                false
            }
        };
        let pc_ent_match = is_exact_postcode_ent && (unmatched == 0 || pc_abbrev_match);
        let pc_rescue = unmatched > max_unmatched;
        if pc_rescue
            && !pc_abbrev_match
            && !(partial.is_none()
                && !nums.is_empty()
                && (e.kind == 1 || e.kind == 0)
                && e.has_pc
                && unmatched <= 4
                && (e.kind == 1 && e.nnum > 0 || unmatched <= 2)
                && (covered & all_words) == all_words
                && (exact_name_mask & !kind_mask) != 0
                && (name_mask & !clean_name_mask) == 0
                && !only_street_kind)
        {
            continue;
        }
        let unmatched_non_kind =
            if unmatched == 0 { 0 } else { (0..nt).filter(|&i| best[i] <= 0.0 && (i >= 32 || kind_mask & (1 << i) == 0)).count() };
        let kind_town = !kind_hit
            && any_cls
            && nums.is_empty()
            && nt >= 2
            && unmatched == 0
            && e.adm != NONE
            && ((cls_cm | (!named_before & adm_all_exact)) & query_mask) == query_mask;
        // When a comma separates `<street>, <city>` and a street-kind token or German/Dutch street suffix appears
        // strictly before the comma, a candidate street matching only post-comma words in its display name has
        // swapped street and city across the comma: never treat it as a full match (which would short-circuit typo
        // lookup for the real street), penalize it, and never hand out its house numbers.
        // The same with the town first: "Roma, Via San Fili 31" is not the "Via Roma" of San Fili.
        // Not "Carrera 9 # 9-14, Mocoa": the number is the street's name, and only another name of it says "Mocoa".
        let numbered_street = num_named != 0 && covered & all_words == all_words && name_mask & after_comma_mask & !alt_mask == 0;
        let swapped_street = e.kind == 1
            && !numbered_street
            && ((pre_has_street && (name_mask & before_comma_mask & !kind_mask) == 0 && (name_mask & after_comma_mask) != 0)
                || (place_first && (name_mask & after_comma_mask & !kind_mask) == 0 && (name_mask & before_comma_mask) != 0));
        full |= (unmatched == 0 && kind_swaps == 0 && !only_street_kind && !swapped_street) || pc_ent_match;
        kind_full |= (unmatched == 0 && !only_street_kind && !swapped_street) || pc_ent_match;
        let mut cov = (covered & all_words).count_ones() as f32 / nwc as f32;
        if cov == 0.0 && split_part {
            cov = 0.6;
        }
        // found by another of its names ("Athens" for Αθήνα, "Lisbon"/"Lisbn" for Lisboa, "Toky" for Tokyo):
        // as good as most of the name, including prefix/typo matches on alternate names
        if alt_any_mask != 0 && name_mask != 0 {
            cov = cov.max(0.8 * alt_any_mask.count_ones() as f32 / name_mask.count_ones() as f32);
        }
        let mut full_exact = unmatched == 0 && kind_swaps == 0 && exact & all_words == all_words;
        // When a place (`kind == 0`) or named landmark/POI (`kind == 2`) matches its English, built-in
        // (`de`/`fr`/`it`), `--name-langs`, or promoted `--extra-names` display name completely ("Rome" -> Roma,
        // "Athens" -> Αθήνα, "Eiffel Tower" -> Tour Eiffel, "Варшава" -> Warszawa, "Gerona" -> Girona,
        // "Helsingfors" -> Helsinki), score it on par with an exact local-name match so importance decides between
        // namesakes rather than match class (#38, #46). Places check translated display names even when
        // `alt_mask == 0` because bilingual slash names keep their words in the primary name (`j < nw`).
        if ((e.kind == 0 && exact_name_mask != 0) || ((e.kind == 0 || e.kind == 2) && alt_mask != 0)) && unmatched == 0 && !full_exact {
            // (v4: the names are in the cold record)
            s.ent_cold(&mut e);
            let matches_full = |sid: u32, buf: &mut String| -> bool {
                if sid == NONE || sid == e.name {
                    return false;
                }
                let aw = text::words(s.strs().get(sid, buf), langs);
                !aw.is_empty() && aw.len() <= nt && aw.iter().all(|w| words.iter().any(|qw| qw == w))
            };
            let mut matched_translated = matches_full(e.name_en, &mut buf);
            if !matched_translated {
                s.for_each_lang_name(id, |_, sid| {
                    if matches_full(sid, &mut buf) {
                        matched_translated = true;
                        return false;
                    }
                    true
                });
            }
            if matched_translated {
                for (i, b) in best.iter_mut().enumerate().take(nt) {
                    if i < 32 && alt_mask & (1 << i) != 0 {
                        *b = b.max(1.0);
                    }
                }
                cov = 1.0;
                full_exact = true;
            }
        }
        let text_avg = best[..nt].iter().sum::<f32>() / nt as f32;
        // (a missing pair of characters costs less than a missing word)
        let missing_cost: f32 =
            if unmatched == 0 { 0.0 } else { (0..nt).filter(|&i| best[i] <= 0.0).map(|i| if is_pair[i] { 0.5 } else { 2.0 }).sum() };
        let name_typo = name_mask != 0 && (name_mask & !clean_name_mask) != 0;
        let mut score =
            3.0 * text_avg + 1.2 * cov + 2.5 * (e.imp as f32 / 255.0) - missing_cost - 0.50 * kind_swaps as f32 - 0.10 * qual_swaps as f32;
        if name_typo {
            score -= 0.50;
        }
        if only_street_kind && unmatched == 0 {
            score -= 2.5;
        }
        if full_exact {
            // On a single-word, digit-less, positionless live prefix (`"Mate"`, `"Mahara"`, `"Duc"`, `"Čukar"`),
            // keep small settlements (`imp < 115`), partial multi-word names (`cov < 0.99`), and streets/POIs
            // from burying major prefix cities purely via an exact-token bonus while major single-word cities
            // (`imp >= 115 && cov >= 0.99`, e.g. Berlin/Paris/Oslo/Riga) still receive the full +0.60.
            let single_live_pfx = nt == 1 && nums.is_empty() && p.lon.is_none() && last_prefix && !trailing_ws;
            let damp_live_exact = single_live_pfx && (e.kind != 0 || e.imp < 115 || cov < 0.99);
            score += if damp_live_exact { 0.05 } else { 0.6 };
            // An exact multi-word full-name match where every query word is an exact name word (e.g.
            // "Central Park", "Temple Bar", "Hyde Park") outranks `kind_town` entries that only match one
            // word via their admin area ("Yamashita Park" in Naka/Central Ward, "Park C" in Central Huron) (#38).
            // Gate on `after_comma_mask == 0` so a street alt-name accidentally matching a post-comma city
            // (`"Main Road 50, Gisborne"` in AU) never outranks the exact city match in NZ.
            if partial.is_none() && nt >= 2 && after_comma_mask == 0 && (exact_name_mask & query_mask) == query_mask {
                score += 0.7;
            }
        } else if partial.is_none()
            && p.lon.is_none()
            && starts_first
            && nt >= 2
            && nums.is_empty()
            && after_comma_mask == 0
            && unmatched == 0
            && e.kind == 0
            && last_prefix
            && !trailing_ws
            && (clean_name_mask & query_mask) == query_mask
        {
            // Multi-word positionless live settlement prefix (`"New Gr"` -> `New Grove`, `"Crna B"` -> `Crna Bara`,
            // `"Kuala G"` -> `Kuala Gris`, `"Suva R"` -> `Suva Reka`): prefer a place whose own name starts with and
            // matches every typed word over a bigger city that borrows the first word from its state/country.
            score += 0.55;
        }
        if starts_first && p.lon.is_none() && e.kind == 0 && nums.is_empty() && last_prefix && !trailing_ws && unmatched == 0 {
            score += 0.15;
        }
        // exact city/district/locality match that is not already an exact display-name word (or appears repeatedly /
        // after a comma): "Hagener Straße, Hagen" beats "Hagener Straße" in Drolshagen, and "Hüttentalstraße,
        // Siegen" beats Kreuztal in Kreis Siegen-Wittgenstein
        let place_hits = (adm_near_exact & !admin_qual_mask & (!exact_name_mask | dup_mask | after_comma_mask)).count_ones();
        if place_hits > 0 {
            score += (place_hits as f32 * 0.35).min(0.70);
        }
        if kind_town {
            // (an object of that kind in that town, before one that only has the word in its name;
            // scaled down when only a distant county/state matches and kept below an exact full-name
            // landmark like "Central Park" or "Temple Bar")
            let near_town = (!cls_cm & adm_near_exact & query_mask) != 0;
            score += if near_town { 1.4 } else { 1.1 };
        }
        if nums.is_empty() && kind_mask == 0 {
            score += match (e.kind, e.rank >> 4) {
                (0, 1) => 0.60,
                (0, 2) => 0.48,
                (0, 3) => 0.35,
                (0, 4) => 0.30,
                (0, 5) => 0.10,
                (0, _) => 0.05,
                (1, _) => 0.20,
                _ => 0.0,
            };
            // On pure place queries without numbers or street kinds, gently deprioritize namesake county polygons
            // (`ATYPE = 5`) below cities/towns/villages while keeping states, countries, boroughs, and landmarks intact.
            if e.kind == 0 && ent_atype(&e) == 5 {
                score -= 0.25;
            }
        } else {
            score += match (e.kind, e.rank >> 4) {
                (0, 1) => 0.6,
                (0, 2) => 0.45,
                (0, 3) => 0.25,
                (0, 4) => 0.3,
                (0, 5) => 0.1,
                (0, _) => 0.05,
                (1, _) => 0.25,
                _ => 0.0,
            };
        }
        // (accessories rank lower, unless the query asks for their kind)
        let tier = if e.kind == 2 && e.class != NONE { s.class_tier(e.class) } else { 0 };
        if tier < 0 && !any_cls && !has_tag_filter {
            score -= 0.2;
        }

        // ---- house numbers and postcodes
        let mut num = NONE;
        let mut house_k = usize::MAX;
        // the query's number that the house took as the second word of its own ("825 303")
        let mut unit_k: Option<usize> = None;
        let mut exact_house = false;
        // other places with the number that was found (two buildings, or two villages of one municipality)
        let mut places: Vec<(u32, i32, i32)> = Vec::new();
        let mut matched_poi_hnr = false;
        let mut unmatched_hnr = 0u32;
        let mut interp = 0u32;
        let (mut hx, mut hy) = (e.x, e.y);
        let mut missing = 0;
        // (whether the query names a postcode, and whether this entry lies in its area: the same UK district, the
        // same first two digits)
        let (mut area_named, mut in_area) = (false, false);
        let mut exact_pc = false;
        let mut same_region_mismatch = false;
        // Do not hand out house numbers from a street that did not match the queried street (#35):
        // when a distinctive (non-kind) query word is missing or words were dropped in `without_words`,
        // only allow house lookup if this street's own full display name matched (`cov >= 0.99`) with an
        // exact distinctive name word.
        // ("Spitzstrassr 4, Reckingen VS": the whole street misspelled, in the town that was asked for)
        let misspelled_here = typos && partial.is_none() && name_typo && kind_swaps == 0 && cov >= 0.99 && place_hits > 0;
        let allow_street_house = e.kind != 1
            || (!only_street_kind
                && !swapped_street
                && ((unmatched_non_kind == 0 && partial.is_none())
                    || (cov >= 0.99 && (exact_name_mask & !kind_mask) != 0)
                    || (misspelled_here && unmatched_non_kind <= 1)));
        // (v4: postcode, house number and house numbers are in the cold record; skip it completely for
        // candidates that have none of those fields according to their hot row or cannot match houses)
        if !nums.is_empty() && ((e.nnum > 0 && allow_street_house) || e.has_pc || e.has_addr() || (e.kind == 0 && n_pc_towns > 0)) {
            s.ent_cold(&mut e);
        }
        // (a postcode is normalised once a query, however many candidates share it)
        let postcode: &str = if e.postcode != NONE && !nums.is_empty() {
            postcodes.entry(e.postcode).or_insert_with(|| text::norm_postcode(s.strs().get(e.postcode, &mut buf)))
        } else {
            ""
        };
        let ent_state = if e.kind == 0 && postcode.is_empty() && n_pc_towns > 0 && e.adm != NONE { s.adm(e.adm).state } else { NONE };
        // Only grant a bare town the `exact_pc` postcode bonus when the query actually asks for that town
        // itself (every query word matched cleanly, no house number alongside the postcode, and at least one
        // clean name word matched) so a bare city never outranks a street in `<street>, <pc> <city>, <country>`
        // or a neighbouring-postcode street (#62, #69).
        let town_matches_pc = |num_k: usize| -> bool {
            e.kind == 0
                && postcode.is_empty()
                && unmatched == 0
                && partial.is_none()
                && nums.len() == 1
                && name_mask != 0
                && (name_mask & !clean_name_mask) == 0
                && n_pc_towns > 0
                && pc_towns[..n_pc_towns].iter().any(|&(pk, t_sid, t_st)| {
                    pk as usize == num_k
                        && (e.name == t_sid || (e.name_en != NONE && e.name_en == t_sid))
                        && (t_st == NONE || ent_state == NONE || t_st == ent_state)
                })
        };
        if swapped_street {
            score -= 2.5;
        }
        // A street whose own name matched via a typo/phonetic edit or street-kind swap (not exact or live prefix):
        // damp its house-number boost so a neighbouring 1-edit street cannot outrank an exact existing street
        // when a house number is unmapped.
        let street_typo = e.kind == 1 && (name_typo || kind_swaps > 0);
        // "Norte 50 3820, Gustavo A. Madero" is not in the "Norte 50-A": the town has the letter
        if s.meta.cc == "mx" && e.kind == 1 && exact_name_mask & adm_near_exact & letter_mask & !dup_mask != 0 {
            score -= 0.3;
        }
        // ("5 Reid Street, RI" is in Rhode Island, not in a "Riverside")
        if state_abbr_mask & adm_all_exact != 0 {
            score += 0.2;
        }
        let mut pc_mismatch = false;
        let mut damped = 0.0;
        for (k, (q, digits)) in nums.iter().enumerate() {
            let digits = *digits;
            // `interpolate` is an explicit opt-in that the query is complete: a trailing house number ("Wien,
            // Musterstraße 47") is then not one still being typed, or it could never be interpolated.
            let typing = !last_text && !p.interpolate && k == nums.len() - 1;
            // (no country of `PostcodeMode::Asia` but Brunei has a letter in its postcodes, "BE2319";
            // Caribbean island postcodes like "KY1-1601", "BB18075", "SN 02" are postcodes too)
            let is_brunei_pc =
                q.len() == 6 && q.as_bytes()[..2].iter().all(u8::is_ascii_alphabetic) && q.as_bytes()[2..].iter().all(u8::is_ascii_digit);
            let lettered_house = (asia || han) && !is_brunei_pc && !crate::caribbean::is_norm_island_postcode(q, &s.meta.cc);
            if digits == 0 && !lettered_house && !text::is_house_number_in(q, &s.meta.cc) && !(s.meta.cc == "mx" && text::is_mx_sn(q)) {
                // Country-shaped postcode (`text::parse_for` gives it no leading digits). A house number is never
                // read from it; entries without a postcode neither gain nor lose.
                let tail = postcode_tail(q);
                area_named = true;
                if postcode.is_empty() {
                    if town_matches_pc(k) {
                        score += 1.5;
                        exact_pc = true;
                        in_area = true;
                    }
                } else if postcode == q.as_str() {
                    score += 1.5;
                    exact_pc = true;
                    in_area = true;
                } else if postcode.len() > tail
                    && q.len() > tail
                    && postcode.get(..postcode.len() - tail).is_some_and(|d| Some(d) == q.get(..q.len() - tail))
                {
                    score += 0.6;
                    in_area = true;
                } else {
                    pc_mismatch = true;
                    score -= 1.5;
                }
                continue;
            }
            if (!postcode.is_empty() && postcode == q.as_str()) || town_matches_pc(k) {
                score += 1.5;
                exact_pc = true;
                (area_named, in_area) = (true, true);
                continue;
            }
            if k < 32 && num_named & (1 << k) != 0 {
                score += 0.5;
                continue;
            }
            if unit_k == Some(k) {
                continue;
            }
            if allow_street_house && num == NONE && interp == 0 && e.nnum > 0 {
                let lead: u32 = q[..digits].parse().unwrap_or(u32::MAX);
                let rest = &q[digits..];
                let want_interp = p.interpolate && !typing && rest.is_empty() && lead > 0 && lead < u32::MAX && e.nnum >= 2;
                let mut same_lo: Option<(u32, i32, i32)> = None;
                let mut same_hi: Option<(u32, i32, i32)> = None;
                let mut any_lo: Option<(u32, i32, i32)> = None;
                let mut any_hi: Option<(u32, i32, i32)> = None;
                // the number itself, else one that begins with it ("12-16", "12a"), else a range on the house
                // that holds it ("5" of "3-5", "7" of "3-9" on the same side), else, while it is still being
                // typed, the first that begins so ("12" of "121")
                let want_cjk_hao = p.q.contains('號') || p.q.contains('号');
                let mut found: Option<(u32, f32, i32, i32)> = None;
                let mut found_has_hao = false;
                s.nums(&e, |i, h| {
                    if found.is_some_and(|f| f.1 >= 1.2) {
                        let same =
                            if h.n == u32::MAX { digits == 0 && eq_norm_num(h.rest, q) } else { h.n == lead && eq_norm_num(h.rest, rest) };
                        if same {
                            let h_hao = h.rest.contains('號') || h.rest.contains('号');
                            if want_cjk_hao && !found_has_hao && h_hao {
                                if let Some((oi, _, ox, oy)) = found {
                                    places.push((oi, ox, oy));
                                }
                                found = Some((i, 1.2, h.x, h.y));
                                found_has_hao = true;
                            } else {
                                places.push((i, h.x, h.y));
                            }
                        }
                        return same;
                    }
                    if h.n == u32::MAX {
                        if found.is_none() && eq_norm_num(h.rest, q) {
                            found = Some((i, 1.2, h.x, h.y));
                            found_has_hao = h.rest.contains('號') || h.rest.contains('号');
                        }
                        return found.is_none_or(|f| f.1 >= 1.2);
                    }
                    if h.n == lead {
                        if eq_norm_num(h.rest, rest) {
                            found = Some((i, 1.2, h.x, h.y));
                            found_has_hao = h.rest.contains('號') || h.rest.contains('号');
                            return true;
                        }
                        if found.is_none() {
                            found = Some((i, 0.8, h.x, h.y));
                        }
                    } else if h.n < lead {
                        // (in Japan "9-1" is block 9, house 1, never the houses 9 to 1)
                        if found.is_none() && !no_range && in_range(h.rest, h.n, lead) {
                            found = Some((i, 0.8, h.x, h.y));
                        }
                        if want_interp && h.n > 0 {
                            any_lo = Some((h.n, h.x, h.y));
                            if (h.n & 1) == (lead & 1) {
                                same_lo = Some((h.n, h.x, h.y));
                            }
                        }
                    } else if typing && found.is_none() {
                        if norm_num(&h.text()).starts_with(q.as_str()) {
                            found = Some((i, 0.6, h.x, h.y));
                            return false;
                        }
                    } else if want_interp && found.is_none() {
                        if any_hi.is_none() {
                            any_hi = Some((h.n, h.x, h.y));
                        }
                        if same_hi.is_none() && (h.n & 1) == (lead & 1) {
                            same_hi = Some((h.n, h.x, h.y));
                        }
                        if same_lo.is_none() || same_hi.is_some() {
                            return false;
                        }
                    } else if !typing {
                        return false;
                    }
                    true
                });
                // "Hálova 10" is how "Hálova 1081/10" is addressed. The walk above goes by the leading number and
                // stops before it. A house that is just "10" still wins, one that only begins with it ("10/3") not.
                // Skip 5-digit postcodes (orientation numbers are 1..4 digits) and oversized streets.
                if found.is_none_or(|f| f.1 < 1.2)
                    && has_orientation_numbers(&s.meta.cc)
                    && !q.contains('/')
                    && (1..=4).contains(&digits)
                    && e.nnum <= 2000
                {
                    s.nums(&e, |i, h| {
                        if h.n != u32::MAX && eq_orientation_num(h.rest, q) {
                            found = Some((i, 1.2, h.x, h.y));
                            return false;
                        }
                        true
                    });
                }
                // Czech evidence numbers are text, sorted behind every numeric house number, where the walk
                // above does not reach. A house with the typed number ("9", "9/2") still wins over "ev.9".
                // Not for a bare number when a word of the query is left unexplained: "ev.127" among the
                // street-less addresses of a town part must not beat "127/6" on the street that was asked for.
                if s.meta.cc == "cz" && digits > 0 && unmatched_non_kind == 0 && partial.is_none() && found.is_none_or(|f| f.1 < 0.8) {
                    s.nums(&e, |i, h| {
                        if h.n == u32::MAX && eq_evidence_num(h.rest, q) {
                            found = Some((i, 1.2, h.x, h.y));
                            return false;
                        }
                        true
                    });
                }
                // A Mexican block and lot, however the register writes it
                if s.meta.cc == "mx" && digits == 0 && found.is_none() && q.contains("lote") {
                    s.nums(&e, |i, h| {
                        if h.n == u32::MAX && text::mx_lot_key(h.rest) == *q {
                            found = Some((i, 1.2, h.x, h.y));
                            return false;
                        }
                        true
                    });
                }
                // Leading-zero house numbers (`"0355"`, `"012"`, `"07-06"`) are stored as text (`h.n == u32::MAX`)
                // across all countries so leading zeros are never silently stripped. Prefer an exact leading-zero
                // match over a stripped numeric twin (`1.25`), and fall back to a leading-zero entry (`0.8`) when
                // the user omitted the zero (`"12"` -> `"012"`) and no plain house matched.
                let want_zero_exact = digits > 0 && q.starts_with('0') && q.len() > 1;
                let want_zero_fallback = digits > 0 && found.is_none() && (s.meta.cc == "cl" || e.nnum <= 2000);
                if want_zero_exact || want_zero_fallback {
                    s.nums(&e, |i, h| {
                        if h.n == u32::MAX {
                            if want_zero_exact && eq_norm_num(h.rest, q) {
                                found = Some((i, 1.25, h.x, h.y));
                                places.clear();
                                return false;
                            }
                            if want_zero_fallback
                                && found.is_none()
                                && h.rest.starts_with('0')
                                && eq_norm_num(h.rest.trim_start_matches('0'), q)
                            {
                                found = Some((i, 0.8, h.x, h.y));
                                places.clear();
                            }
                        }
                        true
                    });
                }
                // "No. 153" and "৫৭" are text too
                if found.is_none() && digits > 0 && asia {
                    s.nums(&e, |i, h| {
                        if h.n == u32::MAX && crate::asia::number_key(h.rest) == *q {
                            found = Some((i, 1.2, h.x, h.y));
                            return false;
                        }
                        true
                    });
                }
                // A Bulgarian block, however the map writes it, else the plain number
                if s.meta.cc == "bg" && digits == 0 && found.is_none() {
                    if let Some(block) = bg_block(q) {
                        s.nums(&e, |i, h| {
                            let is_block = h.n == u32::MAX && bg_block(h.rest).is_some_and(|b| b == block);
                            if is_block || (found.is_none() && eq_norm_num(&h.text(), &block)) {
                                found = Some((i, if is_block { 1.2 } else { 0.8 }, h.x, h.y));
                            }
                            !is_block
                        });
                    }
                }
                // the unit's own point, where the map has one ("40/4" beside "4", "1/25" beside "25", "07 D7" beside "07"):
                // strictly prefer the literal unit match over a bare-number fallback on another street.
                if let Some((_, whole)) = unit.as_ref().filter(|(house, _)| house == q) {
                    s.nums(&e, |i, h| {
                        let same = h.text().chars().filter(|c| *c != ' ').flat_map(char::to_lowercase).eq(whole.chars());
                        if same {
                            found = Some((i, 1.45, h.x, h.y));
                            places.clear();
                        }
                        !same
                    });
                }
                // "825 303 West Jefferson Street", "3S 544 Elizabeth Avenue": in some American registers the number is of two words
                if s.meta.cc == "us" && digits > 0 {
                    if let Some((second, _)) = nums.get(k + 1).filter(|n| n.1 > 0 && n.1 <= 4) {
                        let both = format!("{rest}{second}");
                        s.nums(&e, |i, h| {
                            if h.n == lead && eq_norm_num(h.rest, &both) {
                                found = Some((i, 1.2, h.x, h.y));
                                places.clear();
                                unit_k = Some(k + 1);
                                return false;
                            }
                            h.n <= lead
                        });
                    }
                }
                if let Some((mut i, bonus, mut x, mut y)) = found {
                    let unit = s.unit();
                    // of several places the one nearest to the centre of the map
                    if let (Some((lon, lat, kx, _)), false) = (pos_geo, places.is_empty()) {
                        let far = |x: i32, y: i32| metres_kx(lon, lat, x as f64 / unit, y as f64 / unit, kx);
                        for p in places.iter_mut() {
                            if far(p.1, p.2) < far(x, y) {
                                std::mem::swap(&mut p.0, &mut i);
                                std::mem::swap(&mut p.1, &mut x);
                                std::mem::swap(&mut p.2, &mut y);
                            }
                        }
                    }
                    num = i;
                    house_k = k;
                    exact_house = bonus >= 1.2;
                    (hx, hy) = (x, y);
                    if street_typo {
                        damped += bonus * 0.6;
                    }
                    score += if street_typo { bonus * 0.4 } else { bonus };
                    continue;
                }
                if want_interp {
                    type NumPt = (u32, i32, i32);
                    let max_span_units = 2 * s.coord_scale() as i64;
                    let bracket = |lo: Option<NumPt>, hi: Option<NumPt>| -> Option<(NumPt, NumPt)> {
                        let (l, h) = (lo?, hi?);
                        let span = h.0.saturating_sub(l.0);
                        let dx = (h.1 as i64 - l.1 as i64).abs();
                        let dy = (h.2 as i64 - l.2 as i64).abs();
                        (span > 0 && span <= 100 && dx <= max_span_units && dy <= max_span_units).then_some((l, h))
                    };
                    if let Some((lo, hi)) = bracket(same_lo, same_hi).or_else(|| bracket(any_lo, any_hi)) {
                        let t = (lead - lo.0) as f64 / (hi.0 - lo.0) as f64;
                        hx = (lo.1 as f64 + t * (hi.1 - lo.1) as f64).round() as i32;
                        hy = (lo.2 as f64 + t * (hi.2 - lo.2) as f64).round() as i32;
                        interp = lead;
                        score += if street_typo { 0.2 } else { 0.5 };
                        continue;
                    }
                }
            }
            if e.hnr != NONE {
                let hnr = s.strs().get(e.hnr, &mut buf);
                if eq_norm_num(hnr, q) || (has_orientation_numbers(&s.meta.cc) && eq_orientation_num(hnr, q)) {
                    matched_poi_hnr = true;
                    score += 0.8;
                    continue;
                }
            }
            // A number of four digits or more that did not match a house number is a numeric postcode.
            if digits >= 4 && digits == q.len() {
                area_named = true;
                if !postcode.is_empty() {
                    if typing && postcode.starts_with(q.as_str()) {
                        score += 0.6;
                        in_area = true;
                        continue;
                    }
                    // Rescue Excel-truncated leading-zero 5-digit postcodes (e.g. "7980" -> "07980" in eastern
                    // Germany or "2138" -> "02138" on the US East Coast) when the 4-digit tail matches exactly.
                    if digits == 4 && postcode.len() == 5 && postcode.as_bytes()[0] == b'0' && &postcode[1..] == q.as_str() {
                        score += 1.0;
                        in_area = true;
                        continue;
                    }
                    if postcode.len() == q.len() {
                        let same_region = postcode.len() >= 2 && postcode.as_bytes()[..2] == q.as_bytes()[..2];
                        in_area |= same_region;
                        same_region_mismatch |= same_region;
                        pc_mismatch = true;
                        score -= if same_region { 0.8 } else { 1.5 };
                        continue;
                    }
                }
            }
            if e.kind == 2 && e.hnr != NONE && digits > 0 && (digits <= 3 || !postcode.is_empty() || nums.len() >= 2) {
                unmatched_hnr += 1;
            }
            // ("S/N" and "bb" say that there is no number to find)
            if !text::is_no_number(q) {
                missing += 1;
            }
        }
        // "Calle 13 19" / "Rua 25 de Abril 17" / "Carrer 21 113" / "شارع 22 685" is street number first and house
        // number second; "1948 Road 4200" is house 1948 first. Penalize swapping street and house numbers strongly
        // enough that another city's swapped street cannot win.
        if num != NONE && num_named != 0 {
            let street_k = num_named.trailing_zeros() as usize;
            let street_first = langs & (text::ES | text::PT | text::IT | text::AR) != 0;
            if (street_first && house_k < street_k) || (langs & text::EN != 0 && !street_first && street_k < house_k) {
                score -= 0.65;
            }
        }
        // "Corso Cavour 33, Verona" is in the city of Verona before Zevio, which lies in the province of Verona. Only
        // between houses found, and not for a street that has the city's name itself.
        if city_named && num != NONE && adm_near_exact & !exact_name_mask & !kind_mask != 0 {
            score += 0.1;
        }
        // When an address query asks for a specific house number that does not match a POI's own house number,
        // do not let a higher-importance POI on the street (especially one whose name only matched city/state/kind
        // words, e.g. "Hilton Sydney" at 488 on "45 George St, Sydney") outrank the street itself.
        if e.kind == 2 && e.hnr != NONE && !matched_poi_hnr && unmatched_hnr > 0 && cov < 0.99 {
            let poi_only_adm_or_kind = !any_cls && (name_mask & !adm_any_mask & !kind_mask) == 0;
            score -= if poi_only_adm_or_kind { 2.0 } else { 0.8 };
        }
        if partial.is_some() {
            if area_named && !in_area {
                continue;
            }
            score -= 0.4 * unmatched as f32;
        }
        let unit = s.unit();
        if let Some(b) = p.bbox {
            let (fx, fy) = (hx as f64 / unit, hy as f64 / unit);
            if !crate::world::bbox_contains(b, fx, fy) {
                continue;
            }
        }
        let is_house = num != NONE || interp != 0;
        // Rural commune-in-same-postcode rescue: when a single postal code covers multiple municipalities (common
        // in France, Germany, Austria, Belgium) and an address names a neighbouring commune under the same exact
        // postcode, an exact street (`cov >= 0.99`) with an exact house number and exact postcode should beat a
        // houseless street match in the queried commune (while an exact city + house match still wins clearly).
        let exact_pc_house_street = e.kind == 1
            && exact_pc
            && num != NONE
            && !street_typo
            && !swapped_street
            && cov >= 0.99
            && (exact_name_mask & !kind_mask) != 0
            && partial.is_none();
        // Exact full street or settlement name + exact postcode with 1-2 unmatched postal-town words
        // (e.g. Swedish PostNord postort "Vällingby" / "Eksjö" vs OSM municipality "Stockholm" / "Nässjö"):
        // keep it from being dropped to no-answer while staying below any full (`unmatched == 0`) match.
        let exact_pc_name = (e.kind == 1 || e.kind == 0)
            && exact_pc
            && !street_typo
            && !swapped_street
            && !only_street_kind
            && cov >= 0.99
            && (exact_name_mask & !kind_mask) != 0
            && (name_mask & !clean_name_mask) == 0
            && partial.is_none()
            && unmatched <= 2;
        if pc_rescue && !exact_pc_house_street && !exact_pc_name && !pc_abbrev_match {
            continue;
        }
        if pc_ent_match {
            // Boost exact `place=postcode` entity above the bare city centre and namesake towns (#61):
            // when `e.postcode == NONE` it only received +0.5 from `num_named` vs +1.5 for `exact_pc`.
            if !exact_pc {
                score += 1.0;
            }
            if pc_abbrev_match {
                score += missing_cost;
            }
            score += 4.0;
        }
        if exact_pc_house_street && unmatched > 0 && unmatched <= 4 {
            score += missing_cost + 0.35;
        }
        // Exact full street name + exact postcode + matching town (`place_hits > 0`) with one extra unmatched
        // metro/alias word (e.g. `<metro>-<suburb>` where the suburb sits in a neighbouring state/district) when
        // no exact house number matched: keep the exact street ahead of a higher-importance POI/station that
        // missed the street name itself, while staying strictly below any full (`unmatched == 0`) match.
        if e.kind == 1
            && exact_pc
            && num == NONE
            && !street_typo
            && !swapped_street
            && cov >= 0.99
            && (exact_name_mask & !kind_mask) != 0
            && partial.is_none()
            && unmatched == 1
            && place_hits > 0
        {
            score += missing_cost;
        }
        // A street crossing a sub-postcode boundary inside the same town/postal region (e.g. 4800 Verviers /
        // 4802 Heusy, 10255 / 10232 Vilnius, or 10003 / 10010 NYC): soften the numeric same-region mismatch
        // penalty (-0.8) for an exact house on a non-typo full street in the matching admin area so the exact
        // house beats a houseless street segment (even one with higher OSM way importance or closer map bias)
        // while exact postcode + exact house still wins clearly (+0.85) (#59, #64, #75).
        let matched_adm = place_hits > 0 || (adm_any_mask & !kind_mask & !admin_qual_mask) != 0;
        let full_street = e.kind == 1 && !swapped_street && cov >= 0.99;
        // Issue #102: when a numeric token (`house_k`) is also an exact shard postcode (e.g. Swiss `"2615 Mon"`
        // / `"2615 Monta"` where `2615` is Sonvilier's postcode and `Casa di montagna 2615` is in `7742 Poschiavo`),
        // never award the partial-street (`cov < 0.99`) house bonus in a different postcode (`!exact_pc`).
        // Full-street queries (`"Casa di montagna 2615"`, `cov >= 0.99`) still receive the full `+0.80` above.
        let house_is_postcode = exact_house
            && house_k < nums.len()
            && (pc_word[..n_pc_word].iter().any(|&(pk, _)| pk as usize == house_k)
                || (nums[house_k].1 == 4
                    && nums[house_k].0.len() == 4
                    && is_4digit_pc_cc
                    && p.q.split_whitespace().next().is_some_and(|tok| norm_num(tok) == nums[house_k].0)));
        let mut whole = 0.0;
        if exact_house && full_street && unmatched == 0 {
            whole += 0.80;
        } else if exact_house
            && e.kind == 1
            && !street_typo
            && !swapped_street
            && unmatched == 0
            && (clean_name_mask & !kind_mask) != 0
            && !only_street_kind
            && (!house_is_postcode || exact_pc)
        {
            // Multi-word street prefix (`"72 Rue James"` -> `"Rue James Watt 72"`, `"1/14 Milton "` ->
            // `"Milton Road 1/14"`): keep exact house hits ahead of houseless exact-name streets/towns
            // while leaving full-name exact houses (`cov >= 0.99`) strictly ahead by >= +1.0 point.
            whole += 0.70;
        }
        if same_region_mismatch && !exact_pc && num != NONE && full_street && matched_adm {
            whole += 1.45;
        }
        if street_typo {
            damped += whole;
        } else {
            score += whole;
        }
        if has_filter {
            let kept = if is_house { allow_houses && cc_ok } else { entry_ok };
            if !kept {
                continue;
            }
        }
        if missing > 0 {
            // a number the street does not have: the street itself, further down. A bare settlement (`kind == 0`)
            // missing a non-postcode house number (`!area_named`) stays clearly below an exact partial-name street
            // house match (e.g. `"1/14 Milton "` -> `"Milton Road 1/14"` over city `"Milton"`).
            score -= if is_house {
                0.2
            } else if e.nnum > 0 {
                0.5
            } else if e.kind == 0 && !area_named {
                1.5
            } else {
                0.8
            } * missing as f32;
        }
        if let Some((lon, lat, kx, kind_scale)) = pos_geo {
            // near the centre of the map first: use exact house coordinates for houses, and nearest point on the
            // bounding box for streets so long highways/avenues are not penalized by a far centroid
            let (px, py) = if is_house {
                (hx as f64 / unit, hy as f64 / unit)
            } else if e.kind == 1 {
                if let Some([w, n, ea, s]) = hot.map_or(e.ext, |h| h.street_ext(&e)) {
                    let (lo_x, hi_x) = if w <= ea { (w as f64 / unit, ea as f64 / unit) } else { (ea as f64 / unit, w as f64 / unit) };
                    let (lo_y, hi_y) = if s <= n { (s as f64 / unit, n as f64 / unit) } else { (n as f64 / unit, s as f64 / unit) };
                    (lon.clamp(lo_x, hi_x), lat.clamp(lo_y, hi_y))
                } else {
                    (e.lon(unit), e.lat(unit))
                }
            } else {
                (e.lon(unit), e.lat(unit))
            };
            let km = metres_kx(lon, lat, px, py, kx) / 1000.0;
            score += 2.0 / (1.0 + km as f32 / 3.0);
            if kind_hit {
                // objects of the kind asked for, nearest first, over the scale of the view: before anything that
                // only carries the word in its name
                score += 3.0 + 3.0 / (1.0 + km as f32 / kind_scale);
            }
        }
        // (v4: the name is in the cold record; reuse it when already loaded, else read only the name varint below)
        let hit_name = if s.v4 && !e.is_cold_loaded() { NONE } else { e.name };
        let mut hflags = 0u8;
        let full_exact_name = (covered & all_words) == all_words && (exact & all_words) == all_words;
        let allow_stored = e.kind == 1
            && e.nnum > 0
            && !only_street_kind
            && !swapped_street
            && ((unmatched_non_kind == 0 && partial.is_none())
                || (cov >= 0.99 && (full_exact_name || (exact_name_mask & !kind_mask) != 0 || num_named != 0)));
        if allow_stored {
            hflags |= HF_ALLOW_STORED;
        }
        if street_typo {
            hflags |= HF_TYPO_DAMP;
        }
        if exact_house || interp != 0 || matched_poi_hnr {
            hflags |= HF_EXACT_HOUSE;
        }
        if pc_mismatch && !exact_pc {
            hflags |= HF_PC_MISMATCH;
        }
        let every_word = unmatched_non_kind == 0 && partial.is_none();
        if can_early_exit && tier >= 0 && damped == 0.0 && (!typos || every_word) && (n_top < p.limit || score > top_floor) {
            // Maintain `n_top` actual `tier >= 0` hits pairwise separated by `>= 800.0 m` (`2 * 400.0 m`).
            // By the triangle inequality, no single kept hit in `push_dedup` (`< 400.0 m` dedup radius) can
            // collapse two slots, so `out` is guaranteed to contain `>= n_top` distinct hits with `score >= top_floor`.
            let mut overlap_idx = 0usize;
            let mut overlaps = 0usize;
            for (idx, c) in top_cells[..n_top].iter().enumerate() {
                if metres(c.0 as f64 / unit, c.1 as f64 / unit, hx as f64 / unit, hy as f64 / unit) < 800.0 {
                    overlaps += 1;
                    overlap_idx = idx;
                }
            }
            if overlaps == 0 {
                if n_top < p.limit {
                    top_cells[n_top] = (hx, hy, score);
                    n_top += 1;
                    if n_top == p.limit {
                        top_floor = top_cells[..n_top].iter().map(|c| c.2).fold(f32::INFINITY, f32::min);
                    }
                } else if let Some(min_slot) = top_cells[..n_top].iter_mut().min_by(|a, b| a.2.total_cmp(&b.2)) {
                    if score > min_slot.2 {
                        *min_slot = (hx, hy, score);
                        top_floor = top_cells[..n_top].iter().map(|c| c.2).fold(f32::INFINITY, f32::min);
                    }
                }
            } else if overlaps == 1 && score > top_cells[overlap_idx].2 {
                top_cells[overlap_idx] = (hx, hy, score);
                if n_top >= p.limit {
                    top_floor = top_cells[..n_top].iter().map(|c| c.2).fold(f32::INFINITY, f32::min);
                }
            }
        }
        hits.push((RankedHit { hit: Hit { shard, ent: id, num, interp, score, x: hx, y: hy }, flags: hflags }, hit_name, e.kind, tier));
        if typos {
            // ("Улциа 11" is the street "Улица 11", not number 11 on "Улица 34")
            as_typed |= e.kind == 1
                && every_word
                && !only_street_kind
                && !swapped_street
                && (!street_typo || (num_named != 0 && num == NONE && missing == 0));
            house_of_every_word |= every_word && (exact_house || matched_poi_hnr);
            any_damped |= damped > 0.0;
            any_not_every_word |= !every_word;
            misspelled.push((damped, every_word));
        }
        // (its other places in the list only when they are not next to it)
        let apart = |x: i32, y: i32| metres(hx as f64 / unit, hy as f64 / unit, x as f64 / unit, y as f64 / unit) >= 400.0;
        for &(num, x, y) in places.iter().filter(|p| num != NONE && apart(p.1, p.2)) {
            hits.push((
                RankedHit { hit: Hit { shard, ent: id, num, interp, score: score - 0.001, x, y }, flags: hflags },
                hit_name,
                e.kind,
                tier,
            ));
            if typos {
                misspelled.push(misspelled[misspelled.len() - 1]);
            }
        }
    }
    // The number on a misspelled street counts for less, for it may be a neighbour of the street that is meant. When no
    // street has the words as typed, there is no such street. And when a house has every word, one of them misspelled,
    // a house without one of the words is not what was asked for: "Ligist 20" for "Grabenwarh 20, Ligist".
    for (h, &(damped, every_word)) in hits.iter_mut().zip(&misspelled) {
        if !as_typed {
            h.0.hit.score += damped;
        }
        if house_of_every_word && !every_word {
            h.0.hit.score -= 1.0;
        }
    }
    stage::add(Stage::Score, t2);
    if TRACE.with(|t| *t) {
        eprintln!(
            "trace ({} words): expand {} µs (ids {:?}, ranges {:?}, bytes {:?}), gather {} µs ({} candidates, order {:?}), score {} µs ({} hits)",
            words.len(),
            (t1 - t0).as_micros(),
            exp.iter().map(|x| x.ids.len()).collect::<Vec<_>>(),
            exp.iter().map(|x| x.range.1 - x.range.0).collect::<Vec<_>>(),
            exp.iter().map(|x| x.bytes).collect::<Vec<_>>(),
            (t2 - t1).as_micros(),
            cands.len(),
            order,
            t2.elapsed().as_micros(),
            hits.len()
        );
    }
    // Top-k selection avoids O(N log N) full sort when hundreds/thousands of candidates survive scoring.
    // Ties: tier, then importance (entry order), then house number.
    let cmp_hit = |a: &(RankedHit, u32, u8, i8), b: &(RankedHit, u32, u8, i8)| {
        b.0.hit
            .score
            .total_cmp(&a.0.hit.score)
            .then_with(|| b.3.cmp(&a.3))
            .then_with(|| a.0.hit.ent.cmp(&b.0.hit.ent))
            .then_with(|| a.0.hit.num.cmp(&b.0.hit.num))
    };
    let top_k = (p.limit.saturating_mul(4)).max(40);
    let split = if hits.len() > top_k.saturating_mul(3) {
        let (head, _, _) = hits.select_nth_unstable_by(top_k, cmp_hit);
        head.sort_unstable_by(cmp_hit);
        top_k
    } else {
        hits.sort_unstable_by(cmp_hit);
        hits.len()
    };
    // the same thing twice (a station's building and its platform, two pieces of one street, a town node and
    // its boundary): once; distinct feature kinds sharing a name nearby (e.g. a street and a locality) stay separate.
    // A group led by an accessory is answered by a higher-tier member within `REPRESENT`, keeping the group's score.
    const REPRESENT: f32 = 0.5;
    let mut out: Vec<RankedHit> = Vec::with_capacity(p.limit);
    // (name, 0 for a house on a street else NONE, x, y, kind, tier, index in `out`)
    let mut kept: Vec<(u32, u32, i32, i32, u8, i8, usize)> = Vec::new();
    let unit = s.unit();
    let mut push_dedup = |slice: &[(RankedHit, u32, u8, i8)]| {
        for &(r, name, kind, tier) in slice {
            let h = r.hit;
            let full = out.len() >= p.limit;
            // (sorted: when full, stop immediately if no kept entry is an accessory or nothing further can replace)
            if full && (!kept.iter().any(|k| k.5 < 0) || out.iter().map(|o| o.hit.score).fold(f32::MAX, f32::min) - h.score > REPRESENT) {
                break;
            }
            let name = if s.v4 && name == NONE { s.ent_name(h.ent) } else { name };
            let near_hit = |k: &(u32, u32, i32, i32, u8, i8, usize)| {
                metres(k.2 as f64 / unit, k.3 as f64 / unit, h.x as f64 / unit, h.y as f64 / unit) < 400.0
            };
            if let Some(k) = kept.iter_mut().find(|k| k.0 == name && k.4 == kind && (k.1 == NONE) == !h.is_street_house() && near_hit(k)) {
                // (only an accessory is replaced)
                if k.5 < 0 && tier > k.5 && out[k.6].hit.score - h.score <= REPRESENT {
                    out[k.6] = RankedHit { hit: Hit { score: out[k.6].hit.score, ..h }, flags: r.flags };
                    k.5 = tier;
                }
                continue;
            }
            if full {
                continue;
            }
            kept.push((name, if h.is_street_house() { 0 } else { NONE }, h.x, h.y, kind, tier, out.len()));
            out.push(r);
        }
        out.len() >= p.limit
            && (!kept.iter().any(|k| k.5 < 0)
                || slice.last().is_some_and(|l| out.iter().map(|o| o.hit.score).fold(f32::MAX, f32::min) - l.0.hit.score > REPRESENT))
    };
    if !push_dedup(&hits[..split]) && split < hits.len() {
        hits[split..].sort_unstable_by(cmp_hit);
        push_dedup(&hits[split..]);
    }
    (out, full, kind_full)
}

/// Per-query-word diagnostic match breakdown returned only in opt-in debug mode (`&debug=1` / `--debug`).
#[derive(Debug, Clone)]
pub struct WordDebug {
    pub word: String,
    pub field: &'static str,
    pub match_type: &'static str,
    pub edit_distance: Option<u8>,
    pub matched: Option<String>,
}

/// Per-hit diagnostic explanation computed cold after search, solely for the final `<= limit` hits (#43).
#[derive(Debug, Clone)]
pub struct HitDebug {
    pub shard: String,
    pub score: f32,
    pub importance: f32,
    pub match_type: &'static str,
    pub max_edit_distance: u8,
    pub matched_fields: Vec<String>,
    pub postcode_match: Option<&'static str>,
    pub housenumber_match: Option<&'static str>,
    pub words: Vec<WordDebug>,
}

/// Cold diagnostic explainer for one returned hit. Never called on the normal serving path.
pub fn explain_hit(s: &Shard, p: &Query, hit: &Hit) -> HitDebug {
    let q_str = if p.filter.as_ref().and_then(|f| f.country.as_deref()).is_none() {
        text::strip_country_qualifier(&p.q)
            .map(|(stripped, _)| stripped)
            .or_else(|| {
                if p.lon.is_some() && p.lat.is_some() {
                    return None;
                }
                text::trailing_country_qualifier(&p.q).filter(|&(_, cc, _)| s.meta.cc == cc).map(|(stripped, _, _)| stripped)
            })
            .unwrap_or(p.q.as_str())
    } else {
        p.q.as_str()
    };
    let langs = s.effective_langs();
    let all = words_of(q_str, langs);
    let mut last_text = all.last().is_some_and(|w| !w.as_bytes()[0].is_ascii_digit());
    let parsed = parse_of(q_str, text::PostcodeMode::of(&s.meta.cc, q_str));
    let mut nums: Vec<(String, usize)> = parsed.nums.iter().take(32).cloned().collect();
    let trailing_ws = q_str.ends_with(char::is_whitespace);
    let preserve_last = last_text && !trailing_ws && !q_str.trim_end().ends_with('.');
    let (text_words, comma_word) = words_cached(&parsed.text, parsed.comma_at, langs, preserve_last);
    let syn = &s.meta.synonyms;
    let n_text = text_words.len().min(MAX_WORDS);
    let mut words: Vec<&str> = text_words
        .iter()
        .take(n_text)
        .enumerate()
        .map(|(i, w)| if preserve_last && i + 1 == n_text { w.as_str() } else { text::synonym_of(w.as_str(), syn) })
        .collect();
    let mut after_comma_mask: u32 = 0;
    let stripped_words;
    if words.is_empty() {
        if let Some((_, tail)) = text::strip_postal_country_prefix(q_str.trim()) {
            stripped_words = words_of(tail, langs);
            words = stripped_words.iter().take(MAX_WORDS).map(|w| text::synonym_of(w.as_str(), syn)).collect();
        } else {
            words = all.iter().take(MAX_WORDS).map(|w| text::synonym_of(w.as_str(), syn)).collect();
        }
        nums.clear();
        last_text = true;
    } else if let Some(cw) = comma_word {
        for i in cw..words.len().min(32) {
            after_comma_mask |= 1 << i;
        }
    }
    if langs & text::DE != 0 && words.len() >= 3 {
        strip_de_place_qualifiers(&mut words, &mut after_comma_mask);
    }
    if parsed.ambiguous_leading_num && nums.is_empty() && words.len() == 2 && (langs & text::EN == 0 || hit.is_street_house()) {
        let num = words.remove(0);
        nums.push((num.to_string(), num.len()));
    }

    let e = s.ent(hit.ent);
    let mut toks = [0u32; 96];
    let n = e.tokens(&mut toks);
    let (nn, nw) = (e.nn as usize, e.nw as usize);
    let named = nn + e.nx as usize;
    let dict = s.dict();
    let mut buf = String::new();

    // Collect candidate field words with priority: name < alt < street/extra < class < adm_near < adm_far
    let mut field_words: Vec<(u8, &'static str, String)> = Vec::new();
    for (j, &tid) in toks[..n].iter().enumerate() {
        let (prio, field) = if j < nw {
            (0, "name")
        } else if j < named {
            (1, "alt")
        } else if e.kind == 2 && e.street != NONE {
            (2, "street")
        } else {
            (4, "adm_near")
        };
        field_words.push((prio, field, dict.get(tid, &mut buf).to_string()));
    }
    s.class(e.class).words(|tid| {
        field_words.push((3, "class", dict.get(tid, &mut buf).to_string()));
    });
    if e.adm != NONE {
        let a = s.adm(e.adm);
        a.near(|tid| field_words.push((4, "adm_near", dict.get(tid, &mut buf).to_string())));
        a.far(|tid| field_words.push((5, "adm_far", dict.get(tid, &mut buf).to_string())));
    }

    let is_de = langs & text::DE != 0;
    struct WordCand<'a> {
        rank: u8,
        prio: u8,
        field: &'static str,
        match_type: &'static str,
        edit_distance: Option<u8>,
        matched: &'a str,
    }
    let match_one = |qw: &str, allow_prefix: bool| -> WordDebug {
        let mut best: Option<WordCand<'_>> = None;
        let nchars = qw.chars().count();
        let first_ch = qw.chars().next();
        let maxd = if (4..64).contains(&nchars) && first_ch.is_some_and(|c| !c.is_numeric()) {
            if nchars <= 7 {
                1
            } else {
                2
            }
        } else {
            0
        };
        let qk = (is_de && nchars >= 4 && qw.bytes().all(|b| b.is_ascii_lowercase())).then(|| text::koeln(qw));
        let qtr = text::translit(qw);
        let quk = text::uk_latin_to_translit(qw, langs);
        let dir_alts = text::directional_alts(qw, langs);
        let ord_alt = text::ordinal_alt(qw, langs);
        let sv_alts = text::sv_street_suffix_alts(qw, langs);
        let typo_canons = text::typo_abbr_canons(qw, langs, true);
        let fr_ic_alt = text::fr_ic_ique_alt(qw, langs);
        let short_alt = allow_prefix.then(|| text::short_abbr_expansion(qw, langs)).flatten();
        let pfx_alts = if allow_prefix { text::prefix_alts(qw, langs) } else { Vec::new() };
        for (prio, field, tw) in &field_words {
            let cand = if tw == qw
                || dir_alts.contains(&tw.as_str())
                || ord_alt.as_deref() == Some(tw.as_str())
                || sv_alts.iter().any(|a| a == tw)
                || short_alt.as_deref() == Some(tw.as_str())
                || quk.as_deref() == Some(tw.as_str())
            {
                Some(WordCand { rank: 0, prio: *prio, field, match_type: "exact", edit_distance: Some(0), matched: tw.as_str() })
            } else if allow_prefix
                && ((tw.len() > qw.len() && tw.starts_with(qw))
                    || quk.as_deref().is_some_and(|u| tw.len() > u.len() && tw.starts_with(u))
                    || pfx_alts.contains(&tw.as_str()))
            {
                Some(WordCand { rank: 1, prio: *prio, field, match_type: "prefix", edit_distance: Some(0), matched: tw.as_str() })
            } else if typo_canons.contains(&tw.as_str()) || fr_ic_alt.as_deref() == Some(tw.as_str()) {
                Some(WordCand { rank: 2, prio: *prio, field, match_type: "typo", edit_distance: Some(1), matched: tw.as_str() })
            } else if maxd > 0 && tw.chars().next() == first_ch {
                text::word_distance(qw, tw, maxd)
                    .or_else(|| (nchars == 7 && tw.chars().count() == 9 && is_subseq(qw, tw)).then_some(2))
                    .map(|d| WordCand {
                        rank: 1 + d as u8,
                        prio: *prio,
                        field,
                        match_type: "typo",
                        edit_distance: Some(d as u8),
                        matched: tw.as_str(),
                    })
            } else if let Some(ref tr) = qtr {
                if tw == tr {
                    Some(WordCand { rank: 1, prio: *prio, field, match_type: "phonetic", edit_distance: Some(0), matched: tw.as_str() })
                } else {
                    None
                }
            } else if let Some(ref k) = qk {
                if tw.len() >= 4 && text::koeln(tw) == *k {
                    let d = text::word_distance(qw, tw, 3).map(|x| x as u8);
                    Some(WordCand { rank: 4, prio: *prio, field, match_type: "phonetic", edit_distance: d, matched: tw.as_str() })
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(c) = cand {
                if best.as_ref().is_none_or(|b| (c.rank, c.prio) < (b.rank, b.prio)) {
                    best = Some(c);
                }
            }
        }
        match best {
            Some(c) => WordDebug {
                word: qw.to_string(),
                field: c.field,
                match_type: c.match_type,
                edit_distance: c.edit_distance,
                matched: Some(c.matched.to_string()),
            },
            None => WordDebug { word: qw.to_string(), field: "none", match_type: "none", edit_distance: None, matched: None },
        }
    };

    let mut word_dbg: Vec<WordDebug> = Vec::with_capacity(words.len());
    for (i, &qw) in words.iter().enumerate() {
        let allow_prefix = last_text && !trailing_ws && i + 1 == words.len();
        let mut d = match_one(qw, allow_prefix);
        if d.field == "none" && i > 0 && e.adm != NONE && text::state_abbr_names(&s.meta.cc, qw).is_some() {
            let st_id = s.adm(e.adm).state;
            if st_id != NONE {
                let st_name = s.strs().get(st_id, &mut buf);
                if text::state_abbr_matches(&s.meta.cc, qw, st_name) {
                    d = WordDebug {
                        word: qw.to_string(),
                        field: "adm_far",
                        match_type: "exact",
                        edit_distance: Some(0),
                        matched: Some(st_name.to_string()),
                    };
                }
            }
        }
        if d.field == "none" {
            if let Some((stem, suf)) = text::split_suffix(qw, langs) {
                let ds = match_one(stem, false);
                if ds.field != "none" {
                    word_dbg.push(ds);
                    word_dbg.push(match_one(suf, allow_prefix));
                    continue;
                }
            }
        }
        word_dbg.push(d);
    }

    let mut matched_fields: Vec<String> = Vec::new();
    let mut push_field = |f: &str| {
        if !matched_fields.iter().any(|x| x == f) {
            matched_fields.push(f.to_string());
        }
    };
    let mut any_alt = false;
    let mut max_ed: u8 = 0;
    for wd in &word_dbg {
        if wd.field != "none" {
            push_field(wd.field);
            if wd.field == "alt" {
                any_alt = true;
            }
        }
        if let Some(d) = wd.edit_distance {
            max_ed = max_ed.max(d);
        }
    }
    if any_alt {
        let strs = s.strs();
        let mut lbuf = String::new();
        let mut check_lang = |sid: u32, label: &str| {
            if sid == NONE {
                return;
            }
            let lw = text::words(strs.get(sid, &mut lbuf), langs);
            if word_dbg.iter().any(|w| w.field == "alt" && w.matched.as_deref().is_some_and(|m| lw.iter().any(|x| x == m))) {
                push_field(label);
            }
        };
        check_lang(e.name_en, "name:en");
        s.for_each_lang_name(hit.ent, |code, sid| {
            if let Some(lbl) = s.lang_label(code) {
                let tag = format!("name:{lbl}");
                check_lang(sid, &tag);
            }
            true
        });
    }

    let postcode = if e.postcode != NONE { text::norm_postcode(s.strs().get(e.postcode, &mut buf)) } else { String::new() };
    let hnr = if e.hnr != NONE { norm_num(s.strs().get(e.hnr, &mut buf)) } else { String::new() };
    let mut postcode_match: Option<&'static str> = None;
    let mut housenumber_match: Option<&'static str> = if hit.num != NONE {
        Some("exact")
    } else if hit.interp != 0 {
        Some("interpolated")
    } else {
        None
    };
    let explain_mode = text::PostcodeMode::of(&s.meta.cc, q_str);
    let explain_asia_han = matches!(
        explain_mode,
        text::PostcodeMode::Asia | text::PostcodeMode::Han | text::PostcodeMode::Caribbean | text::PostcodeMode::Central
    );
    let mut unmatched_num = false;
    for (k, (q, digits)) in nums.iter().enumerate() {
        let digits = *digits;
        let typing = !last_text && !p.interpolate && k + 1 == nums.len();
        let is_brunei_pc =
            q.len() == 6 && q.as_bytes()[..2].iter().all(u8::is_ascii_alphabetic) && q.as_bytes()[2..].iter().all(u8::is_ascii_digit);
        let lettered_house = explain_asia_han && !is_brunei_pc && !crate::caribbean::is_norm_island_postcode(q, &s.meta.cc);
        if digits == 0 && !lettered_house && !text::is_house_number_in(q, &s.meta.cc) && !(s.meta.cc == "mx" && text::is_mx_sn(q)) {
            if !postcode.is_empty() {
                let tail = postcode_tail(q);
                if postcode == q.as_str() {
                    postcode_match = Some("exact");
                } else if postcode.len() > tail
                    && q.len() > tail
                    && postcode.get(..postcode.len() - tail).is_some_and(|d| Some(d) == q.get(..q.len() - tail))
                {
                    postcode_match = Some("prefix");
                } else if postcode_match.is_none() {
                    postcode_match = Some("mismatch");
                }
            }
            continue;
        }
        if !postcode.is_empty() && postcode == q.as_str() {
            postcode_match = Some("exact");
            continue;
        }
        if e.hnr != NONE {
            let raw_hnr = s.strs().get(e.hnr, &mut buf);
            if hnr == q.as_str()
                || (has_orientation_numbers(&s.meta.cc) && eq_orientation_num(raw_hnr, q))
                || (s.meta.cc == "cz" && eq_evidence_num(raw_hnr, q))
            {
                housenumber_match = Some("exact");
                continue;
            }
        }
        if hit.num != NONE {
            if let Some((hn_text, _, _)) = s.num(&e, hit.num) {
                let ntext = norm_num(&hn_text);
                let orient_ok = has_orientation_numbers(&s.meta.cc) && eq_orientation_num(&hn_text, q);
                let ev_ok = s.meta.cc == "cz" && eq_evidence_num(&hn_text, q);
                if ntext == q.as_str() || ntext.starts_with(q.as_str()) || orient_ok || ev_ok {
                    housenumber_match = Some("exact");
                    continue;
                }
            }
        }
        if !postcode.is_empty() && digits >= 4 && digits == q.len() {
            if typing && postcode.starts_with(q.as_str()) {
                postcode_match = Some("prefix");
                continue;
            }
            if digits == 4 && postcode.len() == 5 && postcode.as_bytes()[0] == b'0' && &postcode[1..] == q.as_str() {
                postcode_match = Some("leading_zero");
                continue;
            }
            if postcode.len() == q.len() {
                if postcode_match.is_none() {
                    postcode_match = Some("mismatch");
                }
                continue;
            }
        }
        if e.kind == 0
            && postcode.is_empty()
            && nums.len() == 1
            && digits >= 4
            && digits == q.len()
            && !word_dbg.iter().any(|w| w.match_type == "none")
            && word_dbg.iter().any(|w| w.field == "name" && matches!(w.match_type, "exact" | "prefix"))
        {
            // Check whether this town matched via its postcode entity (#62, #69).
            if let Some(pid) = dict.find(q) {
                if s.postings(pid).take(4).any(|pe| {
                    let pe_ent = s.ent(pe);
                    pe_ent.adm != NONE && {
                        let c = s.adm(pe_ent.adm).city;
                        c != NONE && (c == e.name || (e.name_en != NONE && c == e.name_en))
                    }
                }) {
                    postcode_match = Some("exact");
                    continue;
                }
            }
        }
        unmatched_num = true;
    }
    if matches!(postcode_match, Some("exact" | "prefix" | "leading_zero")) {
        push_field("postcode");
    }
    if matches!(housenumber_match, Some("exact" | "interpolated")) {
        push_field("housenumber");
    } else if unmatched_num && housenumber_match.is_none() {
        housenumber_match = Some("missing");
    }

    let match_type = if word_dbg.iter().any(|w| w.match_type == "none") {
        "partial"
    } else if word_dbg.iter().any(|w| w.match_type == "typo") {
        "typo"
    } else if word_dbg.iter().any(|w| w.match_type == "phonetic") {
        "phonetic"
    } else if word_dbg.iter().any(|w| w.match_type == "prefix") {
        "prefix"
    } else if !word_dbg.is_empty() && word_dbg.iter().all(|w| w.field == "class") {
        "class"
    } else {
        "exact"
    };

    HitDebug {
        shard: s.meta.cc.clone(),
        score: hit.score,
        importance: e.imp as f32 / 255.0,
        match_type,
        max_edit_distance: max_ed,
        matched_fields,
        postcode_match,
        housenumber_match,
        words: word_dbg,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_name_keeps_its_numbers() {
        for q in ["ซอยประชาสงเคราะห์ 33 แยก 8, กรุงเทพมหานคร", "ซอยวิภาวดีรังสิต 2 แยก 4-7, กรุงเทพมหานคร"]
        {
            let (w, _) = split_words_at(q, q.find(','), text::TH, false);
            let digits = |w: &[String]| w.iter().filter(|t| t.as_bytes()[0].is_ascii_digit()).count();
            assert!(w.len() > MAX_WORDS && digits(&w[..MAX_WORDS]) == digits(&w), "{w:?}");
        }
    }

    #[test]
    fn after_comma_mask_is_positional_when_words_repeat() {
        let p = text::parse("Am Graben 5, Wesel am Rhein");
        let (ws, cw) = words_cached(&p.text, p.comma_at, text::DE, false);
        assert_eq!(ws.as_slice(), &["am", "graben", "wesel", "am", "rhein"]);
        assert_eq!(cw, Some(2));
        let mut mask = 0u32;
        for i in cw.unwrap()..ws.len() {
            mask |= 1 << i;
        }
        assert_eq!(mask, 0b11100);
        let mut refs: Vec<&str> = ws.iter().map(String::as_str).collect();
        strip_de_place_qualifiers(&mut refs, &mut mask);
        // Pre-comma "am" in "Am Graben" stays untouched; only post-comma "am" in "Wesel am Rhein" is stripped.
        assert_eq!(refs, vec!["am", "graben", "wesel", "rhein"]);
        assert_eq!(mask, 0b1100);
    }
}
