//! Upload > From a server: the saved servers, their libraries and folders,
//! and the download of a book or an audiobook onto the card.

use core::convert::Infallible;

use crate::{
    app::{
        i18n::t,
        remote::{DownloadChoice, DownloadedInto, RemoteLevel, RemoteView, REMOTE_ROWS_PER_PAGE},
        state::AppState,
        widgets::{
            footer::{
                back_action, back_only, draw_footer, draw_footer_paged, footer_hints, FooterKey,
            },
            header::draw_header,
            layout::{CONTENT_LEFT, CONTENT_WIDTH, FIRST_BASELINE},
            list::{
                draw_field, draw_list_row, draw_section_title, draw_tall_row, page_window,
                ROW_STEP, TALL_ROW_STEP,
            },
            progress::draw_progress_bar,
            text::draw_paragraph,
        },
    },
    orientation::OrientedFrameBuffer,
    regional::Locale,
    remote_library::{
        model::{size_label, EntryKind, RemoteEntry},
        RemoteError,
    },
};

/// Gap between the folder title and the first row.
const ROWS_BELOW_TITLE: i32 = 24;

pub fn render_remote_library(
    display: &mut OrientedFrameBuffer<'_>,
    state: &AppState,
) -> Result<(), Infallible> {
    let locale = state.regional.locale;
    let remote = &state.remote;
    draw_header(display, state, t(locale, "FROM A SERVER", "DAL SERVER"))?;
    match &remote.view {
        RemoteView::Loading => message(
            display,
            state,
            t(locale, "Loading\u{2026}", "Caricamento\u{2026}"),
            t(
                locale,
                "The reader is asking the server for the list.",
                "Il lettore sta chiedendo l'elenco al server.",
            ),
            String::new(),
        ),
        RemoteView::NoServers => message(
            display,
            state,
            t(locale, "No server saved", "Nessun server salvato"),
            t(
                locale,
                "Servers are added from the Wi-Fi page: open Upload > Wi-Fi here, open the page from a phone and choose the Servers tab. Jellyfin and Emby are supported, with an API key or a user and password.",
                "I server si aggiungono dalla pagina Wi-Fi: qui apri Carica > Wi-Fi, apri la pagina dal telefono e scegli la scheda Server. Funzionano Jellyfin ed Emby, con una chiave API oppure utente e password.",
            ),
            back_only(locale),
        ),
        RemoteView::Offline => message(
            display,
            state,
            t(locale, "No Wi-Fi connection", "Wi-Fi non collegato"),
            t(
                locale,
                "Connect the reader to a Wi-Fi network from Settings > Network, then try again.",
                "Collega il lettore a una rete Wi-Fi da Opzioni > Rete, poi riprova.",
            ),
            back_only(locale),
        ),
        RemoteView::Servers => {
            let rows_top = draw_section_title(
                display,
                state.display,
                FIRST_BASELINE,
                t(locale, "Choose a server", "Scegli un server"),
            )? - 10;
            for (index, server) in remote.servers.iter().enumerate() {
                draw_list_row(
                    display,
                    state.display,
                    rows_top + index as i32 * ROW_STEP,
                    &server.name,
                    server.kind.label(),
                    index == remote.server_selected,
                )?;
            }
            draw_footer(
                display,
                state,
                &footer_hints(
                    locale,
                    &[
                        (FooterKey::Select, t(locale, "OPEN", "APRI")),
                        (FooterKey::Boot, back_action(locale)),
                    ],
                ),
            )
        }
        RemoteView::Browse => match remote.current_level() {
            Some(level) => render_level(display, state, level),
            None => message(display, state, "", "", back_only(locale)),
        },
        RemoteView::Confirm(choice) => render_confirm(display, state, choice),
        RemoteView::Downloading { title, progress } => {
            let mut baseline = draw_section_title(display, state.display, FIRST_BASELINE, title)?;
            let body = state.display.body_style();
            if progress.files > 1 {
                let line = match locale {
                    Locale::English => format!("Track {} of {}", progress.file + 1, progress.files),
                    Locale::Italian => format!("Traccia {} di {}", progress.file + 1, progress.files),
                };
                baseline = draw_paragraph(
                    display,
                    &line,
                    CONTENT_LEFT,
                    baseline,
                    body,
                    CONTENT_WIDTH,
                    1,
                    6,
                )?;
            }
            draw_progress_bar(
                display,
                CONTENT_LEFT,
                baseline + 10,
                CONTENT_WIDTH,
                28,
                progress.percent().unwrap_or(0),
            )?;
            let amount = match progress.total {
                Some(total) => match locale {
                    Locale::English => {
                        format!("{} of {}", size_label(progress.received), size_label(total))
                    }
                    Locale::Italian => {
                        format!("{} di {}", size_label(progress.received), size_label(total))
                    }
                },
                None => size_label(progress.received),
            };
            draw_paragraph(
                display,
                &amount,
                CONTENT_LEFT,
                baseline + 80,
                body,
                CONTENT_WIDTH,
                1,
                6,
            )?;
            draw_footer(
                display,
                state,
                &footer_hints(locale, &[(FooterKey::Boot, t(locale, "CANCEL", "ANNULLA"))]),
            )
        }
        RemoteView::Done { title, into, files } => {
            let place = match into {
                DownloadedInto::Books => t(
                    locale,
                    "It is in Books: open it from the Library.",
                    "\u{00C8} in Books: lo apri dalla Libreria.",
                ),
                DownloadedInto::Audiobooks => t(
                    locale,
                    "It is in Audiobooks: play it from Audiobooks.",
                    "\u{00C8} in Audiobooks: lo ascolti da Audiolibri.",
                ),
            };
            let text = if *files > 1 {
                match locale {
                    Locale::English => format!("\u{201C}{title}\u{201D}, {files} files. {place}"),
                    Locale::Italian => format!("\u{00AB}{title}\u{00BB}, {files} file. {place}"),
                }
            } else {
                match locale {
                    Locale::English => format!("\u{201C}{title}\u{201D}. {place}"),
                    Locale::Italian => format!("\u{00AB}{title}\u{00BB}. {place}"),
                }
            };
            message(
                display,
                state,
                t(locale, "Downloaded", "Scaricato"),
                &text,
                footer_hints(locale, &[(FooterKey::Select, "OK")]),
            )
        }
        RemoteView::Failed(error) => {
            let (title, text) = describe_error(locale, error);
            message(
                display,
                state,
                title,
                &text,
                footer_hints(locale, &[(FooterKey::Select, "OK")]),
            )
        }
        RemoteView::Unsupported(format) => {
            let text = match locale {
                Locale::English => format!(
                    "This reader opens EPUB and TXT books and MP3 audiobooks, not {format}. Convert the file on the server or the computer first."
                ),
                Locale::Italian => format!(
                    "Questo lettore apre libri EPUB e TXT e audiolibri MP3, non {format}. Converti prima il file sul server o sul computer."
                ),
            };
            message(
                display,
                state,
                t(locale, "Format not supported", "Formato non supportato"),
                &text,
                footer_hints(locale, &[(FooterKey::Select, "OK")]),
            )
        }
    }
}

