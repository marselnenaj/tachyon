//! All loaded shards together: which of them a query goes to, and its answers merged.
//!
//! A server loads the shards of the countries it wants and, when present, the world shard (every country,
//! state, city and town and the best known objects of the planet). A query goes to the world shard, to the
//! shards around the centre of the map, and to the countries of the places its words name ("Marienplatz
//! München" asked from Vienna goes to Germany). With a map position the shards are asked in steps, nearest
//! first, and the search ends as soon as one has an answer with every word (`search_view`).
use crate::format::{Shard, ATYPE, NONE};
use crate::memo::Memo;
use crate::search::{self, Hit, Query};
use crate::stage::{self, Stage};
use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

type FxSet<T> = HashSet<T, std::hash::BuildHasherDefault<crate::memo::Fx>>;

struct RevScratch {
    found: Vec<(f64, f64, Hit)>,
    seen: FxSet<(u16, u32)>,
    pts: Vec<(i32, i32)>,
    class_ok: Vec<u8>,
    kbuf: String,
    vbuf: String,
    ccbuf: String,
}
impl RevScratch {
    fn new() -> Self {
        Self {
            found: Vec::with_capacity(256),
            seen: FxSet::with_capacity_and_hasher(1024, Default::default()),
            pts: Vec::with_capacity(64),
            class_ok: Vec::new(),
            kbuf: String::with_capacity(32),
            vbuf: String::with_capacity(32),
            ccbuf: String::with_capacity(8),
        }
    }
}
thread_local! {
    static REV_SCRATCH: RefCell<RevScratch> = RefCell::new(RevScratch::new());
}

/// Shards asked first: those with something in the one-degree cell of the centre, and up to this many within half
/// the view.
const STAGE1_NEAR: usize = 2;
/// Shards asked at most when the first have no full answer.
const STAGE2_NEAR: usize = 6;
/// A view reaches at least this far: a town at a border looks across it.
const MIN_REACH_KM: f64 = 25.0;
/// From this zoom on (a town or closer), answers farther than `FAR_FACTOR` times the view's reach lose
/// `FAR_PENALTY` of their score.
const FAR_ZOOM: f64 = 10.0;
const FAR_FACTOR: f64 = 2.0;
const FAR_PENALTY: f32 = 1.5;

/// How far a map's view reaches from its centre: half the diagonal of a 1280 x 800 window at this zoom (a
/// position without a zoom is read as zoom 10, about 75 km in central Europe).
pub fn view_km(lat: f64, zoom: Option<f64>) -> f64 {
    let z = zoom.unwrap_or(10.0);
    754.7 * 156.543 * lat.to_radians().cos().max(0.05) / 2f64.powf(z)
}

/// With a view zoomed in to a town or closer, answers farther than `FAR_FACTOR` times its reach lose
/// `FAR_PENALTY` of their score.
fn push_back_far(shards: &[Arc<Shard>], p: &Query, lon: f64, lat: f64, hits: &mut [Hit]) {
    if p.zoom.unwrap_or(10.0) < FAR_ZOOM {
        return;
    }
    let reach = view_km(lat, p.zoom).max(MIN_REACH_KM);
    for h in hits.iter_mut() {
        let unit = shards[h.shard as usize].unit();
        if search::metres(lon, lat, h.x as f64 / unit, h.y as f64 / unit) / 1000.0 > reach * FAR_FACTOR {
            h.score -= FAR_PENALTY;
        }
    }
}

/// Whether the best answer so far is near enough to end the search: within one and a half times the view's reach.
fn strong(shards: &[Arc<Shard>], hits: &[Hit], lon: f64, lat: f64, reach: f64) -> bool {
    let Some(best) = hits.iter().max_by(|a, b| a.score.total_cmp(&b.score)) else { return false };
    let unit = shards[best.shard as usize].unit();
    search::metres(lon, lat, best.x as f64 / unit, best.y as f64 / unit) / 1000.0 <= reach * 1.5
}

/// A house already in a reverse answer (one house can have several points in a shard).
struct HouseSeen {
    shard: u16,
    name: u32,
    num: String,
    osm: Option<(u8, u64)>,
    lon: f64,
    lat: f64,
}

pub struct World {
    pub shards: Vec<Arc<Shard>>,
    /// how often each shard was asked (for the order of warming)
    pub asked: Vec<AtomicU64>,
    world: Option<usize>,
    pub source: String,
    pub loaded_at: std::time::SystemTime,
    /// for each one-degree cell (`y * 360 + x`), the country shards with anything in it: `cell_shards[cells[c]..cells[c + 1]]`
    cells: Vec<u32>,
    cell_shards: Vec<u16>,
    /// what typed words mean in each shard, remembered (the same answers, less work)
    pub memo: Memo,
    /// whole answers, remembered (off unless the server sets a budget)
    pub answers: crate::memo::Answers,
}

/// The expansion memo's budget unless set otherwise.
pub const MEMO_MB: usize = 32;

