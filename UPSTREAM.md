# Upstream sources and adaptations

This project contains adapted code from three MIT-licensed projects. Their
full license notices are preserved verbatim in
`THIRD_PARTY_LICENSES-rustunes.txt`, `THIRD_PARTY_LICENSES-idevice.txt` and
`THIRD_PARTY_LICENSES-rxctools.txt`. The signing test fixture and the audio
fixtures are licensed as described in `tests/fixtures/AUDIO_FIXTURES.md`.

## fbiba/rustunes

- Revision: `70345d15f4727179c43d4e5a17d633825ccbd4dd`
- License: MIT, Copyright (c) 2026 Feim Biba.
- Source paths and what was adapted:

| Upstream path | Local path | Substantive adaptation |
| --- | --- | --- |
| `crates/music-protocol/src/protocol/framing.rs` | `src/atc/mod.rs` (`Client`) | Replaced the Tokio `ReadWrite` stream and trace machinery with one owning synchronous `Stream`. Kept `u32` little-endian length + binary plist framing, the 16 MiB bound, Ping/Pong handling and discard-on-error. |
| `crates/music-protocol/src/protocol/signing.rs` | `src/atc/signing.rs` | Near-verbatim fixed-host Grappa signer. Kept the exact request bytes, envelope checks, key derivation and 21-byte sidecar. `Debug` is intentionally absent. |
| `crates/music-protocol/tests/fixtures/grappa-fixed-vectors.plist` | `tests/fixtures/grappa-fixed-vectors.plist` | Byte-identical copy (SHA-256 `737a226e…6e4e`). Tests retained. |
| `crates/music-protocol/src/protocol/templates.rs` | `src/atc/templates.rs` | Rebuilt `RequestingSync` and `FinishedSyncingMetadata` from the same identities, anchors and qualified advertisements. |
| `crates/music-protocol/src/protocol/{alac,mpeg,batch,operations}.rs`, `catalogue/mutation.rs` | `src/atc/metadata.rs` | Kept the operation envelope (`revision`, `timestamp`, `operations`), `update_db_info`, `insert_track`, `delete_track`, `update_track`, first-session playlist and the 500-operation envelope bound. Replaced upstream batch machinery with bounded chunks of at most 400 slots across separate sessions; `update_track` now carries the full item projection instead of a title-only repair. |
| `crates/music-protocol/src/protocol/session.rs` | `src/atc/mod.rs` (`Session`) | Kept the handshake order, `SyncAllowed` checks, anchor check, metadata staging, asset manifest, `FileComplete`/`FileError` and `SyncFinished` flow. Dropped Tokio timeouts, evidence retention, 45-table verification and ancillary policy. Replaced Tokio with one owning ATC worker thread that answers Pings during AFC uploads through bounded command, reply and ancillary queues. |
| `crates/music-protocol/src/protocol/transfer.rs`, `protocol/afc.rs` | `src/device/afc.rs` | Kept AFC 40-byte framing, sequence checks, bounded chunked writes and the permanent-path shape. Dropped `GetFileHash*` and the async file-handle abstraction; hashing is host-side. |
| `crates/music-protocol/src/catalogue/{sqlite,identity,prefs}.rs` | `src/catalogue.rs` | Kept readings of `MediaLibrary.sqlitedb` + WAL, the `frpd` identity and the local read-only copy discipline. Dropped the 45-table verifier and journal bindings. Added explicit classification: cloud, purchase, placeholder and non-purgeable rows are reported and left untouched; a placeholder with a local Music asset is rejected as ambiguous. |
| `crates/music-protocol/src/media/{metadata,artwork,png,jpeg,format}.rs` | `src/source.rs` | Kept lofty tag reading, focused artwork extraction, JPEG pass-through, narrow PNG→JPEG conversion, cover checksum rule and format→wire mapping. Dropped Symphonia MP3 decoding, the image crate and fingerprint machinery. |
| `docs/02-atc-sync-protocol.md`, `docs/03-transport-usb-and-wifi.md`, `docs/04-media-library-database.md`, `docs/10-library-ownership-and-first-sync.md` | design throughout, `src/device/sync_lock.rs` | Used as the protocol reference for message order, anchors, asset paths, cloud-item boundary and first-session behavior. §7.9's lock file, nonblocking AFC lock and `com.apple.itunes.syncing` flag were reduced to a bounded acquisition/release guard with no notification service; host exclusion is not claimed. No document text was copied into code. |

Adaptations remove: Tokio, Symphonia, the `image` crate, mDNS/Wi-Fi, syslog,
backup/restore, journals, saved plans and broad verification. No Apple code,
key, table or disassembly is redistributed; the signer is an interoperability
reimplementation of one observed profile built from standard crypto crates.

## jkcoxson/idevice

- Revision: `d32c8189c51c2789496b0768039419c3705498c3` (released `v0.1.68`)
- License: MIT, Copyright 2026 Jackson Coxson.
- Source paths and what was adapted:

