# Windows setup and recovery

[Home](../README.md) · [Français](FR.md) · [Development](../CONTRIBUTING.md)

For the prebuilt client, follow the [portable installation guide](RELEASES.md) and skip the Rust build.

## Two separate builds

1. **Build the client** with `.\run-albw.cmd`. Rust compiles the application and the recompiler. Use `.\run-albw.cmd --build-only` to skip opening the window. This step requires no game.
2. **Recompile your game** in ALBW. Select the folder containing a decrypted EUR game via **Play**, then use **Recompile**. This step uses a C compiler and the files under `overrides/`. The client can offer to download Zig if no compiler is available.

Supported library extensions are `.3ds`, `.cci`, `.cxi` and `.cia`. Only the European title ID `00040000000EC400` has the co-op hooks. An extension alone cannot identify the region or encryption status.

## First co-op check

1. Build the client, recompile the game and confirm it runs in solo mode.
2. Open **ALBW.exe** a second time. In the first window, open **Multiplayer → Host a room → Open room**.
3. In the second window, use **Join by address** with the **This computer** address from the host. The default is `127.0.0.1:24873`.
4. Pick different colours in **Tunics**, enter the same area in both games and move one character. Press **F3** to inspect peer status.

On two computers, use the **This network** address shown by the host. The loopback address above always points to the current computer. Use a trusted network and share the room address privately.

## Where data lives

Keep the launcher in its project directory. When `overrides/` is present the application uses portable storage.

| Location | Contents |
| --- | --- |
| `ALBW.exe` | Locally built launcher |
| `overrides/` | Tracked C hooks needed at game recompilation time |
| `user/` | First player's settings, save data and local icon |
| `players/2/`, `players/3/` | Separate data for simultaneous local players |
| `states/` | Local save states |
| `mods/` | Optional local texture packs |
| `target/` | Rust build products and temporary playtest data |

Before updating, close every instance and back up your player folders and states outside the checkout. Prefer an in-game save for moving between builds. Save states can depend on the exact build.

## Updating a source checkout

From a Git checkout, close the game and run the following in PowerShell.

```powershell
git pull --ff-only
.\run-albw.cmd
```

With a source ZIP, extract into a fresh folder. Keep the old copy until your saves are working in the new one. Recompile again from **Library** when hooks change or the menu marks the game out of date. Every player should run the same revision.

## Troubleshooting

| Symptom | First check |
| --- | --- |
| Windows cannot find Cargo | Reopen PowerShell after installing Rust. Run `rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal` in the project folder. |
| Build fails with a linker error | Run `rustc -vV` and check for the Windows GNU host. Install x64 MinGW-w64 GCC if needed. |
| Library is empty | Select the directory containing the extracted game file. Check its extension, region and decryption status. |
| The caption still says Interpreter | Check that recompilation finished, enable native execution and try **Library → Recompile again**. |
| Room is missing | Use **Join by address** with the host's address and port. Check that the host opened the room and both PCs are on the same LAN. |
| Joined, but nobody is visible | Check the region, client revision, native mode and current area on both machines. Inspect **F3** for connected peers. |
| Incompatible room | Update everyone to the same build. v0.3.x uses LAN version 5 and co-op protocol 20. |
| F5 or F8 is unavailable | The host saves at a weathervane during co-op. Quicksaves are available in solo play. |
| Internet module is unavailable | The standard Windows package supports solo and LAN. Internet play is in private testing. |
| Players drift apart after a transition | Regroup outside the area and re-enter together. If needed, rejoin the host’s last saved adventure. |
| Window opens with graphics problems | Update the GPU driver. For a diagnostic run try `.\ALBW.exe --renderer gl --rasterizer software`. |

If a problem persists, [open an issue](https://github.com/Benjifilly/ALBW/issues/new/choose) with the revision, symptoms and minimal reproduction steps. Omit personal paths, IP addresses, saves and game data.