/// True when a comma-less query begins with a leading house-number token (`85 Fairfield`, `402 Beta`,
/// `19a Oak`, `0575 Juan Luis San`, `13號 峰谷路3`, `5891 Avenue Dec`, `9001 150 Stre`), excluding standalone
/// postcodes (`8000 Zürich`, `0150 Oslo`, `8001 Cape Town`, `31-001 Kraków`, `100-0001 Tokyo`, `110 00 Praha`,
/// `10115 Berlin`) and trailing districts (`Praha 1`).
fn starts_with_house_num(q: &str) -> bool {
    let mut parts = q.trim_start().split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty());
    let first = parts.next().unwrap_or("");
    let bytes = first.as_bytes();
    let d_len = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if d_len == 0 {
        return false;
    }
    let rest = &first[d_len..];
    if matches!(rest, "號" | "号" | "番" | "番地" | "번지") {
        return true;
    }
    // Reject Polish (`NN-NNN`) and Japanese (`NNN-NNNN`) hyphenated postcodes.
    if rest.starts_with('-')
        && ((d_len == 2 && rest.len() == 4) || (d_len == 3 && rest.len() == 5))
        && rest[1..].bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    let tail: Vec<&str> = parts.take(3).collect();
    // Reject CZ/SK/SE/GR spaced 5-digit postcodes (`110 00 Praha`, `111 22 Stockholm`, `105 57 Athens`).
    if d_len == 3 && rest.is_empty() && tail.first().is_some_and(|t0| t0.len() == 2 && t0.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    if d_len == 4 && rest.is_empty() {
        // Accept 4-digit leading house numbers only when followed by >= 3 words (`"0575 Juan Luis San"`),
        // another numeric token (`"9001 150 Stre"`), or an unambiguous folded/canonical street-kind token
        // (`"5891 Avenue Dec"`, `"4299 Calle "`, `"1500 Rua Nova"`, `"1234 Straße X"`), without catching
        // `"0150 Oslo"`, `"8000 Zürich"`, `"8001 Cape Town"`, `"9000 St. Gallen"`, or `"8000 Grand Island"`.
        if tail.len() >= 3 {
            return true;
        }
        if tail.first().is_some_and(|t0| t0.as_bytes().first().is_some_and(u8::is_ascii_digit)) {
            return true;
        }
        return tail.iter().any(|t| crate::text::is_street_kind_raw(t));
    }
    if !(1..=3).contains(&d_len) {
        return false;
    }
    rest.is_empty()
        || (rest.len() <= 2 && rest.bytes().all(|b| b.is_ascii_alphabetic()))
        || (matches!(rest.as_bytes().first(), Some(b'-' | b'/'))
            && rest.len() >= 2
            && rest.len() <= 6
            && rest[1..].bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// How many shards are looked into for misspelled words after RAM-only Bloom pre-filtering, and how many are searched.
const MISSPELLED_LOOK: usize = 24;
const MISSPELLED_ASK: usize = 4;
/// How many additional countries that have all the words are probed (`NoPartial`, exact-only) when none of the
/// top-ranked countries has them in one entry.
const GUESS_MORE: usize = 32;

/// How much a shard has under some words: the largest place they name, or else their entries.
fn place_weight(s: &Shard, lo: u32, hi: u32) -> u64 {
    let places: u64 = s.adm_with(lo, hi).iter().take(16).map(|&p| s.adm_member_bytes(p as u32) as u64).sum();
    places.min(100_000_000) * 16 + s.post_bytes(lo, hi) as u64
}

impl World {
    /// Opens one shard file, or every `*.idx` in a directory.
    pub fn open(path: &Path) -> Result<World, String> {
        World::open_keeping(path, None)
    }

    /// Opens the data again, keeping every shard of `old` whose file is the same (path, inode, size and time): it
    /// is neither mapped nor read again.
    pub fn open_keeping(path: &Path, old: Option<&World>) -> Result<World, String> {
        let real = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut files = Vec::new();
        if real.is_dir() {
            for f in std::fs::read_dir(&real).map_err(|e| e.to_string())? {
                let f = f.map_err(|e| e.to_string())?.path();
                if f.extension().is_some_and(|e| e == "idx") && std::fs::metadata(&f).is_ok_and(|m| m.is_file()) {
                    files.push(f);
                }
            }
            files.sort();
        } else {
            files.push(real.clone());
        }
        if files.len() > u16::MAX as usize {
            return Err(format!("{}: too many shards ({} > {})", real.display(), files.len(), u16::MAX));
        }
        let mut slots: Vec<Option<Arc<Shard>>> = Vec::with_capacity(files.len());
        let mut to_open: Vec<(usize, &std::path::PathBuf)> = Vec::new();
        for (idx, f) in files.iter().enumerate() {
            let same = old.and_then(|o| {
                let m = std::fs::metadata(f).ok()?;
                let ident = crate::format::file_ident(f, &m);
                o.shards.iter().find(|s| s.ident == ident).cloned()
            });
            if same.is_none() {
                to_open.push((idx, f));
            }
            slots.push(same);
        }
        if to_open.len() >= 8 {
            let n_threads = std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 4).min(to_open.len());
            let chunk_size = to_open.len().div_ceil(n_threads);
            let opened: Result<Vec<(usize, Arc<Shard>)>, String> = std::thread::scope(|sc| {
                let handles: Vec<_> = to_open
                    .chunks(chunk_size)
                    .map(|chunk| {
                        sc.spawn(move || -> Result<Vec<(usize, Arc<Shard>)>, String> {
                            let mut local = Vec::with_capacity(chunk.len());
                            for &(idx, f) in chunk {
                                local.push((idx, Arc::new(Shard::open(f)?)));
                            }
                            Ok(local)
                        })
                    })
                    .collect();
                let mut all = Vec::with_capacity(to_open.len());
                for h in handles {
                    all.extend(h.join().map_err(|_| "shard open thread panicked".to_string())??);
                }
                Ok(all)
            });
            for (idx, shard) in opened? {
                slots[idx] = Some(shard);
            }
        } else {
            for (idx, f) in to_open {
                slots[idx] = Some(Arc::new(Shard::open(f)?));
            }
        }
        let shards: Vec<Arc<Shard>> = slots.into_iter().map(|s| s.expect("every shard slot filled")).collect();
        if shards.is_empty() {
            return Err(format!("{}: no shards", real.display()));
        }
        let world = shards.iter().position(|s| s.meta.cc == "world");
        let mut lists: Vec<Vec<u16>> = vec![Vec::new(); 360 * 180];
        for (i, s) in shards.iter().enumerate() {
            if Some(i) == world {
                continue;
            }
            for (b, &byte) in s.cover().iter().enumerate().take(360 * 180 / 8) {
                for k in 0..8 {
                    if byte & (1 << k) != 0 {
                        lists[b * 8 + k].push(i as u16);
                    }
                }
            }
        }
        let mut cells = Vec::with_capacity(lists.len() + 1);
        let mut cell_shards = Vec::new();
        cells.push(0);
        for l in lists {
            cell_shards.extend(l);
            cells.push(cell_shards.len() as u32);
        }
        Ok(World {
            asked: shards.iter().map(|_| AtomicU64::new(0)).collect(),
            shards,
            world,
            source: real.display().to_string(),
            loaded_at: std::time::SystemTime::now(),
            cells,
            cell_shards,
            memo: Memo::new(MEMO_MB << 20),
            answers: crate::memo::Answers::new(0),
        })
    }
    /// The order to warm the shards in: the world shard, the countries named (`first`), then the most asked, then
    /// the largest.
    pub fn warm_order(&self, first: &[String]) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.shards.len()).collect();
        let rank = |i: usize| {
            let s = &self.shards[i];
            let named = first.iter().position(|c| *c == s.meta.cc).unwrap_or(usize::MAX);
            (Some(i) != self.world, named, u64::MAX - self.asked[i].load(Relaxed), u64::MAX - s.file_len() as u64)
        };
        order.sort_by_key(|&i| rank(i));
        order
    }
    pub fn entries(&self) -> u64 {
        self.shards.iter().map(|s| s.meta.entries).sum()
    }
    pub fn house_numbers(&self) -> u64 {
        self.shards.iter().map(|s| s.meta.house_numbers).sum()
    }
    pub fn bytes(&self) -> u64 {
        self.shards.iter().map(|s| s.file_len() as u64).sum()
    }

    /// The country shards with anything within `km` of a point, nearest first, with how far their nearest
    /// one-degree cell is.
    fn shards_near(&self, lon: f64, lat: f64, km: f64) -> Vec<(f64, usize)> {
        let mut out: Vec<(f64, usize)> = Vec::new();
        if !lon.is_finite() || !lat.is_finite() || !km.is_finite() || km < 0.0 {
            return out;
        }
        let lon = lon.clamp(-180.0, 180.0);
        let lat = lat.clamp(-90.0, 90.0);
        let km = km.min(20_050.0);
        let (cx, cy) = ((lon + 180.0).floor() as i32, (lat + 90.0).floor() as i32);
        let km_lat = 110.54;
        let rings_y = ((km / km_lat).ceil() as i32 + 1).min(180);
        let rings_x = ((km / (111.32 * lat.to_radians().cos().max(0.05))).ceil() as i32 + 1).min(180);
        for y in cy.saturating_sub(rings_y).max(0)..=cy.saturating_add(rings_y).min(179) {
            for dx in -rings_x..=rings_x {
                let x = cx.saturating_add(dx).rem_euclid(360);
                let c = (y * 360 + x) as usize;
                let list = &self.cell_shards[self.cells[c] as usize..self.cells[c + 1] as usize];
                if list.is_empty() {
                    continue;
                }
                // the nearest point of the cell
                let (w, s) = (cx.saturating_add(dx) as f64 - 180.0, y as f64 - 90.0);
                let (px, py) = (lon.clamp(w, w + 1.0), lat.clamp(s, s + 1.0));
                let d = search::metres(lon, lat, px, py) / 1000.0;
                if d > km {
                    continue;
                }
                for &i in list {
                    match out.iter_mut().find(|o| o.1 == i as usize) {
                        Some(o) => o.0 = o.0.min(d),
                        None => out.push((d, i as usize)),
                    }
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    /// Country shards whose one-degree cells overlap `b` (`[west, south, east, north]`, supporting
    /// antimeridian-crossing boxes where `west > 0 && east < 0`), largest first.
    fn shards_in_bbox(&self, b: [f64; 4]) -> Vec<usize> {
        let [w, s, e, n] = b;
        if !w.is_finite() || !s.is_finite() || !e.is_finite() || !n.is_finite() || s > n || (w > e && !(w > 0.0 && e < 0.0)) {
            return Vec::new();
        }
        let y0 = ((s + 90.0).floor() as i32).clamp(0, 179);
        let y1 = ((n + 90.0).floor() as i32).clamp(0, 179);
        let x0 = ((w + 180.0).floor() as i32).clamp(0, 359);
        let x1 = ((e + 180.0).floor() as i32).clamp(0, 359);
        let mut seen = vec![false; self.shards.len()];
        let mut out: Vec<(u64, usize)> = Vec::new();
        let mut visit_x = |y: i32, x: i32| {
            let c = (y * 360 + x) as usize;
            for &i in &self.cell_shards[self.cells[c] as usize..self.cells[c + 1] as usize] {
                let i = i as usize;
                if Some(i) != self.world && !seen[i] {
                    seen[i] = true;
                    out.push((self.shards[i].meta.entries, i));
                }
            }
        };
        for y in y0..=y1 {
            if w <= e {
                for x in x0..=x1 {
                    visit_x(y, x);
                }
            } else {
                for x in x0..=359 {
                    visit_x(y, x);
                }
                for x in 0..=x1 {
                    visit_x(y, x);
                }
            }
        }
        out.sort_unstable_by(|a, b| b.cmp(a));
        out.into_iter().map(|(_, i)| i).collect()
    }

    /// Bounded set of country shards for typo-tolerant fallback when exact word routing yields nothing:
    /// either the shards overlapping `p.bbox` (when at most 16 overlap, capped at 8), or all country shards
    /// in a regional deployment (at most 16 country shards). Returns empty on large planet deployments
    /// without a regional `bbox` so routing never fans out across hundreds of shards.
    fn fallback_shards(&self, p: &Query) -> Vec<usize> {
        const REGIONAL_CAP: usize = 16;
        if let Some(b) = p.bbox {
            let in_bbox = self.shards_in_bbox(b);
            if !in_bbox.is_empty() && in_bbox.len() <= REGIONAL_CAP {
                return in_bbox.into_iter().take(8).collect();
            }
            return Vec::new();
        }
        let mut country: Vec<(u64, usize)> =
            self.shards.iter().enumerate().filter(|&(i, _)| Some(i) != self.world).map(|(i, s)| (s.meta.entries, i)).collect();
        if country.len() <= REGIONAL_CAP {
            country.sort_unstable_by(|a, b| b.cmp(a));
            return country.into_iter().map(|(_, i)| i).collect();
        }
        Vec::new()
    }

    /// The shards a query without a map position goes to, and how many trailing shards were chosen by
    /// `guess()` for knowing every word as typed. `extra` carries country shards already identified by
    /// searching `world.idx`, and `world_has_settlement` records whether those hits include a real
    /// settlement (`kind == 0`, `imp >= 0.25`) rather than only a tiny hamlet or POI.
    fn route(&self, p: &Query, extra: &[usize], world_has_settlement: bool) -> (Vec<usize>, usize, Vec<usize>) {
        if self.shards.len() == 1 {
            return (vec![0], 0, Vec::new());
        }
        let mut picked: Vec<usize> = Vec::new();
        let mut guessed = 0;
        let mut guess_pool: Vec<usize> = Vec::new();
        let pick = |i: usize, picked: &mut Vec<usize>| {
            if !picked.contains(&i) && Some(i) != self.world {
                picked.push(i)
            }
        };
        let bbox_shards = p.bbox.map(|b| self.shards_in_bbox(b));
        let mut pc_routed = false;
        // Unambiguous country postcode shapes (NL, GB, CA, PL, PT) route straight to their country shard.
        if let Some(cc) = postcode_country(&p.q) {
            if let Some(i) = self.shards.iter().position(|s| s.meta.cc == cc) {
                if bbox_shards.as_ref().is_none_or(|a| a.contains(&i)) {
                    pick(i, &mut picked);
                    pc_routed = true;
                }
            }
        }
        for &i in extra {
            if bbox_shards.as_ref().is_none_or(|a| a.contains(&i)) {
                pick(i, &mut picked);
            }
        }
        // the countries of the places and landmarks the query names (restricted to bbox when given)
        let (named_shards, named_has_settlement) = self.named(p);
        for i in named_shards {
            if bbox_shards.as_ref().is_none_or(|a| a.contains(&i)) {
                pick(i, &mut picked);
            }
        }
        let has_settlement = pc_routed || world_has_settlement || named_has_settlement;
        let has_digit = p.q.chars().any(|c| c.is_ascii_digit() || matches!(c, '０'..='９'));
        // Cityless leading-house-number prefix queries (`"85 Fairfield"`, `"40 Strada Cut"`, `"29 Mink"`,
        // `"51 Hobson S"`, `"0575 Juan Luis San"`, `"13 Rua das Al"`): an incidental town namesake in
        // `world.idx` (e.g. village "Cut" in Romania or "Fairfield" in US) must not starve `guess()`.
        let cityless_hn_prefix = !p.q.contains(',') && !pc_routed && starts_with_house_num(&p.q) && {
            let qwords = search::words_of(&p.q, 0);
            let non_digit: Vec<&str> = qwords.iter().map(String::as_str).filter(|w| !w.as_bytes()[0].is_ascii_digit()).collect();
            let distinct_count = non_digit
                .iter()
                .filter(|&&w| {
                    !crate::text::is_street_kind(w, crate::text::ALL_LANGS)
                        && !crate::text::is_street_kind_raw(w)
                        && !crate::text::is_street_connector(w)
                })
                .count();
            !non_digit.is_empty() && (distinct_count <= 1 || non_digit.last().is_some_and(|w| w.chars().count() <= 3))
        };
        // no centre and no place named: the largest shards that know every word as typed.
        // Also augment with `guess()` when a query carries a number (e.g. "Marktplatz 1", "Dorfstraße 1",
        // "Bahnhofstraße 1", "Station Road 1") and `world.idx` only matched a tiny hamlet/neighbourhood or
        // POI rather than a real city/town/village, or on cityless leading-house-number prefix queries.
        // Compute top-12 once so `search_traced` can expand into the remaining pool without re-running Bloom/dict scoring
        // while still allowing `pass1_saturated` to skip Pass 2 on native-street-kind queries.
        if picked.is_empty() {
            guess_pool = self.guess_ranked(p, 12);
            guess_pool.iter().take(6).copied().for_each(|i| pick(i, &mut picked));
            guessed = picked.len();
        } else if cityless_hn_prefix {
            picked.truncate(2);
            guess_pool = self.guess_ranked(p, 12);
            for &i in &guess_pool {
                if picked.len() >= 6 {
                    break;
                }
                pick(i, &mut picked);
            }
            // All shards on a cityless live house-number prefix (`"30 North St"`, `"200 General G"`) run
            // exact-only (`typos: false`), preventing costly Pass-2 typo scans on incidental town namesakes.
            guessed = picked.len();
        } else if has_digit && !has_settlement {
            picked.truncate(2);
            let before = picked.len();
            guess_pool = self.guess_ranked(p, 12);
            for &i in &guess_pool {
                if picked.len() >= 6 {
                    break;
                }
                pick(i, &mut picked);
            }
            guessed = picked.len() - before;
        }
        // regional deployments without a world shard (or regional bbox searches): when exact word routing finds
        // no shard, fall back to typo-tolerant search across the bounded candidate shards
        if picked.is_empty() && self.world.is_none() && p.typos {
            picked = self.fallback_shards(p);
        }
        // Skip `world.idx` upfront on cityless leading-house-number queries (`"30 North St"`, `"200 General G"`):
        // `world.idx` holds neither streets nor house numbers.
        let leading_hn = !p.q.contains(',') && starts_with_house_num(&p.q);
        if let Some(w) = self.world {
            if !leading_hn || picked.is_empty() {
                picked.insert(0, w);
            }
        }
        (picked, guessed, guess_pool)
    }

    pub fn search(&self, p: &Query) -> Vec<Hit> {
        self.search_traced(p).0
    }

    /// The countries of the places a query's words name, by the world shard: at most five, ranked by how many
    /// query words match a place there and its importance, plus whether any non-street-kind word matched a
    /// real settlement (`kind == 0`, `imp >= 0.25`, i.e. village/town/city rather than a tiny hamlet).
    fn named(&self, p: &Query) -> (Vec<usize>, bool) {
        let mut out = Vec::new();
        let Some(w) = self.world else { return (out, false) };
        let g = &self.shards[w];
        let dict = g.dict();
        let qwords = search::words_of(&p.q, 0);
        // Extract the post-comma locality words (almost always the city/locality in `<street>, <city>`) so a
        // famous street namesake in another country (e.g. `Pedro Domingo Murillo 6032, Montevideo`) cannot crowd
        // out the country of the post-comma city. Step back across trailing short state/country/postcode segments
        // (`"123 Main St, Newark, DE"` -> `"Newark"`), and disable post-comma priority on place-first queries
        // (`"Roma, Via San Fili 31"`, `"Paris, Rue Victor Hugo 10"`) where the trailing segment looks like a street.
        let post_comma_words: Vec<String> = {
            let mut segs: Vec<&str> = p.q.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
            while segs.len() >= 2 {
                let last_words = search::words_of(segs[segs.len() - 1], 0);
                let has_real_word =
                    last_words.iter().any(|w| !w.as_bytes()[0].is_ascii_digit() && w.len() >= 3 && !crate::text::is_street_connector(w));
                if has_real_word {
                    break;
                }
                segs.pop();
            }
            if segs.len() >= 2 {
                let tail_words = search::words_of(segs[segs.len() - 1], 0);
                let head_words = search::words_of(segs[0], 0);
                let looks_like_street = |ws: &[String]| {
                    ws.iter().any(|w| w.as_bytes()[0].is_ascii_digit())
                        || ws.iter().any(|w| crate::text::is_street_kind(w, crate::text::ALL_LANGS))
                };
                if looks_like_street(&tail_words) && !looks_like_street(&head_words) {
                    Vec::new()
                } else {
                    tail_words
                        .iter()
                        .filter(|w| !w.as_bytes()[0].is_ascii_digit() && w.len() >= 3 && !crate::text::is_street_connector(w))
                        .cloned()
                        .collect()
                }
            } else {
                Vec::new()
            }
        };
        // Never route via numeric tokens (house numbers, postcodes, ordinals like "1", "2", "12a") or
        // single-letter ASCII tokens (house suffixes like "1 a", country prefixes like "A-1010", initials):
        // world.idx contains numbered districts/villages ("Praha 1", "1-я Моква") and abbreviations ("a", "b")
        // that would otherwise hijack cityless "<street> <housenumber>" queries to unrelated countries.
        let skip_word = |w: &str| w.as_bytes()[0].is_ascii_digit() || (w.len() == 1 && w.is_ascii());
        let has_non_kind = qwords.iter().any(|w| !skip_word(w) && !crate::text::is_street_kind(w, crate::text::ALL_LANGS));
        let mut has_settlement = false;
        // (cc_str_id, post_comma_mask, word_mask, best_rank)
        let mut by_cc: Vec<(u32, u32, u32, u32)> = Vec::new();
        for (wi, word) in qwords.iter().enumerate().take(32) {
            if skip_word(word) {
                continue;
            }
            let is_kind = has_non_kind && crate::text::is_street_kind(word, crate::text::ALL_LANGS);
            let is_post =
                !is_kind && word.len() >= 3 && !crate::text::is_street_connector(word) && post_comma_words.iter().any(|pw| pw == word);
            if let Some(t) = dict.find(word) {
                // Skip generic street kinds unless the word itself names an exact town/city in `world.idx`
                // (e.g. Ronda, Largo, Corso).
                if is_kind && !g.postings(t).take(6).any(|e| g.ent(e).kind == 0) {
                    continue;
                }
                for e in g.postings(t).take(24) {
                    let ent = g.ent(e);
                    if (ent.kind == 0 || ent.kind == 2) && ent.adm != NONE {
                        if !is_kind && ent.kind == 0 && ent.imp >= 64 {
                            has_settlement = true;
                        }
                        let cc = g.adm(ent.adm).cc;
                        let bit = 1u32 << wi;
                        let pbit = if is_post && ent.kind == 0 && ent.imp >= 64 { bit } else { 0 };
                        if let Some(slot) = by_cc.iter_mut().find(|x| x.0 == cc) {
                            slot.1 |= pbit;
                            slot.2 |= bit;
                            slot.3 = slot.3.min(e);
                        } else {
                            by_cc.push((cc, pbit, bit, e));
                        }
                    }
                }
            }
        }
        by_cc.sort_unstable_by(|a, b| {
            b.1.count_ones().cmp(&a.1.count_ones()).then(b.2.count_ones().cmp(&a.2.count_ones())).then(a.3.cmp(&b.3))
        });
        // When the post-comma city matched at least one country in `world.idx` (e.g. `"Washington St 10, London"`),
        // route only to countries matching that post-comma city instead of also faulting unrelated countries whose
        // town/POI happened to share a pre-comma street word (`"Washington"` -> `us`). If those shards yield no
        // full match, `search_traced`'s `guess()` fallback still rescues edge cases.
        let has_post_comma_cc = by_cc.first().is_some_and(|x| x.1 != 0);
        for (cc, pmask, _, _) in by_cc {
            if has_post_comma_cc && pmask == 0 {
                break;
            }
            let Some(cc) = g.str(cc) else { continue };
            if let Some(i) = self.shards.iter().position(|s| s.meta.cc == cc) {
                if !out.contains(&i) && Some(i) != self.world {
                    out.push(i);
                    if out.len() >= 5 {
                        break;
                    }
                }
            }
        }
        (out, has_settlement)
    }

    /// The answers, and the shards that were asked for them.
    pub fn search_traced(&self, p: &Query) -> (Vec<Hit>, Vec<usize>) {
        let owned_q: Query;
        let p = if p.filter.as_ref().and_then(|f| f.country.as_deref()).is_none() {
            if let Some((stripped, cc)) = crate::text::strip_country_qualifier(&p.q) {
                let mut flt = p.filter.as_deref().cloned().unwrap_or_default();
                flt.country = Some(cc.to_string());
                owned_q = Query { q: stripped.to_string(), filter: Some(std::sync::Arc::new(flt)), ..p.clone() };
                &owned_q
            } else {
                p
            }
        } else {
            p
        };
        // Full trailing country name after the last comma (`"Zuidhrn, The Netherlands"`, `"Maminigui, Ivory Coast"`,
        // `"Diez de Octubre, Cuba"`): when no viewport bias (`lon`/`lat`) is set, probe all matching country shards
        // with the stripped query. Unambiguous country names short-circuit on any hit, while ambiguous country names
        // (`"Georgia"`, `"Lebanon"`, `"Cuba"`, `"Mexico"`, `"Armenia"`, `"Liberia"`, ...) require a real house/
        // postcode/name-digit match when digits are present and merge with normal multi-shard search so domestic
        // US/regional hits like `"Atlanta, Georgia"` naturally outrank incidental POIs.
        let mut country_probe_hits: Vec<Hit> = Vec::new();
        let mut country_probe_asked: Vec<usize> = Vec::new();
        if self.shards.len() > 1 && p.filter.as_ref().and_then(|f| f.country.as_deref()).is_none() && !(p.lon.is_some() && p.lat.is_some())
        {
            if let Some((stripped, cc, unambiguous)) = crate::text::trailing_country_qualifier(&p.q) {
                let bbox_shards = p.bbox.map(|b| self.shards_in_bbox(b));
                let matched: Vec<usize> = self
                    .shards
                    .iter()
                    .enumerate()
                    .filter(|&(idx, s)| Some(idx) != self.world && s.meta.cc == cc && bbox_shards.as_ref().is_none_or(|a| a.contains(&idx)))
                    .map(|(idx, _)| idx)
                    .collect();
                if !matched.is_empty() {
                    // The comma before the stripped country qualifier means the remaining phrase is a completed
                    // name, never a live prefix (e.g. `"Suolati, Finland"` -> `"Suolati "` runs full typo matching
                    // for `"Suolahti"` instead of prefix-matching street `"Suolatie"`).
                    let sq = Query { q: format!("{stripped} "), ..p.clone() };
                    let mut probed = Vec::new();
                    let mut probed_full = false;
                    for &i in &matched {
                        self.asked[i].fetch_add(1, Relaxed);
                        let (h, f) = search::search_memo(&self.shards[i], i as u16, &sq, Some(&self.memo));
                        probed_full |= f && !h.is_empty();
                        probed.extend(h);
                    }
                    let merged = self.merge(&sq, probed);
                    if !merged.is_empty() {
                        if unambiguous {
                            return (merged, matched);
                        }
                        let has_digits = stripped.chars().any(|c| c.is_ascii_digit() || matches!(c, '０'..='９'));
                        let top_matched_digit = !has_digits
                            || merged.first().is_some_and(|h| {
                                if h.is_street_house() {
                                    return true;
                                }
                                let s = &self.shards[h.shard as usize];
                                let e = s.ent(h.ent);
                                let parsed = search::parse_of(stripped, crate::text::PostcodeMode::of(&s.meta.cc, stripped));
                                if e.kind == 2 && e.hnr != NONE {
                                    if let Some(hnr) = s.str(e.hnr) {
                                        if parsed.nums.iter().any(|(q, _)| {
                                            search::eq_norm_num(&hnr, q)
                                                || (search::has_orientation_numbers(&s.meta.cc) && search::eq_orientation_num(&hnr, q))
                                        }) {
                                            return true;
                                        }
                                    }
                                }
                                let epc = (e.postcode != NONE).then(|| s.str(e.postcode)).flatten().map(|v| crate::text::norm_postcode(&v));
                                let ename = (e.name != NONE).then(|| s.str(e.name)).flatten();
                                let ename_pc = ename.as_deref().map(crate::text::norm_postcode);
                                if parsed.nums.iter().any(|(q, d)| {
                                    (*d == 0 || *d >= 4) && (epc.as_deref() == Some(q.as_str()) || ename_pc.as_deref() == Some(q.as_str()))
                                }) {
                                    return true;
                                }
                                if probed_full && e.kind == 0 && e.postcode == NONE && parsed.nums.iter().any(|(_, d)| *d == 0 || *d >= 4) {
                                    return true;
                                }
                                let sw = search::words_of(stripped, s.effective_langs());
                                sw.iter().any(|w| w.as_bytes()[0].is_ascii_digit())
                                    && ename.as_deref().is_some_and(|name| {
                                        let name_words = search::words_of(name, s.effective_langs());
                                        sw.iter()
                                            .filter(|w| w.as_bytes()[0].is_ascii_digit())
                                            .all(|dw| name_words.iter().any(|nw| nw == dw))
                                    })
                            });
                        if top_matched_digit {
                            // Calibrate stripped-query score for ambiguous country names: dropping the trailing
                            // state/city token inflates `3.0 * text_avg` (up to +0.90 vs adm_far) and for >= 2
                            // text words also unlocks the +0.70 multi-word exact-name bonus in `search.rs`.
                            let strip_text_words =
                                search::words_of(stripped, 0).iter().filter(|w| !w.as_bytes()[0].is_ascii_digit()).count();
                            let cal = if strip_text_words >= 2 { 1.35 } else { 0.95 };
                            country_probe_hits = merged
                                .into_iter()
                                .map(|mut h| {
                                    h.score -= cal;
                                    h
                                })
                                .collect();
                            country_probe_asked = matched;
                        }
                    } else if unambiguous {
                        // Unambiguous country qualifier returned empty on its loaded country shard(s): before
                        // giving up (never falling through to a 220-shard global scan for an explicit country!),
                        // rescue a single first-letter deletion typo in multi-word place names (e.g. `"Spanish ells,
                        // Bahamas"` -> `"Spanish Wells"`) verified strictly by edit distance <= 1 against a
                        // remaining unmatched word of the candidate name (0% false positives).
                        let has_digits = stripped.chars().any(|c| c.is_ascii_digit() || matches!(c, '０'..='９'));
                        if p.limit > 0 && p.typos && !has_digits {
                            let mut rescued = Vec::new();
                            for &i in &matched {
                                let s = &self.shards[i];
                                let langs = s.effective_langs();
                                let sw = search::words_of(stripped, langs);
                                if sw.len() < 2 || sw.len() > 5 {
                                    continue;
                                }
                                let dict = s.dict();
                                let unknown: Vec<usize> =
                                    sw.iter().enumerate().filter(|(_, w)| dict.find(w).is_none()).map(|(k, _)| k).collect();
                                if unknown.len() == 1 {
                                    let drop_k = unknown[0];
                                    let dropped = &sw[drop_k];
                                    if dropped.chars().count() >= 3 {
                                        let kept_q = format!(
                                            "{} ",
                                            sw.iter()
                                                .enumerate()
                                                .filter(|&(k, _)| k != drop_k)
                                                .map(|(_, w)| w.as_str())
                                                .collect::<Vec<_>>()
                                                .join(" ")
                                        );
                                        let rq = Query { q: kept_q, typos: false, limit: p.limit.max(10), ..sq.clone() };
                                        let (rh, _) = search::search_memo(s, i as u16, &rq, Some(&self.memo));
                                        for h in rh {
                                            let e = s.ent(h.ent);
                                            if e.name != NONE {
                                                if let Some(name) = s.str(e.name) {
                                                    let mut rem: Vec<String> = search::words_of(&name, langs).as_ref().clone();
                                                    for (k, kw) in sw.iter().enumerate() {
                                                        if k != drop_k {
                                                            if let Some(pos) = rem.iter().position(|w| w == kw) {
                                                                rem.swap_remove(pos);
                                                            }
                                                        }
                                                    }
                                                    if rem.iter().any(|nw| crate::text::word_distance(dropped, nw, 1).is_some()) {
                                                        rescued.push(h);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if !rescued.is_empty() {
                                return (self.merge(&sq, rescued), matched);
                            }
                        }
                        return (Vec::new(), matched);
                    }
                }
            }
        }
        if let Some(flt) = p.filter.as_ref().filter(|f| f.country.is_some()) {
            if self.shards.len() > 1 {
                let bbox_shards = p.bbox.map(|b| self.shards_in_bbox(b));
                let matched: Vec<usize> = self
                    .shards
                    .iter()
                    .enumerate()
                    .filter(|(idx, s)| {
                        Some(*idx) != self.world && flt.matches_country(&s.meta.cc) && bbox_shards.as_ref().is_none_or(|a| a.contains(idx))
                    })
                    .map(|(idx, _)| idx)
                    .collect();
                if !matched.is_empty() {
                    let mut all_hits = Vec::new();
                    for &i in &matched {
                        self.asked[i].fetch_add(1, Relaxed);
                        let (h, _) = search::search_memo(&self.shards[i], i as u16, p, Some(&self.memo));
                        all_hits.extend(h);
                    }
                    if let (Some(lon), Some(lat)) = (p.lon, p.lat) {
                        if lon.is_finite() && lat.is_finite() {
                            push_back_far(&self.shards, p, lon, lat, &mut all_hits);
                        }
                    }
                    return (self.merge(p, all_hits), matched);
                }
                if let Some(w) = self.world {
                    self.asked[w].fetch_add(1, Relaxed);
                    let (h, _) = search::search_memo(&self.shards[w], w as u16, p, Some(&self.memo));
                    return (self.merge(p, h), vec![w]);
                }
                return (Vec::new(), Vec::new());
            }
        }
        if let (Some(lon), Some(lat), true) = (p.lon, p.lat, self.shards.len() > 1) {
            return self.search_view(p, lon, lat);
        }
        // Query `world.idx` first when present (at zero extra cost) so the country of its best place/landmark
        // hits (e.g. Eiffel Tower -> fr, Colosseum -> it, Via del Corso -> it, Lisbn -> pt, Toky -> jp) is
        // always included in the country shards asked. For multi-word queries carrying digits (street addresses),
        // `world.idx` holds neither streets nor house numbers: use exact-only lookup so it never runs `scan::typo`
        // or 32x `without_words` passes on every global address query (keep typo search on 1-text-word digit
        // queries like `"10115 Brlin"` or `"Prha 1"`, and retry full `world.idx` on total miss below).
        let has_digit = p.q.chars().any(|c| c.is_ascii_digit() || matches!(c, '０'..='９'));
        let leading_hn = !p.q.contains(',') && starts_with_house_num(&p.q);
        let world_exact_only =
            has_digit && (leading_hn || search::words_of(&p.q, 0).iter().filter(|w| !w.as_bytes()[0].is_ascii_digit()).count() >= 2);
        let mut world_hits: Option<Vec<Hit>> = None;
        let mut world_ccs: Vec<usize> = Vec::new();
        let mut world_has_settlement = false;
        // Skip `world.idx` upfront on cityless leading-house-number queries (`"30 North St"`, `"200 General G"`):
        // `world.idx` holds neither streets nor house numbers and walking wide prefixes (`st*`) wastes 40-60 ms warm
        // and hundreds of ms under 512M caps.
        if let Some(w) = self.world.filter(|_| self.shards.len() > 1 && !leading_hn) {
            self.asked[w].fetch_add(1, Relaxed);
            let (wh, wh_full) = if world_exact_only {
                search::search_memo_exact(&self.shards[w], w as u16, p, Some(&self.memo))
            } else {
                search::search_memo(&self.shards[w], w as u16, p, Some(&self.memo))
            };
            let g = &self.shards[w];
            for h in wh.iter().take(5) {
                let e = g.ent(h.ent);
                if e.adm == NONE {
                    continue;
                }
                if e.kind == 0 && e.imp >= 64 {
                    world_has_settlement = true;
                }
                let Some(cc) = g.str(g.adm(e.adm).cc) else { continue };
                if let Some(i) = self.shards.iter().position(|s| s.meta.cc == cc) {
                    if Some(i) != self.world && !world_ccs.contains(&i) {
                        world_ccs.push(i);
                        if world_ccs.len() >= 2 {
                            break;
                        }
                    }
                }
            }
            // Fast path for positionless, digit-less, comma-less settlement & town-prefix queries (`"Arat"`,
            // `"Gost"`, `"Santa María d"`, `"New Ma"`): `world.idx` already indexes every city/town/village/hamlet
            // worldwide. When it already filled `p.limit` with strong `kind == 0` settlements (`score >= 5.0`) and
            // no query word is a street kind, answer directly from `world.idx` without faulting 6 giant country shards.
            if p.bbox.is_none()
                && p.filter.is_none()
                && !has_digit
                && !p.q.contains(',')
                && p.limit > 0
                && wh_full
                && wh.len() >= p.limit
                && wh.last().is_some_and(|h| h.score >= 5.0)
                && wh.iter().all(|h| g.ent(h.ent).kind == 0)
            {
                let qwords = search::words_of(&p.q, 0);
                let has_kind = qwords.iter().any(|qw| crate::text::is_street_kind(qw, crate::text::ALL_LANGS));
                if !has_kind && !qwords.is_empty() {
                    return (self.merge(p, wh), vec![w]);
                }
            }
            world_hits = Some(wh);
        }
        let (shards, guessed, guess_pool) = self.route(p, &world_ccs, world_has_settlement);
        let mut guessed_any = guessed > 0;
        let mut full_pool: Option<Vec<usize>> = (guessed > 0 && guess_pool.len() < 12).then(|| guess_pool.clone());
        let exact_from_init = shards.len().saturating_sub(guessed);
        let mut exact_only_asked: Vec<usize> =
            shards.iter().enumerate().filter_map(|(pos, &i)| (pos >= exact_from_init && Some(i) != self.world).then_some(i)).collect();
        let (mut hits, mut asked, mut any_full) = self.ask(p, &shards, guessed, world_hits);
        let allow_houses = p.filter.as_deref().is_none_or(Filter::allows_house_number);
        let top_missing_house = allow_houses && has_digit && hits.first().is_some_and(|h| self.hit_missing_house(p, h));
        if guessed == 0 && self.shards.len() > 1 {
            // If `named()` / `world.idx` routed only to shards that returned zero hits, no full match, a missing
            // queried house number (e.g. "Pedro Domingo Murillo 6032, Montevideo" matching a Bolivian street
            // without house 6032), or a hit whose postcode disagrees with a queried postcode, fall back to `guess()`.
            if hits.is_empty() || !any_full || top_missing_house || self.top_pc_mismatch(p, &hits, any_full) {
                let raw_guess = self.guess(p);
                if raw_guess.len() < 6 {
                    full_pool = Some(raw_guess.clone());
                }
                let retry: Vec<usize> = raw_guess.into_iter().filter(|i| !asked.contains(i)).collect();
                if !retry.is_empty() {
                    guessed_any = true;
                    let (more, more_asked, more_full) = self.ask(p, &retry, retry.len(), None);
                    any_full |= more_full;
                    for i in more_asked {
                        if !asked.contains(&i) {
                            asked.push(i);
                        }
                        if Some(i) != self.world && !exact_only_asked.contains(&i) {
                            exact_only_asked.push(i);
                        }
                    }
                    if !more.is_empty() {
                        if hits.is_empty() {
                            hits = more;
                        } else {
                            hits.extend(more);
                            hits = self.merge(p, hits);
                        }
                    }
                }
            }
        }
        let has_text_word = search::words_of(&p.q, 0).iter().any(|w| !w.as_bytes()[0].is_ascii_digit() && w.len() >= 2);
        // Also rescue small-country comma-qualified full addresses (`"Johan Sebastian Bach 611, Ciudad de la Costa"`,
        // `"Rua 25 de Abril 17, Piçarras"`, `"Colón 432, Melo"`, `"6th Street East 14, Trincity"`) when the initial
        // shards yielded zero full house hits or only a weak partial/typo match (`score < 5.0`): probe up to 18 shards,
        // early-stopping on the first strong full exact house match (`score >= 5.5`).
        let still_missing_house = allow_houses
            && has_digit
            && (hits.is_empty() || !any_full || hits.first().is_some_and(|h| h.score < 5.0 || self.hit_missing_house(p, h)));
        if allow_houses && has_digit && has_text_word && p.q.contains(',') && still_missing_house && self.shards.len() > 6 {
            let pool = if !guess_pool.is_empty() {
                guess_pool.clone()
            } else if let Some(ref existing) = full_pool {
                existing.clone()
            } else {
                let p18 = self.guess_ranked(p, 18);
                if p18.len() < 18 {
                    full_pool = Some(p18.clone());
                }
                p18
            };
            let extra: Vec<usize> = pool.into_iter().filter(|i| !asked.contains(i)).collect();
            let plain = Query { typos: false, ..p.clone() };
            let mut added = false;
            for i in extra {
                asked.push(i);
                if Some(i) != self.world && !exact_only_asked.contains(&i) {
                    exact_only_asked.push(i);
                }
                self.asked[i].fetch_add(1, Relaxed);
                let (h, f) = search::search_memo(&self.shards[i], i as u16, &plain, Some(&self.memo));
                if !h.is_empty() {
                    let found_house = f && h.first().is_some_and(|x| x.score >= 5.5 && !self.hit_missing_house(p, x));
                    any_full |= f;
                    hits.extend(h);
                    added = true;
                    if found_house {
                        break;
                    }
                }
            }
            if added {
                hits = self.merge(p, hits);
            }
        }
        // For cityless, bias-less house-numbered prefix queries (e.g. "19 Rue Philipp", "29 Mink", "2208 Nicara")
        // that routed via `guess()` (`guessed > 0`), probe additional candidate shards from `guess_pool` (zero
        // second `guess_ranked` scan) when the first 6 yielded fewer than `target` distinct-street strong house
        // hits (`score >= 6.4`), bounded to 14 total shards on specific prefixes (`last_tok_len >= 4`) and 10 on
        // shorter prefixes so broad short-tail prefixes stay fast.
        if allow_houses && guessed > 0 && has_digit && has_text_word && !p.q.contains(',') && self.shards.len() > 6 {
            let is_house_hit = |h: &Hit| -> bool {
                h.is_street_house() || {
                    let s = &self.shards[h.shard as usize];
                    let e = s.ent(h.ent);
                    e.kind == 2
                        && e.hnr != NONE
                        && s.str(e.hnr).is_some_and(|hnr| {
                            let parsed = search::parse_of(&p.q, crate::text::PostcodeMode::of(&s.meta.cc, &p.q));
                            parsed.nums.iter().any(|(q, _)| {
                                search::eq_norm_num(&hnr, q)
                                    || (search::has_orientation_numbers(&s.meta.cc) && search::eq_orientation_num(&hnr, q))
                            })
                        })
                }
            };
            let target = p.limit.min(5);
            let mut distinct_strong: Vec<String> = Vec::with_capacity(8);
            let mut distinct_any: Vec<String> = Vec::with_capacity(8);
            let mut nbuf = String::new();
            for h in &hits {
                if is_house_hit(h) {
                    let s = &self.shards[h.shard as usize];
                    let e = s.ent(h.ent);
                    let nm = if e.name != NONE { s.strs().get(e.name, &mut nbuf).to_lowercase() } else { String::new() };
                    if !nm.is_empty() {
                        if !distinct_any.contains(&nm) {
                            distinct_any.push(nm.clone());
                        }
                        if h.score >= 6.0 && !distinct_strong.contains(&nm) {
                            distinct_strong.push(nm);
                        }
                    }
                }
            }
            let last_tok_len = search::words_of(&p.q, 0).last().map_or(0, |w| w.chars().count());
            let specific_pfx = last_tok_len >= 4;
            let need_more = target > 0 && (distinct_any.len() < 3 || (specific_pfx && distinct_strong.len() < target));
            if need_more {
                let max_extra = if specific_pfx { 10 } else { 8 };
                let pool = if !guess_pool.is_empty() { guess_pool } else { self.guess_ranked(p, max_extra) };
                let extra: Vec<usize> = pool.into_iter().take(max_extra).filter(|i| !asked.contains(i)).collect();
                let plain = Query { typos: false, ..p.clone() };
                let mut added = false;
                for i in extra {
                    asked.push(i);
                    if Some(i) != self.world && !exact_only_asked.contains(&i) {
                        exact_only_asked.push(i);
                    }
                    self.asked[i].fetch_add(1, Relaxed);
                    let (h, f) = search::search_memo(&self.shards[i], i as u16, &plain, Some(&self.memo));
                    if !h.is_empty() {
                        any_full |= f;
                        for x in &h {
                            if is_house_hit(x) {
                                let s = &self.shards[x.shard as usize];
                                let e = s.ent(x.ent);
                                let nm = if e.name != NONE { s.strs().get(e.name, &mut nbuf).to_lowercase() } else { String::new() };
                                if !nm.is_empty() {
                                    if !distinct_any.contains(&nm) {
                                        distinct_any.push(nm.clone());
                                    }
                                    if x.score >= 6.0 && !distinct_strong.contains(&nm) {
                                        distinct_strong.push(nm);
                                    }
                                }
                            }
                        }
                        hits.extend(h);
                        added = true;
                        if (specific_pfx && distinct_strong.len() >= target) || (!specific_pfx && distinct_any.len() >= target) {
                            break;
                        }
                    }
                }
                if added {
                    hits = self.merge(p, hits);
                }
            }
        }
        let mut resolved = false;
        let mut promoted_lead: Option<Hit> = None;
        // The six largest countries that have all the words may not have them in one entry, and a small one does:
        // "Teck Antique Furniture Store, South Hill" is in Anguilla. Or they have them in one entry that is something
        // else: "Fort Road, St. John's" is in Antigua, not the church St. John's in Fort Smith.
        // Bounded to `GUESS_MORE` single-pass `NoPartial` probes (never running `without_words` or
        // `without_comma_segments`), skipped on degenerate comma strings, cityless 1-2 word prefixes, and whenever
        // an earlier `guess` already proved no additional matching shards exist worldwide.
        let qwords = search::words_of(&p.q, 0);
        let has_distinct = qwords.iter().any(|w| !w.as_bytes()[0].is_ascii_digit() && w.chars().count() >= 3);
        let comma_segs = if p.q.contains(',') { p.q.split(',').filter(|seg| !search::words_of(seg, 0).is_empty()).count() } else { 0 };
        let want_guess_more = has_distinct && (comma_segs >= 2 || (!leading_hn && qwords.len() >= 3));
        if p.limit > 0
            && self.shards.len() > 6
            && want_guess_more
            && (!any_full || (comma_segs >= 2 && !hits.iter().take(3).any(|h| self.is_named_in(p, h))))
        {
            let pool = match full_pool {
                Some(existing) => existing,
                None => self.guess_ranked(p, GUESS_MORE),
            };
            for i in pool.into_iter().filter(|i| !asked.contains(i)).collect::<Vec<_>>() {
                asked.push(i);
                if Some(i) != self.world && !exact_only_asked.contains(&i) {
                    exact_only_asked.push(i);
                }
                self.asked[i].fetch_add(1, Relaxed);
                let (h, f) = search::search_memo_exact(&self.shards[i], i as u16, p, Some(&self.memo));
                let named = h.first().is_some_and(|h| self.is_named_in(p, h));
                if !h.is_empty() && (named || (f && !any_full)) {
                    any_full |= f;
                    hits.extend(h);
                    hits = self.merge(p, hits);
                    if f && named {
                        break;
                    }
                }
            }
        }
        if p.limit > 0 && p.typos && !any_full && !leading_hn && self.shards.len() > 1 {
            let done;
            (hits, done) = self.ask_misspelled(p, hits, &mut asked, |i| exact_only_asked.contains(&i));
            if done {
                promoted_lead = hits.first().copied();
                resolved = true;
                any_full = true;
            }
        }
        // When strict all-word shard guessing found no full matching hit (for example an inflected Lithuanian town
        // like "Pabiržio" for "Pabiržis" or a typo in a multi-country deployment with >16 shards), try a bounded
        // Bloom + postcode relaxed shard guess with typos enabled (#64).
        if !resolved
            && p.typos
            && self.shards.len() > 1
            && (hits.is_empty() || (!any_full && (self.top_pc_mismatch(p, &hits, any_full) || hits[0].score < 2.0)))
        {
            let retry: Vec<usize> =
                self.guess_relaxed(p).into_iter().filter(|&i| !asked.contains(&i) || (guessed_any && Some(i) != self.world)).collect();
            if !retry.is_empty() {
                let (more, more_asked, _) = self.ask(p, &retry, 0, None);
                for i in more_asked {
                    if !asked.contains(&i) {
                        asked.push(i);
                    }
                }
                if !more.is_empty() {
                    if hits.is_empty() {
                        hits = more;
                    } else {
                        hits.extend(more);
                        hits = self.merge(p, hits);
                    }
                    resolved = true;
                }
            }
        }
        if !resolved && hits.is_empty() && p.typos && self.shards.len() > 1 {
            let fallback = self.fallback_shards(p);
            let retry: Vec<usize> =
                fallback.into_iter().filter(|&i| !asked.contains(&i) || (guessed_any && Some(i) != self.world)).collect();
            if !retry.is_empty() {
                let (more, more_asked, _) = self.ask(p, &retry, 0, None);
                for i in more_asked {
                    if !asked.contains(&i) {
                        asked.push(i);
                    }
                }
                hits = more;
            }
        }
        // Safety net for Finding #3: if `world.idx` ran exact-only on a multi-word digit query and every
        // country fallback returned zero hits (e.g. typo on a numbered place like `"New Yrok 1"`), retry
        // `world.idx` with full typo matching and query any newly discovered country shards.
        if hits.is_empty() && world_exact_only && p.typos {
            if let Some(w) = self.world.filter(|_| self.shards.len() > 1) {
                let wh = search::search_memo(&self.shards[w], w as u16, p, Some(&self.memo)).0;
                if !wh.is_empty() {
                    let g = &self.shards[w];
                    let bbox_shards = p.bbox.map(|b| self.shards_in_bbox(b));
                    let mut extra_ccs: Vec<usize> = Vec::new();
                    for h in wh.iter().take(5) {
                        let e = g.ent(h.ent);
                        if e.adm == NONE {
                            continue;
                        }
                        let Some(cc) = g.str(g.adm(e.adm).cc) else { continue };
                        if let Some(i) = self.shards.iter().position(|s| s.meta.cc == cc) {
                            if Some(i) != self.world
                                && (!asked.contains(&i) || guessed_any)
                                && !extra_ccs.contains(&i)
                                && bbox_shards.as_ref().is_none_or(|a| a.contains(&i))
                            {
                                extra_ccs.push(i);
                                if extra_ccs.len() >= 2 {
                                    break;
                                }
                            }
                        }
                    }
                    if !extra_ccs.is_empty() {
                        let (more, more_asked, _) = self.ask(p, &extra_ccs, 0, Some(wh));
                        for i in more_asked {
                            if !asked.contains(&i) {
                                asked.push(i);
                            }
                        }
                        hits = more;
                    } else {
                        hits = self.merge(p, wh);
                    }
                }
            }
        }
        if !country_probe_hits.is_empty() {
            let probe_top = country_probe_hits.first().map(|h| h.score).unwrap_or(f32::NEG_INFINITY);
            for i in country_probe_asked {
                if !asked.contains(&i) {
                    asked.push(i);
                }
            }
            hits.extend(country_probe_hits);
            hits = self.merge(p, hits);
            if let Some(lead) = promoted_lead {
                if lead.score >= probe_top && p.limit > 0 {
                    hits.retain(|h| (h.shard, h.ent, h.num, h.interp) != (lead.shard, lead.ent, lead.num, lead.interp));
                    hits.insert(0, lead);
                    hits.truncate(p.limit);
                }
            }
        }
        (hits, asked)
    }

    /// A search with the map's view: the shards nearest its centre first, more only when they have no answer
    /// with every word.
    ///
    /// 1. The world shard, the country under the centre of the map (and the next one when the view reaches
    ///    well into it), and the countries of the towns the world shard finds outside the view, unless the town
    ///    is all that was asked for.
    /// 2. When none of them has an answer with every word near enough: the other countries the view reaches.
    /// 3. When still none has every word: the countries of places named by the words, then the largest shards
    ///    that know every word as typed.
    ///
    /// Answers far outside a view zoomed in to a town or closer come after those inside it, unless they are
    /// much better: a village of the same name abroad does not push back the street one is looking at.
    fn search_view(&self, p: &Query, lon: f64, lat: f64) -> (Vec<Hit>, Vec<usize>) {
        let bbox_shards = p.bbox.map(|b| self.shards_in_bbox(b));
        let in_bbox = |i: usize| bbox_shards.as_ref().is_none_or(|allowed| allowed.contains(&i));
        let reach = view_km(lat, p.zoom).max(MIN_REACH_KM);
        let near: Vec<(f64, usize)> = self.shards_near(lon, lat, reach).into_iter().filter(|&(_, i)| in_bbox(i)).collect();
        let mut asked: Vec<usize> = Vec::new();
        let mut hits: Vec<Hit> = Vec::new();
        let mut full = false;
        let ask = |i: usize, q: &Query, asked: &mut Vec<usize>, hits: &mut Vec<Hit>, full: &mut bool| {
            if asked.contains(&i) || !in_bbox(i) {
                return;
            }
            asked.push(i);
            self.asked[i].fetch_add(1, Relaxed);
            let (h, f) = search::search_memo(&self.shards[i], i as u16, q, Some(&self.memo));
            *full |= f && !h.is_empty();
            hits.extend(h);
        };
        if let Some(cc) = postcode_country(&p.q) {
            if let Some(i) = self.shards.iter().position(|s| s.meta.cc == cc) {
                if Some(i) != self.world && in_bbox(i) {
                    ask(i, p, &mut asked, &mut hits, &mut full);
                    if full {
                        push_back_far(&self.shards, p, lon, lat, &mut hits);
                        return (self.merge(p, hits), asked);
                    }
                }
            }
        }
        let far = |h: &Hit| {
            let unit = self.shards[h.shard as usize].unit();
            search::metres(lon, lat, h.x as f64 / unit, h.y as f64 / unit) / 1000.0 > reach
        };
        let digits = p.q.chars().any(|c| c.is_ascii_digit() || matches!(c, '０'..='９'));
        // the countries around the centre first (Liechtenstein, too, not only its neighbours), and the next when the
        // view reaches well into it: when one has an
        // answer near the view with every word as typed, the countries of towns the words name elsewhere are not
        // asked, and the world shard is asked without typos
        let mut typed = false;
        for (k, &(d, i)) in near.iter().enumerate() {
            if k == 0 || (k < STAGE1_NEAR && d <= reach * 0.5) || (k < STAGE2_NEAR && d == 0.0) {
                if asked.contains(&i) {
                    continue;
                }
                asked.push(i);
                self.asked[i].fetch_add(1, Relaxed);
                let (h, f, t) = search::search_typed(&self.shards[i], i as u16, p, Some(&self.memo));
                full |= f && !h.is_empty();
                typed |= t && !h.is_empty() && strong(&self.shards, &h, lon, lat, reach);
                hits.extend(h);
            }
        }
        // the world shard: towns and countries, and through them the countries the words name.
        // Skip when a near shard already answered a query containing digits (house number / postcode) as typed:
        // world.idx holds neither streets nor house numbers.
        let mut towns: Vec<usize> = Vec::new();
        if let Some(w) = self.world.filter(|_| !(typed && digits)) {
            let plain = Query { typos: false, ..p.clone() };
            let (h, f) = search::search_memo(&self.shards[w], w as u16, if typed { &plain } else { p }, Some(&self.memo));
            asked.insert(0, w);
            self.asked[w].fetch_add(1, Relaxed);
            if (!f || digits) && !typed {
                let g = &self.shards[w];
                for x in h.iter().take(5).filter(|x| far(x)) {
                    let e = g.ent(x.ent);
                    if e.kind != 0 || e.adm == NONE {
                        continue;
                    }
                    let Some(cc) = g.str(g.adm(e.adm).cc) else { continue };
                    if let Some(i) = self.shards.iter().position(|s| s.meta.cc == cc) {
                        if !towns.contains(&i) && towns.len() < 3 {
                            towns.push(i);
                        }
                    }
                }
            }
            full |= f && !h.is_empty() && !digits;
            hits.extend(h);
        }
        // ("Dorfstraße, Ludesch": the world shard has no answer with both words, its words still name a town)
        let from_named = towns.is_empty() && !typed && search::words_of(&p.q, 0).len() >= 2;
        if from_named {
            towns = self.named(p).0;
        }
        for (k, i) in towns.into_iter().enumerate() {
            if from_named && k >= 3 && full {
                break;
            }
            ask(i, p, &mut asked, &mut hits, &mut full);
        }
        if !full || !strong(&self.shards, &hits, lon, lat, reach) {
            for &(_, i) in near.iter().take(STAGE2_NEAR) {
                ask(i, p, &mut asked, &mut hits, &mut full);
            }
        }
        if !full && !from_named {
            for i in self.named(p).0 {
                ask(i, p, &mut asked, &mut hits, &mut full);
            }
        }
        if !full {
            let plain = Query { typos: false, ..p.clone() };
            let as_typed_from = asked.len();
            for i in self.guess(p) {
                ask(i, &plain, &mut asked, &mut hits, &mut full);
            }
            let view_leading_hn = !p.q.contains(',') && starts_with_house_num(&p.q);
            if !full && p.limit > 0 && p.typos && !view_leading_hn {
                let as_typed = asked[as_typed_from..].to_vec();
                push_back_far(&self.shards, p, lon, lat, &mut hits);
                hits = self.merge(p, hits);
                (hits, _) = self.ask_misspelled(p, hits, &mut asked, |i| as_typed.contains(&i));
                if !hits.is_empty() {
                    return (hits, asked);
                }
            }
        }
        if hits.is_empty() && p.typos {
            for i in self.guess_relaxed(p) {
                ask(i, p, &mut asked, &mut hits, &mut full);
            }
        }
        push_back_far(&self.shards, p, lon, lat, &mut hits);
        (self.merge(p, hits), asked)
    }

    /// The most relevant shards that know every word as typed (the last a beginning), at most six.
    /// Pre-filters through each shard's compact `WordBloom` so irrelevant shards never fault in their dictionaries,
    /// then ranks matching shards by admin-place coverage (e.g. "Budapest" / "Szeged" in `hu.idx`) and rarest-word
    /// posting weight rather than raw shard size alone so smaller country shards are never crowded out by larger
    /// countries with incidental street-name or POI matches (#37).
    fn guess(&self, p: &Query) -> Vec<usize> {
        self.guess_ranked(p, 6)
    }

    fn guess_ranked(&self, p: &Query, max_shards: usize) -> Vec<usize> {
        let bbox_shards = p.bbox.map(|b| self.shards_in_bbox(b));
        let trailing_ws = p.q.ends_with(char::is_whitespace);
        let ends_dot = p.q.trim_end().ends_with('.');
        let raw_all = search::words_of(&p.q, 0);
        let all_numeric = !raw_all.is_empty() && raw_all.iter().all(|w| w.as_bytes()[0].is_ascii_digit());
        let last_prefix = !trailing_ws && (all_numeric || raw_all.last().is_none_or(|w| !w.as_bytes()[0].is_ascii_digit()));
        let preserve_last = !trailing_ws && !ends_dot && raw_all.last().is_none_or(|w| !w.as_bytes()[0].is_ascii_digit());
        let default_parsed = search::parse_of(&p.q, crate::text::PostcodeMode::Default);
        let leading_hn = !p.q.contains(',') && starts_with_house_num(&p.q);
        // the last word is not a segment of its own, as the town "Court" is in "Rue du Temple 22, Court"
        let in_street = p.q.rsplit(',').next().is_some_and(|seg| search::words_of(seg, 0).len() >= 2);
        // Pre-identify shards whose language natively recognizes an unambiguous >= 3-char street-kind word
        // in this query (`"strada"` -> IT/RO/MD/CH, `"rua"` -> PT/BR, `"rue"` -> FR/BE/CH/CA, `"avenue"` -> EN/FR).
        // Polysemous words that commonly appear in non-street names or cross-language landmarks (`"grand"`, `"gate"`,
        // `"plaza"`, `"promenade"`, `"ring"`, `"way"`, `"close"`, `"park"`, `"place"`, `"court"`, ...) are excluded
        // so `"Grand Hotel"`, `"Golden Gate"`, and `"100 Rockefeller Plaza"` never lock onto one language family.
        let raw_q_words = search::words_of(&default_parsed.text, 0);
        let has_long_text = raw_q_words.iter().any(|w| w.len() >= 3 && !w.as_bytes()[0].is_ascii_digit());
        let has_pc_candidate =
            default_parsed.nums.iter().any(|(q, digits)| (*digits == 0 || *digits >= 4) && q.len() >= 3 && q.len() <= 16)
                || p.q.split_whitespace().skip(1).any(|t| t.bytes().any(|b| b.is_ascii_digit()));
        let mut lang_native_cache: Vec<(u64, bool)> = Vec::with_capacity(24);
        let mut is_native_kind_langs = |langs: u64| -> bool {
            if !has_long_text || langs == 0 {
                return false;
            }
            if let Some(&(_, v)) = lang_native_cache.iter().find(|&&(l, _)| l == langs) {
                return v;
            }
            let canon = search::words_query_of(&default_parsed.text, langs, false);
            let matched = canon.iter().enumerate().any(|(idx, cw)| {
                let raw_ok = raw_q_words.get(idx).is_none_or(|rw| rw.len() >= 3 && !crate::text::is_polysemous_street_kind(rw));
                raw_ok
                    && !crate::text::is_polysemous_street_kind(cw)
                    && crate::text::is_street_kind(cw, langs)
                    && !crate::text::is_street_connector(cw)
            });
            lang_native_cache.push((langs, matched));
            matched
        };
        let mut native_idxs: Vec<usize> = Vec::new();
        if has_long_text {
            for (i, s) in self.shards.iter().enumerate() {
                if Some(i) == self.world {
                    continue;
                }
                if let Some(ref allowed) = bbox_shards {
                    if !allowed.contains(&i) {
                        continue;
                    }
                }
                if is_native_kind_langs(s.effective_langs()) {
                    native_idxs.push(i);
                }
            }
        }
        type GuessRank = (bool, bool, bool, bool, bool, bool, u64, u64, usize);
        // (pc_match, native_kind, hn_pair_match, street_num_match, hn_match, exact_last, rank, entries, shard_idx)
        let mut known: Vec<GuessRank> = Vec::new();
        let mut pair_ids: Vec<u32> = Vec::new();
        let mut pair_bytes_budget: usize = 384 * 1024;
        let mut eval_shard = |i: usize, native_kind: bool, known: &mut Vec<GuessRank>| {
            let s = &self.shards[i];
            let langs = s.effective_langs();
            let mode = crate::text::PostcodeMode::of(&s.meta.cc, &p.q);
            let mode_parsed;
            let parsed = if mode != crate::text::PostcodeMode::Default {
                mode_parsed = search::parse_of(&p.q, mode);
                &mode_parsed
            } else {
                &default_parsed
            };
            let raw_words = {
                let w = search::words_query_of(&parsed.text, langs, preserve_last);
                if w.is_empty() {
                    search::words_query_of(&p.q, langs, preserve_last)
                } else {
                    w
                }
            };
            let syn = &s.meta.synonyms;
            let n_raw = raw_words.len().min(search::MAX_WORDS);
            if n_raw == 0 {
                return;
            }
            let mut words_buf = [""; search::MAX_WORDS];
            for (k, w) in raw_words.iter().take(n_raw).enumerate() {
                words_buf[k] = if preserve_last && k + 1 == n_raw { w.as_str() } else { crate::text::synonym_of(w.as_str(), syn) };
            }
            let words = &words_buf[..n_raw];
            let n = words.len();
            // Skip house numbers when the query also has text words; for numeric-only queries (e.g. postcode
            // prefixes like "949" or "800"), check the shard's dictionary so only shards that index them are asked.
            let skip_digits = words.iter().any(|w| !w.as_bytes()[0].is_ascii_digit());
            let is_kind = |w: &str| crate::text::is_street_kind(w, langs) || s.is_custom_synonym_target(w);
            let is_qual = |k: usize, w: &str| n >= 3 && k >= 2 && crate::text::is_admin_qualifier(w, langs);
            let skip_kind = n >= 2 && words.iter().any(|w| !w.as_bytes()[0].is_ascii_digit() && !is_kind(w));
            // Canonical short form of a trailing >= 4-char street kind (`"avenue"` -> `"ave"`/`"av"` in EN/FR,
            // `"street"` -> `"st"` in EN) so `"622 10th Avenue"` matches EN/FR shards whose index stores `"ave"`.
            let last_canon: Option<String> = if preserve_last {
                let lw = words[n - 1];
                if lw.len() >= 4 && !lw.as_bytes()[0].is_ascii_digit() {
                    let mut cw = crate::text::words(lw, langs);
                    (cw.len() == 1 && cw[0] != lw).then(|| cw.swap_remove(0))
                } else {
                    None
                }
            } else {
                None
            };
            let may_have = words.iter().enumerate().all(|(k, w)| {
                (skip_digits && w.as_bytes()[0].is_ascii_digit())
                    || (skip_kind && is_kind(w))
                    || is_qual(k, w)
                    || if k + 1 == n && last_prefix { s.may_have_prefix(w) } else { s.may_have_word(w) }
                    || (n >= 2
                        && crate::text::split_suffix(w, langs).is_some_and(|(st, sf)| {
                            s.may_have_word(st) && if k + 1 == n && last_prefix { s.may_have_prefix(sf) } else { s.may_have_word(sf) }
                        }))
                    || crate::text::directional_alts(w, langs).iter().any(|&alt| s.may_have_word(alt))
                    || crate::text::uk_latin_to_translit(w, langs).is_some_and(|alt| {
                        if k + 1 == n && last_prefix {
                            s.may_have_prefix(&alt)
                        } else {
                            s.may_have_word(&alt)
                        }
                    })
                    || (k + 1 == n
                        && (last_canon.as_deref().is_some_and(|c| s.may_have_word(c))
                            || crate::text::short_abbr_expansion(w, langs).is_some_and(|alt| s.may_have_word(&alt))
                            || {
                                let st = crate::text::synonym_of(w, syn);
                                st != *w && s.may_have_word(st)
                            }))
            });
            if !may_have {
                return;
            }
            let dict = s.dict();
            // Two-pass selective-first verification: check dictionary existence starting with the longest
            // non-kind, non-last words before touching `AdmWords`, `AdmMemOff`, or `PostOff` (`score_range`),
            // so 3-char prefix Bloom false-positive shards bail out on a single dictionary lookup under tight RAM caps.
            let mut order = [0usize; search::MAX_WORDS];
            for (k, slot) in order[..n].iter_mut().enumerate() {
                *slot = k;
            }
            order[..n].sort_unstable_by(|&a, &b| {
                let key = |k: usize| -> (u8, usize) {
                    let w = words[k];
                    let tier = if (skip_digits && w.as_bytes()[0].is_ascii_digit()) || (skip_kind && is_kind(w)) || is_qual(k, w) {
                        2
                    } else if k + 1 == n {
                        1
                    } else {
                        0
                    };
                    (tier, usize::MAX - w.len())
                };
                key(a).cmp(&key(b))
            });
            let mut all = true;
            let mut exact_last = false;
            let mut ranges = [(0u32, 0u32); search::MAX_WORDS];
            let mut n_ranges = 0usize;
            for &k in &order[..n] {
                let w = words[k];
                if skip_digits && w.as_bytes()[0].is_ascii_digit() {
                    continue;
                }
                if k + 1 == n && last_prefix {
                    // (a street kind is known wherever it is one, though the shard may hold its short form only: the
                    // "avenue" of "Dublin, 13 Collins Avenue" is "ave" in Ireland and a rare word in Spain)
                    exact_last |= skip_kind && in_street && is_kind(w);
                    let (a, b) = dict.prefix_range(w);
                    if b > a {
                        if n >= 2 && w.len() >= 4 && dict.find(w).is_some() {
                            exact_last = true;
                        }
                        ranges[n_ranges] = (a, b);
                        n_ranges += 1;
                        continue;
                    }
                } else if let Some(id) = dict.find(w) {
                    if k + 1 == n && n >= 2 && w.len() >= 4 {
                        exact_last = true;
                    }
                    ranges[n_ranges] = (id, id + 1);
                    n_ranges += 1;
                    continue;
                }
                if n >= 2 {
                    if let Some((st, sf)) = crate::text::split_suffix(w, langs) {
                        if let Some(st_id) = dict.find(st) {
                            let sf_ok = if k + 1 == n && last_prefix {
                                let (a, b) = dict.prefix_range(sf);
                                b > a
                            } else {
                                dict.find(sf).is_some()
                            };
                            if sf_ok {
                                ranges[n_ranges] = (st_id, st_id + 1);
                                n_ranges += 1;
                                continue;
                            }
                        }
                    }
                }
                if let Some(alt_id) = crate::text::directional_alts(w, langs).iter().find_map(|&alt| dict.find(alt)) {
                    ranges[n_ranges] = (alt_id, alt_id + 1);
                    n_ranges += 1;
                    continue;
                }
                if let Some(alt) = crate::text::uk_latin_to_translit(w, langs) {
                    if k + 1 == n && last_prefix {
                        let (a, b) = dict.prefix_range(&alt);
                        if b > a {
                            if n >= 2 && alt.len() >= 4 && dict.find(&alt).is_some() {
                                exact_last = true;
                            }
                            ranges[n_ranges] = (a, b);
                            n_ranges += 1;
                            continue;
                        }
                    } else if let Some(alt_id) = dict.find(&alt) {
                        ranges[n_ranges] = (alt_id, alt_id + 1);
                        n_ranges += 1;
                        continue;
                    }
                }
                if k + 1 == n {
                    if let Some(alt_id) = last_canon.as_deref().and_then(|c| dict.find(c)) {
                        exact_last |= in_street && is_kind(last_canon.as_deref().unwrap_or(""));
                        ranges[n_ranges] = (alt_id, alt_id + 1);
                        n_ranges += 1;
                        continue;
                    }
                    if let Some(alt_id) = crate::text::short_abbr_expansion(w, langs).and_then(|alt| dict.find(&alt)) {
                        ranges[n_ranges] = (alt_id, alt_id + 1);
                        n_ranges += 1;
                        continue;
                    }
                    let st = crate::text::synonym_of(w, syn);
                    if st != w {
                        if let Some(alt_id) = dict.find(st) {
                            ranges[n_ranges] = (alt_id, alt_id + 1);
                            n_ranges += 1;
                            continue;
                        }
                    }
                }
                if (skip_kind && is_kind(w)) || is_qual(k, w) {
                    continue;
                }
                all = false;
                break;
            }
            if all {
                let mut max_adm_bytes = 0u64;
                let mut min_post = u64::MAX;
                let mut best_range: Option<(u32, u32)> = None;
                for &(lo, hi) in &ranges[..n_ranges] {
                    let hi_cap = hi.min(lo.saturating_add(8));
                    let mut ab = 0u64;
                    // On cityless leading-house-number street prefix queries, skip `AdmWords`/`AdmMemOff`
                    // (362 MiB section), and for wide prefixes (`hi - lo > 32`) estimate posting weight from
                    // prefix width instead of faulting cold `PostOff` pages across dozens of shards under 512M caps.
                    if !leading_hn {
                        let aw = s.adm_with(lo, hi_cap);
                        for &entry in aw.iter().take(16) {
                            ab = ab.saturating_add(s.adm_member_bytes(entry as u32) as u64);
                        }
                        max_adm_bytes = max_adm_bytes.max(ab);
                    }
                    let pb = if leading_hn && hi.saturating_sub(lo) > 32 {
                        ((hi - lo) as u64).saturating_mul(64)
                    } else {
                        (s.post_bytes(lo, hi_cap) as u64).max(ab)
                    };
                    if pb < min_post {
                        min_post = pb;
                        best_range = Some((lo, hi));
                    }
                }
                // Prioritise shards that actually contain a queried postcode (via `\x1f<pc>` on v0.2.4+ shards or
                // `place=postcode` dictionary entries on all shards) so small countries like LU/CH/AT/EE/LV/LT are
                // never crowded out by larger neighbours with prefix-only matches (#63).
                let mut pc_match = false;
                for (q, digits) in &parsed.nums {
                    if (*digits == 0 || *digits >= 4) && q.len() >= 3 && q.len() <= 16 {
                        let mut key = [0u8; 20];
                        key[0] = 0x1f;
                        key[1..1 + q.len()].copy_from_slice(q.as_bytes());
                        if let Ok(ks) = std::str::from_utf8(&key[..1 + q.len()]) {
                            if s.may_have_word(ks) && dict.find(ks).is_some() {
                                pc_match = true;
                                break;
                            }
                        }
                        if s.may_have_word(q) && dict.find(q).is_some() {
                            pc_match = true;
                            break;
                        }
                    }
                }
                // For multi-number street prefixes like `"4 168 So"` (`168 Sokak`) or `"9001 150 Stre"` (`150 Street`),
                // prioritise shards whose dictionary actually indexes the second number as a street name word, and let
                // it compete as the rarest street range for exact `\x1e<hn>` intersection below.
                let mut street_num_match = false;
                if parsed.nums.len() >= 2 {
                    let (n2, _) = &parsed.nums[1];
                    if s.may_have_word(n2) {
                        if let Some(n2_id) = dict.find(n2) {
                            street_num_match = true;
                            let pb = s.post_bytes(n2_id, n2_id + 1) as u64;
                            if pb > 0 && pb < min_post {
                                min_post = pb;
                                best_range = Some((n2_id, n2_id + 1));
                            }
                        }
                    }
                }
                // Check `\x1e<norm_hn>` existence for rare/suffixed house numbers (`hn_match`) AND, on selective
                // cityless leading-house-number prefixes (`min_post <= 16 KB`), verify via an O(k) two-pointer merge
                // in `PostData` (zero entity/string faults) whether the rarest street word/prefix actually intersects
                // `\x1e<norm_hn>` (`hn_pair_match`). This lifts true matches in smaller shards (`nl`, `dk`, `uy`, `ro`,
                // `ca`, `nz`, `tr`, `br`, `ar`) directly into the top slots ahead of bigger shards with 0 matching houses.
                let mut hn_match = false;
                let mut hn_pair_match = false;
                let mut primary_hn_id: Option<u32> = None;
                if leading_hn || (p.q.contains(',') && !parsed.nums.is_empty()) {
                    let find_hn = |raw: &str| -> Option<u32> {
                        let norm = crate::build::norm_num(raw);
                        if norm.is_empty() || norm.len() > 16 {
                            return None;
                        }
                        let mut key = [0u8; 20];
                        key[0] = 0x1e;
                        key[1..1 + norm.len()].copy_from_slice(norm.as_bytes());
                        std::str::from_utf8(&key[..1 + norm.len()]).ok().and_then(|ks| s.may_have_word(ks).then(|| dict.find(ks)).flatten())
                    };
                    if let Some((_, whole)) = parsed.unit.as_ref() {
                        if let Some(hid) = find_hn(whole) {
                            hn_match = true;
                            primary_hn_id = Some(hid);
                        }
                    }
                    if primary_hn_id.is_none() {
                        if let Some((q0, _)) = parsed.nums.first() {
                            primary_hn_id = find_hn(q0);
                        }
                    }
                    if !hn_match {
                        for (q, digits) in &parsed.nums {
                            let is_rare = *digits >= 3 || q.len() > *digits || q.starts_with('0');
                            if is_rare && find_hn(q).is_some() {
                                hn_match = true;
                                break;
                            }
                        }
                    }
                }
                if leading_hn && pair_bytes_budget > 0 {
                    if let (Some((r_lo, r_hi)), Some(hn_id)) = (best_range, primary_hn_id) {
                        let hn_pb = s.post_bytes(hn_id, hn_id + 1);
                        if r_hi > r_lo
                            && r_hi.saturating_sub(r_lo) <= 32
                            && min_post <= 16_384
                            && hn_pb > 0
                            && hn_pb <= 96 * 1024
                            && hn_pb <= pair_bytes_budget
                        {
                            pair_bytes_budget = pair_bytes_budget.saturating_sub(hn_pb + min_post as usize);
                            pair_ids.clear();
                            let (po, pd) = s.post_slices();
                            for wid in r_lo..r_hi {
                                Shard::walk_postings_raw(po, pd, wid, |e| {
                                    pair_ids.push(e);
                                    pair_ids.len() < 2048
                                });
                                if pair_ids.len() >= 2048 {
                                    break;
                                }
                            }
                            if !pair_ids.is_empty() {
                                pair_ids.sort_unstable();
                                pair_ids.dedup();
                                let max_e = pair_ids[pair_ids.len() - 1];
                                let mut pi = 0usize;
                                Shard::walk_postings_raw(po, pd, hn_id, |e| {
                                    if e > max_e {
                                        return false;
                                    }
                                    while pi < pair_ids.len() && pair_ids[pi] < e {
                                        pi += 1;
                                    }
                                    if pi < pair_ids.len() && pair_ids[pi] == e {
                                        hn_pair_match = true;
                                        return false;
                                    }
                                    pi < pair_ids.len()
                                });
                            }
                        }
                    }
                }
                if min_post == u64::MAX {
                    min_post = 0;
                }
                let rank = max_adm_bytes.min(100_000).saturating_add(min_post.saturating_mul(16));
                known.push((pc_match, native_kind, hn_pair_match, street_num_match, hn_match, exact_last, rank, s.meta.entries, i));
            }
        };
        if !native_idxs.is_empty() {
            for &i in &native_idxs {
                eval_shard(i, true, &mut known);
            }
        }
        // Only skip Pass 2 when Pass 1 has already mathematically saturated the top `max_shards` slots:
        // `GuessRank` sorts by `(pc_match, native_kind, ...)` descending, so when `!has_pc_candidate &&
        // known.len() >= max_shards` (or `known` already holds `>= max_shards` `pc_match` shards), no Pass-2
        // (`native_kind = false`) shard can ever displace the top `max_shards` winners.
        let pass1_saturated = if has_pc_candidate { known.iter().filter(|k| k.0).count() >= max_shards } else { known.len() >= max_shards };
        if !pass1_saturated {
            for (i, _) in self.shards.iter().enumerate() {
                if Some(i) == self.world || native_idxs.contains(&i) {
                    continue;
                }
                if let Some(ref allowed) = bbox_shards {
                    if !allowed.contains(&i) {
                        continue;
                    }
                }
                eval_shard(i, false, &mut known);
            }
        }
        known.sort_unstable_by(|a, b| b.cmp(a));
        known.iter().take(max_shards).map(|&(_, _, _, _, _, _, _, _, i)| i).collect()
    }

    /// Relaxed Bloom + postcode shard guess used only when exact all-word routing failed (e.g. a town written
    /// in an inflected case like Lithuanian `Pabiržio` for `Pabiržis`, or a typo in a multi-country deployment).
    /// Returns at most 4 shards that match either an exact postcode plus at least one distinctive word, or all
    /// distinctive words except one (#64).
    fn guess_relaxed(&self, p: &Query) -> Vec<usize> {
        let bbox_shards = p.bbox.map(|b| self.shards_in_bbox(b));
        let ends_dot = p.q.trim_end().ends_with('.');
        let preserve_last = !ends_dot && search::words_of(&p.q, 0).last().is_none_or(|w| !w.as_bytes()[0].is_ascii_digit());
        let default_parsed = search::parse_of(&p.q, crate::text::PostcodeMode::Default);
        let mut ranked: Vec<(bool, u32, u32, u64, usize)> = Vec::new();
        for (i, s) in self.shards.iter().enumerate() {
            if Some(i) == self.world {
                continue;
            }
            if let Some(ref allowed) = bbox_shards {
                if !allowed.contains(&i) {
                    continue;
                }
            }
            let langs = s.effective_langs();
            let mode = crate::text::PostcodeMode::of(&s.meta.cc, &p.q);
            let mode_parsed;
            let parsed = if mode != crate::text::PostcodeMode::Default {
                mode_parsed = search::parse_of(&p.q, mode);
                &mode_parsed
            } else {
                &default_parsed
            };
            let raw_words = search::words_query_of(&parsed.text, langs, preserve_last);
            let syn = &s.meta.synonyms;
            let n_raw = raw_words.len().min(search::MAX_WORDS);
            if n_raw == 0 {
                continue;
            }
            let mut words_buf = [""; search::MAX_WORDS];
            for (k, w) in raw_words.iter().take(n_raw).enumerate() {
                words_buf[k] = if preserve_last && k + 1 == n_raw { w.as_str() } else { crate::text::synonym_of(w.as_str(), syn) };
            }
            let words = &words_buf[..n_raw];
            let n = words.len();
            let is_kind = |w: &str| {
                crate::text::is_street_kind(w, langs)
                    || crate::text::short_abbr_expansion(w, langs).is_some_and(|e| crate::text::is_street_kind(&e, langs))
                    || s.is_custom_synonym_target(w)
            };
            let is_qual = |k: usize, w: &str| n >= 3 && k >= 2 && crate::text::is_admin_qualifier(w, langs);
            let mut n_distinct = 0u32;
            let mut bloom_hits = 0u32;
            let mut pfx_bloom_hits = 0u32;
            let word_bloom = |k: usize, w: &str| {
                (if k + 1 == n && preserve_last { s.may_have_prefix(w) } else { s.may_have_word(w) })
                    || crate::text::split_suffix(w, langs).is_some_and(|(st, sf)| s.may_have_word(st) && s.may_have_word(sf))
                    || crate::text::directional_alts(w, langs).iter().any(|&alt| s.may_have_word(alt))
                    || crate::text::uk_latin_to_translit(w, langs).is_some_and(|alt| {
                        if k + 1 == n && preserve_last {
                            s.may_have_prefix(&alt)
                        } else {
                            s.may_have_word(&alt)
                        }
                    })
                    || (k + 1 == n
                        && (crate::text::short_abbr_expansion(w, langs).is_some_and(|alt| s.may_have_word(&alt)) || {
                            let st = crate::text::synonym_of(w, syn);
                            st != w && s.may_have_word(st)
                        }))
            };
            for (k, &w) in words.iter().enumerate() {
                if w.as_bytes()[0].is_ascii_digit() || is_kind(w) || is_qual(k, w) {
                    continue;
                }
                n_distinct += 1;
                if word_bloom(k, w) {
                    bloom_hits += 1;
                } else if let Some((cut, _)) = w.char_indices().nth(4) {
                    if s.may_have_prefix(&w[..cut]) {
                        pfx_bloom_hits += 1;
                    }
                }
            }
            if n_distinct == 0 || bloom_hits == 0 {
                continue;
            }
            let mut pc_bloom = false;
            for (q, digits) in &parsed.nums {
                if (*digits == 0 || *digits >= 4) && q.len() >= 3 && q.len() <= 16 {
                    let mut key = [0u8; 20];
                    key[0] = 0x1f;
                    key[1..1 + q.len()].copy_from_slice(q.as_bytes());
                    if let Ok(ks) = std::str::from_utf8(&key[..1 + q.len()]) {
                        if s.may_have_word(ks) {
                            pc_bloom = true;
                            break;
                        }
                    }
                    if s.may_have_word(q) {
                        pc_bloom = true;
                        break;
                    }
                }
            }
            // Without a matching postcode Bloom hit, require that the one missing word shares at least a 4-char
            // prefix in `WordBloom` so positionless 2-word typo/unknown queries never fault cold shard dictionaries.
            if !pc_bloom && (n_distinct < 2 || bloom_hits + 1 < n_distinct || bloom_hits + pfx_bloom_hits < n_distinct) {
                continue;
            }
            let dict = s.dict();
            let mut pc_match = false;
            if pc_bloom {
                for (q, digits) in &parsed.nums {
                    if (*digits == 0 || *digits >= 4) && q.len() >= 3 && q.len() <= 16 {
                        let mut key = [0u8; 20];
                        key[0] = 0x1f;
                        key[1..1 + q.len()].copy_from_slice(q.as_bytes());
                        if let Ok(ks) = std::str::from_utf8(&key[..1 + q.len()]) {
                            if s.may_have_word(ks) && dict.find(ks).is_some() {
                                pc_match = true;
                                break;
                            }
                        }
                        if s.may_have_word(q) && dict.find(q).is_some() {
                            pc_match = true;
                            break;
                        }
                    }
                }
            }
            let mut word_hits = 0u32;
            let mut pfx_hits = 0u32;
            for (k, &w) in words.iter().enumerate() {
                if w.as_bytes()[0].is_ascii_digit() || is_kind(w) || is_qual(k, w) {
                    continue;
                }
                let exact_hit = (s.may_have_word(w) && dict.find(w).is_some())
                    || (k + 1 == n && preserve_last && s.may_have_prefix(w) && {
                        let (a, b) = dict.prefix_range(w);
                        b > a
                    })
                    || crate::text::split_suffix(w, langs).is_some_and(|(st, sf)| dict.find(st).is_some() && dict.find(sf).is_some())
                    || crate::text::directional_alts(w, langs).iter().any(|&alt| dict.find(alt).is_some())
                    || crate::text::uk_latin_to_translit(w, langs).is_some_and(|alt| {
                        (s.may_have_word(&alt) && dict.find(&alt).is_some())
                            || (k + 1 == n && preserve_last && s.may_have_prefix(&alt) && {
                                let (a, b) = dict.prefix_range(&alt);
                                b > a
                            })
                    })
                    || (k + 1 == n
                        && (crate::text::short_abbr_expansion(w, langs).is_some_and(|alt| dict.find(&alt).is_some()) || {
                            let st = crate::text::synonym_of(w, syn);
                            st != w && dict.find(st).is_some()
                        }));
                if exact_hit {
                    word_hits += 1;
                } else if let Some((cut, _)) = w.char_indices().nth(4) {
                    let stem = &w[..cut];
                    if s.may_have_prefix(stem) {
                        let (a, b) = dict.prefix_range(stem);
                        if b > a {
                            pfx_hits += 1;
                        }
                    }
                }
            }
            if (pc_match && word_hits >= 1) || (n_distinct >= 2 && word_hits + 1 >= n_distinct && word_hits + pfx_hits >= n_distinct) {
                ranked.push((pc_match, word_hits, pfx_hits, s.meta.entries, i));
            }
        }
        ranked.sort_unstable_by(|a, b| b.cmp(a));
        ranked.iter().take(4).map(|&(_, _, _, _, i)| i).collect()
    }

    fn top_pc_mismatch(&self, p: &Query, hits: &[Hit], full: bool) -> bool {
        let Some(h) = hits.first() else { return false };
        let s = &self.shards[h.shard as usize];
        let mode = crate::text::PostcodeMode::of(&s.meta.cc, &p.q);
        let asia_han = matches!(
            mode,
            crate::text::PostcodeMode::Asia
                | crate::text::PostcodeMode::Han
                | crate::text::PostcodeMode::Caribbean
                | crate::text::PostcodeMode::Central
        );
        let parsed = search::parse_of(&p.q, mode);
        let is_lettered_house = |q: &str, d: usize| {
            if d != 0 || !asia_han {
                return false;
            }
            let is_brunei_pc =
                q.len() == 6 && q.as_bytes()[..2].iter().all(u8::is_ascii_alphabetic) && q.as_bytes()[2..].iter().all(u8::is_ascii_digit);
            !is_brunei_pc && !crate::caribbean::is_norm_island_postcode(q, &s.meta.cc)
        };
        let has_pc = parsed.nums.iter().any(|(q, d)| {
            (*d == 0 || *d >= 4)
                && q.len() >= 4
                && !is_lettered_house(q, *d)
                && !crate::text::is_house_number_in(q, &s.meta.cc)
                && !(s.meta.cc == "mx" && crate::text::is_mx_sn(q))
        });
        if !has_pc {
            return false;
        }
        // A sole 4-digit number that already matched as a street house number (e.g. "1600 Pennsylvania Ave")
        // is not a mismatched postcode.
        if h.is_street_house() && parsed.nums.len() == 1 {
            return false;
        }
        let e = s.ent(h.ent);
        // A full-match town/city with no `postcode` field of its own (e.g. "6330 Ch" -> Cham) already
        // matched via `pc_towns` inside its shard.
        if full && e.kind == 0 && e.postcode == NONE {
            return false;
        }
        let epc = if e.postcode != NONE { s.str(e.postcode).as_deref().map(crate::text::norm_postcode) } else { None };
        let ename = if e.name != NONE { s.str(e.name).as_deref().map(crate::text::norm_postcode) } else { None };
        !parsed
            .nums
            .iter()
            .any(|(q, d)| (*d == 0 || *d >= 4) && (epc.as_deref() == Some(q.as_str()) || ename.as_deref() == Some(q.as_str())))
    }

    /// Whether the hit matches what a comma-delimited segment of the query names ("Fort Road" of
    /// "Fort Road, St. John's", "10115 Berlin, Germany", "100 N Main St, Chicago", "Paris, 20 Rue de la Ju").
    /// Uses `effective_langs()`, synonyms, directional/short-abbr expansions, postcodes, admin names (for
    /// places), and live-prefix matching so normal queries never falsely trigger multi-shard fallback.
    fn is_named_in(&self, p: &Query, h: &Hit) -> bool {
        if !p.q.contains(',') || p.limit == 0 {
            return true;
        }
        let s = &self.shards[h.shard as usize];
        let e = s.ent(h.ent);
        let langs = s.effective_langs();
        let parts: Vec<Vec<String>> = p.q.split(',').map(|seg| crate::text::words(seg, langs)).filter(|w| !w.is_empty()).collect();
        if parts.len() < 2 {
            return true;
        }
        let syn = &s.meta.synonyms;
        let mut raw = String::new();
        for t in [e.name, e.name_en, e.street, e.hnr, e.postcode] {
            if let Some(t) = s.str(t).filter(|_| t != NONE) {
                raw.push_str(&t);
                raw.push(' ');
            }
        }
        if e.kind == 0 && e.adm != NONE {
            let a = s.adm(e.adm);
            for t in [a.city, a.district, a.locality] {
                if let Some(t) = s.str(t).filter(|_| t != NONE) {
                    raw.push_str(&t);
                    raw.push(' ');
                }
            }
        }
        let mut name: Vec<String> =
            crate::text::words(&raw, langs).into_iter().map(|w| crate::text::synonym_of(&w, syn).to_string()).collect();
        let split_extras: Vec<String> =
            name.iter().filter_map(|w| crate::text::split_suffix(w, langs)).flat_map(|(a, b)| [a.to_string(), b.to_string()]).collect();
        name.extend(split_extras);
        let trailing_ws = p.q.ends_with(char::is_whitespace);
        let last_word = (!trailing_ws).then(|| search::words_of(&p.q, langs).last().cloned()).flatten();
        let street_len = if e.kind == 1 { s.str(e.name).map_or(0, |t| crate::text::words(&t, langs).len()) } else { 0 };
        let has_word = |w: &str, is_live: bool| -> bool {
            let sw = crate::text::synonym_of(w, syn);
            if name.iter().any(|nw| nw == sw || (is_live && nw.starts_with(sw))) {
                return true;
            }
            if crate::text::directional_alts(sw, langs).iter().any(|&a| name.iter().any(|nw| nw == a)) {
                return true;
            }
            if crate::text::short_abbr_expansion(sw, langs).is_some_and(|exp| name.iter().any(|nw| nw == &exp)) {
                return true;
            }
            if let Some((stem, suf)) = crate::text::split_suffix(sw, langs) {
                if name.iter().any(|nw| nw == stem) && name.iter().any(|nw| nw == suf) {
                    return true;
                }
            }
            false
        };
        let n_parts = parts.len();
        let max_parts = if e.kind == 1 { n_parts } else { 1 };
        parts.into_iter().take(max_parts).enumerate().any(|(pi, words)| {
            let seg_has_digit = words.iter().any(|w| w.bytes().any(|b| b.is_ascii_digit()));
            let is_last_seg = pi + 1 == n_parts;
            let eff_len: usize = words
                .iter()
                .map(|w| {
                    let sw = crate::text::synonym_of(w, syn);
                    if crate::text::split_suffix(sw, langs)
                        .is_some_and(|(stem, suf)| name.iter().any(|nw| nw == stem) && name.iter().any(|nw| nw == suf))
                    {
                        2
                    } else {
                        1
                    }
                })
                .sum();
            let len_ok = e.kind != 1 || (!trailing_ws && is_last_seg) || eff_len >= street_len;
            len_ok
                && words.iter().enumerate().any(|(wi, w)| {
                    let is_live = is_last_seg && wi + 1 == words.len() && last_word.as_deref() == Some(w.as_str());
                    has_word(w, is_live)
                })
                && words.iter().enumerate().all(|(wi, w)| {
                    let is_live = is_last_seg && wi + 1 == words.len() && last_word.as_deref() == Some(w.as_str());
                    has_word(w, is_live)
                        || w.bytes().any(|b| b.is_ascii_digit())
                        || (seg_has_digit
                            && (matches!(w.as_str(), "bis" | "ter" | "quater" | "no" | "nr")
                                || (w.len() == 1 && w.as_bytes()[0].is_ascii_alphabetic())))
                })
        })
    }

    fn hit_missing_house(&self, p: &Query, h: &Hit) -> bool {
        if h.is_street_house() {
            return false;
        }
        let s = &self.shards[h.shard as usize];
        let e = s.ent(h.ent);
        // Bare street hits missing a queried house number always trigger fallback. For non-street hits
        // (villages/POIs), trigger on comma-less leading-house-number queries (`"402 Beta"`, `"43 Egepar"`,
        // `"219 Rue Yo"`) AND on houseless POIs matching comma-qualified address queries (`"Colón 432, Melo"`,
        // `"Porvenir 252, Ballesteros"`), while leaving postcode queries (`"10115 Berlin"`) and numbered
        // districts (`"Praha 1"`) untouched.
        let leading_hn = !p.q.contains(',') && starts_with_house_num(&p.q);
        let comma_houseless_poi = p.q.contains(',') && e.kind == 2 && e.hnr == NONE;
        // Also catch 4-digit leading house numbers when the top hit is a country/settlement that did NOT match
        // a postcode at all (`"2208 Nicara"` -> `NI Nicaragua` with `postcode == NONE` and penalized score).
        let leading_4d_unmatched_place = e.kind == 0
            && e.postcode == NONE
            && h.score < 6.2
            && !p.q.contains(',')
            && p.q.split_whitespace().next().is_some_and(|t| t.len() == 4 && t.bytes().all(|b| b.is_ascii_digit()));
        if e.kind != 1 {
            if !leading_hn && !leading_4d_unmatched_place && !comma_houseless_poi {
                return false;
            }
            if e.kind == 0 && e.postcode == NONE && h.score >= 7.0 {
                return false;
            }
            if e.kind == 2 && e.hnr != NONE {
                if let Some(hnr) = s.str(e.hnr) {
                    let parsed = search::parse_of(&p.q, crate::text::PostcodeMode::of(&s.meta.cc, &p.q));
                    if parsed.nums.iter().any(|(q, _)| {
                        search::eq_norm_num(&hnr, q) || (search::has_orientation_numbers(&s.meta.cc) && search::eq_orientation_num(&hnr, q))
                    }) {
                        return false;
                    }
                }
            }
        }
        let qw = search::words_of(&p.q, s.effective_langs());
        if !qw.iter().any(|w| w.as_bytes()[0].is_ascii_digit()) {
            return false;
        }
        let epc_words = (e.postcode != NONE).then(|| s.str(e.postcode)).flatten().map(|pc| search::words_of(&pc, 0));
        let nwords = (e.name != NONE).then(|| s.str(e.name)).flatten().map(|name| search::words_of(&name, s.effective_langs()));
        let all_digits_matched = qw.iter().filter(|w| w.as_bytes()[0].is_ascii_digit()).all(|dw| {
            epc_words.as_ref().is_some_and(|pw| pw.iter().any(|x| x == dw)) || nwords.as_ref().is_some_and(|nw| nw.iter().any(|x| x == dw))
        });
        !all_digits_matched
    }

    fn hit_unfound_pc_house(&self, p: &Query, h: &Hit) -> bool {
        if h.is_street_house() {
            return false;
        }
        let s = &self.shards[h.shard as usize];
        let parsed = search::parse_of(&p.q, crate::text::PostcodeMode::of(&s.meta.cc, &p.q));
        if parsed.nums.len() < 2 {
            return false;
        }
        let e = s.ent(h.ent);
        e.kind != 2 || e.hnr == NONE
    }

    fn hit_exact_pc_house(&self, p: &Query, h: &Hit) -> bool {
        if !h.is_street_house() || h.score < 8.0 {
            return false;
        }
        let s = &self.shards[h.shard as usize];
        let e = s.ent(h.ent);
        if e.postcode == NONE {
            return false;
        }
        let Some(epc) = s.str(e.postcode).map(|v| crate::text::norm_postcode(&v)) else {
            return false;
        };
        let parsed = search::parse_of(&p.q, crate::text::PostcodeMode::of(&s.meta.cc, &p.q));
        parsed.nums.iter().any(|(q, d)| (*d == 0 || *d >= 4) && q.len() >= 4 && epc == *q)
    }

    /// The shards that know every word of the query as typed or as a misspelling, best first, at most
    /// `MISSPELLED_ASK`. For a query no shard has an answer to with every word: "Vioa utca 35, Budapest" is a street of
    /// Hungary, though Hungary has no "Vioa" and another country may have one.
    ///
    /// Stage 1 ranks all shards using strictly RAM-resident `WordBloom` filters (`may_have_word`, `may_have_prefix`,
    /// 3-char prefixes, and native street-kind match) with zero disk faults, keeping at most `MISSPELLED_LOOK`
    /// candidates (and strictly fewer when no word/postcode/kind matched at all). Stage 2 verifies exact dictionary
    /// presence, `place_weight`, and near-misspelling dictionary hits only on that bounded shortlist.
    fn guess_misspelled(&self, p: &Query) -> Vec<usize> {
        let raw_all = search::words_of(&p.q, 0);
        if !raw_all.iter().any(|w| !w.as_bytes()[0].is_ascii_digit() && w.chars().nth(3).is_some()) {
            return Vec::new();
        }
        let bbox_shards = p.bbox.map(|b| self.shards_in_bbox(b));
        let ends_dot = p.q.trim_end().ends_with('.');
        let live_last =
            !ends_dot && !p.q.ends_with(char::is_whitespace) && raw_all.last().is_none_or(|w| !w.as_bytes()[0].is_ascii_digit());
        let default_parsed = search::parse_of(&p.q, crate::text::PostcodeMode::Default);
        let mut default_words_cache: Vec<(u64, std::rc::Rc<Vec<String>>)> = Vec::with_capacity(16);
        let default_pc_keys: Vec<(String, String)> = default_parsed
            .nums
            .iter()
            .filter(|(q, digits)| (*digits == 0 || *digits >= 4) && (3..=16).contains(&q.len()))
            .map(|(q, _)| (format!("\x1f{q}"), q.clone()))
            .collect();
        // Stage 1 (RAM-only Bloom pre-filter across shards: zero DictData / AdmWords / PostOff disk faults).
        // Tuple: `(bloom_pc, native_kind, bloom_known, bloom_pfx3, entries, shard_idx)`
        let mut shortlist: Vec<(bool, bool, u32, u32, u64, usize)> = Vec::new();
        let mut any_strong = false;
        let mut max_distinct = 0usize;
        for (i, s) in self.shards.iter().enumerate() {
            if Some(i) == self.world || bbox_shards.as_ref().is_some_and(|b| !b.contains(&i)) {
                continue;
            }
            let langs = s.effective_langs();
            let mode = crate::text::PostcodeMode::of(&s.meta.cc, &p.q);
            let mode_parsed;
            let (parsed, words) = if mode == crate::text::PostcodeMode::Default {
                let w = if let Some((_, cached)) = default_words_cache.iter().find(|&&(l, _)| l == langs) {
                    cached.clone()
                } else {
                    let computed = search::words_query_of(&default_parsed.text, langs, live_last);
                    default_words_cache.push((langs, computed.clone()));
                    computed
                };
                (&default_parsed, w)
            } else {
                mode_parsed = search::parse_of(&p.q, mode);
                let w = search::words_query_of(&mode_parsed.text, langs, live_last);
                (&mode_parsed, w)
            };
            let n = words.len().min(search::MAX_WORDS);
            let (mut b_known, mut b_pfx3, mut b_unk, mut n_dist, mut has_long) = (0u32, 0u32, 0u32, 0usize, false);
            let mut native_kind = false;
            for (k, w) in words.iter().take(n).enumerate() {
                let last = live_last && k + 1 == n;
                let w = if last { w.as_str() } else { crate::text::synonym_of(w, &s.meta.synonyms) };
                if w.as_bytes()[0].is_ascii_digit()
                    || s.is_custom_synonym_target(w)
                    || (k >= 2 && crate::text::is_admin_qualifier(w, langs))
                {
                    continue;
                }
                if crate::text::is_street_kind(w, langs) {
                    if langs != 0 {
                        native_kind = true;
                    }
                    continue;
                }
                n_dist += 1;
                if w.chars().nth(3).is_some() {
                    has_long = true;
                }
                let hit_bloom = if last {
                    s.may_have_prefix(w)
                } else {
                    s.may_have_word(w) || crate::text::split_suffix(w, langs).is_some_and(|(a, b)| s.may_have_word(a) && s.may_have_word(b))
                };
                if hit_bloom {
                    b_known += 1;
                } else {
                    b_unk += 1;
                    if let Some(p3) = crate::format::prefix3(w) {
                        if s.may_have_prefix(p3) {
                            b_pfx3 += 1;
                        }
                    }
                }
            }
            if !has_long || b_unk > 2 {
                continue;
            }
            max_distinct = max_distinct.max(n_dist);
            let bloom_pc = if mode == crate::text::PostcodeMode::Default {
                default_pc_keys.iter().any(|(k, q)| s.may_have_word(k) || s.may_have_word(q))
            } else {
                parsed.nums.iter().any(|(q, digits)| {
                    (*digits == 0 || *digits >= 4) && (3..=16).contains(&q.len()) && {
                        let mut buf = [0u8; 20];
                        buf[0] = 0x1f;
                        buf[1..1 + q.len()].copy_from_slice(q.as_bytes());
                        std::str::from_utf8(&buf[..1 + q.len()]).is_ok_and(|k| s.may_have_word(k)) || s.may_have_word(q)
                    }
                })
            };
            if bloom_pc || native_kind || b_known > 0 {
                any_strong = true;
            }
            if bloom_pc || native_kind || b_known > 0 || b_pfx3 > 0 || n_dist == 1 {
                shortlist.push((bloom_pc, native_kind, b_known, b_pfx3, s.meta.entries, i));
            }
        }
        if shortlist.is_empty() {
            return Vec::new();
        }
        shortlist.sort_unstable_by(|a, b| b.cmp(a));
        let look_cap = if any_strong {
            MISSPELLED_LOOK
        } else if max_distinct <= 1 {
            12
        } else {
            // Multi-word query where zero shards matched any known word, postcode, or native street kind:
            // restrict strictly to prefix-3 matches and at most 8 shards so garbage/miss queries stay fast under 512M.
            shortlist.retain(|x| x.3 > 0);
            8
        };
        shortlist.truncate(look_cap);
        // Stage 2: verify exact dictionary words, `place_weight`, and near-misspellings only on the bounded shortlist.
        // Cap total `misspelling_of` scans per query so crafted multi-unknown queries cannot amplify disk I/O under 512M.
        const MAX_TYPO_LOOKUPS: usize = 32;
        let mut typo_lookups = 0usize;
        let mut found: Vec<(bool, std::cmp::Reverse<usize>, u64, usize)> = Vec::new();
        for (_, _, _, _, _, i) in shortlist {
            let s = &self.shards[i];
            let langs = s.effective_langs();
            let mode = crate::text::PostcodeMode::of(&s.meta.cc, &p.q);
            let mode_parsed;
            let (parsed, words) = if mode == crate::text::PostcodeMode::Default {
                let w = default_words_cache
                    .iter()
                    .find(|&&(l, _)| l == langs)
                    .map(|(_, c)| c.clone())
                    .unwrap_or_else(|| search::words_query_of(&default_parsed.text, langs, live_last));
                (&default_parsed, w)
            } else {
                mode_parsed = search::parse_of(&p.q, mode);
                let w = search::words_query_of(&mode_parsed.text, langs, live_last);
                (&mode_parsed, w)
            };
            let n = words.len().min(search::MAX_WORDS);
            let dict = s.dict();
            let (mut known, mut weight, mut unknown) = (0u32, 0u64, Vec::new());
            for (k, w) in words.iter().take(n).enumerate() {
                let last = live_last && k + 1 == n;
                let w = if last { w.as_str() } else { crate::text::synonym_of(w, &s.meta.synonyms) };
                if w.as_bytes()[0].is_ascii_digit()
                    || crate::text::is_street_kind(w, langs)
                    || s.is_custom_synonym_target(w)
                    || (k >= 2 && crate::text::is_admin_qualifier(w, langs))
                {
                    continue;
                }
                let range = if last {
                    s.may_have_prefix(w).then(|| dict.prefix_range(w)).filter(|r| r.1 > r.0)
                } else {
                    s.may_have_word(w).then(|| dict.find(w)).flatten().map(|t| (t, t + 1))
                };
                let split = || {
                    crate::text::split_suffix(w, langs)
                        .filter(|(a, b)| s.may_have_word(a) && s.may_have_word(b) && dict.find(b).is_some())
                        .and_then(|(a, _)| dict.find(a))
                        .map(|t| (t, t + 1))
                };
                match range.or_else(split) {
                    Some((a, b)) => {
                        known += 1;
                        weight = weight.max(place_weight(s, a, b.min(a + 8)));
                    }
                    None => unknown.push(w.to_string()),
                }
            }
            if unknown.len() > 2 {
                continue;
            }
            let has_postcode = if mode == crate::text::PostcodeMode::Default {
                default_pc_keys
                    .iter()
                    .any(|(k, q)| (s.may_have_word(k) && dict.find(k).is_some()) || (s.may_have_word(q) && dict.find(q).is_some()))
            } else {
                parsed.nums.iter().any(|(q, digits)| {
                    (*digits == 0 || *digits >= 4) && (3..=16).contains(&q.len()) && {
                        let key = format!("\x1f{q}");
                        [key.as_str(), q].iter().any(|k| s.may_have_word(k) && dict.find(k).is_some())
                    }
                })
            };
            let all = if unknown.is_empty() {
                // A shard may happen to contain a misspelled word by coincidence (e.g. "Straad 1, Arad" when
                // querying "Straad Orzari 68, București") and was only searched without typos in `guess()`.
                // Require at least two known words (or one known word + postcode) so empty/digit-only queries
                // never match vacuously.
                known >= 2 || (known >= 1 && has_postcode)
            } else {
                // Require at least one `>= 4`-char unknown word so `.all(...)` never returns true vacuously on
                // short unknown tokens like `"qqq zzz"` or `"Berlin qqq"`.
                let long_unknown: Vec<&str> = unknown.iter().map(String::as_str).filter(|w| w.chars().nth(3).is_some()).collect();
                if long_unknown.is_empty() {
                    false
                } else if typo_lookups >= MAX_TYPO_LOOKUPS {
                    break;
                } else {
                    long_unknown.iter().all(|w| {
                        if typo_lookups >= MAX_TYPO_LOOKUPS {
                            return false;
                        }
                        typo_lookups += 1;
                        let near = search::misspelling_of(s, w);
                        weight = near.iter().map(|&t| place_weight(s, t, t + 1)).max().unwrap_or(0).max(weight);
                        !near.is_empty()
                    })
                }
            };
            if all {
                found.push((has_postcode, std::cmp::Reverse(unknown.len()), weight, i));
            }
        }
        found.sort_unstable_by(|a, b| b.cmp(a));
        found.iter().take(MISSPELLED_ASK).map(|f| f.3).collect()
    }

    /// A misspelled word is in no country's dictionary, or by chance in the wrong one's: asks the countries of
    /// `guess_misspelled` that were not asked, or (`again`) only for the words as typed. Returns the answers with those
    /// there were, and whether one has every word.
    fn ask_misspelled(&self, p: &Query, mut hits: Vec<Hit>, asked: &mut Vec<usize>, again: impl Fn(usize) -> bool) -> (Vec<Hit>, bool) {
        if p.limit == 0 {
            return (Vec::new(), false);
        }
        let retry: Vec<usize> = self.guess_misspelled(p).into_iter().filter(|&i| !asked.contains(&i) || again(i)).collect();
        if retry.is_empty() {
            return (hits, false);
        }
        let house = |h: &[Hit]| h.first().is_some_and(|h| self.is_house(p, h));
        let (mut every_word, mut more) = (Vec::new(), Vec::new());
        for i in retry {
            self.asked[i].fetch_add(1, Relaxed);
            let (found, full) = search::search_memo(&self.shards[i], i as u16, p, Some(&self.memo));
            if full { &mut every_word } else { &mut more }.extend(found);
            if !asked.contains(&i) {
                asked.push(i);
            }
        }
        if let (Some(lon), Some(lat)) = (p.lon, p.lat) {
            push_back_far(&self.shards, p, lon, lat, &mut every_word);
            push_back_far(&self.shards, p, lon, lat, &mut more);
        }
        if every_word.is_empty() {
            // (nothing better than a house found with the words as typed)
            if !house(&hits) {
                hits.extend(more);
                hits = self.merge(p, hits);
            }
            return (hits, false);
        }
        hits.extend(more);
        hits = self.merge(p, hits);
        let mut best = self.merge(p, every_word);
        // An answer with every word, one of them misspelled, comes before one that leaves a word out: the house
        // "Ligist 20" is not "Grabenwarh 20, Ligist". Unless only the latter has the number.
        let lead = (house(&best) || !house(&hits)).then(|| best.first().copied()).flatten();
        best.extend(hits);
        let mut hits = self.merge(p, best);
        if let Some(lead) = lead {
            hits.retain(|h| (h.shard, h.ent, h.num, h.interp) != (lead.shard, lead.ent, lead.num, lead.interp));
            hits.insert(0, lead);
            hits.truncate(p.limit);
        }
        (hits, true)
    }

    /// A house number matching the query was found: on a street, or on a POI whose `hnr` matches a queried number.
    fn is_house(&self, p: &Query, h: &Hit) -> bool {
        if h.is_street_house() {
            return true;
        }
        let s = &self.shards[h.shard as usize];
        let e = s.ent(h.ent);
        if e.kind == 2 && e.hnr != NONE {
            if let Some(hnr) = s.str(e.hnr) {
                let parsed = search::parse_of(&p.q, crate::text::PostcodeMode::of(&s.meta.cc, &p.q));
                return parsed.nums.iter().any(|(q, _)| {
                    search::eq_norm_num(&hnr, q) || (search::has_orientation_numbers(&s.meta.cc) && search::eq_orientation_num(&hnr, q))
                });
            }
        }
        false
    }

    fn ask(&self, p: &Query, shards: &[usize], guessed: usize, world_hits: Option<Vec<Hit>>) -> (Vec<Hit>, Vec<usize>, bool) {
        let world_done = world_hits.is_some();
        let exact_from = shards.len().saturating_sub(guessed);
        let to_ask = shards.iter().filter(|&&i| !(Some(i) == self.world && world_done)).count();
        let has_non_exact = shards
            .iter()
            .enumerate()
            .any(|(pos, &i)| !(Some(i) == self.world && world_done) && !(pos >= exact_from && Some(i) != self.world));
        let plain = Query { typos: false, ..p.clone() };
        // Two-pass exact-first multi-shard execution: when asking >= 2 shards on a multi-word query with typos
        // enabled, run Phase A (`search_memo_pass1`, with Step-36 pre-intersection, `SplitMode::Exact`, and
        // `kind_best`) on non-guessed shards and full non-typo `search_memo(&plain)` on guessed shards.
        // If any country shard yields a full, digit- and postcode-satisfied match, skip Pass 2 completely.
        // Otherwise, retain every Pass-1 shard that already finished Phase A (`exact_done == true`) and run
        // `search_memo_pass2` ONLY on shards with `exact_done == false` — preserving 100% single-shard parity.
        if p.typos && has_non_exact && to_ask >= 2 && search::words_of(&p.q, 0).len() >= 2 {
            let mut pass1_hits: Vec<Hit> = Vec::new();
            let mut done_hits: Vec<Hit> = Vec::new();
            let mut done_shards: Vec<usize> = Vec::new();
            let mut pass1_asked: Vec<usize> = Vec::new();
            if world_done {
                if let Some(w) = self.world {
                    if shards.contains(&w) {
                        pass1_asked.push(w);
                    }
                }
            }
            let mut pass1_country_full = false;
            let mut done_any_full = false;
            for (pos, &i) in shards.iter().enumerate() {
                if Some(i) == self.world && world_done {
                    continue;
                }
                pass1_asked.push(i);
                self.asked[i].fetch_add(1, Relaxed);
                let exact = pos >= exact_from && Some(i) != self.world;
                let (h, f, exact_done) = if exact {
                    let (h, f) = search::search_memo(&self.shards[i], i as u16, &plain, Some(&self.memo));
                    (h, f, true)
                } else {
                    search::search_memo_pass1(&self.shards[i], i as u16, p, Some(&self.memo))
                };
                let is_full = f && !h.is_empty();
                let exact_pc_win = p.lon.is_none()
                    && p.limit > 0
                    && Some(i) != self.world
                    && is_full
                    && h.first().is_some_and(|top| self.hit_exact_pc_house(p, top))
                    && !self.top_pc_mismatch(p, &h, true);
                if Some(i) != self.world {
                    pass1_country_full |= is_full;
                }
                if exact_done {
                    done_any_full |= is_full;
                    done_shards.push(i);
                    done_hits.extend(h.iter().copied());
                }
                pass1_hits.extend(h);
                // When a country shard already matched exact street + exact house number + exact postcode +
                // exact city (`score >= 8.0`), stop querying remaining namesake shards (e.g. skip `us.idx`
                // once `de.idx` resolved `"Hauptstraße 12, 10115 Berlin"`).
                if exact_pc_win {
                    break;
                }
            }
            if pass1_country_full && !pass1_hits.is_empty() {
                if p.limit == 0 {
                    return (Vec::new(), pass1_asked, true);
                }
                let mut country_only: Vec<Hit> = pass1_hits.iter().copied().filter(|h| self.world != Some(h.shard as usize)).collect();
                if let (Some(lon), Some(lat)) = (p.lon, p.lat) {
                    push_back_far(&self.shards, p, lon, lat, &mut country_only);
                }
                let best_country = self.merge(p, country_only);
                let mut combined = world_hits.clone().unwrap_or_default();
                combined.extend(pass1_hits);
                if let (Some(lon), Some(lat)) = (p.lon, p.lat) {
                    push_back_far(&self.shards, p, lon, lat, &mut combined);
                }
                let merged = self.merge(p, combined);
                let allow_houses = p.filter.as_deref().is_none_or(Filter::allows_house_number);
                let has_digit = p.q.chars().any(|c| c.is_ascii_digit() || matches!(c, '０'..='９'));
                let missing_house = allow_houses
                    && has_digit
                    && best_country.first().is_some_and(|h| self.hit_missing_house(p, h) || self.hit_unfound_pc_house(p, h));
                if !merged.is_empty()
                    && !missing_house
                    && !self.top_pc_mismatch(p, &best_country, true)
                    && !self.top_pc_mismatch(p, &merged, true)
                {
                    return (merged, pass1_asked, true);
                }
            }
            // Pass 2: retain all shards with `exact_done == true` (exact matches, `SplitMode::Exact`, `kind_best`,
            // and guessed shards) and run `search_memo_pass2` ONLY on shards that fell out of Phase A (or full
            // `search_memo` on any shard skipped by an early break above).
            let mut hits: Vec<Hit> = world_hits.unwrap_or_default();
            hits.extend(done_hits);
            let mut any_full = done_any_full;
            for (pos, &i) in shards.iter().enumerate() {
                if (Some(i) == self.world && world_done) || done_shards.contains(&i) {
                    continue;
                }
                let (h, f) = if pass1_asked.contains(&i) {
                    search::search_memo_pass2(&self.shards[i], i as u16, p, Some(&self.memo))
                } else {
                    self.asked[i].fetch_add(1, Relaxed);
                    let exact = pos >= exact_from && Some(i) != self.world;
                    search::search_memo(&self.shards[i], i as u16, if exact { &plain } else { p }, Some(&self.memo))
                };
                any_full |= f && !h.is_empty();
                hits.extend(h);
            }
            if let (Some(lon), Some(lat)) = (p.lon, p.lat) {
                push_back_far(&self.shards, p, lon, lat, &mut hits);
            }
            return (self.merge(p, hits), shards.to_vec(), any_full);
        }

        let mut hits: Vec<Hit> = world_hits.unwrap_or_default();
        let mut any_full = false;
        // (shards chosen for knowing the words as typed are asked for the words as typed)
        for (pos, &i) in shards.iter().enumerate() {
            if Some(i) == self.world && world_done {
                continue;
            }
            let exact = pos >= exact_from && Some(i) != self.world;
            self.asked[i].fetch_add(1, Relaxed);
            let (h, f) = search::search_memo(&self.shards[i], i as u16, if exact { &plain } else { p }, Some(&self.memo));
            any_full |= f && !h.is_empty();
            hits.extend(h);
        }
        // (a server with one shard and a map's view: far answers after near ones, as with many shards)
        if let (Some(lon), Some(lat)) = (p.lon, p.lat) {
            push_back_far(&self.shards, p, lon, lat, &mut hits);
        }
        (self.merge(p, hits), shards.to_vec(), any_full)
    }

    /// The answers of several shards in one list, best first, each place once.
    fn merge(&self, p: &Query, mut hits: Vec<Hit>) -> Vec<Hit> {
        let t = std::time::Instant::now();
        // Prefer country-shard copies over `world.idx` on equal scores: `world.idx` strips street and
        // house-number fields to stay compact, whereas the country shard carries the full address (#39).
        let is_world = |h: &Hit| self.world == Some(h.shard as usize);
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| is_world(a).cmp(&is_world(b))));
        struct SeenHit {
            osm_type: u8,
            osm_id: u64,
            shard: u16,
            name: u32,
            lon: f64,
            lat: f64,
            town: u32,
            kind: u8,
            out_idx: usize,
        }
        struct SeenNum {
            shard: u16,
            name: u32,
            num: String,
            lon: f64,
            lat: f64,
        }
        // an entry of the world shard is also in its country's shard: once
        let mut out: Vec<Hit> = Vec::with_capacity(p.limit);
        let mut world_in_out = 0usize;
        // Names are compared by string ID within a shard (each string is stored once) and as text only between
        // shards, and only when the points are near and share the same feature kind (so a street never suppresses
        // a nearby same-named locality).
        let mut seen: Vec<SeenHit> = Vec::new();
        // Same address from two sources, or from two pieces of one street, once.
        let mut seen_num: Vec<SeenNum> = Vec::new();
        let (mut a, mut b) = (String::new(), String::new());
        for h in hits {
            if out.len() >= p.limit {
                if world_in_out == 0 {
                    break;
                }
                if h.is_street_house() || is_world(&h) {
                    continue;
                }
            }
            let s = &self.shards[h.shard as usize];
            let unit = s.unit();
            let (hlon, hlat) = (h.x as f64 / unit, h.y as f64 / unit);
            let e = s.ent(h.ent);
            if h.is_street_house() {
                let n = if h.num != NONE { s.num(&e, h.num).map(|n| n.0).unwrap_or_default() } else { h.interp.to_string() };
                let near = |k: &SeenNum| search::metres(k.lon, k.lat, hlon, hlat) < 150.0;
                let same_house = |k: &SeenNum| {
                    if k.num != n || !near(k) {
                        return false;
                    }
                    if k.shard == h.shard && k.name == e.name {
                        return true;
                    }
                    // (a register writes "VIA ROMA", the map "Via Roma")
                    let ks = &self.shards[k.shard as usize];
                    ks.strs().get(k.name, &mut a).to_lowercase() == s.strs().get(e.name, &mut b).to_lowercase()
                };
                if seen_num.iter().any(same_house) {
                    continue;
                }
                seen_num.push(SeenNum { shard: h.shard, name: e.name, num: n, lon: hlon, lat: hlat });
            }
            // (a street's town)
            let town = if e.kind == 1 && e.adm != NONE { s.adm(e.adm).city } else { NONE };
            let same = |k: &SeenHit, a: &mut String, b: &mut String| {
                if e.osm_id != 0 && k.osm_type == e.osm_type && k.osm_id == e.osm_id && !h.is_street_house() {
                    return true;
                }
                if h.is_street_house() {
                    return false;
                }
                // one street, one answer: the pieces of a street with the same name in the same town, however far
                // apart (the best piece first)
                if e.kind == 1 && k.shard == h.shard && k.name == e.name && k.town != NONE && k.town == town {
                    return true;
                }
                if k.kind != e.kind {
                    return false;
                }
                if search::metres(k.lon, k.lat, hlon, hlat) >= 400.0 {
                    return false;
                }
                if k.shard == h.shard {
                    return k.name == e.name;
                }
                self.shards[k.shard as usize].strs().get(k.name, a) == s.strs().get(e.name, b)
            };
            if let Some(pos) = seen.iter().position(|k| same(k, &mut a, &mut b)) {
                let oi = seen[pos].out_idx;
                let exact_osm = e.osm_id != 0 && seen[pos].osm_type == e.osm_type && seen[pos].osm_id == e.osm_id;
                // Upgrade a `world.idx` hit in place when its country-shard copy arrives with a slightly lower
                // score (e.g. language rules differing between `world.idx` and the country shard), preserving the
                // winning rank score while restoring full street / housenumber properties (#39).
                if is_world(&out[oi]) && !is_world(&h) && !h.is_street_house() && (exact_osm || out[oi].score - h.score <= 0.25) {
                    out[oi] = Hit { score: out[oi].score, ..h };
                    seen[pos] = SeenHit {
                        osm_type: e.osm_type,
                        osm_id: e.osm_id,
                        shard: h.shard,
                        name: e.name,
                        lon: hlon,
                        lat: hlat,
                        town,
                        kind: e.kind,
                        out_idx: oi,
                    };
                    world_in_out -= 1;
                }
                continue;
            }
            if out.len() >= p.limit {
                continue;
            }
            let out_idx = out.len();
            if !h.is_street_house() {
                if is_world(&h) {
                    world_in_out += 1;
                }
                seen.push(SeenHit {
                    osm_type: e.osm_type,
                    osm_id: e.osm_id,
                    shard: h.shard,
                    name: e.name,
                    lon: hlon,
                    lat: hlat,
                    town,
                    kind: e.kind,
                    out_idx,
                });
            }
            out.push(h);
            if out.len() >= p.limit && world_in_out == 0 {
                break;
            }
        }
        // world hits whose country shard was not asked
        if world_in_out > 0 {
            for h in out.iter_mut().filter(|h| is_world(h)) {
                *h = self.country_copy(*h);
            }
        }
        stage::add(Stage::Merge, t);
        out
    }

    /// The same OSM object from its country shard's grid cell at a world hit's point, keeping the hit's score.
    fn country_copy(&self, h: Hit) -> Hit {
        let g = &self.shards[h.shard as usize];
        let e = g.ent(h.ent);
        // Only POIs/landmarks (`kind == 2`) had street/housenumber stripped in `world.idx`;
        // skip places (`kind == 0`) so city hits do not fault in foreign country grid cells.
        if h.num != NONE || e.kind != 2 || e.osm_id == 0 || e.adm == NONE {
            return h;
        }
        let Some(cc) = g.str(g.adm(e.adm).cc) else { return h };
        let g_unit = g.unit();
        let (lon, lat) = (e.x as f64 / g_unit, e.y as f64 / g_unit);
        for (k, s) in self.shards.iter().enumerate() {
            if Some(k) == self.world || s.meta.cc != cc || !s.covers(lon, lat) {
                continue;
            }
            let mut cur = (usize::MAX, 0usize, 0usize);
            let (s_unit, s_cell) = (s.unit(), s.cell_units());
            let (sx, sy) = ((lon * s_unit).round() as i32, (lat * s_unit).round() as i32);
            let (scx, scy) = (crate::format::wrap_grid_x(sx.div_euclid(s_cell)), sy.div_euclid(s_cell));
            let mut probe_cell = |cx: i32, cy: i32| -> Option<(u32, i32, i32)> {
                let mut hit = None;
                s.cell(cx, cy, |id| {
                    if hit.is_none() {
                        // (v4: check kind from the hot row before decoding the cold record for the OSM id)
                        let mut c = s.ent_cursor(id, &mut cur);
                        if c.kind != 2 {
                            return;
                        }
                        s.ent_cold(&mut c);
                        if c.osm_id == e.osm_id && c.osm_type == e.osm_type {
                            hit = Some((id, c.x, c.y));
                        }
                    }
                });
                hit
            };
            let mut found = probe_cell(scx, scy);
            // When mixing legacy `1e5` and new `1e7` shards, a POI within ~0.5 m of a `0.01°` grid line can round
            // onto the adjacent cell across scales: derive the bordering-cell direction from the same rounded
            // integer remainders (`sx`, `sy`) used for `(scx, scy)` so IEEE-754 boundary drift never picks the wrong side.
            if found.is_none() && g.coord_scale() != s.coord_scale() {
                let (rx, ry) = (sx.rem_euclid(s_cell), sy.rem_euclid(s_cell));
                let margin = (s_cell / 100).max(1);
                let dx = if rx < margin {
                    -1
                } else if rx >= s_cell - margin {
                    1
                } else {
                    0
                };
                let dy = if ry < margin {
                    -1
                } else if ry >= s_cell - margin {
                    1
                } else {
                    0
                };
                if dx != 0 {
                    found = probe_cell(crate::format::wrap_grid_x(scx + dx), scy);
                }
                if found.is_none() && dy != 0 {
                    found = probe_cell(scx, scy + dy);
                }
                if found.is_none() && dx != 0 && dy != 0 {
                    found = probe_cell(crate::format::wrap_grid_x(scx + dx), scy + dy);
                }
            }
            if let Some((ent, x, y)) = found {
                return Hit { shard: k as u16, ent, num: NONE, interp: 0, score: h.score, x, y };
            }
        }
        h
    }

    /// What is at a point: the nearest house numbers, streets, places and objects, nearest first.
    /// Uses stored simplified street polylines when present so long streets match anywhere along their length.
    pub fn reverse(&self, lon: f64, lat: f64, limit: usize, radius_km: f64) -> Vec<Hit> {
        self.reverse_filtered(lon, lat, limit, radius_km, None)
    }

    /// Reverse lookup with an optional Photon `Filter` applied inside the spatial search, so excluded layers
    /// (such as house numbers when `layer=street` is requested) never crowd out matching hits or waste work.
    pub fn reverse_filtered(&self, lon: f64, lat: f64, limit: usize, radius_km: f64, filter: Option<&Filter>) -> Vec<Hit> {
        // A street polyline runs along the full road corridor, so a tap near a house or POI beside the road often
        // lands slightly closer to the street centreline than to the building point. A small rank offset keeps
        // houses and objects right at the point ahead of their road while empty road taps still find the street.
        const STREET_BIAS_M: f64 = 20.0;
        // Several entries can be at one point (points are stored to about a metre). A house that is also listed under
        // the name of its town ("Doubravčice 136" for "Slunečná 136, Doubravčice") comes after its street address,
        // and the centre of a postcode after what stands there.
        const TOWN_NAME_M: f64 = 1.5;
        const POSTCODE_BIAS_M: f64 = 2.0;
        const MAX_REVERSE_VISITED: usize = 25_000;
        let f = filter.filter(|f| !f.is_empty());
        let allow_houses = f.is_none_or(Filter::allows_house_number);
        let addr_mode = f.is_some_and(Filter::has_address_layer);
        let house_layer_only = f.is_some_and(|flt| !flt.layers.is_empty() && flt.layers.iter().all(|l| l == "house"));
        let has_tag_filter = f.is_some_and(|f| !f.include.is_empty() || !f.exclude.is_empty());
        // Precompute per-layer acceptance once so inner grid cells never compare layer strings.
        let allow_atype = match f.filter(|f| !f.layers.is_empty()) {
            None => [true; 9],
            Some(f) => {
                let mut at = [false; 9];
                for (idx, name) in ATYPE.iter().enumerate() {
                    at[idx] = f.layers.iter().any(|l| l == name);
                }
                at
            }
        };
        let max_d = radius_km * 1000.0;
        let max_d_sq = max_d * max_d;
        let cos_lat = lat.to_radians().cos().max(0.05);
        let kx = 111_320.0 * cos_lat;
        let ky = 110_540.0;
        let wrap_dlon = |mut d: f64| -> f64 {
            if d > 180.0 {
                d -= 360.0;
            } else if d < -180.0 {
                d += 360.0;
            }
            d
        };
        let dist_sq = |px: f64, py: f64| -> f64 {
            let dx = wrap_dlon(px - lon) * kx;
            let dy = (py - lat) * ky;
            dx * dx + dy * dy
        };
        let seg_dist_sq = |ax: f64, ay: f64, bx: f64, by: f64, unit: f64| -> (f64, i32, i32) {
            let d_ax = wrap_dlon(ax - lon);
            let d_bx = d_ax + wrap_dlon(bx - ax);
            let (dx, dy) = ((d_bx - d_ax) * kx, (by - ay) * ky);
            let len_sq = dx * dx + dy * dy;
            let t = if len_sq == 0.0 { 0.0 } else { ((-d_ax * kx * dx + (lat - ay) * ky * dy) / len_sq).clamp(0.0, 1.0) };
            let rel_cx = d_ax + t * (d_bx - d_ax);
            let mut cx_lon = lon + rel_cx;
            if cx_lon > 180.0 {
                cx_lon -= 360.0;
            } else if cx_lon < -180.0 {
                cx_lon += 360.0;
            }
            let cy_lat = ay + t * (by - ay);
            let ex = -rel_cx * kx;
            let ey = (lat - cy_lat) * ky;
            (ex * ex + ey * ey, (cx_lon * unit).round() as i32, (cy_lat * unit).round() as i32)
        };
        let rings_x = ((radius_km / (1.113 * cos_lat)).ceil() as i32).clamp(0, 48);
        let rings_y = ((radius_km / 1.105).ceil() as i32).clamp(0, 48);
        let rings = rings_x.max(rings_y);
        // Match the actual reverse grid reach in both axes (never > 0.5° so no 1° cover cell is skipped)
        // and probe both sides when a sample falls directly on the ±180° antimeridian seam.
        let cover_step_lon = ((rings_x as f64 + 1.0) * 0.01).clamp(0.1, 0.5);
        let cover_step_lat = ((rings_y as f64 + 1.0) * 0.01).clamp(0.1, 0.5);
        REV_SCRATCH.with(|cell| {
            let sc = &mut *cell.borrow_mut();
            if sc.found.capacity() > 16_384 {
                sc.found = Vec::with_capacity(256);
            } else {
                sc.found.clear();
            }
            if sc.seen.capacity() > 65_536 {
                sc.seen = FxSet::with_capacity_and_hasher(1024, Default::default());
            } else {
                sc.seen.clear();
            }
            let found = &mut sc.found;
            let seen_ent = &mut sc.seen;
            let pts = &mut sc.pts;
            let class_ok = &mut sc.class_ok;
            let kbuf = &mut sc.kbuf;
            let vbuf = &mut sc.vbuf;
            let ccbuf = &mut sc.ccbuf;
            'shards: for (i, s) in self.shards.iter().enumerate() {
                if (Some(i) == self.world && self.shards.len() > 1)
                    || !(-1..=1).any(|dx| {
                        let p_lon = lon + dx as f64 * cover_step_lon;
                        let on_seam = (p_lon.abs() - 180.0).abs() <= 1e-9;
                        (-1..=1).any(|dy| {
                            let p_lat = (lat + dy as f64 * cover_step_lat).clamp(-90.0, 90.0);
                            s.covers(p_lon, p_lat) || (on_seam && s.covers(-p_lon, p_lat))
                        })
                    })
                {
                    continue;
                }
                if let Some(flt) = f.filter(|f| f.country.is_some()) {
                    if !s.meta.cc.is_empty() && !flt.matches_country(&s.meta.cc) {
                        continue;
                    }
                }
                // Lazy per-class cache (0=unknown, 1=rejected, 2=accepted) reused via thread-local scratch.
                if has_tag_filter {
                    class_ok.clear();
                    class_ok.resize(s.n_classes(), 0);
                }
                let unit = s.unit();
                let cell = s.cell_units();
                let (cx, cy) = (
                    crate::format::wrap_grid_x(((lon * unit).round() as i32).div_euclid(cell)),
                    ((lat * unit).round() as i32).div_euclid(cell),
                );
                let strs = s.strs();
                let hot = s.hot_view();
                let grid = s.grid_view();
                let geom = s.geom_view();
                s.begin_prefetch();
                let mut pf_budget = 16usize;
                for r in 0..=rings {
                    if r <= 4 && pf_budget > 0 {
                        s.prefetch_grid_ring(cx, cy, r, rings_x, rings_y, &mut pf_budget);
                    }
                    for dx in -r..=r {
                        if dx.abs() > rings_x {
                            continue;
                        }
                        for dy in -r..=r {
                            if dy.abs() > rings_y || (dx.abs() != r && dy.abs() != r) {
                                continue;
                            }
                            if seen_ent.len() >= MAX_REVERSE_VISITED {
                                break 'shards;
                            }
                            let mut ent_cur = (usize::MAX, 0usize, 0usize);
                            grid.cell(crate::format::wrap_grid_x(cx + dx), cy + dy, |id| {
                                if seen_ent.len() >= MAX_REVERSE_VISITED {
                                    return;
                                }
                                if !seen_ent.insert((i as u16, id)) {
                                    return;
                                }
                                let mut e = match &hot {
                                    Some(h) => h.ent_hot(id, None).0,
                                    None => s.ent_cursor(id, &mut ent_cur),
                                };
                                let mut entry_ok = allow_atype[ent_atype(&e)];
                                let mut cc_ok: Option<bool> = None;
                                if let Some(flt) = f.filter(|f| f.country.is_some()) {
                                    if entry_ok || (allow_houses && e.nnum > 0) {
                                        let cc = if e.adm != NONE {
                                            let cid = s.adm(e.adm).cc;
                                            if cid != NONE {
                                                strs.get(cid, ccbuf)
                                            } else {
                                                ""
                                            }
                                        } else {
                                            s.meta.cc.as_str()
                                        };
                                        let ok = flt.matches_country(cc);
                                        cc_ok = Some(ok);
                                        if !ok {
                                            entry_ok = false;
                                        }
                                    }
                                }
                                if entry_ok && has_tag_filter {
                                    let cid = e.class as usize;
                                    let mut cached = class_ok.get(cid).copied().unwrap_or(0);
                                    if cached == 0 {
                                        if let Some(flt) = f {
                                            let class = s.class(e.class);
                                            let k = strs.get(class.key, kbuf);
                                            let v = strs.get(class.value, vbuf);
                                            let is = |p: &(Option<String>, Option<String>)| {
                                                p.0.as_deref().is_none_or(|x| x == k) && p.1.as_deref().is_none_or(|x| x == v)
                                            };
                                            let ok = (flt.include.is_empty() || flt.include.iter().any(is)) && !flt.exclude.iter().any(is);
                                            cached = if ok { 2 } else { 1 };
                                            if let Some(slot) = class_ok.get_mut(cid) {
                                                *slot = cached;
                                            }
                                        }
                                    }
                                    entry_ok = cached == 2;
                                }
                                let want_nums = allow_houses && e.nnum > 0 && cc_ok.unwrap_or(true);
                                if !entry_ok && !want_nums {
                                    return;
                                }
                                let mut m_sq = f64::INFINITY;
                                let (mut hx, mut hy) = (e.x, e.y);
                                if entry_ok || !addr_mode {
                                    m_sq = dist_sq(e.lon(unit), e.lat(unit));
                                    if e.kind == 1 {
                                        geom.geom(id, e.x, e.y, pts, |line| {
                                            for seg in line.windows(2) {
                                                let (d_sq, sx, sy) = seg_dist_sq(
                                                    seg[0].0 as f64 / unit,
                                                    seg[0].1 as f64 / unit,
                                                    seg[1].0 as f64 / unit,
                                                    seg[1].1 as f64 / unit,
                                                    unit,
                                                );
                                                if d_sq < m_sq {
                                                    (m_sq, hx, hy) = (d_sq, sx, sy);
                                                }
                                            }
                                        });
                                    }
                                }
                                if entry_ok && m_sq <= max_d_sq {
                                    let m = m_sq.sqrt();
                                    let e_class = e.class;
                                    let mut is_postcode = || e_class != NONE && strs.get(s.class(e_class).value, vbuf) == "postcode";
                                    const HOUSELESS_POI_BIAS_M: f64 = 25.0;
                                    // On v4 shards `ent_hot` leaves `e.hnr == NONE` until `ent_cold` is decoded;
                                    // check the `F_ADDR` flag first so houseless POIs stay zero-I/O and addressed
                                    // POIs decode `e.hnr` accurately without triggering the bias.
                                    let is_houseless_poi = house_layer_only
                                        && e.kind == 2
                                        && (!e.has_addr() || {
                                            if !e.is_cold_loaded() {
                                                s.ent_cold(&mut e);
                                            }
                                            e.hnr == NONE
                                        });
                                    let rank = m + if e.kind == 1 {
                                        STREET_BIAS_M
                                    } else if is_postcode() {
                                        POSTCODE_BIAS_M
                                    } else if is_houseless_poi {
                                        HOUSELESS_POI_BIAS_M
                                    } else {
                                        0.0
                                    };
                                    found.push((rank, m, Hit { shard: i as u16, ent: id, num: NONE, interp: 0, score: 0.0, x: hx, y: hy }));
                                }
                                // (a house can be kilometres from the street's point: the grid lists the street at each of
                                // its houses.) `layer=address` collects every house number within `radius` regardless of
                                // the per-street cap, while default / `layer=house` keeps up to `limit.clamp(1, 5)`
                                // nearest houses
                                if want_nums {
                                    if addr_mode {
                                        s.num_coords(&e, |k, nx, ny| {
                                            let d_sq = dist_sq(nx as f64 / unit, ny as f64 / unit);
                                            if d_sq <= max_d_sq {
                                                let d = d_sq.sqrt();
                                                found.push((
                                                    d,
                                                    d,
                                                    Hit { shard: i as u16, ent: id, num: k, interp: 0, score: 0.0, x: nx, y: ny },
                                                ));
                                            }
                                        });
                                    } else {
                                        // Keep up to 8 candidates per street when `limit < 5` so co-located
                                        // tie-breaking is consistent for `limit = 1..=4`; preserve the documented
                                        // 5-per-street cap for `limit >= 5` (`layer=house`).
                                        let keep = if limit < 5 { 8 } else { 5 };
                                        let mut top = [(f64::INFINITY, 0u32, 0i32, 0i32); 8];
                                        let mut ntop = 0usize;
                                        s.num_coords(&e, |k, nx, ny| {
                                            let d_sq = dist_sq(nx as f64 / unit, ny as f64 / unit);
                                            if d_sq <= max_d_sq && (ntop < keep || d_sq < top[ntop - 1].0) {
                                                let mut pos = ntop.min(keep - 1);
                                                if ntop < keep {
                                                    ntop += 1;
                                                }
                                                while pos > 0 && d_sq < top[pos - 1].0 {
                                                    top[pos] = top[pos - 1];
                                                    pos -= 1;
                                                }
                                                top[pos] = (d_sq, k, nx, ny);
                                            }
                                        });
                                        for &(d_sq, k, x, y) in &top[..ntop] {
                                            let d = d_sq.sqrt();
                                            found.push((d, d, Hit { shard: i as u16, ent: id, num: k, interp: 0, score: 0.0, x, y }));
                                        }
                                    }
                                }
                            });
                        }
                    }
                    // Always finish at least ring r = 1 (all 8 neighboring cells) before early-stopping so a point near
                    // a cell border never misses a closer neighbor in the adjacent cell. When limit > 1, require extra
                    // margin so street-house deduplication cannot shrink the returned list below limit.
                    if r >= 1 {
                        let reach = (r as f64) * (1000.0 * cos_lat).min(1000.0);
                        let stop_at = if limit > 1 { limit.saturating_mul(2).max(limit + 4) } else { limit };
                        if found.iter().filter(|f| f.0 <= reach).count() >= stop_at {
                            break;
                        }
                    }
                }
            }
            let cmp_rev = |a: &(f64, f64, Hit), b: &(f64, f64, Hit)| {
                a.0.total_cmp(&b.0)
                    .then_with(|| a.2.shard.cmp(&b.2.shard))
                    .then_with(|| a.2.ent.cmp(&b.2.ent))
                    .then_with(|| a.2.num.cmp(&b.2.num))
            };
            // (some more than asked for: one house can have several places, and several entries can be at one point)
            let want = limit.saturating_mul(4).saturating_add(16);
            if limit > 0 && found.len() > want.saturating_mul(3) {
                found.select_nth_unstable_by(want, cmp_rev);
                found.truncate(want);
                found.sort_unstable_by(cmp_rev);
            } else {
                found.sort_by(|a, b| a.0.total_cmp(&b.0));
                found.truncate(want);
            }
            // the houses among them: number, and whether the street has the name of the town
            let mut named: Vec<(usize, String, bool)> = Vec::new();
            for (n, f) in found.iter().enumerate().filter(|(_, f)| f.2.is_street_house()) {
                let s = &self.shards[f.2.shard as usize];
                let e = s.ent(f.2.ent);
                let Some(num) = s.num(&e, f.2.num) else { continue };
                let is_town = e.kind == 1 && e.name != NONE && e.adm != NONE && {
                    let a = s.adm(e.adm);
                    e.name == a.city || e.name == a.district || e.name == a.locality
                };
                named.push((n, num.0, is_town));
            }
            for (n, num, _) in named.iter().filter(|h| h.2) {
                let at = found[*n].0;
                let (shard_n, xn, yn) = (found[*n].2.shard, found[*n].2.x, found[*n].2.y);
                let orient_cc = search::has_orientation_numbers(&self.shards[shard_n as usize].meta.cc);
                // Also match CZ/SK orientation numbers (`2810/58`) against bare town-part conscription numbers (`2810`)
                // at the exact same building (same shard + coordinate distance <= `TOWN_NAME_M`) so full street
                // addresses win over bare town-part duplicates without demoting unrelated buildings across the street.
                let street = |h: &&(usize, String, bool)| {
                    if h.2 {
                        return false;
                    }
                    let fh = &found[h.0];
                    if (fh.0 - at).abs() > TOWN_NAME_M {
                        return false;
                    }
                    if h.1 == *num {
                        return true;
                    }
                    let un = self.shards[shard_n as usize].unit();
                    orient_cc
                        && fh.2.shard == shard_n
                        && h.1.strip_prefix(num.as_str()).is_some_and(|r| r.starts_with('/'))
                        && search::metres(xn as f64 / un, yn as f64 / un, fh.2.x as f64 / un, fh.2.y as f64 / un) <= TOWN_NAME_M
                };
                if let Some(d) = named.iter().filter(street).map(|h| found[h.0].0).reduce(f64::max) {
                    found[*n].0 = at.max(d + 0.001);
                }
            }
            // Issue #90: a named POI with address tags is indexed both as a `Kind::Poi` entry and as a street-house
            // carrying the exact same OSM object and coordinates. At equal distance, rank the named POI ahead of its
            // own unnamed street-house copy when the POI itself carries `hnr` so `/reverse?limit=1` keeps both the
            // feature name and the house number.
            let mut named_pois: Vec<(u16, u8, u64, i32, i32, f64)> = Vec::new();
            for f in found.iter().filter(|f| !f.2.is_street_house()) {
                let s = &self.shards[f.2.shard as usize];
                let e = s.ent(f.2.ent);
                if e.kind == 2 && e.name != NONE && e.hnr != NONE && e.osm_id != 0 {
                    named_pois.push((f.2.shard, e.osm_type, e.osm_id, f.2.x, f.2.y, f.0));
                }
            }
            if !named_pois.is_empty() {
                for f in found.iter_mut().filter(|f| f.2.is_street_house()) {
                    let s = &self.shards[f.2.shard as usize];
                    let e = s.ent(f.2.ent);
                    if let Some((ot, oid)) = s.num_osm_ent(&e, f.2.num) {
                        if let Some(poi_rank) = named_pois
                            .iter()
                            .filter(|p| p.0 == f.2.shard && p.1 == ot && p.2 == oid && p.3 == f.2.x && p.4 == f.2.y)
                            .map(|p| p.5)
                            .reduce(f64::max)
                        {
                            f.0 = f.0.max(poi_rank + 0.0005);
                        }
                    }
                }
            }
            // Co-located address tie-breaking (within <= 0.02 m radial and <= 0.5 m inter-point distance):
            // prefer primary building numbers ("50-6", "10號", "20/27", "116/109") over floor/unit strings (Korean
            // `층`/`호`, leading `(`), non-digit-leading strings, leading-zero parcel codes ("06-01"), and Taiwan
            // sub-units ("10之25號"), and prefer slash-qualified full numbers ("116/109", "539/41") over bare
            // conscription prefixes ("116", "539") across both street-house hits and addressed named POIs.
            // Snapshot sorted radial distances so the window scan is O(N) and order-independent.
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            let number_rank = |t: &str| -> u8 {
                let b = t.as_bytes();
                if b.is_empty() {
                    return 4;
                }
                if b[0] == b'(' || t.contains('층') || t.contains('호') {
                    return 3;
                }
                if !b[0].is_ascii_digit() {
                    return 2;
                }
                if (b.len() >= 2 && b[0] == b'0' && b[1].is_ascii_digit()) || t.contains('之') {
                    return 1;
                }
                0
            };
            let hnr_of = |h: &Hit| -> String {
                let s = &self.shards[h.shard as usize];
                let e = s.ent(h.ent);
                if h.is_street_house() {
                    s.num(&e, h.num).map(|n| n.0).unwrap_or_default()
                } else if e.kind == 2 && e.hnr != NONE {
                    s.str(e.hnr).unwrap_or_default()
                } else {
                    String::new()
                }
            };
            // Only decode house numbers for entries that actually have a radial neighbour within 0.02 m.
            let orig_d: Vec<f64> = found.iter().map(|f| f.0).collect();
            let has_close_pair = orig_d.windows(2).any(|w| w[1] - w[0] <= 0.02);
            if has_close_pair {
                let hnr_meta: Vec<(u8, String, f64, f64)> = found
                    .iter()
                    .enumerate()
                    .map(|(idx, f)| {
                        let close_left = idx > 0 && orig_d[idx] - orig_d[idx - 1] <= 0.02;
                        let close_right = idx + 1 < orig_d.len() && orig_d[idx + 1] - orig_d[idx] <= 0.02;
                        if !close_left && !close_right {
                            return (4, String::new(), 0.0, 0.0);
                        }
                        let hn = hnr_of(&f.2);
                        let r = number_rank(&hn);
                        let u = self.shards[f.2.shard as usize].unit();
                        (r, hn, f.2.x as f64 / u, f.2.y as f64 / u)
                    })
                    .collect();
                let mut adj = orig_d.clone();
                let mut lo = 0usize;
                for idx in 0..found.len() {
                    while lo < idx && orig_d[idx] - orig_d[lo] > 0.02 {
                        lo += 1;
                    }
                    let (ri, ref hi, lon_i, lat_i) = hnr_meta[idx];
                    if hi.is_empty() {
                        continue;
                    }
                    let mut j = lo;
                    while j < found.len() && orig_d[j] - orig_d[idx] <= 0.02 {
                        if j != idx {
                            let (rj, ref hj, lon_j, lat_j) = hnr_meta[j];
                            if !hj.is_empty() && search::metres(lon_i, lat_i, lon_j, lat_j) <= 0.5 {
                                if rj < ri {
                                    adj[idx] = adj[idx].max(orig_d[j] + 0.002 * (ri - rj) as f64);
                                } else if rj == ri
                                    && ri == 0
                                    && hj.len() > hi.len()
                                    && hj.strip_prefix(hi.as_str()).is_some_and(|rest| rest.starts_with('/'))
                                {
                                    adj[idx] = adj[idx].max(orig_d[j] + 0.001);
                                }
                            }
                        }
                        j += 1;
                    }
                }
                for (f, d) in found.iter_mut().zip(adj) {
                    f.0 = d;
                }
                found.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            let mut out: Vec<Hit> = Vec::with_capacity(found.len().min(limit));
            // the houses in `out`: number, street, OpenStreetMap object
            let mut houses: Vec<HouseSeen> = Vec::new();
            for &(_, m, mut h) in found.iter() {
                if out.len() >= limit {
                    break;
                }
                h.score = m as f32;
                if limit > 1 && h.is_street_house() {
                    let s = &self.shards[h.shard as usize];
                    let unit = s.unit();
                    let (hlon, hlat) = (h.x as f64 / unit, h.y as f64 / unit);
                    let e = s.ent(h.ent);
                    let num = s.num(&e, h.num).map(|n| n.0).unwrap_or_default();
                    let osm = s.num_osm_ent(&e, h.num);
                    let same = |k: &HouseSeen| {
                        k.shard == h.shard
                            && k.num == num
                            && ((k.osm.is_some() && k.osm == osm) || k.name == e.name && search::metres(k.lon, k.lat, hlon, hlat) < 100.0)
                    };
                    if houses.iter().any(same) {
                        continue;
                    }
                    houses.push(HouseSeen { shard: h.shard, name: e.name, num, osm, lon: hlon, lat: hlat });
                }
                out.push(h);
            }
            out
        })
    }

    /// Photon's answer: a GeoJSON FeatureCollection with Photon's properties. Written straight into one string
    /// in fixed alphabetical key order (zero per-property heap allocations, byte-identical to `photon_json_tree`).
    pub fn photon_json(&self, hits: &[Hit], lang: &str) -> String {
        self.photon_json_inner(hits, lang, None, None)
    }

    /// Like `photon_json`, plus a `debug` diagnostic object inside each feature's `properties` (`&debug=1`, #43).
    pub fn photon_json_debug(&self, hits: &[Hit], lang: &str, p: &Query) -> String {
        self.photon_json_inner(hits, lang, Some(p), None)
    }

    /// Like `photon_json`, plus a compact `match` quality object inside each feature's `properties` (`&match=1`).
    pub fn photon_json_match(&self, hits: &[Hit], lang: &str, p: &Query, debug: bool) -> String {
        self.photon_json_inner(hits, lang, debug.then_some(p), Some(p))
    }

    /// Formats hits as Nominatim-compatible JSONv2 (array for `/search`, single object or error for `/reverse`).
    pub fn nominatim_json(&self, hits: &[Hit], lang: &str, addressdetails: bool, single_object: bool) -> String {
        if single_object && hits.is_empty() {
            return r#"{"error":"Unable to geocode"}"#.to_string();
        }
        let mut out = String::with_capacity(256 + hits.len() * 480);
        if !single_object {
            out.push('[');
        }
        let mut buf = String::with_capacity(64);
        let iter_len = if single_object { hits.len().min(1) } else { hits.len() };
        for (n, h) in hits[..iter_len].iter().enumerate() {
            let s = &self.shards[h.shard as usize];
            let e = s.ent(h.ent);
            let strs = s.strs();
            let lang = if matches!(lang, "default" | "local") { "" } else { lang };
            let name_id = match lang {
                "" => e.name,
                "en" if e.name_en != NONE => e.name_en,
                "en" => e.name,
                other => s.lang_name(h.ent, other).unwrap_or(e.name),
            };
            let class = s.class(e.class);
            let adm = (e.adm != NONE).then(|| s.adm(e.adm));
            let is_house = h.is_street_house();
            let hit_osm = if h.num != NONE {
                s.num_osm_ent(&e, h.num)
            } else if h.interp != 0 {
                None
            } else if e.osm_id > 0 {
                Some((e.osm_type, e.osm_id))
            } else {
                None
            };
            let place_id: u64 = hit_osm
                .map(|(_, oid)| oid)
                .filter(|&id| id > 0)
                .unwrap_or_else(|| ((h.shard as u64) << 40) | ((h.ent as u64) << 12) | ((h.num.min(4095)) as u64) | 1);
            let unit = s.unit();
            let lon = h.x as f64 / unit;
            let lat = h.y as f64 / unit;
            let category = if is_house {
                "place".to_string()
            } else if class.key != NONE {
                strs.get(class.key, &mut buf).to_string()
            } else {
                "place".to_string()
            };
            let osm_val = if is_house {
                "house".to_string()
            } else if class.value != NONE {
                strs.get(class.value, &mut buf).to_string()
            } else {
                ATYPE[ent_atype(&e)].to_string()
            };
            let addresstype = if is_house { "house" } else { ATYPE[ent_atype(&e)] };

            let hn_val = if h.num != NONE {
                s.num(&e, h.num).map(|(hn, _, _)| hn).unwrap_or_default()
            } else if h.interp != 0 {
                h.interp.to_string()
            } else if e.hnr != NONE {
                strs.get(e.hnr, &mut buf).to_string()
            } else {
                String::new()
            };
            let primary_name = if name_id != NONE { strs.get(name_id, &mut buf).to_string() } else { String::new() };
            let road = if is_house {
                primary_name.clone()
            } else if e.street != NONE {
                strs.get(e.street, &mut buf).to_string()
            } else if e.kind == 1 {
                primary_name.clone()
            } else {
                String::new()
            };
            let display_own_name = if is_house { String::new() } else { primary_name };
            let postcode = if e.postcode != NONE { strs.get(e.postcode, &mut buf).to_string() } else { String::new() };
            let (mut suburb, mut city, mut county, mut state, mut country, mut cc_lower) =
                (String::new(), String::new(), String::new(), String::new(), String::new(), String::new());
            if let Some(ref a) = adm {
                let d_id = s.adm_lang(e.adm, 1, lang).unwrap_or(a.district);
                if d_id != NONE {
                    suburb = strs.get(d_id, &mut buf).to_string();
                } else {
                    let l_id = s.adm_lang(e.adm, 4, lang).unwrap_or(a.locality);
                    if l_id != NONE {
                        suburb = strs.get(l_id, &mut buf).to_string();
                    }
                }
                let ci_id = s.adm_lang(e.adm, 0, lang).unwrap_or(a.city);
                if ci_id != NONE {
                    city = strs.get(ci_id, &mut buf).to_string();
                }
                let co_id = s.adm_lang(e.adm, 2, lang).unwrap_or(a.county);
                if co_id != NONE {
                    county = strs.get(co_id, &mut buf).to_string();
                }
                let st_id = s.adm_lang(e.adm, 3, lang).unwrap_or(a.state);
                if st_id != NONE {
                    state = strs.get(st_id, &mut buf).to_string();
                }
                if a.cc != NONE {
                    let cc = strs.get(a.cc, &mut buf).to_string();
                    if !cc.is_empty() {
                        if let Some(c) = s.meta.countries.get(&cc).and_then(|m| m.get(lang).or(m.get("name"))).filter(|c| !c.is_empty()) {
                            country = c.clone();
                        }
                        cc_lower = cc.to_ascii_lowercase();
                    }
                }
            }
            if cc_lower.is_empty() && !s.meta.cc.is_empty() && s.meta.cc != "world" {
                cc_lower = s.meta.cc.to_ascii_lowercase();
            }

            // Build Nominatim display_name
            let mut parts: Vec<String> = Vec::with_capacity(8);
            let mut push_part = |s: &str| {
                if !s.is_empty() && parts.last().is_none_or(|prev| !prev.eq_ignore_ascii_case(s)) {
                    parts.push(s.to_string());
                }
            };
            if !display_own_name.is_empty() && !display_own_name.eq_ignore_ascii_case(&road) {
                push_part(&display_own_name);
            }
            if !road.is_empty() && !hn_val.is_empty() {
                push_part(&format!("{hn_val}, {road}"));
            } else if !road.is_empty() {
                push_part(&road);
            } else if !hn_val.is_empty() {
                push_part(&hn_val);
            }
            push_part(&suburb);
            push_part(&city);
            push_part(&county);
            push_part(&state);
            push_part(&postcode);
            push_part(&country);
            let display_name = parts.join(", ");

            if n > 0 {
                out.push(',');
            }
            let _ = write!(&mut out, "{{\"place_id\":{place_id}");
            if let Some((ot, oid)) = hit_osm {
                let ot_str = match ot {
                    b'N' => "node",
                    b'W' => "way",
                    b'R' => "relation",
                    _ => "node",
                };
                out.push_str(",\"osm_type\":");
                push_str_json(&mut out, ot_str);
                let _ = write!(&mut out, ",\"osm_id\":{oid}");
            }
            let _ = write!(&mut out, ",\"lat\":\"{lat:.7}\",\"lon\":\"{lon:.7}\",\"category\":");
            push_str_json(&mut out, &category);
            out.push_str(",\"type\":");
            push_str_json(&mut out, &osm_val);
            let _ = write!(&mut out, ",\"importance\":{:.5},\"addresstype\":", e.imp as f64 / 255.0);
            push_str_json(&mut out, addresstype);
            out.push_str(",\"name\":");
            push_str_json(&mut out, if !display_own_name.is_empty() { &display_own_name } else { &road });
            out.push_str(",\"display_name\":");
            push_str_json(&mut out, &display_name);
            if let (Some(x), true) = (e.ext, !is_house) {
                // Photon extent is [west, north, east, south]; Nominatim boundingbox is [south, north, west, east] strings
                let (w, n_lat, e_lon, s_lat) = (x[0] as f64 / unit, x[1] as f64 / unit, x[2] as f64 / unit, x[3] as f64 / unit);
                let _ = write!(&mut out, ",\"boundingbox\":[\"{s_lat:.7}\",\"{n_lat:.7}\",\"{w:.7}\",\"{e_lon:.7}\"]");
            }
            if addressdetails {
                out.push_str(",\"address\":{");
                let mut afirst = true;
                let mut put_a = |k: &str, v: &str| {
                    if v.is_empty() {
                        return;
                    }
                    if !afirst {
                        out.push(',');
                    }
                    afirst = false;
                    out.push('"');
                    out.push_str(k);
                    out.push_str("\":");
                    push_str_json(&mut out, v);
                };
                put_a("house_number", &hn_val);
                put_a("road", &road);
                put_a("suburb", &suburb);
                put_a("city", &city);
                put_a("county", &county);
                put_a("state", &state);
                put_a("postcode", &postcode);
                put_a("country", &country);
                put_a("country_code", &cc_lower);
                out.push('}');
            }
            out.push('}');
        }
        if !single_object {
            out.push(']');
        }
        out
    }

    fn photon_json_inner(&self, hits: &[Hit], lang: &str, debug_q: Option<&Query>, match_q: Option<&Query>) -> String {
        let mut out = String::with_capacity(256 + hits.len() * 400);
        out.push_str("{\"features\":[");
        let mut buf = String::with_capacity(64);
        for (n, h) in hits.iter().enumerate() {
            let s = &self.shards[h.shard as usize];
            let e = s.ent(h.ent);
            let strs = s.strs();
            let lang = if matches!(lang, "default" | "local") { "" } else { lang };
            let name = match lang {
                "" => e.name,
                "en" if e.name_en != NONE => e.name_en,
                "en" => e.name,
                other => s.lang_name(h.ent, other).unwrap_or(e.name),
            };
            let class = s.class(e.class);
            let adm = (e.adm != NONE).then(|| s.adm(e.adm));
            if n > 0 {
                out.push(',');
            }
            let unit = s.unit();
            out.push_str("{\"geometry\":{\"coordinates\":[");
            push_f64(&mut out, h.x as f64 / unit);
            out.push(',');
            push_f64(&mut out, h.y as f64 / unit);
            out.push_str("],\"type\":\"Point\"},\"properties\":{");

            let mut first = true;
            let put_str = |out: &mut String, first: &mut bool, k: &str, v: &str| {
                if v.is_empty() {
                    return;
                }
                if !*first {
                    out.push(',');
                }
                *first = false;
                out.push('"');
                out.push_str(k);
                out.push_str("\":");
                push_str_json(out, v);
            };
            let put_id = |out: &mut String, first: &mut bool, k: &str, id: u32, buf: &mut String| {
                if id != NONE {
                    put_str(out, first, k, strs.get(id, buf));
                }
            };

            // 1. city
            if let Some(ref a) = adm {
                put_id(&mut out, &mut first, "city", s.adm_lang(e.adm, 0, lang).unwrap_or(a.city), &mut buf);
                // 2. country & 3. countrycode
                if a.cc != NONE {
                    let cc = strs.get(a.cc, &mut buf);
                    if !cc.is_empty() {
                        if let Some(c) = s.meta.countries.get(cc).and_then(|n| n.get(lang).or(n.get("name"))).filter(|c| !c.is_empty()) {
                            put_str(&mut out, &mut first, "country", c);
                        }
                        if cc.is_ascii() && cc.len() <= 16 {
                            let mut up = [0u8; 16];
                            for (dst, &src) in up.iter_mut().zip(cc.as_bytes()) {
                                *dst = src.to_ascii_uppercase();
                            }
                            let up_s = std::str::from_utf8(&up[..cc.len()]).unwrap_or("");
                            put_str(&mut out, &mut first, "countrycode", up_s);
                        } else {
                            let up = cc.to_uppercase();
                            put_str(&mut out, &mut first, "countrycode", &up);
                        }
                    }
                }
                // 4. county
                put_id(&mut out, &mut first, "county", s.adm_lang(e.adm, 2, lang).unwrap_or(a.county), &mut buf);
                // 5. district
                put_id(&mut out, &mut first, "district", s.adm_lang(e.adm, 1, lang).unwrap_or(a.district), &mut buf);
            }
            let is_house = h.is_street_house();
            // 6. extent
            if let (Some(x), true) = (e.ext, !is_house) {
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str("\"extent\":[");
                for (k, &c) in x.iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    push_f64(&mut out, c as f64 / unit);
                }
                out.push(']');
            }
            // 7. housenumber
            if h.num != NONE {
                if let Some((hn, _, _)) = s.num(&e, h.num) {
                    put_str(&mut out, &mut first, "housenumber", &hn);
                }
            } else if h.interp != 0 {
                buf.clear();
                let _ = write!(&mut buf, "{}", h.interp);
                put_str(&mut out, &mut first, "housenumber", &buf);
            } else {
                put_id(&mut out, &mut first, "housenumber", e.hnr, &mut buf);
            }
            // 7b. interpolated (only when house number was linearly interpolated)
            if h.interp != 0 {
                if !first {
                    out.push(',');
                }
                first = false;
                out.push_str("\"interpolated\":true");
            }
            // 8. locality
            if let Some(ref a) = adm {
                put_id(&mut out, &mut first, "locality", s.adm_lang(e.adm, 4, lang).unwrap_or(a.locality), &mut buf);
            }
            // 9. name
            if !is_house {
                put_id(&mut out, &mut first, "name", name, &mut buf);
            }
            let hit_osm = if h.num != NONE {
                s.num_osm_ent(&e, h.num)
            } else if h.interp != 0 {
                None
            } else if e.osm_id > 0 {
                Some((e.osm_type, e.osm_id))
            } else {
                None
            };
            // 10. osm_id
            if let Some((_, oid)) = hit_osm {
                if !first {
                    out.push(',');
                }
                first = false;
                let _ = write!(&mut out, "\"osm_id\":{}", oid);
            }
            // 11. osm_key
            if is_house {
                put_str(&mut out, &mut first, "osm_key", "place");
            } else {
                put_id(&mut out, &mut first, "osm_key", class.key, &mut buf);
            }
            // 12. osm_type
            if let Some((ot, _)) = hit_osm {
                let mut ch = [0u8; 4];
                put_str(&mut out, &mut first, "osm_type", (ot as char).encode_utf8(&mut ch));
            }
            // 13. osm_value
            if is_house {
                put_str(&mut out, &mut first, "osm_value", "house");
            } else {
                put_id(&mut out, &mut first, "osm_value", class.value, &mut buf);
            }
            // 14. postcode
            put_id(&mut out, &mut first, "postcode", e.postcode, &mut buf);
            // 15. state
            if let Some(ref a) = adm {
                put_id(&mut out, &mut first, "state", s.adm_lang(e.adm, 3, lang).unwrap_or(a.state), &mut buf);
            }
            // 16. street
            if is_house {
                put_id(&mut out, &mut first, "street", name, &mut buf);
            } else {
                put_id(&mut out, &mut first, "street", e.street, &mut buf);
            }
            // 17. type
            let atype_str = if is_house { "house" } else { ATYPE[ent_atype(&e)] };
            put_str(&mut out, &mut first, "type", atype_str);
            if let Some(mq) = match_q {
                let parsed = crate::text::parse_for(&mq.q, crate::text::PostcodeMode::of(&s.meta.cc, &mq.q));
                let exact_hnr = e.hnr != NONE && {
                    let hnr = strs.get(e.hnr, &mut buf);
                    let orient = search::has_orientation_numbers(&s.meta.cc);
                    let eq_hn = |qn: &str| search::eq_norm_num(hnr, qn) || (orient && search::eq_orientation_num(hnr, qn));
                    parsed.nums.iter().any(|(qn, d)| *d > 0 && eq_hn(qn))
                        || (parsed.ambiguous_leading_num
                            && parsed.nums.is_empty()
                            && parsed.text.split_whitespace().next().is_some_and(eq_hn))
                };
                let level = if h.interp != 0 {
                    "interpolated"
                } else if is_house || exact_hnr {
                    "house"
                } else if e.kind == 1 {
                    "street"
                } else if atype_str == "postcode" {
                    "postcode"
                } else if e.kind == 0 {
                    "locality"
                } else {
                    "poi"
                };
                let exact_pc = if e.postcode != NONE && !parsed.nums.is_empty() {
                    let norm_epc = crate::text::norm_postcode(strs.get(e.postcode, &mut buf));
                    !norm_epc.is_empty() && parsed.nums.iter().any(|(qn, d)| (*d == 0 || *d >= 4) && qn == &norm_epc)
                } else {
                    false
                };
                if !first {
                    out.push(',');
                }
                first = false;
                let safe_score = if h.score.is_finite() { h.score } else { 0.0 };
                let _ = write!(
                    &mut out,
                    "\"match\":{{\"level\":\"{level}\",\"interpolated\":{},\"exact_postcode\":{},\"score\":{:.3}}}",
                    h.interp != 0,
                    exact_pc,
                    safe_score
                );
            }
            if let Some(q) = debug_q {
                let d = search::explain_hit(s, q, h);
                if !first {
                    out.push(',');
                }
                out.push_str("\"debug\":{\"shard\":");
                push_str_json(&mut out, &d.shard);
                let safe_score = if d.score.is_finite() { d.score } else { 0.0 };
                let safe_imp = if d.importance.is_finite() { d.importance } else { 0.0 };
                let _ = write!(&mut out, ",\"score\":{:.3},\"importance\":{:.3},\"match\":", safe_score, safe_imp);
                push_str_json(&mut out, d.match_type);
                let _ = write!(&mut out, ",\"max_edit_distance\":{},\"matched_fields\":[", d.max_edit_distance);
                for (fi, f) in d.matched_fields.iter().enumerate() {
                    if fi > 0 {
                        out.push(',');
                    }
                    push_str_json(&mut out, f);
                }
                out.push(']');
                if let Some(pm) = d.postcode_match {
                    out.push_str(",\"postcode_match\":");
                    push_str_json(&mut out, pm);
                }
                if let Some(hm) = d.housenumber_match {
                    out.push_str(",\"housenumber_match\":");
                    push_str_json(&mut out, hm);
                }
                out.push_str(",\"words\":[");
                for (wi, w) in d.words.iter().enumerate() {
                    if wi > 0 {
                        out.push(',');
                    }
                    out.push_str("{\"word\":");
                    push_str_json(&mut out, &w.word);
                    out.push_str(",\"field\":");
                    push_str_json(&mut out, w.field);
                    out.push_str(",\"match\":");
                    push_str_json(&mut out, w.match_type);
                    if let Some(ed) = w.edit_distance {
                        let _ = write!(&mut out, ",\"edit_distance\":{ed}");
                    }
                    if let Some(ref m) = w.matched {
                        out.push_str(",\"matched\":");
                        push_str_json(&mut out, m);
                    }
                    out.push('}');
                }
                out.push_str("]}");
            }

            out.push_str("},\"type\":\"Feature\"}");
        }
        out.push_str("],\"type\":\"FeatureCollection\"}");
        out
    }

    /// Photon's answer built as a JSON tree: the way `photon_json` was written before, kept as the tests' reference.
    pub fn photon_json_tree(&self, hits: &[Hit], lang: &str) -> String {
        let mut feats = Vec::with_capacity(hits.len());
        for h in hits {
            let s = &self.shards[h.shard as usize];
            let e = s.ent(h.ent);
            let mut pr = serde_json::Map::new();
            let mut put = |k: &str, v: Option<String>| {
                if let Some(v) = v.filter(|v| !v.is_empty()) {
                    pr.insert(k.into(), serde_json::Value::String(v));
                }
            };
            let lang = if matches!(lang, "default" | "local") { "" } else { lang };
            let name = match lang {
                "" => s.str(e.name),
                "en" if e.name_en != NONE => s.str(e.name_en),
                "en" => s.str(e.name),
                other => s.lang_name(h.ent, other).and_then(|id| s.str(id)).or_else(|| s.str(e.name)),
            };
            let class = s.class(e.class);
            if h.is_street_house() {
                let n = if h.num != NONE { s.num(&e, h.num).map(|n| n.0) } else { Some(h.interp.to_string()) };
                put("osm_key", Some("place".into()));
                put("osm_value", Some("house".into()));
                put("type", Some("house".into()));
                put("street", name);
                put("housenumber", n);
            } else {
                put("osm_key", s.str(class.key));
                put("osm_value", s.str(class.value));
                put("type", Some(ATYPE[ent_atype(&e)].to_string()));
                put("name", name);
                put("street", s.str(e.street));
                put("housenumber", s.str(e.hnr));
            }
            put("postcode", s.str(e.postcode));
            if e.adm != NONE {
                let a = s.adm(e.adm);
                put("city", s.str(s.adm_lang(e.adm, 0, lang).unwrap_or(a.city)));
                put("district", s.str(s.adm_lang(e.adm, 1, lang).unwrap_or(a.district)));
                put("locality", s.str(s.adm_lang(e.adm, 4, lang).unwrap_or(a.locality)));
                put("county", s.str(s.adm_lang(e.adm, 2, lang).unwrap_or(a.county)));
                put("state", s.str(s.adm_lang(e.adm, 3, lang).unwrap_or(a.state)));
                if let Some(cc) = s.str(a.cc) {
                    let names = s.meta.countries.get(&cc);
                    put("country", names.and_then(|n| n.get(lang).or(n.get("name"))).cloned());
                    put("countrycode", Some(cc.to_uppercase()));
                }
            }
            if h.interp != 0 {
                pr.insert("interpolated".into(), serde_json::Value::Bool(true));
            }
            let hit_osm = if h.num != NONE {
                s.num_osm_ent(&e, h.num)
            } else if h.interp != 0 {
                None
            } else if e.osm_id > 0 {
                Some((e.osm_type, e.osm_id))
            } else {
                None
            };
            if let Some((ot, oid)) = hit_osm {
                pr.insert("osm_type".into(), serde_json::Value::String((ot as char).to_string()));
                pr.insert("osm_id".into(), serde_json::Value::from(oid));
            }
            let unit = s.unit();
            if let (Some(x), true) = (e.ext, !h.is_street_house()) {
                pr.insert("extent".into(), serde_json::json!(x.iter().map(|&v| v as f64 / unit).collect::<Vec<_>>()));
            }
            feats.push(serde_json::json!({
                "type": "Feature",
                "properties": pr,
                "geometry": { "type": "Point", "coordinates": [h.x as f64 / unit, h.y as f64 / unit] }
            }));
        }
        serde_json::json!({ "type": "FeatureCollection", "features": feats }).to_string()
    }
}

/// A number as serde_json writes it (shortest form that reads back the same).
fn push_f64(out: &mut String, v: f64) {
    // SAFETY: serde_json writes valid UTF-8
    serde_json::to_writer(unsafe { out.as_mut_vec() }, &v).expect("a number");
}

/// A string as serde_json writes it, quotes and escapes included.
fn push_str_json(out: &mut String, v: &str) {
    // SAFETY: as above
    serde_json::to_writer(unsafe { out.as_mut_vec() }, v).expect("a string");
}

/// Whether `(lon, lat)` lies inside `[west, south, east, north]` (including antimeridian-crossing boxes `west > east`).
#[inline]
pub fn bbox_contains(b: [f64; 4], lon: f64, lat: f64) -> bool {
    if lat < b[1] || lat > b[3] {
        return false;
    }
    if b[0] <= b[2] {
        lon >= b[0] && lon <= b[2]
    } else {
        lon >= b[0] || lon <= b[2]
    }
}

/// Validates `[west, south, east, north]`: finite, within geographic bounds, `south <= north`, and
/// either `west <= east` or an antimeridian-crossing box (`west > 0 && east < 0`).
pub fn validate_bbox(b: [f64; 4]) -> Result<[f64; 4], &'static str> {
    if !b.iter().all(|v| v.is_finite()) {
        return Err("bbox must be four numbers: west,south,east,north");
    }
    if !(-180.0..=180.0).contains(&b[0])
        || !(-90.0..=90.0).contains(&b[1])
        || !(-180.0..=180.0).contains(&b[2])
        || !(-90.0..=90.0).contains(&b[3])
    {
        return Err("bbox coordinates out of range");
    }
    if b[1] > b[3] || (b[0] > b[2] && !(b[0] > 0.0 && b[2] < 0.0)) {
        return Err("bbox must have west <= east (or cross antimeridian) and south <= north");
    }
    Ok(b)
}

/// Parses `"west,south,east,north"` into a validated bounding box.
pub fn parse_bbox(raw: &str) -> Result<[f64; 4], &'static str> {
    let mut parts = raw.split(',');
    let mut b = [0.0f64; 4];
    for slot in &mut b {
        let tok = parts.next().ok_or("bbox must be four numbers: west,south,east,north")?;
        *slot = tok.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or("bbox must be four numbers: west,south,east,north")?;
    }
    if parts.next().is_some() {
        return Err("bbox must be four numbers: west,south,east,north");
    }
    validate_bbox(b)
}

/// Photon's filters: `osm_tag` (`key`, `key:value`, `:value`, each with `!` to leave out) and `layer`, and the
/// country of a structured search. An answer is kept when it has one of the tags asked for (if any), none of the
/// tags left out, one of the layers asked for (if any), and the country.
#[derive(Clone, Default, Debug)]
pub struct Filter {
    pub include: Vec<(Option<String>, Option<String>)>,
    pub exclude: Vec<(Option<String>, Option<String>)>,
    pub layers: Vec<String>,
    pub country: Option<String>,
}

impl Filter {
    /// From the values of Photon's parameters `osm_tag` and `layer`.
    pub fn parse(tags: &[&str], layers: &[&str]) -> Filter {
        let mut f = Filter::default();
        for t in tags {
            let (neg_key, t) = match t.strip_prefix('!') {
                Some(r) => (true, r),
                None => (false, *t),
            };
            let (k, v) = t.split_once(':').unwrap_or((t, ""));
            let (neg_val, v) = match v.strip_prefix('!') {
                Some(r) => (true, r),
                None => (false, v),
            };
            let some = |x: &str| (!x.is_empty()).then(|| x.to_string());
            let (k, v) = (some(k), some(v));
            if k.is_none() && v.is_none() {
                continue;
            }
            if neg_key {
                f.exclude.push((k, v));
            } else if neg_val {
                if k.is_some() {
                    f.include.push((k.clone(), None));
                }
                f.exclude.push((k, v));
            } else {
                f.include.push((k, v));
            }
        }
        f.layers = layers.iter().flat_map(|l| l.split(',')).map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        f
    }
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty() && self.layers.is_empty() && self.country.is_none()
    }
    /// Whether ISO country code `cc` passes this filter (supports single `"at"` or comma-separated `"at,de,fr"`).
    #[inline]
    pub fn matches_country(&self, cc: &str) -> bool {
        let Some(want) = self.country.as_deref() else {
            return true;
        };
        if !want.contains(',') {
            return cc.eq_ignore_ascii_case(want);
        }
        want.split(',').any(|c| !c.is_empty() && cc.eq_ignore_ascii_case(c))
    }
    /// Whether `layer=address` (every house number within radius, excluding POIs/streets) is requested.
    pub fn has_address_layer(&self) -> bool {
        self.layers.iter().any(|l| l == "address")
    }
    /// Whether only `layer=address` is requested.
    pub fn addresses_only(&self) -> bool {
        !self.layers.is_empty() && self.layers.iter().all(|l| l == "address")
    }
    /// Whether house-number hits (`osm_key=place`, `osm_value=house`, `layer=house` or `layer=address`) can pass this filter.
    pub fn allows_house_number(&self) -> bool {
        let is =
            |p: &(Option<String>, Option<String>)| p.0.as_ref().is_none_or(|x| x == "place") && p.1.as_ref().is_none_or(|x| x == "house");
        (self.include.is_empty() || self.include.iter().any(is))
            && !self.exclude.iter().any(is)
            && (self.layers.is_empty() || self.layers.iter().any(|l| l == "house" || l == "address"))
    }
}

impl World {
    /// Whether an answer passes Photon's filters (zero heap allocations on the hot path).
    pub fn keeps(&self, f: &Filter, h: &Hit) -> bool {
        if f.is_empty() {
            return true;
        }
        let s = &self.shards[h.shard as usize];
        let e = s.ent(h.ent);
        if !f.layers.is_empty() {
            let ok = if h.is_street_house() {
                f.layers.iter().any(|l| l == "house" || l == "address")
            } else {
                let t = ATYPE[ent_atype(&e)];
                f.layers.iter().any(|l| l == t)
            };
            if !ok {
                return false;
            }
        }
        let strs = s.strs();
        if f.country.is_some() {
            let mut ccbuf = String::new();
            let cc = if e.adm != NONE {
                let cid = s.adm(e.adm).cc;
                if cid != NONE {
                    strs.get(cid, &mut ccbuf)
                } else {
                    ""
                }
            } else {
                s.meta.cc.as_str()
            };
            if !f.matches_country(cc) {
                return false;
            }
        }
        if !f.include.is_empty() || !f.exclude.is_empty() {
            let (mut kbuf, mut vbuf) = (String::new(), String::new());
            let (k, v) = if h.is_street_house() {
                ("place", "house")
            } else {
                let class = s.class(e.class);
                (
                    if class.key != NONE { strs.get(class.key, &mut kbuf) } else { "" },
                    if class.value != NONE { strs.get(class.value, &mut vbuf) } else { "" },
                )
            };
            let is = |p: &(Option<String>, Option<String>)| p.0.as_deref().is_none_or(|x| x == k) && p.1.as_deref().is_none_or(|x| x == v);
            if (!f.include.is_empty() && !f.include.iter().any(is)) || f.exclude.iter().any(is) {
                return false;
            }
        }
        true
    }
}

/// Recognises unambiguous country-specific postcode shapes so positionless queries route straight to the
/// right country shard (NL `1012 AB`, GB `SW1A 1AA`, CA `K1A 0B1`, IE `D02 X285`, PL `00-001`, PT `1000-001`,
/// BR `01310-100`), both standalone and (for unambiguous shapes) embedded inside full address queries.
fn postcode_country(q: &str) -> Option<&'static str> {
    if !q.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    fn is_ca_letter(b: u8) -> bool {
        b.is_ascii_alphabetic() && !matches!(b.to_ascii_lowercase(), b'd' | b'f' | b'i' | b'o' | b'q' | b'u')
    }
    fn is_eircode_char(b: u8) -> bool {
        b.is_ascii_digit()
            || matches!(
                b.to_ascii_lowercase(),
                b'a' | b'c' | b'd' | b'e' | b'f' | b'h' | b'k' | b'n' | b'p' | b'r' | b't' | b'v' | b'w' | b'x' | b'y'
            )
    }
    fn classify_compact(c: &[u8], allow_nl: bool) -> Option<&'static str> {
        let n = c.len();
        // NL: 4 digits + 2 letters (standalone only to avoid colliding with "3100 St Pölten")
        if allow_nl
            && n == 6
            && matches!(c[0], b'1'..=b'9')
            && c[1..4].iter().all(u8::is_ascii_digit)
            && c[4..6].iter().all(u8::is_ascii_alphabetic)
            && !matches!((c[4], c[5]), (b'S', b'A') | (b'S', b'D') | (b'S', b'S'))
        {
            return Some("nl");
        }
        // CA: A1A 1A1 (with valid Canada Post letters)
        if n == 6
            && is_ca_letter(c[0])
            && !matches!(c[0], b'W' | b'Z')
            && c[1].is_ascii_digit()
            && is_ca_letter(c[2])
            && c[3].is_ascii_digit()
            && is_ca_letter(c[4])
            && c[5].is_ascii_digit()
        {
            return Some("ca");
        }
        // IE Eircode: (A99 | D6W) + 4 Eircode chars (with at least 1 digit in the unique ID)
        if n == 7
            && c[0].is_ascii_alphabetic()
            && c[1].is_ascii_digit()
            && (c[2].is_ascii_digit() || (c[0] == b'D' && c[1] == b'6' && c[2] == b'W'))
            && c[3..7].iter().all(|&b| is_eircode_char(b))
            && c[3..7].iter().any(u8::is_ascii_digit)
        {
            return Some("ie");
        }
        // GB: outcode (A9, A99, AA9, AA99, A9A, AA9A) + incode (9AA)
        if (5..=7).contains(&n)
            && c[n - 3].is_ascii_digit()
            && c[n - 2].is_ascii_alphabetic()
            && c[n - 1].is_ascii_alphabetic()
            && c[0].is_ascii_alphabetic()
        {
            let out = &c[..n - 3];
            let ok = match out.len() {
                2 => out[0].is_ascii_alphabetic() && out[1].is_ascii_digit(),
                3 => {
                    out[0].is_ascii_alphabetic()
                        && ((out[1].is_ascii_alphabetic() && out[2].is_ascii_digit())
                            || (out[1].is_ascii_digit() && out[2].is_ascii_alphanumeric()))
                }
                4 => {
                    out[0].is_ascii_alphabetic()
                        && out[1].is_ascii_alphabetic()
                        && out[2].is_ascii_digit()
                        && out[3].is_ascii_alphanumeric()
                }
                _ => false,
            };
            if ok {
                return Some("gb");
            }
        }
        None
    }
    let s = q.trim();
    if s.is_empty() {
        return None;
    }
    // 1. Standalone whole-query check (also matches NL `1012 AB` and PL `00-001`)
    if s.len() <= 16 && s.is_ascii() {
        let b = s.as_bytes();
        if b.len() == 6 && b[2] == b'-' && b[..2].iter().all(u8::is_ascii_digit) && b[3..].iter().all(u8::is_ascii_digit) {
            return Some("pl");
        }
        if b.len() == 8 && b[4] == b'-' && b[..4].iter().all(u8::is_ascii_digit) && b[5..].iter().all(u8::is_ascii_digit) {
            return Some("pt");
        }
        if b.len() == 9 && b[5] == b'-' && b[..5].iter().all(u8::is_ascii_digit) && b[6..].iter().all(u8::is_ascii_digit) {
            return Some("br");
        }
        let mut compact = [0u8; 8];
        let mut n = 0usize;
        let mut spaces = 0usize;
        let mut ok = true;
        for &c in b {
            if c == b' ' {
                spaces += 1;
                if spaces > 1 {
                    ok = false;
                    break;
                }
            } else if c.is_ascii_alphanumeric() {
                if n >= compact.len() {
                    ok = false;
                    break;
                }
                compact[n] = c.to_ascii_uppercase();
                n += 1;
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            if let Some(cc) = classify_compact(&compact[..n], true) {
                return Some(cc);
            }
        }
    }
    // 2. Embedded unambiguous postcodes inside multi-token address queries (European ISO-prefixed, BR, PT, CA, IE, GB)
    let mut prev: Option<&str> = None;
    for raw in s.split_whitespace() {
        let t = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        let tb = t.as_bytes();
        if let Some(cc) = crate::caribbean::country_of_postcode(t) {
            return Some(cc);
        }
        if t.is_ascii() {
            if let Some((cc, _)) = crate::text::strip_postal_country_prefix(t) {
                return Some(cc);
            }
            if crate::text::us_zip4(t).is_some() {
                return Some("us");
            }
            if tb.len() == 9 && tb[5] == b'-' && tb[..5].iter().all(u8::is_ascii_digit) && tb[6..].iter().all(u8::is_ascii_digit) {
                return Some("br");
            }
            if tb.len() == 8 && tb[4] == b'-' && tb[..4].iter().all(u8::is_ascii_digit) && tb[5..].iter().all(u8::is_ascii_digit) {
                return Some("pt");
            }
            if let Some(p) = prev {
                if let Some((cc, _)) = crate::text::strip_spaced_postal_country_prefix(p, Some(t)) {
                    return Some(cc);
                }
            }
            if (5..=7).contains(&tb.len()) && tb.iter().all(u8::is_ascii_alphanumeric) {
                let mut buf = [0u8; 7];
                for (i, &ch) in tb.iter().enumerate() {
                    buf[i] = ch.to_ascii_uppercase();
                }
                if let Some(cc) = classify_compact(&buf[..tb.len()], false) {
                    return Some(cc);
                }
            }
            if let Some(p) = prev {
                let pb = p.as_bytes();
                let tot = pb.len() + tb.len();
                if (2..=4).contains(&pb.len())
                    && (3..=4).contains(&tb.len())
                    && (5..=7).contains(&tot)
                    && pb.iter().all(u8::is_ascii_alphanumeric)
                    && tb.iter().all(u8::is_ascii_alphanumeric)
                {
                    let mut buf = [0u8; 7];
                    for (i, &ch) in pb.iter().enumerate() {
                        buf[i] = ch.to_ascii_uppercase();
                    }
                    for (i, &ch) in tb.iter().enumerate() {
                        buf[pb.len() + i] = ch.to_ascii_uppercase();
                    }
                    if let Some(cc) = classify_compact(&buf[..tot], false) {
                        return Some(cc);
                    }
                }
            }
        }
        prev = if t.is_ascii() && (2..=4).contains(&tb.len()) && tb.iter().all(u8::is_ascii_alphanumeric) { Some(t) } else { None };
    }
    None
}

/// Photon `type` / layer index in `ATYPE` for an entry (`e.rank`'s low 4 bits store `atype`, while
/// streets are always `"street"`). Older shards store `0` (`"house"`) on POI entries.
#[inline]
pub(crate) fn ent_atype(e: &crate::format::Ent<'_>) -> usize {
    if e.kind == 1 {
        1
    } else {
        (e.rank & 15).min(8) as usize
    }
}
