//! The CLI's side of the browser's `/api` (ADR 0007): JSON over HTTP, authenticated with the
//! Access Token. Every answer carries `Tasks-Version` and `Content-Language`.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;
use ureq::Agent;
use ureq::http::Response;

use crate::error::Error;
use crate::i18n::Language;

/// This CLI's version, which follows `package.json` (ADR 0007).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Patch,
    Delete,
}

/// One instance of Tasks, as the CLI talks to it.
pub struct Client {
    agent: Agent,
    /// The base URL, without a trailing slash.
    pub url: String,
    token: Option<String>,
    accept_language: Option<String>,
}

/// What the server answered, before the CLI decides whether it's an error.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    /// The JSON body, if there is one.
    pub body: Option<Value>,
    /// `Tasks-Version`: the server's version.
    pub version: Option<String>,
    /// `Content-Language`: the Language to print this command's output in.
    pub language: Option<Language>,
}

impl Client {
    pub fn new(url: &str, token: Option<&str>, accept_language: Option<String>) -> Self {
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(format!("tasks-cli/{VERSION}"))
            .build()
            .new_agent();
        Client {
            agent,
            url: url.to_owned(),
            token: token.map(str::to_owned),
            accept_language,
        }
    }

    /// Sends a request to `path` (`/api/…`), with a JSON `body` for a POST or PATCH.
    pub fn send(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Answer, Error> {
        let url = format!("{}{path}", self.url);
        let mut headers = vec![("accept", "application/json".to_owned())];
        if let Some(token) = &self.token {
            headers.push(("authorization", format!("Bearer {token}")));
        }
        if let Some(language) = &self.accept_language {
            headers.push(("accept-language", language.clone()));
        }

        let result = match method {
            Method::Get => with_headers(self.agent.get(&url), &headers).call(),
            Method::Post => with_headers(self.agent.post(&url), &headers)
                .send_json(body.unwrap_or(&Value::Null)),
            Method::Patch => with_headers(self.agent.patch(&url), &headers)
                .send_json(body.unwrap_or(&Value::Null)),
            // SvelteKit refuses a DELETE without a content type unless it comes from the app's
            // own origin; a client outside the browser says it speaks JSON.
            Method::Delete => with_headers(self.agent.delete(&url), &headers)
                .header("content-type", "application/json")
                .call(),
        };
        let response = result.map_err(|e| Error::Unreachable {
            url: self.url.clone(),
            detail: e.to_string(),
        })?;
        Ok(answer(response))
    }
}

fn with_headers<B>(
    mut request: ureq::RequestBuilder<B>,
    headers: &[(&str, String)],
) -> ureq::RequestBuilder<B> {
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    request
}

fn answer(mut response: Response<ureq::Body>) -> Answer {
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let version = header("tasks-version");
    let language = header("content-language").map(|tag| Language::from_tag(&tag));
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    Answer {
        status,
        body,
        version,
        language,
    }
}

impl Answer {
    /// The JSON body of a successful answer; the error it stands for otherwise. A 401 means the
    /// Access Token no longer works.
    pub fn into_result(self, url: &str) -> Result<Option<Value>, Error> {
        match self.status {
            200..=299 => Ok(self.body),
            401 => Err(Error::NotSignedIn),
            status => {
                let field = |name: &str| {
                    self.body
                        .as_ref()
                        .and_then(|body| body.get(name))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                };
                let (code, message) = (field("code"), field("message"));
                let candidates = self
                    .body
                    .as_ref()
                    .and_then(|body| body.get("candidates"))
                    .and_then(|list| serde_json::from_value(list.clone()).ok())
                    .unwrap_or_default();
                if code.is_none() && message.is_none() && status < 500 {
                    // Not one of ours: something else answers at that URL.
                    return Err(Error::UnexpectedAnswer {
                        url: url.to_owned(),
                    });
                }
                Err(Error::Api {
                    status,
                    code,
                    message,
                    candidates,
                })
            }
        }
    }
}

/// An answer's JSON body as `T`; none, or one of another shape, is [`Error::UnexpectedAnswer`]
/// from `url`.
pub fn parse<T: DeserializeOwned>(url: &str, body: Option<&Value>) -> Result<T, Error> {
    body.and_then(|body| T::deserialize(body).ok())
        .ok_or_else(|| Error::UnexpectedAnswer {
            url: url.to_owned(),
        })
}

/// `major.minor` of a version such as `1.4.2`.
fn major_minor(version: &str) -> Option<(u64, u64)> {
    let mut parts = version.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Whether the server's `Tasks-Version` differs from `cli` in major or minor: they then may no
/// longer understand each other (ADR 0007). Patch releases never change the API.
pub fn is_version_skew(cli: &str, server: &str) -> bool {
    major_minor(cli) != major_minor(server)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cli_has_the_server_s_version() {
        let package: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
        assert_eq!(
            package["version"], VERSION,
            "cli/Cargo.toml's version follows package.json's"
        );
    }

    #[test]
    fn skew_is_a_different_major_or_minor() {
        assert!(!is_version_skew("0.2.0", "0.2.0"));
        assert!(!is_version_skew("0.2.0", "0.2.7"));
        assert!(is_version_skew("0.2.0", "0.3.0"));
        assert!(is_version_skew("1.2.0", "2.2.0"));
        assert!(is_version_skew("0.2.0", "not a version"));
    }
}
