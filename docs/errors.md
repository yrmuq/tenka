# Error codes

The desktop interface displays the stable error ID. CLI JSON includes the same ID in `error_id` and keeps the existing `code` field for callers that parse it. The ID and accompanying message identify the failure.

| Code | Meaning / Cause | CLI code, if different |
| --- | --- | --- |
| `E48` | Unsupported format |  |
| `E49` | Animation is unsupported |  |
| `E50` | Conversion requires 8-bit channels after expanding low-bit-depth PNG samples. |  |
| `E51` | Image exceeds input limits |  |
| `E52` | Color profile conversion failed |  |
| `E53` | Invalid conversion settings |  |
| `E54` | Could not decode the image |  |
| `E55` | Could not encode JPEG XL |  |
| `E56` | Could not decode JPEG XL |  |
| `E57` | Could not encode WebP |  |
| `E58` | SSIMULACRA2 could not compare the image samples |  |
| `E59` | Could not read the file | `read_source` |
| `E60` | Could not save the completed output file | `publish_output` |
| `E61` | Worker stopped |  |
| `E71` | Could not open the folder |  |
| `E77` | Could not initialize the WebP encoder configuration |  |
| `E78` | Could not decode the encoded WebP candidate |  |
| `E79` | The JPEG XL decoder returned an invalid pixel buffer |  |
| `E80` | The quality metric received an invalid RGB sample |  |
| `E81` | The decoded candidate dimensions differ from the encoded dimensions |  |
| `E86` | Quality must be between 1% and 100% |  |
| `E95` | Could not determine the source file name | `missing_file_stem` |
| `E96` | Could not create a temporary output file | `create_temp_output` |
| `E97` | Could not write the temporary output file | `write_output` |
| `E98` | No unused output name is available | `output_names_exhausted` |
| `E101` | Could not launch the comparison process |  |
| `E102` | The comparison window closed unexpectedly |  |
| `E103` | Could not check the comparison process |  |
| `E131` | Conversion cancelled |  |
| `E132` | Reversible JPEG to JPEG XL transcoding failed |  |
| `E133` | Could not show the file in its folder |  |
| `E145` | Could not read the source folder | `open_source_folder` |
| `E146` | Invalid relative output path | `invalid_relative_path` |
| `E147` | Could not create a destination subfolder | `create_output_subfolder` |
| `E148` | Input scanner stopped |  |
| `E159` | GitHub rejected the update check |  |
| `E160` | Could not connect to GitHub for updates |  |
| `E161` | GitHub returned invalid release data |  |
| `E175` | This build has an invalid version number |  |
| `E176` | The update checker stopped unexpectedly |  |
| `E196` | Could not load image information |  |
| `E200` | Could not open the image in the default viewer |  |
| `E205` | GitHub returned an invalid release version |  |
| `E206` | GitHub returned a release outside the stable channel |  |
| `E207` | The image comparison loader stopped |  |
| `E209` | Tenka could not initialize its desktop window. | |
| `E220` | The CLI output flag has no directory argument. | `invalid_arguments` |
| `E221` | The CLI format argument is missing or unsupported. | `invalid_arguments` |
| `E222` | The CLI compression mode is missing or unsupported. | `invalid_arguments` |
| `E223` | The CLI received an unknown option. | `invalid_arguments` |
| `E224` | The CLI received more than one source argument or an empty source argument. | `invalid_arguments` |
| `E225` | The CLI source path is missing. | `invalid_arguments` |
| `E226` | The CLI output directory is missing. | `invalid_arguments` |
| `E227` | The CLI could not inspect the source path. | `open_source` |
| `E228` | The CLI source is neither a regular file nor a directory. | `invalid_source` |
| `E229` | The CLI could not resolve or open the output directory. Older versions also reported creation failures under this ID. | `open_output_folder` |
| `E230` | The CLI could not register its cancellation signal handler. | `signal_handler` |
| `E231` | The output directory could not be synchronized before source deletion. | `sync_output_directory` |
| `E232` | The source could not be checked before deletion. | `check_source_before_deletion` |
| `E233` | The source changed after conversion and was kept. | `source_changed` |
| `E234` | The source could not be deleted after saving the output. | `delete_source` |
| `E235` | An entry in the source folder could not be read. | `read_folder_entry` |
| `E236` | The CLI could not write its final JSON report. Earlier outputs and deletions still apply. | `write_report` |
| `E237` | The CLI could not write its JSON progress stream. Jobs with source deletion stop at this point. | `write_progress` |
| `E238` | The original could not be restored after a concurrent change. The message includes its recovery path. | `restore_source` |
| `E239` | Incomplete or corrupt JPEG stream, or unrecognized trailing data. | |
| `E240` | Multi-picture JPEG or MPF container. | |
| `E243` | The comparison window would exceed its 512 MiB texture budget. Clear the window before adding more images. | |
| `E244` | Metadata could not be carried over safely. The original is retained. | |
| `E245` | The codec worker could not start or stopped unexpectedly. | |
| `E250` | The desktop source path does not refer to a regular file. | |
| `E251` | The desktop could not construct a file URL for the selected path. | |
| `E252` | The CLI could not create the destination directory. | `create_output_folder` |
| `E253` | The comparison window could not save its layout. | |
| `E254` | The comparison window could not load its layout. | |
| `E255` | The package is missing a required bundled font notice. | |
| `E256` | The Gear Lever test requires an isolated GitHub-hosted runner. | |
| `E257` | Stable release history could not be verified before an update test. | |
| `E258` | The desktop file or folder chooser failed to open or return a selection. | |

## Deprecated

| Code | Meaning / Cause | Retired reason |
| --- | --- | --- |
| `E201` | A development AppImage contains stable update metadata. | Replaced by shared `yrmuq/.github` AppImage metadata check |
| `E211` | The security PR lacks an advisory that the scan can verify. | Replaced by shared `yrmuq/.github` Trivy/Renovate flow |
| `E212` | The referenced advisory still affects the proposed dependency update. | Replaced by shared `yrmuq/.github` Trivy/Renovate flow |
| `E213` | The security report SHA differs from the scan job's SHA. | Replaced by shared `yrmuq/.github` Trivy/Renovate flow |
| `E214` | The updater checkout differs from the scanned commit. | Replaced by shared `yrmuq/.github` Trivy/Renovate flow |
| `E215` | The report's Git tree differs from the scanned commit's tree. | Replaced by shared `yrmuq/.github` Trivy/Renovate flow |
| `E216` | The main branch advanced after the scan. | Replaced by shared `yrmuq/.github` Trivy/Renovate flow |
| `E217` | The update candidate is missing from the scanned Rust lockfile. | Replaced by shared `yrmuq/.github` Trivy/Renovate flow |
| `E218` | No released fix could be selected under the Cargo manifests. | Replaced by shared `yrmuq/.github` Trivy/Renovate flow |
