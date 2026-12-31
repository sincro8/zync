//! How Drive names become file names (`docs/02-arquitetura.md`, "Regras de nome").

use crate::config::DocsMode;
use crate::drive::mime;

/// Linux `NAME_MAX`, in bytes.
pub const MAX_NAME_BYTES: usize = 255;
/// Name for items whose Drive name is empty. Mount names are not translated (ADR 0007).
pub const UNTITLED: &str = "(sem nome)";
/// `/` is legal in Drive names; it becomes DIVISION SLASH (U+2215).
const SLASH_REPLACEMENT: char = '\u{2215}';
/// Extensions longer than this are treated as part of the stem.
const MAX_EXTENSION_BYTES: usize = 16;

/// File name for a Drive item, before duplicates are numbered.
pub fn base_name(remote: &str, mime_type: &str, docs_mode: DocsMode) -> String {
    let mut name: String = remote
        .chars()
        .filter(|c| *c != '\0')
        .map(|c| if c == '/' { SLASH_REPLACEMENT } else { c })
        .collect();
    if name.is_empty() {
        name = UNTITLED.to_owned();
    } else if name == "." || name == ".." {
        // ONE DOT LEADER (U+2024) keeps the look without meaning "this/parent directory".
        name = name.replace('.', "\u{2024}");
    }
    if let Some(extension) = doc_extension(mime_type, docs_mode) {
        name.push_str(extension);
    }
    fit(&name, "")
}

/// `name` with ` (n)` before the extension: `relatorio (2).pdf`.
pub fn numbered(name: &str, n: usize) -> String {
    fit(name, &format!(" ({n})"))
}

/// Extension added to native Google files (`docs/07-drive-api.md`).
pub fn doc_extension(mime_type: &str, docs_mode: DocsMode) -> Option<&'static str> {
    let (shortcut, export) = match mime_type {
        mime::DOCUMENT => (".gdoc", ".docx"),
        mime::SPREADSHEET => (".gsheet", ".xlsx"),
        mime::PRESENTATION => (".gslides", ".pptx"),
        mime::DRAWING => (".gdraw", ".png"),
        // Forms have no export: always a shortcut.
        mime::FORM => (".gform", ".gform"),
        _ => return None,
    };
    Some(match docs_mode {
        DocsMode::Shortcut => shortcut,
        DocsMode::Export => export,
    })
}

/// Drive name for a file name chosen locally: a Google Docs file drops the extension the
/// mount adds (`Plano.gdoc` → `Plano`).
pub fn remote_name_for(local: &str, mime_type: &str, docs_mode: DocsMode) -> String {
    match doc_extension(mime_type, docs_mode) {
        Some(extension) if local.len() > extension.len() => {
            local.strip_suffix(extension).unwrap_or(local).to_owned()
        }
        _ => local.to_owned(),
    }
}

/// Scratch files of editors, which are never the content itself: they stay on this machine
/// and are not uploaded (ADR 0010). Kate swap files, LibreOffice and Office lock files, vim
/// swap files and the temporary file of a GTK atomic save.
pub fn is_local_only(name: &str) -> bool {
    let vim_swap = name.starts_with('.')
        && [".swp", ".swo", ".swn", ".swx"]
            .iter()
            .any(|suffix| name.len() > suffix.len() + 1 && name.ends_with(suffix));
    name.ends_with(".kate-swp")
        || (name.starts_with(".~lock.") && name.ends_with('#'))
        || name.starts_with("~$")
        || name.starts_with(".goutputstream-")
        || vim_swap
}

/// `name` with ` (conflicted copy YYYY-MM-DD)` before the extension
/// (`docs/02-arquitetura.md`, "UploadWorker"; not translated, like the mount folders).
pub fn conflict_copy_name(name: &str, date: &str) -> String {
    fit(name, &format!(" (conflicted copy {date})"))
}

/// Splits `stem.ext`; dotfiles (`.bashrc`) and long suffixes have no extension.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= MAX_EXTENSION_BYTES => name.split_at(dot),
        _ => (name, ""),
    }
}

/// `stem + suffix + ext`, with the stem cut (on a char boundary) to fit `MAX_NAME_BYTES`.
fn fit(name: &str, suffix: &str) -> String {
    let (stem, extension) = split_extension(name);
    let budget = MAX_NAME_BYTES.saturating_sub(suffix.len() + extension.len());
    let mut cut = stem.len().min(budget);
    while !stem.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{suffix}{extension}", &stem[..cut])
}

