<div align="center">
<img src="assets/logo.webp" width="112" alt="Tenka logo">

# Tenka [転化]

</div>

---

> [!NOTE]
> Tenka is under active development. Behavior may change, bugs may occur, and saved settings may become outdated. To restore window and toolbar defaults, open **About**, click the logo five times with less than two seconds between clicks and choose **Reset** in the **Secret menu**.

---

Tenka is a Linux desktop image converter for JPEG XL and WebP. It uses an egui interface on Wayland and X11 and a separate Rust library to choose compression settings based on file size and visual similarity.

<table align="center"><tr><td align="center"><img src="assets/screenshot-dark.webp" alt="Dark Theme"><br>Dark Theme</td><td align="center"><img src="assets/screenshot-light.webp" alt="Light Theme"><br>Light Theme</td></tr></table>

---

## Features

- Local batch conversion of still JPEG, PNG, and WebP images with 8-bit channels up to 36 megapixels. Tenka expands 1-, 2- and 4-bit grayscale PNGs to 8 bits. JPEG-to-JPEG XL conversion supports up to 80 megapixels. Each side is limited to 16,383 pixels and each input to 128 MiB. Multi-picture JPEG (MPO/MPF) and incomplete JPEG streams are rejected.
- Best, Balance, and Cheap compression modes. Conversion preserves image dimensions.
- Desktop folder imports keep the selected folder name and its subfolders. The command line copies the contents of the selected folder.
- Full-resolution comparison with linked zoom and pan for JPEG, PNG, WebP, and JPEG XL images up to 36 megapixels.
- Image details for both source files and results, including a preview, file properties, format mismatch warnings, and available EXIF metadata.
- English and Russian interface with system, light, and dark themes.

---

<details>
<summary><h2>Controls &amp; Shortcuts</h2></summary>

| Input | Action |
| --- | --- |
| Drag the title bar | Move either window. Double-click empty space in the bar to maximize or restore the window. The three buttons on the right minimize, maximize or restore, and close it. |
| Drop files or folders, or select **Add** | Choose **Add files** or **Add folder** to populate the queue. A folder import includes supported images in its subfolders. |
| **Output format** in Settings | Choose JPEG XL or WebP. |
| **Mode** in Settings | **Best** prioritizes similarity. **Balance** weighs similarity and proportional size savings. **Cheap** picks the smallest result that passes the perceptual and local detail checks. |
| Select **Choose folder** or the current folder name | Choose the folder for converted images. Files inside a nested output folder remain visible and are skipped until you choose another destination. |
| Select **Convert** | Start conversion. If **Output** is empty, the folder chooser opens in the directory of the first file still in the queue. Conversion starts after you choose a folder. Existing files are kept. |
| Select **Cancel** during conversion | Stop the batch. Select **Convert** to continue with the pending files. Cancellation discards unpublished files. Results that already have their final names stay in the output folder. |
| Finish a conversion queue | See counts, savings and errors for this batch. The sidebar tracks the whole queue. |
| Select **Convert again** | After changing the format or mode, process completed and skipped files whose settings have changed. Use the row menu to convert one file again. Earlier outputs stay on disk. |
| Select **Retry failed** when the queue has finished | Retry failed files and rescan unreadable folders. Only recovered entries from previously failed paths are added. |
| Select **Clear** | Remove all entries from the conversion queue and reset the output folder. |
| Select the red **!** or the error count above the progress bar | View all queue errors. Select an error to highlight its row, or select the copy icon to copy the displayed list. |
| Select **… → Remove from list** on a row | Remove the entry from the queue without deleting the original or result. |
| Select the split rectangle on a completed row | Compare the original on the left with the converted image on the right. |
| Drag the line between **Original** and **Output**, or the edge of **Settings** | Resize the columns or sidebar. Tenka remembers both positions after restart. |
| Select **…** on a row | View file details or reveal the original or result in its folder. Right-clicking the output size also lets you reveal the result. |
| Select the thumbnail or information icon, or click the output size | Inspect the original or result. Expand **EXIF data** to view its tags. |
| Double-click an image preview in its details | Open the file in the default image viewer. |
| Select **Compare** in the header | Select **Add files** to start and **Add** to bring in more images. Use **×** by a caption to remove one image or **Clear** to release all images. The window limits loaded textures to 512 MiB. |
| **Split** or **Side by side** | Reveal different parts of the images in one frame or view them in separate panes. The captions show the file names, dimensions and sizes. |
| Scroll over an image or use **−** and **+** | Zoom all images together. Scroll to zoom at the pointer. Drag an image to pan. Select the zoom factor to fit and recenter all images. |
| Drag a border between images | Resize the comparison panes in either mode. Tenka remembers the proportions for each image count. |
| Select the globe | Cycle through System, English, and Russian. An **A** inside the globe marks the automatic language setting. |
| Select the monitor, sun or moon | Cycle through system appearance, light and dark. |
| Select the information icon in the header | Open About to see the installed version, project links, and components. In Tenka, **Check for updates** looks for a newer stable release. In Tenka dev, **Dev builds** opens GitHub Releases. Viewing drafts requires repository write access. |

On Wayland, use **Add** to import images and folders.

Tenka looks for results smaller than the source and caps the output at the format's lossless size. If no smaller JPEG XL passes the selected mode's quality checks, Tenka saves the smallest acceptable candidate and flags any size increase. WebP conversion skips files without a smaller result. Above 36 megapixels, Best uses reversible JPEG-to-JPEG XL transcoding. Balance and Cheap also test lossy candidates.

