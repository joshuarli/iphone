use super::{
    AppAction, Cli, ClipboardAction, Command, CoreDeviceAction, DeviceAction, HidAction, OrientationAction,
    SettingsAction, ShortcutsAction, SpringboardAction, SyncTarget, command, execute, help, parse, version,
};
use crate::cli::command::{BIN, CommandId, CommandSpec, OptionId, OptionSpec};
use crate::cli::error::ParseError;
use crate::cli::parse::Invocation;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

fn words(args: &[&str]) -> Vec<OsString> {
    std::iter::once(BIN)
        .chain(args.iter().copied())
        .map(OsString::from)
        .collect()
}

fn parse_args(args: &[&str]) -> Result<Invocation, ParseError> {
    parse::parse(words(args))
}

fn code(args: &[&str], terminal: bool) -> ExitCode {
    execute(words(args), terminal)
}

fn at(haystack: &str, needle: &str) -> usize {
    haystack.find(needle).unwrap_or_else(|| panic!("missing {needle:?} in help"))
}

fn all_specs() -> Vec<CommandSpec> {
    let root = command::root_spec();
    let mut specs = Vec::new();
    command::walk(&root, &mut specs);
    specs.into_iter().cloned().collect()
}

#[test]
fn top_level_help_has_complete_reference_in_a_fixed_order() {
    let root = command::root_spec();
    let text = help::render(&root, &[], false);
    assert!(text.starts_with(
        "Mirror music, pull photos and inspect settings over USB or Wi-Fi\n\nUsage: iphone [OPTIONS] <COMMAND>\n\nCommon options:\n"
    ));
    assert!(at(&text, "Common options:") < at(&text, "Commands:"));
    assert!(at(&text, "Commands:") < at(&text, "Examples:"));
    assert!(at(&text, "Examples:") < at(&text, "Exit codes:"));
    let blocks = [
        "  device\n",
        "      list\n",
        "      reveal-developer-mode\n",
        "      battery\n",
        "  settings\n",
        "      list\n",
        "      get\n",
        "      set\n",
        "  coredevice\n",
        "      probe\n",
        "  screenshot\n",
        "  clipboard\n",
        "      get\n",
        "      set\n",
        "  app\n",
        "      list\n",
        "      launch\n",
        "  orientation\n",
        "      rotate\n",
        "  springboard\n",
        "      icons\n",
        "  shortcuts\n",
        "      run\n",
        "  hid\n",
        "      tap\n",
        "  sync\n",
        "      music\n",
        "      photos\n",
        "          pull\n",
    ];
    let mut last = 0;
    for block in blocks {
        let found = last + text[last..].find(block).unwrap_or_else(|| panic!("missing {block:?} after position {last}"));
        assert!(found > last, "out of order: {block:?}");
        last = found;
    }
    for spelling in ["-h, --help", "-d, --device <UDID>", "--version", "--json", "--dry-run", "--verify", "--allow-empty", "--metadata", "<SOURCE>", "<DESTINATION>", "<KEY>", "<VALUE>", "(required)"] {
        assert!(text.contains(spelling), "missing {spelling:?}");
    }
    assert_eq!(text.matches("--device <UDID>").count(), 1, "inherited options must appear once");
    assert!(text.contains("Usage: iphone sync photos pull [OPTIONS] <DESTINATION>"));
    assert!(!text.contains(version::FOOTER));
    assert_eq!(help::render(&root, &[], true), format!("{text}\n{}\n", version::FOOTER));
}

fn check_pages(spec: &CommandSpec, path: &mut Vec<String>) {
    path.push(spec.name.to_owned());
    if spec.id != CommandId::Root {
        let names: Vec<&str> = path.iter().map(String::as_str).collect();
        let page = help::render(spec, &names, false);
        assert!(page.contains(spec.about), "missing description for {}", spec.name);
        assert!(page.contains(&format!("Usage: {}", command::usage(spec, &names))));
        assert!(page.contains(&format!("  {}\n", spec.examples[0])));
        assert!(page.contains("Common options:"), "{} must show inherited options", spec.name);
        assert!(page.contains("See `iphone --help` for the complete reference."));
        assert!(!page.contains(version::FOOTER));
        let mut args: Vec<&str> = path[1..].iter().map(String::as_str).collect();
        args.push("-h");
        let expected: Vec<String> = path.iter().skip(1).cloned().collect();
        match parse_args(&args) {
            Ok(Invocation::Help(found)) => assert_eq!(found, expected),
            other => panic!("{} -h did not print help: {other:?}", spec.name),
        }
    }
    for child in &spec.subcommands {
        check_pages(child, path);
    }
    path.pop();
}

