//! The command surface as data: parsing, validation, usage and help all read
//! these specs.

pub const BIN: &str = "iphone";

pub const ABOUT: &str = "Mirror music, pull photos and inspect settings over USB or Wi-Fi";

pub const EXIT_CODES: &str = "\
Exit codes:
  0 success or no-op   1 I/O or internal error   2 usage or unsupported command
  3 device or pairing   4 source, preflight or catalogue   5 mutation
Ctrl-C stops after the current operation; a second Ctrl-C forces exit. The
shell reports 130 for SIGINT or 143 for SIGTERM. Saved files are kept; rerun
resumes.";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CommandId {
    #[default]
    Root,
    Device,
    DeviceList,
    DeviceBattery,
    DeviceDeveloperMode,
    Settings,
    SettingsList,
    SettingsGet,
    SettingsSet,
    CoreDevice,
    CoreDeviceProbe,
    Screenshot,
    Clipboard,
    ClipboardGet,
    ClipboardSet,
    App,
    AppList,
    AppLaunch,
    Orientation,
    OrientationRotate,
    Springboard,
    SpringboardIcons,
    Shortcuts,
    ShortcutsRun,
    Hid,
    HidTap,
    Sync,
    SyncMusic,
    SyncPhotos,
    SyncPhotosPull,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OptionId {
    Help,
    Version,
    Device,
    Format,
    Input,
    Bundle,
    Json,
    DryRun,
    Verify,
    AllowEmpty,
    Metadata,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct OptionSpec {
    pub id: OptionId,
    pub short: Option<char>,
    pub long: &'static str,
    pub value_name: Option<&'static str>,
    pub repeatable: bool,
    pub default: Option<&'static str>,
    pub env: Option<&'static str>,
    pub help: &'static str,
    pub inherited: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PositionalSpec {
    pub name: &'static str,
    pub required: bool,
    pub repeatable: bool,
    pub help: &'static str,
    pub accept_non_utf8: bool,
}

#[derive(Clone, Debug)]
pub struct CommandSpec {
    pub id: CommandId,
    pub name: &'static str,
    pub about: &'static str,
    pub options: Vec<OptionSpec>,
    pub positionals: Vec<PositionalSpec>,
    pub subcommands: Vec<CommandSpec>,
    pub examples: &'static [&'static str],
    pub subcommand_required: bool,
}

const ROOT_EXAMPLES: &[&str] = &["iphone -d ABC123 sync music ~/Music --dry-run"];
const DEVICE_EXAMPLES: &[&str] = &["iphone device"];
const DEVICE_LIST_EXAMPLES: &[&str] = &["iphone device list"];
const DEVICE_BATTERY_EXAMPLES: &[&str] = &["iphone device battery --json"];
const DEVICE_DEVELOPER_MODE_EXAMPLES: &[&str] = &["iphone device reveal-developer-mode"];
const SETTINGS_EXAMPLES: &[&str] = &["iphone settings list --json"];
const SETTINGS_LIST_EXAMPLES: &[&str] = &["iphone settings list --json"];
const SETTINGS_GET_EXAMPLES: &[&str] = &["iphone settings get device-name"];
const SETTINGS_SET_EXAMPLES: &[&str] = &["iphone settings set device-name Joshua-iPhone"];
const COREDEVICE_EXAMPLES: &[&str] = &["iphone coredevice probe --json"];
const COREDEVICE_PROBE_EXAMPLES: &[&str] = &["iphone coredevice probe --json"];
const SCREENSHOT_EXAMPLES: &[&str] = &["iphone screenshot screen.png"];
const CLIPBOARD_EXAMPLES: &[&str] = &["iphone clipboard get"];
const CLIPBOARD_GET_EXAMPLES: &[&str] = &["iphone clipboard get"];
const CLIPBOARD_SET_EXAMPLES: &[&str] = &["iphone clipboard set copied"];
const APP_EXAMPLES: &[&str] = &["iphone app list --json"];
const APP_LIST_EXAMPLES: &[&str] = &["iphone app list --json"];
const APP_LAUNCH_EXAMPLES: &[&str] = &["iphone app launch com.apple.Maps"];
const ORIENTATION_EXAMPLES: &[&str] = &["iphone orientation rotate left"];
const ORIENTATION_ROTATE_EXAMPLES: &[&str] = &["iphone orientation rotate left"];
const SPRINGBOARD_EXAMPLES: &[&str] = &["iphone springboard icons --json"];
const SPRINGBOARD_ICONS_EXAMPLES: &[&str] = &["iphone springboard icons --json"];
const SHORTCUTS_EXAMPLES: &[&str] = &["iphone shortcuts run ChargeLimit --input 80"];
const SHORTCUTS_RUN_EXAMPLES: &[&str] = &["iphone shortcuts run ChargeLimit --input 80"];
const HID_EXAMPLES: &[&str] = &["iphone hid tap 32768 32768"];
const HID_TAP_EXAMPLES: &[&str] = &["iphone hid tap 32768 32768"];
const SYNC_EXAMPLES: &[&str] = &["iphone sync music ~/Music --dry-run"];
const MUSIC_EXAMPLES: &[&str] = &[
    "iphone -d ABC123 sync music ~/Music --dry-run",
    "iphone -d ABC123 sync music ~/Music",
    "iphone -d ABC123 sync music ~/Music --verify",
    "iphone sync music ~/Music --allow-empty",
];
const PHOTOS_EXAMPLES: &[&str] = &["iphone sync photos pull ~/Pictures/Archive"];
const PULL_EXAMPLES: &[&str] = &[
    "iphone -d ABC123 sync photos pull ~/Pictures/Archive --dry-run",
    "iphone -d ABC123 sync photos pull ~/Pictures/Archive",
    "iphone sync photos pull ~/Pictures/Archive --verify",
];

pub fn root_spec() -> CommandSpec {
    let globals = vec![
        flag(
            OptionId::Help,
            Some('h'),
            "help",
            "print help for this command, or the full reference at the top level",
            true,
        ),
        flag(
            OptionId::Version,
            Some('V'),
            "version",
            "print the version and source revision",
            false,
        ),
        value(
            OptionId::Device,
            Some('d'),
            "device",
            "UDID",
            "target one iPhone by UDID (required when more than one is attached)",
            true,
        ),
    ];
    let inherited = inherited_options(&globals);
    CommandSpec {
        id: CommandId::Root,
        name: BIN,
        about: ABOUT,
        options: globals,
        positionals: Vec::new(),
        subcommands: vec![
            device_spec(&inherited),
            settings_spec(&inherited),
            coredevice_spec(&inherited),
            screenshot_spec(&inherited),
            clipboard_spec(&inherited),
            app_spec(&inherited),
            orientation_spec(&inherited),
            springboard_spec(&inherited),
            shortcuts_spec(&inherited),
            hid_spec(&inherited),
            sync_spec(&inherited),
        ],
        examples: ROOT_EXAMPLES,
        subcommand_required: true,
    }
}

pub const fn flag(
    id: OptionId,
    short: Option<char>,
    long: &'static str,
    help: &'static str,
    inherited: bool,
) -> OptionSpec {
    OptionSpec {
        id,
        short,
        long,
        value_name: None,
        repeatable: false,
        default: None,
        env: None,
        help,
        inherited,
    }
}

pub const fn value(
    id: OptionId,
    short: Option<char>,
    long: &'static str,
    value_name: &'static str,
    help: &'static str,
    inherited: bool,
) -> OptionSpec {
    OptionSpec {
        id,
        short,
        long,
        value_name: Some(value_name),
        repeatable: false,
        default: None,
        env: None,
        help,
        inherited,
    }
}

pub const fn with_default(mut option: OptionSpec, default: &'static str) -> OptionSpec {
    option.default = Some(default);
    option
}

#[cfg(test)]
pub const fn with_env(mut option: OptionSpec, env: &'static str) -> OptionSpec {
    option.env = Some(env);
    option
}

#[cfg(test)]
pub const fn repeatable(mut option: OptionSpec) -> OptionSpec {
    option.repeatable = true;
    option
}

pub const fn positional(
    name: &'static str,
    required: bool,
    help: &'static str,
) -> PositionalSpec {
    PositionalSpec {
        name,
        required,
        repeatable: false,
        help,
        accept_non_utf8: false,
    }
}

pub const fn positional_path(
    name: &'static str,
    required: bool,
    help: &'static str,
) -> PositionalSpec {
    PositionalSpec {
        name,
        required,
        repeatable: false,
        help,
        accept_non_utf8: true,
    }
}

fn inherited_options(options: &[OptionSpec]) -> Vec<OptionSpec> {
    options.iter().copied().filter(|option| option.inherited).collect()
}

#[derive(Default)]
struct ChildSpec {
    id: CommandId,
    name: &'static str,
    about: &'static str,
    local_options: Vec<OptionSpec>,
    positionals: Vec<PositionalSpec>,
    subcommands: Vec<CommandSpec>,
    examples: &'static [&'static str],
    subcommand_required: bool,
}

