# Roadmap

This is the single plan for this repository: all current and future work, and the handoff for resuming it. Campaigns are sections below, and their items interleave in **Sequence**. "Resume the roadmap" means continue from **Status**.

## Status

- State: `handoff`. Campaign: **Photos metadata**. Slice in progress: **PM-2** (apply metadata to the Mac Photos library), blocked on AFC access. Wi-Fi transport is best-effort and unresolved; see **Photos metadata → Blocked**.
- Last accepted revision: `4bd0a48`. Integration branch green: `cargo test` 162 passed, 0 failed; `cargo build --release` succeeds; `cargo tree | rg 'tokio|symphonia|ffmpeg'` empty. Standards gate applied and its four must-fixes folded into `4bd0a48`.
- Accepted slices: CTL-1, CTL-T, CTL-2, CTL-3, CTL-4, CTL-5, CTL-6; WI-FI-1 (paired Wi-Fi transport); PM-1 (favorites/album sidecar).
- Parked: **CTL-7** (HID) — the HID and display-service media services are not advertised on the qualified phone (Developer Mode off, iOS 27.2.1). Retry condition: `iphone settings get developer-mode` reports true and `iphone coredevice probe --json` lists the HID services; then prove the display-session lifecycle before sending input.
- Hardware qualified here: paired iPhone `00008120-00182C5002FB601E` ("Josh's iPhone"), iOS 27.2.1, over USB for CTL; paired iPhone `00008101-000D501E22D8001E` ("thanks tim for the nice phone (2)"), iOS 27.2, over Wi-Fi for WI-FI-1. On the latter, `device list`, `device`, a 1665-resource dry run and a four-file live pull (4,158,344 bytes) with clean SIGINT passed before the sync session ended.
- Next slice: **PM-2**. Blocker: usbmuxd lists zero devices and AFC closes its socket immediately; lockdown on direct TCP still answers the device name. Unlocking alone did not restore AFC. Resume prompt: "resume the roadmap".

## Charter

- Decide and keep going. Record a decision only when a later slice depends on it.
- The owner's grant covers local code, tests, docs, and the named reversible operations on the attached phone. Pushing, profile installation, and developer-image mounting with Apple's signing service are outside it.
- Hard stops park the item: an irreversible or outside-the-repo action, a boundary this campaign forbids, or a loop that cannot check anything. Pushing is always forbidden.
- Fix egregious problems met on the way in their own commit, to the thresholds stated in Decisions; record anything else and leave it.
- Parity before optimization. Every referenced behavior gets a failing test first; speed, size, and polish come after functional coverage.
- Parallel lanes use worktrees at `.work/wt/<lane>`, never `/tmp`, and follow `orchestrate`'s worktree lifecycle. Items sharing files run serially. The disjoint sets are named in **Sequence**.
- Every commit is a Conventional Commit with the workstream as its scope; the item ID is in the body. Code comments never cite the roadmap.
- A slice ends on its acceptance command and the narrowest affected suite on the integrated tree. The full suite runs at a milestone and at close. Red work never lands on the integration branch.
- A failing item gets at most three attempts, then parks on its branch with the cause and a retry condition. No retry to green.

## Sequence

PM-1 is accepted; PM-2 is next and blocked on hardware (see **Photos metadata → Blocked**). CTL-7 is parked on **Status** with its retry condition; it re-enters Sequence when that condition holds. CTL-T was disjoint from CTL-1 and CTL-2 and ran alongside them; all other slices shared the CLI schema and ran serially.

## USB device control

**Goal:** make `iphone` a capable local device-control CLI: inspect settings and device state, perform a small set of reversible settings writes, capture the screen, read and write the clipboard, launch apps and shortcuts, and ultimately drive input over USB — with each capability marked by what is actually verified rather than what was merely encoded.

**State:** `parked` — HID needs a service the qualified phone does not advertise.

### Decisions

