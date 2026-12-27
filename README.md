<div align="center">
<img src="assets/logo.webp" width="112" alt="Tenka logo">

# Tenka

</div>

---

> [!NOTE]
> Tenka is under active development. Behavior may change, bugs may occur, and saved settings may become outdated. Use **Reset** in the **Secret menu** to restore window and toolbar defaults.

---

Tenka is a Linux desktop image converter for JPEG XL and WebP. It uses an egui interface on Wayland and X11 and a separate Rust library to choose compression settings based on file size and visual similarity.

<table align="center"><tr><td align="center"><img src="assets/screenshot-dark.webp" alt="Dark Theme"><br>Dark Theme</td><td align="center"><img src="assets/screenshot-light.webp" alt="Light Theme"><br>Light Theme</td></tr></table>

---

## Features

- Local batch conversion of still 8-bit JPEG, PNG, and WebP images up to 36 megapixels. JPEG-to-JPEG XL conversion supports up to 80 megapixels. Each side is limited to 16,383 pixels and each input to 128 MiB. Multi-picture JPEG (MPO/MPF) and incomplete JPEG streams are rejected.
- Best, Balance, and Cheap compression modes. Conversion preserves image dimensions.
- Folder imports preserve the folder name and relative directory structure in the output directory.
- Full-resolution comparison with linked zoom and pan for JPEG, PNG, WebP, and JPEG XL images up to 36 megapixels.
- Image details for both source files and results, including a preview, file properties, format mismatch warnings, and available EXIF metadata.
- English and Russian interface with system, light, and dark themes.

---

<details>
<summary><h2>Controls &amp; Shortcuts</h2></summary>

| Input | Action |
| --- | --- |
| Drop files or folders, or select **+** | Add source images to the conversion queue. A folder import includes supported images in its subfolders. |
| Format selector in the header | Choose JPEG XL or WebP. |
| Mode selector in the header | **Best** prioritizes similarity. **Balance** weighs similarity and proportional size savings. **Cheap** picks the smallest result that passes the perceptual and local detail checks. |
| Select **Output** | Choose the folder for converted images. |
| Select **Convert** | Start conversion. If **Output** is empty, the folder chooser opens in the directory of the first file still in the queue. Conversion starts after you choose a folder. Existing files are kept. |
| Select **Cancel** during conversion | Stop the batch. Select **Convert** to continue with the pending files. Cancellation returns control while any remaining native codec work finishes without writing files. |
| Finish a conversion queue | See file counts, size savings, and time spent converting. Open the error panel or the common destination folder when available. |
| Select **Retry failed** when the queue has finished | Retry only failed files after correcting the cause. |
| Select **Clear** | Remove all entries from the conversion queue and reset the output folder. |
| Select the red **!** in the footer | View conversion errors. Select an error to jump to its queue row, or select the share icon to copy all errors. |
| Select the red cross on a row | Remove that entry from the conversion queue. |
| Select the split circle on a completed row | Compare the original on the left with the converted image on the right. |
| Drag the divider between **File** and **Output** | Resize both columns. Tenka remembers the divider position after restart. |
| Select a folder icon in **File** or **Output** | Open the containing folder with the original or converted file selected. The **Output** size context menu also reveals the converted file. |
| Select the information icon in **File** or **Output** | View the preview and file properties. Expand **EXIF data** to inspect the tags. |
| Double-click an image preview in its details | Open the file in the default image viewer. |
| Select **Tools → Compare** | Drop files into the comparison window or select **+**. Press **Mode** to switch between a shared split view and separate side-by-side images. The window limits loaded textures to 512 MiB. Use **Clear** to release them. Scroll to zoom at the pointer and drag with the left mouse button to pan together. |
| Drag a border between images | Resize the comparison panes in either mode. Tenka remembers the proportions for each image count. |
| Select the globe | Cycle through System, English, and Russian. |
| Select the T-shirt | Cycle through system appearance, light, and dark. The shirt shows an **A** in system mode. |
| Select the information icon in the header | Open About to see the installed version, project links, and components. In Tenka, **Check for updates** looks for a newer stable release. In Tenka dev, **Dev builds** opens GitHub Releases. Viewing drafts requires repository write access. |

On Wayland, use **+** to import images and folders.

Tenka looks for results smaller than the source and caps the output at the format's lossless size. If no smaller JPEG XL passes the selected mode's quality checks, Tenka saves the smallest acceptable candidate and flags any size increase. WebP conversion skips files without a smaller result. Above 36 megapixels, Best uses reversible JPEG-to-JPEG XL transcoding. Balance and Cheap also test lossy candidates.

EXIF and XMP travel with converted images, including location data when present. Pixel conversions apply EXIF orientation once and normalize the orientation tag. Separate IPTC data requires reversible JPEG storage. If it cannot be preserved, conversion stops for that file. Color profiles and PNG gamma are applied during pixel conversion to sRGB.

The footer estimates the time remaining from the latest ten completed files, using input bytes and pixel counts when available.

</details>

---

## Installation & Usage

### Architecture & Format Support

