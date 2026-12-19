//! Studio chooses a view once on entry. Evaluate only the metadata the listing
//! already supplied, never thumbnail providers or the contents of subfolders.
use super::{Entry, GridStyle, ViewMode, icons, t};

/// The other saved views use 0..=5. Store the intent separately from the
/// current result so the next visit can adapt without losing a custom sort.
pub(super) const SAVED_VIEW: u8 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Artwork(u8),
    ContactSheet,
    Folders,
    Library,
    Project,
    Details,
    Downloads,
}

impl Layout {
    pub(super) fn view(self) -> (ViewMode, GridStyle, Option<u8>) {
        match self {
            Self::Artwork(size) => (ViewMode::Grid, GridStyle::Tiles, Some(size)),
            Self::ContactSheet => (ViewMode::Grid, GridStyle::Tiles, Some(2)),
            Self::Folders => (ViewMode::Grid, GridStyle::Tiles, None),
            Self::Library => (ViewMode::Grid, GridStyle::List, None),
            Self::Project => (ViewMode::Grid, GridStyle::Cards, None),
            Self::Details | Self::Downloads => (ViewMode::Details, GridStyle::Tiles, None),
        }
    }

    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Artwork(_) => t!("Uyarlanabilir · Tasarımlar ve medya için ızgara"),
            Self::ContactSheet => t!("Uyarlanabilir · Büyük koleksiyonlar için sık ızgara"),
            Self::Folders => t!("Uyarlanabilir · Klasör kartları"),
            Self::Library => t!("Uyarlanabilir · Çok sayıda klasör için liste"),
            Self::Project => t!("Uyarlanabilir · Karma projeler için kartlar"),
            Self::Details => t!("Uyarlanabilir · Dosya ayrıntıları"),
            Self::Downloads => t!("Uyarlanabilir · İndirilenler için ayrıntılar"),
        }
    }
}

fn artwork(ext: &str) -> bool {
    matches!(icons::category_for_ext(ext), icons::Category::Image | icons::Category::Video)
        || rf_win::design::is_design_ext(ext)
        || matches!(ext,
            "psb" | "indd" | "idml" | "af" | "afdesign" | "afphoto" | "afpub" | "aftemplate"
            | "blend" | "max" | "ma" | "mb" | "c4d" | "fbx" | "usd" | "usdc" | "usda" | "usdz"
            | "glb" | "gltf" | "3mf" | "stl" | "hdr" | "dds" | "tga" | "raf" | "orf" | "rw2")
}

pub(super) fn choose(entries: &[Entry], thumbnails: bool) -> Layout {
    // Spread the sample over the listing. The first batch alone can easily be
    // all directories, or all one format in a library of paired files.
    let stride = entries.len().div_ceil(2048).max(1);
    let (mut dirs, mut files, mut art, mut companions) = (0, 0, 0, 0);
    for (i, chunk) in entries.chunks(stride).enumerate() {
        // Rotate the offset so a run of RAW + XMP pairs can't yield only XMP.
        let entry = &chunk[i % chunk.len()];
        if entry.is_hidden() || entry.is_system() || entry.name.starts_with("._")
            || entry.name.eq_ignore_ascii_case("desktop.ini") || entry.name.eq_ignore_ascii_case("thumbs.db") {
            continue;
        }
        if entry.is_dir() {
            dirs += 1;
            continue;
        }
        let ext = &*entry.ext;
        if matches!(ext, "xmp" | "aae" | "thm" | "lrv" | "pek" | "cfa" | "blend1" | "blend2" | "idlk") {
            continue;
        }
        files += 1;
        if artwork(ext) {
            art += 1;
        } else if matches!(ext, "pdf" | "ttf" | "otf" | "ttc" | "woff" | "woff2" | "ase" | "aco" | "cube" | "abr") {
            companions += 1;
        }
    }
    // An album tree with a single cover should still be easy to navigate.
    if dirs > 0 && dirs >= files * 2 {
        return if dirs >= 48 { Layout::Library } else { Layout::Folders };
    }
    if !thumbnails || files == 0 {
        return Layout::Details;
    }
    // Count fonts, swatches and proofs as supporting assets only alongside
    // artwork. A folder of invoices, or a repo with one logo, stays in Details.
    if art * 4 >= files && art * 2 + companions > files {
        return match files {
            1..=4 => Layout::Artwork(5),
            5..=12 => Layout::Artwork(4),
            13..=59 => Layout::Artwork(3),
            _ => Layout::ContactSheet,
        };
    }
    if (art > 0 && art * 3 >= files) || (dirs > 0 && dirs >= files) {
        return Layout::Project;
    }
    Layout::Details
}

#[cfg(test)]
mod tests {
    use super::*;
    use rf_core::EntryKind;

    fn file(name: &str) -> Entry { Entry::new(name, EntryKind::File, 1, 0, 0, 0) }
    fn folder() -> Entry { Entry::new("Assets", EntryKind::Dir, 0, 0, 0, 0) }

    #[test]
    fn studio_recognizes_small_design_and_capture_folders() {
        for name in ["Main.PSB", "icon.AI", "Board.fig", "Scene.blend", "edit.aep", "proof.afdesign", "render.EXR", "raw.CR3"] {
            assert_eq!(choose(&[file(name)], true), Layout::Artwork(5), "{name}");
        }
        assert_eq!(choose(&[file("hero.nef"), file("hero.xmp"), file("._hero.nef"), file("Thumbs.db")], true), Layout::Artwork(5));
        assert_eq!(choose(&[file("logo.svg"), file("brand.otf"), file("proof.pdf"), file("colors.ase")], true), Layout::Artwork(5));
    }

    #[test]
    fn studio_scales_collections_and_uses_the_whole_listing() {
        assert_eq!(choose(&vec![file("a.jpg"); 9], true), Layout::Artwork(4));
        assert_eq!(choose(&vec![file("a.jpg"); 32], true), Layout::Artwork(3));
        let mut large = vec![file("a.csv"); 2048];
        large.extend(vec![file("shot.mov"); 6144]);
        assert_eq!(choose(&large, true), Layout::ContactSheet);
        let pairs = [file("image.xmp"), file("image.dng")].into_iter().cycle().take(4096).collect::<Vec<_>>();
        assert_eq!(choose(&pairs, true), Layout::ContactSheet);
    }

    #[test]
    fn studio_distinguishes_project_roots_from_folder_libraries() {
        assert_eq!(choose(&[folder(), folder(), file("cover.jpg")], true), Layout::Folders);
        assert_eq!(choose(&vec![folder(); 64], true), Layout::Library);
        assert_eq!(choose(&[folder(), file("poster.psd"), file("brief.docx"), file("files.zip")], true), Layout::Project);
        assert_eq!(Layout::Project.view().1, GridStyle::Cards);
        assert_eq!(Layout::Library.view().1, GridStyle::List);
    }

    #[test]
    fn studio_details_are_stable_without_useful_previews() {
        assert_eq!(choose(&[], true), Layout::Details);
        assert_eq!(choose(&[file("invoice.pdf"), file("budget.xlsx"), file("brief.pdf")], true), Layout::Details);
        assert_eq!(choose(&[file("logo.png"), file("Cargo.toml"), file("main.rs"), file("lib.rs")], true), Layout::Details);
        assert_eq!(choose(&[file("still.psd")], false), Layout::Details);
        assert_eq!(Layout::Downloads.view().0, ViewMode::Details);
    }
}
