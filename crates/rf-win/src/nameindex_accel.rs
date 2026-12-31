//! In-memory search acceleration for [`super::Index`] (zero `unsafe`, bounded memory):
//!
//! 1. **Pre-folded name arena** (T3 `paletteSearch.ts` `prepareSearchField`): every distinct name
//!    is folded once into a `String` arena through `rf_core::entry::fold_search`, so searches scan
//!    folded UTF-8 bytes directly with zero per-name allocations.
//! 2. **Bounded trigram inverted index** (Recall `recallSearchIndex.ts` FTS5 trigram): maps every
//!    3-char folded trigram (packed losslessly into 63 bits of a `u64`) to a sorted CSR slice of
//!    distinct `name_id`s. Queries with any literal run of >= 3 chars intersect rarest postings
//!    first (adaptive galloping + two-pointer merge).
//! 3. **`name_id -> entry_ids` inverted CSR**: maps each distinct name to its sorted ascending
//!    entry ids, avoiding full scans of millions of entries when only a fraction of names match.
//! 4. **Revision-guarded warm search cache** (T3 `revisionedQuery.ts`): ephemeral, in-memory-only
//!    LRU cache of recent plain-substring name sets (incremental typing narrowing + backspacing)
//!    and recent query results, invalidated automatically whenever `Index::revision` bumps.
//! 5. **Tokenized boundary-aware ranking** (T3 `paletteSearch.ts` / `searchRanking.ts`): supports
//!    camelCase boundaries and multi-token queries while preserving single-word ranking tiers.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Hard bounds keeping auxiliary memory predictable on very large drives (falls back cleanly to
/// the established filename engine when exceeded).
pub(crate) const MAX_ACCEL_ENTRIES: usize = 4_000_000;
pub(crate) const MAX_ACCEL_NAMES: usize = 800_000;
pub(crate) const MAX_FOLDED_POOL_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const MAX_TRIGRAM_POSTINGS: usize = 4_000_000;

/// Sentinel key for empty slots in `TriMap` (valid packed trigrams have bit 63 == 0 because each
/// Unicode scalar value fits in 21 bits: 3 * 21 = 63 bits).
const EMPTY_TRI: u64 = u64::MAX;

/// Fast open-addressed `u64 -> u32` map for trigram counting and CSR scatter during build.
struct TriMap {
    keys: Vec<u64>,
    vals: Vec<u32>,
    len: usize,
}

impl TriMap {
    fn with_capacity(cap: usize) -> Self {
        let size = cap.saturating_mul(2).next_power_of_two().max(64);
        Self { keys: vec![EMPTY_TRI; size], vals: vec![0; size], len: 0 }
    }

    #[inline]
    fn hash(k: u64) -> usize {
        let mut x = k.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        x ^= x >> 30;
        x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        (x ^ (x >> 27)) as usize
    }

    fn grow(&mut self) {
        let new_size = self.keys.len() * 2;
        let mask = new_size - 1;
        let old_keys = std::mem::replace(&mut self.keys, vec![EMPTY_TRI; new_size]);
        let old_vals = std::mem::replace(&mut self.vals, vec![0; new_size]);
        for (k, v) in old_keys.into_iter().zip(old_vals) {
            if k == EMPTY_TRI {
                continue;
            }
            let mut at = Self::hash(k) & mask;
            while self.keys[at] != EMPTY_TRI {
                at = (at + 1) & mask;
            }
            self.keys[at] = k;
            self.vals[at] = v;
        }
    }

    #[inline]
    fn inc(&mut self, k: u64) -> bool {
        if (self.len + 1) * 10 > self.keys.len() * 7 {
            self.grow();
        }
        let mask = self.keys.len() - 1;
        let mut at = Self::hash(k) & mask;
        loop {
            let slot = self.keys[at];
            if slot == k {
                let Some(next) = self.vals[at].checked_add(1) else { return false };
                self.vals[at] = next;
                return true;
            }
            if slot == EMPTY_TRI {
                self.keys[at] = k;
                self.vals[at] = 1;
                self.len += 1;
                return true;
            }
            at = (at + 1) & mask;
        }
    }

