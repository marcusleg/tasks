//! `tasks`: the command line for Tasks (ADR 0006, ADR 0007). It acts as one User through an
//! Access Token, never prompts, prints `--json` on request, and exits 0 (ok), 1 (error) or
//! 2 (usage).

mod api;
mod app;
mod commands;
mod config;
mod env;
mod error;
mod i18n;
mod login;

use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::app::App;
use crate::env::Env;

#[derive(Debug, Parser)]
#[command(
    name = "tasks",
    version,
    about = "Your Lists and Tasks from the command line.",
    disable_help_subcommand = true
)]
struct Cli {
    /// Print JSON instead of text
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Sign in to Tasks at <URL> through the browser
    Login {
        /// The address of Tasks, e.g. https://tasks.example.com
        url: String,
        /// Name of this Access Token in Settings [default: <user>@<host>]
        #[arg(long)]
        name: Option<String>,
        /// Print the sign-in URL instead of opening a browser
        #[arg(long)]
        no_browser: bool,
    },
    /// Sign out and revoke this CLI's Access Token
    Logout,
    /// Show your Lists: short id, name, open Tasks
    Lists,
}

/// Runs the CLI with `args` (the program name first) and returns its exit code.
fn run(
    args: impl IntoIterator<Item = impl Into<OsString> + Clone>,
    env: Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
    stdout_is_terminal: bool,
) -> u8 {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => {
            // Help and --version go to stdout with 0; usage errors to stderr with 2.
            let text = error.render().to_string();
            let _ = if error.use_stderr() {
                write!(err, "{text}")
            } else {
                write!(out, "{text}")
            };
            return error.exit_code().try_into().unwrap_or(2);
        }
    };

    let mut app = App::new(env, out, err, stdout_is_terminal, cli.json);
    let result = match cli.command {
        Command::Login {
            url,
            name,
            no_browser,
        } => login::login(
            &mut app,
            login::Options {
                url,
                name,
                no_browser,
            },
        ),
        Command::Logout => commands::logout(&mut app),
        Command::Lists => commands::lists(&mut app),
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            app.report(&error);
            1
        }
    }
}

fn main() -> ExitCode {
    let stdout = std::io::stdout();
    let is_terminal = stdout.is_terminal();
    let code = run(
        std::env::args_os(),
        Env::from_process(),
        &mut stdout.lock(),
        &mut std::io::stderr(),
        is_terminal,
    );
    ExitCode::from(code)
}

#[cfg(test)]
mod tests;
