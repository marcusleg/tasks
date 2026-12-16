//! Usage errors (exit 2): clap's, and the ones the CLI finds itself in the date flags and `--tz`.
//! Like all output before a request they follow the machine's locale, from the `usage.` messages;
//! with `--json` on the command line they are `{"error": {"code": "usage", …}}` in English.

use std::io::Write;

use clap::Command;
use clap::error::{ContextKind, ContextValue, ErrorKind};
use serde_json::json;

use crate::i18n::Language;

/// A usage problem the CLI finds itself: a `usage.` message and its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    key: &'static str,
    args: Vec<(&'static str, String)>,
}

impl Problem {
    pub fn new(key: &'static str, args: &[(&'static str, &str)]) -> Self {
        Problem {
            key,
            args: args
                .iter()
                .map(|(name, value)| (*name, (*value).to_owned()))
                .collect(),
        }
    }

    /// A flag's value the CLI can't read: `key` names the forms it takes.
    pub fn invalid(key: &'static str, flag: &str, value: &str) -> Self {
        Problem::new(key, &[("flag", flag), ("value", value)])
    }

    pub fn message(&self, language: Language) -> String {
        let args: Vec<(&str, &str)> = self
            .args
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        language.t(self.key, &args)
    }
}

/// What went wrong with the arguments.
#[derive(Debug)]
pub enum Usage {
    Clap(clap::Error),
    /// A problem with a flag of `subcommand` (`None`: of `tasks` itself).
    Own {
        subcommand: Option<&'static str>,
        problem: Problem,
    },
}

/// Prints help and `--version` on stdout with 0, and usage errors on stderr with 2: in
/// `language`, or with `json` as English JSON. `command` is the localized command line, for the
/// usage line of the command at fault.
pub fn print(
    usage: &Usage,
    command: &mut Command,
    language: Language,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if let Usage::Clap(error) = usage {
        match error.kind() {
            ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                let _ = write!(out, "{}", error.render());
                return 0;
            }
            // The help, in the Language already.
            ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
                let _ = write!(err, "{}", error.render());
                return 2;
            }
            _ => {}
        }
    }
    let _ = if json {
        let message = message(usage, Language::En).unwrap_or_else(|| first_line(usage));
        let error = json!({ "error": { "code": "usage", "message": message, "status": null } });
        writeln!(err, "{error}")
    } else {
        let text = match (message(usage, language), usage) {
            (Some(message), _) => text(&message, usage, command, language),
            // Something clap says that the CLI has no words for: as clap says it.
            (None, Usage::Clap(error)) => error.render().to_string(),
            (None, Usage::Own { .. }) => unreachable!("the CLI's own problems have messages"),
        };
        write!(err, "{text}")
    };
    2
}

/// `error: …`, the usage line and where to read more, as clap writes them.
fn text(message: &str, usage: &Usage, command: &mut Command, language: Language) -> String {
    let t = |key: &str, args: &[(&str, &str)]| language.t(key, args);
    let line = match usage {
        Usage::Clap(error) => match error.get(ContextKind::Usage) {
            Some(ContextValue::StyledStr(line)) => Some(line.to_string()),
            _ => None,
        },
        Usage::Own { subcommand, .. } => {
            let command = match subcommand {
                Some(name) => command
                    .find_subcommand_mut(name)
                    .expect("a subcommand of tasks"),
                None => command,
            };
            Some(command.render_usage().to_string())
        }
    };
    let mut text = t("usage.error", &[("message", message)]);
    if let Some(line) = line {
        // clap writes its own heading: the usage line without it.
        let line = line.trim_start_matches("Usage:").trim_start();
        text.push_str(&format!("\n\n{} {line}", t("usage.usage", &[])));
    }
    text.push_str(&format!("\n\n{}\n", t("usage.more", &[])));
    text
}

/// The first line clap writes for `usage`, without `error: `.
fn first_line(usage: &Usage) -> String {
    match usage {
        Usage::Clap(error) => error
            .render()
            .to_string()
            .lines()
            .next()
            .unwrap_or_default()
            .trim_start_matches("error: ")
            .to_owned(),
        Usage::Own { problem, .. } => problem.message(Language::En),
    }
}

