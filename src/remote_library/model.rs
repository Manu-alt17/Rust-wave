//! What a server lists, the same for every kind of server, so the reader
//! has one screen for all of them.

/// Formats the firmware opens.
const BOOK_FORMATS: [&str; 2] = ["epub", "txt"];
const AUDIO_FORMATS: [&str; 1] = ["mp3"];

/// What an entry of a server's list is.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EntryKind {
    /// A library, a folder, a collection: opens to another list.
    #[default]
    Folder,
    /// One book file.
    Book,
    /// One audio file: an audiobook on its own, or a track of one.
    Audio,
}

/// One row of a server's list.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemoteEntry {
    /// The server's id for it: what the reader sends back to open or
    /// download it.
    pub id: String,
    pub title: String,
    /// Author, or empty.
    pub author: String,
    pub kind: EntryKind,
    /// The file name on the server, when known: the name it gets on the
    /// card.
    pub file_name: String,
    /// Lower-case extension (`epub`, `mp3`...), empty for folders.
    pub format: String,
    /// Bytes, when the server says.
    pub size: Option<u64>,
    /// The server's tag for the entry's cover picture, empty when it has
    /// none. It changes when the picture does, so it also keys caches.
    pub cover: String,
    /// Year of publication, when known.
    pub year: Option<u32>,
    /// Narrator of an audiobook, or empty.
    pub narrator: String,
}

impl RemoteEntry {
    /// Whether the firmware can open it once downloaded. Folders always
    /// open.
    #[must_use]
    pub fn is_supported(&self) -> bool {
        match self.kind {
            EntryKind::Folder => true,
            EntryKind::Book => BOOK_FORMATS.contains(&self.format.as_str()),
            EntryKind::Audio => AUDIO_FORMATS.contains(&self.format.as_str()),
        }
    }

    /// The format in capitals for the list (`EPUB`, `MP3`), empty for a
    /// folder.
    #[must_use]
    pub fn format_label(&self) -> String {
        self.format.to_ascii_uppercase()
    }
}

/// Everything the server tells about one entry, for its detail card.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemoteDetails {
    pub entry: RemoteEntry,
    /// The description, as plain text.
    pub overview: String,
    pub genres: Vec<String>,
    pub authors: Vec<String>,
    pub narrators: Vec<String>,
    /// Running time of an audio file.
    pub runtime_seconds: Option<u64>,
}

/// One page of a list, as the server returned it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemotePage {
    pub entries: Vec<RemoteEntry>,
    /// Where the next page starts, or `None` at the end.
    pub next_start: Option<usize>,
}

/// The extension of `name`, lower-case, or empty.
#[must_use]
pub fn extension_of(name: &str) -> String {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match file.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
            extension.to_ascii_lowercase()
        }
        _ => String::new(),
    }
}

/// The last component of a server-side path, whichever separator it uses
/// (Jellyfin on Windows reports `D:\Libri\x.epub`).
#[must_use]
pub fn file_name_of(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or("")
}

/// A description as plain text: servers pass on the HTML of the book's
/// own blurb. Tags go, paragraphs and line breaks become new lines, the
/// common entities are decoded and runs of blanks shrink to one.
#[must_use]
pub fn plain_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[open + 1..open + close]
            .trim_start_matches('/')
            .to_ascii_lowercase();
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        if matches!(name, "br" | "p" | "div" | "li" | "h1" | "h2" | "h3" | "h4") {
            text.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    text.push_str(rest);
    let text = text
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&rsquo;", "\u{2019}")
        .replace("&lsquo;", "\u{2018}")
        .replace("&ldquo;", "\u{201c}")
        .replace("&rdquo;", "\u{201d}")
        .replace("&hellip;", "\u{2026}")
        .replace("&mdash;", "\u{2014}")
        .replace("&ndash;", "\u{2013}")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines.join("\n")
}

/// Human-readable size for the list: `850 KB`, `12.4 MB`.
#[must_use]
pub fn size_label(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= 10 * MB {
        format!("{} MB", bytes / MB)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else {
        format!("{} KB", bytes.div_ceil(KB).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: EntryKind, format: &str) -> RemoteEntry {
        RemoteEntry {
            id: "1".into(),
            title: "t".into(),
            author: String::new(),
            kind,
            file_name: String::new(),
            format: format.into(),
            ..RemoteEntry::default()
        }
    }

    #[test]
    fn only_formats_the_firmware_opens_are_supported() {
        assert!(entry(EntryKind::Book, "epub").is_supported());
        assert!(entry(EntryKind::Book, "txt").is_supported());
        assert!(!entry(EntryKind::Book, "pdf").is_supported());
        assert!(!entry(EntryKind::Book, "mobi").is_supported());
        assert!(entry(EntryKind::Audio, "mp3").is_supported());
        assert!(!entry(EntryKind::Audio, "m4b").is_supported());
        assert!(!entry(EntryKind::Audio, "epub").is_supported());
        assert!(entry(EntryKind::Folder, "").is_supported());
    }

    #[test]
    fn names_and_extensions_from_server_paths() {
        assert_eq!(extension_of("/media/libri/Il Gattopardo.EPUB"), "epub");
        assert_eq!(extension_of(r"D:\Audio\01 - Capitolo.mp3"), "mp3");
        assert_eq!(extension_of("/media/.hidden"), "");
        assert_eq!(extension_of("senza estensione"), "");
        assert_eq!(file_name_of(r"D:\Libri\Dune.epub"), "Dune.epub");
        assert_eq!(file_name_of("/books/Dune/"), "Dune");
    }

    #[test]
    fn descriptions_lose_their_html() {
        assert_eq!(
            plain_text(
                "<p>Un  <i>romanzo</i> &amp; altro.</p><p>Secondo&nbsp;paragrafo&hellip;</p>"
            ),
            "Un romanzo & altro.\nSecondo paragrafo\u{2026}"
        );
        assert_eq!(plain_text("Riga uno<br/>Riga due"), "Riga uno\nRiga due");
        assert_eq!(plain_text("testo semplice"), "testo semplice");
        assert_eq!(plain_text("tronco <b"), "tronco");
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(size_label(300), "1 KB");
        assert_eq!(size_label(850 * 1024), "850 KB");
        assert_eq!(size_label(1_300_000), "1.2 MB");
        assert_eq!(size_label(120 * 1024 * 1024), "120 MB");
        assert_eq!(size_label(3 * 1024 * 1024 * 1024), "3.0 GB");
    }
}
