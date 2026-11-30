# Validation

## Offline

`cargo test` covers signing, plist and wire framing, network-address parsing,
USB/Wi-Fi device selection, TCP service streams, AFC reads and partial writes,
catalogue identity and classification, symlink escape, format and tag reading,
caching, planning, batch bounds, dry-run gating, sync-lock cleanup, convergence
and socket-pair interruption.

For photos pull it also covers zero-read unchanged reruns, new and backdated
resources, versioned replacements, case and Unicode collisions, locally edited
exports, corruption detection, orphan adoption, short reads, oversized responses,
premature EOF, source changes mid-transfer, partial enumeration, cancellation,
>4 GiB counters and dry-run with no writes.

A cold scan of six licensed audio fixtures took 16.9 ms with six hashes; a warm
scan took 0.32 ms with six cache hits and zero hashes. Peak RSS, sync time and
transferred bytes need hardware and are recorded below.

## Music on iOS 27

Checked on a Mac17,7 (arm64) with macOS 27.2 and an iPhone15,5 with iOS 27.2.1,
paired over USB:

- `iphone device` reports identity, UDID, iOS version and pairing state.
- AFC `GET_FILE_INFO` returns key/value data in the packet payload; directory
  listings include `.` and `..`. Both are handled.
- A new library initialized and a real sync added 16 M4A files,
  160,488,738 bytes. Asset manifests are nested under
  `Params.AssetManifest`; Genius-only requests are declined.
- A repeat run made no mutations; the next run used 16 cache hits and zero
  hashes.
- A file without a required tag is skipped with its path; malformed audio fails.

`sync` refuses iOS versions other than 27. Stock Music visibility, album
grouping, artwork and playback still need a human check. Also unverified:
adding, deleting and changing one album; an asset over 64 MiB; and interruption
at each Music mutation window.

## Photos pull source

The same phone exposed `DCIM/100APPLE` with 8 JPEG and 7 DNG originals, empty
`DCIM/.MISC` directories, empty `Photos` and `PhotoStreamsData` roots, and
`PhotoData/UBF` returning AFC error 10. Stat fields were `st_size`, `st_mtime`,
`st_birthtime` and `st_ifmt`. No cloud access was attempted.

That proves access to original DCIM files, not a complete Photos library.
Videos, screenshots, Live Photo pairs, bursts, edited renditions and adjustment
sidecars are absent from this device and remain unqualified. Native Image
Capture exposes pairing, originality and catalog completion that AFC does not;
the tool reports resource counts and unknown logical pairing.

## Photos pull results

Live pull into a dedicated directory on that pair:

- First pull: 15 files, 86,888,673 bytes in 3.13 s wall (about 27.7 MB/s),
  7.18 MB peak RSS.
- Unchanged rerun: 0 transfers in 0.05 s. `--verify`: 0 transfers in 2.69 s.
- A deleted local file was restored with one 890,187-byte transfer.
- A published file whose state record was removed was adopted by hash with zero
  transfers.
- Same-size corruption was detected by `--verify` with exit 5 and preserved. A
  local edit was reported as a conflict and preserved.
- `--dry-run` planned without creating the destination.
- SIGINT during transfer discarded the temporary file, kept the completed file,
  printed the interruption notice and died by signal (shell exit 130). The rerun
  pulled only the other 14 files and left no `.part` files.

Still pending: independent native Image Capture hash comparison (a Swift
ImageCaptureCore probe timed out waiting for a complete catalog and needs user
authorization), adding a new on-phone photo, and the absent content categories
listed above.

## Over Wi-Fi

Checked with `iphone device list`, `iphone device` and `sync photos pull` on
"thanks tim for the nice phone (2)" (iOS 27.2) connected through Finder Wi-Fi
sync with no USB cable:

- usbmuxd lists the phone as `ConnectionType = Network`; its pairing record is
  readable and lockdown responds over a direct TCP connection.
- Lockdown refuses `UniqueDeviceID` until the paired session starts, so identity
  is read after the session upgrade.
- `device list` and `device` report the name, iOS version and Wi-Fi transport.
- A dry run enumerated 1665 DCIM resources (HEIC, JPG, JPEG, PNG, DNG, MOV, AAE
  sidecars and `.bin`) without creating the destination.
- A live pull into a scratch directory transferred four files, 4,158,344 bytes,
  before SIGINT; the temporary file was discarded and completed files were kept.

Music over Wi-Fi has not been exercised on hardware.