| Format | x86_64 | arm64 |
| --- | --- | --- |
| AppImage | ✅ | ❌ |
| Flatpak | ✅ | ❌ |

| Format | Native Wayland | Native X11 |
| --- | --- | --- |
| AppImage | ✅ | ✅ |
| Flatpak | ✅ | ✅ |

### Release Scheme

Manual releases increment the major version for breaking changes, the minor version for new features, or the patch version for fixes alone. On Fridays at 17:00 UTC, eligible dependency and security fixes can trigger an automatic patch release. See the [latest stable release](https://github.com/yrmuq/tenka/releases/latest) or [all releases](https://github.com/yrmuq/tenka/releases).

**Tenka dev** uses the latest stable version plus a build number such as `0.8.1-dev.1`. Its x86_64 AppImage and optional Flatpak install alongside Tenka with separate launchers and settings. Replace the test package to update it. Both applications can access the same image files.

### AppImage

Download the x86_64 `.AppImage` from the [latest stable release](https://github.com/yrmuq/tenka/releases/latest) or [all releases](https://github.com/yrmuq/tenka/releases). AppImages built on Ubuntu 26.04 require `glibc` 2.43 or later. Tenka uses a native Wayland or X11 session and the Linux desktop portal for file dialogs.

[Gear Lever](https://flathub.org/apps/it.mijorus.gearlever) can install the AppImage and apply compatible stable updates. Import only the `.AppImage`. Its embedded update information links to the stable `.zsync` data.

### Flatpak

Open [`Tenka.flatpakref`](https://github.com/yrmuq/tenka/releases/latest/download/Tenka.flatpakref) from [GitHub Releases](https://github.com/yrmuq/tenka/releases/latest) to install from the signed Tenka repository on GitHub Pages. The runtime comes from Flathub. Use `flatpak update` or a software manager such as [Warehouse](https://flathub.org/apps/io.github.flattool.Warehouse) to manage updates.

`Tenka-x86_64.flatpak` is a standalone bundle for local installation with `flatpak install --bundle Tenka-x86_64.flatpak`. Install the required runtime from Flathub first if it is missing. Use `Tenka.flatpakref` to subscribe to updates.

### Command-line conversion

```sh
./Tenka-x86_64.AppImage convert ./Photos --output ./Converted --format jxl --mode balance > report.json 2> progress.jsonl
```

Pass a file or a folder. A folder is scanned recursively for JPEG, PNG, and WebP. Its relative paths are preserved, so `Photos/2024/image.png` becomes `Converted/2024/image.jxl`. The defaults are `--format jxl --mode best`. Use `--delete-source` to delete each original after its output is saved and its contents have been rechecked. Skipped and failed conversions keep the source. Keep a backup for archival use. Output formats do not preserve arbitrary application-specific chunks or all source properties.

Standard output contains one JSON report with counts, input and output sizes for saved images, and each file's result or error. Standard error carries newline-delimited JSON progress events. Exit codes are `0` for completion, `1` when any operation failed, `2` for invalid arguments, and `130` for cancellation. Ctrl+C returns the results already recorded. See the [error registry](docs/errors.md) for diagnostic IDs.

If the scan is interrupted, `scan_complete` is false, `discovered` is the partial count, and `total` and `remaining` are null. Paths containing non-UTF-8 bytes include a companion `*_hex` field with their original bytes. A failed progress write sets `progress_error` and makes the command fail. File sizes in the JSON report are bytes. The GUI uses KiB and MiB.

Rust integrations can call [`tenka_core::files::convert_folder`](crates/tenka-core/src/files/folders.rs) with a progress callback or [`convert_file`](crates/tenka-core/src/files.rs) for a single image.

---

## License & Attribution

Tenka is distributed under the [GNU General Public License, version 3](LICENSE). See the [third-party notices](docs/notices.md) included in the packages.

| Component | Upstream | License | Integration Details |
| --- | --- | --- | --- |
| egui / eframe | [emilk/egui](https://github.com/emilk/egui) | `MIT OR Apache-2.0` | Desktop interface. |
| Smithay Clipboard | [Smithay/smithay-clipboard](https://github.com/Smithay/smithay-clipboard) | `MIT` | Wayland clipboard. |
| jpegxl-rs | [inflation/jpegxl-rs](https://github.com/inflation/jpegxl-rs) | `GPL-3.0-or-later` | Rust bindings for JPEG XL. |
| libjxl | [libjxl/libjxl](https://github.com/libjxl/libjxl) | `BSD-3-Clause` | JPEG XL codec. |
| libwebp | [webmproject/libwebp](https://github.com/webmproject/libwebp) | `BSD-3-Clause` | WebP encoder for conversion and comparison. |
| kamadak-exif | [kamadak/exif-rs](https://github.com/kamadak/exif-rs) | `BSD-2-Clause` | EXIF metadata parsing. |
| SSIMULACRA2 | [rust-av/ssimulacra2](https://github.com/rust-av/ssimulacra2) | `BSD-2-Clause` | Perceptual quality metric. |
| ureq | [algesten/ureq](https://github.com/algesten/ureq) | `MIT OR Apache-2.0` | HTTPS checks for updates. |
