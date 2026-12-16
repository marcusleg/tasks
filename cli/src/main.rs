//! `tasks`: the command line for Tasks (ADR 0006, ADR 0007). It acts as one User through an
//! Access Token, never prompts, prints `--json` on request, and exits 0 (ok), 1 (error) or
//! 2 (usage).

mod api;
mod app;
mod commands;
mod config;
mod date_flags;
mod dates;
mod env;
mod error;
mod i18n;
mod login;
mod reads;
mod writes;

use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory, Parser, Subcommand};
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::app::App;
use crate::date_flags::{DateChanges, DateFlags};
use crate::env::Env;
use crate::writes::{ApplyTo, Destination, NewTask, Priority, TaskEdit};

/// The date forms, for the `--help` of `add` and `edit`.
macro_rules! dates_help {
    () => {
        "Dates: YYYY-MM-DD, YYYY-MM-DDTHH:mm, \"YYYY-MM-DD HH:mm\", today, tomorrow, mon…sun (the\n\
         next one after today), +Nd, +Nw, or one of these words with a time (\"fri 9:30\"); none\n\
         clears a date. Times are 24-hour, in the zone of --tz, TZ or the machine."
    };
}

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

    /// The time zone of dates and "today" (an IANA name) [default: TZ, or the machine's]
    #[arg(long, global = true, value_name = "ZONE")]
    tz: Option<String>,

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
    /// Show your Lists: short id, name, open Tasks; or add, rename or delete one
    Lists {
        #[command(subcommand)]
        command: Option<ListsCommand>,
    },
    /// Show the open Tasks of all Lists, or of the given ones; or one Task in full
    #[command(after_help = "\
A List is its name or short id; a Task is its short id (any unique prefix of 4+ characters).
Hidden Lists are shown like any other. One argument that is no List is looked up as a Task.")]
    Show {
        /// Lists to show [default: all], or one Task
        #[arg(value_name = "LIST|TASK")]
        refs: Vec<String>,
        /// Also show Completed Tasks
        #[arg(long)]
        completed: bool,
    },
    /// Show the open Tasks with a Priority, from all Lists
    Priority,
    /// Show what is overdue, planned or due by day: from today to 7 days ahead, or --from to --to
    Agenda {
        /// The first day [default: today]
        #[arg(long, value_name = "DATE")]
        from: Option<String>,
        /// The last day, included [default: 7 days after --from]
        #[arg(long, value_name = "DATE")]
        to: Option<String>,
    },
    /// Add a Task (to your first List unless -l), or a Subtask with --parent
    #[command(after_help = concat!(
        "A Subtask of a repeating Task needs --this or --future.\n\n",
        dates_help!()
    ))]
    Add {
        /// The new Task's Title
        title: String,
        /// The List to add to: its name or short id
        #[arg(
            short = 'l',
            long = "list",
            value_name = "LIST",
            conflicts_with = "parent"
        )]
        list: Option<String>,
        /// Add a Subtask to this Task, at the bottom of its Subtasks
        #[arg(long, value_name = "TASK")]
        parent: Option<String>,
        /// The description; - reads it from stdin
        #[arg(long, value_name = "TEXT|-")]
        description: Option<String>,
        #[command(flatten)]
        dates: DateArgs,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    /// Change a Task's Title, description, Priority, dates or Recurrence
    #[command(after_help = concat!(
        "A repeating Task, or a Subtask of one, needs --this or --future, except to change only\n",
        "--every, which always applies to this and all future Occurrences.\n\n",
        dates_help!()
    ))]
    Edit {
        /// The Task: its short id
        task: String,
        #[command(flatten)]
        fields: EditFields,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    /// Complete Tasks with their Subtasks; a repeating one gets its next Occurrence
    Done {
        /// The Tasks: their short ids
        #[arg(required = true, value_name = "TASK")]
        tasks: Vec<String>,
    },
    /// Reopen Completed Tasks by the app's Reopen rules, which are not an Undo
    #[command(
        after_help = "Reopen has its own rules and may give a one-off Task; Undo puts back the exact previous state."
    )]
    Reopen {
        /// The Tasks: their short ids
        #[arg(required = true, value_name = "TASK")]
        tasks: Vec<String>,
    },
    /// Delete Tasks with their Subtasks
    #[command(after_help = "\
A repeating Task, or a Subtask of one, needs --this (a Task: skip to the next Occurrence) or
--future (a Task: stop repeating).")]
    Rm {
        /// The Tasks: their short ids
        #[arg(required = true, value_name = "TASK")]
        tasks: Vec<String>,
        #[command(flatten)]
        scope: ScopeArgs,
    },
    /// Move a Task to another List, under a parent, or out of its parent
    Mv {
        /// The Task: its short id
        task: String,
        #[command(flatten)]
        to: MoveTarget,
    },
    /// Undo a completion, deletion or move to another List, by the id that command printed
    #[command(
        after_help = "Undo puts back the exact previous state; Reopen has its own rules and may give a one-off Task."
    )]
    Undo {
        /// What `undo:` named in the command's output, or its answer's `undo` with --json
        id: String,
    },
}

