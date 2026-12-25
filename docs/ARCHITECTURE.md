# How ALBW works

[Home](../README.md) · [Contributing](../CONTRIBUTING.md)

ALBW contains a desktop runtime, a static recompiler and a set of hooks for the EUR game. The Rust client can be built and tested independently of the player’s game. Game-specific native code is generated on each player’s machine.

```mermaid
flowchart LR
    A["Local EUR game"] --> B["3dsrecomp"]
    C["C hooks in overrides/"] --> B
    B --> D["Local native library"]
    D --> E["ALBW runtime"]
    E <--> F["Room"]
    F <--> G["Other clients"]
```

## From the library to a session

1. The [library](../crates/zakuro/src/library.rs) scans the selected directory. The [recompile worker](../crates/zakuro/src/recompile.rs) selects the hook directory for the supported title.
2. [3dsrecomp](../crates/recomp3ds/src/) translates game functions into C. A local C compiler builds the native library. The [ABI](../crates/recomp3ds/docs/interface.md) describes the runtime interface.
3. The [desktop runtime](../crates/zakuro/src/lib.rs) runs the game and processes input, graphics, audio and menus. The [room transport](../crates/zakuro-core/src/room.rs) connects players.
4. The [co-op layer](../crates/zakuro/src/albw_coop.rs) sends player state and assigns remote companions to the two available slots. It smooths remote movement and writes data for the [model hooks](../overrides/albw_coop.c). The Rust and C sides must agree on [memory layout](../overrides/albw_eur.h).

## Source map

| Area | Start here |
| --- | --- |
| Menus and presentation | [Menus](../crates/zakuro/src/menus.rs), [theme](../crates/zakuro/src/theme.rs), [wardrobe](../crates/zakuro/src/theme/inventory.rs) |
| Outfits, companion names and map | [Dyes](../crates/zakuro/src/albw_dye.rs), [camera](../crates/zakuro/src/albw_cam.rs), [map](../crates/zakuro/src/albw_map.rs) |
| Player state and progression | [Lives](../crates/zakuro/src/albw_life.rs), [progression](../crates/zakuro/src/albw_prog.rs), [world](../crates/zakuro/src/albw_world.rs) |
| Adventures and saves | [Host and guest lifecycle](../crates/zakuro/src/albw_adventure.rs), [save redirection](../crates/zakuro-core/src/services/fs.rs), [state scope](../crates/zakuro-core/src/state/mod.rs) |
| Shared resources | [Wallet](../crates/zakuro/src/albw_wallet.rs), [Ravio](../crates/zakuro/src/albw_ravio.rs), [keys and donations](../crates/zakuro/src/albw_resources.rs) |
| Networking | [LAN](../crates/zakuro-core/src/room.rs), [optional Internet session](../crates/zakuro-core/src/room/online/session.rs) |
| Runtime | [CPU](../crates/zakuro-cpu/), [GPU](../crates/zakuro-gpu/), [services](../crates/zakuro-core/), [filesystem](../crates/zakuro-fs/) |
| Native hooks | [EUR entry points](../overrides/albw_hooks.c), [override format](../crates/recomp3ds/docs/overrides.md) |
| Test automation | [Playtest server](../crates/zakuro/src/playtest.rs), [Python client](../scripts/playtest.py) |

## Compatibility

The Cargo executable target is still named `zakuro`. The Windows launcher copies it to `ALBW.exe`. Some runtime identifiers, environment variables and saved settings retain the historical `FRESC` prefix. Treat these as compatibility-sensitive. Changing packet IDs, hook offsets or the save format requires testing both peers and existing saves.

The recompilation sources are checked in directly, so cloning requires no submodule setup. See [NOTICE](../NOTICE.md) for the upstream revisions.
