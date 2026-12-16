//! `tasks`: the command line for Tasks (ADR 0006, ADR 0007). It acts as one User through an
//! Access Token, never prompts, prints `--json` on request, and exits 0 (ok), 1 (error) or
//! 2 (usage).

mod api;
mod app;
mod config;
mod date_flags;
mod dates;
mod env;
mod error;
mod help;
mod i18n;
mod login;
mod reads;
mod usage;
mod writes;

use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::app::App;
use crate::date_flags::{DateChanges, DateFlags};
use crate::env::Env;
use crate::reads::Priority;
use crate::usage::{Problem, Usage};
use crate::writes::{ApplyTo, Destination, NewTask, TaskEdit};

// The command line. Its help, in English and German, is in `messages/*.json`: `help.tasks.<command>`
// and `help.tasks.<command>.<argument>` (see `help`).

#[derive(Debug, Parser)]
#[command(name = "tasks", version, disable_help_subcommand = true)]
struct Cli {
    #[arg(long, global = true)]
    json: bool,

    #[arg(long, global = true, value_name = "ZONE")]
    tz: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Login {
        url: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        no_browser: bool,
    },
    Logout,
    Lists {
        #[command(subcommand)]
        command: Option<ListsCommand>,
    },
    Show {
        #[arg(value_name = "LIST|TASK")]
        refs: Vec<String>,
        #[arg(long)]
        completed: bool,
    },
    Priority,
    Agenda {
        #[arg(long, value_name = "DATE")]
        from: Option<String>,
        #[arg(long, value_name = "DATE")]
        to: Option<String>,
    },
    Add {
        title: String,
        #[arg(
            short = 'l',
            long = "list",
            value_name = "LIST",
            conflicts_with = "parent"
        )]
        list: Option<String>,
        #[arg(long, value_name = "TASK")]
        parent: Option<String>,
        #[arg(long, value_name = "TEXT|-")]
        description: Option<String>,
        #[command(flatten)]
        dates: DateFlags,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    Edit {
        task: String,
        #[command(flatten)]
        fields: EditFields,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    Done {
        #[arg(required = true, value_name = "TASK")]
        tasks: Vec<String>,
    },
    Reopen {
        #[arg(required = true, value_name = "TASK")]
        tasks: Vec<String>,
    },
    Rm {
        #[arg(required = true, value_name = "TASK")]
        tasks: Vec<String>,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    Mv {
        task: String,
        #[command(flatten)]
        to: MoveTarget,
    },
    Undo {
        id: String,
    },
}

#[derive(Debug, Subcommand)]
enum ListsCommand {
    Add {
        name: String,
    },
    Rename {
        list: String,
        name: String,
    },
    Rm {
        list: String,
        #[arg(long)]
        force: bool,
    },
}

/// Which Occurrences of a repeating Task a change reaches.
#[derive(Debug, Args)]
#[group(multiple = false)]
struct ScopeArgs {
    #[arg(long)]
    this: bool,
    #[arg(long)]
    future: bool,
}

impl ScopeArgs {
    fn apply_to(&self) -> Option<ApplyTo> {
        match (self.this, self.future) {
            (true, _) => Some(ApplyTo::Occurrence),
            (_, true) => Some(ApplyTo::Future),
            _ => None,
        }
    }
}

#[derive(Debug, Args)]
#[group(
    required = true,
    multiple = true,
    args = ["title", "description", "priority", "planned", "due", "every"]
)]
struct EditFields {
    #[arg(long)]
    title: Option<String>,
    #[arg(long, value_name = "TEXT|-")]
    description: Option<String>,
    #[arg(long, value_enum)]
    priority: Option<PriorityFlag>,
    #[command(flatten)]
    dates: DateFlags,
}

/// `--priority`: a Priority, or `none` to take it away.
#[derive(Clone, Copy, Debug, ValueEnum)]
enum PriorityFlag {
    High,
    Medium,
    Low,
    None,
}

impl PriorityFlag {
    fn priority(self) -> Option<Priority> {
        match self {
            PriorityFlag::High => Some(Priority::High),
            PriorityFlag::Medium => Some(Priority::Medium),
            PriorityFlag::Low => Some(Priority::Low),
            PriorityFlag::None => None,
        }
    }
}

#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
struct MoveTarget {
    #[arg(short = 'l', long = "list", value_name = "LIST")]
    list: Option<String>,
    #[arg(long, value_name = "TASK")]
    parent: Option<String>,
    #[arg(long)]
    top: bool,
}

impl From<MoveTarget> for Destination {
    fn from(to: MoveTarget) -> Self {
        match (to.list, to.parent) {
            (Some(list), _) => Destination::List(list),
            (_, Some(parent)) => Destination::Parent(parent),
            _ => Destination::Top,
        }
    }
}

/// A command to run, its date flags read.
enum Run {
    Agenda {
        from: Option<Date>,
        to: Option<Date>,
    },
    Add(NewTask),
    Edit(String, TaskEdit),
    /// A command without date flags, as clap read it.
    Other(Command),
}