#[test]
fn every_command_has_a_page_and_help_before_validation() {
    check_pages(&command::root_spec(), &mut Vec::new());
}

#[test]
fn bare_invocation_prints_the_same_help_and_exits_zero() {
    match parse_args(&[]) {
        Ok(Invocation::Help(path)) => assert!(path.is_empty()),
        other => panic!("bare invocation did not print help: {other:?}"),
    }
    assert!(matches!(parse_args(&["-h"]), Ok(Invocation::Help(path)) if path.is_empty()));
    assert_eq!(code(&[], false), ExitCode::SUCCESS);
    let generated = help::render(&command::root_spec(), &[], false);
    assert!(generated.starts_with("Mirror music, pull photos and inspect settings over USB or Wi-Fi"));
}

#[test]
fn every_documented_example_parses_and_appears_in_help() {
    let text = help::render(&command::root_spec(), &[], false);
    for spec in all_specs() {
        for example in spec.examples {
            let parts: Vec<&str> = example.split_whitespace().collect();
            assert_eq!(parts.first(), Some(&BIN));
            let tail: Vec<&str> = parts.into_iter().skip(1).collect();
            assert!(parse::parse(words(&tail)).is_ok(), "example failed: {example}");
            assert!(text.contains(&format!("  {example}\n")), "example absent from help: {example}");
        }
    }
}

