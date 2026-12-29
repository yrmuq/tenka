use std::{
    error::Error,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

use serde_json::{Value, json};
use tenka_core::{
    Error as CodecError, OptimizationMode, Options, OutputFormat,
    files::{
        FileConversion, FileError, FolderError, FolderProgress, FolderReport, ImageResult,
        RemoveError, SaveError, SourcePolicy, SourceStatus, SubfolderError, convert_file,
        convert_folder,
    },
};

use crate::jobs::codec_error_label;

pub fn print_help() {
    println!(
        "Usage: tenka convert <file-or-folder> --output <directory> [options]\n\
         \n\
         Options:\n\
           --format <jxl|webp>          Output format (default: jxl)\n\
           --mode <best|balance|cheap>  Compression mode (default: best)\n\
           --delete-source              Delete each source after saving its result\n\
           --help                       Show this help\n\
         A final JSON report is written to stdout. Progress is written as JSON lines to stderr."
    );
}

struct Command {
    source: PathBuf,
    output: PathBuf,
    options: Options,
    mode: OptimizationMode,
    source_policy: SourcePolicy,
}

impl Command {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Self>, (u16, String)> {
        let mut source = None;
        let mut output = None;
        let mut options = Options::default();
        let mut mode = OptimizationMode::default();
        let mut source_policy = SourcePolicy::Keep;
        while let Some(argument) = args.next() {
            match argument.to_str() {
                Some("--help" | "-h") => return Ok(None),
                Some("--output") => {
                    output = Some(PathBuf::from(
                        args.next()
                            .filter(|path| !path.is_empty())
                            .filter(|path| !path.to_string_lossy().starts_with('-'))
                            .ok_or_else(|| (220, "Expected a directory after --output".into()))?,
                    ));
                }
                Some("--format") => {
                    options.format = match args.next().as_deref().and_then(|value| value.to_str()) {
                        Some("jxl") => OutputFormat::JpegXl,
                        Some("webp") => OutputFormat::Webp,
                        _ => return Err((221, "Expected jxl or webp after --format".into())),
                    };
                }
                Some("--mode") => {
                    mode = match args.next().as_deref().and_then(|value| value.to_str()) {
                        Some("best") => OptimizationMode::Best,
                        Some("balance") => OptimizationMode::Balance,
                        Some("cheap") => OptimizationMode::Cheap,
                        _ => {
                            return Err((
                                222,
                                "Expected best, balance, or cheap after --mode".into(),
                            ));
                        }
                    };
                }
                Some("--delete-source") => source_policy = SourcePolicy::DeleteAfterSave,
                Some(flag) if flag.starts_with('-') => {
                    return Err((223, format!("Unknown option {flag}")));
                }
                _ if source.is_none() && !argument.is_empty() => {
                    source = Some(PathBuf::from(argument));
                }
                _ => return Err((224, "Expected one source file or folder".into())),
            }
        }
        Ok(Some(Self {
            source: source.ok_or_else(|| (225, "Expected a source file or folder".into()))?,
            output: output.ok_or_else(|| (226, "Expected --output <directory>".into()))?,
            options,
            mode,
            source_policy,
        }))
    }

    fn convert(
        &self,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(FolderProgress<'_>),
    ) -> Result<FolderReport, Value> {
        let metadata = fs::metadata(&self.source).map_err(|error| {
            problem(
                227,
                "open_source",
                format!("Could not inspect the source path: {error}"),
            )
        })?;
        if metadata.is_dir() {
            return convert_folder(
                &self.source,
                &self.output,
                self.options,
                self.mode,
                self.source_policy,
                cancelled,
                progress,
            )
            .map_err(|error| {
                let (id, code) = match error {
                    FolderError::Source(_) => (145, "open_source_folder"),
                    FolderError::Destination(_) => (229, "open_output_folder"),
                };
                problem(id, code, error_message(&error))
            });
        }
        if !metadata.is_file() {
            return Err(problem(
                228,
                "invalid_source",
                "Expected a regular file or directory",
            ));
        }
        let started = Instant::now();
        progress(FolderProgress::Scanned { total: 1 });
        progress(FolderProgress::Converting {
            source: &self.source,
            completed: 0,
            total: 1,
        });
        let result = convert_file(
            &self.source,
            &self.output,
            self.options,
            self.mode,
            self.source_policy,
            cancelled,
        );
        let interrupted = matches!(result, Err(FileError::Conversion(CodecError::Cancelled)));
        let mut images = Vec::new();
        if !interrupted {
            let image = ImageResult {
                source: self.source.clone(),
                result,
            };
            progress(FolderProgress::FinishedFile {
                image: &image,
                completed: 1,
                total: 1,
            });
            images.push(image);
        }
        Ok(FolderReport {
            total: 1,
            scan_complete: true,
            scan_errors: Vec::new(),
            images,
            elapsed: started.elapsed(),
            cancelled: interrupted || cancelled.load(Ordering::Relaxed),
        })
    }
}

static CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn run(args: impl Iterator<Item = OsString>) -> i32 {
    let (code, value) = match Command::parse(args) {
        Ok(Some(command)) => {
            match ctrlc::set_handler(|| CANCELLED.store(true, Ordering::Relaxed)) {
                Ok(()) => run_conversion(command, &CANCELLED, &mut io::stderr().lock()),
                Err(error) => (
                    1,
                    fatal(problem(
                        230,
                        "signal_handler",
                        format!("Could not register the cancellation handler: {error}"),
                    )),
                ),
            }
        }
        Ok(None) => {
            print_help();
            return 0;
        }
        Err((id, message)) => (2, fatal(problem(id, "invalid_arguments", message))),
    };
    finish(
        code,
        &value,
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    )
}

fn finish(code: i32, value: &Value, report: &mut impl Write, progress: &mut impl Write) -> i32 {
    if let Err(error) = write_json(report, value) {
        let detail = problem(
            236,
            "write_report",
            format!(
                "Could not write the final JSON report: {error}. Files may already have been saved and requested deletions completed."
            ),
        );
        let _ = write_json(progress, &json!({"event": "error", "error": detail}));
        return 1;
    }
    code
}

fn run_conversion(
    command: Command,
    cancelled: &AtomicBool,
    progress: &mut impl Write,
) -> (i32, Value) {
    let mut progress_error = None;
    let report = command.convert(cancelled, |event| {
        if progress_error.is_none() {
            progress_error = write_json(progress, &progress_json(event)).err();
            if progress_error.is_some() && command.source_policy == SourcePolicy::DeleteAfterSave {
                cancelled.store(true, Ordering::Relaxed);
            }
        }
    });
    let progress_error = progress_error.map(|error| {
        problem(
            237,
            "write_progress",
            format!("Could not write JSON progress: {error}"),
        )
    });
    let report = match report {
        Ok(report) => report,
        Err(error) => return (1, fatal(error)),
    };
    let mut converted = 0;
    let mut skipped = 0;
    let mut failed = 0;
    let mut deletion_failed = 0;
    let mut source_bytes = 0;
    let mut output_bytes = 0;
    let mut files = Vec::with_capacity(report.images.len());
    for image in report.images {
        let source = &image.source;
        match image.result {
            Ok(FileConversion {
                output: Some(output),
                source_bytes: input_bytes,
                source_dimensions,
            }) => {
                converted += 1;
                source_bytes += input_bytes;
                output_bytes += output.bytes;
                let (source_status, source_error) = match output.source_status {
                    SourceStatus::Kept => ("kept", None),
                    SourceStatus::Deleted => ("deleted", None),
                    SourceStatus::KeptAfterCancellation => ("kept_after_cancellation", None),
                    SourceStatus::DeletionFailed(error) => {
                        deletion_failed += 1;
                        let (id, code) = match error {
                            RemoveError::SyncDirectory(_) => (231, "sync_output_directory"),
                            RemoveError::CheckSource(_) => (232, "check_source_before_deletion"),
                            RemoveError::ChangedSource => (233, "source_changed"),
                            RemoveError::Restore(_) => (238, "restore_source"),
                            RemoveError::Delete(_) => (234, "delete_source"),
                        };
                        (
                            "deletion_failed",
                            Some(problem(id, code, error_message(&error))),
                        )
                    }
                };
                files.push(json!({
                    "source": source.to_string_lossy(), "source_hex": path_hex(source), "status": "converted",
                    "output": output.path.to_string_lossy(), "output_hex": path_hex(&output.path),
                    "source_bytes": input_bytes, "output_bytes": output.bytes,
                    "source_dimensions": source_dimensions, "output_dimensions": output.dimensions,
                    "quality": output.quality, "source_status": source_status,
                    "source_error": source_error,
                }));
            }
            Ok(image) => {
                skipped += 1;
                files.push(json!({
                    "source": source.to_string_lossy(), "source_hex": path_hex(source), "status": "skipped", "source_bytes": image.source_bytes,
                    "source_dimensions": image.source_dimensions, "source_status": "kept",
                }));
            }
            Err(error) => {
                failed += 1;
                files.push(json!({
                    "source": source.to_string_lossy(), "source_hex": path_hex(source), "status": "failed", "error": file_error(&error),
                }));
            }
        }
    }
    let root = (!report.scan_errors.is_empty())
        .then(|| fs::canonicalize(&command.source).ok())
        .flatten();
    let scan_errors: Vec<_> = report
        .scan_errors
        .into_iter()
        .map(|error| {
            let detail = if root.as_ref() == Some(&error.path) {
                problem(
                    145,
                    "open_source_folder",
                    format!("Could not read the source folder: {}", error.error),
                )
            } else {
                problem(
                    235,
                    "read_folder_entry",
                    format!("Could not read the source folder entry: {}", error.error),
                )
            };
            json!({
                "path": error.path.to_string_lossy(), "path_hex": path_hex(&error.path),
                "error": detail,
            })
        })
        .collect();
    let (code, status) = if report.cancelled && progress_error.is_none() {
        (130, "cancelled")
    } else if progress_error.is_some() || failed + deletion_failed + scan_errors.len() > 0 {
        (1, "failed")
    } else {
        (0, "completed")
    };
    (
        code,
        json!({
            "status": status,
            "source": command.source.to_string_lossy(), "source_hex": path_hex(&command.source),
            "destination": command.output.to_string_lossy(), "destination_hex": path_hex(&command.output),
            "elapsed_ms": report.elapsed.as_millis() as u64,
            "total": report.scan_complete.then_some(report.total), "scan_complete": report.scan_complete,
            "discovered": report.total, "progress_error": progress_error,
            "converted": converted, "skipped": skipped, "failed": failed,
            "deletion_failed": deletion_failed, "remaining": report.scan_complete.then(|| report.total - files.len()),
            "source_bytes": source_bytes, "output_bytes": output_bytes,
            "files": files, "scan_errors": scan_errors,
        }),
    )
}

fn path_hex(path: &std::path::Path) -> Option<String> {
    use std::fmt::Write as _;
    if path.to_str().is_some() {
        return None;
    }
    let mut encoded = String::new();
    for byte in path.as_os_str().as_encoded_bytes() {
        let _ = write!(encoded, "{byte:02x}");
    }
    Some(encoded)
}

fn progress_json(event: FolderProgress<'_>) -> Value {
    match event {
        FolderProgress::ScanInterrupted { discovered } => {
            json!({"event":"scan_interrupted","discovered":discovered})
        }
        FolderProgress::Scanning => json!({"event": "scanning"}),
        FolderProgress::Scanned { total } => json!({"event": "scanned", "total": total}),
        FolderProgress::Converting {
            source,
            completed,
            total,
        } => json!({
            "event": "converting", "source": source.to_string_lossy(), "source_hex": path_hex(source),
            "completed": completed, "total": total,
        }),
        FolderProgress::FinishedFile {
            image,
            completed,
            total,
        } => {
            let status = match &image.result {
                Ok(result) if result.output.is_some() => "converted",
                Ok(_) => "skipped",
                Err(_) => "failed",
            };
            json!({
                "event": "finished_file", "source": image.source.to_string_lossy(), "source_hex": path_hex(&image.source),
                "status": status, "completed": completed, "total": total,
            })
        }
    }
}

fn file_error(error: &FileError) -> Value {
    let (id, code) = match error {
        FileError::Conversion(error) => {
            let id = codec_error_label(error);
            return problem(id, format!("E{id}"), error_message(error));
        }
        FileError::Read(_) => (59, "read_source"),
        FileError::Destination(error) => match error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<SubfolderError>())
        {
            Some(SubfolderError::InvalidRelativePath(_)) => (146, "invalid_relative_path"),
            Some(SubfolderError::Create { .. }) => (147, "create_output_subfolder"),
            None => (252, "create_output_folder"),
        },
        FileError::Save(error) => match error {
            SaveError::MissingFileStem => (95, "missing_file_stem"),
            SaveError::Create(_) => (96, "create_temp_output"),
            SaveError::Write(_) => (97, "write_output"),
            SaveError::Publish(_) => (60, "publish_output"),
            SaveError::NameExhausted(_) => (98, "output_names_exhausted"),
        },
    };
    problem(id, code, error_message(error))
}

fn error_message(error: &dyn Error) -> String {
    if let Some(cause) = error.source() {
        format!("{error}: {cause}")
    } else {
        error.to_string()
    }
}

fn fatal(error: Value) -> Value {
    json!({"status": "failed", "error": error})
}

fn problem(id: u16, code: impl Into<String>, message: impl Into<String>) -> Value {
    json!({"error_id": format!("E{id}"), "code": code.into(), "message": message.into()})
}

fn write_json(writer: &mut impl Write, value: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Full;
    impl Write for Full {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("full"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn report_failure_keeps_progress_machine_readable() {
        let mut output = Vec::new();
        assert_eq!(finish(0, &json!({}), &mut Full, &mut output), 1);
        let event: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(event["event"], "error");
        assert_eq!(event["error"]["error_id"], "E236");
    }

    #[test]
    fn broken_progress_stops_destructive_jobs_before_conversion() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("input.png");
        fs::write(&source, b"not reached").unwrap();
        for path in [source.as_path(), temp.path()] {
            let command = Command {
                source: path.to_owned(),
                output: temp.path().join("out"),
                options: Options::default(),
                mode: OptimizationMode::Best,
                source_policy: SourcePolicy::DeleteAfterSave,
            };
            let (code, report) = run_conversion(command, &AtomicBool::new(false), &mut Full);
            assert_eq!(code, 1);
            assert_eq!(report["progress_error"]["error_id"], "E237");
            assert_eq!(report["files"], json!([]));
            assert!(source.exists());
        }
    }

    #[test]
    fn interrupted_scan_does_not_claim_to_have_counted_every_file() {
        assert_eq!(
            progress_json(FolderProgress::ScanInterrupted { discovered: 42 }),
            json!({"event":"scan_interrupted","discovered":42})
        );
    }
    #[cfg(unix)]
    #[test]
    fn distinct_unprintable_paths_remain_distinguishable() {
        use std::os::unix::ffi::OsStrExt;
        let paths = [0xfe, 0xff].map(|b| PathBuf::from(std::ffi::OsStr::from_bytes(&[b])));
        assert_eq!(paths[0].to_string_lossy(), paths[1].to_string_lossy());
        assert_ne!(path_hex(&paths[0]), path_hex(&paths[1]));
    }
}