| Upstream path | Local path | Substantive adaptation |
| --- | --- | --- |
| `idevice/src/usbmuxd/{mod,raw_packet}.rs` | `src/device/usbmuxd.rs` | Synchronous `UnixStream`; kept the 16-byte little-endian header, XML plist version 1, message type 8, `ListDevices`, `ReadPairRecord`, `Connect` and the byte-swapped port. Dropped listener, server and save/delete pair record. Wi-Fi devices are listed by usbmuxd but served over a direct `TcpStream` to the address in `NetworkAddress`, not a usbmuxd `Connect`. |
| `idevice/src/pairing_file.rs` | `src/device/pairing.rs` | Kept pair-record field parsing and PEM normalization. |
| `idevice/src/sni.rs` | `src/device/pairing.rs` | The upstream verifier accepts every server certificate. Here the server certificate is pinned to the `DeviceCertificate` from the pair record and real handshake-signature checks are delegated to `WebPkiServerVerifier`. There is no accept-any-certificate helper. |
| `idevice/src/services/lockdown.rs`, `idevice/src/lib.rs` | `src/device/lockdown.rs`, `src/device/stream.rs` | Kept `GetValue`, `StartSession`, `StopSession`, `StartService`, 4-byte big-endian XML plist framing and TLS with client authentication. SNI remains `Device`. |
| `idevice/src/services/afc/{packet,opcode,mod}.rs` | `src/device/afc.rs` | Kept magic `CFA6LPAA`, five `u64` little-endian header fields, sequence numbers, status decoding and the narrow opcode set. |
| `idevice/src/services/heartbeat.rs` at `c8fff6d7fb2690eaeb591ce510754effa7b1e19b` | `src/device/heartbeat.rs` | Replaced Tokio `select!` and `sleep` with one blocking `Stream` in a named worker thread, an `AtomicBool` stop flag and a joined `Drop`. Kept the 4-byte big-endian XML plist framing, `Interval`, `SleepyTime` and the `Command: Polo` reply. |

`com.apple.itunes.lock_sync` and `com.apple.atc` are not present in idevice;
the narrow sync lock and the ATC service were added from rustunes' transport
documentation, not copied from idevice.

## software-mansion-labs/rxctools

- Revision: `fc2dd0bdfbf82b987ee305720335d03efaf4c946`
- License: MIT, Copyright (c) 2026 Krzysztof Magiera. Full notice in
  `THIRD_PARTY_LICENSES-rxctools.txt`.
- Source paths and what was adapted:

| Upstream path | Local path | Substantive adaptation |
| --- | --- | --- |
| `src/xpc.rs` | `src/coredevice/xpc.rs` | Kept the XPC object encoder/decoder, wrapper and HTTP/2 framing, RSD service map, shim-port fallback and the every-type wire corpus. Replaced the donor error type with `anyhow` and added a process-stable host UUID derived from the hostname. The donor's accept-any-certificate verifier was not used. |
| `src/tunnel.rs` | `src/coredevice/tunnel.rs` | Kept the CDTunnel request/response, the smoltcp `QueueDevice`, the nonblocking TLS link, the loopback TCP/UDP proxy, UDP port binding and the command-scoped worker thread with `Drop` teardown. Dropped the daemon mode, HTTP info server and global API address; a `ProxySource` supplies the paired Lockdown stream instead. |
| `src/screen.rs` | `src/coredevice/hid.rs` | Kept the media-stream offer encoding, protobuf helpers, touch report layout, touch delay and RAII stream teardown. Dropped the RTP/HEVC depacketizer, frame decoder and screen viewer; only the session needed to authorize HID input is adapted. |

The RSD host-UUID rule and the action-envelope shape come from `jkcoxson/idevice`
at `c8fff6d7fb2690eaeb591ce510754effa7b1e19b` (`idevice/src/services/rsd.rs`,
`idevice/src/services/core_device/mod.rs`), which is also MIT-licensed and
already credited above. Wire tests use the donor's recorded corpus.

## icloud-photos-downloader (design reference only)

- Revision: `6e1812ec8f730dd50a09cb420723e3f8e9bfc222`
- License: MIT, Copyright (c) 2016 Nathan Broadbent. Full notice in
  `THIRD_PARTY_LICENSES-icloudpd.txt`.
- No code or test data was copied. The photos pull path adapts transfer
  invariants from `src/icloudpd/download.py`, `tests/test_partial_download.py`,
  `tests/test_filenames.py`, `tests/test_download_live_photos.py` and
  `docs/{naming,size,raw}.md`: a same-directory temporary file published by
  rename only after an authoritative size check, distinct paths for collisions
  instead of silent overwrite, zero-write dry runs, and separate treatment of
  Live Photo and RAW companions whose logical pairing is not inferred from
  basenames.

## Other references

- `libimobiledevice/ifuse` at `f7eac74184ff240c8ba9cf9b413eed75968a462a`
  (`src/ifuse.c`, LGPL 2.1-or-later, Copyright (c) 2008 Matt Colyer) was read
  only as an independent description of ordinary AFC filesystem access
  (`getattr`→file info, `readdir`→directory listing, `open`/`read`/`release`).
  No code was copied and it is not a runtime dependency.
- Apple Image Capture documentation (`image-capture-imgcp1003/mac` and
  ImageCaptureCore `ICCameraFile`, `ICCameraDevice.contentCatalogPercentCompleted`,
  `ICCameraDeviceDelegate`, `ICCameraItem`) was consulted to distinguish AFC
  filesystem access from a complete native Photos-library export. No Apple
  material is redistributed.

## Third-party audio fixtures

`tests/fixtures/tone-*.{mp3,m4a,wav,flac,aif}` were generated with FFmpeg as
synthetic 440 Hz tones by the rustunes project and are used only as parser
inputs. See `tests/fixtures/AUDIO_FIXTURES.md` for exact provenance and hashes.