#[test]
fn version_identifies_the_build_and_hides_the_footer_when_redirected() {
    let plain = format!("iphone {} (git {})", env!("CARGO_PKG_VERSION"), version::GIT_SHA);
    assert_eq!(version::line(false), plain);
    assert_eq!(version::line(true), format!("{plain}\n{}\n", version::FOOTER).trim_end_matches('\n'));
    assert!(version::GIT_SHA.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert!(!matches!(version::GIT_SHA, "unknown" | "dirty"));
    assert!(matches!(parse_args(&["--version"]), Ok(Invocation::Version)));
    assert!(matches!(parse_args(&["-V"]), Ok(Invocation::Version)));
    assert!(matches!(parse_args(&["-Vh"]), Ok(Invocation::Version)));
    assert!(matches!(parse_args(&["-hV"]), Ok(Invocation::Help(_))));
    assert_eq!(code(&["--version"], false), ExitCode::SUCCESS);
}

#[test]
fn command_routes_use_one_selected_device_in_either_position() {
    let Invocation::Run(Cli { device, command }) = parse_args(&[
        "-d", "ABC123", "sync", "music", "/Music", "--dry-run",
    ]).expect("music parses") else {
        panic!("expected a command");
    };
    assert_eq!(device.as_deref(), Some("ABC123"));
    match command {
        Command::Sync { target: SyncTarget::Music { source, dry_run, verify, allow_empty } } => {
            assert_eq!(source, PathBuf::from("/Music"));
            assert!(dry_run && !verify && !allow_empty);
        }
        _ => panic!("expected music sync"),
    }

    let Invocation::Run(Cli { device, command }) = parse_args(&[
        "sync", "music", "/Music", "--verify", "--allow-empty", "-d", "ABC123",
    ]).expect("music parses") else {
        panic!("expected a command");
    };
    assert_eq!(device.as_deref(), Some("ABC123"));
    match command {
        Command::Sync { target: SyncTarget::Music { verify, allow_empty, .. } } => {
            assert!(verify && allow_empty);
        }
        _ => panic!("expected music sync"),
    }

    let Invocation::Run(Cli { command, .. }) = parse_args(&["device"]).expect("device parses") else {
        panic!("expected a command");
    };
    assert!(matches!(command, Command::Device { action: None }));
    let Invocation::Run(Cli { command, .. }) = parse_args(&["device", "list"]).expect("list parses") else {
        panic!("expected a command");
    };
    assert!(matches!(command, Command::Device { action: Some(DeviceAction::List) }));
    let Invocation::Run(Cli { command, .. }) = parse_args(&["sync", "photos"]).expect("photos parses") else {
        panic!("expected a command");
    };
    assert!(matches!(command, Command::Sync { target: SyncTarget::Photos }));
}

#[test]
fn photos_pull_parses_the_metadata_flag() {
    let Invocation::Run(Cli { command, .. }) = parse_args(&[
        "sync", "photos", "pull", "/Pictures", "--metadata",
    ]).expect("pull parses") else {
        panic!("expected a command");
    };
    match command {
        Command::Sync { target: SyncTarget::PhotosPull { metadata, .. } } => assert!(metadata),
        _ => panic!("expected photos pull"),
    }
}

#[test]
fn nested_photos_pull_parses_with_its_own_flags() {
    let Invocation::Run(Cli { device, command }) = parse_args(&[
        "-d", "ABC123", "sync", "photos", "pull", "/Pictures", "--dry-run", "--verify",
    ]).expect("pull parses") else {
        panic!("expected a command");
    };
    assert_eq!(device.as_deref(), Some("ABC123"));
    match command {
        Command::Sync { target: SyncTarget::PhotosPull { destination, dry_run, verify, metadata } } => {
            assert_eq!(destination, PathBuf::from("/Pictures"));
            assert!(dry_run && verify);
            assert!(!metadata);
        }
        _ => panic!("expected photos pull"),
    }
}

#[test]
fn device_battery_parses_with_json() {
    let Invocation::Run(Cli { command, .. }) =
        parse_args(&["device", "battery", "--json"]).unwrap()
    else {
        panic!("expected device battery");
    };
    assert!(matches!(
        command,
        Command::Device { action: Some(DeviceAction::Battery { json: true }) }
    ));
}

#[test]
fn settings_commands_parse_with_json_and_a_key() {
    let Invocation::Run(Cli { command, .. }) = parse_args(&["settings", "list", "--json"]).unwrap()
    else {
        panic!("expected settings list");
    };
    assert!(matches!(
        command,
        Command::Settings { action: SettingsAction::List { json: true } }
    ));

    let Invocation::Run(Cli { command, .. }) =
        parse_args(&["-d", "ABC123", "settings", "get", "device-name"]).unwrap()
    else {
        panic!("expected settings get");
    };
    match command {
        Command::Settings { action: SettingsAction::Get { key, json } } => {
            assert_eq!(key, "device-name");
            assert!(!json);
        }
        _ => panic!("expected settings get"),
    }
}

#[test]
fn settings_set_parses_key_and_value() {
    let Invocation::Run(Cli { command, .. }) =
        parse_args(&["settings", "set", "device-name", "Joshua's iPhone", "--json"]).unwrap()
    else {
        panic!("expected settings set");
    };
    match command {
        Command::Settings { action: SettingsAction::Set { key, value, json } } => {
            assert_eq!(key, "device-name");
            assert_eq!(value, "Joshua's iPhone");
            assert!(json);
        }
        _ => panic!("expected settings set"),
    }
    assert!(parse_args(&["settings", "set", "device-name"]).is_err());
}

#[test]
fn coredevice_probe_parses_with_json() {
    let Invocation::Run(Cli { command, .. }) =
        parse_args(&["coredevice", "probe", "--json"]).unwrap()
    else {
        panic!("expected coredevice probe");
    };
    assert!(matches!(
        command,
        Command::CoreDevice { action: CoreDeviceAction::Probe { json: true } }
    ));
}

#[test]
fn hid_tap_parses_coordinates() {
    let Invocation::Run(Cli { command, .. }) = parse_args(&["hid", "tap", "32768", "100"]).unwrap()
    else {
        panic!("expected hid tap");
    };
    assert!(matches!(command, Command::Hid { action: HidAction::Tap { x, y } } if x == "32768" && y == "100"));
    assert_eq!(code(&["hid", "tap", "not-a-number", "1"], false), ExitCode::from(2));
}

#[test]
fn screenshot_accepts_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;
    let bad = OsString::from_vec(vec![0xff, 0xfe]);
    let mut args = words(&["screenshot"]);
    args.push(bad.clone());
    let Invocation::Run(Cli { command, .. }) = parse::parse(args).unwrap() else {
        panic!("expected screenshot");
    };
    match command {
        Command::Screenshot { path, .. } => assert_eq!(path.as_os_str(), bad),
        _ => panic!("expected screenshot"),
    }
}

#[test]
fn reveal_developer_mode_parses() {
    assert!(matches!(
        parse_args(&["device", "reveal-developer-mode"]),
        Ok(Invocation::Run(Cli { command: Command::Device { action: Some(DeviceAction::RevealDeveloperMode) }, .. }))
    ));
}