- **Owner, 2026-11-29:** reversible writes on the attached phone are authorized for qualification. Bounds: read the original value, write once, read back, restore the original; never run a write in an automated test; every write transcript is kept in the commit or PR evidence. Reversal applies to device name, appearance, and accessibility controls.
- **Owner, 2026-11-29:** Diagnostics Relay restart, shutdown, and sleep are implemented in the protocol client but are **not** exposed as CLI commands. Reason: they act outside the repo and are disruptive; a confirmation flag does not make them reversible.
- **Prescribed:** keep the existing certificate pinning in `src/device/pairing.rs`. The rxctools donor verifier accepts any server certificate (`rxctools/src/lockdown.rs:99`); that helper is not used. Reversal: only an owner decision to weaken pairing.
- **Prescribed:** no Tokio. Adapt rxctools' synchronous shape (`smoltcp` + `mio` + `rustls`, command-scoped `OwnTunnel` with a worker thread and `Drop` teardown) and idevice's service protocols. New dependencies must stay inside the repo's gates: `cargo tree | rg 'tokio|symphonia|ffmpeg'` prints nothing; release build time and binary size must be measured against `8cb8ec4` and a regression beyond run-to-run spread is rejected. Egregious means a >2x wall-time regression in a named local acceptance command, fixed in its own commit.
- **Prescribed:** `pymobiledevice3` at `a7821be5` is GPL-3.0 and is a **keys-and-value-types reference only**; no code, fixtures, or text from it enters the repo. `idevice` at `c8fff6d7` and `rxctools` at `fc2dd0bd` are MIT; adapted files are recorded in `UPSTREAM.md` with their notices.
- **Prescribed:** capability states are `implemented`, `available-on-this-phone`, `readable`, `writable`, `verified`. A missing getter stays `unknown`; an accepted write stays unverified until readback; a write with no getter is `write-only/unverified`. A command that sets appearance never claims to configure the automatic light/dark schedule.
- **Prescribed:** an operation that has no independent readback cannot claim success from a sent packet. HID sends and Shortcuts launches require an observable result; otherwise the slice reports "sent, effect unknown" and stays unverified.
- **Prescribed:** the host UUID used for every RSD connection in one command scope is one generated value, reused across all connections sharing a tunnel (iOS 27.2+ rule at `idevice/src/services/rsd.rs:43`).
- **Prescribed:** diagnostics output preserves missing and unsupported values as unknown; it never invents defaults.
- **Delegated:** which keys inside the tables in the source assessment enter a slice is decided by that slice inside its declared setting set, using the smallest reversible assumption, and logged in the commit body only when a later slice depends on it.
- **Delegated:** Shortcuts and HID use at most three attempts each; on failure, park the slice with the cause and retry condition instead of broadening scope.

### Baseline

- `cargo test`: 101 passed, 0 failed in 7.05 s wall (test time 0.39 s). `cargo tree | rg 'tokio|symphonia|ffmpeg'`: empty.
- Known pre-existing compiler warnings at the baseline: unused `AtomicBool` in `src/photos/transfer.rs`, unused `error` in `src/photos/pull.rs`, unread `media_anchor` in `src/atc/mod.rs`. Not sliced here.
- `iphone device list` on the attached phone succeeds and reports iOS 27.2.1.

### Acceptance

- **CTL-1:** `settings list --json` returns one record per declared setting with its five capability states and no invented values; `settings get device-name` returns the phone's name. Failure: an absent getter reported as a value, or a write reported as verified without readback.
- **CTL-2:** `settings set device-name` reads the original, applies one write, reads back the new value, restores the original, and reports both readbacks. Failure: a write without a saved original, or an unverified write reported as verified.
- **CTL-3:** `device battery --json` returns the GasGauge dictionary as reported, with absent fields left absent. Failure: a synthesized field, or a power request sent by a CLI command.
- **CTL-T:** a synchronous tunnel opens against the attached phone, RSD discovery returns a service map, and the process drops the tunnel without a leaked worker thread. Failure: a Tokio dependency, an accept-any-certificate verifier, or a host UUID that changes within one command scope.
- **CTL-4:** appearance and at least one accessibility control read and write with readback and restore; controls without a getter are listed as write-only/unverified. Failure: an automatic-schedule claim, or a write reported as verified without readback.
- **CTL-5:** a screenshot file has a decodable image header; clipboard get/set round-trips text; app list and launch report the process result; orientation reports the observed state; SpringBoard layout is read without a write. Failure: a launch success claimed as an app-visible effect, or a SpringBoard write.
- **CTL-6:** one installed shortcut launches with input and an observable result is recorded; without an observable result the command reports "effect unknown". Failure: a settings change claimed from launch success alone.
- **CTL-7:** input events are sent inside an active display session and the session is torn down on success and error; each command names the observable check that proved the effect. Failure: a bare packet send reported as a acted-on event.

