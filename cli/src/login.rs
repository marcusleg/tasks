//! `tasks login` and `tasks logout`. Login is the loopback sign-in of ADR 0006: the CLI listens on a random `127.0.0.1`
//! port and opens the approval page with `state` and a PKCE S256 challenge. The browser comes back to
//! `/callback` with a single-use code, which the CLI exchanges, with its verifier, for an Access
//! Token.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use url::Url;

use crate::api::{self, Method};
use crate::app::App;
use crate::config::{self, Config};
use crate::error::Error;
use crate::i18n::Language;

/// How long the CLI waits for the browser: as long as the server keeps a code.
const WAIT: Duration = Duration::from_secs(5 * 60);

/// The server's limit on an Access Token's name.
const MAX_NAME_LENGTH: usize = 100;

/// `POST /api/cli/token`.
#[derive(Deserialize)]
struct TokenAnswer {
    token: String,
}

pub struct Options {
    pub url: String,
    pub name: Option<String>,
    pub no_browser: bool,
}

pub fn login(app: &mut App, options: Options) -> Result<(), Error> {
    let url = instance_url(&options.url)?;
    let dir = app.config_dir()?;
    // A broken config is replaced, not a reason to refuse signing in again.
    let previous = config::load(&dir).ok().flatten();
    let name = match options.name {
        Some(name) => token_name(&name)?,
        None => default_name(),
    };

    let failed = |e: std::io::Error| Error::LoginFailed(e.to_string());
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    let verifier = random_token();
    let state = random_token();
    let authorize = authorize_url(&url, port, &state, &code_challenge(&verifier), &name);

    if options.no_browser {
        writeln!(app.err, "{}\n{authorize}", app.t("login.visit", &[]))?;
    } else {
        writeln!(app.err, "{}\n{authorize}", app.t("login.open", &[]))?;
        // The URL is printed already, should no browser open.
        let _ = open::that_detached(&authorize);
    }

    let code = wait_for_code(&listener, &state, Instant::now() + WAIT, app.language)?;

    let client = app.client(&url, None);
    let body = json!({ "code": code, "code_verifier": verifier });
    let answer = app.call(&client, Method::Post, "/api/cli/token", Some(&body))?;
    let TokenAnswer { token } = api::parse(&url, answer.as_ref())?;
    config::save(
        &dir,
        &Config {
            url: url.clone(),
            token,
        },
    )?;

    // Signing in again replaces the CLI's Access Token for that instance, so Settings doesn't
    // fill up with dead ones.
    if let Some(previous) = previous.filter(|previous| previous.url == url) {
        // The output stays in the Language the sign-in answered in, whether or not there was a
        // token to revoke.
        let language = app.language;
        let revoked = revoke(app, &url, &previous.token);
        app.language = language;
        if let Err(error) = revoked {
            let detail = error.message(app.language);
            writeln!(
                app.err,
                "{}",
                app.t("warning.revoke_failed", &[("detail", &detail)])
            )?;
        }
    }

    app.print(&json!({ "url": url, "name": name }), |app| {
        format!(
            "{}\n",
            app.t("login.done", &[("url", &url), ("name", &name)])
        )
    })
}

/// `tasks logout`: revokes the Access Token on the server, then forgets it. A token the server
/// no longer accepts is forgotten all the same; one it couldn't be asked about is kept, so it
/// isn't left working with no way to sign out but Settings.
pub fn logout(app: &mut App) -> Result<(), Error> {
    let dir = app.config_dir()?;
    let Some(config) = config::load(&dir)? else {
        return app.print(&json!({ "signedOut": false }), |app| {
            format!("{}\n", app.t("logout.not_signed_in", &[]))
        });
    };

    revoke(app, &config.url, &config.token)?;
    config::remove(&dir)?;

    let json = json!({ "signedOut": true, "url": config.url });
    app.print(&json, |app| {
        format!("{}\n", app.t("logout.done", &[("url", &config.url)]))
    })
}