Tenka retains supported EXIF and XMP records, including location data. Pixel conversion applies the stored orientation once and updates the orientation records. Unsupported metadata such as extended XMP or separate IPTC requires reversible JPEG storage. Tenka stops that conversion if it cannot retain those records. Pixel conversion uses embedded color profiles or PNG color and gamma information to convert to sRGB.

The queue shows thumbnails, image dimensions, original and output sizes, and the percentage saved per file. A positive change indicates a larger result. The sidebar tracks overall progress and net savings for files still in the queue. It estimates the time remaining from the latest ten completed files, using input bytes and pixel counts when available.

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

**Upgrading from 1.0.0 or earlier.** Tenka 1.0.1 changes the Flatpak signing key. Existing installations from the `tenka` remote need a one-time public key import. Your settings stay in place. New installations and AppImage users can skip this step.

For a per-user installation, run the following after 1.0.1 is published. For a system installation, replace both occurrences of `--user` with `--system`.

```sh
(
    set -eu
    key=$(mktemp)
    trap 'rm -f "$key"' EXIT
    curl -fsSL https://yrmuq.github.io/tenka/tenka.gpg -o "$key"
    printf '%s  %s\n' '618adfb7418494d2ad8e6dddfdec158aa3350a718267f30b690ddd2546716639' "$key" | sha256sum --check
    flatpak remote-modify --user --gpg-import="$key" tenka
    flatpak update --user io.github.yrmuq.tenka
)
```

### Command-line conversion

```sh
./Tenka-x86_64.AppImage convert ./Photos --output ./Converted --format jxl --mode balance > report.json 2> progress.jsonl
```

Pass a file or a folder. A folder is scanned recursively for JPEG, PNG, and WebP. With the command above, `Photos/2024/image.png` becomes `Converted/2024/image.jxl`. Importing the same folder in the desktop app produces `Converted/Photos/2024/image.jxl`. The defaults are `--format jxl --mode best`.

Keep backups. The quality score measures pixels. It cannot confirm that every source property or application-specific record survived. The desktop app always keeps originals. With `--delete-source`, the CLI deletes each original only after saving the result and rechecking the source. Skipped and failed conversions keep the source.

Standard output contains one JSON report with counts, input and output sizes for saved images, and each file's result or error. Standard error carries newline-delimited JSON progress events. Exit codes are `0` for completion, `1` when any operation failed, `2` for invalid arguments, and `130` for cancellation. Ctrl+C returns the results already recorded. See the [error registry](docs/errors.md) for diagnostic IDs.

If the scan is interrupted, `scan_complete` is false, `discovered` is the partial count, and `total` and `remaining` are null. Paths containing non-UTF-8 bytes include a companion `*_hex` field with their original bytes. A failed progress write sets `progress_error` (`E237`) and stops a job that requested source deletion. If writing the final report fails, Tenka sends an `E236` error event to the progress stream if available. Either error returns exit code `1`. Earlier saves and deletions still apply. Check existing files before retrying to avoid duplicate outputs. File sizes in the JSON report are bytes. The GUI uses KiB and MiB.

Rust integrations can call [`tenka_core::files::convert_folder`](crates/tenka-core/src/files/folders.rs) with a progress callback or [`convert_file`](crates/tenka-core/src/files.rs) for a single image. For in-memory files pass encoded bytes to [`optimize_for_conversion`](crates/tenka-core/src/lib.rs). The methods on a decoded `Source` work with pixels only.

---

## License & Attribution

Tenka is distributed under the [GNU General Public License, version 3](LICENSE). See the [third-party notices](docs/notices.md) included in the packages.

| Component | Upstream | License | Integration Details |
| --- | --- | --- | --- |
| egui / eframe | [emilk/egui](https://github.com/emilk/egui) | `MIT OR Apache-2.0` | Desktop interface. |
| Golos Text | [googlefonts/golos-text](https://github.com/googlefonts/golos-text) | `OFL-1.1` | Interface typeface. |
| Smithay Clipboard | [Smithay/smithay-clipboard](https://github.com/Smithay/smithay-clipboard) | `MIT` | Wayland clipboard. |
| jpegxl-rs | [inflation/jpegxl-rs](https://github.com/inflation/jpegxl-rs) | `GPL-3.0-or-later` | Rust bindings for JPEG XL. |
| libjxl | [libjxl/libjxl](https://github.com/libjxl/libjxl) | `BSD-3-Clause` | JPEG XL codec. |
| libwebp | [webmproject/libwebp](https://github.com/webmproject/libwebp) | `BSD-3-Clause` | WebP encoder for conversion and comparison. |
| roxmltree | [RazrFalcon/roxmltree](https://github.com/RazrFalcon/roxmltree) | `MIT OR Apache-2.0` | XMP orientation parsing. |
| kamadak-exif | [kamadak/exif-rs](https://github.com/kamadak/exif-rs) | `BSD-2-Clause` | EXIF metadata parsing. |
| SSIMULACRA2 | [rust-av/ssimulacra2](https://github.com/rust-av/ssimulacra2) | `BSD-2-Clause` | Perceptual quality metric. |
| ureq | [algesten/ureq](https://github.com/algesten/ureq) | `MIT OR Apache-2.0` | HTTPS checks for updates. |
| AccessKit | [AccessKit/accesskit](https://github.com/AccessKit/accesskit) | `MIT OR Apache-2.0` | Screen reader support. |
| ashpd | [bilelmoussaoui/ashpd](https://github.com/bilelmoussaoui/ashpd) | `MIT` | Linux file and folder dialogs. |
