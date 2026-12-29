//! Convert files into a caller-selected directory using the desktop conversion policy.

mod folders;

pub use folders::{
    FolderError, FolderProgress, FolderReport, FolderScan, IMAGE_EXTENSIONS, ImageResult,
    ScanError, SubfolderError, convert_folder, create_output_subfolder, scan_folder,
};

use std::{
    ffi::OsString,
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use tempfile::NamedTempFile;
use thiserror::Error;

use crate::{
    MAX_INPUT_BYTES, OptimizationMode, Options, OutputFormat, Setting, check_cancelled,
    prepare_image,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourcePolicy {
    #[default]
    Keep,
    DeleteAfterSave,
}

#[derive(Debug)]
pub struct FileConversion {
    pub source_bytes: u64,
    pub source_dimensions: (u32, u32),
    /// Absent when no output satisfied the conversion policy.
    pub output: Option<SavedImage>,
}

#[derive(Debug)]
pub struct SavedImage {
    pub path: PathBuf,
    pub bytes: u64,
    pub dimensions: (u32, u32),
    pub quality: f64,
    pub setting: Setting,
    pub source_status: SourceStatus,
}

#[derive(Debug)]
pub enum SourceStatus {
    Kept,
    Deleted,
    /// Cancellation was requested after the output was written.
    KeptAfterCancellation,
    /// The output was written and the source could not safely be removed.
    DeletionFailed(RemoveError),
}

#[derive(Debug, Error)]
pub enum FileError {
    #[error("Could not read source image")]
    Read(#[source] io::Error),
    #[error(transparent)]
    Conversion(#[from] crate::Error),
    #[error("Could not create output directory")]
    Destination(#[source] io::Error),
    #[error(transparent)]
    Save(#[from] SaveError),
}

#[derive(Debug, Error)]
pub enum SaveError {
    #[error("Source path has no file stem")]
    MissingFileStem,
    #[error("Could not create temporary output")]
    Create(#[source] io::Error),
    #[error("Could not write output")]
    Write(#[source] io::Error),
    #[error("Could not publish output")]
    Publish(#[source] io::Error),
    #[error("No unused output filename found in {0}")]
    NameExhausted(PathBuf),
}

#[derive(Debug, Error)]
pub enum RemoveError {
    #[error("Could not sync the output directory")]
    SyncDirectory(#[source] io::Error),
    #[error("Could not check the source before deleting it")]
    CheckSource(#[source] io::Error),
    #[error("The source changed or is a symbolic link")]
    ChangedSource,
    #[error("Could not restore the changed source. It is preserved at {0}")]
    Restore(PathBuf),
    #[error("Could not delete the source")]
    Delete(#[source] io::Error),
}

/// Convert a single image, creating the output directory if needed.
///
/// Existing files are preserved by choosing a numbered name on collision.
/// With [SourcePolicy::DeleteAfterSave], removal is attempted only after
/// publication. A skipped conversion keeps its source. If the output was
/// saved and removal failed, the result contains both the output and the failure.
/// Callers must coordinate with any other process that renames or writes the source.
///
/// ```no_run
/// use std::{path::Path, sync::atomic::AtomicBool};
/// use tenka_core::{OptimizationMode, Options, OutputFormat};
/// use tenka_core::files::{SourcePolicy, convert_file};
///
/// let result = convert_file(
///     Path::new("photo.jpg"),
///     Path::new("converted"),
///     Options { format: OutputFormat::JpegXl, auto_resize: false },
///     OptimizationMode::Cheap,
///     SourcePolicy::Keep,
///     &AtomicBool::new(false),
/// )?;
/// if let Some(output) = result.output {
///     println!("{}", output.path.display());
/// }
/// # Ok::<(), tenka_core::files::FileError>(())
/// ```
pub fn convert_file(
    source: &Path,
    destination: &Path,
    options: Options,
    mode: OptimizationMode,
    source_policy: SourcePolicy,
    cancelled: &AtomicBool,
) -> Result<FileConversion, FileError> {
    convert_file_to(source, options, mode, source_policy, cancelled, || {
        prepare_root(destination, source_policy).map_err(FileError::Destination)?;
        Ok(destination.to_owned())
    })
}

// Sync the parent of each new directory entry before allowing source deletion.
fn prepare_root(destination: &Path, policy: SourcePolicy) -> io::Result<()> {
    #[cfg(unix)]
    if policy == SourcePolicy::DeleteAfterSave {
        let path = std::path::absolute(destination)?;
        return create_durable(&path, |parent| File::open(parent)?.sync_all());
    }
    fs::create_dir_all(destination)
}

#[cfg(unix)]
fn create_durable(path: &Path, mut sync: impl FnMut(&Path) -> io::Result<()>) -> io::Result<()> {
    let mut missing = Vec::new();
    for dir in path.ancestors() {
        if dir.try_exists()? {
            break;
        }
        missing.push(dir);
    }
    for dir in missing.into_iter().rev() {
        let created = match fs::create_dir(dir) {
            Ok(()) => true,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => false,
            Err(error) => return Err(error),
        };
        if let Some(parent) = dir.parent()
            && let Err(error) = sync(parent)
        {
            // Do not let a retry mistake our uncommitted directory for an existing one.
            if created {
                let _ = fs::remove_dir(dir);
            }
            return Err(error);
        }
    }
    if !path.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    Ok(())
}

fn convert_file_to(
    source: &Path,
    options: Options,
    mode: OptimizationMode,
    source_policy: SourcePolicy,
    cancelled: &AtomicBool,
    prepare_destination: impl FnOnce() -> Result<PathBuf, FileError>,
) -> Result<FileConversion, FileError> {
    check_cancelled(Some(cancelled))?;
    let file = open_image(source).map_err(FileError::Read)?;
    let metadata = file.metadata().map_err(FileError::Read)?;
    if metadata.len() > MAX_INPUT_BYTES {
        return Err(FileError::Conversion(crate::Error::Limits));
    }
    let delete = source_policy == SourcePolicy::DeleteAfterSave;
    let original = delete.then_some(metadata);
    let input = read_bounded(&file).map_err(FileError::Read)?;
    let crate::PreparedImage {
        input,
        dimensions: source_dimensions,
        output,
    } = prepare_image(input, options, mode, cancelled)?;
    check_cancelled(Some(cancelled))?;
    let output = if let Some(output) = output {
        let destination = prepare_destination()?;
        let path = save_bytes(
            source,
            &destination,
            output.setting.format(),
            &output.bytes,
            delete,
            || cancelled.load(Ordering::Relaxed),
        )?
        .ok_or(crate::Error::Cancelled)?;
        let source_status = match original {
            None => SourceStatus::Kept,
            Some(_) if cancelled.load(Ordering::Relaxed) => SourceStatus::KeptAfterCancellation,
            Some(original) => {
                match remove_source(source, &original, &destination, cancelled, &input) {
                    Ok(status) => status,
                    Err(error) => SourceStatus::DeletionFailed(error),
                }
            }
        };
        Some(SavedImage {
            path,
            bytes: output.bytes.len() as u64,
            dimensions: output.dimensions,
            quality: output.quality,
            setting: output.setting,
            source_status,
        })
    } else {
        None
    };
    Ok(FileConversion {
        source_bytes: input.len() as u64,
        source_dimensions,
        output,
    })
}

/// Read a regular image file, limiting the read to one byte beyond the codec's input limit.
pub fn read_image_file(path: &Path) -> io::Result<Vec<u8>> {
    read_bounded(&open_image(path)?)
}

fn open_image(path: &Path) -> io::Result<File> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected a regular file",
        ));
    }
    File::open(path)
}

fn read_bounded(file: &File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_INPUT_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Publish already encoded bytes in an existing directory without overwriting a file.
pub fn save_output_bytes(
    source: &Path,
    folder: &Path,
    format: OutputFormat,
    bytes: &[u8],
) -> Result<PathBuf, SaveError> {
    save_bytes(source, folder, format, bytes, false, || false)
        .map(|path| path.expect("unconditional save"))
}

/// Returns None if interrupted before the output received its final name.
pub fn save_output_bytes_cancellable(
    source: &Path,
    folder: &Path,
    format: OutputFormat,
    bytes: &[u8],
    cancelled: &AtomicBool,
) -> Result<Option<PathBuf>, SaveError> {
    save_bytes(source, folder, format, bytes, false, || {
        cancelled.load(Ordering::Relaxed)
    })
}

fn save_bytes(
    source: &Path,
    folder: &Path,
    format: OutputFormat,
    bytes: &[u8],
    sync: bool,
    cancelled: impl Fn() -> bool,
) -> Result<Option<PathBuf>, SaveError> {
    let stem = source.file_stem().ok_or(SaveError::MissingFileStem)?;
    let mut temp = NamedTempFile::new_in(folder).map_err(SaveError::Create)?;
    for chunk in bytes.chunks(1024 * 1024) {
        if cancelled() {
            return Ok(None);
        }
        temp.write_all(chunk).map_err(SaveError::Write)?;
    }
    if sync {
        temp.as_file().sync_all().map_err(SaveError::Write)?;
    }
    for index in 0..1000 {
        let mut name = OsString::from(stem);
        if index > 0 {
            name.push(format!("-{index}"));
        }
        name.push(".");
        name.push(format.extension());
        #[cfg(unix)]
        if name.len() > 255 {
            use std::os::unix::ffi::{OsStrExt, OsStringExt};
            let mut end = 255 - (name.len() - stem.len());
            if let Some(text) = stem.to_str() {
                end = text.floor_char_boundary(end);
            }
            let mut short = stem.as_bytes()[..end].to_vec();
            short.extend_from_slice(&name.as_bytes()[stem.len()..]);
            name = OsString::from_vec(short);
        }
        let path = folder.join(name);
        if cancelled() {
            return Ok(None);
        }
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(Some(path)),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => temp = error.file,
            Err(error) => return Err(SaveError::Publish(error.error)),
        }
    }
    Err(SaveError::NameExhausted(folder.to_owned()))
}

fn remove_source(
    path: &Path,
    original: &Metadata,
    folder: &Path,
    cancelled: &AtomicBool,
    input: &[u8],
) -> Result<SourceStatus, RemoveError> {
    #[cfg(unix)]
    File::open(folder)
        .and_then(|directory| directory.sync_all())
        .map_err(RemoveError::SyncDirectory)?;
    #[cfg(not(unix))]
    let _ = folder;

    let current = fs::symlink_metadata(path).map_err(RemoveError::CheckSource)?;
    if !current.is_file()
        || !source_matches(original, &current).map_err(RemoveError::CheckSource)?
    {
        return Err(RemoveError::ChangedSource);
    }
    if cancelled.load(Ordering::Relaxed) {
        return Ok(SourceStatus::KeptAfterCancellation);
    }
    // Claim the directory entry first. Never unlink the public path after checking it.
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let private = builder
        .prefix(".tenka-")
        .tempdir_in(parent)
        .map_err(RemoveError::Delete)?
        .keep();
    let claimed = private.join("original");
    if let Err(error) = fs::rename(path, &claimed) {
        let _ = fs::remove_dir(private);
        return Err(RemoveError::Delete(error));
    }
    let result = (|| {
        let moved = fs::symlink_metadata(&claimed).map_err(RemoveError::CheckSource)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if moved.dev() != original.dev() || moved.ino() != original.ino() {
                return Err(RemoveError::ChangedSource);
            }
        }
        if !moved.is_file()
            || moved.len() != original.len()
            || moved.modified().map_err(RemoveError::CheckSource)?
                != original.modified().map_err(RemoveError::CheckSource)?
        {
            return Err(RemoveError::ChangedSource);
        }
        let mut file = File::open(&claimed).map_err(RemoveError::CheckSource)?;
        let mut buffer = [0; 65536];
        for chunk in input.chunks(buffer.len()) {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(SourceStatus::KeptAfterCancellation);
            }
            file.read_exact(&mut buffer[..chunk.len()])
                .map_err(RemoveError::CheckSource)?;
            if &buffer[..chunk.len()] != chunk {
                return Err(RemoveError::ChangedSource);
            }
        }
        if !source_matches(&moved, &file.metadata().map_err(RemoveError::CheckSource)?)
            .map_err(RemoveError::CheckSource)?
        {
            return Err(RemoveError::ChangedSource);
        }
        if cancelled.load(Ordering::Relaxed) {
            return Ok(SourceStatus::KeptAfterCancellation);
        }
        fs::remove_file(&claimed).map_err(RemoveError::Delete)?;
        Ok(SourceStatus::Deleted)
    })();
    if !matches!(result, Ok(SourceStatus::Deleted))
        && (fs::hard_link(&claimed, path).is_err() || fs::remove_file(&claimed).is_err())
    {
        return Err(RemoveError::Restore(claimed));
    }
    let _ = fs::remove_dir(private);
    result
}

fn source_matches(original: &Metadata, current: &Metadata) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (
            original.dev(),
            original.ino(),
            original.ctime(),
            original.ctime_nsec(),
        ) != (
            current.dev(),
            current.ino(),
            current.ctime(),
            current.ctime_nsec(),
        ) {
            return Ok(false);
        }
    }
    Ok(original.len() == current.len() && original.modified()? == current.modified()?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn cancellation_after_writing_discards_unpublished_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        let result = save_bytes(
            Path::new("source.png"),
            path,
            OutputFormat::Webp,
            b"data",
            true,
            || {
                // Cancel once the temporary file contains the entire payload.
                fs::read_dir(path)
                    .unwrap()
                    .any(|entry| entry.unwrap().metadata().unwrap().len() == 4)
            },
        )
        .unwrap();
        assert!(result.is_none());
        assert_eq!(fs::read_dir(path).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn new_directory_entries_sync_up_to_the_existing_parent() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let mut synced = Vec::new();
        create_durable(&root.join("a/b/c"), |dir| {
            synced.push(dir.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(synced, [root.to_owned(), root.join("a"), root.join("a/b")]);
        assert!(
            create_durable(&root.join("new"), |_| Err(io::Error::other("sync failed"))).is_err()
        );
    }

    use super::*;

    #[test]
    fn converts_to_the_requested_folder_and_only_deletes_when_requested() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("photo.png");
        image::RgbImage::from_pixel(32, 32, image::Rgb([12, 34, 56]))
            .save(&source)
            .unwrap();
        let destination = temp.path().join("converted");
        let cancelled = AtomicBool::new(false);
        let convert = |policy| {
            convert_file(
                &source,
                &destination,
                Options::default(),
                OptimizationMode::Best,
                policy,
                &cancelled,
            )
            .unwrap()
        };

        let input = fs::read(&source).unwrap();
        let kept = convert(SourcePolicy::Keep);
        assert_eq!(kept.source_bytes, input.len() as u64);
        assert_eq!(kept.source_dimensions, (32, 32));
        let kept = kept.output.unwrap();
        assert_eq!(kept.path, destination.join("photo.jxl"));
        assert!(matches!(kept.source_status, SourceStatus::Kept));
        assert_eq!(fs::read(&source).unwrap(), input);
        let first = fs::read(&kept.path).unwrap();

        let deleted = convert(SourcePolicy::DeleteAfterSave).output.unwrap();
        assert_eq!(deleted.path, destination.join("photo-1.jxl"));
        assert!(matches!(deleted.source_status, SourceStatus::Deleted));
        assert!(!source.exists());
        assert_eq!(fs::read(&kept.path).unwrap(), first);
        let saved = fs::read(&deleted.path).unwrap();
        assert_eq!(saved.len() as u64, deleted.bytes);
        assert_eq!(
            crate::decode_for_comparison(&saved).unwrap().dimensions(),
            (32, 32)
        );
    }

    #[test]
    fn failures_cancellation_and_skipped_outputs_keep_the_source() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("photo.webp");
        let image = image::RgbaImage::from_pixel(1, 1, image::Rgba([12, 34, 56, 255]));
        let input = Setting::WebpLossless.encode(&image, &None).unwrap();
        fs::write(&source, &input).unwrap();
        let destination = temp.path().join("converted");
        let convert = |destination: &Path, format, cancelled| {
            convert_file(
                &source,
                destination,
                Options {
                    format,
                    auto_resize: false,
                },
                OptimizationMode::Best,
                SourcePolicy::DeleteAfterSave,
                &AtomicBool::new(cancelled),
            )
        };

        let skipped = convert(&destination, OutputFormat::Webp, false).unwrap();
        assert!(skipped.output.is_none());
        assert!(!destination.exists());
        assert!(matches!(
            convert(&destination, OutputFormat::JpegXl, true),
            Err(FileError::Conversion(crate::Error::Cancelled))
        ));
        assert!(!destination.exists());
        assert!(matches!(
            convert(&source, OutputFormat::JpegXl, false),
            Err(FileError::Destination(_))
        ));
        assert_eq!(fs::read(source).unwrap(), input);
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_deletion_still_returns_the_saved_output() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("original.png");
        let source = temp.path().join("photo.png");
        image::RgbImage::from_pixel(2, 2, image::Rgb([12, 34, 56]))
            .save(&original)
            .unwrap();
        std::os::unix::fs::symlink(&original, &source).unwrap();
        let output = convert_file(
            &source,
            temp.path(),
            Options::default(),
            OptimizationMode::Best,
            SourcePolicy::DeleteAfterSave,
            &AtomicBool::new(false),
        )
        .unwrap()
        .output
        .unwrap();

        assert!(output.path.is_file());
        assert!(matches!(
            output.source_status,
            SourceStatus::DeletionFailed(RemoveError::ChangedSource)
        ));
        assert!(source.is_symlink());
        assert!(original.is_file());
    }

    #[test]
    fn incomplete_or_multi_picture_jpegs_never_delete_the_source() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("photo.jpg");
        image::RgbImage::new(128, 96).save(&source).unwrap();
        let original = fs::read(&source).unwrap();
        let mut mpo = original.clone();
        mpo.splice(2..2, b"\xff\xe2\x00\x06MPF\0".iter().copied());
        for data in [
            original[..original.len() - 100].to_vec(),
            [&original[..original.len() - 100], b"\xff\xd9"].concat(),
            mpo,
            original.repeat(2),
        ] {
            fs::write(&source, &data).unwrap();
            for format in OutputFormat::ALL {
                let result = convert_file(
                    &source,
                    folder.path(),
                    Options {
                        format,
                        auto_resize: false,
                    },
                    OptimizationMode::Best,
                    SourcePolicy::DeleteAfterSave,
                    &AtomicBool::new(false),
                );
                assert!(matches!(
                    result,
                    Err(FileError::Conversion(
                        crate::Error::InvalidJpeg | crate::Error::MultiPicture
                    ))
                ));
                assert_eq!(fs::read(&source).unwrap(), data);
            }
        }
    }

    #[test]
    fn changed_input_is_restored_and_long_names_remain_distinct() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("source.jpg");
        fs::write(&path, b"new").unwrap();
        let status = remove_source(
            &path,
            &fs::metadata(&path).unwrap(),
            folder.path(),
            &AtomicBool::new(false),
            b"old",
        );
        assert!(matches!(status, Err(RemoveError::ChangedSource)));
        assert_eq!(fs::read(path).unwrap(), b"new");
        let name = PathBuf::from(format!("{}a.png", "Я".repeat(125)));
        let save = || save_output_bytes(&name, folder.path(), OutputFormat::Webp, b"data").unwrap();
        let first = save();
        let second = save();
        assert_ne!(first, second);
        assert!(second.to_str().is_some());
    }
}
