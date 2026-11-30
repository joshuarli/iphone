# CLI reference

`iphone --help` is the complete contract. A bare `iphone` prints the same text
and exits 0; `-h`/`--help` works at every level before required arguments are
checked. Help and version print to stdout, usage errors to stderr with exit 2.

```text
Mirror music, pull photos and inspect settings over USB or Wi-Fi

Usage: iphone [OPTIONS] <COMMAND>

Common options:
  -h, --help  print help for this command, or the full reference at the top level
  -V, --version  print the version and source revision
  -d, --device <UDID>  target one iPhone by UDID (required when more than one is attached)

Commands:
  device
    Show the active iPhone, or list attached phones.
    Usage: iphone device [OPTIONS] [COMMAND]
      list
        List attached devices, names, iOS versions and pairing state.
        Usage: iphone device list [OPTIONS]
        Example: iphone device list
      reveal-developer-mode
        Reveal the Developer Mode toggle in Settings without enabling it.
        Usage: iphone device reveal-developer-mode [OPTIONS]
        Example: iphone device reveal-developer-mode
      battery
        Report the device's gas-gauge data as the phone reports it.
        Usage: iphone device battery [OPTIONS]
        Options:
          --json  print the gas-gauge dictionary as JSON
        Example: iphone device battery --json
    Example: iphone device
  settings
    Inspect settings and their observed capabilities on the selected phone.
    Usage: iphone settings [OPTIONS] <COMMAND>
      list
        List declared settings with what this phone actually reports.
        Usage: iphone settings list [OPTIONS]
        Options:
          --json  print the capability record as JSON
        Example: iphone settings list --json
      get
        Read one declared setting from the selected phone.
        Usage: iphone settings get [OPTIONS] <KEY>
        Arguments:
          <KEY>  declared setting to read (required)
        Options:
          --json  print the value as JSON
        Example: iphone settings get device-name
      set
        Write one declared setting and read it back.
        Usage: iphone settings set [OPTIONS] <KEY> <VALUE>
        Arguments:
          <KEY>  declared setting to write (required)
          <VALUE>  value to write (required)
        Options:
          --json  print the write outcome as JSON
        Example: iphone settings set device-name Joshua-iPhone
    Example: iphone settings list --json
  coredevice
    Inspect the USB CoreDevice tunnel and its discovered services.
    Usage: iphone coredevice [OPTIONS] <COMMAND>
      probe
        Open a scoped tunnel and report the RSD service map.
        Usage: iphone coredevice probe [OPTIONS]
        Options:
          --json  print the probe result as JSON
        Example: iphone coredevice probe --json
    Example: iphone coredevice probe --json
  screenshot
    Capture the phone's screen to a local file.
    Usage: iphone screenshot [OPTIONS] <PATH>
    Arguments:
      <PATH>  local file to write (required)
    Options:
      --format <FORMAT>  image encoding: png or jpeg [default: png]
    Example: iphone screenshot screen.png
  clipboard
    Read or replace the phone's general clipboard.
    Usage: iphone clipboard [OPTIONS] <COMMAND>
      get
        Print text from the phone's clipboard.
        Usage: iphone clipboard get [OPTIONS]
        Example: iphone clipboard get
      set
        Replace the phone's clipboard with text.
        Usage: iphone clipboard set [OPTIONS] <TEXT>
        Arguments:
          <TEXT>  text to place on the clipboard (required)
        Example: iphone clipboard set copied
    Example: iphone clipboard get
  app
    Inspect installed apps and launch one by bundle ID.
    Usage: iphone app [OPTIONS] <COMMAND>
      list
        List apps reported by the phone.
        Usage: iphone app list [OPTIONS]
        Options:
          --json  print the app list as JSON
        Example: iphone app list --json
      launch
        Launch an installed app by bundle identifier.
        Usage: iphone app launch [OPTIONS] <BUNDLE_ID>
        Arguments:
          <BUNDLE_ID>  bundle identifier to launch (required)
        Example: iphone app launch com.apple.Maps
    Example: iphone app list --json
  orientation
    Report and change the phone's orientation.
    Usage: iphone orientation [OPTIONS] <COMMAND>
      rotate
        Rotate the phone and report the resulting state.
        Usage: iphone orientation rotate [OPTIONS] <DIRECTION>
        Arguments:
          <DIRECTION>  left or right (required)
        Example: iphone orientation rotate left
    Example: iphone orientation rotate left
  springboard
    Read home-screen state from SpringBoard Services.
    Usage: iphone springboard [OPTIONS] <COMMAND>
      icons
        Read the home-screen icon layout without changing it.
        Usage: iphone springboard icons [OPTIONS]
        Options:
          --json  print the icon state as JSON
        Example: iphone springboard icons --json
    Example: iphone springboard icons --json
  shortcuts
    Launch an installed shortcut through a URL payload.
    Usage: iphone shortcuts [OPTIONS] <COMMAND>
      run
        Launch a named shortcut; completion is not claimed.
        Usage: iphone shortcuts run [OPTIONS] <NAME>
        Arguments:
          <NAME>  installed shortcut name (required)
        Options:
          --input <INPUT>  text input passed to the shortcut
          --bundle <BUNDLE_ID>  bundle identifier of the Shortcuts app [default: com.apple.shortcuts]
        Example: iphone shortcuts run ChargeLimit --input 80
    Example: iphone shortcuts run ChargeLimit --input 80
  hid
    Send touch input over CoreDevice with a display session.
    Usage: iphone hid [OPTIONS] <COMMAND>
      tap
        Hold and release one touch; screen coordinates are 0-65535.
        Usage: iphone hid tap [OPTIONS] <X> <Y>
        Arguments:
          <X>  horizontal position, 0-65535 (required)
          <Y>  vertical position, 0-65535 (required)
        Example: iphone hid tap 32768 32768
    Example: iphone hid tap 32768 32768
  sync
    Sync a media kind with the selected phone.
    Usage: iphone sync [OPTIONS] <COMMAND>
      music
        Make a music folder authoritative for the phone's Music app.
        Usage: iphone sync music [OPTIONS] <SOURCE>
        Arguments:
          <SOURCE>  local music folder to mirror into the phone (required)
        Options:
          --dry-run  plan and verify without any catalogue, media or staging mutation
          --verify  rehash all source and phone audio before planning
          --allow-empty  allow an intentionally empty source to clear the phone
        Example: iphone -d ABC123 sync music ~/Music --dry-run
      photos
        Pull photos from the selected iPhone to a local directory.
        Usage: iphone sync photos [OPTIONS] [COMMAND]
          pull
            Pull accessible original media from the iPhone into a local archive.
            Usage: iphone sync photos pull [OPTIONS] <DESTINATION>
            Arguments:
              <DESTINATION>  local destination directory for the archive (required)
            Options:
              --dry-run  print the plan without creating the destination or transferring media
              --verify  hash local and phone media before planning
              --metadata  export favorites and album membership alongside the archive
            Example: iphone -d ABC123 sync photos pull ~/Pictures/Archive --dry-run
        Example: iphone sync photos pull ~/Pictures/Archive
    Example: iphone sync music ~/Music --dry-run

Examples:
  iphone -d ABC123 sync music ~/Music --dry-run
  iphone device
  iphone device list
  iphone device reveal-developer-mode
  iphone device battery --json
  iphone settings list --json
  iphone settings get device-name
  iphone settings set device-name Joshua-iPhone
  iphone coredevice probe --json
  iphone screenshot screen.png
  iphone clipboard get
  iphone clipboard set copied
  iphone app list --json
  iphone app launch com.apple.Maps
  iphone orientation rotate left
  iphone springboard icons --json
  iphone shortcuts run ChargeLimit --input 80
  iphone hid tap 32768 32768
  iphone sync music ~/Music --dry-run
  iphone -d ABC123 sync music ~/Music
  iphone -d ABC123 sync music ~/Music --verify
  iphone sync music ~/Music --allow-empty
  iphone sync photos pull ~/Pictures/Archive
  iphone -d ABC123 sync photos pull ~/Pictures/Archive --dry-run
  iphone -d ABC123 sync photos pull ~/Pictures/Archive
  iphone sync photos pull ~/Pictures/Archive --verify

Exit codes:
  0 success or no-op   1 I/O or internal error   2 usage or unsupported command
  3 device or pairing   4 source, preflight or catalogue   5 mutation
Ctrl-C stops after the current operation; a second Ctrl-C forces exit. The
shell reports 130 for SIGINT or 143 for SIGTERM. Saved files are kept; rerun
resumes.
```

