//! Command-line entry point: one schema drives parsing, help and dispatch.

mod command;
mod error;
mod help;
mod parse;
mod version;

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use parse::Invocation;

#[derive(Debug)]
pub struct Cli {
    pub device: Option<String>,
    pub command: Command,
}

#[derive(Debug)]
pub enum Command {
    Device { action: Option<DeviceAction> },
    Settings { action: SettingsAction },
    CoreDevice { action: CoreDeviceAction },
    Screenshot { path: PathBuf, format: String },
    Clipboard { action: ClipboardAction },
    App { action: AppAction },
    Orientation { action: OrientationAction },
    Springboard { action: SpringboardAction },
    Shortcuts { action: ShortcutsAction },
    Hid { action: HidAction },
    Sync { target: SyncTarget },
}

#[derive(Debug)]
pub enum DeviceAction {
    List,
    Battery { json: bool },
    RevealDeveloperMode,
}

#[derive(Debug)]
pub enum SettingsAction {
    List { json: bool },
    Get { key: String, json: bool },
    Set { key: String, value: String, json: bool },
}

#[derive(Debug)]
pub enum CoreDeviceAction {
    Probe { json: bool },
}

#[derive(Debug)]
pub enum ClipboardAction {
    Get,
    Set { text: String },
}

#[derive(Debug)]
pub enum AppAction {
    List { json: bool },
    Launch { bundle_id: String },
}

#[derive(Debug)]
pub enum OrientationAction {
    Rotate { direction: String },
}

#[derive(Debug)]
pub enum SpringboardAction {
    Icons { json: bool },
}

#[derive(Debug)]
pub enum ShortcutsAction {
    Run { name: String, input: String, bundle: String },
}

#[derive(Debug)]
pub enum HidAction {
    Tap { x: String, y: String },
}

#[derive(Debug)]
pub enum SyncTarget {
    Music {
        source: PathBuf,
        dry_run: bool,
        verify: bool,
        allow_empty: bool,
    },
    Photos,
    PhotosPull {
        destination: PathBuf,
        dry_run: bool,
        verify: bool,
        metadata: bool,
    },
}

pub fn usage_error(path: &[&str], message: impl Into<String>) -> String {
    let root = command::root_spec();
    let names: Vec<String> = path.iter().map(|part| (*part).to_owned()).collect();
    let spec = parse::spec_for_path(&root, &names).unwrap_or(&root);
    error::ParseError::new(path.join(" "), command::usage(spec, path), message).to_string()
}

pub fn run<I, T>(args: I) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    execute(args, std::io::stdout().is_terminal())
}

fn execute<I, T>(args: I, terminal: bool) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    match parse::parse(args) {
        Ok(Invocation::Run(cli)) => match crate::engine::run(cli) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("iphone: {error}");
                ExitCode::from(u8::try_from(error.code).unwrap_or(1))
            }
        },
        Ok(Invocation::Help(path)) => {
            let root = command::root_spec();
            let names: Vec<&str> = path.iter().map(String::as_str).collect();
            match parse::spec_for_path(&root, &path) {
                Ok(spec) => {
                    println!("{}", help::render(spec, &names, terminal));
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::from(2)
                }
            }
        }
        Ok(Invocation::Version) => {
            println!("{}", version::line(terminal));
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
