# Build

```sh
cargo build --release
cargo test
```

`rust-toolchain.toml` pins `nightly-2026-09-15`; keep that pin unless the owner
asks to change it. The release profile strips symbols, uses thin LTO and one
codegen unit. The stripped binary is 3,550,352 bytes; `cargo tree --prefix none
| sort -u` reports 103 lines including the root crate.

The shipped graph has no `tokio`, `tokio-util`, `tokio-rustls`, Symphonia,
FFmpeg/libav, playback engine, mDNS/HTTP server, telemetry or backup service:

```sh
cargo tree | rg 'tokio|symphonia|ffmpeg'
```

Each dependency does one job: `rusqlite` uses the system SQLite with hooks and
limits, `plist` reads XML and binary plists, `lofty` reads tags and audio
properties, `sha2`/`sha1`/`hmac`/`aes`/`cbc`/`ring`/`rustls` cover digests and
the ATC signer and authenticated TLS, `png`/`jpeg-encoder` convert embedded
artwork, and `clap`/`serde`/`anyhow`/`libc` cover the CLI, state and sockets.
