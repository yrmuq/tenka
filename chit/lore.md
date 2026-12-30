## Protected Areas

- Keep image decoding, automatic parameter selection, and quality measurements in the GUI-independent Rust library so other native apps and container jobs can reuse the same conversion behavior.

## Required Behavior

- Default to the development identity even for local release-mode builds. Only stable packaging may enable the stable channel, so test runs cannot alter installed settings.
- Keep the literal lowercase suffix ` dev` even with uppercase titles. The two launchers must remain distinguishable.
- Keep comparison captions aligned with resized columns. Vertical image proportions do not change caption heights, so file names remain legible.
- Keep the selected output format throughout conversion so the results remain compatible with the intended viewer.
- Keep earlier outputs available when converting again. The completion dialog reports the current batch, while the sidebar covers the queue.
- Keep input dimensions in the desktop conversion window because users cannot opt out of hidden resizing.
- Keep original files in the desktop app and delete them through the file conversion API only when explicitly requested and after saving the output and synchronizing its newly created directory entries so a crash cannot lose the only copy.
- Reject incomplete and multi-picture JPEG inputs before conversion so automatic source deletion cannot discard unseen frames or conceal decoding damage.
- Read EXIF and XMP throughout the file, including after PNG pixels and between JPEG scans, to avoid silently discarding data.
- Include EXIF and XMP in candidate sizes and normalize orientation after applying it to the pixels to prevent a second rotation.
- Publish only complete, uncancelled results without overwriting earlier conversions. Once published, keep reporting the saved result even if cancellation arrives.
- Limit saved outputs to the selected format's full-resolution lossless size.
- Use reversible transcoding alone for large JPEG-to-JPEG XL jobs in Best mode, and keep it as the lossless fallback when Balance or Cheap tests lossy encodes.
- If desktop conversion finds no smaller JPEG XL, save the smallest tested JPEG XL that meets the selected mode's quality checks and flag any size increase.
- Require each saved WebP to be strictly smaller than its source to avoid spending more space on a lossy copy.
- In Best mode, choose the highest similarity among smaller outputs, breaking ties in favor of the smaller file.
- Judge compression and resizing against the same original at a common scale so that the search accounts for detail lost during resizing.
- Keep the comparison window's zoom and pan tied to the same relative image coordinates at every rendered resolution.
- In Split mode, draw every image into one shared frame and clip each image to its assigned region.
- Place split dividers inside the shared visible image bounds so narrow portraits remain visible even in wide windows.
- Lock main window resizing by default. Allow explicit maximization and restore the saved dimensions and lock so the Secret menu still governs manual resizing.

## Compatibility Workarounds

- Enforce the manual resize lock in Tenka. KWin can reject maximization when the window advertises identical minimum and maximum sizes, even while those limits are being lifted.
- Use window transparency for rounded corners. On X11 without a compositor, clip the window with the Shape extension to avoid black corners. Leave maximized and fullscreen windows rectangular.
- Clear egui’s drag and pressed button state when handing a window move or resize to the window manager. Some managers consume the release, blocking hover feedback and subsequent drags.
- Keep the packaged desktop ID and Wayland window IDs identical so the compositor can look up the icon while Winit lacks support for setting a native Wayland window icon.
- Remove only the current channel’s Wayland AppImage shadow launcher when an installed launcher is present or when running outside AppImage. A stale entry can hide the installed launcher even on X11. Retire this workaround when native window icons work without a launcher.
- Keep `--window` accepted as a main-window launch flag while shared desktop checks invoke the binary with it.
- Keep `shared-ci` excluded from the Flatpak source manifest so shared workflow checkouts are not copied into Flatpak builds.

## External Compatibility Constraints

- Preserve the stable Flatpak application ID and Pages remote (`https://yrmuq.github.io/tenka/`). Version 1.0.1 switches signing keys. Older installations must import the new public key once before updating.
- Keep the development ID independent and persistent so replacing a test bundle preserves only its own settings.
