//! The lexopt boundary: tokens in, a typed command model out.

use crate::cli::command::{self, CommandId, CommandSpec, OptionId};
use crate::cli::error::ParseError;
use crate::cli::{
    AppAction, Cli, ClipboardAction, Command, CoreDeviceAction, DeviceAction, OrientationAction,
    HidAction, SettingsAction, ShortcutsAction, SpringboardAction, SyncTarget,
};
use lexopt::{Arg, Parser};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

#[derive(Debug)]
pub enum Invocation {
    Run(Cli),
    Help(Vec<String>),
    Version,
}

enum Level {
    Command,
    Help,
    Version,
}

#[derive(Default)]
struct ParseState {
    values: BTreeMap<OptionId, Vec<OsString>>,
    flags: BTreeSet<OptionId>,
    positionals: Vec<OsString>,
    path: Vec<&'static str>,
    leaf: Option<CommandId>,
    saw_token: bool,
}

pub fn parse<I, T>(args: I) -> Result<Invocation, ParseError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let mut parser = Parser::from_iter(args);
    let root = command::root_spec();
    let mut state = ParseState::default();
    match parse_level(&root, &mut parser, &mut state)? {
        Level::Command => Ok(Invocation::Run(build_cli(&root, &state)?)),
        Level::Help => Ok(Invocation::Help(
            state.path.iter().map(|part| (*part).to_owned()).collect(),
        )),
        Level::Version => Ok(Invocation::Version),
    }
}

pub fn spec_for_path<'a>(root: &'a CommandSpec, path: &[String]) -> Result<&'a CommandSpec, ParseError> {
    let mut spec = root;
    let names: Vec<&str> = path.iter().map(String::as_str).collect();
    for name in &names {
        spec = spec.find_subcommand(name).ok_or_else(|| {
            ParseError::new(
                command::command_path(&names),
                command::usage(spec, &names),
                format!("unrecognized command '{name}'"),
            )
        })?;
    }
    Ok(spec)
}

fn parse_level(
    spec: &CommandSpec,
    parser: &mut Parser,
    state: &mut ParseState,
) -> Result<Level, ParseError> {
    let mut literal = false;
    loop {
        if !literal && let Some(raw) = parser.try_raw_args()
            && raw.peek().is_some_and(|arg| arg == OsStr::new("--"))
        {
            literal = true;
            state.saw_token = true;
        }
        let arg = parser
            .next()
            .map_err(|error| lexopt_error(error, spec, state))?;
        let Some(arg) = arg else { break };
        state.saw_token = true;
        match arg {
            Arg::Short(short) => {
                let option = spec.find_short(short).ok_or_else(|| {
                    usage_error(spec, state, format!("unexpected argument '-{short}'"))
                })?;
                if let Some(level) = handle_option(option, spec, parser, state)? {
                    return Ok(level);
                }
            }
            Arg::Long(long) => {
                let option = spec.find_long(long).ok_or_else(|| {
                    usage_error(spec, state, format!("unexpected argument '--{long}'"))
                })?;
                if let Some(level) = handle_option(option, spec, parser, state)? {
                    return Ok(level);
                }
            }
            Arg::Value(value) => {
                if !spec.subcommands.is_empty() && !literal {
                    let name = value.to_str().ok_or_else(|| {
                        usage_error(spec, state, "invalid UTF-8 in a command name")
                    })?;
                    let child = spec.find_subcommand(name).ok_or_else(|| {
                        usage_error(spec, state, format!("unrecognized command '{name}'"))
                    })?;
                    state.path.push(child.name);
                    return parse_level(child, parser, state);
                }
                let accepts_path = spec
                    .positionals
                    .get(state.positionals.len())
                    .is_some_and(|positional| positional.accept_non_utf8);
                if value.to_str().is_none() && !accepts_path {
                    return Err(usage_error(
                        spec,
                        state,
                        format!("invalid UTF-8 in {}", positional_name(spec)),
                    ));
                }
                state.positionals.push(value);
            }
        }
    }

    if spec.id == CommandId::Root && !state.saw_token {
        return Ok(Level::Help);
    }
    if spec.subcommand_required {
        return Err(usage_error(
            spec,
            state,
            "a command is required but none was provided",
        ));
    }
    validate(spec, state)?;
    state.leaf = Some(spec.id);
    Ok(Level::Command)
}

