# Working on ALBW

This repository is the native Windows client for co-op in A Link Between Worlds (EUR). Start with [the architecture guide](docs/ARCHITECTURE.md) and [contributing notes](CONTRIBUTING.md). The runtime and recompiler are both in this tree.

## Working in the cloud

- The Windows release target is `x86_64-pc-windows-gnu`. In a Linux cloud environment, use `export RUSTUP_TOOLCHAIN=stable` to override the Windows-specific toolchain file for host checks. The desktop dependencies include ALSA, udev, fontconfig and pkg-config. Check the installed tools before building.
- Run `cargo test --locked --profile dev-fast -p zakuro` for the application tests and `python3 scripts/playtest.py --help` for the automation client. The Windows GitHub Actions job builds both binaries on a fresh machine.
- Builds and unit tests need no game. Actual rendering and two-player checks require the owner's local game. Describe any unverified behaviour in the handoff.
- Keep generated native code, game files, personal paths, local test artifacts, saves and third-party texture packs out of Git and release archives.
- Preserve the F1 slide-down interface and existing controller navigation when modifying the menus. The wardrobe and texture panels show a paused preview. Keep settings, save formats and co-op packet IDs compatible.
- Portable update handling lives in `crates/zakuro/src/update.rs` and `scripts/install-update.ps1`. The current release version is `theme::APP_VERSION`. Packaging instructions are in [the release guide](docs/RELEASES.md).
