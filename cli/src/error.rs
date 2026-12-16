//! Everything a command can fail with, written in the Language of the output: on stderr as text,
//! or with `--json` as `{"error": {"code", "message", "status"}}` with an English message.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::ConfigError;
use crate::i18n::Language;

#[derive(Debug)]
pub enum Error {
    /// No config, or the server refused the Access Token (revoked, or signed out).
    NotSignedIn,
    NoConfigDir,
    Config(ConfigError),
    InvalidUrl(String),
    Unreachable {
        url: String,
        detail: String,
    },
    UnexpectedAnswer {
        url: String,
    },
    /// An error answer from the server: `{ message, code? }` (ADR 0003), and for an ambiguous
    /// reference (`code: "ambiguous"`) what it could mean.
    Api {
        status: u16,
        code: Option<String>,
        message: Option<String>,
        candidates: Vec<Candidate>,
    },
    /// `tasks show <ref>`: neither a List nor a Task.
    NoSuchListOrTask(String),
    NoSuchTask(String),
    NoSuchList(String),
    /// `tasks mv --top` of a Task that has no parent.
    NotASubtask(String),
    /// `tasks add` without `-l` for a User who has no List.
    NoLists,
    /// A change to an open recurring Task, or a Subtask of one, without `--this` or `--future`.
    ScopeRequired {
        action: ScopeAction,
        /// The repeating Task's Title.
        task: String,
        /// The Subtask's Title, when the change is to a Subtask of `task`.
        subtask: Option<String>,
    },
    /// `tasks lists rm` of a List with Tasks, without `--force`.
    ListNotEmpty {
        name: String,
        count: u64,
    },
    /// `done`, `reopen` or `rm` of several Tasks: some failed, each reported already.
    SomeFailed {
        failed: usize,
        total: usize,
    },
    /// `tasks undo` of an id that isn't the User's latest undoable action (`undo_unavailable`): a
    /// later one replaced it, or it was used. With the answer's status.
    NothingToUndo {
        status: u16,
    },
    /// `tasks undo` refused as the state has moved on since (409), with the server's `code`.
    UndoConflict(Option<String>),
    /// `--description -`: stdin couldn't be read.
    Input(String),
    /// `--name` the server wouldn't take.
    InvalidName {
        max: usize,
    },
    LoginCancelled,
    LoginTimeout {
        minutes: u64,
    },
    LoginFailed(String),
    /// Writing to stdout failed, e.g. a closed pipe.
    Output(String),
}

impl From<ConfigError> for Error {
    fn from(error: ConfigError) -> Self {
        Error::Config(error)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Output(error.to_string())
    }
}

impl Error {
    /// A stable code for scripts: the server's own `code`, or one of the CLI's.
    pub fn code(&self) -> &str {
        match self {
            Error::NotSignedIn => "not_signed_in",
            Error::NoConfigDir => "no_config_dir",
            Error::Config(_) => "config",
            Error::InvalidUrl(_) => "invalid_url",
            Error::Unreachable { .. } => "unreachable",
            Error::UnexpectedAnswer { .. } => "unexpected_answer",
            Error::Api { code, .. } => code.as_deref().unwrap_or("request_failed"),
            Error::NoSuchListOrTask(_) => "not_found",
            Error::NoSuchTask(_) => "task_not_found",
            Error::NoSuchList(_) => "list_not_found",
            Error::NotASubtask(_) => "not_a_subtask",
            Error::NoLists => "no_lists",
            Error::ScopeRequired { .. } => "scope_required",
            Error::ListNotEmpty { .. } => "list_not_empty",
            Error::SomeFailed { .. } => "some_failed",
            Error::NothingToUndo { .. } => "undo_unavailable",
            Error::UndoConflict(code) => code.as_deref().unwrap_or("undo_state_changed"),
            Error::Input(_) => "input",
            Error::LoginCancelled => "login_cancelled",
            Error::InvalidName { .. } => "invalid_name",
            Error::LoginTimeout { .. } => "login_timeout",
            Error::LoginFailed(_) => "login_failed",
            Error::Output(_) => "output",
        }
    }

