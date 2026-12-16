# Credits and provenance

ALBW is an independent fan project maintained by [Benjifilly](https://github.com/Benjifilly). The original projects below provide the runtime and static recompilation tools. Please report ALBW-specific issues [here](https://github.com/Benjifilly/ALBW/issues).

| Component | Origin | Included work |
| --- | --- | --- |
| Runtime | [fearkov/zakuro at 7e4e122](https://github.com/fearkov/zakuro/tree/7e4e1223c06710f2e9e009652eed025dc1d1b160) | CPU, graphics, filesystem, services, rooms and desktop client, with local changes |
| Recompiler | [fearkov/3dsrecomp at 6746f50](https://github.com/fearkov/3dsrecomp/tree/6746f50bdce75c058005b2fb5d0404413f4bef9d) | Vendored in [crates/recomp3ds](crates/recomp3ds), with local code generation and build changes |
| Title | [Cinzel](https://github.com/google/fonts/tree/main/ofl/cinzel) | Static ExtraBold instance, distributed under the [SIL Open Font License](crates/zakuro/assets/Cinzel-OFL.txt) |
| Background | [Thomas Cole, *The Departure*, 1837](https://www.nga.gov/artworks/166439-departure) | Public domain painting from the National Gallery of Art, cropped and colour graded |

The [MIT license](LICENSE) retains the upstream copyright notice. The two upstream projects declare MIT in their package manifests. Third-party dependencies and assets retain their respective licenses. See the [artwork credits](crates/zakuro/assets/CREDITS.md) for the UI sources.

The Legend of Zelda and A Link Between Worlds belong to their respective owners. This project is unaffiliated with Nintendo. No ROM, game-derived library, console key, save, game icon or texture pack is supplied.
