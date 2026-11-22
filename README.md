# imusic-sync

One-way mirroring of a local music folder into the native iPhone **Music** app
over USB. One folder on the Mac is authoritative: new albums are added, changed
files are replaced, and source files absent from the folder are removed from
the phone with signed native `delete_track` operations. An unchanged repeat run
performs zero audio uploads and zero catalogue mutations. Nothing is ever
copied back to the source folder.

This is a small personal tool: one Mac, one paired phone, USB only. It reuses
the Mac's existing trust relationship. There is no Finder/iTunes automation,
backup, jailbreak, companion app, cloud service, subscription, daemon, or Wi-Fi
discovery.

## Build

```sh
cargo build --release
```

The shipped dependency graph contains no `tokio`, `tokio-util`,
`tokio-rustls`, Symphonia, FFmpeg/libav, playback engine, mDNS/HTTP server,
telemetry or backup service. `cargo tree | rg 'tokio|symphonia|ffmpeg'`
must print nothing.

## Usage

```sh
imusic-sync devices
imusic-sync sync "$HOME/Music" --device <UDID> --dry-run
imusic-sync sync "$HOME/Music" --device <UDID>
imusic-sync sync "$HOME/Music" --device <UDID> --verify
```

- `devices` lists attached USB devices, names, iOS versions and whether a pair
  record exists.
- `sync` recurses into the source folder. With one attached phone, `--device`
  may be omitted; with zero or several, the command refuses to guess.
- `--dry-run` does read-only discovery and pairing setup, scans and hashes the
  source, reads the catalogue and prints the plan. It performs **no** ATC
  mutation session, staging, upload or state write.
- `--verify` rehashes every source file and streams/hashes the phone's audio
  host-side, then repairs differences through the same planner. It is not the
  normal no-op path.
- `--allow-empty` is required to clear a phone deliberately from an empty
  source. A missing or unreadable root always fails.

Exit codes: `0` success/no-op, `1` I/O or internal error, `3` device or pairing
error, `4` source/preflight/catalogue error, `5` mutation error.

State lives in `~/Library/Application Support/imusic-sync` with mode `0700` for
the directory and `0600` for files. It is scoped to the stable UDID, the
library identity and the source root. A per-UDID `flock` stops two copies of
*this tool* racing. The narrow AFC sync-lock sequence from Apple's host is
also used: the root file `com.apple.itunes.lock_sync` is created if needed,
locked with a bounded number of nonblocking exclusive attempts, and the
`com.apple.itunes.syncing` flag is created only on success and removed on
release (including the failure path). No notification service is opened, the
acquisition is bounded, and **host exclusion is not claimed**: this is not
proof that Finder or another host is absent. Contention fails with an
actionable error rather than waiting indefinitely.

## Supported content

- MP3, unprotected M4A (AAC or ALAC), FLAC, WAV and AIFF. Formats actually
  advertised by the phone's `AudioCodecs` capability are respected; an
  unsupported or protected file fails preflight with a path-specific error.
- Source bytes are preserved: no decoding, transcoding, normalization, tag
  rewriting or equivalence matching across encodings. A retag may cause one
  retransferred file.
- Embedded artwork is kept. JPEG is passed through; PNG is converted with a
  narrow PNG→JPEG path. Artwork checksums and cache IDs follow the protocol's
  separate grouping rules, not the audio digest.
- MP3 gapless: only trustworthy `iTunSMPB`/LAME/Xing/header timing is used.
  Where gapless trim is unknown, a qualified coded-duration path is sent and
  gapless fields are omitted. Padding is never fabricated and Apple-equivalent
  gapless analysis is not claimed. Verify playback on hardware.
- No playlists, play counts, ratings, or bidirectional import. Out-of-scope
  rows (Apple Music/subscription/purchases, placeholders, sync ID 0, remote
  locations) are identified and left untouched. The tool stops on an
  incompatible sync mode or ambiguous classification rather than guessing.

## How a sync works

1. Read a coherent catalogue from `MediaLibrary.sqlitedb` plus its WAL and the
   library identity from `iTunesPrefs`.
