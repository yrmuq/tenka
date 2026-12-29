use std::{
    fs::{self, Metadata},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{SystemTime, UNIX_EPOCH},
};

use eframe::egui::{self, ColorImage, Context, TextureHandle, TextureOptions, Ui};
use tenka_core::{ImageDetails, MAX_INPUT_BYTES};

use crate::{
    dialog, display_name, display_path,
    icons::Glyph,
    jobs::{self, Failure},
    language::Catalog,
    theme,
    workspace::Palette,
};

struct FileDetails {
    metadata: Metadata,
    image: Result<ImageDetails, Failure>,
}

type DetailsResult = Result<FileDetails, Failure>;

#[derive(Default, Clone, Copy)]
pub(crate) enum Source {
    #[default]
    Original,
    Result,
}

#[derive(Default)]
pub struct ImageInfo {
    dialog: dialog::Dialog<()>,
    source: Source,
    exif_expanded: bool,
    path: Option<PathBuf>,
    pending: Option<(PathBuf, Receiver<DetailsResult>)>,
    details: Option<DetailsResult>,
    preview: Option<TextureHandle>,
    viewer_request: Option<Receiver<Result<(), Failure>>>,
    viewer_failure: Option<Failure>,
}

impl ImageInfo {
    pub fn is_open(&self) -> bool {
        self.path.is_some()
    }

    pub fn open(&mut self, path: PathBuf, source: Source) {
        self.source = source;
        self.exif_expanded = false;
        self.dialog = Default::default();
        self.path = Some(path);
        self.pending = None;
        self.details = None;
        self.preview = None;
        self.viewer_request = None;
        self.viewer_failure = None;
    }

    fn poll(&mut self, context: &Context) {
        let Some((path, receiver)) = &self.pending else {
            return;
        };
        let mut result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(Failure {
                label: 196,
                detail: String::new(),
            }),
        };
        if self.path.as_ref() == Some(path) {
            if let Ok(details) = &mut result
                && let Ok(image) = &mut details.image
                && let Some(preview) = image.preview.take()
            {
                let size = [preview.width() as usize, preview.height() as usize];
                self.preview = Some(context.load_texture(
                    "image_info_preview",
                    ColorImage::from_rgba_unmultiplied(size, preview.as_raw()),
                    TextureOptions::LINEAR,
                ));
            }
            self.details = Some(result);
        }
        self.pending = None;
    }

    pub fn show(&mut self, context: &Context, catalog: &Catalog) {
        self.poll(context);
        if let Some(request) = &self.viewer_request {
            let result = match request.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err(Failure {
                    label: 200,
                    detail: String::new(),
                })),
            };
            if let Some(result) = result {
                self.viewer_failure = result.err();
                self.viewer_request = None;
            }
        }
        let Some(path) = self.path.as_deref() else {
            return;
        };
        if self.pending.is_none() && self.details.is_none() {
            self.pending = Some((path.to_owned(), load_details(context, path.to_owned())));
        }

        let available_height = context.content_rect().height() - 40.0;
        let mut open_viewer = false;
        let closed = self
            .dialog
            .show(context, egui::Id::unique("image_details"), true, |ui| {
                dialog::set_width(ui, 490.0);
                // The initial loading indicator is much shorter than the eventual preview.
                // Let the scroll area grow to fit the window once the file arrives.
                ui.set_max_height(available_height - 20.0);
                let title = match self.source {
                    Source::Original => 273,
                    Source::Result => 274,
                };
                dialog::header(ui, catalog, Glyph::Photo, title);
                egui::ScrollArea::vertical()
                    .id_salt(path)
                    .max_height((available_height - 76.0).max(60.0))
                    .show(ui, |ui| match &self.details {
                        Some(Ok(details)) => {
                            open_viewer = show_properties(
                                ui,
                                catalog,
                                path,
                                details,
                                self.preview.as_ref(),
                                (available_height - 362.0).clamp(58.0, 225.0),
                                self.viewer_request.is_some(),
                            );
                            if let Some(error) = &self.viewer_failure {
                                show_error(ui, catalog, error);
                            }
                            ui.add_space(4.0);
                            exif_section(
                                ui,
                                catalog,
                                path,
                                details.image.as_ref().ok(),
                                &mut self.exif_expanded,
                            );
                        }
                        Some(Err(error)) => show_error(ui, catalog, error),
                        None => {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().color(theme::CONVERT_ACCENT));
                                ui.label(catalog.text(195));
                            });
                        }
                    });
                None
            });
        if open_viewer && self.viewer_request.is_none() {
            self.viewer_request = Some(jobs::open_image(context, path.to_owned()));
            self.viewer_failure = None;
        }
        if closed.is_some() {
            self.path = None;
            self.pending = None;
            self.details = None;
            self.preview = None;
            self.viewer_request = None;
            self.viewer_failure = None;
        }
    }
}

