# Orbit native Windows app

Orbit uses Rust and Tauri with the shared Desktop and Controller renderer in `../src`. The released desktop package is named `orbit-rust-preview` in Cargo.

From the repository root, run `npm ci --ignore-scripts`, then `node rust/scripts/prepare-ui.cjs` and `node rust/scripts/prepare-newer.cjs`. Build with `cargo build --manifest-path rust/Cargo.toml --release --locked -p orbit-rust-preview`. Run regression checks with `cargo test --manifest-path rust/Cargo.toml --workspace --release --locked`.

The workspace also retains the separate Orbit Newer prototype and its frontend for development. It is not the released Desktop interface.

The Windows installer script is `scripts/orbit-rust-040-installer.nsi`. Its filename is historical; the embedded product version is 0.4.1. Discord and VR runtime helpers and their notices are in `../src/native`. Their corresponding source and build guidance are retained in the repository.
