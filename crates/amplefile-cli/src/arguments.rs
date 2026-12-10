//! Translate parser diagnostics into messages from the installed CLI contract.
use crate::error::{ArgumentProblem, CliError, CliResult};
use crate::{Action, Cli, invalid, wait};
use clap::{
    CommandFactory, Parser,
    error::{ContextKind, ContextValue, ErrorKind},
};
use std::{error::Error, ffi::OsString, fmt};

pub(super) use amplefile_core::identity::USAGE_HINT;

pub fn usage(message: impl std::fmt::Display) -> CliError {
    CliError::UsageWithHint(message.to_string())
}

pub fn parse(args: &[OsString]) -> CliResult<Action> {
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

fn message(error: &clap::Error, words: &[std::borrow::Cow<'_, str>]) -> CliError {
    if let Some(bound) = error
        .source()
        .and_then(|source| source.downcast_ref::<NumberBound>())
    {
        return usage(bound);
    }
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
                    ArgumentProblem::OptionUnavailable {
                        option: long.to_owned(),
                        command: name.to_owned(),
                    }
                    .into()
                }
            } else {
                ArgumentProblem::UnknownOption(flag.to_owned()).into()
            }
        }
        ErrorKind::InvalidSubcommand
        | ErrorKind::MissingSubcommand
        | ErrorKind::UnknownArgument => ArgumentProblem::UnknownCommand(name.to_owned()).into(),
        ErrorKind::ArgumentConflict
            if error.get(ContextKind::PriorArg) == error.get(ContextKind::InvalidArg) =>
        {
            ArgumentProblem::DuplicateOption(flag.to_owned()).into()
        }
        ErrorKind::ArgumentConflict => {
            let prior = error
                .get(ContextKind::PriorArg)
                .map(ToString::to_string)
                .unwrap_or_default();
            let prior = prior.split_whitespace().next().unwrap_or_default();
            let pair =
                |left, right| (prior, flag) == (left, right) || (flag, prior) == (left, right);
            let wording = match name.as_str() {
                "search" if pair("--everywhere", "--connected-folder") => Some(
                    "--everywhere searches every Connected Folder; leave out --connected-folder, or drop --everywhere to search one.",
                ),
                "search" if pair("--everywhere", "--path") => Some(
                    "--path names a place inside one Connected Folder, so it cannot be used with --everywhere.",
                ),
                "search" if pair("--everywhere", "--cursor") => {
                    Some("--everywhere returns one ranked page; --cursor cannot be used with it.")
                }
                "chat result" if pair("--messages", "--task") => Some(
                    "--messages applies to --conversation results; a --task result is one message.",
                ),
                "agent result" if pair("--messages", "--task") => Some(
                    "--messages applies to conversation results; a --task result is one message.",
                ),
                _ if pair("--conversation", "--task") => {
                    Some("Use either --conversation <id> or --task <id>, not both.")
                }
                _ if pair("--conversation", "--new") => {
                    Some("Use either --conversation <id> or --new, not both.")
                }
                _ if pair("--message", "--message-file") => {
                    Some("Use either --message <text> or --message-file <path>, not both.")
                }
                _ => None,
            };
            wording.map_or_else(
                || {
                    ArgumentProblem::ConflictingOptions {
                        first: prior.to_owned(),
                        second: flag.to_owned(),
                    }
                    .into()
                },
                usage,
            )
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
                ArgumentProblem::OptionWithoutValue(flag.to_owned()).into()
            }
        }
        ErrorKind::InvalidValue if flag == "--scope" => {
            usage("--scope must be files, chats, or all.")
        }
        ErrorKind::ValueValidation if flag == "--timeout" && name.ends_with(" wait") => {
            invalid(wait::INVALID_SECONDS)
        }
        ErrorKind::ValueValidation if flag == "--wait" && name == "jobs output" => {
            usage(INVALID_JOB_WAIT)
        }
        ErrorKind::ValueValidation if flag == "--request-id" => {
            invalid("--request-id must be a UUID, such as one uuidgen prints.")
        }
        ErrorKind::InvalidValue | ErrorKind::ValueValidation => {
            ArgumentProblem::InvalidValue(flag.to_owned()).into()
        }
        ErrorKind::MissingRequiredArgument => {
            let missing = match error.get(ContextKind::InvalidArg) {
                Some(ContextValue::Strings(args)) => args,
                _ => return ArgumentProblem::RequiredOptions(name.to_owned()).into(),
            };
            let absent = |long: &str| {
                missing
                    .iter()
                    .any(|arg| arg.split_whitespace().next() == Some(long))
            };
            if name == "search" && absent("--ranked") {
                return usage(
                    "--everywhere needs --ranked: it asks each Connected Folder's index for its best matches.",
                );
            }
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
                    return ArgumentProblem::Required(label.to_owned()).into();
                }
            };
            usage(prompt)
        }
        ErrorKind::TooFewValues | ErrorKind::WrongNumberOfValues => {
            ArgumentProblem::OptionWithoutValue(flag.to_owned()).into()
        }
        _ => ArgumentProblem::InvalidArguments(name.to_owned()).into(),
    }
}

