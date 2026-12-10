# Rune upstream provenance, 2026-12-10

- Repository: https://github.com/anomalyco/rune
- Default branch: dev
- Commit: 6efcb2210897bbeac44dcb50f72edeec2c490586
- Commit timestamp: 2026-12-10T21:14:09+10:00
- NeuroMita base: d21d856a801b927fde81496af8b44b64c7fca573
- Cargo's Rune Git source is replaced with vendor-rune for offline builds.
- The previous four top-level AccessKit overrides were removed because this
  Rune revision directly depends on the renamed rune-accesskit-* packages.
- Reproduce a Windows build with Rust 1.100 and:
  `cargo build --offline --locked --bin neuromita`
- The vendor-rune/rune-paint crate includes the six unchanged canonical WGSL
  files staged by upstream scripts/publish-crates.sh for standalone builds.

## Restore this checkout from its Git bundle

1. Extract the ZIP; it contains `repository.bundle` and `repository.bundle.sha256`.
2. Verify the SHA-256 of `repository.bundle` against its checksum file.
   PowerShell: `(Get-FileHash .\repository.bundle -Algorithm SHA256).Hash`
3. Clone the self-contained history:
   `git clone -b codex/rune-upstream-20261210 ./repository.bundle ./NeuroMita-Rust`
4. From the restored checkout, with Rust 1.100 and MSVC build tools on Windows:
   `cargo build --offline --locked --bin neuromita`
5. The dev executable is `target/debug/neuromita.exe`. To render the bundled UI
   fixture without starting services or accessing a real profile, use
   `target/debug/neuromita.exe --ui-preview --snap home.png --tree home.json --size 1120x680 --scale 1 --settle`.

The Rune GUI binary reserves an 8 MiB Windows MSVC stack (virtual address space;
initial commit stays 4 KiB). The default GPU backend is unchanged. The bundle
contains the project and pinned Cargo sources, not installed AI model weights,
user settings, credentials, or target/build outputs.