/// The message of `usage` in `language`, with clap's tips; `None` for an error clap gives that
/// the CLI has no message for.
fn message(usage: &Usage, language: Language) -> Option<String> {
    let error = match usage {
        Usage::Own { problem, .. } => return Some(problem.message(language)),
        Usage::Clap(error) => error,
    };
    let t = |key: &str, args: &[(&str, &str)]| language.t(key, args);
    let string = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => Some(text.as_str()),
        _ => None,
    };
    let strings = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => vec![text.clone()],
        Some(ContextValue::Strings(texts)) => texts.clone(),
        _ => Vec::new(),
    };
    let quoted = |values: &[String]| {
        values
            .iter()
            .map(|value| t("usage.quote", &[("text", value)]))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let list = |values: &[String]| {
        values
            .iter()
            .map(|value| format!("\n  {value}"))
            .collect::<String>()
    };
    let arg = string(ContextKind::InvalidArg);

    let mut text = match error.kind() {
        ErrorKind::UnknownArgument => t("usage.unknown_argument", &[("arg", arg?)]),
        ErrorKind::InvalidSubcommand => t(
            "usage.unknown_subcommand",
            &[("command", string(ContextKind::InvalidSubcommand)?)],
        ),
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            let value = string(ContextKind::InvalidValue)?;
            let mut text = if value.is_empty() {
                t("usage.missing_value", &[("arg", arg?)])
            } else {
                t("usage.invalid_value", &[("arg", arg?), ("value", value)])
            };
            let valid = strings(ContextKind::ValidValue);
            if !valid.is_empty() {
                let values = t("usage.possible_values", &[("values", &valid.join(", "))]);
                text.push_str(&format!("\n  {values}"));
            }
            text
        }
        ErrorKind::TooManyValues => t(
            "usage.too_many_values",
            &[("arg", arg?), ("value", string(ContextKind::InvalidValue)?)],
        ),
        ErrorKind::MissingRequiredArgument => {
            let missing = strings(ContextKind::InvalidArg);
            format!("{}{}", t("usage.missing_arguments", &[]), list(&missing))
        }
        ErrorKind::MissingSubcommand => {
            let command = string(ContextKind::InvalidSubcommand)?;
            let mut text = t("usage.missing_subcommand", &[("command", command)]);
            let valid = strings(ContextKind::ValidSubcommand);
            if !valid.is_empty() {
                let values = t("usage.subcommands", &[("values", &valid.join(", "))]);
                text.push_str(&format!("\n  {values}"));
            }
            text
        }
        ErrorKind::ArgumentConflict => {
            let arg = arg?;
            match error.get(ContextKind::PriorArg) {
                Some(ContextValue::String(prior)) if prior == arg => {
                    t("usage.repeated", &[("arg", arg)])
                }
                Some(ContextValue::String(prior)) => {
                    t("usage.conflict", &[("arg", arg), ("other", prior)])
                }
                Some(ContextValue::Strings(prior)) => {
                    format!(
                        "{}{}",
                        t("usage.conflict_many", &[("arg", arg)]),
                        list(prior)
                    )
                }
                _ => t("usage.conflict_any", &[("arg", arg)]),
            }
        }
        _ => return None,
    };

    let tips = [
        (ContextKind::SuggestedSubcommand, "usage.similar_subcommand"),
        (ContextKind::SuggestedArg, "usage.similar_argument"),
        (ContextKind::SuggestedValue, "usage.similar_value"),
    ];
    let mut tips: Vec<String> = tips
        .into_iter()
        .map(|(kind, key)| (strings(kind), key))
        .filter(|(values, _)| !values.is_empty())
        .map(|(values, key)| t(key, &[("values", &quoted(&values))]))
        .collect();
    // clap's other tips are English sentences, such as how to pass `-x` as a value after `--`:
    // only English output has them.
    if language == Language::En
        && let Some(ContextValue::StyledStrs(suggested)) = error.get(ContextKind::Suggested)
    {
        tips.extend(suggested.iter().map(|tip| format!("tip: {tip}")));
    }
    if !tips.is_empty() {
        text.push('\n');
        for tip in tips {
            text.push_str(&format!("\n  {tip}"));
        }
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_are_written_in_either_language() {
        let problem = Problem::invalid("usage.invalid_duration", "--duration", "an hour");
        assert_eq!(
            problem.message(Language::En),
            "invalid value 'an hour' for '--duration': use 90m, 1h or 1h30m"
        );
        assert_eq!(
            problem.message(Language::De),
            "ungültiger Wert „an hour“ für „--duration“: erlaubt sind 90m, 1h oder 1h30m"
        );
    }
}