#[test]
fn invalid_control_values_exit_two_before_using_the_device() {
    assert_eq!(code(&["screenshot", "screen.png", "--format=gif"], false), ExitCode::from(2));
    assert_eq!(code(&["orientation", "rotate", "up"], false), ExitCode::from(2));
}

#[test]
fn device_control_commands_parse_their_arguments() {
    let Invocation::Run(Cli { command, .. }) = parse_args(&["screenshot", "screen.png"]).unwrap()
    else {
        panic!("expected screenshot");
    };
    match command {
        Command::Screenshot { path, format } => {
            assert_eq!(path, PathBuf::from("screen.png"));
            assert_eq!(format, "png");
        }
        _ => panic!("expected screenshot"),
    }
    let Invocation::Run(Cli { command, .. }) =
        parse_args(&["screenshot", "screen.jpg", "--format=jpeg"]).unwrap()
    else {
        panic!("expected screenshot with format");
    };
    assert!(matches!(command, Command::Screenshot { format, .. } if format == "jpeg"));

    let Invocation::Run(Cli { command, .. }) = parse_args(&["clipboard", "set", "copied"]).unwrap()
    else {
        panic!("expected clipboard set");
    };
    assert!(matches!(command, Command::Clipboard { action: ClipboardAction::Set { text } } if text == "copied"));
    assert!(matches!(
        parse_args(&["clipboard", "get"]),
        Ok(Invocation::Run(Cli { command: Command::Clipboard { action: ClipboardAction::Get }, .. }))
    ));

    let Invocation::Run(Cli { command, .. }) = parse_args(&["app", "launch", "com.apple.Maps"]).unwrap()
    else {
        panic!("expected app launch");
    };
    assert!(matches!(command, Command::App { action: AppAction::Launch { bundle_id } } if bundle_id == "com.apple.Maps"));
    assert!(matches!(
        parse_args(&["app", "list", "--json"]),
        Ok(Invocation::Run(Cli { command: Command::App { action: AppAction::List { json: true } }, .. }))
    ));
    assert!(matches!(
        parse_args(&["orientation", "rotate", "left"]),
        Ok(Invocation::Run(Cli { command: Command::Orientation { action: OrientationAction::Rotate { direction } }, .. })) if direction == "left"
    ));
    assert!(matches!(
        parse_args(&["springboard", "icons", "--json"]),
        Ok(Invocation::Run(Cli { command: Command::Springboard { action: SpringboardAction::Icons { json: true } }, .. }))
    ));
}

#[test]
fn shortcuts_run_parses_name_input_and_bundle() {
    let Invocation::Run(Cli { command, .. }) =
        parse_args(&["shortcuts", "run", "ChargeLimit", "--input", "80"]).unwrap()
    else {
        panic!("expected shortcuts run");
    };
    match command {
        Command::Shortcuts { action: ShortcutsAction::Run { name, input, bundle } } => {
            assert_eq!(name, "ChargeLimit");
            assert_eq!(input, "80");
            assert_eq!(bundle, "com.apple.shortcuts");
        }
        _ => panic!("expected shortcuts run"),
    }
}

#[test]
fn equals_forms_short_clusters_and_double_dash_work() {
    let Invocation::Run(Cli { device, .. }) =
        parse_args(&["--device=ABC123", "sync", "music", "/Music"]).expect("equals form parses")
    else {
        panic!("expected a command");
    };
    assert_eq!(device.as_deref(), Some("ABC123"));
    let Invocation::Run(Cli { device, .. }) =
        parse_args(&["-dABC123", "sync", "music", "/Music"]).expect("attached short value parses")
    else {
        panic!("expected a command");
    };
    assert_eq!(device.as_deref(), Some("ABC123"));
    assert!(matches!(parse_args(&["-hd"]), Ok(Invocation::Help(_))));
    let Invocation::Run(Cli { command, .. }) =
        parse_args(&["sync", "music", "--", "/Music"]).expect("literal positional parses")
    else {
        panic!("expected a command");
    };
    assert!(matches!(command, Command::Sync { target: SyncTarget::Music { .. } }));
    let Invocation::Run(Cli { command, .. }) =
        parse_args(&["sync", "music", "--", "--dry-run"]).expect("literal after -- parses")
    else {
        panic!("expected a command");
    };
    match command {
        Command::Sync { target: SyncTarget::Music { source, dry_run, .. } } => {
            assert_eq!(source, PathBuf::from("--dry-run"));
            assert!(!dry_run);
        }
        _ => panic!("expected music sync"),
    }
}