On 2026-11-29, before the heartbeat work, the same phone listed over Wi-Fi
again: `device list` reported it as `Wi-Fi` and `paired`, `device` opened a
paired Lockdown session, and a dry run enumerated 1665 resources in 13.01 s.
Bonjour advertised `_apple-mobdev2._tcp` and resolved to
`thanks-tim-for-the-nice-phone-2.local.:32498`. With `com.apple.mobile.heartbeat`
held for the command, the same dry run completed in 11.77 s. Later that day
`iphone device list` reported no attached devices while Bonjour still resolved.
With `IPHONE_DEVICE_HOST=thanks-tim-for-the-nice-phone-2.local`, `iphone -d
00008101-000D501E22D8001E device` opened a paired Lockdown session over direct
TCP. That shows the recording above was not reproducing at that time and that
discovery no longer depends on `ListDevices`; it does not close the reliability
campaign. See [docs/roadmap.md](roadmap.md#wi-fi-reliability).

With the phone unlocked, `coredevice probe --json` also succeeded over the same
direct Wi-Fi Lockdown connection and returned the RSD service map. A settings
read through CoreDevice and a screenshot did not qualify: `settings get
developer-mode` returned false and RSD did not advertise
`com.apple.coredevice.configuration` or
`com.apple.coredevice.screencaptureservice`. A Lockdown settings read
(`settings get device-name`) did succeed over Wi-Fi.

A full live pull then ran on that direct connection with `usbmuxd` still empty:
`sync photos pull /Volumes/UNTITLED/iphone-photos --verify` wrote 1665 files and
4,929,662,421 bytes in 764.66 s with zero failures and zero conflicts. The
archive holds 1345 HEIC, 129 JPG, 102 JPEG, 46 MOV, 19 DNG, 15 AAE, 5 PNG,
3 MP4 and 1 BIN file, matching the dry-run inventory. A fresh `device` command
and a repeat dry run succeeded after the pull; the dry run enumerated 1665
resources again in 11.24 s. SHA-256 and size checks on sampled HEIC, JPG, DNG,
AAE, MOV, MP4 and BIN files matched the committed export state. The 60 s
hold-and-reread probe was not run separately.

**The earlier Wi-Fi failure was unreliable and unresolved.** The same phone later dropped
out of usbmuxd's device list while its Bonjour service was still advertised and
lockdown on direct TCP still answered `DeviceName`. `StartService com.apple.afc`
returned a port, but the socket closed as soon as AFC framing was sent —
reproduced through this repo's own Rust stack. Unlocking the phone and
re-triggering Finder Wi-Fi sync did not restore it; no USB device was attached.
Discovery is therefore not the missing piece, and a Bonjour fallback would not
fix it. Treat Wi-Fi as best-effort: use USB when a command must work. The exact
reproduction, retry condition and remaining work are in
[docs/roadmap.md](roadmap.md#blocked).

## Photo metadata sidecar

Offline tests cover favorites, trashed-asset exclusion, user-album filtering by
`ZKIND`, DCIM path normalization and asset-album join tables whose numbered
columns do not share a prefix. The `--metadata` path has not been exercised on
hardware yet; it needs a paired device whose `/PhotoData/Photos.sqlite` is
readable over AFC.

## Device control on iOS 27.2.1

Qualified on the same iPhone after the owner enabled Developer Mode, unlocked
it and Xcode mounted the personalized developer disk image. With that setup,
`coredevice probe --json` lists 85 RSD services, including configuration,
screenshot, pasteboard, app, devicecontrol and HID.

- `settings get` read appearance, color filter, text size, Reduce Motion,
  Reduce Transparency and borders. Appearance (`light` → `dark`) and Reduce
  Motion (`true` → `false`) were each written once, read back and restored; both
  final values matched the originals.
- `screenshot screen.png` wrote a 47,419-byte PNG with a valid header.
- `clipboard set`/`get` round-tripped an 18-byte string; a fresh service
  connection was used for readback, and the clipboard was cleared afterward.
- `app launch com.apple.Preferences` returned a process token. `app list`
  acknowledges the request but sends no reply within 60 s and remains parked.
- `orientation rotate` reported the resulting state; two rotations restored
  portrait. `springboard icons --json` read the layout without a write.
- `shortcuts run ChargeLimit --input 80` launched `com.apple.shortcuts` and
  reported a process token. Shortcut completion was not observed.
- `hid tap 32768 32768` opened a display-service media session, sent a bounded
  touch and tore the session down. No independent on-screen effect was claimed.

## Known limits

- The signer implements one recovered fixed-host profile; a different Grappa
  envelope is unsupported and there is no automatic global `Reset`.
- New-library initialization is exercised on iOS 27.2.1.
- MP3 gapless trim is omitted when it cannot be derived from trusted tags.
- `GetFileHash*` is never used; verification hashes host-side.
- Finder exclusion and AFC sync-lock notification are unqualified on hardware.
