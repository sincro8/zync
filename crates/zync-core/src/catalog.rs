//! UI text for Rust code (tray menu, notifications, CLI): the gettext catalogs of `i18n/`,
//! embedded at build time, with the pt-BR text as `msgid` (ADR 0007). The window reads the
//! same files through Slint's bundled translations.
//!
//! `tr` takes a literal: `scripts/i18n.py` finds the calls to check that every text has its
//! translations.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::i18n::Lang;

const EN: &str = include_str!("../../../i18n/en.po");
const ES: &str = include_str!("../../../i18n/es.po");

#[derive(Debug, Default)]
struct Catalog {
    singular: HashMap<String, String>,
    /// `msgid` → `[one, other]`.
    plural: HashMap<String, [String; 2]>,
}

fn catalog(lang: Lang) -> Option<&'static Catalog> {
    static EN_CATALOG: OnceLock<Catalog> = OnceLock::new();
    static ES_CATALOG: OnceLock<Catalog> = OnceLock::new();
    match lang {
        Lang::PtBr => None,
        Lang::En => Some(EN_CATALOG.get_or_init(|| parse(EN))),
        Lang::Es => Some(ES_CATALOG.get_or_init(|| parse(ES))),
    }
}

/// `msgid` in `lang`; the msgid itself (pt-BR) when there is no translation.
pub fn tr(lang: Lang, msgid: &'static str) -> &'static str {
    catalog(lang)
        .and_then(|catalog| catalog.singular.get(msgid))
        .filter(|text| !text.is_empty())
        .map_or(msgid, String::as_str)
}

/// Singular or plural form for `n` (`plural=(n != 1)` in the three languages).
pub fn tr_plural(lang: Lang, singular: &'static str, plural: &'static str, n: u64) -> &'static str {
    let index = usize::from(n != 1);
    let translated = catalog(lang)
        .and_then(|catalog| catalog.plural.get(singular))
        .map(|forms| forms[index].as_str())
        .filter(|text| !text.is_empty());
    translated.unwrap_or(if n == 1 { singular } else { plural })
}

/// Replaces `{0}`, `{1}`… with `args` (the placeholders the catalogs use).
pub fn format(template: &str, args: &[&str]) -> String {
    args.iter()
        .enumerate()
        .fold(template.to_owned(), |text, (index, value)| {
            text.replace(&format!("{{{index}}}"), value)
        })
}

/// The string of an entry that continuation lines extend.
enum Field {
    Msgid,
    Plural,
    Msgstr,
}

#[derive(Default)]
struct Entry {
    msgid: String,
    plural: Option<String>,
    strs: Vec<(Option<usize>, String)>,
}

/// The subset of the PO format the catalogs use: `msgid`, `msgid_plural`, `msgstr`,
/// `msgstr[n]`, continuation lines and comments.
fn parse(text: &str) -> Catalog {
    let mut catalog = Catalog::default();
    let mut entry = Entry::default();
    let mut target: Option<Field> = None;
    let finish = |entry: Entry, catalog: &mut Catalog| {
        if entry.msgid.is_empty() {
            return;
        }
        match entry.plural {
            Some(_) => {
                let mut forms: [String; 2] = Default::default();
                for (index, text) in entry.strs {
                    if let Some(slot) = index.and_then(|i| forms.get_mut(i)) {
                        *slot = text;
                    }
                }
                catalog.plural.insert(entry.msgid, forms);
            }
            None => {
                if let Some((_, text)) = entry.strs.into_iter().next() {
                    catalog.singular.insert(entry.msgid, text);
                }
            }
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("msgid_plural ") {
            entry.plural = Some(unquote(rest));
            target = Some(Field::Plural);
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            finish(std::mem::take(&mut entry), &mut catalog);
            entry.msgid = unquote(rest);
            target = Some(Field::Msgid);
        } else if let Some(rest) = line.strip_prefix("msgstr[") {
            let (index, value) = rest.split_once("] ").unwrap_or((rest, "\"\""));
            entry.strs.push((index.parse().ok(), unquote(value)));
            target = Some(Field::Msgstr);
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            entry.strs.push((None, unquote(rest)));
            target = Some(Field::Msgstr);
        } else if line.starts_with('"') {
            let more = unquote(line);
            match target {
                Some(Field::Msgid) => entry.msgid.push_str(&more),
                Some(Field::Plural) => {
                    if let Some(plural) = entry.plural.as_mut() {
                        plural.push_str(&more);
                    }
                }
                Some(Field::Msgstr) => {
                    if let Some((_, text)) = entry.strs.last_mut() {
                        text.push_str(&more);
                    }
                }
                None => {}
            }
        }
    }
    finish(entry, &mut catalog);
    catalog
}

/// A PO string literal without quotes, escapes resolved.
fn unquote(literal: &str) -> String {
    let inner = literal
        .trim()
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or("");
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
msgid ""
msgstr ""
"Content-Type: text/plain; charset=UTF-8\n"

# a comment
msgid "Pausar"
msgstr "Pause"

msgid "Uma linha "
"que continua"
msgstr "A line "
"that goes on"

msgid "Ele disse \"oi\""
msgstr "He said \"hi\""

msgid "{n} pasta"
msgid_plural "{n} pastas"
msgstr[0] "{n} folder"
msgstr[1] "{n} folders"
"#;

    #[test]
    fn parses_entries_continuations_escapes_and_plurals() {
        let catalog = parse(SAMPLE);
        assert_eq!(catalog.singular["Pausar"], "Pause");
        assert_eq!(
            catalog.singular["Uma linha que continua"],
            "A line that goes on"
        );
        assert_eq!(catalog.singular["Ele disse \"oi\""], "He said \"hi\"");
        assert_eq!(
            catalog.plural["{n} pasta"],
            ["{n} folder".to_owned(), "{n} folders".to_owned()]
        );
        assert!(!catalog.singular.contains_key(""));
    }

    #[test]
    fn pt_br_is_the_source_and_placeholders_fill() {
        assert_eq!(tr(Lang::PtBr, "Pausar"), "Pausar");
        assert_eq!(tr(Lang::En, "texto que não existe"), "texto que não existe");
        assert_eq!(
            tr_plural(Lang::PtBr, "{n} pasta", "{n} pastas", 2),
            "{n} pastas"
        );
        assert_eq!(format("{0} de {1}", &["3 GB", "10 GB"]), "3 GB de 10 GB");
    }
}