fn load_details(context: &Context, path: PathBuf) -> Receiver<DetailsResult> {
    let context = context.clone();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let result = fs::metadata(&path)
            .map_err(|error| Failure {
                label: 59,
                detail: error.to_string(),
            })
            .map(|metadata| {
                let image = if metadata.len() > MAX_INPUT_BYTES {
                    Err(Failure::from(tenka_core::Error::Limits))
                } else {
                    jobs::read_image(&path)
                        .and_then(|bytes| tenka_core::inspect_image(&bytes).map_err(Failure::from))
                };
                FileDetails { metadata, image }
            });
        if send.send(result).is_ok() {
            context.request_repaint();
        }
    });
    receive
}

fn show_properties(
    ui: &mut Ui,
    catalog: &Catalog,
    path: &Path,
    details: &FileDetails,
    preview: Option<&TextureHandle>,
    preview_height: f32,
    opening: bool,
) -> bool {
    let open_viewer = ui
        .vertical_centered(|ui| {
            if let Some(preview) = preview {
                let response = ui.add(
                    egui::Image::new(preview)
                        .corner_radius(9)
                        .max_height(preview_height)
                        .max_width(410.0)
                        .sense(if opening {
                            egui::Sense::hover()
                        } else {
                            egui::Sense::click()
                        }),
                );
                if opening {
                    response.on_hover_cursor(egui::CursorIcon::Wait);
                    ui.label(catalog.text(345));
                    false
                } else {
                    theme::focus_ring(ui, &response, 9);
                    let keyboard =
                        response.clicked() && !response.clicked_by(egui::PointerButton::Primary);
                    response
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(catalog.text(199))
                        .double_clicked()
                        || keyboard
                }
            } else {
                ui.weak(catalog.text(193));
                false
            }
        })
        .inner;
    ui.vertical_centered(|ui| {
        ui.add_space(3.0);
        ui.add(egui::Label::new(theme::text(display_name(ui, path), 16.0, 600.0)).truncate())
            .on_hover_text(display_path(ui, path));
        ui.add_space(5.0);
    });

    let extension = path.extension().map(|value| value.to_string_lossy());
    let image = details.image.as_ref().ok();
    let size = catalog.file_size(details.metadata.len());
    let dimensions = image
        .and_then(|image| image.dimensions)
        .map(|(width, height)| format!("{width} × {height}"));
    let format = image.and_then(|image| image.format.as_deref());
    let created = details.metadata.created().ok().and_then(file_date);
    let modified = details.metadata.modified().ok().and_then(file_date);
    dialog::card(ui).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (label, value) in [
            (186, Some(size)),
            (187, dimensions),
            (188, format.map(str::to_owned)),
            (197, extension.as_ref().map(|value| format!(".{value}"))),
            (189, created),
            (190, modified),
        ] {
            dialog::row(ui, catalog.text(label), |ui| {
                let text = value.as_deref().unwrap_or("—");
                ui.add(egui::Label::new(theme::text(text, 14.0, 540.0)).truncate())
                    .on_hover_text(text);
            });
        }
    });
    if let Some(extension) = extension.as_deref()
        && let Some(image) = image
        && !image.extensions.is_empty()
        && !image
            .extensions
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    {
        ui.colored_label(ui.visuals().warn_fg_color, catalog.text(192));
    }
    if let Err(error) = &details.image {
        show_error(ui, catalog, error);
    }
    open_viewer
}