    #[inline]
    fn set(&mut self, k: u64, v: u32) {
        let mask = self.keys.len() - 1;
        let mut at = Self::hash(k) & mask;
        loop {
            let slot = self.keys[at];
            if slot == k {
                self.vals[at] = v;
                return;
            }
            if slot == EMPTY_TRI {
                return;
            }
            at = (at + 1) & mask;
        }
    }

    #[inline]
    fn take_next(&mut self, k: u64) -> Option<usize> {
        let mask = self.keys.len() - 1;
        let mut at = Self::hash(k) & mask;
        loop {
            let slot = self.keys[at];
            if slot == k {
                let v = self.vals[at];
                self.vals[at] = v.checked_add(1)?;
                return Some(v as usize);
            }
            if slot == EMPTY_TRI {
                return None;
            }
            at = (at + 1) & mask;
        }
    }
}

/// Losslessly packs 3 Unicode scalar values into 63 bits (bit 63 is always 0).
#[inline]
pub(crate) fn pack_trigram(c0: char, c1: char, c2: char) -> u64 {
    (c0 as u64) | ((c1 as u64) << 21) | ((c2 as u64) << 42)
}

/// Extracts all unique 3-char trigrams from a folded UTF-8 string into `out`.
pub(crate) fn extract_trigrams(folded: &str, out: &mut Vec<u64>) {
    out.clear();
    if folded.is_ascii() {
        let b = folded.as_bytes();
        if b.len() < 3 {
            return;
        }
        out.reserve(b.len() - 2);
        for w in b.windows(3) {
            out.push((w[0] as u64) | ((w[1] as u64) << 21) | ((w[2] as u64) << 42));
        }
    } else {
        let mut it = folded.chars();
        let (Some(mut c0), Some(mut c1)) = (it.next(), it.next()) else { return };
        for c2 in it {
            out.push(pack_trigram(c0, c1, c2));
            c0 = c1;
            c1 = c2;
        }
    }
    if out.len() > 1 {
        out.sort_unstable();
        out.dedup();
    }
}

/// Extracts unique trigrams of every literal run (split on `*` / `?`) with at least 3 chars.
pub(crate) fn extract_glob_trigrams(folded_glob: &str, out: &mut Vec<u64>) {
    out.clear();
    let mut tmp = Vec::new();
    for run in folded_glob.split(['*', '?']) {
        if run.len() < 3 {
            continue;
        }
        extract_trigrams(run, &mut tmp);
        out.extend_from_slice(&tmp);
    }
    if out.len() > 1 {
        out.sort_unstable();
        out.dedup();
    }
}

/// Fast byte-slice substring check (portable across x86_64 and ARM64, zero allocation).
#[inline]
pub(crate) fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    let nlen = needle.len();
    if nlen == 0 {
        return true;
    }
    let hlen = haystack.len();
    if nlen > hlen {
        return false;
    }
    if nlen == 1 {
        return haystack.contains(&needle[0]);
    }
    let first = needle[0];
    let last = needle[nlen - 1];
    let last_off = nlen - 1;
    let end = hlen - last_off;
    let mut i = 0;
    while i < end {
        if haystack[i] == first && haystack[i + last_off] == last && haystack[i..i + nlen] == *needle {
            return true;
        }
        i += 1;
    }
    false
}

