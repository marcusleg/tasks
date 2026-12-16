//! The Languages the CLI speaks (CONTEXT.md → Language). Its strings live in `messages/*.json`,
//! embedded in the binary. A command's output follows the `Content-Language` of the server's
//! answer, which resolves the User's chosen Language; output before any request follows the
//! machine's locale. `--json`, flags and command names are always English.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::env::Env;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    En,
    De,
}

type Messages = HashMap<String, String>;

fn parse(json: &str) -> Messages {
    serde_json::from_str(json).expect("messages are a JSON object of strings")
}

static EN: LazyLock<Messages> = LazyLock::new(|| parse(include_str!("../messages/en.json")));
static DE: LazyLock<Messages> = LazyLock::new(|| parse(include_str!("../messages/de.json")));

impl Language {
    /// The Language of a tag such as `de`, `de-AT` or `en-US`; English for anything else.
    pub fn from_tag(tag: &str) -> Language {
        let primary = tag.split(['-', '_']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("de") {
            Language::De
        } else {
            Language::En
        }
    }

    fn messages(self) -> &'static Messages {
        match self {
            Language::En => &EN,
            Language::De => &DE,
        }
    }

    /// Whether there's a message for `key`.
    pub fn has(self, key: &str) -> bool {
        self.messages().contains_key(key)
    }

    /// The message `key`, if there is one.
    pub fn get(self, key: &str) -> Option<&'static str> {
        self.messages().get(key).map(String::as_str)
    }

    /// The message `key`, with each `{name}` replaced by its value from `args`.
    pub fn t(self, key: &str, args: &[(&str, &str)]) -> String {
        let template = self
            .get(key)
            .unwrap_or_else(|| panic!("no message {key:?}"));
        args.iter()
            .fold(template.to_owned(), |text, (name, value)| {
                text.replace(&format!("{{{name}}}"), value)
            })
    }

    /// The message for `count` of something: `key.one` for 1, `key.other` otherwise, which is
    /// the plural rule of both Languages; `{count}` and `args` filled in.
    pub fn plural(self, key: &str, count: u64, args: &[(&str, &str)]) -> String {
        let form = if count == 1 { "one" } else { "other" };
        let count = count.to_string();
        let args: Vec<(&str, &str)> = std::iter::once(("count", count.as_str()))
            .chain(args.iter().copied())
            .collect();
        self.t(&format!("{key}.{form}"), &args)
    }
}

/// Every message key.
#[cfg(test)]
pub fn keys() -> impl Iterator<Item = &'static String> {
    EN.keys()
}

/// The locale the machine asks for: the first of `LC_ALL`, `LC_MESSAGES` and `LANG` that is set.
fn locale(env: &Env) -> Option<&str> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| env.var(name))
}

/// The `Accept-Language` the CLI sends: the locale as a language tag (`de_DE.UTF-8` → `de-DE`),
/// or nothing for the `C` and `POSIX` locales or one that isn't a language.
pub fn accept_language(env: &Env) -> Option<String> {
    let locale = locale(env)?;
    // language[_territory][.codeset][@modifier]
    let name = locale.split(['.', '@']).next().unwrap_or("");
    let tag = name.replace('_', "-");
    let valid = tag
        .split('-')
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric()));
    let primary = tag.split('-').next().unwrap_or("");
    if !valid || !(2..=3).contains(&primary.len()) || primary.eq_ignore_ascii_case("c") {
        return None;
    }
    Some(tag)
}

/// The Language of the machine's locale, for output before any answer from the server.
pub fn locale_language(env: &Env) -> Language {
    accept_language(env).map_or(Language::En, |tag| Language::from_tag(&tag))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::env::Os;

    #[test]
    fn english_and_german_have_the_same_keys() {
        let keys = |messages: &Messages| messages.keys().cloned().collect::<BTreeSet<_>>();
        let (en, de) = (keys(&EN), keys(&DE));
        assert_eq!(
            en.difference(&de).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "missing in de.json"
        );
        assert_eq!(
            de.difference(&en).collect::<Vec<_>>(),
            Vec::<&String>::new(),
            "missing in en.json"
        );
    }

    #[test]
    fn german_keeps_every_placeholder() {
        let placeholders = |text: &str| {
            text.match_indices('{')
                .filter_map(|(start, _)| {
                    text[start..]
                        .find('}')
                        .map(|end| &text[start..start + end + 1])
                })
                .map(str::to_owned)
                .collect::<BTreeSet<_>>()
        };
        for (key, english) in EN.iter() {
            assert_eq!(
                placeholders(&DE[key]),
                placeholders(english),
                "placeholders of {key}"
            );
        }
    }

    #[test]
    fn every_plural_has_both_forms() {
        for key in EN.keys() {
            if let Some(base) = key.strip_suffix(".one") {
                assert!(EN.contains_key(&format!("{base}.other")), "{base}.other");
            }
            if let Some(base) = key.strip_suffix(".other") {
                assert!(EN.contains_key(&format!("{base}.one")), "{base}.one");
            }
        }
    }

    #[test]
    fn counts_take_their_plural_form() {
        let deleted = |language: Language, count| {
            language.plural("lists.deleted", count, &[("name", "Work")])
        };
        assert_eq!(
            deleted(Language::En, 1),
            "Deleted the List “Work” and its 1 Task."
        );
        assert_eq!(
            deleted(Language::En, 3),
            "Deleted the List “Work” and its 3 Tasks."
        );
        assert_eq!(
            deleted(Language::De, 1),
            "Liste „Work“ mit 1 Aufgabe gelöscht."
        );
        assert_eq!(
            deleted(Language::De, 0),
            "Liste „Work“ mit 0 Aufgaben gelöscht."
        );
    }

    #[test]
    fn fills_in_placeholders() {
        assert_eq!(Language::De.t("lists.open", &[("count", "3")]), "3 offen");
        assert_eq!(Language::En.t("lists.open", &[("count", "3")]), "3 open");
    }

    fn env(vars: &[(&str, &str)]) -> Env {
        Env::fake(Os::Other, vars)
    }

    #[test]
    fn accept_language_from_the_locale() {
        let cases = [
            (vec![("LANG", "de_DE.UTF-8")], Some("de-DE")),
            (vec![("LANG", "de_AT.UTF-8@euro")], Some("de-AT")),
            (vec![("LANG", "en_US")], Some("en-US")),
            (vec![("LANG", "de")], Some("de")),
            (vec![("LANG", "C.UTF-8")], None),
            (vec![("LANG", "POSIX")], None),
            (vec![("LANG", "")], None),
            (vec![], None),
            // LC_ALL wins over LC_MESSAGES, which wins over LANG.
            (
                vec![
                    ("LANG", "en_US.UTF-8"),
                    ("LC_MESSAGES", "de_DE.UTF-8"),
                    ("LC_ALL", "fr_FR.UTF-8"),
                ],
                Some("fr-FR"),
            ),
            (
                vec![("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "de_CH.UTF-8")],
                Some("de-CH"),
            ),
        ];
        for (vars, expected) in cases {
            assert_eq!(
                accept_language(&env(&vars)).as_deref(),
                expected,
                "{vars:?}"
            );
        }
    }

    #[test]
    fn the_locale_s_language_is_english_unless_german() {
        assert_eq!(
            locale_language(&env(&[("LANG", "de_DE.UTF-8")])),
            Language::De
        );
        assert_eq!(
            locale_language(&env(&[("LANG", "fr_FR.UTF-8")])),
            Language::En
        );
        assert_eq!(locale_language(&env(&[])), Language::En);
    }
}
