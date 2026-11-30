# iphone

One-way mirroring of a local music folder into the native iPhone **Music** app
over USB. One folder on the Mac is authoritative: new albums are added, changed
files are replaced, and files absent from the folder are removed with signed
native `delete_track` operations. An unchanged repeat run uploads no audio and
makes no catalogue changes. Nothing is copied back to the source folder.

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
```

`device` reports the active phone's identity, iOS version and pairing state;
`device list` enumerates attached phones. Every command acts on exactly one
phone. The global `-d`/`--device <UDID>` selects it by UDID and works before or
after the subcommand. Without it, a single attached phone is used; zero or
several attached phones is an error rather than a guess.

`sync` selects a media kind: `music` recurses into the source folder, while
`photos` is reserved for future support and exits with an error.

The music flags:

- `--dry-run` scans, reads the catalogue and prints the plan. It performs no
  ATC mutation session, staging, upload, initialization or state write.
- `--verify` rehashes every source file and streams and hashes the phone's
  audio host-side, then repairs differences through the same planner. It is not
  the normal no-op path.
- `--allow-empty` is required to clear the phone from an empty source. A
  missing or unreadable root always fails.

`sync music` prints the device, scan counts, planned adds/replacements/removals
with bytes, and progress per bounded batch. Exit codes: `0` success or no-op,
`1` I/O or internal error, `2` unsupported command, `3` device or pairing
error, `4` source, preflight or catalogue error, `5` mutation error.

State lives in `~/Library/Application Support/iphone` with mode `0700` for
the directory and `0600` for `state.json`. Scoping is to the stable UDID,
library identity and source root. A per-UDID process lock and a narrow AFC sync
lock serialize runs of this tool; they do not prove Finder is absent.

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

## Limit and help

The current per-asset audio limit is 64 MiB. Device and library version
boundaries, the recovered signer profile and hardware status are in
[docs/testing.md](docs/testing.md). Protocol and recovery behavior are in
[docs/architecture.md](docs/architecture.md). Build commands are in
[docs/build.md](docs/build.md).

The original parts of this project are proprietary. Adapted code remains under
its own licenses; the required notices and provenance are in
[UPSTREAM.md](UPSTREAM.md).
