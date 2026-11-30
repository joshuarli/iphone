# iphone

Two local USB workflows: `sync music` mirrors a Mac folder into the native
iPhone **Music** app, and `sync photos export` copies accessible original media
from an iPhone into a local archive.

For Music, one folder on the Mac is authoritative: new albums are added, changed
files are replaced, and files absent from the folder are removed with signed
native `delete_track` operations. An unchanged repeat run uploads no audio and
makes no catalogue changes. Nothing is copied back to the Music source folder.

For Photos, the phone is read-only and the Mac destination is an archive, not an
authoritative source. New resources are exported, changed resources get distinct
filenames, and previously exported files are never pruned. There is no Mac →
iPhone photo import in this stage.

This is a personal tool: one Mac, one paired phone, USB only. It reuses the
existing trust relationship. There is no Finder/iTunes automation, backup,
jailbreak, companion app, cloud service, subscription, or daemon.

## Get it

Requires macOS and a paired iPhone running iOS 27. Only those platforms are
supported. Build from source with `cargo build --release`; see
[docs/build.md](docs/build.md) for details.

## Run it

```sh
iphone device
iphone device list
iphone -d <UDID> sync music "$HOME/Music" --dry-run
iphone -d <UDID> sync music "$HOME/Music"
iphone -d <UDID> sync music "$HOME/Music" --verify
iphone sync music "$HOME/Music" --allow-empty
iphone sync photos
iphone -d <UDID> sync photos export "$HOME/Pictures/Export" --dry-run
iphone -d <UDID> sync photos export "$HOME/Pictures/Export"
iphone -d <UDID> sync photos export "$HOME/Pictures/Export" --verify
```

Run `iphone --help` for the complete reference: every command, nested command,
option, positional and example. `-h`/`--help` works at every level before
required arguments are checked; a bare `iphone` prints the same help as
`iphone --help`. Usage errors go to stderr with exit code 2. The generated
reference is also in [docs/cli.md](docs/cli.md).

`device` reports the active phone's identity, iOS version and pairing state;
`device list` enumerates attached phones. Every command acts on exactly one
phone. The global `-d`/`--device <UDID>` selects it by UDID and works before or
after the subcommand. Without it, a single attached phone is used; zero or
several attached phones is an error rather than a guess.

`sync` selects a media kind and a direction. `music` mirrors a source folder
into Music. `photos export <DESTINATION>` reads DCIM from the selected iPhone
and writes an archive under `<DESTINATION>/DCIM`; `sync photos` without `export`
is unsupported and exits with code 2. There is no Mac→iPhone photo import path.

The music flags:

- `--dry-run` scans, reads the catalogue and prints the plan. It performs no
  ATC mutation session, staging, upload, initialization or state write.
- `--verify` rehashes every source file and streams and hashes the phone's
  audio host-side, then repairs differences through the same planner. It is not
  the normal no-op path.
- `--allow-empty` is required to clear the phone from an empty source. A
  missing or unreadable root always fails.

The photos export flags:

- `--dry-run` discovers the phone, reads metadata and existing export state,
  and prints the plan. It does not create the destination, transfer media or
  advance completion state.
- `--verify` hashes local exports and rereads and hashes the corresponding phone
  resources, detecting same-size changes and corruption that the ordinary
  metadata cache can miss.

Ctrl-C during export stops after the current file, discards its temporary file
and keeps completed exports; a second Ctrl-C forces exit. The shell sees 130
(SIGINT) or 143 (SIGTERM), not a runtime failure. Re-running resumes the archive.

`sync music` prints the device, scan counts, planned adds/replacements/removals
with bytes, and progress per bounded batch. Exit codes: `0` success or no-op,
`1` I/O or internal error, `2` unsupported command, `3` device or pairing
error, `4` source, preflight or catalogue error, `5` mutation error.

Music state lives in `~/Library/Application Support/iphone` with mode `0700` for
the directory and `0600` for `state.json`. Scoping is to the stable UDID,
library identity and source root. A per-UDID process lock and a narrow AFC sync
lock serialize Music runs; they do not prove Finder is absent.

Photos export has separate state in `photos-export.json`, scoped to the stable
UDID and canonical destination root. A host-side lock serializes exports to the
same archive; the exporter never takes the AFC sync lock and never starts an ATC
session.

## Supported content

MP3, unprotected M4A (AAC or ALAC), FLAC, WAV and AIFF are read. An unsupported
or unreadable file causes a path-specific error before any mutation; a file
missing a required tag is skipped with a path-specific message and treated as
absent from the source. Source bytes are preserved: no decoding, transcoding,
normalization, tag rewriting or equivalence matching. A retag may cause one
retransferred file.

Embedded artwork is kept. JPEG passes through; PNG is converted to JPEG. MP3
gapless fields are omitted when trim is unknown; padding is never fabricated.
There are no playlists, play counts or ratings, and no bidirectional import.
Cloud, subscription, purchase and placeholder rows are left untouched; local
Music assets flagged non-purgeable are managed like other synced tracks. An
ambiguous placeholder row stops the sync instead of guessing.

## Photos export coverage

The exporter walks every accessible file under the phone's `DCIM` tree and
copies original bytes without decoding, transcoding or rewriting metadata.
Resource identity is the source-relative path plus filesystem size, mtime and
birthtime; no Photos asset ID is invented from a filename. Live Photo movies and
RAW/JPEG companions are exported as separate resources, and no logical pairing
is claimed from matching basenames. Albums, captions, favorites, edit history,
rendered effects and hidden or locked content are not exposed by AFC and are not
exported. Locked or unreadable directories produce an explicit incomplete result
instead of an empty success.

A completed file is published by rename from a uniquely owned temporary file in
the same directory, after host-side hashing and a source-identity recheck.
Unrelated existing files and locally edited exports are preserved and reported
as conflicts. A changed resource is written to a deterministic versioned
filename so the previous export remains. A file published before a crash is
adopted by hash on the next run. The ordinary rerun trusts recorded local
metadata and transfers zero media bytes; `--verify` performs the stronger hash
comparison.

## Limit and help

The current per-asset audio limit is 64 MiB. Device and library version
boundaries, the recovered signer profile and hardware status are in
[docs/testing.md](docs/testing.md). Protocol and recovery behavior are in
[docs/architecture.md](docs/architecture.md). Build commands are in
[docs/build.md](docs/build.md).

The original parts of this project are proprietary. Adapted code remains under
its own licenses; the required notices and provenance are in
[UPSTREAM.md](UPSTREAM.md).
