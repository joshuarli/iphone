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

## Hardware status: sync verified on iOS 27

Checked on a Mac17,7 (arm64) running macOS 27.2 with an iPhone15,5 on iOS
27.2.1, paired over USB:

- `iphone device` reports the identity, UDID, iOS version and pairing state.
- AFC `GET_FILE_INFO` places key/value fields in the packet payload and
  directory listings include `.` and `..`; both are handled.
- A genuinely new library was initialized and a real sync added 16 M4A files
  (160,488,738 bytes). Asset manifests are nested under `Params.AssetManifest`
  and may request Genius parts, which the tool declines.
- A repeat run reports "Nothing to do" with no mutations, and the following run
  uses 16 cache hits and zero hashes.
- A file missing a required tag is skipped with a path-specific message;
  malformed audio still fails the scan.

`sync` refuses any iOS version other than 27. Stock Music visibility, album
grouping, artwork and playback still need a human check. To finish qualifying:

1. In stock Music verify visibility, album grouping, track and disc order,
   artwork and playback.
2. Add one album; confirm only its files and covers are transferred. Delete one
   album from the source; confirm only its signed deletions are issued. Change
   one file; confirm only that file and its metadata and artwork are replaced.
3. If available, repeat with a compatible file larger than 64 MiB and record
   the result; the current audio limit is 64 MiB per asset.
4. Interrupt a sync before metadata commit, mid-upload, after phone commit but
   before host-state commit, and during deletions; rerun and confirm
   convergence without duplicates.

## Photos export source qualification

On the same iPhone 15,5 / iOS 27.2.1 pair, a read-only AFC walk found:

- `DCIM/100APPLE` with 8 JPEG (`IMG_0001.JPG` … `IMG_0008.JPG`) and 7 DNG
  (`IMG_0001.dng` … `IMG_0007.dng`) originals, and empty `DCIM/.MISC/Timelapse`
  and `DCIM/.MISC/Incoming` directories.
- Empty `Photos` and `PhotoStreamsData` roots; `PhotoData/UBF` returned AFC
  error 10 (inaccessible). No cloud access was attempted.
- Per-file stat fields `st_size`, `st_mtime`, `st_birthtime` and `st_ifmt`.

That proves access to original DCIM files, not a complete logical Photos
library. Camera screenshots, videos, Live Photo pairs, burst members, edited
renditions and adjustment sidecars are not present on this test device and
remain unqualified. Native Image Capture exposes pairing, originality and
catalog-completion information that AFC does not; the exporter reports resource
counts and unknown logical pairing instead of inventing assets.

Offline tests cover a deterministic fake read-only source: zero-read unchanged
reruns, new and backdated additions, versioned replacements, case and Unicode
collisions, locally modified exports, corruption detection, orphan adoption,
short reads, oversized responses, premature EOF, source changes mid-transfer,
partial enumeration, cancellation, >4 GiB counters and dry-run with no writes.

Live export into a dedicated local directory on that pair:

- First export: 15 resources, 15 files, 86,888,673 bytes in 3.13 s wall
  (0.25 s user, 0.09 s sys, about 27.7 MB/s), 7.18 MB peak RSS.
- Unchanged repeat: 0 transfers, 15 unchanged, 0.05 s. `--verify`: 0 transfers,
  15 unchanged, 2.69 s.
- A deleted local export was restored with exactly one 890,187-byte transfer.
- Removing one resource from export state while leaving its published file made
  the next run adopt it by hash with zero transfers.
- A same-size, same-mtime local corruption was reported by `--verify` with exit
  5 and the file was preserved. An ordinary local edit was also reported as a
  conflict and preserved.
- `--dry-run` enumerated and planned without creating the destination.
- A real SIGINT during transfer discarded the in-flight temporary file, kept the
  one completed file, printed the interruption notice and died by signal (shell
  exit 130). An ordinary rerun exported only the other 14 files, ended with zero
  failures and left no `.part` files.

Still pending: an independent native Image Capture export (a Swift
ImageCaptureCore probe timed out waiting for a complete content catalog and
needs user authorization), adding a new on-phone photo (out of scope for this
read-only stage), and content categories absent from this phone: videos, Live
Photo pairs, bursts, screenshots, edited renditions and adjustment sidecars.

## Known limits

- The signer implements one recovered fixed-host profile. A different Grappa
  request or reply envelope is reported as unsupported; there is no automatic
  global `Reset`.
- A genuinely new library is initialized once inside the real sync; its
  first-session profile is exercised on iOS 27.2.1.
- MP3 gapless trim is omitted when it cannot be derived from trustworthy tags
  or headers; Apple-equivalent gapless analysis is not claimed.
- `GetFileHash*` is never used; upstream reports device resource leaks.
  Verification streams and hashes host-side.
- Finder exclusion and the AFC sync lock's notification behavior are
  unqualified on real hardware.
