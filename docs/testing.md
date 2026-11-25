# Validation

## Offline

`cargo test` runs 52 tests covering signing vectors and plist serialization,
little-endian ATC versus big-endian lockdown framing, Ping/Pong handling
including a Ping answered with no read request, bounded and malformed frames,
AFC framing and sequence checks, partial writes, catalogue identity and row
classification, symlink escape, format and tag reading against licensed
fixtures, cache fast path and forced rehash, warm no-op/add/remove/replace
plans, cached renames and duplicate content, batch bounds, dry-run initialization
gating, bounded AFC lock acquisition and flag cleanup, observed catalogue and
asset checks, and socket-pair fault injection before metadata commit, during an
upload, after phone commit and during deletion.

Measured on Apple Silicon with six licensed fixture files: cold source scan
16.9 ms with six hashes; warm scan 0.32 ms with six cache hits and zero hashes.
Peak RSS, sync time, bytes transferred and ATC session count need a phone and
are not measured.

## Hardware status: unverified

No iPhone was attached while this implementation was produced. Socket-pair
tests do not prove macOS pairing, ATC acceptance or stock Music visibility.
To qualify on hardware:

1. Record Mac model, architecture and macOS version, iPhone model and iOS
   version, and the source formats.
2. Pair the phone with this Mac, unlock it and choose **Trust**.
3. Run `imusic-sync devices`; confirm the UDID and pairing state.
4. Run `sync <small-test-folder> --device <UDID> --dry-run`; confirm counts and
   that no staging directory is created.
5. Run the real sync against a designated test phone. In stock Music verify
   visibility, album grouping, track and disc order, artwork and playback.
6. Repeat with no changes. Confirm the "Nothing to do" output and zero uploads
   or catalogue mutations (`--verify` is the explicit exception).
7. Add one album; confirm only its files and covers are transferred. Delete one
   album from the source; confirm only its signed deletions are issued. Change
   one file; confirm only that file and its metadata and artwork are replaced.
8. If available, repeat with a compatible file larger than 64 MiB and record
   the result; the current audio limit is 64 MiB per asset.
9. Interrupt a sync before metadata commit, mid-upload, after phone commit but
   before host-state commit, and during deletions; rerun and confirm
   convergence without duplicates.

## Known limits

- The signer implements one recovered fixed-host profile. A different Grappa
  request or reply envelope is reported as unsupported; there is no automatic
  global `Reset`.
- A genuinely new library is initialized once inside the real sync; its
  first-session profile is unqualified on hardware.
- MP3 gapless trim is omitted when it cannot be derived from trustworthy tags
  or headers; Apple-equivalent gapless analysis is not claimed.
- `GetFileHash*` is never used; upstream reports device resource leaks.
  Verification streams and hashes host-side.
- Finder exclusion and the AFC sync lock's notification behavior are
  unqualified on real hardware.