fn child(spec: ChildSpec, inherited: &[OptionSpec]) -> CommandSpec {
    let ChildSpec { id, name, about, local_options: mut options, positionals, subcommands, examples, subcommand_required } = spec;
    options.extend_from_slice(inherited);
    CommandSpec {
        id,
        name,
        about,
        options,
        positionals,
        subcommands,
        examples,
        subcommand_required,
    }
}

fn device_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::Device,
            name: "device",
            about: "Show the active iPhone, or list attached phones.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::DeviceList,
                        name: "list",
                        about: "List attached devices, names, iOS versions and pairing state.",
                        examples: DEVICE_LIST_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
                child(
                    ChildSpec {
                        id: CommandId::DeviceDeveloperMode,
                        name: "reveal-developer-mode",
                        about: "Reveal the Developer Mode toggle in Settings without enabling it.",
                        examples: DEVICE_DEVELOPER_MODE_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
                child(
                    ChildSpec {
                        id: CommandId::DeviceBattery,
                        name: "battery",
                        about: "Report the device's gas-gauge data as the phone reports it.",
                        local_options: vec![
                            flag(
                                OptionId::Json,
                                None,
                                "json",
                                "print the gas-gauge dictionary as JSON",
                                false,
                            )],
                        examples: DEVICE_BATTERY_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
            ],
            examples: DEVICE_EXAMPLES,
            ..Default::default()
        },
        inherited,
    )
}

