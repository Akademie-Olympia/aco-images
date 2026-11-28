# ACO Images (`aco-images`)

View pictures and zoom, or see the whole folder as a gallery; select two to four and lay them side by side. Rotate and crop, save over the original or as a copy, rename, move to the trash, copy, set as wallpaper, slideshow. Decoding runs off the UI thread. The status bar shows image dimensions and zoom and lets you step through the folder.

- **Properties** (Ctrl+I): file, camera (model, lens, exposure, flash), location with altitude (copy the
  coordinates or show them on OpenStreetMap), and the description fields: description, artist, copyright, date
  taken; these can be changed in JPEG, PNG, WebP, TIFF, HEIF/AVIF and JXL files.
- **Privacy**: *Remove location* or *Remove all metadata* before sharing; only the orientation stays so the
  picture stays upright.
- **Saving a rotated or cropped picture keeps its metadata** (orientation reset, stale thumbnail dropped) and
  the permissions of the original.
- **Safe with untrusted files**: metadata is parsed and written by a short-lived helper process
  (`aco-images --exif …`, pure Rust with little_exif), so a malformed file cannot take the viewer down; files are
  changed through a `.part` copy and a rename.
- **Appearance** under Menu → Preferences (Ctrl+,); **languages** English and German (`po/de.po`), more in
  `~/.local/share/aco/locale/<lang>/aco-images.po`.

Native app in Rust with GTK 4 and libadwaita: it follows the ACO theme (profile, light/dark, accent) through
aco-gtk4 without code of its own, starts on demand and keeps nothing in the background. Shared parts (app start,
dialogs, appearance, translations) come from [aco-common](https://github.com/Akademie-Olympia/aco-common).
Part of the [ACO media tools](https://github.com/Akademie-Olympia/aco-media-tools).

```bash
aco-images [FILE…]                 # open files, or start empty
cargo build --release          # needs gtk4 and libadwaita (the normal Arch packages)
```

Package: `aco-arch-dotfiles-images` (`packaging/arch/PKGBUILD`, built from source with cargo following the Arch Rust
package guidelines). [MIT licence](LICENSE).
