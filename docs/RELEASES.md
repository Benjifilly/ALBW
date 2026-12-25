# Portable Windows releases

## Install or update

[Download ALBW-Windows-x64.zip](https://github.com/Benjifilly/ALBW/releases/latest/download/ALBW-Windows-x64.zip). Extract **all** files into a writable folder outside the source checkout. Start `ALBW.exe`. No Rust installation is needed for the portable client. You still need your own game and a C compiler for the initial local game recompilation.

In the first player's window, **Settings → General → Automatic updates** controls the background check. It defaults to on for the Windows portable package. The launcher checks the latest stable [GitHub release](https://github.com/Benjifilly/ALBW/releases) at startup. A new commit alone does not trigger an update.

The client accepts a newer `vMAJOR.MINOR.PATCH` tag and the exact Windows ZIP published by this repository. It checks the size and SHA-256 digest from GitHub before staging and checks the digest again before installing. This verifies the download against the release metadata and relies on the security of the GitHub repository.

The installer runs after normal exit. Close all local players, wait a few seconds and relaunch. Only the executable, hook sources and distribution documents are replaced. Player settings, saves and mods stay in place. Git checkouts, source builds and playtest instances skip automatic installation.

## Moving to v0.3.0

Back up `user/`, `players/` and `states/` before updating. Keep the entire group on the same release. The host can import a copy of an existing save from **Multiplayer → Adventure → Choose…**. Include `user/coop/` in future backups, as it holds the shared adventures and solo exports.

The stable Windows archive supports LAN and solo play. Keep private Internet tests in their own directory. The standard updater does not replace the optional module.

## Native updates

Starting with v0.2.2, the first portable window checks for changed co-op hooks when automatic updates are on. It needs one playable EUR game in the library, native execution enabled and a previous local compilation. Wait for the progress bar to finish before starting a co-op session. Menu-only updates leave the installed hooks alone. Initial game compilation still requires **Recompile**. With multiple copies, a custom build or automatic updates off, use **Library → Recompile again** on the desired game.

Keep the local build cache under `%LOCALAPPDATA%\3dsrecomp`. The client checks compiler settings, code and included headers before reusing compiled objects. Cache loss, a different compiler, changes to game code or a new generator can still require a full build. The progress bar counts the remaining compilation work separately from reused files. The time estimate excludes final linking.

For troubleshooting, setting `ALBW_FULL_OPT=1` before a manual build restores GCC's previous optimization level for generated code. Setting `RECOMP3DS_NO_CACHE=1` forces fresh analysis with all local hints and a full build. Remove these temporary overrides after testing.

If you go offline, the existing client remains usable. If an install fails, see `albw-update.log`. For manual recovery, extract a fresh ZIP into another directory and copy your personal folders after backing them up. The updater requires Windows PowerShell, the Windows system curl and write access to the install folder.

## Maintainers

1. Set `APP_VERSION` in [theme.rs](../crates/zakuro/src/theme.rs). Use three numeric components.
2. On Windows x64, run the tests and [installer regression checks](../scripts/test-installer.py). Run `.\scripts\build-portable.ps1` from PowerShell with Python 3.10+, GNU strip and the Windows GNU Rust toolchain. The build excludes the locally cached game icon and remaps build paths.
3. Inspect the resulting ZIP under `dist/`. Test a clean extraction and confirm the packaged executable starts and can recompile with the bundled hooks.
4. Publish a stable GitHub release tagged `v` followed by the version. Attach **ALBW-Windows-x64.zip** and its **.sha256** file. Keep the ZIP layout stable across releases. GitHub must report the digest on the release asset before automatic installation is eligible.

Never package a working game directory. The archive is built from an explicit list of distribution files.