    /// The message in `language`. A server error is shown from its `code` when the CLI knows it,
    /// otherwise with the server's English `message`.
    pub fn message(&self, language: Language) -> String {
        let t = |key: &str, args: &[(&str, &str)]| language.t(key, args);
        match self {
            Error::NotSignedIn => t("error.not_signed_in", &[]),
            Error::NoConfigDir => t("error.no_config_dir", &[]),
            Error::Config(e) => t(
                "error.config",
                &[
                    ("path", &e.path.display().to_string()),
                    ("detail", &e.detail),
                ],
            ),
            Error::InvalidUrl(url) => t("error.invalid_url", &[("url", url)]),
            Error::Unreachable { url, detail } => {
                t("error.unreachable", &[("url", url), ("detail", detail)])
            }
            Error::UnexpectedAnswer { url } => t("error.unexpected_answer", &[("url", url)]),
            Error::Api { candidates, .. } if !candidates.is_empty() => {
                let width = candidates
                    .iter()
                    .map(|c| c.short_id.chars().count())
                    .max()
                    .unwrap_or(0);
                candidates
                    .iter()
                    .fold(t("error.ambiguous", &[]), |text, c| {
                        format!("{text}\n  {:<width$}  {}", c.short_id, c.label())
                    })
            }
            Error::Api {
                status,
                code,
                message,
                ..
            } => {
                let known = code
                    .as_deref()
                    .map(|code| format!("server_error.{code}"))
                    .filter(|key| language.has(key));
                match (known, message) {
                    (Some(key), _) => t(&key, &[]),
                    (None, Some(message)) => message.clone(),
                    (None, None) => t("error.request_failed", &[("status", &status.to_string())]),
                }
            }
            Error::NoSuchListOrTask(reference) => {
                t("error.no_such_list_or_task", &[("ref", reference)])
            }
            Error::NoSuchTask(reference) => t("error.no_such_task", &[("ref", reference)]),
            Error::NoSuchList(reference) => t("error.no_such_list", &[("ref", reference)]),
            Error::NotASubtask(title) => t("error.not_a_subtask", &[("title", title)]),
            Error::NoLists => t("error.no_lists", &[]),
            Error::ScopeRequired {
                action,
                task,
                subtask,
            } => {
                let question = match (action, subtask) {
                    (ScopeAction::Edit, None) => t("scope.edit_task", &[("task", task)]),
                    (ScopeAction::Edit, Some(subtask)) => t(
                        "scope.edit_subtask",
                        &[("task", task), ("subtask", subtask)],
                    ),
                    (ScopeAction::Delete, None) => t("scope.delete_task", &[("task", task)]),
                    (ScopeAction::Delete, Some(subtask)) => t(
                        "scope.delete_subtask",
                        &[("task", task), ("subtask", subtask)],
                    ),
                    (ScopeAction::AddSubtask, _) => t("scope.add_subtask", &[("task", task)]),
                };
                // Deleting just this Occurrence of a recurring Task skips to the next one.
                let this = if *action == ScopeAction::Delete && subtask.is_none() {
                    t("scope.this_skip", &[])
                } else {
                    t("scope.this", &[])
                };
                format!(
                    "{question}\n  --this    {this}\n  --future  {}",
                    t("scope.future", &[])
                )
            }
            Error::ListNotEmpty { name, count } => {
                language.plural("error.list_not_empty", *count, &[("name", name)])
            }
            Error::SomeFailed { failed, total } => t(
                "error.some_failed",
                &[
                    ("failed", &failed.to_string()),
                    ("total", &total.to_string()),
                ],
            ),
            Error::NothingToUndo { .. } => t("error.nothing_to_undo", &[]),
            Error::UndoConflict(_) => t("error.undo_conflict", &[]),
            Error::Input(detail) => t("error.input", &[("detail", detail)]),
            Error::LoginCancelled => t("error.login_cancelled", &[]),
            Error::InvalidName { max } => t("error.invalid_name", &[("max", &max.to_string())]),
            Error::LoginTimeout { minutes } => {
                t("error.login_timeout", &[("minutes", &minutes.to_string())])
            }
            Error::LoginFailed(detail) => t("error.login_failed", &[("detail", detail)]),
            Error::Output(detail) => t("error.output", &[("detail", detail)]),
        }
    }

    /// What `--json` prints: always English. An ambiguous reference adds its `candidates`.
    pub fn to_json(&self) -> Value {
        let status = match self {
            Error::Api { status, .. } => Some(*status),
            Error::NothingToUndo { status } => Some(*status),
            Error::UndoConflict(_) => Some(409),
            _ => None,
        };
        let mut json = json!({
            "error": {
                "code": self.code(),
                "message": self.message(Language::En),
                "status": status,
            }
        });
        if let Error::Api { candidates, .. } = self
            && !candidates.is_empty()
        {
            json["error"]["candidates"] = json!(candidates);
        }
        json
    }
}

/// What a change that needs `--this` or `--future` would have done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeAction {
    Edit,
    Delete,
    AddSubtask,
}

