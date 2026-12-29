use std::{
    fs::{self, File},
    io::BufReader,
    ops::ControlFlow::{self, Break, Continue},
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};

use eframe::egui::{Color32, ColorImage, Context, Rect, pos2};
use tenka_core::{
    MAX_INPUT_BYTES, OptimizationMode, Options, OutputFormat, Source,
    files::{
        SaveError, SubfolderError, create_output_subfolder, read_image_file,
        save_output_bytes_cancellable, scan_folder,
    },
};

use crate::estimate::{InputSize, Timing};

pub use tenka_core::files::IMAGE_EXTENSIONS;

#[derive(Clone)]
pub struct InputFile {
    pub path: PathBuf,
    relative_folder: PathBuf,
    pub key: PathBuf,
    root: Option<Arc<PathBuf>>,
}

impl From<PathBuf> for InputFile {
    fn from(path: PathBuf) -> Self {
        Self {
            key: fs::canonicalize(&path).unwrap_or_else(|_| path.clone()),
            root: None,
            path,
            relative_folder: PathBuf::new(),
        }
    }
}

impl InputFile {
    pub fn is_nested_output(&self, destination: &Path) -> bool {
        self.root.as_ref().is_some_and(|root| {
            destination != root.as_path()
                && destination.starts_with(root.as_path())
                && self.key.starts_with(destination)
        })
    }
}

pub struct ScannedInputs {
    pub files: Vec<InputFile>,
    pub roots: Vec<PathBuf>,
    pub failures: Vec<ScanFailure>,
    pub retry: bool,
}

pub struct ScanFailure {
    pub input: InputFile,
    pub root: PathBuf,
    pub error: Failure,
}

impl ScanFailure {
    fn new(root: &Path, path: PathBuf, error: std::io::Error) -> Self {
        Self {
            error: Failure {
                label: if path == root { 145 } else { 235 },
                detail: error.to_string(),
            },
            input: InputFile::from(path),
            root: root.into(),
        }
    }
}

pub enum Event {
    Started(usize),
    Converted(usize, Result<CompletedConversion, Failure>),
    Interrupted(usize),
    Finished(Duration),
}

pub struct CompletedConversion {
    pub output: Option<Conversion>,
    pub timing: Timing,
}

pub struct Conversion {
    pub path: PathBuf,
    pub can_compare: bool,
    pub source_bytes: usize,
    pub bytes: usize,
}

pub struct InputProbe {
    pub path: PathBuf,
    pub result: Weak<OnceLock<InputSize>>,
}

pub struct ComparisonPixels {
    pub dimensions: [usize; 2],
    pub bytes: usize,
    pub tiles: Vec<(Rect, ColorImage)>,
}

#[derive(Debug)]
pub struct Failure {
    pub label: u16,
    pub detail: String,
}

impl Failure {
    pub fn summary(&self, catalog: &crate::Catalog) -> String {
        format!("[E{}] {}", self.label, catalog.text(self.label))
    }

    pub fn description(&self, catalog: &crate::Catalog) -> String {
        let mut text = self.summary(catalog);
        if !self.detail.is_empty() {
            text.push('\n');
            text.push_str(&self.detail);
        }
        text
    }
}

impl From<tenka_core::Error> for Failure {
    fn from(error: tenka_core::Error) -> Self {
        Self {
            label: codec_error_label(&error),
            detail: std::error::Error::source(&error).map_or_else(String::new, ToString::to_string),
        }
    }
}

pub(crate) fn codec_error_label(error: &tenka_core::Error) -> u16 {
    use tenka_core::Error::*;
    match error {
        Worker => 245,
        Metadata => 244,
        InvalidJpeg => 239,
        MultiPicture => 240,
        Cancelled => 131,
        Format => 48,
        Animation => 49,
        BitDepth => 50,
        Limits => 51,
        Color => 52,
        Options => 53,
        Decode(_) => 54,
        JxlEncode(_) => 55,
        JxlTranscode(_) => 132,
        JxlDecode(_) => 56,
        WebpEncode => 57,
        Measurement => 58,
        WebpConfig => 77,
        WebpCandidateDecode(_) => 78,
        JxlPixels => 79,
        QualitySample => 80,
        CandidateDimensions => 81,
        QualityRange(_) => 86,
    }
}

