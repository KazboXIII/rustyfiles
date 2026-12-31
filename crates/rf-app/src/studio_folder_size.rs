use rf_core::attrs;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::{Weak, atomic::{AtomicU64, Ordering::Relaxed}};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Total {
    Complete(u64),
    Partial(u64),
    Unavailable,
}

pub(super) fn skip(attributes: u32) -> bool {
    attributes & (attrs::REPARSE_POINT | attrs::OFFLINE | attrs::RECALL_ON_OPEN | attrs::RECALL_ON_DATA_ACCESS) != 0
}

// The shared on-disk counter opens some files to probe compression and silently
// skips failed listings. Details needs a logical total that can be marked partial.
// On Windows DirEntry metadata comes from the listing, without opening the file.
pub(super) fn measure(root: &Path, progress: &Weak<AtomicU64>) -> Total {
    let mut pending = vec![root.to_path_buf()];
    let mut bytes = 0u64;
    let mut partial = false;
    while let Some(dir) = pending.pop() {
        if progress.strong_count() == 0 { return Total::Unavailable; }
        // Recheck before descent, including the root (Home may only know its name).
        let entries = std::fs::symlink_metadata(&dir).ok()
            .filter(|m| m.is_dir() && !skip(m.file_attributes()))
            .and_then(|_| std::fs::read_dir(&dir).ok());
        let Some(entries) = entries else {
            if dir == root { return Total::Unavailable; }
            partial = true;
            continue;
        };
        for (index, entry) in entries.enumerate() {
            if progress.strong_count() == 0 { return Total::Unavailable; }
            if index > 0 && index % 512 == 0 && let Some(value) = progress.upgrade() {
                value.store(bytes, Relaxed);
            }
            let Ok(entry) = entry else { partial = true; continue };
            let Ok(meta) = entry.metadata() else { partial = true; continue };
            if skip(meta.file_attributes()) {
                partial = true;
            } else if meta.is_dir() {
                pending.push(entry.path());
            } else {
                bytes = bytes.saturating_add(meta.len());
            }
        }
        if let Some(value) = progress.upgrade() { value.store(bytes, Relaxed); }
    }
    if partial { Total::Partial(bytes) } else { Total::Complete(bytes) }
}

#[cfg(test)]
mod tests {
    use super::{measure, skip, Total};
    use rf_core::attrs;
    use std::sync::{Arc, atomic::AtomicU64};

    #[test]
    fn links_and_recall_attributes_are_skipped_even_on_directories() {
        for flag in [attrs::REPARSE_POINT, attrs::OFFLINE, attrs::RECALL_ON_OPEN, attrs::RECALL_ON_DATA_ACCESS] {
            assert!(skip(flag));
            assert!(skip(flag | attrs::DIRECTORY));
        }
        assert!(!skip(attrs::DIRECTORY | attrs::HIDDEN));
        assert!(!skip(attrs::COMPRESSED));
    }

    #[test]
    fn logical_size_includes_descendants_and_distinguishes_empty_missing_and_cancelled() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = std::env::temp_dir().join(format!("rf-inspector-size-{}", std::process::id()));
        let progress = Arc::new(AtomicU64::new(0));
        let request = Arc::downgrade(&progress);
        std::fs::create_dir(&root).unwrap();
        assert_eq!(measure(&root, &request), Total::Complete(0));
        let sub = root.join("sub");
        assert_eq!(measure(&sub, &request), Total::Unavailable);
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(root.join("a"), b"123").unwrap();
        std::fs::write(sub.join("b"), b"4567").unwrap();
        assert_eq!(measure(&root, &request), Total::Complete(7));
        // A local fixture with the offline bit needs no cloud sync provider.
        std::fs::OpenOptions::new().write(true).create_new(true).attributes(attrs::OFFLINE)
            .open(sub.join("offline")).unwrap().set_len(100).unwrap();
        assert_eq!(measure(&root, &request), Total::Partial(7));
        drop(progress);
        assert_eq!(measure(&root, &request), Total::Unavailable);
        std::fs::remove_dir_all(root).unwrap();
    }
}
