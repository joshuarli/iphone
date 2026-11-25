# imusic-sync

One-way USB mirroring of a Mac music folder into an iPhone's native Music app.
See [README.md](README.md) for use.

Build: `cargo build --release`. Test: `cargo test`. Dependency graph:
`cargo tree | rg 'tokio|symphonia|ffmpeg'` must print nothing.

Hard invariants: source bytes are never rewritten; dry runs never mutate the
phone; deletes are signed native `delete_track` operations; nothing is imported
back; state is committed only after catalogue and installed-asset observation;
no Tokio or audio decoding in the shipped graph.

Topics: [architecture](docs/architecture.md), [build and dependencies](docs/build.md),
[validation and hardware status](docs/testing.md),
[upstream provenance](UPSTREAM.md), [audio fixtures](tests/fixtures/AUDIO_FIXTURES.md),
[deferred work](TODO.md) and the
[interrupted-asset recovery RFC](docs/rfc/IMS-1-interrupted-asset-recovery.md).