fn exif_section(
    ui: &mut Ui,
    catalog: &Catalog,
    path: &Path,
    image: Option<&ImageDetails>,
    expanded: &mut bool,
) {
    dialog::card(ui).show(ui, |ui| {
        let width = ui.available_width();
        let standard_width = ui.spacing().interact_size.x;
        ui.spacing_mut().interact_size.x = width;
        let exif = egui::CollapsingHeader::new(theme::text(catalog.text(191), 14.0, 600.0))
            .id_salt(path)
            .icon(|ui, open, response| {
                let rot = egui::emath::Rot2::from_angle((open - 1.0) * std::f32::consts::FRAC_PI_2);
                let points = [
                    egui::vec2(-4.0, -2.0),
                    egui::vec2(0.0, 2.0),
                    egui::vec2(4.0, -2.0),
                ];
                let color = ui.style().interact(response).text_color();
                ui.painter().line(
                    points.map(|v| response.rect.center() + rot * v).into(),
                    egui::Stroke::new(1.5, color),
                );
            })
            .show_unindented(ui, |ui| {
                ui.spacing_mut().interact_size.x = standard_width;
                show_exif(ui, catalog, image);
            });

        // Reveal the first rows once the disclosure has its final height.
        // Leave subsequent wheel scrolling entirely under the user's control.
        if exif.fully_open()
            && !*expanded
            && let Some(body) = &exif.body_response
        {
            let first_rows = body
                .rect
                .with_max_y(body.rect.bottom().min(body.rect.top() + 96.0));
            ui.scroll_to_rect(exif.header_response.rect.union(first_rows), None);
        }
        *expanded = exif.fully_open();
    });
}

fn show_exif(ui: &mut Ui, catalog: &Catalog, image: Option<&ImageDetails>) {
    let Some(image) = image else {
        ui.weak(catalog.text(344));
        return;
    };
    if !image.exif.is_empty() {
        ui.add_space(6.0);
        let p = Palette::new(ui);
        egui::Grid::new("image_exif")
            .num_columns(2)
            .max_col_width((ui.available_width() - 16.0) * 0.5)
            .spacing(egui::vec2(16.0, 8.0))
            .striped(false)
            .show(ui, |ui| {
                for (tag, value) in &image.exif {
                    ui.label(theme::text(tag, 13.0, 490.0).color(p.muted));
                    ui.label(theme::text(value, 13.0, 540.0).color(p.ink));
                    ui.end_row();
                }
            });
    } else {
        ui.weak(catalog.text(194));
    }
}

fn file_date(date: SystemTime) -> Option<String> {
    let nanos = match date.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos() as i128,
        Err(error) => -(error.duration().as_nanos() as i128),
    };
    let date = time::OffsetDateTime::from_unix_timestamp_nanos(nanos).ok()?;
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        date.year(),
        date.month() as u8,
        date.day(),
        date.hour(),
        date.minute(),
        date.second(),
    ))
}