/// The instance's base URL as the config keeps it: http(s), no query, no trailing slash.
pub fn instance_url(input: &str) -> Result<String, Error> {
    let invalid = || Error::InvalidUrl(input.to_owned());
    let url = Url::parse(input.trim()).map_err(|_| invalid())?;
    let web = matches!(url.scheme(), "http" | "https");
    if !web || !url.has_host() || url.query().is_some() || url.fragment().is_some() {
        return Err(invalid());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(invalid());
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// Revokes `token` at `url` (`DELETE /api/cli/token`). A token the server no longer accepts is
/// as good as revoked.
pub fn revoke(app: &mut App, url: &str, token: &str) -> Result<(), Error> {
    let client = app.client(url, Some(token));
    match app.call(&client, Method::Delete, "/api/cli/token", None) {
        Ok(_) | Err(Error::NotSignedIn) => Ok(()),
        Err(error) => Err(error),
    }
}

/// A name for the Access Token as the server takes it: trimmed, 1 to 100 characters, counted
/// in UTF-16 code units like JavaScript's `length`. Checked here, so a bad name fails at once
/// rather than on the approval page while the CLI waits.
pub fn token_name(name: &str) -> Result<String, Error> {
    let name = name.trim();
    let length = name.encode_utf16().count();
    if length == 0 || length > MAX_NAME_LENGTH {
        return Err(Error::InvalidName {
            max: MAX_NAME_LENGTH,
        });
    }
    Ok(name.to_owned())
}

/// `<os-user>@<hostname>`, the name Settings shows for this CLI's Access Token, cut to fit.
fn default_name() -> String {
    let user = whoami::username().unwrap_or_else(|_| "unknown".into());
    let host = whoami::hostname().unwrap_or_else(|_| "unknown".into());
    let mut length = 0;
    format!("{user}@{host}")
        .chars()
        .take_while(|c| {
            length += c.len_utf16();
            length <= MAX_NAME_LENGTH
        })
        .collect()
}

/// 32 random bytes, base64url: a PKCE verifier (43 characters) or a `state`.
fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the OS has random numbers");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The S256 challenge of a PKCE verifier (RFC 7636).
pub fn code_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn authorize_url(url: &str, port: u16, state: &str, challenge: &str, name: &str) -> String {
    let mut authorize = Url::parse(&format!("{url}/cli/authorize")).expect("a valid base URL");
    authorize
        .query_pairs_mut()
        .append_pair("port", &port.to_string())
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("name", name);
    authorize.into()
}

/// Waits for the browser at `/callback` with the right `state`, and answers it with a page that
/// says what happened. Anything else reaching the port is turned away.
pub fn wait_for_code(
    listener: &TcpListener,
    state: &str,
    deadline: Instant,
    language: Language,
) -> Result<String, Error> {
    let failed = |e: std::io::Error| Error::LoginFailed(e.to_string());
    listener.set_nonblocking(true).map_err(failed)?;
    loop {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err(Error::LoginTimeout {
                        minutes: WAIT.as_secs() / 60,
                    });
                }
                thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(e) => return Err(failed(e)),
        };
        if let Some(outcome) = handle_callback(stream, state, language) {
            return outcome;
        }
    }
}

/// Answers one request to the loopback port; `Some` once the browser came back from Tasks.
fn handle_callback(
    stream: TcpStream,
    state: &str,
    language: Language,
) -> Option<Result<String, Error>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut request_line = String::new();
    let mut reader = BufReader::new(&stream);
    reader.read_line(&mut request_line).ok()?;
    // Drain the headers, so the browser sees a clean answer.
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
        line.clear();
    }

    let target = request_line.split_whitespace().nth(1).unwrap_or("");
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok();
    let query = |key: &str| {
        url.as_ref()?
            .query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    let is_callback = url.as_ref().is_some_and(|url| url.path() == "/callback");
    if !is_callback || query("state").as_deref() != Some(state) {
        respond(&stream, "404 Not Found", "");
        return None;
    }

    if let Some(code) = query("code") {
        respond(&stream, "200 OK", &language.t("login.browser_done", &[]));
        Some(Ok(code))
    } else {
        respond(
            &stream,
            "200 OK",
            &language.t("login.browser_cancelled", &[]),
        );
        Some(Err(Error::LoginCancelled))
    }
}

