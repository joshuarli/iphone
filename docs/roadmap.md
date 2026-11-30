# Roadmap

This is the single plan for this repository: all current and future work, and the handoff for resuming it. Campaigns are sections below, and their items interleave in **Sequence**. "Resume the roadmap" means continue from **Status**.

## Status

- State: `handoff`. Campaign: **Photos metadata**. Slice in progress: **PM-2** (apply metadata to the Mac Photos library), blocked on AFC access. Wi-Fi transport is best-effort and unresolved; see **Photos metadata → Blocked**.
- Last accepted revision: `9f0deb7`. Integration branch green: `cargo test` 172 passed, 0 failed; `cargo build --release` succeeds; `cargo tree | rg 'tokio|symphonia|ffmpeg'` empty. Standards gate applied; its must-fixes for the device-control slices are folded into `9f0deb7` and the photos gate into `4bd0a48`.
- Accepted slices: CTL-1, CTL-T, CTL-2, CTL-3, CTL-4, CTL-5, CTL-6, CTL-7 and the Developer Mode reveal command; WI-FI-1 (paired Wi-Fi transport); PM-1 (favorites/album sidecar).
- Parked: **app list** (CTL-5 remainder) — `com.apple.coredevice.feature.listapps` acknowledges the request but sends no reply on the 60 s read; retry when XPC side-channel streams are handled. **Shortcuts completion** — launch is accepted and reports a process token, but no installed shortcut with a known name is available to prove the effect.
- Hardware qualified here: paired iPhone `00008120-00182C5002FB601E` ("Josh's iPhone"), iOS 27.2.1, over USB for CTL with Developer Mode enabled and the developer disk image mounted; paired iPhone `00008101-000D501E22D8001E` ("thanks tim for the nice phone (2)"), iOS 27.2, over Wi-Fi for WI-FI-1. On the latter, `device list`, `device`, a 1665-resource dry run and a four-file live pull (4,158,344 bytes) with clean SIGINT passed before the sync session ended. On the former, `settings get/set` with readback and restore, `device battery`, `coredevice probe`, `screenshot`, `clipboard set/get`, `app launch`, `orientation rotate`, `springboard icons`, `shortcuts run` (launch only) and `hid tap` passed.
- Next slice: **PM-2**. Blocker: usbmuxd lists zero devices and AFC closes its socket immediately; lockdown on direct TCP still answers the device name. Unlocking alone did not restore AFC. Remaining CTL proof is in **Needs environment**. Resume prompt: "resume the roadmap".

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

PM-1 is accepted; PM-2 is next and blocked on hardware (see **Photos metadata → Blocked**). No ready CTL items remain locally; the parked app-list and Shortcuts-completion items are recorded on **Status** with their retry conditions and re-enter Sequence when those conditions hold. Every accepted slice ended on its acceptance command and the narrowest affected suite on the integrated tree. CTL-T was disjoint from CTL-1 and CTL-2 and ran alongside them; all other slices shared the CLI schema and ran serially.

## USB device control

**Goal:** make `iphone` a capable local device-control CLI: inspect settings and device state, perform a small set of reversible settings writes, capture the screen, read and write the clipboard, launch apps and shortcuts, and ultimately drive input over USB — with each capability marked by what is actually verified rather than what was merely encoded.

**State:** `parked` — app-list streaming and Shortcuts completion remain unproven.

### Decisions

- **Owner, 2026-11-29:** reversible writes on the attached phone are authorized for qualification. Bounds: read the original value, write once, read back, restore the original; never run a write in an automated test; every write transcript is kept in the commit or PR evidence. Reversal applies to device name, appearance, and accessibility controls.
- **Owner, 2026-11-29:** Diagnostics Relay restart, shutdown, and sleep are implemented in the protocol client but are **not** exposed as CLI commands. Reason: they act outside the repo and are disruptive; a confirmation flag does not make them reversible.
- **Owner, 2026-11-29:** authorized unlocking the phone and using Xcode to mount the personalized developer image for qualification. The shipped CLI still does not mount images or enable Developer Mode; `device reveal-developer-mode` only reveals the Settings toggle.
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
- **CTL-5:** screenshot produced a 47,419-byte PNG with a valid header; clipboard set/get round-tripped text and was restored; `app launch` returned a process token for `com.apple.Preferences`; `orientation rotate` reported the resulting state and was restored to portrait; SpringBoard layout was read without a write. `app list` remains parked: the request is acknowledged but no reply arrives within 60 s. Failure: a launch success claimed as an app-visible effect, or a SpringBoard write.
- **CTL-6:** `shortcuts run ChargeLimit --input 80` launched `com.apple.shortcuts` and reported a process token; completion and any setting change were explicitly reported as unverified. Failure: a settings change claimed from launch success alone.
- **CTL-7:** `hid tap 32768 32768` opened the display-service media session, sent a bounded touch report and tore the session down; the command states that no independent effect check is available. Failure: a bare packet send reported as an acted-on event.

### Needs environment

- Human visual check that a changed appearance, color filter, text size, or Reduce Motion looks right on the device. Command: `iphone settings set appearance dark` then look at the phone.
- Developer Mode was enabled and the phone restarted by the owner on 2026-11-29; the personalized developer disk image was mounted with the phone unlocked. `iphone settings get developer-mode` returns true and `iphone coredevice probe --json` now lists 85 services, including configuration, screenshot, pasteboard, app, devicecontrol and HID. Any future re-qualification must start from those two commands and require the phone to be unlocked.
- Xcode Device Hub interaction under daily use: camera/microphone conflict, Phone or FaceTime interruption. Not available to this CLI's offline tests.
- HID effect proof: `hid tap` opened and tore down a display session, but no independent UI change was observed. To prove an acted-on effect, tap a known control on screen and read back the resulting setting or screenshot; the session path itself is qualified.
- A locally installed shortcut with a known name is needed for the Shortcuts completion proof; only the launch is qualified so far.
- App-list proof: `app list` needs XPC side-channel stream handling; the current single-reply read finds no response. Retry with a streaming `listapps` client if app enumeration becomes necessary.
- iOS versions other than 27.2.1; no other device is attached here.

### Execution boundary and non-goals

- Authorized: local code, tests, and docs; read-only probing on the attached phone; the bounded reversible writes described in the owner decision; screenshot and clipboard reads; app launch; HID input inside a display session.
- Forbidden: pushing; system preference-file editing through AFC or CoreDevice file services; configuration-profile or `.mobileconfig` installation; wallpaper writes; firmware or developer-image mounting from the CLI (Xcode may mount it for qualification, with the owner's authorization); power requests from the CLI; linking Tokio; installing a custom companion app; adding a second Wi-Fi transport (the existing paired USB/Wi-Fi transport is retained); a daemon or host TUN interface.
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
