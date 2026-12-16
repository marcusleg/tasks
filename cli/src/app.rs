//! What every command shares: where output goes, which Language it is in, and the calls to the
//! server that keep that Language and warn about version skew.

use std::io::{Read, Write};
use std::path::PathBuf;

use serde_json::Value;

use crate::api::{self, Answer, Client, Method};
use crate::config::{self, Config};
use crate::dates::Viewer;
use crate::env::Env;
use crate::error::Error;
use crate::i18n::{self, Language};

pub struct App<'a> {
    pub env: Env,
    /// stdin: only `--description -` reads it.
    pub input: &'a mut dyn Read,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    /// Colour on stdout: only on a terminal, and not with `NO_COLOR`.
    pub color: bool,
    /// `--json`: stdout is JSON only.
    pub json: bool,
    /// The Language of the output: the locale's until the server answers with its own.
    pub language: Language,
    warned_about_version: bool,
}

impl<'a> App<'a> {
    pub fn new(
        env: Env,
        input: &'a mut dyn Read,
        out: &'a mut dyn Write,
        err: &'a mut dyn Write,
        stdout_is_terminal: bool,
        json: bool,
    ) -> Self {
        let language = i18n::locale_language(&env);
        let color = stdout_is_terminal && env.var("NO_COLOR").is_none();
        App {
            env,
            input,
            out,
            err,
            color,
            json,
            language,
            warned_about_version: false,
        }
    }

    /// All of stdin, without the line break that ends it.
    pub fn read_input(&mut self) -> Result<String, Error> {
        let mut text = String::new();
        self.input
            .read_to_string(&mut text)
            .map_err(|e| Error::Input(e.to_string()))?;
        let end = text.trim_end_matches(['\n', '\r']).len();
        text.truncate(end);
        Ok(text)
    }

    /// The message `key` in the output's Language.
    pub fn t(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.language.t(key, args)
    }

    /// The machine's clock and zone, and the output's Language: what readable dates depend on.
    pub fn viewer(&self) -> Viewer {
        Viewer {
            now: self.env.now,
            zone: self.env.time_zone(),
            language: self.language,
        }
    }

    pub fn config_dir(&self) -> Result<PathBuf, Error> {
        config::config_dir(&self.env).ok_or(Error::NoConfigDir)
    }

    /// The saved config, or [`Error::NotSignedIn`].
    pub fn signed_in(&self) -> Result<Config, Error> {
        config::load(&self.config_dir()?)?.ok_or(Error::NotSignedIn)
    }

    /// A client for the instance at `url`, asking for the locale's Language.
    pub fn client(&self, url: &str, token: Option<&str>) -> Client {
        Client::new(url, token, i18n::accept_language(&self.env))
    }

    /// Sends a request and takes the answer's Language and version into account; the JSON body of
    /// a successful answer, or the error it stands for.
    pub fn call(
        &mut self,
        client: &Client,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Option<Value>, Error> {
        let answer = client.send(method, path, body)?;
        self.observe(&client.url, &answer);
        answer.into_result(&client.url)
    }

    /// Follows the answer's `Content-Language`, and warns once on stderr when the server's
    /// `Tasks-Version` differs from this CLI's in major or minor.
    fn observe(&mut self, url: &str, answer: &Answer) {
        if let Some(language) = answer.language {
            self.language = language;
        }
        if let Some(server) = &answer.version
            && !self.warned_about_version
            && api::is_version_skew(api::VERSION, server)
        {
            self.warned_about_version = true;
            let warning = self.t(
                "warning.version_skew",
                &[("cli", api::VERSION), ("url", url), ("server", server)],
            );
            let _ = writeln!(self.err, "{warning}");
        }
    }

    /// Prints `json` with `--json`, otherwise the text `render` writes.
    pub fn print(
        &mut self,
        json: &Value,
        render: impl FnOnce(&Self) -> String,
    ) -> Result<(), Error> {
        if self.json {
            self.print_json(json)
        } else {
            let text = render(self);
            write!(self.out, "{text}")
        }
        .map_err(Error::from)
    }

    /// Prints `value` as `--json` output.
    pub fn print_json(&mut self, value: &Value) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(value).expect("JSON values serialize");
        writeln!(self.out, "{text}")
    }

    /// Reports a failed command on stderr.
    pub fn report(&mut self, error: &Error) {
        let _ = if self.json {
            writeln!(self.err, "{}", error.to_json())
        } else {
            writeln!(self.err, "{}", error.message(self.language))
        };
    }
}
