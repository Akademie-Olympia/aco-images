# ACO Bilder (`aco-images`)

View pictures and zoom, or see the whole folder as a gallery; select two to four and lay them side by side. Rotate and crop, save over the original or as a copy, rename, move to the trash, copy, set as wallpaper, slideshow. Decoding runs off the UI thread. The status bar shows image dimensions and zoom and lets you step through the folder.

Native app in Rust with GTK 4 and libadwaita: it follows the ACO theme (profile, light/dark, accent) through
aco-gtk4 without code of its own, starts on demand and keeps nothing in the background. Shared parts (app start,
dialogs, the GStreamer player) come from [aco-common](https://github.com/Akademie-Olympia/aco-common).
Part of the [ACO media tools](https://github.com/Akademie-Olympia/aco-media-tools).

```bash
aco-images [FILE…]                 # open files, or start empty
cargo build --release          # needs gtk4 and libadwaita (the normal Arch packages)
```

Package: `aco-arch-dotfiles-images` (`packaging/arch/PKGBUILD`, built from source with cargo following the Arch Rust
package guidelines). [MIT licence](LICENSE).