fn show_error(ui: &mut Ui, catalog: &Catalog, error: &Failure) {
    ui.colored_label(ui.visuals().error_fg_color, error.summary(catalog))
        .on_hover_text(error.description(catalog));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_files_releases_the_old_details_request() {
        let mut card = ImageInfo::default();
        let old = PathBuf::from("first.jpg");
        card.open(old.clone(), Source::Original);
        let (send, receive) = mpsc::channel();
        card.pending = Some((old, receive));
        card.open(PathBuf::from("second.webp"), Source::Result);
        assert!(card.pending.is_none());
        assert!(card.is_open());
        assert!(
            send.send(Err(Failure {
                label: 196,
                detail: String::new()
            }))
            .is_err()
        );
    }

    #[test]
    fn unreadable_metadata_is_not_reported_as_missing() {
        let context = Context::default();
        let catalog = Catalog::new("ru");
        let output = crate::tests::render_ui(&context, Default::default(), |ui| {
            show_exif(ui, &catalog, None);
        });
        assert!(crate::tests::text_position(&output, catalog.text(344)).is_some());
        assert!(crate::tests::text_position(&output, catalog.text(194)).is_none());
    }

    #[test]
    fn opening_the_image_requires_a_double_click_on_the_preview() {
        let context = Context::default();
        let catalog = Catalog::new("en");
        let file = tempfile::NamedTempFile::new().unwrap();
        let details = FileDetails {
            metadata: file.as_file().metadata().unwrap(),
            image: Ok(ImageDetails {
                format: Some("PNG".into()),
                extensions: &["png"],
                dimensions: Some((128, 128)),
                preview: None,
                exif: Vec::new(),
            }),
        };
        let preview = context.load_texture(
            "test_double_click",
            ColorImage::filled([128, 128], egui::Color32::WHITE),
            TextureOptions::LINEAR,
        );
        let render = |time, events, opening| {
            let mut open = false;
            let output = crate::tests::render_ui(
                &context,
                egui::RawInput {
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    open = show_properties(
                        ui,
                        &catalog,
                        file.path(),
                        &details,
                        Some(&preview),
                        128.0,
                        opening,
                    );
                },
            );
            (open, output)
        };
        let (_, output) = render(0.0, Vec::new(), false);
        let preview_center = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.brush.is_some() => Some(rect.rect.center()),
                _ => None,
            })
            .unwrap();
        assert!(!render(0.1, crate::tests::click(preview_center), false).0);
        assert!(render(0.2, crate::tests::click(preview_center), false).0);
        assert!(!render(1.0, crate::tests::click(preview_center), true).0);
        let (open, output) = render(1.1, crate::tests::click(preview_center), true);
        assert!(!open);
        assert!(crate::tests::text_position(&output, catalog.text(345)).is_some());
    }

    #[test]
    fn result_properties_replace_the_loading_row_even_in_a_small_window() {
        let context = Context::default();
        theme::install_fonts(&context);
        let catalog = Catalog::new("ru");
        let file = tempfile::NamedTempFile::new().unwrap();
        let path = file.path().to_owned();
        let (send, receive) = mpsc::channel();
        let mut card = ImageInfo::default();
        card.open(path.clone(), Source::Result);
        card.pending = Some((path, receive));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, crate::window_size::MIN_SIZE);
        let mut render = |events| {
            crate::tests::render_ui(
                &context,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| card.show(ui.ctx(), &catalog),
            )
        };
        for _ in 0..24 {
            render(Vec::new());
        }
        assert!(crate::tests::text_position(&render(Vec::new()), catalog.text(195)).is_some());
        send.send(Ok(FileDetails {
            metadata: file.as_file().metadata().unwrap(),
            image: Ok(tenka_core::inspect_image(crate::APP_ICON).unwrap()),
        }))
        .unwrap();
        for _ in 0..3 {
            render(Vec::new());
        }
        let output = render(Vec::new());
        for id in [274, 186, 189, 190, 191] {
            let label = catalog.text(id);
            let pos =
                crate::tests::text_position(&output, label).unwrap_or_else(|| panic!("{label}"));
            assert!(screen.contains(pos), "{label}");
        }
        assert!(crate::tests::text_position(&output, catalog.text(273)).is_none());

        let header = crate::tests::text_position(&output, catalog.text(191)).unwrap();
        render(crate::tests::click(header));
        for _ in 0..30 {
            render(Vec::new());
        }
        let open = render(Vec::new());
        for id in [191, 194] {
            let text = catalog.text(id);
            let pos = crate::tests::text_position(&open, text).unwrap_or_else(|| panic!("{text}"));
            assert!(screen.contains(pos), "{text}");
        }
    }

    #[test]
    fn preview_and_last_file_date_are_visible_before_expanding_exif() {
        let context = Context::default();
        let catalog = Catalog::new("en");
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut card = ImageInfo {
            path: Some(file.path().to_owned()),
            details: Some(Ok(FileDetails {
                metadata: file.as_file().metadata().unwrap(),
                image: Ok(ImageDetails {
                    format: Some("JPEG".into()),
                    extensions: &["jpg", "jpeg"],
                    dimensions: Some((384, 384)),
                    preview: None,
                    exif: vec![("Camera model".into(), "Example camera".into())],
                }),
            })),
            preview: Some(context.load_texture(
                "test_preview",
                ColorImage::filled([384, 384], egui::Color32::WHITE),
                TextureOptions::LINEAR,
            )),
            ..Default::default()
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, crate::MAIN_WINDOW_SIZE);
        let mut render = |events| {
            crate::tests::render_ui(
                &context,
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| card.show(ui.ctx(), &catalog),
            )
        };
        for _ in 0..24 {
            render(Vec::new());
        }
        let output = render(Vec::new());
        let visible = |label: &str| {
            output.shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    let center = text.pos + text.galley.rect.center().to_vec2();
                    shape.clip_rect.contains(center) && screen.contains(center)
                }
                _ => false,
            })
        };
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Rect(rect) if rect.brush.is_some()
                && rect.rect.height() >= 200.0 && screen.contains_rect(rect.rect)
        )));
        assert!(visible("Original details"));
        assert!(visible("Created"));
        assert!(visible("Modified"));
        assert!(visible("EXIF data"));
        assert!(!visible("Image information"));
        assert!(!visible("Camera model"));
        let exif = crate::tests::text_position(&output, "EXIF data").unwrap();
        render(crate::tests::click(exif));
        for _ in 0..15 {
            render(Vec::new());
        }
        let expanded = render(Vec::new());
        assert!(crate::tests::text_position(&expanded, "Example camera").is_some());
        render(crate::tests::click(egui::pos2(5.0, 5.0)));
        let closing = render(Vec::new());
        assert!(crate::tests::text_position(&closing, "Original details").is_some());
        for _ in 0..24 {
            render(Vec::new());
        }
        assert!(card.path.is_none());
    }
}
