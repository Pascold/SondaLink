//! Texts of the user interface in every language.
//!
//! Texts live in `assets/i18n/<lang>.toml` (embedded into the binary). Nested
//! tables become dotted keys, so `[menu] file = "File"` is `menu.file`.
//! Placeholders use `{name}`; the user interface fills them in. A missing
//! key falls back to English, so a mistake never crashes.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::config::Language;

const EN: &str = include_str!("../../../assets/i18n/en.toml");
const PL: &str = include_str!("../../../assets/i18n/pl.toml");

/// Dotted key → text.
pub type Texts = HashMap<String, String>;

fn tables() -> &'static [Texts; 2] {
    static TABLES: OnceLock<[Texts; 2]> = OnceLock::new();
    TABLES.get_or_init(|| {
        let en = parse(EN);
        let mut pl = en.clone();
        pl.extend(parse(PL));
        [en, pl]
    })
}

/// All texts of `language`. Keys missing there are taken from English.
pub fn texts(language: Language) -> &'static Texts {
    let [en, pl] = tables();
    match language {
        Language::En => en,
        Language::Pl => pl,
    }
}

/// The text of `key` in `language` with its placeholders filled in, or the
/// key itself if there is no such text.
pub fn text(language: Language, key: &str, args: &[(&str, &str)]) -> String {
    let text = texts(language).get(key).map_or(key, String::as_str);
    fill(text, args)
}

/// Language of the operating system (English unless it is Polish).
pub fn system_language() -> Language {
    sys_locale::get_locale().map_or(Language::En, |locale| Language::from_locale(&locale))
}

/// Flattens a TOML document into dotted keys. Invalid files yield an empty
/// table (the tests make sure the shipped files are valid).
fn parse(text: &str) -> Texts {
    let mut table = Texts::new();
    if let Ok(root) = toml::from_str::<toml::Table>(text) {
        flatten("", &root, &mut table);
    }
    table
}

fn flatten(prefix: &str, source: &toml::Table, out: &mut Texts) {
    for (key, value) in source {
        let full = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            toml::Value::Table(inner) => flatten(&full, inner, out),
            toml::Value::String(s) => {
                out.insert(full, s.clone());
            }
            _ => {}
        }
    }
}

/// `text` with its placeholders filled in: `{files}` is the value of
/// `files`, and `{files:file|files}` the word that goes with that number.
/// Two forms are for one and for more; three are the Polish ones (1 plik,
/// 2 pliki, 5 plików). The web view does the same in `i18n.ts`.
pub fn fill(text: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((inside, after)) = after.split_once('}') else {
            out.push('{');
            rest = after;
            break;
        };
        let (name, forms) = match inside.split_once(':') {
            Some((name, forms)) => (name, Some(forms)),
            None => (inside, None),
        };
        match args.iter().find(|(known, _)| *known == name) {
            Some((_, value)) => out.push_str(forms.map_or(value, |forms| form(value, forms))),
            None => {
                out.push('{');
                out.push_str(inside);
                out.push('}');
            }
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The form of `forms` for `number`, which may have spaces in it.
fn form<'a>(number: &str, forms: &'a str) -> &'a str {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    let n: u64 = digits.parse().unwrap_or(0);
    let forms: Vec<&str> = forms.split('|').collect();
    let few = matches!(n % 10, 2..=4) && !matches!(n % 100, 12..=14);
    let chosen = match forms.len() {
        _ if n == 1 => forms.first(),
        3 if few => forms.get(1),
        _ => forms.last(),
    };
    chosen.copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}'))
            .map(|(inside, _)| inside.split(':').next().unwrap_or_default())
            .collect()
    }

    #[test]
    fn languages_define_the_same_keys_and_placeholders() {
        // `texts` would hide a missing Polish text.
        let (en, pl) = (parse(EN), parse(PL));
        assert!(!en.is_empty());
        let keys = |texts: &Texts| texts.keys().cloned().collect::<BTreeSet<_>>();
        assert_eq!(
            keys(&en)
                .symmetric_difference(&keys(&pl))
                .collect::<Vec<_>>(),
            Vec::<&String>::new()
        );
        for (key, text) in &en {
            assert_eq!(placeholders(text), placeholders(&pl[key]), "{key}");
        }
    }

    #[test]
    fn forms_fit_their_language() {
        for (language, count) in [(Language::En, 2), (Language::Pl, 3)] {
            for (key, text) in texts(language) {
                for part in text.split('{').skip(1) {
                    let inside = part.split('}').next().unwrap_or_default();
                    if let Some((_, forms)) = inside.split_once(':') {
                        assert_eq!(forms.split('|').count(), count, "{key}");
                    }
                }
            }
        }
    }

    #[test]
    fn numbers_take_their_form() {
        let pl = "{n} {n:plik|pliki|plików}";
        for (n, text) in [
            ("0", "0 plików"),
            ("1", "1 plik"),
            ("2", "2 pliki"),
            ("5", "5 plików"),
            ("12", "12 plików"),
            ("21", "21 plików"),
            ("24", "24 pliki"),
            ("112", "112 plików"),
            ("1 003", "1 003 pliki"),
        ] {
            assert_eq!(fill(pl, &[("n", n)]), text);
        }
        let en = "{n} {n:file|files} of {t}, {x}";
        assert_eq!(fill(en, &[("n", "1"), ("t", "{n}")]), "1 file of {n}, {x}");
        assert_eq!(fill("a { b", &[("b", "c")]), "a { b");
    }

    #[test]
    fn lookup() {
        assert_eq!(text(Language::Pl, "menu.file", &[]), "Plik");
        assert_eq!(text(Language::En, "menu.file", &[]), "File");
        assert_eq!(text(Language::Pl, "no.such.key", &[]), "no.such.key");
    }

    /// Every key the user interface names in its code has a text.
    #[test]
    fn the_user_interface_only_uses_known_keys() {
        fn sources(dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    sources(&path, out);
                } else if path.extension().is_some_and(|e| e == "ts" || e == "tsx") {
                    out.push(std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let mut code = Vec::new();
        let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src");
        sources(&ui, &mut code);
        let en = texts(Language::En);
        let mut checked = 0;
        for text in &code {
            // `t("key")`, `tf("key", …)`, `label: "key"` and `key: "key"`.
            for start in ["t(\"", "tf(\"", "label: \"", "key: \""] {
                for part in text.split(start).skip(1) {
                    let key = part.split('"').next().unwrap_or_default();
                    if key.contains('.') && !key.contains(['/', ' ']) {
                        assert!(en.contains_key(key), "no text for {key}");
                        checked += 1;
                    }
                }
            }
            // The commands of keymap.ts: `{ id: "tab.new", keys: … }`.
            for part in text.split("{ id: \"").skip(1) {
                let id = part.split('"').next().unwrap_or_default();
                if part.starts_with(&format!("{id}\", keys:")) {
                    let key = format!("shortcuts.{}", id.replace('.', "_"));
                    assert!(en.contains_key(&key), "no text for {key}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 40, "only {checked} keys were found");
    }
}
