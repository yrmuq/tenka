use std::path::PathBuf;

use eframe::egui::Context;

// Winit's Wayland backend does not deliver dropped file paths.
#[cfg(target_os = "linux")]
pub(crate) fn install(creation: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if creation
        .window_handle()
        .is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)))
    {
        creation
            .egui_ctx
            .data_mut(|data| data.insert_temp(eframe::egui::Id::unique("file_drop"), false));
    }
}

pub(crate) fn supported(context: &Context) -> bool {
    context.data(|data| {
        data.get_temp(eframe::egui::Id::unique("file_drop"))
            .unwrap_or(true)
    })
}

pub(crate) fn take_dropped_paths(context: &Context) -> Vec<PathBuf> {
    let drops = context.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
    drops
        .into_iter()
        .map(|file| file.path().to_owned())
        .filter(|path| !path.as_os_str().is_empty())
        .collect()
}
