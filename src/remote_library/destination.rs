//! Where a downloaded file goes on the card, and under which name.
//!
//! Books go into `Books`, audiobooks into `Audiobooks`: a single MP3 as a
//! file, several tracks in a folder named after the title, exactly as the
//! libraries expect them when copied from a computer. A name already taken
//! is never overwritten: the new file becomes `name (2).ext`.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use super::model::{EntryKind, RemoteEntry};
use crate::sd_layout::{AUDIOBOOKS_FOLDER, BOOKS_FOLDER};

/// Longest name given to a file or folder, in characters: FAT allows 255,
/// but the whole path has to stay workable for the Reader's caches.
const MAX_NAME_CHARS: usize = 120;

/// `name` as FAT stores it: characters FAT forbids become `_`, no trailing
/// dot or space, at most [`MAX_NAME_CHARS`] with the extension kept.
#[must_use]
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|character| {
            if character.is_control() || "\\/:*?\"<>|".contains(character) {
                '_'
            } else {
                character
            }
        })
        .collect();
    let cleaned = cleaned.trim();
    let (stem, extension) = match cleaned.rsplit_once('.') {
        Some((stem, extension))
            if !stem.is_empty() && !extension.is_empty() && extension.chars().count() <= 5 =>
        {
            (stem, Some(extension))
        }
        _ => (cleaned, None),
    };
    let room = MAX_NAME_CHARS - extension.map_or(0, |extension| extension.chars().count() + 1);
    let mut stem: String = stem.chars().take(room).collect();
    while stem.ends_with(['.', ' ']) {
        stem.pop();
    }
    if stem.is_empty() {
        stem.push_str("download");
    }
    match extension {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem,
    }
}

fn is_free(path: &Path) -> bool {
    fs::metadata(path).is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

/// `dir/name`, or `dir/stem (2).ext`, `(3)`... when taken.
#[must_use]
pub fn free_file_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = dir.join(name);
    if is_free(&path) {
        return Some(path);
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    (2..100)
        .map(|number| dir.join(format!("{stem} ({number}){extension}")))
        .find(|candidate| is_free(candidate))
}

/// `dir/name`, or `dir/name (2)`... for a folder, whose name has no
/// extension even with a dot in it (`Vol. 1`).
#[must_use]
pub fn free_folder_path(dir: &Path, name: &str) -> Option<PathBuf> {
    std::iter::once(dir.join(name))
        .chain((2..100).map(|number| dir.join(format!("{name} ({number})"))))
        .find(|candidate| is_free(candidate))
}

/// The folder a downloaded entry goes into, under the card's `root`.
#[must_use]
pub fn library_folder(root: &Path, kind: EntryKind) -> PathBuf {
    match kind {
        EntryKind::Audio => root.join(AUDIOBOOKS_FOLDER),
        EntryKind::Book | EntryKind::Folder => root.join(BOOKS_FOLDER),
    }
}

/// Whether the card already has a file by this entry's name in its
/// library, or a folder by its title for a folder of tracks: shown as "on
/// the card" in the list.
#[must_use]
pub fn is_on_card(root: &Path, entry: &RemoteEntry) -> bool {
    match entry.kind {
        EntryKind::Folder => !is_free(&root.join(AUDIOBOOKS_FOLDER).join(safe_name(&entry.title))),
        EntryKind::Book | EntryKind::Audio => {
            !is_free(&library_folder(root, entry.kind).join(safe_name(&entry.file_name)))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::remote_library::tests::temp_dir;

    #[test]
    fn names_are_made_safe_for_fat() {
        assert_eq!(safe_name("Dune: Messiah?.epub"), "Dune_ Messiah_.epub");
        assert_eq!(safe_name("  Il nome della rosa.  "), "Il nome della rosa");
        assert_eq!(safe_name("a/b\\c.mp3"), "a_b_c.mp3");
        assert_eq!(safe_name("..."), "download");
        assert_eq!(safe_name(""), "download");
        let long = format!("{}.epub", "x".repeat(400));
        let safe = safe_name(&long);
        assert_eq!(safe.chars().count(), MAX_NAME_CHARS);
        assert!(safe.ends_with(".epub"));
        assert_eq!(
            safe_name(&format!("{}à", "è".repeat(200))).chars().count(),
            MAX_NAME_CHARS
        );
    }

    #[test]
    fn taken_names_get_a_number_and_nothing_is_overwritten() {
        let dir = temp_dir("names");
        assert_eq!(
            free_file_path(&dir, "Dune.epub"),
            Some(dir.join("Dune.epub"))
        );
        fs::write(dir.join("Dune.epub"), "x").unwrap();
        assert_eq!(
            free_file_path(&dir, "Dune.epub"),
            Some(dir.join("Dune (2).epub"))
        );
        fs::write(dir.join("Dune (2).epub"), "x").unwrap();
        assert_eq!(
            free_file_path(&dir, "Dune.epub"),
            Some(dir.join("Dune (3).epub"))
        );
        fs::create_dir(dir.join("Vol. 1")).unwrap();
        assert_eq!(
            free_folder_path(&dir, "Vol. 1"),
            Some(dir.join("Vol. 1 (2)"))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn entries_already_on_the_card_are_recognised() {
        let root = temp_dir("oncard");
        fs::create_dir_all(root.join("Books")).unwrap();
        fs::create_dir_all(root.join("Audiobooks/Dune_ Parte 1")).unwrap();
        fs::write(root.join("Books/Dune.epub"), "x").unwrap();
        let mut entry = RemoteEntry {
            id: "1".into(),
            title: "Dune".into(),
            author: String::new(),
            kind: EntryKind::Book,
            file_name: "Dune.epub".into(),
            format: "epub".into(),
            ..RemoteEntry::default()
        };
        assert!(is_on_card(&root, &entry));
        entry.kind = EntryKind::Audio;
        assert!(!is_on_card(&root, &entry));
        entry.kind = EntryKind::Folder;
        entry.title = "Dune: Parte 1".into();
        assert!(is_on_card(&root, &entry));
        fs::remove_dir_all(root).unwrap();
    }
}