### Needs environment

- Human visual check that a changed appearance, color filter, text size, or Reduce Motion looks right on the device. Command: `iphone settings set appearance dark` then look at the phone.
- Personalized Developer Disk Image mounting and Developer Mode enablement (on-device restart and confirmation, possibly Apple's signing service). Record service availability, Developer Mode, mounted-image state, lock state, and exact iOS build before a CoreDevice qualification claim. Observed on 2026-11-29: `DeveloperModeStatus` was false and RSD advertised neither `com.apple.coredevice.configuration`, `com.apple.coredevice.screencaptureservice`, `com.apple.coredevice.pasteboardservice`, `com.apple.coredevice.appservice` nor `com.apple.coredevice.devicecontrol`, so CTL-4/5/6/7 effect proofs are blocked here. Re-run `iphone settings get developer-mode` and `iphone coredevice probe --json` after setup; then `iphone settings set appearance dark`, `iphone screenshot screen.png`, `iphone clipboard set copied` and `iphone clipboard get`. The Shortcuts bridge needs an installed shortcut named by the operator before its launch can be observed. AMFI action 0 was requested and acknowledged on 2026-11-29, so the toggle is now visible; the owner still has to switch it on and confirm the restart.
- Xcode Device Hub interaction under daily use: camera/microphone conflict, Phone or FaceTime interruption. Not available to this CLI's offline tests.
- HID effect proof for CTL-7: with Developer Mode enabled, open the display-service media session, send one bounded input event through `com.apple.coredevice.hid.universalhidservice`, verify an observable change, and tear the session down on both success and error. The command for a retry is `iphone coredevice probe --json`, then a HID command once the service is advertised.
- A locally installed shortcut suitable for the launch spike; if none is installed, the Shortcuts effect proof stays open.
- iOS versions other than 27.2.1; no other device is attached here.

### Execution boundary and non-goals

- Authorized: local code, tests, and docs; read-only probing on the attached phone; the bounded reversible writes described in the owner decision; screenshot and clipboard reads; app launch; HID input inside a display session.
- Forbidden: pushing; system preference-file editing through AFC or CoreDevice file services; configuration-profile or `.mobileconfig` installation; wallpaper writes; firmware or developer-image mounting through Apple's signing service; power requests from the CLI; linking Tokio; installing a custom companion app; adding a second Wi-Fi transport (the existing paired USB/Wi-Fi transport is retained); a daemon or host TUN interface.
- Non-goals with reasons: direct setters for brightness, volume, Focus, Wi-Fi radio, Bluetooth, and charging (no implementation evidence in the inspected configuration client); "Button Shapes" from the layout-debug borders action (it is a debug overlay); live screen mirroring and a video decoder (a later milestone); photos push and Music changes unrelated to the named baseline tickets.

### Reference

- Source assessment: the owner's campaign draft (commit `8cb8ec4` context), covering settings, diagnostics, CoreDevice configuration, screenshots, clipboard, apps, SpringBoard, Shortcuts, and HID.
- Protocol donors checked at the exact revisions: `idevice` `c8fff6d7fb2690eaeb591ce510754effa7b1e19b` (`services/lockdown.rs`, `services/diagnostics_relay.rs`, `services/core_device/{mod,configuration_service,screencaptureservices,pasteboard_service,app_service,orientation_service,hid}.rs`, `services/rsd.rs`, `tools/src/{coredevice_configuration,hid}.rs`); `rxctools` `fc2dd0bdfbf82b987ee305720335d03efaf4c946` (`src/{tunnel,xpc,lockdown,xctest}.rs`).
- Keys and value types only: `pymobiledevice3` `a7821be5833160bf33e4035f172f841bd41c5343` (`lockdown_service_provider.py`, `cli/lockdown.py`).
- Repo contracts: `AGENTS.md`, `docs/architecture.md`, `docs/cli.md`, `docs/testing.md`, `UPSTREAM.md`.

## Photos metadata

**Goal:** carry iPhone favorites and user albums into the Mac Photos library, without iCloud, a companion app, or a third-party licence.

**State:** PM-1 accepted; PM-2 not started. The owner asked for the metadata to be applied to the Mac Photos library and authorized a local backup; investigation showed AFC can read `/PhotoData/Photos.sqlite` directly, so no backup is required.

### Decisions

- **Owner, 2026-11-29:** the destination is the Mac Photos library, not just a sidecar. A local backup was authorized as a means to that end but is unnecessary while AFC access works.
- **Prescribed:** AFC is the metadata source. Read-only copies of `Photos.sqlite` and its `-wal`/`-shm` side files go into private host scratch; nothing is written back to the phone. The destination archive is authoritative for media; the sidecar is added metadata, never a source for pull planning.
- **Prescribed:** the sidecar is `<archive>/photos-metadata.json`, version 1, keyed by DCIM-relative path. Join-table and ZASSET columns are resolved by name because their numeric prefixes vary by iOS build; only `ZGENERICALBUM.ZKIND = 2` rows count as user albums. Trashed assets are excluded; hidden assets are kept.
- **Prescribed:** the sidecar is published atomically through the existing temporary-file helper, and its phase is covered by the existing SIGINT/SIGTERM guard. A dry run reports counts and writes nothing.
- **Open decision for PM-2:** whether to import exported files that are not already in the Mac Photos library, or only update items already present. The Mac library has 1694 assets with UUID-style filenames, so filename matching will not work; content-hash matching against library originals is the proposed join for existing items. Importing is a larger mutation and has not been authorized explicitly.

### PM-1 acceptance

- `iphone sync photos pull <DEST> --metadata` writes a versioned sidecar; `--dry-run` prints counts and writes no file.
- Offline tests cover favorites, trashed exclusion, user-album filtering, DCIM path normalization, join tables with mismatched column numbers, and the sidecar version. `cargo test` 162 passed. Standards gate findings were fixed before the commit.
- Not verified on hardware: the real iOS 27.2 database schema and a real sidecar. There was no AFC session when the slice closed.

### PM-2 acceptance

- Read the sidecar and apply favorites and albums to the Mac Photos library through its scripting dictionary (`favorite` is writable, albums can be created, and media items can be added to an album).
- A dry run prints the exact plan and changes nothing. A live run reports matched, imported, favorited, and album-added counts.
- Prove that a favorite and an album membership set by the tool are observable in Photos afterwards. Do not claim success from a sent Apple Event alone.

### Blocked

- **Wi-Fi is unreliable and unresolved.** AFC access to `00008101-000D501E22D8001E` is gone: usbmuxd lists zero devices, the Bonjour advertisement persists, lockdown on direct TCP returns the correct `DeviceName`, but `StartService com.apple.afc` returns a port whose socket closes as soon as AFC framing is sent. This was reproduced through the repo's own Rust stack. Unlocking the phone and re-triggering Finder Wi-Fi sync did not restore it; no USB device is attached. Treat Wi-Fi as best-effort and use USB when a command must work. This is a documented limitation, not an accepted behavior.
- Retry condition: connect the phone over USB. Re-triggering Wi-Fi sync in Finder is no longer sufficient on its own; confirm `iphone device list` shows the phone and `iphone device` reports it before relying on AFC. Bonjour fallback is not a fix — discovery is not the missing piece.
- After that, run a `--metadata` dry run, compare the parsed counts with the phone, then a live pull into a scratch archive and inspect the sidecar before starting PM-2.

### Reference

- AFC exposes `/PhotoData/Photos.sqlite` alongside `/DCIM`; this is used by `iOS-Photo-Exporter` and `DCIMDock` on real devices and does not require a backup or jailbreak.
- `osxphotos sync --import Photos.sqlite --set favorite,albums` documents the same metadata schema from an iMazing-copied database; iMazing and osxphotos are not installed here and were not added as dependencies.
- macOS Photos scripting dictionary (`sdef /System/Applications/Photos.app`) exposes `import`, `make new album`, `add`, and a writable `favorite` property on media items.

## Later

- IMS-1 (P1) — make interrupted asset uploads converge on the next sync; design in `docs/rfc/IMS-1-interrupted-asset-recovery.md`.
- IMS-2 (P1) — verify audio for bound tracks under `--verify` and repair replaced phone bytes.
- IMS-3 (P4) — qualify a native Mac → iPhone Photos push protocol before any write.
- Photos wallpaper, Home-screen icon layout writes, and live screen mirroring — after the corresponding read paths have readback evidence.
