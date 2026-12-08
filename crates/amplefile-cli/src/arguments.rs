//! Translate parser diagnostics into messages from the installed CLI contract.
use crate::{Action, Cli, invalid, wait};
use clap::{
    CommandFactory, Parser,
    error::{ContextKind, ContextValue, ErrorKind},
};
use std::{ffi::OsString, io};

const USAGE_HINT: &str = "\nRun 'amplefile-native help' for usage.";

pub fn usage(message: impl std::fmt::Display) -> io::Error {
    invalid(&format!("{message}{USAGE_HINT}"))
}

pub fn parse(args: &[OsString]) -> io::Result<Action> {
    let words = args[1..]
        .iter()
        .filter(|arg| *arg != "--json")
        .map(|arg| arg.to_string_lossy())
        .collect::<Vec<_>>();
    if words.is_empty() {
        return Ok(Action::Help { topic: vec![] });
    }
    let first = words[0].as_ref();
    if matches!(first, "--version" | "-v") {
        return if words.len() == 1 {
            Ok(Action::Version)
        } else {
            Err(usage(
                "--version cannot be combined with a command or --connected-folder.",
            ))
        };
    }
    if let Some(category) = match first {
        "token" | "tokens" => Some("Act-token machinery"),
        "provider" | "providers" | "credentials" => Some("Provider credentials"),
        "settings" => Some("Settings administration"),
        _ => None,
    } {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{category} is local setup only. The act lane cannot perform it."),
        ));
    }

    // Read commands allow the selector before the verb.
    let reordered;
    let args = match (args.get(1).and_then(|arg| arg.to_str()), first) {
        (Some("--connected-folder"), "--connected-folder") if args.len() >= 4 => {
            reordered = args[..1]
                .iter()
                .chain(&args[3..])
                .chain(&args[1..3])
                .cloned()
                .collect::<Vec<_>>();
            &reordered
        }
        (Some(prefix), _) if prefix.starts_with("--connected-folder=") && args.len() >= 3 => {
            reordered = args[..1]
                .iter()
                .chain(&args[2..])
                .chain(&args[1..2])
                .cloned()
                .collect::<Vec<_>>();
            &reordered
        }
        _ => args,
    };
    match Cli::try_parse_from(args) {
        Ok(cli) => Ok(cli.command),
        Err(error) if error.kind() == ErrorKind::DisplayHelp => {
            let command = Cli::command();
            let mut selected = &command;
            let mut topic = Vec::new();
            for part in &words {
                if let Some(child) = selected.find_subcommand(part.as_ref()) {
                    selected = child;
                    topic.push(part.to_string());
                } else {
                    break;
                }
            }
            Ok(Action::Help { topic })
        }
        Err(error) => Err(message(&error, &words)),
    }
}

fn message(error: &clap::Error, words: &[std::borrow::Cow<'_, str>]) -> io::Error {
    let definition = Cli::command();
    let mut command = &definition;
    let mut path = Vec::new();
    for word in words.iter().take_while(|word| !word.starts_with('-')) {
        path.push(word.as_ref());
        if let Some(child) = command.find_subcommand(word.as_ref()) {
            command = child;
        }
    }
    let name = path.join(" ");
    let argument = error.get(ContextKind::InvalidArg).map(ToString::to_string);
    let flag = argument
        .as_deref()
        .and_then(|arg| arg.split_whitespace().next())
        .unwrap_or_default();
    match error.kind() {
        ErrorKind::UnknownArgument if flag.starts_with('-') => {
            let long = flag.split_once('=').map_or(flag, |(name, _)| name);
            if known_flag(&definition, long) && !name.is_empty() {
                if long == "--connected-folder" && name.starts_with("requests ") {
                    usage(
                        "The request graph sits above Connected Folders, so 'requests' takes no --connected-folder.",
                    )
                } else if long == "--from" && name == "files move" {
                    usage("Use --path <item-in-connected-folder> with 'files move'.")
                } else {
                    usage(format!("{long} cannot be used with '{name}'."))
                }
            } else {
                usage(format!("Unknown option: {flag}"))
            }
        }
        ErrorKind::InvalidSubcommand
        | ErrorKind::MissingSubcommand
        | ErrorKind::UnknownArgument => usage(format!("Unknown command: {name}")),
        ErrorKind::ArgumentConflict
            if error.get(ContextKind::PriorArg) == error.get(ContextKind::InvalidArg) =>
        {
            usage(format!("{flag} may be provided only once."))
        }
        ErrorKind::ArgumentConflict => {
            let prior = error
                .get(ContextKind::PriorArg)
                .map(ToString::to_string)
                .unwrap_or_default();
            let prior = prior.split_whitespace().next().unwrap_or_default();
            usage(format!("Use either {prior} or {flag}, not both."))
        }
        ErrorKind::InvalidValue
            if matches!(error.get(ContextKind::InvalidValue), Some(ContextValue::String(value)) if value.is_empty())
                && words.iter().any(|word| word == flag) =>
        {
            if flag == "--connected-folder"
                && matches!(
                    name.as_str(),
                    "context" | "connected-folders list" | "tasks list"
                )
            {
                usage("--connected-folder requires a Connected Folder id or name.")
            } else {
                usage(format!("{flag} requires a value."))
            }
        }
        ErrorKind::InvalidValue if flag == "--scope" => {
            usage("--scope must be files, chats, or all.")
        }
        ErrorKind::ValueValidation if flag == "--timeout" && name.ends_with(" wait") => {
            invalid(wait::INVALID_SECONDS)
        }
        ErrorKind::ValueValidation if flag == "--request-id" => {
            invalid("--request-id must be a UUID, such as one uuidgen prints.")
        }
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            usage(format!("{flag} has an invalid value."))
        }
        ErrorKind::MissingRequiredArgument => {
            let missing = match error.get(ContextKind::InvalidArg) {
                Some(ContextValue::Strings(args)) => args,
                _ => return usage(format!("Provide the required options for '{name}'.")),
            };
            let absent = |long: &str| {
                missing
                    .iter()
                    .any(|arg| arg.split_whitespace().next() == Some(long))
            };
            if absent("--connected-folder") {
                return usage("Act commands require an explicit --connected-folder <id-or-name>.");
            }
            let prompt = match name.as_str() {
                "requests show" => "Provide --request <request-id>.",
                "chat send" | "agent send" if absent("--message") => {
                    "Provide --message <text> or --message-file <path>."
                }
                "files mkdir" => "Provide --path <folder-in-connected-folder>.",
                "files create" | "files move" | "files delete" | "files rename"
                    if absent("--path") =>
                {
                    "Provide --path <item-in-connected-folder>."
                }
                _ => {
                    let label = missing.first().map(String::as_str).unwrap_or_default();
                    return usage(format!("Provide {label}."));
                }
            };
            usage(prompt)
        }
        ErrorKind::TooFewValues | ErrorKind::WrongNumberOfValues => {
            usage(format!("{flag} requires a value."))
        }
        _ => usage(format!("Invalid arguments for '{name}'.")),
    }
}

fn known_flag(command: &clap::Command, flag: &str) -> bool {
    let Some(long) = flag.strip_prefix("--") else {
        return false;
    };
    command
        .get_arguments()
        .any(|arg| arg.get_long() == Some(long))
        || command
            .get_subcommands()
            .any(|child| known_flag(child, flag))
}
