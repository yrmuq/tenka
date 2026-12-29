use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
};

use eframe::egui::Context;

use super::Failure;

pub type Picker<T> = Receiver<Result<T, Failure>>;

pub fn picker_failure() -> Failure {
    Failure {
        label: 258,
        detail: String::new(),
    }
}

pub fn pick_images(
    context: &Context,
    name: String,
    extensions: &'static [&'static str],
) -> Picker<Vec<PathBuf>> {
    spawn(context, move || choose(Some((&name, extensions)), None))
}

pub fn pick_folder(context: &Context, directory: Option<PathBuf>) -> Picker<Option<PathBuf>> {
    spawn(context, move || {
        Ok(choose(None, directory.as_deref())?
            .pop()
            .map(|path| fs::canonicalize(&path).unwrap_or(path)))
    })
}

pub fn pick_folder_paths(context: &Context) -> Picker<Vec<PathBuf>> {
    spawn(context, || choose(None, None))
}

fn spawn<T: Send + 'static>(
    context: &Context,
    run: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Picker<T> {
    let context = context.clone();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        if send.send(run()).is_ok() {
            context.request_repaint();
        }
    });
    receive
}

type Filter<'a> = Option<(&'a str, &'a [&'a str])>;

#[cfg(not(target_os = "linux"))]
fn choose(filter: Filter<'_>, directory: Option<&Path>) -> Result<Vec<PathBuf>, Failure> {
    let mut dialog = rfd::FileDialog::new();
    if let Some((name, extensions)) = filter {
        return Ok(dialog
            .add_filter(name, extensions)
            .pick_files()
            .unwrap_or_default());
    }
    if let Some(path) = directory {
        dialog = dialog.set_directory(path);
    }
    Ok(dialog.pick_folder().into_iter().collect())
}

#[cfg(target_os = "linux")]
fn choose(filter: Filter<'_>, directory: Option<&Path>) -> Result<Vec<PathBuf>, Failure> {
    use ashpd::{
        Error, PortalError,
        desktop::{
            ResponseError,
            file_chooser::{FileFilter, SelectedFiles},
        },
    };
    let mut dialog = SelectedFiles::open_file()
        .multiple(filter.is_some())
        .directory(filter.is_none());
    if let Some((name, extensions)) = filter {
        let mut patterns = FileFilter::new(name);
        for ext in extensions {
            patterns = patterns
                .glob(&format!("*.{ext}"))
                .glob(&format!("*.{}", ext.to_ascii_uppercase()));
        }
        dialog = dialog.filter(patterns);
    }
    let request = dialog
        .current_folder::<&Path>(directory)
        .and_then(|d| futures_lite::future::block_on(d.send()));
    match request.and_then(|r| r.response()) {
        Ok(files) if !files.uris().is_empty() => files
            .uris()
            .iter()
            .map(|uri| {
                url::Url::parse(uri.as_str())
                    .ok()
                    .and_then(|url| url.to_file_path().ok())
                    .ok_or_else(picker_failure)
            })
            .collect(),
        Err(
            Error::Response(ResponseError::Cancelled) | Error::Portal(PortalError::Cancelled(_)),
        ) => Ok(Vec::new()),
        // A missing service can surface either while connecting or on the first method call.
        Err(Error::PortalNotFound(_) | Error::Zbus(_) | Error::Portal(PortalError::ZBus(_))) => {
            zenity(filter, directory)
        }
        _ => Err(picker_failure()),
    }
}

#[cfg(target_os = "linux")]
fn zenity(filter: Filter<'_>, directory: Option<&Path>) -> Result<Vec<PathBuf>, Failure> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, process::Command};
    let mut command = Command::new("zenity");
    command.arg("--file-selection");
    if let Some((name, extensions)) = filter {
        let globs = extensions
            .iter()
            .map(|ext| format!("*.{ext} *.{}", ext.to_ascii_uppercase()))
            .collect::<Vec<_>>()
            .join(" ");
        command
            .args(["--multiple", "--separator=\n", "--file-filter"])
            .arg(format!("{name} | {globs}"));
    } else {
        command.arg("--directory");
        if let Some(path) = directory.filter(|p| p.is_dir()) {
            command.current_dir(path);
        }
    }
    let output = command.output().map_err(|_| picker_failure())?;
    if output.status.code() == Some(1) && output.stderr.is_empty() {
        return Ok(Vec::new());
    }
    if !output.status.success() {
        return Err(picker_failure());
    }
    let bytes = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
    let paths = bytes
        .split(|&b| filter.is_some() && b == b'\n')
        .map(|s| PathBuf::from(OsStr::from_bytes(s)))
        .collect::<Vec<_>>();
    if paths.iter().all(|p| p.is_absolute()) {
        Ok(paths)
    } else {
        Err(picker_failure())
    }
}
