# Validation

## Offline

`cargo test` covers signing vectors, plist and wire framing, AFC sequence and
partial-write checks, catalogue identity and row classification, symlink escape,
format and tag reading against licensed fixtures, cache behavior, planner cases,
batch bounds, dry-run initialization gating, sync-lock cleanup, convergence
checks, and socket-pair interruption before metadata commit, during an upload,
after phone commit and during deletion.

Measured on Apple Silicon with six licensed fixture files: cold source scan
16.9 ms with six hashes; warm scan 0.32 ms with six cache hits and zero hashes.
Peak RSS, sync time, bytes transferred and ATC session count need a phone and
are not measured.

## Hardware status: partial on iOS 27

Checked on a Mac17,7 (arm64) running macOS 27.2 with an iPhone15,5 on iOS
27.2.1, paired over USB:

- `iphone device` reports the identity, UDID, iOS version and pairing state.
- AFC `GET_FILE_INFO` places key/value fields in the packet payload on iOS 27;
  a `--dry-run` observes the real catalogue (MediaLibrary `user_version`
  2410000, uninitialized library) before planning.
- Source scanning reports a path-specific error for a file missing a required
  tag; an untagged file stops the plan.

`sync` refuses any iOS version other than 27. Socket-pair tests do not prove
ATC acceptance, staging, upload, initialization or stock Music visibility, and
none of those have been exercised on hardware yet. To finish qualifying:

1. Tag the source files completely, then run `iphone -d <UDID> sync music
   <small-test-folder> --dry-run`; confirm counts and that no staging directory
   is created.
2. Run the real sync against a designated test phone. In stock Music verify
   visibility, album grouping, track and disc order, artwork and playback.
3. Repeat with no changes. Confirm the "Nothing to do" output and zero uploads
   or catalogue mutations (`--verify` is the explicit exception).
4. Add one album; confirm only its files and covers are transferred. Delete one
   album from the source; confirm only its signed deletions are issued. Change
   one file; confirm only that file and its metadata and artwork are replaced.
5. If available, repeat with a compatible file larger than 64 MiB and record
   the result; the current audio limit is 64 MiB per asset.
6. Interrupt a sync before metadata commit, mid-upload, after phone commit but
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