/// One thing an ambiguous reference could mean: a Task (`title`) or a List (`name`).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub short_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Candidate {
    fn label(&self) -> &str {
        self.title.as_deref().or(self.name.as_deref()).unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(code: Option<&str>, message: Option<&str>) -> Error {
        Error::Api {
            status: 404,
            code: code.map(str::to_owned),
            message: message.map(str::to_owned),
            candidates: Vec::new(),
        }
    }

    #[test]
    fn a_server_error_is_shown_from_its_code() {
        let error = api(Some("list_not_found"), Some("List not found"));
        assert_eq!(
            error.message(Language::De),
            "Diese Liste gibt es nicht mehr"
        );
        assert_eq!(error.message(Language::En), "That List no longer exists");
    }

    #[test]
    fn every_server_error_code_has_a_message() {
        let codes = include_str!("../../src/lib/domain/error-codes.ts");
        let start = codes
            .find("API_ERROR_CODES = [")
            .expect("the list of codes");
        let list = &codes[start..codes[start..].find("] as const").unwrap() + start];
        let codes: Vec<&str> = list
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with('\''))
            .map(|line| line.trim_end_matches(',').trim_matches('\''))
            .collect();
        assert!(codes.contains(&"task_not_found"), "{codes:?}");
        for code in codes {
            // An ambiguous reference is written with its candidates.
            if code != "ambiguous" {
                for language in [Language::En, Language::De] {
                    assert!(language.has(&format!("server_error.{code}")), "{code}");
                }
            }
        }
    }

    #[test]
    fn an_unknown_or_missing_code_falls_back_to_the_english_message() {
        assert_eq!(
            api(Some("from_a_newer_server"), Some("Something new")).message(Language::De),
            "Something new"
        );
        assert_eq!(
            api(None, Some("Expected a JSON object")).message(Language::De),
            "Expected a JSON object"
        );
        assert_eq!(
            api(None, None).message(Language::De),
            "Anfrage fehlgeschlagen (404)"
        );
    }

    #[test]
    fn json_is_english_with_a_code() {
        assert_eq!(
            Error::NotSignedIn.to_json(),
            json!({ "error": {
                "code": "not_signed_in",
                "message": "Not signed in. Sign in with: tasks login <url>",
                "status": null
            }})
        );
        assert_eq!(
            api(Some("list_not_found"), None).to_json()["error"]["code"],
            "list_not_found"
        );
    }

    #[test]
    fn undo_refusals_say_why_in_both_languages() {
        assert_eq!(
            Error::NothingToUndo { status: 404 }.message(Language::En),
            "Nothing to undo: a later action replaced it, or it was used"
        );
        assert_eq!(
            Error::NothingToUndo { status: 404 }.message(Language::De),
            "Nichts rückgängig zu machen: eine spätere Aktion hat es ersetzt, oder es wurde schon \
             verwendet"
        );
        let conflict = Error::UndoConflict(Some("undo_list_gone".into()));
        assert_eq!(conflict.message(Language::En), "Can’t undo: changed since");
        assert_eq!(
            conflict.message(Language::De),
            "Rückgängig nicht möglich: seitdem geändert"
        );
        assert_eq!(
            Error::NothingToUndo { status: 404 }.to_json(),
            json!({ "error": {
                "code": "undo_unavailable",
                "message": "Nothing to undo: a later action replaced it, or it was used",
                "status": 404
            }})
        );
        assert_eq!(conflict.code(), "undo_list_gone");
        assert_eq!(Error::UndoConflict(None).code(), "undo_state_changed");
        assert_eq!(conflict.to_json()["error"]["status"], 409);
    }

    #[test]
    fn an_ambiguous_reference_lists_its_candidates() {
        let candidate = |id: &str, name: &str| Candidate {
            id: format!("{id}0000-0000"),
            short_id: id.into(),
            title: None,
            name: Some(name.into()),
        };
        let error = Error::Api {
            status: 400,
            code: Some("ambiguous".into()),
            message: Some("“work” could mean 2 things".into()),
            candidates: vec![candidate("3f9a", "Work"), candidate("b21c12", "work")],
        };
        assert_eq!(
            error.message(Language::En),
            "Ambiguous; use one of these ids instead:\n  3f9a    Work\n  b21c12  work"
        );
        assert_eq!(
            error.to_json()["error"]["candidates"],
            json!([
                { "id": "3f9a0000-0000", "shortId": "3f9a", "name": "Work" },
                { "id": "b21c120000-0000", "shortId": "b21c12", "name": "work" }
            ])
        );
    }
}