impl From<SubfolderError> for Failure {
    fn from(error: SubfolderError) -> Self {
        let (label, detail) = match error {
            SubfolderError::InvalidRelativePath(path) => (146, path.display().to_string()),
            SubfolderError::Create { path, error } => (147, format!("{}\n{error}", path.display())),
        };
        Self { label, detail }
    }
}

pub fn convert(
    context: &Context,
    files: Vec<(usize, InputFile)>,
    output_folder: Option<PathBuf>,
    options: Options,
    mode: OptimizationMode,
    cancelled: Arc<AtomicBool>,
) -> Receiver<Event> {
    run(context, move |emit| {
        for (idx, input) in files {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            emit(Event::Started(idx));
            let result =
                match convert_one(&input, output_folder.as_deref(), options, mode, &cancelled) {
                    Ok(Continue(result)) => Ok(result),
                    Ok(Break(())) => {
                        emit(Event::Interrupted(idx));
                        break;
                    }
                    Err(error) => Err(error),
                };
            emit(Event::Converted(idx, result));
        }
    })
}

pub enum ScanRequest {
    Add(Vec<PathBuf>),
    RetryFolders(std::collections::BTreeMap<PathBuf, Vec<PathBuf>>),
}

pub fn input_scanner(context: &Context) -> (Sender<ScanRequest>, Receiver<ScannedInputs>) {
    let context = context.clone();
    let (requests, scan) = mpsc::channel();
    let (send, results) = mpsc::channel();
    std::thread::spawn(move || {
        for paths in scan {
            if send.send(scan_inputs(paths)).is_err() {
                break;
            }
            context.request_repaint();
        }
    });
    (requests, results)
}

fn scan_inputs(request: ScanRequest) -> ScannedInputs {
    let (paths, retry) = match request {
        ScanRequest::Add(paths) => (paths, None),
        ScanRequest::RetryFolders(roots) => (roots.keys().cloned().collect(), Some(roots)),
    };
    let mut files = Vec::new();
    let mut failures = Vec::new();
    let mut roots = Vec::new();
    for path in paths {
        if retry.is_none() && !path.is_dir() {
            files.push(InputFile::from(path));
            continue;
        }
        let root_name = path
            .file_name()
            .map(PathBuf::from)
            .or_else(|| {
                fs::canonicalize(&path)
                    .ok()
                    .and_then(|resolved| resolved.file_name().map(PathBuf::from))
            })
            .unwrap_or_default();
        let root = Arc::new(fs::canonicalize(&path).unwrap_or_else(|_| path.clone()));
        let mut scan = scan_folder(&path);
        // Keep the original root for mirrored output, but only retry failed branches.
        if let Some(paths) = retry.as_ref().and_then(|roots| roots.get(&path)) {
            scan.files
                .retain(|file| paths.iter().any(|p| file.starts_with(p)));
            scan.errors.retain(|err| {
                paths
                    .iter()
                    .any(|p| err.path.starts_with(p) || p.starts_with(&err.path))
            });
        }
        failures.extend(
            scan.errors
                .into_iter()
                .map(|e| ScanFailure::new(&path, e.path, e.error)),
        );
        files.extend(scan.files.into_iter().map(|file| {
            let subfolder = file
                .strip_prefix(&path)
                .expect("scanned file is within the input root")
                .parent()
                .expect("scanned file has a parent");
            InputFile {
                key: root.join(subfolder).join(file.file_name().unwrap()),
                root: Some(root.clone()),
                relative_folder: root_name.join(subfolder),
                path: file,
            }
        }));
        roots.push(path);
    }
    ScannedInputs {
        files,
        roots,
        failures,
        retry: retry.is_some(),
    }
}