/// Whether `--json` is on the command line, before a `--` that ends the flags: usage errors are
/// then JSON too, though the arguments couldn't be read.
fn wants_json(args: &[OsString]) -> bool {
    args.iter()
        .skip(1)
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json")
}

/// Runs the CLI with `args` (the program name first) and returns its exit code.
fn run(
    args: impl IntoIterator<Item = impl Into<OsString>>,
    env: Env,
    input: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
    stdout_is_terminal: bool,
) -> u8 {
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    // Help and usage errors come before any request: in the locale's Language.
    let language = i18n::locale_language(&env);
    let mut command_line = help::localize(Cli::command(), language);
    let parsed = command_line
        .try_get_matches_from_mut(&args)
        .and_then(|mut matches| Cli::from_arg_matches_mut(&mut matches));
    let mut fail = |usage: Usage, out: &mut dyn Write, err: &mut dyn Write| {
        usage::print(
            &usage,
            &mut command_line,
            language,
            wants_json(&args),
            out,
            err,
        )
    };
    let cli = match parsed {
        Ok(cli) => cli,
        Err(error) => return fail(Usage::Clap(error), out, err),
    };

    let mut env = env;
    if let Some(name) = &cli.tz {
        match TimeZone::get(name) {
            Ok(zone) => env.set_time_zone(zone),
            Err(_) => {
                let problem = Problem::invalid("usage.invalid_tz", "--tz", name);
                let usage = Usage::Own {
                    subcommand: None,
                    problem,
                };
                return fail(usage, out, err);
            }
        }
    }
    let today = env.today();
    // The date flags are read against today, which --tz decides, so not by clap.
    let read_dates = |name: &'static str, flags: DateFlags| -> Result<DateChanges, Usage> {
        flags.read(today).map_err(|problem| Usage::Own {
            subcommand: Some(name),
            problem,
        })
    };
    let day = |flag: &str, value: Option<String>| -> Result<Option<Date>, Usage> {
        value
            .map(|value| {
                date_flags::parse_day(&value, today).ok_or_else(|| Usage::Own {
                    subcommand: Some("agenda"),
                    problem: Problem::invalid("usage.invalid_day", flag, &value),
                })
            })
            .transpose()
    };
    let command = match cli.command {
        Command::Add {
            title,
            list,
            parent,
            description,
            dates,
            scope,
        } => read_dates("add", dates).map(|dates| {
            Run::Add(NewTask {
                title,
                list,
                parent,
                description,
                dates,
                scope: scope.apply_to(),
            })
        }),
        Command::Edit {
            task,
            fields,
            scope,
        } => read_dates("edit", fields.dates).map(|dates| {
            Run::Edit(
                task,
                TaskEdit {
                    title: fields.title,
                    description: fields.description,
                    priority: fields.priority.map(PriorityFlag::priority),
                    dates,
                    scope: scope.apply_to(),
                },
            )
        }),
        Command::Agenda { from, to } => day("--from", from)
            .and_then(|from| Ok((from, day("--to", to)?)))
            .map(|(from, to)| Run::Agenda { from, to }),
        command => Ok(Run::Other(command)),
    };
    let command = match command {
        Ok(command) => command,
        Err(usage) => return fail(usage, out, err),
    };

    let mut app = App::new(env, input, out, err, stdout_is_terminal, cli.json);
    let result = match command {
        Run::Agenda { from, to } => reads::agenda(&mut app, from, to),
        Run::Add(new) => writes::add(&mut app, new),
        Run::Edit(task, edit) => writes::edit(&mut app, &task, edit),
        Run::Other(command) => match command {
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
            Command::Logout => login::logout(&mut app),
            Command::Lists { command: None } => reads::lists(&mut app),
            Command::Lists {
                command: Some(command),
            } => match command {
                ListsCommand::Add { name } => writes::lists_add(&mut app, &name),
                ListsCommand::Rename { list, name } => writes::lists_rename(&mut app, &list, &name),
                ListsCommand::Rm { list, force } => writes::lists_rm(&mut app, &list, force),
            },
            Command::Show { refs, completed } => reads::show(&mut app, &refs, completed),
            Command::Priority => reads::priority(&mut app),
            Command::Agenda { .. } | Command::Add { .. } | Command::Edit { .. } => {
                unreachable!("read above")
            }
            Command::Done { tasks } => writes::done(&mut app, &tasks),
            Command::Reopen { tasks } => writes::reopen(&mut app, &tasks),
            Command::Rm { tasks, scope } => writes::rm(&mut app, &tasks, scope.apply_to()),
            Command::Mv { task, to } => writes::mv(&mut app, &task, to.into()),
            Command::Undo { id } => writes::undo(&mut app, &id),
        },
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
        &mut std::io::stdin().lock(),
        &mut stdout.lock(),
        &mut std::io::stderr(),
        is_terminal,
    );
    ExitCode::from(code)
}

#[cfg(test)]
mod tests;