fn settings_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::Settings,
            name: "settings",
            about: "Inspect settings and their observed capabilities on the selected phone.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::SettingsList,
                        name: "list",
                        about: "List declared settings with what this phone actually reports.",
                        local_options: vec![
                            flag(
                                OptionId::Json,
                                None,
                                "json",
                                "print the capability record as JSON",
                                false,
                            )],
                        examples: SETTINGS_LIST_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
                child(
                    ChildSpec {
                        id: CommandId::SettingsGet,
                        name: "get",
                        about: "Read one declared setting from the selected phone.",
                        local_options: vec![
                            flag(
                                OptionId::Json,
                                None,
                                "json",
                                "print the value as JSON",
                                false,
                            )],
                        positionals: vec![positional("KEY", true, "declared setting to read")],
                        examples: SETTINGS_GET_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
                child(
                    ChildSpec {
                        id: CommandId::SettingsSet,
                        name: "set",
                        about: "Write one declared setting and read it back.",
                        local_options: vec![
                            flag(
                                OptionId::Json,
                                None,
                                "json",
                                "print the write outcome as JSON",
                                false,
                            )],
                        positionals: vec![
                            positional("KEY", true, "declared setting to write"),
                            positional("VALUE", true, "value to write"),
                        ],
                        examples: SETTINGS_SET_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
            ],
            examples: SETTINGS_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn coredevice_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::CoreDevice,
            name: "coredevice",
            about: "Inspect the USB CoreDevice tunnel and its discovered services.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::CoreDeviceProbe,
                        name: "probe",
                        about: "Open a scoped tunnel and report the RSD service map.",
                        local_options: vec![
                            flag(
                                OptionId::Json,
                                None,
                                "json",
                                "print the probe result as JSON",
                                false,
                            )],
                        examples: COREDEVICE_PROBE_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                )],
            examples: COREDEVICE_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn screenshot_spec(inherited: &[OptionSpec]) -> CommandSpec {
    child(
        ChildSpec {
            id: CommandId::Screenshot,
            name: "screenshot",
            about: "Capture the phone's screen to a local file.",
            local_options: vec![with_default(
                value(
                    OptionId::Format,
                    None,
                    "format",
                    "FORMAT",
                    "image encoding: png or jpeg",
                    false,
                ),
                "png",
            )],
            positionals: vec![positional_path("PATH", true, "local file to write")],
            examples: SCREENSHOT_EXAMPLES,
            ..Default::default()
        },
        inherited,
    )
}

fn clipboard_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::Clipboard,
            name: "clipboard",
            about: "Read or replace the phone's general clipboard.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::ClipboardGet,
                        name: "get",
                        about: "Print text from the phone's clipboard.",
                        examples: CLIPBOARD_GET_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
                child(
                    ChildSpec {
                        id: CommandId::ClipboardSet,
                        name: "set",
                        about: "Replace the phone's clipboard with text.",
                        positionals: vec![positional("TEXT", true, "text to place on the clipboard")],
                        examples: CLIPBOARD_SET_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
            ],
            examples: CLIPBOARD_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn app_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::App,
            name: "app",
            about: "Inspect installed apps and launch one by bundle ID.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::AppList,
                        name: "list",
                        about: "List apps reported by the phone.",
                        local_options: vec![
                            flag(OptionId::Json, None, "json", "print the app list as JSON", false)],
                        examples: APP_LIST_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
                child(
                    ChildSpec {
                        id: CommandId::AppLaunch,
                        name: "launch",
                        about: "Launch an installed app by bundle identifier.",
                        positionals: vec![positional("BUNDLE_ID", true, "bundle identifier to launch")],
                        examples: APP_LAUNCH_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
            ],
            examples: APP_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn orientation_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::Orientation,
            name: "orientation",
            about: "Report and change the phone's orientation.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::OrientationRotate,
                        name: "rotate",
                        about: "Rotate the phone and report the resulting state.",
                        positionals: vec![positional("DIRECTION", true, "left or right")],
                        examples: ORIENTATION_ROTATE_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                )],
            examples: ORIENTATION_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn springboard_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::Springboard,
            name: "springboard",
            about: "Read home-screen state from SpringBoard Services.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::SpringboardIcons,
                        name: "icons",
                        about: "Read the home-screen icon layout without changing it.",
                        local_options: vec![
                            flag(OptionId::Json, None, "json", "print the icon state as JSON", false)],
                        examples: SPRINGBOARD_ICONS_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                )],
            examples: SPRINGBOARD_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn shortcuts_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::Shortcuts,
            name: "shortcuts",
            about: "Launch an installed shortcut through a URL payload.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::ShortcutsRun,
                        name: "run",
                        about: "Launch a named shortcut; completion is not claimed.",
                        local_options: vec![
                            value(
                                OptionId::Input,
                                None,
                                "input",
                                "INPUT",
                                "text input passed to the shortcut",
                                false,
                            ),
                            with_default(
                                value(
                                    OptionId::Bundle,
                                    None,
                                    "bundle",
                                    "BUNDLE_ID",
                                    "bundle identifier of the Shortcuts app",
                                    false,
                                ),
                                "com.apple.shortcuts",
                            ),
                        ],
                        positionals: vec![positional("NAME", true, "installed shortcut name")],
                        examples: SHORTCUTS_RUN_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                )],
            examples: SHORTCUTS_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn hid_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::Hid,
            name: "hid",
            about: "Send touch input over CoreDevice with a display session.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::HidTap,
                        name: "tap",
                        about: "Hold and release one touch; screen coordinates are 0-65535.",
                        positionals: vec![
                            positional("X", true, "horizontal position, 0-65535"),
                            positional("Y", true, "vertical position, 0-65535"),
                        ],
                        examples: HID_TAP_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                )],
            examples: HID_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn sync_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::Sync,
            name: "sync",
            about: "Sync a media kind with the selected phone.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::SyncMusic,
                        name: "music",
                        about: "Make a music folder authoritative for the phone's Music app.",
                        local_options: vec![
                            flag(
                                OptionId::DryRun,
                                None,
                                "dry-run",
                                "plan and verify without any catalogue, media or staging mutation",
                                false,
                            ),
                            flag(
                                OptionId::Verify,
                                None,
                                "verify",
                                "rehash all source and phone audio before planning",
                                false,
                            ),
                            flag(
                                OptionId::AllowEmpty,
                                None,
                                "allow-empty",
                                "allow an intentionally empty source to clear the phone",
                                false,
                            ),
                        ],
                        positionals: vec![positional(
                            "SOURCE",
                            true,
                            "local music folder to mirror into the phone",
                        )],
                        examples: MUSIC_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                ),
                photos_spec(&nested),
            ],
            examples: SYNC_EXAMPLES,
            subcommand_required: true,
            ..Default::default()
        },
        inherited,
    )
}