fn respond(mut stream: &TcpStream, status: &str, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>tasks</title><p>{}</p>\n",
        text.replace('&', "&amp;").replace('<', "&lt;")
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn the_challenge_is_s256() {
        // RFC 7636, appendix B.
        assert_eq!(
            code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(random_token().len(), 43);
    }

    #[test]
    fn instance_urls_are_normalized() {
        let ok = |input: &str| instance_url(input).unwrap();
        assert_eq!(
            ok("https://tasks.example.com/"),
            "https://tasks.example.com"
        );
        assert_eq!(ok("http://localhost:4173"), "http://localhost:4173");
        assert_eq!(
            ok("https://example.com/tasks/"),
            "https://example.com/tasks"
        );
        for bad in [
            "tasks.example.com",
            "ftp://example.com",
            "https://example.com/?a=1",
            "https://user:pw@example.com",
        ] {
            assert!(
                matches!(instance_url(bad), Err(Error::InvalidUrl(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_token_name_is_trimmed_and_checked_like_the_server_does() {
        assert_eq!(token_name("  alice@laptop ").unwrap(), "alice@laptop");
        assert_eq!(token_name(&"a".repeat(100)).unwrap().len(), 100);
        for bad in [
            String::new(),
            "   ".into(),
            "a".repeat(101),
            "😀".repeat(51),
        ] {
            assert!(
                matches!(token_name(&bad), Err(Error::InvalidName { max: 100 })),
                "{bad:?}"
            );
        }
        assert!(default_name().encode_utf16().count() <= MAX_NAME_LENGTH);
    }

    #[test]
    fn the_authorize_url_carries_the_request() {
        let url = Url::parse(&authorize_url(
            "https://t.example.com",
            4321,
            "st",
            "ch",
            "alice@laptop",
        ))
        .unwrap();
        assert_eq!(url.path(), "/cli/authorize");
        let query: Vec<_> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(
            query,
            [
                ("port", "4321"),
                ("state", "st"),
                ("code_challenge", "ch"),
                ("name", "alice@laptop")
            ]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
    }

    /// Plays the browser: sends `GET target` to the port and returns the answer's status line.
    fn browse(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(stream, "GET {target} HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer.lines().next().unwrap_or("").to_owned()
    }

    fn listen() -> (TcpListener, u16) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    #[test]
    fn takes_the_code_with_the_right_state_only() {
        let (listener, port) = listen();
        let browser = thread::spawn(move || {
            [
                browse(port, "/favicon.ico"),
                browse(port, "/callback?code=stolen&state=wrong"),
                browse(port, "/callback?code=the-code&state=s1"),
            ]
        });

        let code = wait_for_code(&listener, "s1", Instant::now() + WAIT, Language::En);

        assert_eq!(code.unwrap(), "the-code");
        assert_eq!(
            browser.join().unwrap(),
            [
                "HTTP/1.1 404 Not Found",
                "HTTP/1.1 404 Not Found",
                "HTTP/1.1 200 OK"
            ]
        );
    }

    #[test]
    fn cancel_in_the_browser_fails_the_login() {
        let (listener, port) = listen();
        let browser = thread::spawn(move || browse(port, "/callback?error=access_denied&state=s1"));

        let code = wait_for_code(&listener, "s1", Instant::now() + WAIT, Language::En);

        assert!(matches!(code, Err(Error::LoginCancelled)));
        assert_eq!(browser.join().unwrap(), "HTTP/1.1 200 OK");
    }

    #[test]
    fn gives_up_at_the_deadline() {
        let (listener, _) = listen();
        let code = wait_for_code(&listener, "s1", Instant::now(), Language::En);
        assert!(matches!(code, Err(Error::LoginTimeout { minutes: 5 })));
    }
}