2. Inventory and preflight the whole source folder. Use inode/size/nanosecond
   mtime/ctime to reuse cached digests and tags; `--verify` bypasses that.
3. Plan the whole diff: keeps, adds, replacements, metadata repairs and
   removals. Matching is byte-based. Renames are recognized by digest.
4. Reserve a pending session in state before the first mutation.
5. Open `com.apple.atc`: Ping/Pong, capabilities, `SyncAllowed`,
   `RequestingSync`, `ReadyForSync`; derive the signer from the fresh Grappa
   reply and stop if the Media anchor differs from the observation.
6. Stage `Sync_00000000.plist` and its `.cig` over AFC, announce with
   `FinishedSyncingMetadata`, serve the asset manifest, stage audio/artwork,
   send `FileComplete`, answer phone Pings, and wait for `SyncFinished`.
7. Re-observe and only then record completion and compact state. The next run
   reconciles any pending session instead of blindly replaying signed bytes.

The signer implements one recovered fixed-host profile. A different Grappa
host request or reply envelope is reported as unsupported; there is no
automatic global `Reset` fallback.

## Hardware validation (not yet performed)

No iPhone was attached while this implementation was produced. All tests
below that need a device are **UNVERIFIED**. To qualify on hardware:

1. Record Mac model/architecture and macOS version, iPhone model and iOS
   version, and the formats in the source folder.
2. Pair the phone with this Mac, unlock it and choose **Trust**.
3. Run `imusic-sync devices`; confirm the UDID and trust state.
4. Run `sync <small-test-folder> --device <UDID> --dry-run`; confirm counts.
5. Run the real sync against a designated test phone. In stock Music verify
   visibility, album grouping, track/disc order, artwork, and playback.
6. Repeat with no changes. Confirm the tool prints "Nothing to do" and that no
   uploads or catalogue mutations occur (`--verify` is the explicit exception).
7. Add one album; confirm only its files/covers are transferred. Delete one
   album from the source; confirm only its signed deletions are issued. Change
   one file; confirm only that file and its metadata/artwork are replaced.
8. If available, repeat with a compatible file larger than 64 MiB and record
   the result; the current audio limit is 64 MiB per asset.
9. Interrupt a sync before metadata commit, mid-upload, after phone commit but
   before host-state commit, and during deletions; rerun and confirm
   convergence without duplicates.

## Offline verification already performed

`cargo test` covers the signing vectors, exact plist serialization, separate
ATC (little-endian) and lockdown (big-endian) framing, Ping/Pong handling,
bounded/malformed frames, AFC framing and sequence/magic rejection, partial
stream writes, catalog identity parsing, symlink escape, source format/tag
reading against licensed fixtures, cache fast path and forced rehash, the
warm no-op / add / remove / replace planner cases, bounded AFC sync-lock
acquisition and its flag cleanup, and socket-pair fault injection for
interruption before metadata commit, during an upload, after phone commit but
before host-state commit, and during deletion.

Measured on this Mac (Apple Silicon, 6 licensed fixture files): cold source
scan 16.9 ms with 6 hashes; warm scan 0.32 ms with 6 cache hits and zero
hashes. Stripped release binary: 3,382,912 bytes. `cargo tree --prefix none | sort -u`
reports 103 lines including the root crate; the lockfile contains no excluded
dependency. Peak RSS, sync time, bytes transferred, and ATC session count
require a phone and are not measured.

## Limitations

- Hardware status: **unverified**. Linux or socket-pair tests do not prove
  macOS pairing, ATC acceptance, or stock Music visibility.
- An unreadable or damaged catalogue is an error, never proof of an empty
  phone. A genuinely new library is initialized once inside the normal
  workflow; its first-session profile is unqualified on hardware.
- `GetFileHash*` is never used (upstream reports device leaks); verification
  streams and hashes host-side.
- One AFC connection has one owner. A blocking design is used with bounded
  socket deadlines; the phone's Pings are answered while files are staged, but
  concurrent Finder exclusion is not asserted. The AFC sync lock and its
  notifications are unqualified on real hardware.