/// A title, a paragraph and a footer: every screen with nothing to choose.
fn message(
    display: &mut OrientedFrameBuffer<'_>,
    state: &AppState,
    title: &str,
    text: &str,
    footer: String,
) -> Result<(), Infallible> {
    let baseline = draw_section_title(display, state.display, FIRST_BASELINE, title)?;
    draw_paragraph(
        display,
        text,
        CONTENT_LEFT,
        baseline,
        state.display.body_style(),
        CONTENT_WIDTH,
        12,
        6,
    )?;
    draw_footer(display, state, &footer)
}

/// The detail line of a row: author, format, size, and whether it is
/// already on the card or cannot be opened.
fn row_detail(locale: Locale, entry: &RemoteEntry, on_card: bool) -> String {
    if entry.kind == EntryKind::Folder {
        return t(locale, "Folder", "Cartella").to_string();
    }
    let mut parts = Vec::new();
    if !entry.author.is_empty() {
        parts.push(entry.author.clone());
    }
    if !entry.format.is_empty() {
        parts.push(entry.format_label());
    }
    if let Some(size) = entry.size {
        parts.push(size_label(size));
    }
    if !entry.is_supported() {
        parts.push(t(locale, "not supported", "non supportato").to_string());
    } else if on_card {
        parts.push(t(locale, "on the card", "sulla scheda").to_string());
    }
    parts.join(" \u{00B7} ")
}

