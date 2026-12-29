# Third-party notices

Tenka is distributed under [GPL-3.0-only](../LICENSE). The [component attribution table](../README.md#license--attribution) lists its main third-party components and links to their upstream projects.

The AppImage includes upstream notices in `usr/share/doc/tenka/THIRD_PARTY_NOTICES` and includes the system copyright files for its bundled keyboard libraries in the same directory. The Flatpak includes upstream notices in `/app/share/doc/tenka/THIRD_PARTY_NOTICES`. The package builds collect these notices from the exact dependency versions in `Cargo.lock`.

Both formats include the [Golos Text license](../assets/fonts/OFL.txt) and require the Hack, Ubuntu, Noto Emoji and egui icon font notices. A package entry explicitly indicates when its dependency archive contains no separate notice text.
