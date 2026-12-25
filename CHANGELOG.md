# Changelog

## ALBW 0.3.1

- Tighten portable update checks. Reject duplicate package assets, linked update archives, and duplicate or oversized installer entries. Clean up failed downloads.
- Verify that the public Windows archive contains only approved files. Keep the optional Internet package separate.
- Validate adventure metadata, save locations and incoming progression snapshots more strictly. Keep duplicate LAN player names within the 32-character limit.
- Update serde_json to 1.0.157 and Cranelift to 0.135.12. See the [security policy](SECURITY.md) for private reporting.

The LAN and co-op protocols, game hooks and save formats are unchanged from v0.3.0.

## ALBW 0.3.0

### Shared adventures

- Create, import and resume an adventure as the host. Guests sync before playing and receive new saves in the background. After a session, guests can keep an independent solo copy.
- Share rupees, Ravio tools, Maiamai donations and dungeon keys. Your current health, stamina, outfit and controls stay personal.
- Keep quicksaves separate across solo copies. During co-op the host saves at a weathervane. The client can recover from an interrupted save and prevents two hosts from writing the same adventure.
- Fix a crash when the third player enters an area. Improve high-frame-rate rendering of terrain and vegetation and refresh the frame-rate and speed indicators.

### Compatibility

Update the whole group together. This version uses LAN room version 5 and co-op protocol 20. Back up your user folder, then allow the native hooks to refresh before joining. Source builds can use **Library → Recompile again**. Some story events and cutscenes remain local.

The public Windows ZIP supports solo and LAN play. The optional Internet module remains in private testing.

## ALBW 0.2.5

### Interface languages

- Change menus and co-op notifications in **Settings → General → Interface language**. Choose automatic detection or any of 12 languages. Console language still controls game text.
- Search settings by their translated labels. The launcher now translates library cards, controls, texture packs, Essentials, confirmation dialogs and progress messages.
- Long labels adapt to smaller windows. The interface uses installed system fonts for Japanese, Korean and both Chinese scripts. If characters appear as boxes, install the corresponding Windows language fonts.

### Co-op

- After defeat, the original game button reads **Spectate** in English or **Regarder** in French while another player is available. It returns to **Continue** when nobody can be watched. Other game languages retain the original button label.
- Co-op messages show the player’s name above the hearts and clear during room changes, dialogs and the defeat screen. Revival messages received while loading wait until play resumes.

### Windows update

Close all ALBW windows to finish an automatic update. For a manual installation, extract the full Windows ZIP and keep your own game, saves, settings and mods. Existing v0.2.4 native builds can be reused.