fn render_level(
    display: &mut OrientedFrameBuffer<'_>,
    state: &AppState,
    level: &RemoteLevel,
) -> Result<(), Infallible> {
    let locale = state.regional.locale;
    let preferences = state.display;
    draw_section_title(display, preferences, FIRST_BASELINE, &level.title)?;
    let rows_top = FIRST_BASELINE + ROWS_BELOW_TITLE;
    let count = level.row_count();
    if count == 0 {
        let text = if level.id.is_none() {
            t(
                locale,
                "This server has no library of books. In Jellyfin, add one from Dashboard > Libraries with the content type \u{201C}Books\u{201D}.",
                "Questo server non ha librerie di libri. In Jellyfin aggiungine una da Dashboard > Librerie con tipo di contenuto \u{00AB}Libri\u{00BB}.",
            )
        } else {
            t(
                locale,
                "This folder is empty.",
                "Questa cartella \u{00E8} vuota.",
            )
        };
        draw_paragraph(
            display,
            text,
            CONTENT_LEFT,
            rows_top + 30,
            preferences.body_style(),
            CONTENT_WIDTH,
            6,
            6,
        )?;
        return draw_footer(display, state, &back_only(locale));
    }
    let (first, end, page, pages) = page_window(level.selected, count, REMOTE_ROWS_PER_PAGE);
    for (slot, index) in (first..end).enumerate() {
        let top = rows_top + slot as i32 * TALL_ROW_STEP;
        let selected = index == level.selected;
        match level.row(index) {
            Some(row) => draw_tall_row(
                display,
                preferences,
                top,
                &row.entry.title,
                &row_detail(locale, &row.entry, row.on_card),
                if row.entry.kind == EntryKind::Folder {
                    "\u{203A}"
                } else {
                    ""
                },
                selected,
            )?,
            None => {
                let detail = match locale {
                    Locale::English => {
                        format!("{} MP3 tracks, into Audiobooks", level.track_count())
                    }
                    Locale::Italian => format!("{} tracce MP3, in Audiobooks", level.track_count()),
                };
                draw_tall_row(
                    display,
                    preferences,
                    top,
                    t(
                        locale,
                        "Download the whole audiobook",
                        "Scarica tutto l'audiolibro",
                    ),
                    &detail,
                    "",
                    selected,
                )?;
            }
        }
    }
    let action = match level.row(level.selected) {
        Some(row) if row.entry.kind == EntryKind::Folder => t(locale, "OPEN", "APRI"),
        Some(row) if !row.entry.is_supported() => t(locale, "WHY", "PERCH\u{00C9}"),
        _ => t(locale, "DOWNLOAD", "SCARICA"),
    };
    let more = level.next_start.is_some();
    draw_footer_paged(
        display,
        state,
        &footer_hints(
            locale,
            &[
                (FooterKey::Select, action),
                (FooterKey::Boot, back_action(locale)),
            ],
        ),
        // With more rows still on the server the count is not known yet.
        (!more).then_some((page, pages)),
    )
}