pub fn probe_inputs(context: &Context) -> Sender<Vec<InputProbe>> {
    let context = context.clone();
    let (send, receive) = mpsc::channel::<Vec<InputProbe>>();
    std::thread::spawn(move || {
        for probes in receive {
            let mut last_update = Instant::now();
            for probe in probes {
                if let Some(result) = probe.result.upgrade() {
                    let _ = result.set(probe_input(&probe.path));
                    if last_update.elapsed() >= Duration::from_millis(100) {
                        context.request_repaint();
                        last_update = Instant::now();
                    }
                }
            }
            context.request_repaint();
        }
    });
    send
}

pub fn pick_images(
    context: &Context,
    filter_name: String,
    extensions: &'static [&'static str],
) -> Receiver<Vec<PathBuf>> {
    spawn_dialog(context, move || {
        rfd::FileDialog::new()
            .add_filter(&filter_name, extensions)
            .pick_files()
            .unwrap_or_default()
    })
}

pub fn pick_folder(context: &Context, directory: Option<PathBuf>) -> Receiver<Option<PathBuf>> {
    spawn_dialog(context, move || {
        let mut dialog = rfd::FileDialog::new();
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        dialog
            .pick_folder()
            .map(|path| fs::canonicalize(&path).unwrap_or(path))
    })
}

pub fn pick_folder_paths(context: &Context) -> Receiver<Vec<PathBuf>> {
    spawn_dialog(context, || {
        rfd::FileDialog::new().pick_folder().into_iter().collect()
    })
}

fn spawn_dialog<T: Send + 'static>(
    context: &Context,
    run: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let context = context.clone();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        if send.send(run()).is_ok() {
            context.request_repaint();
        }
    });
    receive
}

pub fn reveal_file(context: &Context, path: PathBuf) -> Receiver<Result<(), Failure>> {
    desktop_request(context, path, 133, |path| {
        show_in_file_manager(path, "ShowItems")
    })
}

pub fn open_folder(context: &Context, path: PathBuf) -> Receiver<Result<(), Failure>> {
    desktop_request(context, path, 71, |path| {
        show_in_file_manager(path, "ShowFolders").or_else(|_| xdg_open(path))
    })
}

pub fn open_image(context: &Context, path: PathBuf) -> Receiver<Result<(), Failure>> {
    desktop_request(context, path, 200, xdg_open)
}

enum DesktopError {
    Operation(String),
    #[cfg(target_os = "linux")]
    InvalidUri,
}

impl From<std::io::Error> for DesktopError {
    fn from(error: std::io::Error) -> Self {
        Self::Operation(error.to_string())
    }
}

fn xdg_open(path: &Path) -> Result<(), DesktopError> {
    use std::process::{Command, Stdio};

    let absolute = std::path::absolute(path)?;
    let status = Command::new("xdg-open")
        .arg(absolute)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(DesktopError::Operation(status.to_string()))
    }
}

fn desktop_request(
    context: &Context,
    path: PathBuf,
    label: u16,
    open: impl FnOnce(&Path) -> Result<(), DesktopError> + Send + 'static,
) -> Receiver<Result<(), Failure>> {
    let context = context.clone();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let result = open(&path).map_err(|error| match error {
            DesktopError::Operation(detail) => Failure {
                label,
                detail: format!("{}\n{detail}", path.display()),
            },
            #[cfg(target_os = "linux")]
            DesktopError::InvalidUri => Failure {
                label: 251,
                detail: path.display().to_string(),
            },
        });
        if send.send(result).is_ok() {
            context.request_repaint();
        }
    });
    receive
}