/// Glob match (`*` = any run, `?` = one char) on pre-folded strings: zero-allocation ASCII fast
/// path, Unicode fallback.
pub(crate) fn glob_match_folded(pattern: &str, text: &str) -> bool {
    if pattern.is_ascii() && text.is_ascii() {
        return glob_match_bytes(pattern.as_bytes(), text.as_bytes());
    }
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = text.chars().collect();
    let (mut pi, mut ni) = (0, 0);
    let (mut star, mut mark) = (usize::MAX, 0);
    while ni < n.len() {
        if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ni;
            pi += 1;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[inline]
fn glob_match_bytes(p: &[u8], n: &[u8]) -> bool {
    let (mut pi, mut ni) = (0, 0);
    let (mut star, mut mark) = (usize::MAX, 0);
    while ni < n.len() {
        if pi < p.len() && p[pi] == b'*' {
            star = pi;
            mark = ni;
            pi += 1;
        } else if pi < p.len() && (p[pi] == b'?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

/// Immutable, memory-bounded search accelerator snapshotted over `0..names_up_to` and
/// `1..entries_up_to`. Incremental refreshes only append beyond these bounds (delta tail) or set
/// `REMOVED` bits, so this stays valid without rebuilding under a write lock.
pub(crate) struct SearchAccel {
    pub(crate) names_up_to: u32,
    pub(crate) entries_up_to: u32,
    /// Pre-folded UTF-8 arena (`String` guarantees valid UTF-8 with zero `unsafe`).
    folded_pool: String,
    folded_off: Vec<u32>,
    /// Sorted unique packed trigrams and their CSR posting slices of sorted `name_id`s.
    /// Empty when trigram postings exceeded [`MAX_TRIGRAM_POSTINGS`] (folded arena + entry CSR
    /// still accelerate searches cleanly).
    trigram_keys: Vec<u64>,
    trigram_off: Vec<u32>,
    trigram_postings: Vec<u32>,
    /// CSR mapping `name_id -> sorted ascending entry ids` (live at build time).
    name_entries_off: Vec<u32>,
    name_entries: Vec<u32>,
}

impl SearchAccel {
    /// Builds a bounded accelerator for an index snapshot, returning `None` if the drive exceeds
    /// the memory caps or would overflow `u32` offsets (callers fall back to the baseline engine).
    pub(crate) fn try_build<'a>(
        name_count: usize,
        get_name: impl Fn(u32) -> &'a str,
        fold_fn: impl Fn(&str) -> String,
        name_ids: &[u32],
        flags: &[u8],
        removed_mask: u8,
    ) -> Option<Self> {
        let entries_up_to = name_ids.len();
        if name_count == 0 || name_count > MAX_ACCEL_NAMES || entries_up_to > MAX_ACCEL_ENTRIES || flags.len() < entries_up_to {
            return None;
        }
        let names_u32 = u32::try_from(name_count).ok()?;
        let entries_u32 = u32::try_from(entries_up_to).ok()?;

        // 1. Fold all distinct names once into a contiguous UTF-8 `String` arena (bounded bytes).
        let mut folded_pool = String::with_capacity(name_count.saturating_mul(16).min(MAX_FOLDED_POOL_BYTES));
        let mut folded_off = Vec::with_capacity(name_count + 1);
        folded_off.push(0u32);
        for k in 0..names_u32 {
            let raw = get_name(k);
            if raw.is_ascii() {
                if folded_pool.len().saturating_add(raw.len()) > MAX_FOLDED_POOL_BYTES {
                    return None;
                }
                for b in raw.bytes() {
                    folded_pool.push(b.to_ascii_lowercase() as char);
                }
            } else {
                let folded = fold_fn(raw);
                if folded_pool.len().saturating_add(folded.len()) > MAX_FOLDED_POOL_BYTES {
                    return None;
                }
                folded_pool.push_str(&folded);
            }
            let off = u32::try_from(folded_pool.len()).ok()?;
            folded_off.push(off);
        }

        // 2. Two-pass linear-time counting build of the trigram CSR over distinct names, bounded
        //    by `MAX_TRIGRAM_POSTINGS`.
        let mut counts = TriMap::with_capacity((name_count / 4).clamp(64, 65_536));
        let mut tri_buf = Vec::with_capacity(64);
        let mut total_postings_usize = 0usize;
        let mut trigram_overflow = false;
        for k in 0..name_count {
            let s = &folded_pool[folded_off[k] as usize..folded_off[k + 1] as usize];
            extract_trigrams(s, &mut tri_buf);
            total_postings_usize = total_postings_usize.saturating_add(tri_buf.len());
            if total_postings_usize > MAX_TRIGRAM_POSTINGS {
                trigram_overflow = true;
                break;
            }
            for &tri in &tri_buf {
                if !counts.inc(tri) {
                    trigram_overflow = true;
                    break;
                }
            }
            if trigram_overflow {
                break;
            }
        }

        let (mut trigram_keys, mut trigram_off, mut trigram_postings) = if trigram_overflow {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let mut pairs: Vec<(u64, u32)> = Vec::with_capacity(counts.len);
            for (&k, &v) in counts.keys.iter().zip(&counts.vals) {
                if k != EMPTY_TRI {
                    pairs.push((k, v));
                }
            }
            pairs.sort_unstable_by_key(|&(k, _)| k);

            let mut keys = Vec::with_capacity(pairs.len());
            let mut off = Vec::with_capacity(pairs.len() + 1);
            let mut running = 0u32;
            off.push(0u32);
            for (tri, cnt) in pairs {
                keys.push(tri);
                counts.set(tri, running);
                running = running.checked_add(cnt)?;
                off.push(running);
            }

            let mut postings = vec![0u32; running as usize];
            for k in 0..name_count {
                let s = &folded_pool[folded_off[k] as usize..folded_off[k + 1] as usize];
                extract_trigrams(s, &mut tri_buf);
                for &tri in &tri_buf {
                    let pos = counts.take_next(tri)?;
                    if let Some(slot) = postings.get_mut(pos) {
                        *slot = k as u32;
                    }
                }
            }
            (keys, off, postings)
        };

        // 3. Two-pass counting build of `name_id -> entry_ids` CSR (ascending entry id order).
        let mut entry_counts = vec![0u32; name_count];
        for i in 1..entries_up_to {
            if flags[i] & removed_mask != 0 {
                continue;
            }
            let nid = name_ids[i] as usize;
            if let Some(c) = entry_counts.get_mut(nid) {
                *c = c.checked_add(1)?;
            }
        }
        let mut name_entries_off = Vec::with_capacity(name_count + 1);
        let mut total_entries = 0u32;
        name_entries_off.push(0u32);
        for &c in &entry_counts {
            total_entries = total_entries.checked_add(c)?;
            name_entries_off.push(total_entries);
        }
        let mut cursor = name_entries_off[..name_count].to_vec();
        let mut name_entries = vec![0u32; total_entries as usize];
        for i in 1..entries_up_to {
            if flags[i] & removed_mask != 0 {
                continue;
            }
            let nid = name_ids[i] as usize;
            if let Some(cur) = cursor.get_mut(nid) {
                let pos = *cur as usize;
                if let Some(slot) = name_entries.get_mut(pos) {
                    *slot = i as u32;
                }
                *cur = cur.checked_add(1)?;
            }
        }

        folded_pool.shrink_to_fit();
        folded_off.shrink_to_fit();
        trigram_keys.shrink_to_fit();
        trigram_off.shrink_to_fit();
        trigram_postings.shrink_to_fit();
        name_entries_off.shrink_to_fit();
        name_entries.shrink_to_fit();

        Some(Self {
            names_up_to: names_u32,
            entries_up_to: entries_u32,
            folded_pool,
            folded_off,
            trigram_keys,
            trigram_off,
            trigram_postings,
            name_entries_off,
            name_entries,
        })
    }

    pub(crate) fn has_trigrams(&self) -> bool {
        !self.trigram_keys.is_empty()
    }

    pub(crate) fn memory(&self) -> usize {
        self.folded_pool.capacity()
            + self.folded_off.capacity() * 4
            + self.trigram_keys.capacity() * 8
            + self.trigram_off.capacity() * 4
            + self.trigram_postings.capacity() * 4
            + self.name_entries_off.capacity() * 4
            + self.name_entries.capacity() * 4
    }

    #[inline]
    pub(crate) fn folded(&self, k: u32) -> &str {
        let i = k as usize;
        if i + 1 >= self.folded_off.len() {
            return "";
        }
        &self.folded_pool[self.folded_off[i] as usize..self.folded_off[i + 1] as usize]
    }

    #[inline]
    pub(crate) fn folded_bytes(&self, k: u32) -> &[u8] {
        self.folded(k).as_bytes()
    }

    #[inline]
    pub(crate) fn entries_of(&self, k: u32) -> &[u32] {
        let i = k as usize;
        if i + 1 >= self.name_entries_off.len() {
            return &[];
        }
        &self.name_entries[self.name_entries_off[i] as usize..self.name_entries_off[i + 1] as usize]
    }

    #[inline]
    pub(crate) fn postings(&self, tri: u64) -> Option<&[u32]> {
        let idx = self.trigram_keys.binary_search(&tri).ok()?;
        Some(&self.trigram_postings[self.trigram_off[idx] as usize..self.trigram_off[idx + 1] as usize])
    }

    /// Smallest posting list length among `trigrams`, or `Some(0)` if any trigram is absent, or
    /// `None` if `trigrams` is empty or trigram index is unavailable.
    pub(crate) fn min_posting_len(&self, trigrams: &[u64]) -> Option<usize> {
        if trigrams.is_empty() || !self.has_trigrams() {
            return None;
        }
        let mut best = usize::MAX;
        for &tri in trigrams {
            match self.postings(tri) {
                Some(p) => best = best.min(p.len()),
                None => return Some(0),
            }
        }
        Some(best)
    }

    /// Intersects the posting lists of `trigrams` (rarest first, adaptive galloping / two-pointer
    /// merge). Returns `None` if `trigrams` is empty, trigram index is disabled, or cancelled;
    /// `Some(empty)` if any trigram has zero postings. Output is strictly ascending by `name_id`.
    pub(crate) fn intersect_trigrams(&self, trigrams: &[u64], cancel: &AtomicBool) -> Option<Vec<u32>> {
        if trigrams.is_empty() || !self.has_trigrams() {
            return None;
        }
        let mut lists: Vec<&[u32]> = Vec::with_capacity(trigrams.len());
        for &tri in trigrams {
            match self.postings(tri) {
                Some(p) if !p.is_empty() => lists.push(p),
                _ => return Some(Vec::new()),
            }
        }
        lists.sort_unstable_by_key(|l| l.len());
        let mut acc = lists[0].to_vec();
        for &other in &lists[1..] {
            if acc.is_empty() || cancel.load(Ordering::Relaxed) {
                return if cancel.load(Ordering::Relaxed) { None } else { Some(Vec::new()) };
            }
            if other.len() > acc.len().saturating_mul(8) {
                intersect_gallop(&mut acc, other, cancel);
            } else {
                intersect_linear(&mut acc, other, cancel);
            }
        }
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        Some(acc)
    }

    /// K-way merge over `entries_of(k)` for `matched_names`, yielding up to `max` accepted entry
    /// ids in strictly ascending index order. Stops as soon as `max` entries are collected or
    /// `cancel` is raised.
    pub(crate) fn kway_merge_entries<F>(&self, matched_names: &[u32], max: usize, cancel: &AtomicBool, mut accept: F) -> Vec<u32>
    where
        F: FnMut(u32) -> bool,
    {
        if max == 0 || matched_names.is_empty() || cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(max.min(256));
        if matched_names.len() == 1 {
            for (step, &id) in self.entries_of(matched_names[0]).iter().enumerate() {
                if step & 255 == 0 && cancel.load(Ordering::Relaxed) {
                    break;
                }
                if accept(id) {
                    out.push(id);
                    if out.len() >= max {
                        break;
                    }
                }
            }
            return out;
        }
        let mut slices: Vec<&[u32]> = Vec::with_capacity(matched_names.len());
        let mut heap: BinaryHeap<Reverse<(u32, usize, usize)>> = BinaryHeap::with_capacity(matched_names.len());
        for &k in matched_names {
            let s = self.entries_of(k);
            if !s.is_empty() {
                let idx = slices.len();
                slices.push(s);
                heap.push(Reverse((s[0], idx, 0)));
            }
        }
        let mut steps = 0usize;
        while let Some(Reverse((id, idx, pos))) = heap.pop() {
            steps += 1;
            if steps & 255 == 0 && cancel.load(Ordering::Relaxed) {
                break;
            }
            if accept(id) {
                out.push(id);
                if out.len() >= max {
                    break;
                }
            }
            let next_pos = pos + 1;
            let s = slices[idx];
            if next_pos < s.len() {
                heap.push(Reverse((s[next_pos], idx, next_pos)));
            }
        }
        out
    }
}

/// In-place intersection of sorted `acc` with much larger sorted `other` via exponential
/// (galloping) search.
fn intersect_gallop(acc: &mut Vec<u32>, other: &[u32], cancel: &AtomicBool) {
    let mut write = 0usize;
    let mut opos = 0usize;
    let olen = other.len();
    for read in 0..acc.len() {
        if read & 1023 == 0 && cancel.load(Ordering::Relaxed) {
            return;
        }
        let target = acc[read];
        if opos >= olen {
            break;
        }
        if other[opos] == target {
            acc[write] = target;
            write += 1;
            opos += 1;
            continue;
        }
        if other[opos] > target {
            continue;
        }
        let mut step = 1usize;
        let mut lo = opos + 1;
        while lo < olen && other[lo] < target {
            opos = lo;
            step = step.saturating_mul(2);
            lo = opos.saturating_add(step);
        }
        // `lo` is the first index where `other[lo] >= target`, so the search slice must include `lo`.
        let hi = lo.saturating_add(1).min(olen);
        match other[opos..hi].binary_search(&target) {
            Ok(rel) => {
                acc[write] = target;
                write += 1;
                opos += rel + 1;
            }
            Err(rel) => {
                opos += rel;
            }
        }
    }
    acc.truncate(write);
}

/// In-place two-pointer merge intersection of two similarly-sized sorted slices.
fn intersect_linear(acc: &mut Vec<u32>, other: &[u32], cancel: &AtomicBool) {
    let mut write = 0usize;
    let (mut i, mut j) = (0usize, 0usize);
    let (alen, olen) = (acc.len(), other.len());
    while i < alen && j < olen {
        if (i + j) & 4095 == 0 && cancel.load(Ordering::Relaxed) {
            return;
        }
        let a = acc[i];
        let b = other[j];
        if a == b {
            acc[write] = a;
            write += 1;
            i += 1;
            j += 1;
        } else if a < b {
            i += 1;
        } else {
            j += 1;
        }
    }
    acc.truncate(write);
}

/// Sorted union of two sorted `u32` slices (deduplicated).
pub(crate) fn union_sorted(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] < b[j] {
            out.push(a[i]);
            i += 1;
        } else if b[j] < a[i] {
            out.push(b[j]);
            j += 1;
        } else {
            out.push(a[i]);
            i += 1;
            j += 1;
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
    out
}

// ---------------------------------------------------------------------------
// Revision-guarded warm search cache (ephemeral, in-memory only)

const MAX_NAME_SETS: usize = 24;
const MAX_CACHED_NAME_SET_LEN: usize = 16_384;
const MAX_SEARCH_RESULTS: usize = 32;
const MAX_CACHED_SEARCH_HITS: usize = 4_096;
const MAX_TOKENIZED_RESULTS: usize = 32;
const MAX_CACHED_TOKENIZED_HITS: usize = 512;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct SearchResultKey {
    pub(crate) pattern: String,
    pub(crate) under: Option<u32>,
    pub(crate) include_hidden: bool,
}

#[derive(Clone)]
pub(crate) struct CachedSearchResult {
    pub(crate) entries: Vec<u32>,
    pub(crate) max_asked: usize,
    pub(crate) complete: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TokenizedResultKey {
    pub(crate) query: String,
    pub(crate) under: Option<u32>,
    pub(crate) include_hidden: bool,
    pub(crate) dirs_only: bool,
}

#[derive(Clone)]
pub(crate) struct CachedTokenizedResult {
    pub(crate) hits: Vec<(i32, u32, bool)>,
    pub(crate) max_asked: usize,
    pub(crate) complete: bool,
}

/// Ephemeral per-index warm cache, invalidated automatically whenever `Index::revision` changes.
/// Never written to disk; bounded so RAM stays negligible.
pub(crate) struct WarmSearchCache {
    revision: u64,
    name_sets: Vec<(String, Arc<Vec<u32>>)>,
    search_results: Vec<(SearchResultKey, CachedSearchResult)>,
    tokenized_results: Vec<(TokenizedResultKey, CachedTokenizedResult)>,
}

impl WarmSearchCache {
    pub(crate) fn new() -> Self {
        Self {
            revision: 0,
            name_sets: Vec::new(),
            search_results: Vec::new(),
            tokenized_results: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn sync_revision(&mut self, revision: u64) {
        if self.revision != revision {
            self.revision = revision;
            self.name_sets.clear();
            self.search_results.clear();
            self.tokenized_results.clear();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.name_sets.clear();
        self.search_results.clear();
        self.tokenized_results.clear();
    }

    pub(crate) fn exact_name_set(&mut self, revision: u64, folded_pat: &str) -> Option<Arc<Vec<u32>>> {
        self.sync_revision(revision);
        let pos = self.name_sets.iter().position(|(p, _)| p == folded_pat)?;
        let entry = self.name_sets.remove(pos);
        let set = entry.1.clone();
        self.name_sets.push(entry);
        Some(set)
    }

    /// Smallest cached plain-substring match set whose pattern is a substring of `folded_pat`.
    pub(crate) fn best_superset(&mut self, revision: u64, folded_pat: &str) -> Option<Arc<Vec<u32>>> {
        self.sync_revision(revision);
        self.name_sets
            .iter()
            .filter(|(p, _)| !p.is_empty() && p.len() < folded_pat.len() && contains_bytes(folded_pat.as_bytes(), p.as_bytes()))
            .min_by_key(|(_, ids)| ids.len())
            .map(|(_, ids)| ids.clone())
    }

    pub(crate) fn put_name_set(&mut self, revision: u64, folded_pat: String, ids: Vec<u32>) {
        self.sync_revision(revision);
        if ids.len() > MAX_CACHED_NAME_SET_LEN {
            return;
        }
        if let Some(pos) = self.name_sets.iter().position(|(p, _)| p == &folded_pat) {
            self.name_sets.remove(pos);
        } else if self.name_sets.len() >= MAX_NAME_SETS {
            self.name_sets.remove(0);
        }
        self.name_sets.push((folded_pat, Arc::new(ids)));
    }

    pub(crate) fn get_search(&mut self, revision: u64, key: &SearchResultKey, max: usize) -> Option<Vec<u32>> {
        self.sync_revision(revision);
        let pos = self.search_results.iter().position(|(k, v)| k == key && (v.complete || v.max_asked >= max))?;
        let entry = self.search_results.remove(pos);
        let out: Vec<u32> = entry.1.entries.iter().copied().take(max).collect();
        self.search_results.push(entry);
        Some(out)
    }

    pub(crate) fn put_search(&mut self, revision: u64, key: SearchResultKey, entries: Vec<u32>, max_asked: usize) {
        self.sync_revision(revision);
        if entries.len() > MAX_CACHED_SEARCH_HITS {
            return;
        }
        let complete = entries.len() < max_asked;
        if let Some(pos) = self.search_results.iter().position(|(k, _)| k == &key) {
            if self.search_results[pos].1.max_asked >= max_asked && (self.search_results[pos].1.complete || !complete) {
                return;
            }
            self.search_results.remove(pos);
        } else if self.search_results.len() >= MAX_SEARCH_RESULTS {
            self.search_results.remove(0);
        }
        self.search_results.push((key, CachedSearchResult { entries, max_asked, complete }));
    }

    pub(crate) fn get_tokenized(&mut self, revision: u64, key: &TokenizedResultKey, max: usize) -> Option<Vec<(i32, u32, bool)>> {
        self.sync_revision(revision);
        let pos = self.tokenized_results.iter().position(|(k, v)| k == key && (v.complete || v.max_asked >= max))?;
        let entry = self.tokenized_results.remove(pos);
        let out: Vec<(i32, u32, bool)> = entry.1.hits.iter().copied().take(max).collect();
        self.tokenized_results.push(entry);
        Some(out)
    }

    pub(crate) fn put_tokenized(&mut self, revision: u64, key: TokenizedResultKey, hits: Vec<(i32, u32, bool)>, max_asked: usize) {
        self.sync_revision(revision);
        if hits.len() > MAX_CACHED_TOKENIZED_HITS {
            return;
        }
        let complete = hits.len() < max_asked;
        if let Some(pos) = self.tokenized_results.iter().position(|(k, _)| k == &key) {
            if self.tokenized_results[pos].1.max_asked >= max_asked && (self.tokenized_results[pos].1.complete || !complete) {
                return;
            }
            self.tokenized_results.remove(pos);
        } else if self.tokenized_results.len() >= MAX_TOKENIZED_RESULTS {
            self.tokenized_results.remove(0);
        }
        self.tokenized_results.push((key, CachedTokenizedResult { hits, max_asked, complete }));
    }
}

// ---------------------------------------------------------------------------
// T3 / Recall-inspired tokenized & boundary-aware name ranking

#[inline]
fn is_word_start_at(folded: &str, raw: Option<&str>, i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = folded[..i].chars().next_back();
    if !prev.is_some_and(char::is_alphanumeric) {
        return true;
    }
    if let Some(r) = raw
        && r.is_ascii()
        && folded.is_ascii()
        && i < r.len()
    {
        let rb = r.as_bytes();
        let p = rb[i - 1];
        let c = rb[i];
        if p.is_ascii_lowercase() && c.is_ascii_uppercase() {
            return true;
        }
        if p.is_ascii_uppercase() && c.is_ascii_uppercase() && rb.get(i + 1).is_some_and(u8::is_ascii_lowercase) {
            return true;
        }
        if p.is_ascii_digit() != c.is_ascii_digit() && p.is_ascii_alphanumeric() && c.is_ascii_alphanumeric() {
            return true;
        }
    }
    false
}

/// Scores a folded name `n` (with optional original-case `raw` for camelCase boundaries) against a
/// folded query `q`, preserving all single-word tiers while adding tokenized multi-word matching.
pub(crate) fn score_folded_name(n: &str, raw: Option<&str>, q: &str, initials: bool) -> Option<i32> {
    if q.is_empty() {
        return Some(0);
    }
    let short = (40 - n.chars().count() as i32).max(0);
    if n == q {
        return Some(1000);
    }
    if n.starts_with(q) {
        let rest = &n[q.len()..];
        if rest.starts_with('.') && rest.len() > 1 && !rest[1..].contains('.') {
            return Some(850 + short);
        }
        return Some(800 + short);
    }
    if let Some(_i) = n.match_indices(q).map(|(i, _)| i).find(|&i| is_word_start_at(n, raw, i)) {
        return Some(600 + short);
    }
    if let Some(i) = n.find(q) {
        return Some(400 - (i as i32).min(100) + short / 2);
    }
    if initials {
        let starts: Vec<char> = n.char_indices().filter(|(i, _)| is_word_start_at(n, raw, *i)).map(|(_, c)| c).collect();
        let mut it = starts.iter();
        if q.chars().all(|qc| it.any(|&c| c == qc)) && q.chars().count() >= 2 {
            return Some(300 + short / 2);
        }
    }
    if q.chars().any(char::is_whitespace) {
        let tokens: Vec<&str> = q.split_whitespace().collect();
        if tokens.len() >= 2 {
            let mut all_word_starts = true;
            let mut in_order = true;
            let mut prev_pos = 0usize;
            let mut ok = true;
            for (ti, tok) in tokens.iter().enumerate() {
                if let Some(pos) = n.match_indices(tok).map(|(i, _)| i).find(|&i| is_word_start_at(n, raw, i)) {
                    if ti > 0 && pos < prev_pos {
                        in_order = false;
                    }
                    prev_pos = pos;
                } else if tok.chars().count() >= 4
                    && let Some(pos) = n.find(tok)
                {
                    all_word_starts = false;
                    if ti > 0 && pos < prev_pos {
                        in_order = false;
                    }
                    prev_pos = pos;
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                let base = match (all_word_starts, in_order) {
                    (true, true) => 260,
                    (true, false) => 240,
                    (false, true) => 225,
                    (false, false) => 215,
                };
                return Some((base + short / 2).min(295));
            }
        }
        // Issue 2395 fallback: a query typed with spaces still finds a name written as one word.
        let want: Vec<char> = q.chars().filter(|c| !c.is_whitespace()).collect();
        if want.len() >= 2 {
            let mut flat: Vec<char> = Vec::new();
            let mut word_start: Vec<bool> = Vec::new();
            let mut after_separator = true;
            for c in n.chars() {
                if c.is_alphanumeric() {
                    flat.push(c);
                    word_start.push(after_separator);
                    after_separator = false;
                } else {
                    after_separator = true;
                }
            }
            if flat.windows(want.len()).enumerate().any(|(i, w)| word_start[i] && w == want.as_slice()) {
                return Some(200 + short / 2);
            }
        }
    }
    None
}