#[test]
fn usage_errors_name_the_command_and_suggest_help_with_exit_two() {
    let cases: &[(&[&str], &str, &str)] = &[
        (&["frobnicate"], "iphone: unrecognized command 'frobnicate'", "Usage: iphone [OPTIONS] <COMMAND>"),
        (&["sync", "music", "/Music", "--bogus"], "iphone sync music: unexpected argument '--bogus'", "Usage: iphone sync music [OPTIONS] <SOURCE>"),
        (&["-d"], "iphone: ", "Usage: iphone [OPTIONS] <COMMAND>"),
        (&["-d", "A", "-d", "B", "device"], "iphone: -d, --device <UDID> cannot be used more than once", "Usage: iphone [OPTIONS] <COMMAND>"),
        (&["device", "extra"], "iphone device: unrecognized command 'extra'", "Usage: iphone device"),
        (&["sync", "music", "/Music", "extra"], "iphone sync music: unexpected argument 'extra'", "Usage: iphone sync music"),
        (&["sync", "music"], "iphone sync music: missing required argument '<SOURCE>'", "Usage: iphone sync music"),
        (&["sync"], "iphone sync: a command is required", "Usage: iphone sync"),
        (&["sync", "photos", "pull"], "iphone sync photos pull: missing required argument '<DESTINATION>'", "Usage: iphone sync photos pull"),
        (&["sync", "photos", "nope"], "iphone sync photos: unrecognized command 'nope'", "Usage: iphone sync photos"),
    ];
    for (args, prefix, usage) in cases {
        let error = parse_args(args).expect_err("usage error expected");
        let text = error.to_string();
        assert!(text.starts_with(prefix), "{args:?}: {text}");
        assert!(text.contains(usage), "{args:?}: {text}");
        assert!(text.contains("Try 'iphone -h' for help."), "{args:?}: {text}");
        assert_eq!(code(args, false), ExitCode::from(2), "{args:?}");
    }
}

#[test]
fn unsupported_and_pull_commands_are_parsed_without_touching_hardware() {
    assert_eq!(code(&["sync", "photos"], false), ExitCode::from(2));
    let invocation = parse_args(&["sync", "photos", "pull", "/Pictures"]).unwrap();
    assert!(matches!(
        invocation,
        Invocation::Run(Cli {
            command: Command::Sync { target: SyncTarget::PhotosPull { .. } },
            ..
        })
    ));
}

#[cfg(unix)]
#[test]
fn non_utf8_values_are_rejected_before_dispatch() {
    use std::os::unix::ffi::OsStringExt;
    let bad = OsString::from_vec(vec![0xff, 0xfe]);
    let prefixes: [&[&str]; 4] = [&["-d"], &["sync", "music"], &["sync", "photos", "pull"], &[]];
    for prefix in prefixes {
        let mut args: Vec<OsString> = words(prefix);
        args.push(bad.clone());
        let error = parse::parse(args).expect_err("non-UTF-8 must fail");
        assert!(error.to_string().contains("invalid UTF-8"), "{error}");
    }
}