#[cfg(target_os = "linux")]
fn show_in_file_manager(path: &Path, method: &str) -> Result<(), DesktopError> {
    use zbus::{Connection, Proxy, block_on};

    let absolute = std::path::absolute(path)?;
    let uri = url::Url::from_file_path(absolute).map_err(|()| DesktopError::InvalidUri)?;
    let uris = [uri.as_str()];
    let result: zbus::Result<()> = block_on(async {
        let connection = Connection::session().await?;
        let proxy = Proxy::new(
            &connection,
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
        )
        .await?;
        proxy.call(method, &(uris.as_slice(), "")).await
    });
    result.map_err(|error| DesktopError::Operation(error.to_string()))
}

#[cfg(not(target_os = "linux"))]
fn show_in_file_manager(_: &Path, _: &str) -> Result<(), DesktopError> {
    Err(DesktopError::Operation(String::new()))
}

fn probe_input(path: &Path) -> InputSize {
    let Some(metadata) = fs::metadata(path).ok().filter(fs::Metadata::is_file) else {
        return InputSize::default();
    };
    let bytes = metadata.len();
    let dimensions = if bytes <= MAX_INPUT_BYTES {
        File::open(path)
            .ok()
            .and_then(|file| Source::probe_dimensions(BufReader::new(file)))
    } else {
        None
    };
    InputSize {
        bytes: Some(bytes),
        dimensions,
    }
}

pub fn load_comparison(
    context: &Context,
    file: PathBuf,
    texture_limit: usize,
) -> Receiver<Result<ComparisonPixels, Failure>> {
    let context = context.clone();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let result = check_input_size(&file)
            .and_then(|()| read_image(&file))
            .and_then(|bytes| {
                tenka_core::decode_for_comparison(&bytes)
                    .map(|image| (image, bytes.len()))
                    .map_err(Failure::from)
            })
            .map(|(image, bytes)| {
                let width = image.width() as usize;
                let height = image.height() as usize;
                let pixels = image.as_raw();
                let mut tiles = Vec::new();
                for top in (0..height).step_by(texture_limit) {
                    let bottom = (top + texture_limit).min(height);
                    for left in (0..width).step_by(texture_limit) {
                        let right = (left + texture_limit).min(width);
                        let bounds = Rect::from_min_max(
                            pos2(left as f32 / width as f32, top as f32 / height as f32),
                            pos2(right as f32 / width as f32, bottom as f32 / height as f32),
                        );
                        let size = [right - left, bottom - top];
                        let tile = if left == 0 && right == width {
                            ColorImage::from_rgba_unmultiplied(
                                size,
                                &pixels[top * width * 4..bottom * width * 4],
                            )
                        } else {
                            let colors = pixels
                                .chunks_exact(width * 4)
                                .skip(top)
                                .take(size[1])
                                .flat_map(|row| row[left * 4..right * 4].as_chunks::<4>().0)
                                .map(|&[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
                                .collect();
                            ColorImage::new(size, colors)
                        };
                        tiles.push((bounds, tile));
                    }
                }
                ComparisonPixels {
                    dimensions: [width, height],
                    bytes,
                    tiles,
                }
            });
        if send.send(result).is_ok() {
            context.request_repaint();
        }
    });
    receive
}

fn run(context: &Context, work: impl FnOnce(&dyn Fn(Event)) + Send + 'static) -> Receiver<Event> {
    let context = context.clone();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let start = Instant::now();
        let emit = |event| {
            if send.send(event).is_ok() {
                context.request_repaint();
            }
        };
        work(&emit);
        emit(Event::Finished(start.elapsed()));
    });
    receive
}