const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Debug)]
pub(super) struct NumberBound {
    flag: &'static str,
    min: u64,
    max: u64,
}

impl fmt::Display for NumberBound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NumberBound { flag, min, max } = self;
        if *flag == "--messages" {
            write!(f, "{flag} must be an integer between {min} and {max}.")
        } else {
            write!(f, "{flag} must be between {min} and {max}.")
        }
    }
}

impl Error for NumberBound {}

fn bounded(value: &str, flag: &'static str, min: u64, max: u64) -> Result<u64, NumberBound> {
    value
        .parse::<u64>()
        .ok()
        .filter(|number| {
            value.bytes().all(|byte| byte.is_ascii_digit()) && (min..=max).contains(number)
        })
        .ok_or(NumberBound { flag, min, max })
}

pub(super) fn history_offset(value: &str) -> Result<u64, NumberBound> {
    bounded(value, "--offset-bytes", 0, MAX_SAFE_INTEGER)
}

pub(super) fn history_length(value: &str) -> Result<usize, NumberBound> {
    bounded(value, "--length-bytes", 4, 128 * 1024).map(|length| length as usize)
}

pub(super) fn page_limit(value: &str) -> Result<usize, NumberBound> {
    bounded(value, "--limit", 1, 1_000).map(|limit| limit as usize)
}

pub(super) fn search_limit(value: &str, everywhere: bool) -> CliResult<usize> {
    let maximum = if everywhere { 50 } else { 1_000 };
    bounded(value, "--limit", 1, maximum)
        .map(|limit| limit as usize)
        .map_err(usage)
}

pub(super) fn job_offset(value: &str) -> Result<u64, NumberBound> {
    bounded(value, "--offset", 1, MAX_SAFE_INTEGER)
}

pub(super) fn job_limit(value: &str) -> Result<u64, NumberBound> {
    bounded(value, "--limit", 1, MAX_SAFE_INTEGER)
}

const INVALID_JOB_WAIT: &str = "--wait must be a number of seconds, 0 or more.";

pub(super) fn job_wait(value: &str) -> Result<f64, &'static str> {
    cli_number(value)
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        .ok_or(INVALID_JOB_WAIT)
}

fn cli_number(value: &str) -> Option<f64> {
    let value = value.trim();
    if value.is_empty() {
        Some(0.0)
    } else if let Some(digits) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        u32::from_str_radix(digits, 16).ok().map(f64::from)
    } else if let Some(digits) = value
        .strip_prefix("0o")
        .or_else(|| value.strip_prefix("0O"))
    {
        u32::from_str_radix(digits, 8).ok().map(f64::from)
    } else if let Some(digits) = value
        .strip_prefix("0b")
        .or_else(|| value.strip_prefix("0B"))
    {
        u32::from_str_radix(digits, 2).ok().map(f64::from)
    } else {
        value.parse::<f64>().ok()
    }
}

pub(super) fn messages(value: &str) -> Result<usize, NumberBound> {
    cli_number(value)
        .filter(|number| (1.0..=100_000.0).contains(number) && number.fract() == 0.0)
        .map(|number| number as usize)
        .ok_or(NumberBound {
            flag: "--messages",
            min: 1,
            max: 100_000,
        })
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
