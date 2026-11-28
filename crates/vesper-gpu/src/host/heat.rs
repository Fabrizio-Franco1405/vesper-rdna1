//! Compares that read only the pieces likely to have changed:
//! - [`Book`] (`VESPER_CARD_COMPARE_HOT=<D>`, exact hold/cover tracking)
//! - [`Lean`] (`VESPER_CARD_COMPARE_EVERY=<D>`, default 30 via [`super::config`],
//!   not with `VESPER_CARD_COMPARE_HOT`): a declared range of a copy is read
//!   whole by a compare at most once in `D` submissions; the compares between
//!   read only its pieces found changed in the last [`hot_span`] submissions.
//!   Nothing is owed and no flight waits: pieces a compare left that a send
//!   hashes again are compared first (`Lean::ahead`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// `VESPER_CARD_COMPARE_HOT=<D>`: the most submissions after its own that a
/// piece a submission skipped waits for its compare; unset or 0, exact book off.
pub(super) fn deadline() -> Option<u64> {
    static D: OnceLock<Option<u64>> = OnceLock::new();
    *D.get_or_init(|| {
        std::env::var("VESPER_CARD_COMPARE_HOT")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&d| d > 0)
    })
}

/// `VESPER_CARD_COMPARE_HOT_SPAN` (90, about three frames): for how many
/// submissions after a compare found a piece changed the piece is compared
/// after every submission that declares it.
pub(super) fn hot_span() -> u64 {
    static SPAN: OnceLock<u64> = OnceLock::new();
    *SPAN.get_or_init(|| {
        std::env::var("VESPER_CARD_COMPARE_HOT_SPAN")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(90)
    })
}

/// `VESPER_CARD_COMPARE_EVERY=<D>` (default from [`super::config::current()`] = 30;
/// `=0` disables; not active with `VESPER_CARD_COMPARE_HOT`): a declared range of a
/// copy is read whole by a compare at most once in `D` submissions.
pub(super) fn every() -> Option<u64> {
    static EVERY: OnceLock<Option<u64>> = OnceLock::new();
    *EVERY.get_or_init(|| match std::env::var("VESPER_CARD_COMPARE_EVERY") {
        Ok(v) => v.trim().parse::<u64>().ok().filter(|&d| d > 0),
        Err(_) => super::config::current().card_compare_every,
    })
}

/// With [`every`]: whether the pieces a compare left that a send is about to
/// hash again are compared first (`Lean::ahead`; on by default,
/// `VESPER_CARD_COMPARE_EVERY_AHEAD=0` leaves them out).
pub(super) fn ahead_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VESPER_CARD_COMPARE_EVERY_AHEAD").is_none_or(|v| v != "0"))
}

/// What [`every`] goes by: for each declared range the submission whose
/// compare last read all of it, and for each copy the pieces found changed
/// and when. A range is a copy, its first piece and its pieces.
///
/// Also tracks ranges a compare left pieces of since their last whole read
/// (`cold`), so [`Lean::ahead`] compares any piece a submission's sends are
/// about to hash again before the send overwrites its stored hash.
#[derive(Default)]
pub(super) struct Lean {
    whole: HashMap<(u64, u32, u32), u64>,
    changed: HashMap<u64, HashMap<u32, u64>>,
    cold: HashMap<u64, HashMap<(u32, u32), Cold>>,
    plans: u64,
}

struct Cold {
    from: u32,
    to: u32,
    read: HashSet<u32>,
}

/// Since the last frame-rate line (`lean_line`): declared ranges read whole,
/// ranges read in their hot pieces only, the pieces read of those, the pieces
/// left; pieces compared ahead of sends (`Lean::ahead`), of those found changed,
/// and fetched whole for want of room.
pub(super) static LEAN_STATS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

pub(super) mod lean_stat {
    pub(crate) const AHEAD: usize = 4;
    pub(crate) const AHEAD_FOUND: usize = 5;
    pub(crate) const AHEAD_UNCOMPARED: usize = 6;
}