fn convert_one(
    source: &InputFile,
    folder: Option<&Path>,
    options: Options,
    mode: OptimizationMode,
    cancelled: &AtomicBool,
) -> Result<ControlFlow<(), CompletedConversion>, Failure> {
    let start = Instant::now();
    let input = check_input_size(&source.path).and_then(|()| read_image(&source.path));
    let read = start.elapsed();
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Break(()));
    }
    let bytes = input?;
    let output = tenka_core::prepare_image(bytes, options, mode, cancelled);
    if cancelled.load(Ordering::Relaxed) || matches!(output, Err(tenka_core::Error::Cancelled)) {
        return Ok(Break(()));
    }
    let tenka_core::PreparedImage {
        input: bytes,
        dimensions: (width, height),
        output,
    } = output?;
    let output = match output {
        Some(output) => {
            let mirrored = folder
                .filter(|_| !source.relative_folder.as_os_str().is_empty())
                .map(|root| create_output_subfolder(root, &source.relative_folder))
                .transpose()?;
            let Some(path) = save_image(
                &source.path,
                mirrored.as_deref().or(folder),
                output.setting.format(),
                &output.bytes,
                cancelled,
            )?
            else {
                return Ok(Break(()));
            };
            Some(Conversion {
                path,
                can_compare: u64::from(width) * u64::from(height) <= tenka_core::MAX_PIXELS
                    && output.bytes.len() as u64 <= MAX_INPUT_BYTES,
                source_bytes: bytes.len(),
                bytes: output.bytes.len(),
            })
        }
        None => None,
    };
    Ok(Continue(CompletedConversion {
        output,
        timing: Timing {
            bytes: bytes.len() as u64,
            pixels: u64::from(width) * u64::from(height),
            read,
            processing: start.elapsed() - read,
        },
    }))
}

pub(crate) fn check_input_size(path: &Path) -> Result<(), Failure> {
    let metadata = fs::metadata(path).map_err(|error| Failure {
        label: 59,
        detail: error.to_string(),
    })?;
    if !metadata.is_file() {
        return Err(Failure {
            label: 250,
            detail: String::new(),
        });
    }
    if metadata.len() > MAX_INPUT_BYTES {
        return Err(Failure::from(tenka_core::Error::Limits));
    }
    Ok(())
}

pub(crate) fn read_image(path: &Path) -> Result<Vec<u8>, Failure> {
    read_image_file(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::InvalidInput && !path.is_file() {
            Failure {
                label: 250,
                detail: String::new(),
            }
        } else {
            Failure {
                label: 59,
                detail: error.to_string(),
            }
        }
    })
}

