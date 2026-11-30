# iphone

Local USB workflows for one paired iPhone:

- `sync music` mirrors a Mac folder into the native **Music** app. The Mac
  folder is authoritative; absent tracks are removed from the phone.
- `sync photos pull` copies accessible DCIM media into a local archive. The
  phone is read-only; existing archive files are never pruned.

There is no iCloud, Finder automation, companion app, daemon, or photo push in
this stage.

## Get it

Requires macOS and a paired iPhone running iOS 27. Only those platforms are
supported. Build from source with `cargo build --release`; see
[docs/build.md](docs/build.md).

## Run it

```sh
iphone device
iphone device list
iphone -d <UDID> sync music "$HOME/Music" --dry-run
iphone -d <UDID> sync music "$HOME/Music"
iphone -d <UDID> sync music "$HOME/Music" --verify
iphone sync music "$HOME/Music" --allow-empty
iphone -d <UDID> sync photos pull "$HOME/Pictures/Archive" --dry-run
iphone sync photos pull "$HOME/Pictures/Archive"
iphone -d <UDID> sync photos pull "$HOME/Pictures/Archive"
iphone -d <UDID> sync photos pull "$HOME/Pictures/Archive" --verify
```

`device` reports identity, iOS version and pairing state. `device list`
enumerates attached phones. Every command acts on one phone. `-d`/`--device`
selects it by UDID before or after a subcommand; without it, one attached phone
is used and zero or several is an error.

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

Ctrl-C stops after the current file and keeps saved files; a second Ctrl-C forces
exit. The shell reports 130 for SIGINT or 143 for SIGTERM. Re-running resumes.

Both commands print a plan or progress and a final summary. Exit codes: `0`
success or no-op, `1` internal error, `2` usage or unsupported command, `3`
device or pairing, `4` source or preflight, `5` mutation or unresolved conflict.

`iphone --help` is the complete command reference; the generated text is also
in [docs/cli.md](docs/cli.md). A bare `iphone` prints the same help.

For archive layout, state, media coverage, verification behavior and hardware
results, see [docs/architecture.md](docs/architecture.md) and
[docs/testing.md](docs/testing.md). Deferred work is in [TODO.md](TODO.md).

## License

MIT, as declared in `Cargo.toml`. Adapted code notices are in
[UPSTREAM.md](UPSTREAM.md).