impl Lean {
    /// What submission `number`'s compare reads of the declared range
    /// (`copy`, from piece `first`, `pieces` of them, offsets `bytes` of the
    /// copy): `None` for all of it, else each piece's yes or no.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn plan(
        &mut self,
        number: u64,
        every: u64,
        span: u64,
        copy: u64,
        first: u32,
        pieces: u32,
        bytes: (u32, u32),
    ) -> Option<Vec<bool>> {
        self.plans += 1;
        if self.plans.is_multiple_of(1024) {
            self.prune(number, every);
        }
        let whole = self.whole.entry((copy, first, pieces)).or_insert(0);
        if *whole == 0 || *whole + every <= number {
            *whole = number;
            if let Some(changed) = self.changed.get_mut(&copy) {
                changed.retain(|_, n| *n + 4 * span >= number);
            }
            self.settled(copy, first, pieces);
            LEAN_STATS[0].fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let mut chosen = vec![false; pieces as usize];
        let mut hot = 0u64;
        if let Some(changed) = self.changed.get(&copy) {
            for (&p, &n) in changed {
                if n + span >= number && p >= first && p - first < pieces {
                    chosen[(p - first) as usize] = true;
                    hot += 1;
                }
            }
        }
        if hot < u64::from(pieces) {
            let cold = self.cold.entry(copy).or_default();
            let c = cold
                .entry((first, pieces))
                .or_insert_with(|| Cold { from: bytes.0, to: bytes.1, read: Default::default() });
            (c.from, c.to) = bytes;
            c.read.clear();
        } else {
            self.settled(copy, first, pieces);
        }
        LEAN_STATS[1].fetch_add(1, Ordering::Relaxed);
        LEAN_STATS[2].fetch_add(hot, Ordering::Relaxed);
        LEAN_STATS[3].fetch_add(u64::from(pieces) - hot, Ordering::Relaxed);
        Some(chosen)
    }

    fn settled(&mut self, copy: u64, first: u32, pieces: u32) {
        if let Some(cold) = self.cold.get_mut(&copy) {
            cold.remove(&(first, pieces));
            if cold.is_empty() {
                self.cold.remove(&copy);
            }
        }
    }

    /// Ahead of a submission's sends to `copy`, which hash its pieces in `runs`
    /// again (`[a, b)` of pieces; `None`: all of them): those of them that lie in
    /// a range a compare left in part since its last whole read, and that no
    /// compare ahead of a send has read since the range was last declared, each
    /// with `(piece, from_byte, to_byte)`.
    pub(super) fn ahead(&mut self, copy: u64, runs: Option<&[(u32, u32)]>) -> Vec<(u32, u32, u32)> {
        let Some(cold) = self.cold.get_mut(&copy) else {
            return Vec::new();
        };
        let mut out: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
        for (&(first, pieces), c) in cold.iter_mut() {
            let (lo, hi) = (first, first + pieces);
            let mut take = |p: u32| {
                if c.read.insert(p) {
                    let at = out.entry(p).or_insert((c.from, c.to));
                    *at = (at.0.min(c.from), at.1.max(c.to));
                }
            };
            match runs {
                None => (lo..hi).for_each(&mut take),
                Some(runs) => {
                    for &(a, b) in runs {
                        (a.max(lo)..b.min(hi)).for_each(&mut take);
                    }
                }
            }
        }
        let out: Vec<(u32, u32, u32)> = out.into_iter().map(|(p, (from, to))| (p, from, to)).collect();
        LEAN_STATS[lean_stat::AHEAD].fetch_add(out.len() as u64, Ordering::Relaxed);
        out
    }

    fn prune(&mut self, number: u64, every: u64) {
        let cold = &self.cold;
        self.whole.retain(|&(copy, first, pieces), n| {
            *n + 64 * every >= number || cold.get(&copy).is_some_and(|c| c.contains_key(&(first, pieces)))
        });
        self.changed.retain(|_, c| !c.is_empty());
    }

    /// Submission `number`'s compare found `piece` of `copy` changed.
    pub(super) fn found(&mut self, copy: u64, piece: u32, number: u64) {
        let at = self.changed.entry(copy).or_default().entry(piece).or_insert(number);
        *at = (*at).max(number);
    }
}

/// Logs the lean-compare frame-rate summary if [`every()`] is enabled.
pub(super) fn lean_line(frames: f64) {
    let Some(every) = every() else {
        return;
    };
    let s: Vec<f64> = LEAN_STATS.iter().map(|n| n.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    tracing::info!(
        "declared ranges read whole once in {every} submissions (VESPER_CARD_COMPARE_EVERY, hot for {} submissions) per frame: {:.1} read whole, \
         {:.1} read in their hot pieces only, {:.0} pieces read of those, {:.0} left; {:.1} pieces left so compared ahead of \
         sends that hash them again, {:.1} of them found changed, {:.1} fetched whole for want of room",
        hot_span(),
        s[0],
        s[1],
        s[2],
        s[3],
        s[lean_stat::AHEAD],
        s[lean_stat::AHEAD_FOUND],
        s[lean_stat::AHEAD_UNCOMPARED],
    );
}

pub(super) static STATS: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];