The long options accept `--name=value` as well as `--name value`, and `--`
ends option parsing. `-d` is accepted before or after any subcommand. Short
options cluster, so `-hd` prints the top-level help. `ABC123`, `~/Music` and
`~/Pictures/Archive` are example values, not required literals.

When `usbmuxd` lists no device, set `IPHONE_DEVICE_HOST` to the phone's Bonjour
hostname or IP address and pass `-d <UDID>`. The tool reads that UDID's saved
pair record through `usbmuxd` and opens Lockdown over direct TCP, so discovery
no longer depends on `ListDevices`. It accepts an IP address or a `.local` name
and prefers IPv4 when the name resolves to both families. Lockdown supplies the
service port; a port in the value is ignored. Without the variable, discovery
keeps using the `usbmuxd` list.

`iphone --version` (also `-V`) prints `iphone <version> (git <short-sha>)`. The SHA is
embedded at build time from git; builds without a git checkout must set
`IPHONE_GIT_SHA` to a known hexadecimal release SHA, and `unknown` or `dirty`
are rejected rather than printed. Build reruns are wired to git's HEAD, refs
and packed refs through `git rev-parse --git-dir`.

The owned-tool footer is printed once at the end of top-level help and version
output only when stdout is a terminal. Redirected output is stable for scripts:
it has no footer. Command-level help pages name the top-level reference
instead of repeating the footer. `sync photos` without `pull` is unsupported
with exit 2. `push` is reserved for the later Mac → iPhone stage.