fn render_confirm(
    display: &mut OrientedFrameBuffer<'_>,
    state: &AppState,
    choice: &DownloadChoice,
) -> Result<(), Infallible> {
    let locale = state.regional.locale;
    let preferences = state.display;
    let mut baseline = draw_section_title(display, preferences, FIRST_BASELINE, choice.title())?;
    match choice {
        DownloadChoice::Entry(entry) => {
            if !entry.author.is_empty() {
                baseline = draw_field(
                    display,
                    preferences,
                    baseline,
                    t(locale, "Author", "Autore"),
                    &entry.author,
                )?;
            }
            baseline = draw_field(
                display,
                preferences,
                baseline,
                t(locale, "Format", "Formato"),
                &entry.format_label(),
            )?;
            if let Some(size) = entry.size {
                baseline = draw_field(
                    display,
                    preferences,
                    baseline,
                    t(locale, "Size", "Dimensione"),
                    &size_label(size),
                )?;
            }
            let into = if entry.kind == EntryKind::Audio {
                "Audiobooks"
            } else {
                "Books"
            };
            baseline = draw_field(
                display,
                preferences,
                baseline,
                t(locale, "Goes into", "Va in"),
                into,
            )?;
        }
        DownloadChoice::Folder { title, .. } => {
            let tracks = state
                .remote
                .current_level()
                .map_or(0, RemoteLevel::track_count);
            let count = if state
                .remote
                .current_level()
                .is_some_and(|level| level.next_start.is_some())
            {
                format!("{tracks}+")
            } else {
                tracks.to_string()
            };
            baseline = draw_field(
                display,
                preferences,
                baseline,
                t(locale, "MP3 tracks", "Tracce MP3"),
                &count,
            )?;
            baseline = draw_field(
                display,
                preferences,
                baseline,
                t(locale, "Goes into", "Va in"),
                &format!("Audiobooks/{title}"),
            )?;
        }
    }
    draw_paragraph(
        display,
        t(
            locale,
            "A file with the same name already on the card is kept: the new one gets a number. The reader stays awake until the download ends; BOOT cancels it.",
            "Un file con lo stesso nome gi\u{00E0} sulla scheda resta com'\u{00E8}: il nuovo prende un numero. Il lettore resta acceso fino alla fine del download; BOOT lo annulla.",
        ),
        CONTENT_LEFT,
        baseline + 10,
        preferences.body_style(),
        CONTENT_WIDTH,
        6,
        6,
    )?;
    draw_footer(
        display,
        state,
        &footer_hints(
            locale,
            &[
                (FooterKey::Select, t(locale, "DOWNLOAD", "SCARICA")),
                (FooterKey::Boot, back_action(locale)),
            ],
        ),
    )
}

