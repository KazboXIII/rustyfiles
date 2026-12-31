//! End-to-end parity between cold, warm and refreshed indexes using actual directory entries.
#![cfg(windows)]

use rf_win::nameindex::Index;
use std::{fs, path::{Path, PathBuf}, sync::atomic::AtomicBool};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

fn compare(cold: &Index, warm: &Index, root: &Path) {
    let rank = |name: &str| Some(300 - name.len() as i32);
    for pattern in ["p", "po", "pos", "poster", "post", "POSTER", "*.psd", "po?ter*.png",
                    "a?b", "ışık", "forest", "cafe", "logo", "ext:psd", "poster ext:png", "wall", "未", "📷", "*"] {
        for scope in [None, Some(root)] {
            for cap in [1, 10, 3, 128] {
                assert_eq!(cold.search(pattern, scope, false, cap), warm.search(pattern, scope, false, cap),
                    "search {pattern:?} in {scope:?} ({cap})");
                let ordered = |ix: &Index| ix.search_ranked_entries(pattern, scope, true, false, cap, &rank);
                assert_eq!(ordered(cold), ordered(warm), "ranked {pattern:?} in {scope:?} ({cap})");
            }
        }
    }
}

#[test]
fn warm_search_preserves_matches_through_edits_and_compaction() {
    let path = std::env::temp_dir().join(format!("lf-index-smoke-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let temp = Fixture(path);
    let art = temp.0.join("Artwork");
    let alt = temp.0.join("Other");
    for dir in [&art, &alt] {
        fs::create_dir(dir).unwrap();
        for name in ["Poster Final.png", "Poster.PSD", "Poster Draft.psd", "a📷b", "Işık.png",
                    "ForestLogo.svg", "Café.jpg", "Wall.png", "未来.png"] {
            fs::write(dir.join(name), b"sample").unwrap();
        }
    }
    let cancel = AtomicBool::new(false);
    let mut cold = Index::build(&temp.0, &cancel);
    let file = temp.0.join("index.rfidx");
    cold.save(&file).unwrap();
    let mut warm = Index::load(&file).unwrap();
    warm.warm_search_accel();
    assert!(warm.accel_ready());
    let paths = |ix: &Index, q: &str| ix.search_tokenized_entries_cancellable(q, None, false, false, 100, &cancel)
        .unwrap().into_iter().map(|(_, path, _)| path).collect::<Vec<_>>();
    assert_eq!(paths(&warm, "artwork forest"), [art.join("ForestLogo.svg")]);
    assert_eq!(paths(&warm, "artwork poster ext:png"), [art.join("Poster Final.png")]);
    assert_eq!(paths(&warm, "artwork poster -ext:png").len(), 2);
    assert!(paths(&warm, "artwork revised").is_empty());
    compare(&cold, &warm, &art);
    let previous = warm.revision();
    fs::remove_file(art.join("Poster.PSD")).unwrap();
    fs::write(art.join("Poster New.psd"), b"x").unwrap();
    fs::write(art.join("Revised.png"), b"x").unwrap();
    for ix in [&mut cold, &mut warm] { ix.refresh_dirs(std::slice::from_ref(&art), &cancel); }
    assert_ne!(warm.revision(), previous);
    assert_eq!(paths(&warm, "artwork revised"), [art.join("Revised.png")]);
    compare(&cold, &warm, &art);
    let hits = warm.search("poster", Some(&art), false, 128).unwrap();
    assert!(hits.contains(&art.join("Poster New.psd")) && !hits.contains(&art.join("Poster.PSD")));
    warm.compact();
    cold.compact();
    warm.warm_search_accel();
    compare(&cold, &warm, &art);
    assert!(warm.search_cancellable("poster", None, false, 128, &AtomicBool::new(true)).unwrap().is_empty());
}