#[derive(Debug, Subcommand)]
enum ListsCommand {
    /// Add a List at the end
    Add {
        /// The new List's name
        name: String,
    },
    /// Rename a List
    Rename {
        /// The List: its name or short id
        list: String,
        /// The new name
        name: String,
    },
    /// Delete a List and its Tasks; one that has Tasks only with --force
    Rm {
        /// The List: its name or short id
        list: String,
        /// Delete it even if it has Tasks
        #[arg(long)]
        force: bool,
    },
}

/// Which Occurrences of a repeating Task a change reaches.
#[derive(Debug, Args)]
#[group(multiple = false)]
struct ScopeArgs {
    /// Of a repeating Task: this Occurrence only
    #[arg(long)]
    this: bool,
    /// Of a repeating Task: this and all future Occurrences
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
    /// The new Title
    #[arg(long)]
    title: Option<String>,
    /// The new description; - reads it from stdin
    #[arg(long, value_name = "TEXT|-")]
    description: Option<String>,
    /// The new Priority
    #[arg(long, value_enum)]
    priority: Option<Priority>,
    #[command(flatten)]
    dates: DateArgs,
}

/// The dates, Duration and Recurrence of a Task.
#[derive(Debug, Args)]
#[group(skip)]
struct DateArgs {
    /// The Planned Date (see Dates below)
    #[arg(long, value_name = "DATE")]
    planned: Option<String>,
    /// How long, e.g. 90m or 1h30m; only with a --planned time [default: as it is, or 30m]
    #[arg(long, value_name = "DURATION", requires = "planned")]
    duration: Option<String>,
    /// The Due Date (see Dates below)
    #[arg(long, value_name = "DATE")]
    due: Option<String>,
    /// The Recurrence: day, week, month, year, or every <N>d, <N>w, <N>m, <N>y; none stops it
    #[arg(long, value_name = "EVERY")]
    every: Option<String>,
    /// On these weekdays of a weekly --every, e.g. mon,thu
    #[arg(long, value_name = "DAYS", requires = "every")]
    on: Option<String>,
    /// Count each Occurrence from completion, not from the date
    #[arg(long, requires = "every")]
    from_completion: bool,
    /// Recur until this day, included
    #[arg(
        long,
        value_name = "DATE",
        requires = "every",
        conflicts_with = "times"
    )]
    until: Option<String>,
    /// Recur this many times in all
    #[arg(long, value_name = "N", requires = "every",
          value_parser = clap::value_parser!(u32).range(1..))]
    times: Option<u32>,
}

impl From<DateArgs> for DateFlags {
    fn from(args: DateArgs) -> Self {
        DateFlags {
            planned: args.planned,
            due: args.due,
            duration: args.duration,
            every: args.every,
            on: args.on,
            from_completion: args.from_completion,
            until: args.until,
            times: args.times,
        }
    }
}

#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
struct MoveTarget {
    /// To the top of this List: its name or short id
    #[arg(short = 'l', long = "list", value_name = "LIST")]
    list: Option<String>,
    /// Under this Task, as its last Subtask
    #[arg(long, value_name = "TASK")]
    parent: Option<String>,
    /// Out of its parent, to right after it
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

/// Runs the CLI with `args` (the program name first) and returns its exit code.
fn run(
    args: impl IntoIterator<Item = impl Into<OsString> + Clone>,
    env: Env,
    input: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
    stdout_is_terminal: bool,
) -> u8 {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) => return print_parse_error(&error, out, err),
    };

    let mut env = env;
    if let Some(name) = &cli.tz {
        match TimeZone::get(name) {
            Ok(zone) => env.set_time_zone(zone),
            Err(_) => {
                let message =
                    date_flags::invalid("--tz", name, "an IANA time zone such as Europe/Berlin");
                return print_parse_error(&usage_error(None, message), out, err);
            }
        }
    }
    let today = env.today();
    // The date flags are read against today, which --tz decides, so not by clap.
    let read_dates = |name: &str, args: DateArgs| -> Result<DateChanges, clap::Error> {
        DateFlags::from(args)
            .read(today)
            .map_err(|message| usage_error(Some(name), message))
    };
    let day = |flag: &str, value: Option<String>| -> Result<Option<Date>, clap::Error> {
        value
            .map(|value| {
                date_flags::parse_day(&value, today).ok_or_else(|| {
                    let message = date_flags::invalid(flag, &value, date_flags::DAY_FORMS);
                    usage_error(Some("agenda"), message)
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
            dates: args,
            scope,
        } => read_dates("add", args).map(|dates| {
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
                    priority: fields.priority,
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
        Err(error) => return print_parse_error(&error, out, err),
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
            Command::Logout => commands::logout(&mut app),
            Command::Lists { command: None } => commands::lists(&mut app),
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

/// Prints what clap says about the arguments: help and --version on stdout with 0, usage errors on
/// stderr with 2.
fn print_parse_error(error: &clap::Error, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let text = error.render().to_string();
    let _ = if error.use_stderr() {
        write!(err, "{text}")
    } else {
        write!(out, "{text}")
    };
    error.exit_code().try_into().unwrap_or(2)
}

/// A usage error clap can't find by itself, of `subcommand` or of `tasks`, as clap writes its own.
fn usage_error(subcommand: Option<&str>, message: String) -> clap::Error {
    let mut command = Cli::command();
    command.build();
    match subcommand.and_then(|name| command.find_subcommand_mut(name)) {
        Some(subcommand) => subcommand.error(ErrorKind::ValueValidation, message),
        None => command.error(ErrorKind::ValueValidation, message),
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