pub(super) mod stat {
    pub(crate) const HOT: usize = 0;
    pub(crate) const LEFT: usize = 1;
    pub(crate) const DUE: usize = 2;
    pub(crate) const SENT: usize = 3;
    pub(crate) const AHEAD: usize = 4;
    pub(crate) const FORCED: usize = 5;
    pub(crate) const FOUND: usize = 6;
    pub(crate) const MAX_AGE: usize = 7;
    pub(crate) const COVER_LISTS: usize = 8;
    pub(crate) const HOLDS: usize = 9;
    pub(crate) const WAIT_US: usize = 10;
    pub(crate) const DROPPED: usize = 11;
}

#[allow(dead_code)]
pub(super) fn hold_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VESPER_CARD_COMPARE_HOT_HOLD").is_none_or(|v| v != "0"))
}

pub(super) fn line(frames: f64) {
    let Some(d) = deadline() else {
        return;
    };
    let s: Vec<f64> = STATS.iter().map(|n| n.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    let max_age = (s[stat::MAX_AGE] * frames) as u64;
    STATS[stat::MAX_AGE].store(0, Ordering::Relaxed);
    tracing::info!(
        "hot-piece compares (VESPER_CARD_COMPARE_HOT={d}, span {}): per frame {:.0} hot read, {:.0} left, \
         {:.0} covered (due {:.0}, sent {:.0}, ahead {:.0}, forced {:.0}), {:.1} owed found changed (oldest {max_age} subs); \
         {:.1} cover lists, {:.1} holds ({:.1} us waited), {:.0} dropped",
        hot_span(),
        s[stat::HOT],
        s[stat::LEFT],
        s[stat::DUE] + s[stat::SENT] + s[stat::AHEAD] + s[stat::FORCED],
        s[stat::DUE],
        s[stat::SENT],
        s[stat::AHEAD],
        s[stat::FORCED],
        s[stat::FOUND],
        s[stat::COVER_LISTS],
        s[stat::HOLDS],
        s[stat::WAIT_US],
        s[stat::DROPPED],
    );
}

#[derive(Default)]
#[allow(dead_code)]
pub(super) struct Book<C, L> {
    copies: HashMap<u64, C>,
    hot: HashMap<(u64, u32), u64>,
    owed: HashMap<(u64, u32), u64>,
    by_due: BTreeMap<u64, Vec<(u64, u32)>>,
    covers: BTreeMap<u64, Vec<L>>,
}

#[allow(dead_code)]
impl<C: Clone, L> Book<C, L> {
    pub(super) fn register(&mut self, copy: u64, meta: C) {
        self.copies.insert(copy, meta);
    }

    pub(super) fn is_hot(&self, copy: u64, piece: u32, number: u64, span: u64) -> bool {
        self.hot.get(&(copy, piece)).is_some_and(|&at| at + span >= number)
    }

    pub(super) fn owe(&mut self, copy: u64, piece: u32, number: u64, deadline: u64) {
        let key = (copy, piece);
        if self.owed.contains_key(&key) {
            return;
        }
        self.owed.insert(key, number);
        self.by_due.entry(number + deadline).or_default().push(key);
    }

    pub(super) fn found(&mut self, copy: u64, piece: u32, number: u64) {
        if let Some(prev) = self.owed.remove(&(copy, piece)) {
            let age = number.saturating_sub(prev);
            STATS[stat::FOUND].fetch_add(1, Ordering::Relaxed);
            STATS[stat::MAX_AGE].fetch_max(age, Ordering::Relaxed);
        }
        let entry = self.hot.entry((copy, piece)).or_insert(number);
        *entry = (*entry).max(number);
    }

    pub(super) fn covered(&mut self, copy: u64, piece: u32) -> Option<u64> {
        self.owed.remove(&(copy, piece))
    }

    pub(super) fn take_due(&mut self, number: u64) -> Vec<(u64, u32, u64, Option<C>)> {
        let due_keys: Vec<u64> = self.by_due.range(..=number).map(|(&k, _)| k).collect();
        let mut out = Vec::new();
        for k in due_keys {
            if let Some(items) = self.by_due.remove(&k) {
                for (copy, piece) in items {
                    if let Some(owed_since) = self.owed.remove(&(copy, piece)) {
                        let meta = self.copies.get(&copy).cloned();
                        out.push((copy, piece, owed_since, meta));
                    }
                }
            }
        }
        out
    }

    pub(super) fn take_all(&mut self) -> Vec<(u64, u32, u64, Option<C>)> {
        let mut out = Vec::with_capacity(self.owed.len());
        let all = std::mem::take(&mut self.owed);
        self.by_due.clear();
        for ((copy, piece), owed_since) in all {
            let meta = self.copies.get(&copy).cloned();
            out.push((copy, piece, owed_since, meta));
        }
        out
    }

    pub(super) fn record_cover(&mut self, fence: u64, item: L) {
        self.covers.entry(fence).or_default().push(item);
    }

    pub(super) fn hold(&self) -> Option<u64> {
        if !hold_on() || self.owed.is_empty() && self.covers.is_empty() {
            return None;
        }
        self.covers.keys().next_back().copied().or(Some(u64::MAX))
    }

    pub(super) fn drain_completed(&mut self, completed_fence: u64) -> Vec<L> {
        let done: Vec<u64> = self.covers.range(..=completed_fence).map(|(&k, _)| k).collect();
        let mut out = Vec::new();
        for k in done {
            if let Some(mut v) = self.covers.remove(&k) {
                out.append(&mut v);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_read_whole_once_in_so_many_submissions_and_in_its_hot_pieces_between() {
        let mut lean = Lean::default();
        assert_eq!(lean.plan(10, 30, 90, 7, 100, 8, (0, 512)), None);
        assert_eq!(lean.plan(11, 30, 90, 7, 100, 8, (0, 512)), Some(vec![false; 8]));
        assert_eq!(lean.plan(11, 30, 90, 7, 0, 4, (0, 256)), None);

        lean.found(7, 103, 11);
        lean.found(7, 2, 11);
        let mut hot = vec![false; 8];
        hot[3] = true;
        assert_eq!(lean.plan(12, 30, 90, 7, 100, 8, (0, 512)), Some(hot.clone()));
        assert_eq!(lean.plan(39, 30, 90, 7, 100, 8, (0, 512)), Some(hot.clone()));
        assert_eq!(lean.plan(40, 30, 90, 7, 100, 8, (0, 512)), None);
        assert_eq!(lean.plan(41, 30, 90, 7, 100, 8, (0, 512)), Some(hot));

        assert_eq!(lean.plan(41 + 61, 30, 90, 7, 100, 8, (0, 512)), None);
        assert_eq!(lean.plan(41 + 62, 30, 90, 7, 100, 8, (0, 512)), Some(vec![false; 8]));
        assert_eq!(lean.plan(12, 30, 90, 8, 100, 8, (0, 512)), None);
    }

    #[test]
    fn lean_ahead_covers_cold_pieces_touched_by_send_once_per_plan() {
        let mut lean = Lean::default();
        // Range [100..108) planned whole at 1, then in part at 2 (cold pieces remain).
        assert_eq!(lean.plan(1, 30, 90, 7, 100, 8, (1000, 9000)), None);
        assert!(lean.plan(2, 30, 90, 7, 100, 8, (1000, 9000)).is_some());

        let ahead = lean.ahead(7, Some(&[(102, 105)]));
        assert_eq!(ahead, vec![(102, 1000, 9000), (103, 1000, 9000), (104, 1000, 9000)]);

        // Same range declared again resets per-plan read set; already-read pieces aren't re-emitted before next plan.
        assert!(lean.ahead(7, Some(&[(102, 105)])).is_empty());

        // Once read whole again, cold entry clears.
        assert_eq!(lean.plan(31, 30, 90, 7, 100, 8, (1000, 9000)), None);
        assert!(lean.ahead(7, None).is_empty());
    }

    #[test]
    fn book_owes_and_covers_hot_and_cold_pieces() {
        let mut book: Book<&str, &str> = Book::default();
        book.register(7, "copy7");
        book.owe(7, 10, 5, 20);
        assert!(book.hold().is_some());
        let due = book.take_due(25);
        assert_eq!(due, vec![(7, 10, 5, Some("copy7"))]);
        assert!(book.hold().is_none());
    }
}