#[cfg(test)]
mod tests {
    use super::*;

    const PDF: &str = "application/pdf";

    #[test]
    fn sanitizes() {
        let shortcut = DocsMode::Shortcut;
        assert_eq!(base_name("a/b.txt", PDF, shortcut), "a\u{2215}b.txt");
        assert_eq!(base_name("", PDF, shortcut), "(sem nome)");
        assert_eq!(base_name("x\0y", PDF, shortcut), "xy");
        assert_eq!(base_name(".", PDF, shortcut), "\u{2024}");
        assert_eq!(base_name("..", PDF, shortcut), "\u{2024}\u{2024}");
        assert_eq!(base_name(".bashrc", PDF, shortcut), ".bashrc");
    }

    #[test]
    fn google_docs_get_an_extension() {
        assert_eq!(
            base_name("Plano", mime::DOCUMENT, DocsMode::Shortcut),
            "Plano.gdoc"
        );
        assert_eq!(
            base_name("Plano", mime::DOCUMENT, DocsMode::Export),
            "Plano.docx"
        );
        assert_eq!(
            base_name("Contas", mime::SPREADSHEET, DocsMode::Shortcut),
            "Contas.gsheet"
        );
        assert_eq!(
            base_name("Deck", mime::PRESENTATION, DocsMode::Export),
            "Deck.pptx"
        );
        assert_eq!(
            base_name("Fluxo", mime::DRAWING, DocsMode::Export),
            "Fluxo.png"
        );
        assert_eq!(
            base_name("Pesquisa", mime::FORM, DocsMode::Export),
            "Pesquisa.gform"
        );
        assert_eq!(
            base_name("Pasta", mime::FOLDER, DocsMode::Shortcut),
            "Pasta"
        );
    }

    #[test]
    fn numbers_before_the_extension() {
        assert_eq!(numbered("relatorio.pdf", 2), "relatorio (2).pdf");
        assert_eq!(numbered("archive.tar.gz", 3), "archive.tar (3).gz");
        assert_eq!(numbered("README", 2), "README (2)");
        assert_eq!(numbered(".bashrc", 2), ".bashrc (2)");
    }

    #[test]
    fn long_names_fit_name_max() {
        let long = format!("{}.pdf", "á".repeat(200));
        let name = base_name(&long, PDF, DocsMode::Shortcut);
        assert!(name.len() <= MAX_NAME_BYTES);
        assert!(name.ends_with(".pdf"));
        let second = numbered(&name, 12);
        assert!(second.len() <= MAX_NAME_BYTES);
        assert!(second.ends_with(" (12).pdf"), "{second}");
    }

    #[test]
    fn local_names_back_to_drive_names() {
        assert_eq!(
            remote_name_for("Plano novo.gdoc", mime::DOCUMENT, DocsMode::Shortcut),
            "Plano novo"
        );
        assert_eq!(
            remote_name_for("Plano.txt", mime::DOCUMENT, DocsMode::Shortcut),
            "Plano.txt"
        );
        assert_eq!(
            remote_name_for(".gdoc", mime::DOCUMENT, DocsMode::Shortcut),
            ".gdoc"
        );
        assert_eq!(remote_name_for("a.pdf", PDF, DocsMode::Export), "a.pdf");
        assert_eq!(
            conflict_copy_name("relatorio.pdf", "2026-11-08"),
            "relatorio (conflicted copy 2026-11-08).pdf"
        );
        assert_eq!(
            conflict_copy_name("notas", "2026-11-08"),
            "notas (conflicted copy 2026-11-08)"
        );
    }

    #[test]
    fn editor_scratch_files_are_local_only() {
        for name in [
            ".nota.txt.kate-swp",
            ".~lock.plano.odt#",
            "~$plano.docx",
            ".nota.txt.swp",
            ".nota.txt.swo",
            ".goutputstream-AB12CD",
        ] {
            assert!(is_local_only(name), "{name}");
        }
        for name in [
            "nota.txt",
            "lock.odt",
            ".bashrc",
            "a#",
            ".swp",
            "plano.swp",
            "x~$",
        ] {
            assert!(!is_local_only(name), "{name}");
        }
    }
}
