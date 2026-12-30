# iphone

Local USB or Wi-Fi workflows for one paired iPhone:

- `sync music` mirrors a Mac folder into the native **Music** app. The Mac
  folder is authoritative; absent tracks are removed from the phone.
- `sync photos pull` copies accessible DCIM media into a local archive. The
  phone is read-only; existing archive files are never pruned.
- `settings list`, `settings get` and `settings set` report declared settings
  and what the attached phone actually reports: a missing getter is not a
  value, and a write is verified by reading it back in a fresh Lockdown session.
- `coredevice probe` opens a command-scoped tunnel over the paired connection
  and lists the services the phone advertises through RSD.
- `device battery` reports the phone's gas-gauge dictionary without inventing
  fields the device did not send.
- `device reveal-developer-mode` asks AMFI to show the Developer Mode toggle in
  Settings. It does not enable Developer Mode or restart the phone.
- `springboard icons` reads the home-screen layout; it never writes it.
- `screenshot`, `clipboard`, `app launch` and `orientation` use CoreDevice
  services; they need Developer Mode and a mounted developer image and fail with
  exit 3 when RSD does not advertise the service. `app list` is not yet
  available on iOS 27.2.1.
- `hid tap X Y` opens a display-service media session, sends a bounded touch
  report and tears the session down. It does not claim an on-screen effect.

USB needs the phone unlocked and trusted. Wi-Fi needs Wi-Fi sync already enabled
in Finder and the phone on the same network; this tool does not automate Finder.
Network service sessions now keep an application heartbeat
(`com.apple.mobile.heartbeat`) for the command. If `usbmuxd` lists no device,
set `IPHONE_DEVICE_HOST` to the phone's Bonjour hostname or IP and pass
`-d <UDID>`; the tool then reads that UDID's saved pair record and connects
over direct TCP. A full cable-absent pull of 1665 assets, including videos,
passed on that path; see [docs/testing.md](docs/testing.md#over-wi-fi) and the
campaign record in [docs/roadmap.md](docs/roadmap.md#wi-fi-reliability). The
earlier failure is still recorded there, so use USB when a command must work
without qualification.

`shortcuts run` builds a `shortcuts://run-shortcut` URL and launches
`com.apple.shortcuts` with a `payloadURL`. It reports the process token only: a
launch acceptance is not evidence that the shortcut ran or changed a setting.

CoreDevice configuration settings appear in `settings list` with their
capability state. On a phone that does not advertise the configuration service
(for example with Developer Mode off), they are reported as implemented but
not readable; no value is invented and no write is claimed. With Developer Mode
on and the developer image mounted, appearance and accessibility reads and
bounded writes with readback are available.

There is no iCloud, companion app, daemon, or photo push in this stage.

## Get it

Requires macOS and a paired iPhone running iOS 27. Only those platforms are
supported. Build from source with `cargo build --release`; see
[docs/build.md](docs/build.md).

## Run it

```sh
iphone device
iphone device list
iphone device reveal-developer-mode
iphone settings list --json
iphone -d <UDID> settings get device-name
iphone -d <UDID> settings set device-name Joshua-iPhone
iphone coredevice probe --json
iphone device battery --json
iphone springboard icons --json
iphone shortcuts run ChargeLimit --input 80
iphone hid tap 32768 32768
iphone -d <UDID> sync music "$HOME/Music" --dry-run
iphone -d <UDID> sync music "$HOME/Music"
iphone -d <UDID> sync music "$HOME/Music" --verify
iphone sync music "$HOME/Music" --allow-empty
iphone -d <UDID> sync photos pull "$HOME/Pictures/Archive" --dry-run
iphone sync photos pull "$HOME/Pictures/Archive"
iphone -d <UDID> sync photos pull "$HOME/Pictures/Archive"
iphone -d <UDID> sync photos pull "$HOME/Pictures/Archive" --verify
```

`device` reports identity, transport and pairing state. `device list`
enumerates attached phones over USB and Wi-Fi. `settings list` prints a
capability record with `implemented`, `available-on-this-phone`, `readable`,
`writable`, `verified` and the observed value; `settings get` reads one declared
key; `settings set` writes one declared key, reads it back in a second session,
and fails with exit 5 when a write cannot be verified. Every command acts on one
phone. `-d`/`--device` selects it by UDID before or after a subcommand; without
it, one attached phone is used and zero or several is an error. When a USB and
a Wi-Fi phone are both attached, use `-d` to choose.

`sync photos` without `pull` is unsupported. `push` is reserved for the later
Mac → iPhone stage and is not implemented.

Music flags:

- `--dry-run` prints the plan without mutation or state writes.
- `--verify` rehashes source and phone audio and repairs differences.
- `--allow-empty` permits clearing the phone from an empty source.

Photos pull flags:

- `--dry-run` prints the plan without creating the destination or moving media.
- `--verify` hashes local files and rereads phone media to catch corruption and
  same-size changes.
- `--metadata` copies `/PhotoData/Photos.sqlite` read-only and writes
  `photos-metadata.json` in the archive with favorites and user-album membership
  keyed by DCIM-relative path. A dry run reports counts without writing it.

Ctrl-C stops after the current operation and keeps saved files; a second Ctrl-C
forces exit. The shell reports 130 for SIGINT or 143 for SIGTERM. Re-running
resumes.

Both commands print a plan or progress and a final summary. Exit codes: `0`
success or no-op, `1` internal error, `2` usage or unsupported command, `3`
device or pairing, `4` source or preflight, `5` mutation or unresolved conflict.

`iphone --help` is the complete command reference; the generated text is also
in [docs/cli.md](docs/cli.md). A bare `iphone` prints the same help.

For archive layout, state, media coverage, verification behavior and hardware
results, see [docs/architecture.md](docs/architecture.md) and
[docs/testing.md](docs/testing.md). Deferred work is in [work/tickets](work/tickets).

## License

MIT, as declared in `Cargo.toml`. Adapted code notices are in
[UPSTREAM.md](UPSTREAM.md).
