# Contributing to ALBW

Start with the [architecture guide](docs/ARCHITECTURE.md). Open an issue before a protocol or save-format change so other contributors can review compatibility.

## Build and test

On Windows x64, install [Rust](https://rustup.rs/) and run these commands from the repository root.

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal
cargo build --locked --profile dev-fast --bin zakuro --bin 3dsrecomp
cargo test --locked --profile dev-fast -p zakuro
```

These checks do not need a game. The `dev-fast` profile disables link-time optimisation to shorten rebuilds. Run `.\run-albw.cmd --build-only` for the release launcher used below.

## Optional local playtest

With Python 3.10+ and your own locally recompiled EUR game, run the following commands. Replace the example path with your local file.

```powershell
python scripts/playtest.py launch --players 2 --host --rom "D:\Games\ALBW.3ds"
python scripts/playtest.py status
python scripts/playtest.py stop
```

The Python client uses the standard library. The launcher creates sandboxes in `target/tmp/playtest/` and can copy local save data there. The control bridge listens on localhost only when enabled. Keep playtest output private. See `python scripts/playtest.py --help` for additional commands.

See [the maintainer guide](docs/RELEASES.md) for portable builds and updater tests.

## Before opening a pull request

- Keep changes focused. Explain player-visible effects and list the tests you ran.
- Test UI changes at normal and compact window sizes. For co-op changes check both the host and guest, including a disconnect and rejoin.
- When editing C hooks, recompile the local game and verify the corresponding Rust layout and hook version.
- Inspect `git diff --cached --stat`. Exclude game data, generated native libraries, ROMs, keys, saves, screenshots of private sessions and personal paths.
- Include attribution and license details for new assets or dependencies.

Report a bug through the [issue form](https://github.com/Benjifilly/ALBW/issues/new/choose). Please keep reports about this fork here so the upstream maintainers can focus on their own projects.