/// Title and explanation of a failure, with what to do about it.
#[must_use]
pub fn describe_error(locale: Locale, error: &RemoteError) -> (&'static str, String) {
    let it = locale == Locale::Italian;
    let pick = |en: &str, it_text: &str| {
        if it {
            it_text.to_string()
        } else {
            en.to_string()
        }
    };
    match error {
        RemoteError::Offline => (
            t(locale, "No Wi-Fi connection", "Wi-Fi non collegato"),
            pick(
                "Connect the reader to a Wi-Fi network from Settings > Network.",
                "Collega il lettore a una rete Wi-Fi da Opzioni > Rete.",
            ),
        ),
        RemoteError::MissingCredentials => (
            t(locale, "No account saved", "Manca l'account"),
            pick(
                "This server needs a user and password or an API key: add them from the Wi-Fi page, Servers tab.",
                "Questo server chiede utente e password o una chiave API: aggiungili dalla pagina Wi-Fi, scheda Server.",
            ),
        ),
        RemoteError::Unauthorized => (
            t(locale, "Access refused", "Accesso rifiutato"),
            pick(
                "The server refused the user, password or API key saved for it. Correct them from the Wi-Fi page, Servers tab.",
                "Il server ha rifiutato utente, password o chiave API salvati. Correggili dalla pagina Wi-Fi, scheda Server.",
            ),
        ),
        RemoteError::Forbidden => (
            t(locale, "Download not allowed", "Download non consentito"),
            pick(
                "The server does not let this account download. In Jellyfin: Dashboard > Users > the user > \u{201C}Allow media downloading\u{201D}.",
                "Il server non consente il download a questo account. In Jellyfin: Dashboard > Utenti > l'utente > \u{00AB}Consenti il download dei contenuti multimediali\u{00BB}.",
            ),
        ),
        RemoteError::NotFound => (
            t(locale, "Not found", "Non trovato"),
            pick(
                "The server no longer has it. Go back and open the list again.",
                "Il server non ce l'ha pi\u{00F9}. Torna indietro e riapri l'elenco.",
            ),
        ),
        RemoteError::UntrustedCertificate(_) => (
            t(locale, "Unknown certificate", "Certificato sconosciuto"),
            pick(
                "The server's HTTPS certificate is not one the reader can check, as with most home servers. On the Wi-Fi page, Servers tab, choose Test and then Trust for this server.",
                "Il certificato HTTPS del server non \u{00E8} verificabile, come per molti server di casa. Dalla pagina Wi-Fi, scheda Server, scegli Prova e poi Fidati per questo server.",
            ),
        ),
        RemoteError::CertificateChanged(_) => (
            t(locale, "Certificate changed", "Certificato cambiato"),
            pick(
                "The server shows a different certificate from the one trusted. If you renewed it yourself, trust the new one from the Wi-Fi page; otherwise someone may be pretending to be the server.",
                "Il server mostra un certificato diverso da quello fidato. Se l'hai rinnovato tu, fidati del nuovo dalla pagina Wi-Fi; altrimenti qualcuno potrebbe fingersi il server.",
            ),
        ),
        RemoteError::Status(status) => (
            t(locale, "Server error", "Errore del server"),
            if it {
                format!("Il server ha risposto con un errore (HTTP {status}). Riprova pi\u{00F9} tardi.")
            } else {
                format!("The server answered with an error (HTTP {status}). Try again later.")
            },
        ),
        RemoteError::Network(_) => (
            t(locale, "No answer", "Nessuna risposta"),
            pick(
                "The server does not answer. Check that it is on and that its address on the Wi-Fi page is right.",
                "Il server non risponde. Controlla che sia acceso e che l'indirizzo nella pagina Wi-Fi sia giusto.",
            ),
        ),
        RemoteError::Parse(_) => (
            t(locale, "Unexpected answer", "Risposta inattesa"),
            pick(
                "The server answered in a way the reader does not understand. Is the address that of a Jellyfin or Emby server?",
                "Il server ha risposto in modo inatteso. L'indirizzo \u{00E8} davvero quello di un server Jellyfin o Emby?",
            ),
        ),
        RemoteError::TooLarge => (
            t(locale, "Too large", "Troppo grande"),
            pick(
                "The list or the audiobook is too large for the reader.",
                "L'elenco o l'audiolibro \u{00E8} troppo grande per il lettore.",
            ),
        ),
        RemoteError::NoSpace { needed, free } => (
            t(locale, "Card full", "Scheda piena"),
            if it {
                format!(
                    "Servono {} e sulla scheda ne restano {}. Libera spazio da Opzioni > File o dal computer.",
                    size_label(*needed),
                    size_label(*free)
                )
            } else {
                format!(
                    "It needs {} and the card has {} left. Free some space from Settings > Files or a computer.",
                    size_label(*needed),
                    size_label(*free)
                )
            },
        ),
        RemoteError::Card(_) => (
            t(locale, "Card write failed", "Scrittura non riuscita"),
            pick(
                "The file could not be written to the card. Nothing half-written was left there.",
                "Non \u{00E8} stato possibile scrivere il file sulla scheda. Non \u{00E8} rimasto nulla a met\u{00E0}.",
            ),
        ),
        RemoteError::Cancelled => (
            t(locale, "Cancelled", "Annullato"),
            pick(
                "The download was stopped. Nothing half-written was left on the card.",
                "Il download \u{00E8} stato interrotto. Sulla scheda non \u{00E8} rimasto nulla a met\u{00E0}.",
            ),
        ),
    }
}