fn handle_option(
    option: &command::OptionSpec,
    spec: &CommandSpec,
    parser: &mut Parser,
    state: &mut ParseState,
) -> Result<Option<Level>, ParseError> {
    match option.id {
        OptionId::Help => return Ok(Some(Level::Help)),
        OptionId::Version => return Ok(Some(Level::Version)),
        _ => {}
    }
    if option.value_name.is_some() {
        let value = parser
            .value()
            .map_err(|error| lexopt_error(error, spec, state))?;
        if value.to_str().is_none() {
            return Err(usage_error(
                spec,
                state,
                format!("invalid UTF-8 in {}", option_value_name(spec, option.id)),
            ));
        }
        if !option.repeatable && state.values.contains_key(&option.id) {
            return Err(usage_error(
                spec,
                state,
                format!("{} cannot be used more than once", command::option_label(option)),
            ));
        }
        state.values.entry(option.id).or_default().push(value);
    } else if !option.repeatable && !state.flags.insert(option.id) {
        return Err(usage_error(
            spec,
            state,
            format!("{} cannot be used more than once", command::option_label(option)),
        ));
    }
    Ok(None)
}

fn validate(spec: &CommandSpec, state: &ParseState) -> Result<(), ParseError> {
    let repeats = spec.positionals.last().is_some_and(|last| last.repeatable);
    if state.positionals.len() > spec.positionals.len() && !repeats {
        let extra = state.positionals.get(spec.positionals.len()).expect("extra positional");
        return Err(usage_error(
            spec,
            state,
            format!(
                "unexpected argument '{}'",
                extra.to_string_lossy()
            ),
        ));
    }
    for (index, positional) in spec.positionals.iter().enumerate() {
        if positional.required && index >= state.positionals.len() {
            return Err(usage_error(
                spec,
                state,
                format!("missing required argument '{}'", command::positional_label(positional)),
            ));
        }
    }
    Ok(())
}

