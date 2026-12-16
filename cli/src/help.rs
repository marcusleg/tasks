//! `--help` in the Language of the machine's locale: every text of it comes from the `help.`
//! messages. A command's about is `help.<path>` (`help.tasks.lists.add`), its extra paragraph
//! `help.<path>.after`, and an argument's help `help.<path>.<id>`, or `help.arg.<id>` for one that
//! several commands share. Flags, command names and value names stay English.

use std::collections::BTreeSet;

use clap::Command;

use crate::i18n::Language;

/// `command` with its help, and its subcommands', in `language`. It is built: help and version
/// flags exist, and global flags reach every subcommand.
pub fn localize(command: Command, language: Language) -> Command {
    localize_with(command, language, &mut BTreeSet::new())
}

fn localize_with(mut command: Command, language: Language, used: &mut BTreeSet<String>) -> Command {
    command.build();
    let name = command.get_name().to_owned();
    walk(command, &name, language, used)
}

fn walk(command: Command, path: &str, language: Language, used: &mut BTreeSet<String>) -> Command {
    let mut lookup = |key: String| {
        let text = language.get(&key);
        if text.is_some() {
            used.insert(key);
        }
        text
    };
    let about_key = format!("help.{path}");
    let about = lookup(about_key.clone()).unwrap_or_else(|| panic!("no message {about_key:?}"));
    let mut after: Vec<&str> = lookup(format!("help.{path}.after")).into_iter().collect();
    if command.get_arguments().any(|arg| arg.get_id() == "planned") {
        after.extend(lookup("help.dates".to_owned()));
    }
    let mut heading = |key: &str| lookup(format!("help.heading.{key}")).expect("a heading");
    let (commands, arguments, options) = (
        heading("commands"),
        heading("arguments"),
        heading("options"),
    );
    let usage = lookup("usage.usage".to_owned()).expect("a usage heading");

    let mut command = command
        .about(about)
        .subcommand_help_heading(commands)
        .help_template(format!(
            "{{before-help}}{{about-with-newline}}\n{usage} {{usage}}\n\n{{all-args}}{{after-help}}"
        ));
    if !after.is_empty() {
        command = command.after_help(after.join("\n\n"));
    }

    let args: Vec<(String, bool)> = command
        .get_arguments()
        .filter(|arg| !arg.is_hide_set())
        .map(|arg| (arg.get_id().to_string(), arg.is_positional()))
        .collect();
    for (id, positional) in args {
        let key = format!("help.{path}.{id}");
        let help = lookup(key.clone())
            .or_else(|| lookup(format!("help.arg.{id}")))
            .unwrap_or_else(|| panic!("no message {key:?} or \"help.arg.{id}\""));
        let heading = if positional { arguments } else { options };
        command = command.mut_arg(id, |arg| {
            arg.help(help)
                .help_heading(heading)
                .hide_possible_values(true)
        });
    }

    let names: Vec<String> = command
        .get_subcommands()
        .map(|sub| sub.get_name().to_owned())
        .collect();
    for name in names {
        let sub_path = format!("{path}.{name}");
        command = command.mut_subcommand(name, |sub| walk(sub, &sub_path, language, used));
    }
    command
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;
    use crate::Cli;

    #[test]
    fn every_help_message_is_used_in_both_languages() {
        for language in [Language::En, Language::De] {
            let mut used = BTreeSet::new();
            // Panics on a command or argument that has no message.
            localize_with(Cli::command(), language, &mut used);
            let unused: Vec<&String> = crate::i18n::keys()
                .filter(|key| key.starts_with("help."))
                .filter(|key| !used.contains(*key))
                .collect();
            assert_eq!(unused, Vec::<&String>::new(), "{language:?}");
        }
    }
}
