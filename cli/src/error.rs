//! Everything a command can fail with, written in the Language of the output: on stderr as text,
//! or with `--json` as `{"error": {"code", "message", "status"}}` with an English message.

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
    /// An error answer from the server: `{ message, code? }` (ADR 0003).
    Api {
        status: u16,
        code: Option<String>,
        message: Option<String>,
    },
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
            Error::Api {
                status,
                code,
                message,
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
            Error::LoginCancelled => t("error.login_cancelled", &[]),
            Error::InvalidName { max } => t("error.invalid_name", &[("max", &max.to_string())]),
            Error::LoginTimeout { minutes } => {
                t("error.login_timeout", &[("minutes", &minutes.to_string())])
            }
            Error::LoginFailed(detail) => t("error.login_failed", &[("detail", detail)]),
            Error::Output(detail) => t("error.output", &[("detail", detail)]),
        }
    }

    /// What `--json` prints: always English.
    pub fn to_json(&self) -> Value {
        let status = match self {
            Error::Api { status, .. } => Some(*status),
            _ => None,
        };
        json!({
            "error": {
                "code": self.code(),
                "message": self.message(Language::En),
                "status": status,
            }
        })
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
}