fn build_cli(root: &CommandSpec, state: &ParseState) -> Result<Cli, ParseError> {
    let leaf = command::spec_for_id(root, state.leaf.expect("parsed command has a leaf"));
    let device = match state.values.get(&OptionId::Device) {
        Some(values) => Some(utf8(
            values.first().expect("device has one value"),
            option_value_name(leaf, OptionId::Device),
            leaf,
            state,
        )?),
        None => None,
    };
    let command = match state.leaf.expect("parsed command has a leaf") {
        CommandId::Device => Command::Device { action: None },
        CommandId::DeviceList => Command::Device {
            action: Some(DeviceAction::List),
        },
        CommandId::DeviceDeveloperMode => Command::Device {
            action: Some(DeviceAction::RevealDeveloperMode),
        },
        CommandId::DeviceBattery => Command::Device {
            action: Some(DeviceAction::Battery { json: state.flags.contains(&OptionId::Json) }),
        },
        CommandId::Settings => unreachable!("settings requires a nested command"),
        CommandId::SettingsList => Command::Settings {
            action: SettingsAction::List { json: state.flags.contains(&OptionId::Json) },
        },
        CommandId::SettingsGet => {
            let key = utf8(
                state.positionals.first().expect("key is required"),
                &positional_name(leaf),
                leaf,
                state,
            )?;
            Command::Settings {
                action: SettingsAction::Get {
                    key,
                    json: state.flags.contains(&OptionId::Json),
                },
            }
        }
        CommandId::SettingsSet => {
            let mut positionals = state.positionals.iter();
            let key = utf8(
                positionals.next().expect("key is required"),
                "KEY",
                leaf,
                state,
            )?;
            let value = utf8(
                positionals.next().expect("value is required"),
                "VALUE",
                leaf,
                state,
            )?;
            Command::Settings {
                action: SettingsAction::Set {
                    key,
                    value,
                    json: state.flags.contains(&OptionId::Json),
                },
            }
        }
        CommandId::CoreDevice => unreachable!("coredevice requires a nested command"),
        CommandId::CoreDeviceProbe => Command::CoreDevice {
            action: CoreDeviceAction::Probe { json: state.flags.contains(&OptionId::Json) },
        },
        CommandId::Screenshot => {
            let path = state.positionals.first().expect("path is required").clone();
            let format = match state.values.get(&OptionId::Format) {
                Some(values) => utf8(values.first().expect("format has one value"), "FORMAT", leaf, state)?,
                None => "png".to_owned(),
            };
            Command::Screenshot { path: PathBuf::from(path), format }
        }
        CommandId::Clipboard => unreachable!("clipboard requires a nested command"),
        CommandId::ClipboardGet => Command::Clipboard { action: ClipboardAction::Get },
        CommandId::ClipboardSet => {
            let text = utf8(
                state.positionals.first().expect("text is required"),
                &positional_name(leaf),
                leaf,
                state,
            )?;
            Command::Clipboard { action: ClipboardAction::Set { text } }
        }
        CommandId::App => unreachable!("app requires a nested command"),
        CommandId::AppList => Command::App {
            action: AppAction::List { json: state.flags.contains(&OptionId::Json) },
        },
        CommandId::AppLaunch => {
            let bundle_id = utf8(
                state.positionals.first().expect("bundle id is required"),
                &positional_name(leaf),
                leaf,
                state,
            )?;
            Command::App { action: AppAction::Launch { bundle_id } }
        }
        CommandId::Orientation => unreachable!("orientation requires a nested command"),
        CommandId::OrientationRotate => {
            let direction = utf8(
                state.positionals.first().expect("direction is required"),
                &positional_name(leaf),
                leaf,
                state,
            )?;
            Command::Orientation { action: OrientationAction::Rotate { direction } }
        }
        CommandId::Springboard => unreachable!("springboard requires a nested command"),
        CommandId::SpringboardIcons => Command::Springboard {
            action: SpringboardAction::Icons { json: state.flags.contains(&OptionId::Json) },
        },
        CommandId::Shortcuts => unreachable!("shortcuts requires a nested command"),
        CommandId::ShortcutsRun => {
            let name = utf8(
                state.positionals.first().expect("name is required"),
                &positional_name(leaf),
                leaf,
                state,
            )?;
            let input = match state.values.get(&OptionId::Input) {
                Some(values) => utf8(values.first().expect("input has one value"), "INPUT", leaf, state)?,
                None => String::new(),
            };
            let bundle = match state.values.get(&OptionId::Bundle) {
                Some(values) => utf8(values.first().expect("bundle has one value"), "BUNDLE_ID", leaf, state)?,
                None => "com.apple.shortcuts".to_owned(),
            };
            Command::Shortcuts { action: ShortcutsAction::Run { name, input, bundle } }
        }
        CommandId::Hid => unreachable!("hid requires a nested command"),
        CommandId::HidTap => {
            let mut positionals = state.positionals.iter();
            let x = utf8(positionals.next().expect("x is required"), "X", leaf, state)?;
            let y = utf8(positionals.next().expect("y is required"), "Y", leaf, state)?;
            Command::Hid {
                action: HidAction::Tap { x, y },
            }
        }
        CommandId::Sync => unreachable!("sync requires a nested command"),
        CommandId::SyncMusic => {
            let source = utf8(
                state.positionals.first().expect("source is required"),
                &positional_name(leaf),
                leaf,
                state,
            )?;
            Command::Sync {
                target: SyncTarget::Music {
                    source: PathBuf::from(source),
                    dry_run: state.flags.contains(&OptionId::DryRun),
                    verify: state.flags.contains(&OptionId::Verify),
                    allow_empty: state.flags.contains(&OptionId::AllowEmpty),
                },
            }
        }
        CommandId::SyncPhotos => Command::Sync {
            target: SyncTarget::Photos,
        },
        CommandId::SyncPhotosPull => {
            let destination = utf8(
                state.positionals.first().expect("destination is required"),
                &positional_name(leaf),
                leaf,
                state,
            )?;
            Command::Sync {
                target: SyncTarget::PhotosPull {
                    destination: PathBuf::from(destination),
                    dry_run: state.flags.contains(&OptionId::DryRun),
                    verify: state.flags.contains(&OptionId::Verify),
                    metadata: state.flags.contains(&OptionId::Metadata),
                },
            }
        }
        CommandId::Root => unreachable!("a bare invocation prints help"),
    };
    Ok(Cli { device, command })
}

fn option_value_name(spec: &CommandSpec, id: OptionId) -> &str {
    spec.find_option(id)
        .and_then(|option| option.value_name)
        .unwrap_or("value")
}

fn positional_name(spec: &CommandSpec) -> String {
    spec.positionals
        .first()
        .map(command::positional_label)
        .unwrap_or_else(|| "argument".to_owned())
}

fn utf8(
    value: &OsString,
    name: &str,
    spec: &CommandSpec,
    state: &ParseState,
) -> Result<String, ParseError> {
    value.to_str().map(str::to_owned).ok_or_else(|| {
        usage_error(spec, state, format!("invalid UTF-8 in {name}"))
    })
}

fn usage_error(spec: &CommandSpec, state: &ParseState, message: impl Into<String>) -> ParseError {
    ParseError::new(
        command::command_path(&state.path),
        command::usage(spec, &state.path),
        message,
    )
}

fn lexopt_error(error: lexopt::Error, spec: &CommandSpec, state: &ParseState) -> ParseError {
    usage_error(spec, state, error.to_string())
}
