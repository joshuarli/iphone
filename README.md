# imusic-sync

One-way mirroring of a local music folder into the native iPhone **Music** app
over USB. One folder on the Mac is authoritative: new albums are added, changed
files are replaced, and files absent from the folder are removed with signed
native `delete_track` operations. An unchanged repeat run uploads no audio and
makes no catalogue changes. Nothing is copied back to the source folder.

This is a personal tool: one Mac, one paired phone, USB only. It reuses the
existing trust relationship. There is no Finder/iTunes automation, backup,
jailbreak, companion app, cloud service, subscription, or daemon.

## Get it

Requires macOS and a paired iPhone. Build from source with
`cargo build --release`; see [docs/build.md](docs/build.md) for details.

## Run it

```sh
imusic-sync devices
imusic-sync sync "$HOME/Music" --device <UDID> --dry-run
imusic-sync sync "$HOME/Music" --device <UDID>
imusic-sync sync "$HOME/Music" --device <UDID> --verify
```

`devices` lists attached USB devices, names, iOS versions and pairing state.
`sync` recurses into the source folder. With one attached phone `--device` may
be omitted; with zero or several the command refuses to guess.

- `--dry-run` scans, reads the catalogue and prints the plan. It performs no
  ATC mutation session, staging, upload, initialization or state write.
- `--verify` rehashes every source file and streams and hashes the phone's
  audio host-side, then repairs differences through the same planner. It is not
  the normal no-op path.
- `--allow-empty` is required to clear the phone from an empty source. A
  missing or unreadable root always fails.

`sync` prints the device, scan counts, planned adds/replacements/removals with
bytes, and progress per bounded batch. Exit codes: `0` success or no-op, `1`
I/O or internal error, `3` device or pairing error, `4` source, preflight or
catalogue error, `5` mutation error.

State lives in `~/Library/Application Support/imusic-sync` with mode `0700` for
the directory and `0600` for `state.json`. Scoping is to the stable UDID,
library identity and source root. A per-UDID process lock and a narrow AFC sync
lock serialize runs of this tool; they do not prove Finder is absent.

## Supported content

MP3, unprotected M4A (AAC or ALAC), FLAC, WAV and AIFF are read. An unsupported
or unreadable file causes a path-specific error before any mutation. Source
bytes are preserved: no decoding, transcoding, normalization, tag rewriting or
equivalence matching. A retag may cause one retransferred file.

Embedded artwork is kept. JPEG passes through; PNG is converted to JPEG. MP3
gapless fields are omitted when trim is unknown; padding is never fabricated.
There are no playlists, play counts or ratings, and no bidirectional import.
Cloud, subscription, purchase and placeholder rows are left untouched; an
ambiguous row stops the sync instead of guessing.

## Limit and help

The current per-asset audio limit is 64 MiB. Device and library version
boundaries, the recovered signer profile and hardware status are in
[docs/testing.md](docs/testing.md). Protocol and recovery behavior are in
[docs/architecture.md](docs/architecture.md). Build commands are in
[docs/build.md](docs/build.md).

Licensed under MIT; adapted code and its notices are described in
[UPSTREAM.md](UPSTREAM.md).