fn photos_spec(inherited: &[OptionSpec]) -> CommandSpec {
    let nested = inherited_options(inherited);
    child(
        ChildSpec {
            id: CommandId::SyncPhotos,
            name: "photos",
            about: "Pull photos from the selected iPhone to a local directory.",
            subcommands: vec![
                child(
                    ChildSpec {
                        id: CommandId::SyncPhotosPull,
                        name: "pull",
                        about: "Pull accessible original media from the iPhone into a local archive.",
                        local_options: vec![
                            flag(
                                OptionId::DryRun,
                                None,
                                "dry-run",
                                "print the plan without creating the destination or transferring media",
                                false,
                            ),
                            flag(
                                OptionId::Verify,
                                None,
                                "verify",
                                "hash local and phone media before planning",
                                false,
                            ),
                            flag(
                                OptionId::Metadata,
                                None,
                                "metadata",
                                "export favorites and album membership alongside the archive",
                                false,
                            ),
                        ],
                        positionals: vec![positional(
                            "DESTINATION",
                            true,
                            "local destination directory for the archive",
                        )],
                        examples: PULL_EXAMPLES,
                        ..Default::default()
                    },
                    &nested,
                )],
            examples: PHOTOS_EXAMPLES,
            ..Default::default()
        },
        inherited,
    )
}

