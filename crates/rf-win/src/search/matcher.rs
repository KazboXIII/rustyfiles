//! Name matching for the searches: case-folded substrings, `*`/`?` globs and `ext:` words. Plain Rust, so the Linux build
//! uses this very file for its own walk (crates/rf-linux/src/search.rs) and both find the same names.

/// Case-folded for matching, through the shared search folding: dotless ı counts as i, the other
/// Turkish letters as their plain ones ("sarki" finds "Şarkı"), and Arabic vocalization, Tatweel
/// and decomposed names fold the way the folder filter folds them, so a name found there is found
/// here too.
pub(crate) fn fold(s: &str) -> Vec<char> {
    rf_core::entry::fold_search_chars(s)
}

pub(crate) enum Matcher {
    All,
    /// Folded characters plus optional lowercase ASCII bytes for zero-allocation ASCII matching.
    Substr { chars: Vec<char>, ascii: Option<Vec<u8>> },
    Glob { chars: Vec<char>, ascii: Option<Vec<u8>> },
    /// `ext:pdf` words in the text: the extension is one of those, and the name matches what the other words ask.
    Ext(Box<Matcher>, rf_core::namefilter::NameFilter),
}

impl Matcher {
    pub(crate) fn new(pattern: &str) -> Self {
        if rf_core::namefilter::has_ext_word(pattern) {
            let f = rf_core::namefilter::parse(pattern);
            return Matcher::Ext(Box::new(Matcher::new(&f.name)), f);
        }
        let p = fold(pattern.trim());
        if p.is_empty() {
            Matcher::All
        } else {
            let ascii = p.iter().all(char::is_ascii).then(|| p.iter().map(|&c| c as u8).collect());
            if p.iter().any(|&c| c == '*' || c == '?') {
                Matcher::Glob { chars: p, ascii }
            } else {
                Matcher::Substr { chars: p, ascii }
            }
        }
    }

    pub(crate) fn is_match(&self, name: &str) -> bool {
        match self {
            Matcher::All => true,
            Matcher::Substr { chars, ascii } => {
                if let Some(needle) = ascii
                    && name.is_ascii()
                {
                    return contains_ascii_ci(name.as_bytes(), needle);
                }
                with_folded_chars(name, |n| n.len() >= chars.len() && n.windows(chars.len()).any(|w| w == chars.as_slice()))
            }
            Matcher::Glob { chars, ascii } => {
                if let Some(pat) = ascii
                    && name.is_ascii()
                {
                    return glob_match_ascii_ci(pat, name.as_bytes());
                }
                with_folded_chars(name, |n| glob_match(chars, n))
            }
            Matcher::Ext(m, f) => f.ext_ok(name) && m.is_match(name),
        }
    }
}

/// Zero-allocation case-insensitive ASCII substring search (`needle` is already lowercase ASCII).
#[inline]
fn contains_ascii_ci(haystack: &[u8], needle: &[u8]) -> bool {
    let nlen = needle.len();
    if nlen == 0 {
        return true;
    }
    let hlen = haystack.len();
    if nlen > hlen {
        return false;
    }
    let first = needle[0];
    let last = needle[nlen - 1];
    let last_off = nlen - 1;
    let end = hlen - last_off;
    let mut i = 0;
    while i < end {
        if haystack[i].to_ascii_lowercase() == first
            && haystack[i + last_off].to_ascii_lowercase() == last
            && haystack[i..i + nlen].eq_ignore_ascii_case(needle)
        {
            return true;
        }
        i += 1;
    }
    false
}

/// Zero-allocation case-insensitive ASCII glob match (`p` is already lowercase ASCII).
#[inline]
fn glob_match_ascii_ci(p: &[u8], n: &[u8]) -> bool {
    let (mut pi, mut ni) = (0, 0);
    let (mut star, mut mark) = (usize::MAX, 0);
    while ni < n.len() {
        if pi < p.len() && p[pi] == b'*' {
            star = pi;
            mark = ni;
            pi += 1;
        } else if pi < p.len() && (p[pi] == b'?' || p[pi] == n[ni].to_ascii_lowercase()) {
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

/// Reuses a per-thread `Vec<char>` buffer when folding non-ASCII names so walks do not heap-allocate per file.
fn with_folded_chars<R>(name: &str, f: impl FnOnce(&[char]) -> R) -> R {
    thread_local! {
        static BUF: std::cell::RefCell<Vec<char>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    BUF.with(|buf| {
        let mut buf = buf.borrow_mut();
        buf.clear();
        if name.is_ascii() {
            buf.extend(name.bytes().map(|b| b.to_ascii_lowercase() as char));
        } else {
            buf.extend(fold(name));
        }
        f(&buf)
    })
}

/// `*` = any run (including empty), `?` = exactly one char. Iterative with backtracking.
pub(crate) fn glob_match(p: &[char], n: &[char]) -> bool {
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
