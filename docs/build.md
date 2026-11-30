# Build

The tool targets macOS and iOS 27 only. `sync` refuses a phone on any other iOS
version.

```sh
cargo build --release
cargo test
```

`rust-toolchain.toml` pins `nightly-2026-09-15`; keep that pin unless the owner
asks to change it. The release profile strips symbols, uses thin LTO and one
codegen unit.

Release uses `opt-level = 3`, thin LTO, `panic = "abort"` and stripped symbols
through the `dist` profile. `.cargo/config.toml` registers the `mycrates` sparse
index for owned crates; no owned replacement is currently needed. The owned-tool
footer is emitted by `build.rs`-embedded git metadata and the CLI help layer.

The shipped graph has no `tokio`, `tokio-util`, `tokio-rustls`, Symphonia,
FFmpeg/libav, playback engine, mDNS/HTTP server, telemetry or backup service:

```sh
cargo tree | rg 'tokio|symphonia|ffmpeg'
```

Each dependency does one job: `rusqlite` uses the system SQLite with hooks and
limits, `plist` reads XML and binary plists, `lofty` reads tags and audio
properties, `sha2`/`sha1`/`hmac`/`aes`/`cbc`/`ring`/`rustls` cover digests and
the ATC signer and authenticated TLS, `png`/`jpeg-encoder` convert embedded
artwork, `lexopt` provides the sole CLI parser, `unicode-normalization` gives
deterministic destination collision keys, and `serde`/`anyhow`/`libc` cover
state and sockets.