impl CommandSpec {
    pub fn find_short(&self, short: char) -> Option<&OptionSpec> {
        self.options.iter().find(|option| option.short == Some(short))
    }

    pub fn find_long(&self, long: &str) -> Option<&OptionSpec> {
        self.options.iter().find(|option| option.long == long)
    }

    pub fn find_option(&self, id: OptionId) -> Option<&OptionSpec> {
        self.options.iter().find(|option| option.id == id)
    }

    pub fn find_subcommand(&self, name: &str) -> Option<&CommandSpec> {
        self.subcommands.iter().find(|subcommand| subcommand.name == name)
    }

    pub fn local_options(&self) -> impl Iterator<Item = &OptionSpec> {
        self.options.iter().filter(|option| !option.inherited)
    }

    pub fn inherited_options(&self) -> impl Iterator<Item = &OptionSpec> {
        self.options.iter().filter(|option| option.inherited)
    }
}

#[cfg(test)]
pub fn walk<'a>(spec: &'a CommandSpec, out: &mut Vec<&'a CommandSpec>) {
    out.push(spec);
    for subcommand in &spec.subcommands {
        walk(subcommand, out);
    }
}

pub fn spec_for_id(root: &CommandSpec, id: CommandId) -> &CommandSpec {
    fn find(spec: &CommandSpec, id: CommandId) -> Option<&CommandSpec> {
        if spec.id == id {
            return Some(spec);
        }
        spec.subcommands.iter().find_map(|child| find(child, id))
    }
    find(root, id).expect("command id is registered in the schema")
}

pub fn usage(spec: &CommandSpec, path: &[&str]) -> String {
    let mut out = BIN.to_owned();
    for part in path {
        out.push(' ');
        out.push_str(part);
    }
    if !spec.options.is_empty() {
        out.push_str(" [OPTIONS]");
    }
    if !spec.subcommands.is_empty() {
        out.push_str(if spec.subcommand_required {
            " <COMMAND>"
        } else {
            " [COMMAND]"
        });
    }
    for positional in &spec.positionals {
        out.push(' ');
        out.push_str(&positional_label(positional));
    }
    out
}

pub fn command_path(path: &[&str]) -> String {
    std::iter::once(BIN)
        .chain(path.iter().copied())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn option_label(option: &OptionSpec) -> String {
    let mut out = String::new();
    if let Some(short) = option.short {
        out.push_str(&format!("-{short}, "));
    }
    out.push_str(&format!("--{}", option.long));
    if let Some(name) = option.value_name {
        out.push_str(&format!(" <{name}>"));
        if option.repeatable {
            out.push_str("...");
        }
    }
    out
}

pub fn positional_label(positional: &PositionalSpec) -> String {
    let mut out = if positional.required {
        format!("<{}>", positional.name)
    } else {
        format!("[{}]", positional.name)
    };
    if positional.repeatable {
        out.push_str("...");
    }
    out
}
