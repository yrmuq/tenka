## Protected Areas

- Keep image decoding, automatic parameter selection, and quality measurements in the GUI-independent Rust library so other native apps and container jobs can reuse the same conversion behavior.

## Required Behavior

- Default to the development identity even for local release-mode builds. Only stable packaging may enable the stable channel, so test runs cannot alter installed settings.
- Keep the literal lowercase suffix ` dev` even with uppercase titles. The two launchers must remain distinguishable.
- Keep comparison captions aligned with resized columns. Vertical image proportions do not change caption heights, so file names remain legible.
- Keep the user's chosen output format throughout automatic conversion.
- Keep input dimensions in the desktop conversion window while automatic resolution reduction is hidden.
- Keep original files in the desktop app and delete them through the file conversion API only when explicitly requested and after successfully saving the output.
- Reject incomplete and multi-picture JPEG inputs before conversion so automatic source deletion cannot discard unseen frames or conceal decoding damage.
- Include EXIF and XMP in candidate sizes and normalize orientation after applying it to the pixels to prevent a second rotation.
- Keep existing output files intact to avoid overwriting earlier conversions.
- Limit saved outputs to the selected format's full-resolution lossless size.
- Use reversible transcoding alone for large JPEG-to-JPEG XL jobs in Best mode, and keep it as the lossless fallback when Balance or Cheap tests lossy encodes.
- If desktop conversion finds no smaller JPEG XL, save the smallest tested JPEG XL that meets the selected mode's quality checks and flag any size increase.
- Require each saved WebP to be strictly smaller than its source.
- In Best mode, choose the highest similarity among smaller outputs, breaking ties in favor of the smaller file.
- Judge compression and resizing against the same original at a common scale so that the search accounts for detail lost during resizing.
- Keep the comparison window's zoom and pan tied to the same relative image coordinates at every rendered resolution.
- In Split mode, draw every image into one shared frame and clip each image to its assigned region.
- Lock main window resizing by default so the Secret menu unlock toggle matches its label.

## Compatibility Workarounds

- Apply resize constraints after creation until Winit applies startup size hints to its fallback Wayland decorations. Winit 0.30 creates them too late.
- Keep the packaged desktop ID and Wayland window IDs identical so the compositor can look up the icon while Winit lacks support for setting a native Wayland window icon.
- Remove only the current channel’s Wayland AppImage shadow launcher when an installed launcher is present or when running outside AppImage. A stale entry can hide the installed launcher.
- Keep `--window` accepted as a main-window launch flag while shared desktop checks invoke the binary with it.
- Keep `shared-ci` excluded from the Flatpak source manifest so shared workflow checkouts are not copied into Flatpak builds.

## External Compatibility Constraints

- Preserve the stable Flatpak signing key, application ID and Pages remote (`https://yrmuq.github.io/tenka/`) so installed copies can update in place. Keep the development ID independent and persistent so replacing a test bundle preserves only its own settings.
