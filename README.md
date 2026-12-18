<div align="center">

# ALBW

**Explore Hyrule together in *The Legend of Zelda: A Link Between Worlds*.**

[![Windows build](https://github.com/Benjifilly/ALBW/actions/workflows/windows.yml/badge.svg)](https://github.com/Benjifilly/ALBW/actions/workflows/windows.yml)
[![License](https://img.shields.io/badge/license-MIT-97723f)](LICENSE)
![Platform](https://img.shields.io/badge/Windows-x64-2e5262)
![Players](https://img.shields.io/badge/co--op-2--3_players-47633b)

[**Download Windows x64**](https://github.com/Benjifilly/ALBW/releases/latest/download/ALBW-Windows-x64.zip) · [Source ZIP](https://github.com/Benjifilly/ALBW/archive/refs/heads/main.zip) · [**Guide français**](docs/FR.md) · [**Troubleshooting**](docs/SETUP.md) · [**Contribute**](CONTRIBUTING.md)

<img src="docs/images/title.png" width="880" alt="ALBW title screen showing Play, Multiplayer and Tunics against Thomas Cole’s The Departure">

</div>

ALBW is an experimental Windows co-op client for the **European Nintendo 3DS edition** of A Link Between Worlds. Each player runs a local copy. When you enter the same area, you can see your companions, their equipment and their movements. The client uses [Zakuro and 3dsrecomp](NOTICE.md) to compile the game locally and add co-op behaviour.

> [!IMPORTANT]
> Bring your own **decrypted EUR copy**, title ID `00040000000EC400`. This repository contains the client and tools. It includes no game, keys, saves or recompiled game code. Back up your save before trying co-op.

## Start on Windows

[**Get the portable Windows release**](https://github.com/Benjifilly/ALBW/releases/latest/download/ALBW-Windows-x64.zip) and extract the entire ZIP into its own folder. Open **ALBW.exe**, then follow [First launch](#first-launch). The client checks for stable releases in the background and installs verified updates after you close all windows. See [updates and recovery](docs/RELEASES.md) for details and the opt-out.

### Build from source

Install [Git](https://git-scm.com/download/win) and [Rust with rustup](https://rustup.rs/). Use a 64-bit Windows PC with an up-to-date graphics driver. Open a new PowerShell window.

```powershell
git clone https://github.com/Benjifilly/ALBW.git
cd ALBW
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal
.\run-albw.cmd
```

Using the ZIP instead? Extract the entire archive, open PowerShell in the folder containing `Cargo.toml` and run the last two commands. The first build downloads dependencies and may take several minutes. Afterwards, launch **ALBW.exe** directly.

### First launch

**Settings → General → Interface language** changes menus and co-op notices immediately. The default follows your system. Choose English, French, Spanish, German, Italian, Portuguese, Dutch, Russian, Japanese, Korean, Simplified Chinese or Traditional Chinese. **Console language** controls game text independently on the next launch or reset. See the [changelog](CHANGELOG.md).

1. Choose **Play** and select the folder containing your decrypted game.
2. Select **Recompile** under Play. If needed, install MinGW-w64 GCC or accept the offered Zig compiler download. Wait for **Native PC Port** to appear.
3. Choose **Multiplayer** to set up a room, or **Play** to start solo.

Keep the `overrides/` directory beside the executable. After the first compilation, the Windows portable client can update the co-op hooks automatically. It checks the files at startup and reuses compiled code from the local cache. Wait for the progress bar to finish before joining a room. See [native updates](docs/RELEASES.md#native-updates) for manual builds and troubleshooting.

## Play together

| Host | Guest |
| --- | --- |
| Open **Multiplayer → Host a room**. Pick a name and choose **Open room**. | Open **Multiplayer** and select **Join** on the room in the list. |
| Share **This network** for a LAN session or **This computer** for two windows on one PC. | If discovery misses the room, paste the host’s address into **Join by address**. |
| Start the game and enter a shared area. | Start the same game version and meet the host in that area. |

Use the same ALBW revision on all PCs. The default room port is `24873`. For a quick local check, open **ALBW.exe** twice and connect the second window to `127.0.0.1:24873`.

### Revive a companion

If a teammate is still standing, choose **Spectate** after a defeat to watch them. The original game button reads **Spectate** in English and **Regarder** in French. Other game languages keep their original Continue label. The name above the hearts shows who you are watching. Use **L** and **R** to switch between two surviving players.

When a teammate falls, wait for them to enter spectator mode, then activate a **weathervane**. A message above the hearts confirms their return.

## Make your character easy to spot

With **F1** open, changing an outfit or toggling a texture pack refreshes the paused scene behind the panel. You can compare colours and textures without resuming gameplay. HD pictures may take a moment to load.

Choose one of three outfits and apply any of eight dyes. **Original** restores the selected outfit’s own colour. This changes appearance only. Your equipped armour still determines defence.

<p align="center"><img src="docs/images/wardrobe.png" width="740" alt="Blue mail selected with purple dye in the Skin and Colour sections"></p>

Nearby companions have a plain, outlined name. A portrait and arrow point towards companions outside the screen. Adjust these in **Settings → Link**.

| Shortcut | Action |
| --- | --- |
| <kbd>F1</kbd> or <kbd>Esc</kbd> | Open the in-game menu |
| <kbd>F3</kbd> | Inspect co-op status |
| <kbd>F4</kbd> | Open ALBW Essentials |
| <kbd>F5</kbd> / <kbd>F8</kbd> | Save / load a local state |
| <kbd>F9</kbd> / <kbd>F10</kbd> | Cycle layout / switch screen |
| <kbd>F11</kbd> | Toggle fullscreen |

## What to expect

- The client supports up to three visible players, including you. Each player has their own local save.
- Room state, progression and enemy synchronisation are experimental. A cutscene, area transition or state load can leave players out of sync. Keep a backup and test on a separate save.
- Co-op hooks target the EUR release. Other regions and operating systems are outside the tested configuration.

See [setup and recovery](docs/SETUP.md) for updates, save locations and connection checks. For development, start with the [architecture guide](docs/ARCHITECTURE.md) and [test instructions](CONTRIBUTING.md).

## Credits

Built on [Zakuro](https://github.com/fearkov/zakuro) and [3dsrecomp](https://github.com/fearkov/3dsrecomp) by **fearkov**. The title uses Cinzel and Thomas Cole’s *The Departure* (1837). [Source credits and licenses](NOTICE.md) · [MIT](LICENSE)

Independent fan project. Unaffiliated with Nintendo.
