use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{
    Catalog, dialog,
    icons::{self, Glyph},
    jobs::{Conversion, Failure},
    theme,
    workspace::Palette,
};
use eframe::egui::Ui;

#[derive(Default)]
pub(crate) enum Action {
    #[default]
    Close,
    Errors,
    Folder,
}

#[derive(Default)]
pub(crate) struct Summary {
    pub converted: usize,
    pub skipped: usize,
    pub errors: usize,
    pub source_bytes: u64,
    pub output_bytes: u64,
    pub elapsed: Duration,
    output_folder: Option<PathBuf>,
}

impl Summary {
    pub fn show(&self, ui: &mut Ui, catalog: &Catalog, errors: usize) -> Option<Action> {
        ui.set_width(398.0);
        let p = Palette::new(ui);
        dialog::header(
            ui,
            catalog,
            if self.errors > 0 {
                Glyph::Alert
            } else {
                Glyph::Check
            },
            135,
        );
        if self.source_bytes > 0 {
            let savings = self.source_bytes.abs_diff(self.output_bytes);
            let percent = (savings as f64 / self.source_bytes as f64 * 100.0).round();
            let (label, color) = if self.output_bytes > self.source_bytes {
                (139, ui.visuals().warn_fg_color)
            } else {
                (138, p.success)
            };
            dialog::card(ui)
                .fill(color.gamma_multiply(0.10))
                .show(ui, |ui| {
                    dialog::row(ui, catalog.text(label), |ui| {
                        let change = format!("{} ({percent:.0}%)", catalog.file_size(savings));
                        ui.label(theme::text(change, 20.0, 650.0).color(color));
                    });
                });
            ui.add_space(5.0);
        }
        dialog::card(ui).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 9.0;
            for (id, before, after) in [
                (
                    136,
                    self.attempted().to_string(),
                    self.converted.to_string(),
                ),
                (
                    137,
                    catalog.file_size(self.source_bytes),
                    catalog.file_size(self.output_bytes),
                ),
            ] {
                dialog::row(ui, catalog.text(id), |ui| {
                    ui.label(theme::text(after, 14.0, 600.0).color(p.ink));
                    icons::right_arrow(ui);
                    ui.label(theme::text(before, 14.0, 470.0).color(p.secondary));
                });
            }
            dialog::row(ui, catalog.text(140), |ui| {
                ui.label(
                    theme::text(catalog.elapsed(self.elapsed.as_secs()), 14.0, 570.0).color(p.ink),
                );
            });
            if self.skipped > 0 {
                dialog::row(ui, catalog.text(141), |ui| {
                    ui.label(theme::text(self.skipped.to_string(), 14.0, 570.0).color(p.ink));
                });
            }
        });
        // Only unresolved errors are available in the queue, including after a retry.
        if errors > 0 {
            ui.add_space(6.0);
            let label = format!("{} · {errors}", catalog.text(124));
            if dialog::action(ui, &label, Glyph::Alert).clicked() {
                return Some(Action::Errors);
            }
        }
        if self.folder().is_some() {
            ui.add_space(6.0);
            if dialog::action(ui, catalog.text(143), Glyph::FolderOpen).clicked() {
                return Some(Action::Folder);
            }
        }
        None
    }

    pub fn record(&mut self, result: &Result<Option<Conversion>, Failure>) {
        match result {
            Ok(Some(output)) => {
                let folder = std::path::absolute(&output.path)
                    .ok()
                    .and_then(|path| path.parent().map(Path::to_path_buf));
                if self.converted == 0 {
                    self.output_folder = folder;
                } else if let (Some(common), Some(next)) = (&mut self.output_folder, folder) {
                    while !next.starts_with(&common) && common.pop() {}
                    if common.parent().is_none() {
                        self.output_folder = None;
                    }
                } else {
                    self.output_folder = None;
                }
                self.converted += 1;
                self.source_bytes += output.source_bytes as u64;
                self.output_bytes += output.bytes as u64;
            }
            Ok(None) => self.skipped += 1,
            Err(_) => self.errors += 1,
        }
    }

    pub fn attempted(&self) -> usize {
        self.converted + self.skipped + self.errors
    }

    pub fn folder(&self) -> Option<&Path> {
        self.output_folder.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_destination_survives_mirrored_subfolders() {
        let mut summary = Summary::default();
        for name in ["/output/one/a.jxl", "/output/two/b.jxl"] {
            summary.record(&Ok(Some(Conversion {
                path: name.into(),
                source_bytes: 5,
                bytes: 4,
                can_compare: true,
            })));
        }
        assert_eq!(summary.folder(), Some(Path::new("/output")));
    }
}