fn save_image(
    source: &Path,
    folder: Option<&Path>,
    format: OutputFormat,
    bytes: &[u8],
    cancelled: &AtomicBool,
) -> Result<Option<PathBuf>, Failure> {
    let folder = folder
        .or_else(|| source.parent())
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    save_output_bytes_cancellable(source, folder, format, bytes, cancelled).map_err(|error| {
        let (label, detail) = match error {
            SaveError::MissingFileStem => (95, source.display().to_string()),
            SaveError::Create(error) => (96, error.to_string()),
            SaveError::Write(error) => (97, error.to_string()),
            SaveError::Publish(error) => (60, error.to_string()),
            SaveError::NameExhausted(folder) => (98, folder.display().to_string()),
        };
        Failure { label, detail }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_and_file_failures_have_specific_localized_codes() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        let failed = |p| ScanFailure::new(path, p, std::io::ErrorKind::PermissionDenied.into());
        assert_eq!(failed(path.into()).error.label, 145);
        assert_eq!(failed(path.join("nested")).error.label, 235);
        let error = check_input_size(path).unwrap_err();
        assert_eq!(error.label, 250);
        assert_eq!(read_image(path).unwrap_err().label, 250);
        for locale in ["en", "ru"] {
            let catalog = crate::Catalog::new(locale);
            for label in [145, 235, 250, 251] {
                assert!(!catalog.text(label).is_empty());
            }
            assert_eq!(
                error.description(&catalog),
                format!("[E250] {}", catalog.text(250))
            );
        }
    }

    #[test]
    fn imported_folders_keep_their_structure_and_existing_outputs() {
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00,
            0x00, 0xfd, 0xd4, 0x9a, 0x73, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0x10, 0x31, 0x72, 0x4b, 0xe9, 0x39, 0xc1, 0x00, 0xa1, 0x00, 0x1b, 0x16,
            0x04, 0x89, 0x7e, 0x7c, 0xdd, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
            0xae, 0x42, 0x60, 0x82,
        ];
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("Фото");
        let destination = temp.path().join("Вывод");
        fs::create_dir_all(source.join("Отпуск/День 1")).unwrap();
        fs::write(source.join("кадр.PNG"), PNG).unwrap();
        fs::write(source.join("Отпуск/День 1/кадр.PNG"), PNG).unwrap();
        fs::write(source.join("Отпуск/notes.txt"), b"notes").unwrap();
        let existing = destination.join("Фото/кадр.jxl");
        fs::create_dir_all(existing.parent().unwrap()).unwrap();
        fs::write(&existing, b"existing").unwrap();

        let scanned = scan_inputs(ScanRequest::Add(vec![source.clone()]));
        assert!(scanned.failures.is_empty());
        assert_eq!(scanned.files.len(), 2);
        let convert = |input, folder| {
            let Continue(completed) = convert_one(
                input,
                folder,
                Options::default(),
                OptimizationMode::Best,
                &AtomicBool::new(false),
            )
            .unwrap() else {
                panic!("conversion was interrupted");
            };
            completed.output.unwrap().path
        };
        let mut outputs: Vec<_> = scanned
            .files
            .iter()
            .map(|input| convert(input, Some(&destination)))
            .collect();
        outputs.sort();
        assert_eq!(
            outputs,
            [
                destination.join("Фото/Отпуск/День 1/кадр.jxl"),
                destination.join("Фото/кадр-1.jxl"),
            ]
        );
        assert_eq!(fs::read(&existing).unwrap(), b"existing");
        let input = scanned
            .files
            .iter()
            .find(|input| input.path == source.join("кадр.PNG"))
            .unwrap();
        assert_eq!(convert(input, None), source.join("кадр.jxl"));
        assert_eq!(fs::read(&input.path).unwrap(), PNG);
    }

    #[test]
    fn saving_the_same_format_preserves_the_input_and_existing_outputs() {
        let folder = tempfile::tempdir().unwrap();
        let input = folder.path().join("image.webp");
        fs::write(&input, b"input").unwrap();
        let first = save_image(
            &input,
            None,
            OutputFormat::Webp,
            b"one",
            &AtomicBool::new(false),
        )
        .unwrap()
        .unwrap();
        let second = save_image(
            &input,
            None,
            OutputFormat::Webp,
            b"two",
            &AtomicBool::new(false),
        )
        .unwrap()
        .unwrap();
        assert_eq!(fs::read(input).unwrap(), b"input");
        assert_eq!(first.file_name().unwrap(), "image-1.webp");
        assert_eq!(fs::read(first).unwrap(), b"one");
        assert_eq!(second.file_name().unwrap(), "image-2.webp");
        assert_eq!(fs::read(&second).unwrap(), b"two");
        let jxl = save_image(
            &second,
            None,
            OutputFormat::JpegXl,
            b"three",
            &AtomicBool::new(false),
        )
        .unwrap()
        .unwrap();
        assert_eq!(jxl.file_name().unwrap(), "image-2.jxl");
    }

    #[test]
    fn an_existing_nested_output_is_not_used_as_a_folder_input() {
        let d = tempfile::tempdir().unwrap();
        let dest = d.path().join("out");
        fs::create_dir(&dest).unwrap();
        fs::write(dest.join("result.webp"), []).unwrap();
        fs::write(d.path().join("source.png"), []).unwrap();
        let scan = scan_inputs(ScanRequest::Add(vec![d.path().to_owned()]));
        let images = scan
            .files
            .iter()
            .filter(|input| !input.is_nested_output(&dest))
            .collect::<Vec<_>>();
        assert_eq!(images.len(), 1);
        assert!(images[0].path.ends_with("source.png"));
        assert!(!InputFile::from(dest.join("result.webp")).is_nested_output(&dest));
    }
}