#[test]
fn metadata_is_complete_and_collision_free() {
    let specs = all_specs();
    let mut command_ids = BTreeSet::new();
    let mut option_ids = BTreeSet::new();
    for spec in &specs {
        assert!(command_ids.insert(spec.id), "duplicate command id {:?}", spec.id);
        assert!(!spec.about.is_empty(), "{} has no description", spec.name);
        assert!(!spec.examples.is_empty(), "{} has no example", spec.name);
        let mut longs = BTreeSet::new();
        let mut shorts = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut positionals = BTreeSet::new();
        for option in &spec.options {
            assert!(longs.insert(option.long), "duplicate long option --{}", option.long);
            if let Some(short) = option.short {
                assert!(shorts.insert(short), "duplicate short option -{short}");
            }
            assert!(!option.help.is_empty(), "--{} has no help", option.long);
            if option.value_name.is_some() {
                assert!(option.value_name.unwrap().chars().all(|c| c.is_ascii_uppercase() || c == '_'));
            }
            option_ids.insert(option.id);
        }
        for child in &spec.subcommands {
            assert!(names.insert(child.name), "duplicate subcommand {}", child.name);
        }
        for positional in &spec.positionals {
            assert!(positionals.insert(positional.name), "duplicate positional {}", positional.name);
            assert!(!positional.help.is_empty());
        }
    }
    for id in [
        CommandId::Root, CommandId::Device, CommandId::DeviceList, CommandId::DeviceBattery,
        CommandId::DeviceDeveloperMode, CommandId::Settings,
        CommandId::SettingsList, CommandId::SettingsGet, CommandId::SettingsSet,
        CommandId::CoreDevice, CommandId::CoreDeviceProbe, CommandId::Screenshot,
        CommandId::Clipboard, CommandId::ClipboardGet, CommandId::ClipboardSet,
        CommandId::App, CommandId::AppList, CommandId::AppLaunch,
        CommandId::Orientation, CommandId::OrientationRotate,
        CommandId::Springboard, CommandId::SpringboardIcons,
        CommandId::Shortcuts, CommandId::ShortcutsRun, CommandId::Hid, CommandId::HidTap, CommandId::Sync,
        CommandId::SyncMusic, CommandId::SyncPhotos, CommandId::SyncPhotosPull,
    ] {
        assert!(command_ids.contains(&id), "{id:?} is missing from the schema");
    }
    for id in [
        OptionId::Help, OptionId::Version, OptionId::Device, OptionId::Format, OptionId::Input,
        OptionId::Bundle, OptionId::Json,
        OptionId::DryRun, OptionId::Verify, OptionId::AllowEmpty,
    ] {
        assert!(option_ids.contains(&id), "{id:?} is missing from the schema");
    }
}

#[test]
fn parsers_do_not_repeat_schema_spellings() {
    let parser = include_str!("parse.rs");
    let renderer = include_str!("help.rs");
    for spec in all_specs() {
        assert!(!parser.contains(&format!("\"{}\"", spec.name)), "hand-written command {}", spec.name);
        assert!(!renderer.contains(&format!("\"{}\"", spec.name)));
        for option in &spec.options {
            assert!(!parser.contains(&format!("\"{}\"", option.long)), "hand-written option --{}", option.long);
            assert!(!renderer.contains(&format!("\"{}\"", option.long)));
            if let Some(short) = option.short {
                assert!(!parser.contains(&format!("'-{short}'")));
            }
        }
    }
}

#[test]
fn cli_modules_have_no_glob_imports() {
    let sources = [
        include_str!("mod.rs"),
        include_str!("command.rs"),
        include_str!("error.rs"),
        include_str!("help.rs"),
        include_str!("parse.rs"),
        include_str!("version.rs"),
    ];
    for source in sources {
        for pattern in ["use super::*", "use crate::*", "use crate::cli::*", "lexopt::prelude::*"] {
            assert!(!source.contains(pattern), "glob import {pattern:?}");
        }
    }
}

#[test]
fn docs_match_generated_help() {
    let docs = include_str!("../../docs/cli.md");
    let readme = include_str!("../../README.md");
    let generated = help::render(&command::root_spec(), &[], false);
    assert!(docs.contains(&generated), "docs/cli.md must embed the generated help");
    for spec in all_specs() {
        for option in &spec.options {
            assert!(docs.contains(option.long), "docs/cli.md omits --{}", option.long);
        }
        for positional in &spec.positionals {
            assert!(docs.contains(positional.name), "docs/cli.md omits {}", positional.name);
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for line in generated.lines().filter(|line| line.starts_with("  iphone ")) {
        let example = line.trim();
        assert!(seen.insert(example), "help repeats the example {example:?}");
    }
    assert!(readme.contains("iphone device list"));
    assert!(readme.contains("iphone sync photos"));
    assert!(readme.contains("sync photos pull"));
    assert!(readme.contains("--allow-empty"));
}

#[test]
fn option_renderer_shows_defaults_env_and_repeats() {
    let mut option: OptionSpec = command::flag(OptionId::Verify, Some('v'), "verify", "verify assets", false);
    option = command::with_default(option, "off");
    option = command::with_env(option, "IPHONE_VERIFY");
    option = command::repeatable(option);
    let line = help::option_line(&option);
    assert!(line.contains("-v, --verify"));
    assert!(line.contains("(repeatable)"));
    assert!(line.contains("[default: off]"));
    assert!(line.contains("[env: IPHONE_VERIFY]"));
}
