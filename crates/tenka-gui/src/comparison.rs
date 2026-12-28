use std::{
    io::{self, BufRead},
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use eframe::egui::{
    self, Align2, Color32, Context, FontId, IconData, Label, PointerButton, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, TextureFilter, TextureHandle, TextureOptions, ThemePreference, Ui,
    Vec2, pos2, vec2,
};

use crate::{
    ADD_IMAGES_SIZE, DROP_AREA_SIDE_MARGIN, add_images_button, app_title, display_name,
    display_path, empty_drop_area,
    file_drop::take_dropped_paths,
    file_name,
    jobs::{self, ComparisonPixels, Failure},
    language::Catalog,
    theme::SystemTheme,
};

pub const TITLE_CASE_ENV: &str = "TENKA_COMPARE_UPPERCASE_TITLE";

pub fn title_case_code(uppercase: bool) -> &'static str {
    if uppercase { "1" } else { "0" }
}

fn window_title(catalog: &Catalog, uppercase: bool) -> String {
    format!("{} — {}", app_title(uppercase), catalog.text(99))
}

struct Preferences {
    language: &'static str,
    theme: ThemePreference,
    uppercase: bool,
}

impl Preferences {
    fn parse(line: &str) -> Option<Self> {
        let mut fields = line.split_ascii_whitespace();
        let language = match fields.next()? {
            "en" => "en",
            "ru" => "ru",
            "system" => "system",
            _ => return None,
        };
        let theme = match fields.next()? {
            "light" => ThemePreference::Light,
            "dark" => ThemePreference::Dark,
            "system" => ThemePreference::System,
            _ => return None,
        };
        let uppercase = match fields.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        fields.next().is_none().then_some(Self {
            language,
            theme,
            uppercase,
        })
    }
}

fn listen_for_preferences(context: &Context) -> Receiver<Preferences> {
    let (send, receive) = mpsc::channel();
    let context = context.clone();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if let Some(preferences) = Preferences::parse(&line) {
                if send.send(preferences).is_err() {
                    break;
                }
                context.request_repaint();
            }
        }
    });
    receive
}

pub fn run(
    icon: IconData,
    language: &str,
    theme: ThemePreference,
    paths: Vec<PathBuf>,
) -> eframe::Result {
    let catalog = Catalog::new(language);
    let title_case = std::env::var(TITLE_CASE_ENV).ok();
    let title = window_title(
        &catalog,
        title_case.as_deref() == Some(title_case_code(true)),
    );
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(format!("{}.compare", crate::APP_ID))
            .with_icon(icon)
            .with_inner_size([1000.0, 680.0])
            .with_min_inner_size([320.0, 240.0])
            .with_maximized(true),
        window_builder: Some(Box::new(|window| window.with_app_id(crate::APP_ID))),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        &title,
        options,
        Box::new(move |creation| {
            creation.egui_ctx.set_theme(theme);
            crate::theme::apply_light_text_contrast(&creation.egui_ctx);
            let layout =
                crate::comparison_layout::Layout::load(creation.storage).unwrap_or_else(|error| {
                    eprintln!("[E254] {}\n{error}", catalog.text(254));
                    Default::default()
                });
            let mut comparison = Comparison {
                catalog,
                preferences: title_case.map(|_| listen_for_preferences(&creation.egui_ctx)),
                theme,
                system_theme: SystemTheme::new(&creation.egui_ctx),
                images: Vec::new(),
                next: 0,
                texture_bytes: 0,
                loading: None,
                picker: None,
                camera: Camera::default(),
                split: true,
                layout,
            };
            comparison.add(paths);
            Ok(Box::new(comparison))
        }),
    )
}

struct Comparison {
    catalog: Catalog,
    preferences: Option<Receiver<Preferences>>,
    theme: ThemePreference,
    system_theme: SystemTheme,
    images: Vec<Entry>,
    next: usize,
    texture_bytes: usize,
    loading: Option<Receiver<Result<ComparisonPixels, Failure>>>,
    picker: Option<Receiver<Vec<PathBuf>>>,
    camera: Camera,
    split: bool,
    layout: crate::comparison_layout::Layout,
}

struct Entry {
    path: PathBuf,
    view: EntryView,
}

enum EntryView {
    Pending,
    Image {
        size: Vec2,
        tiles: Vec<(Rect, TextureHandle)>,
    },
    Failed(Failure),
}

impl Comparison {
    fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.images.extend(paths.into_iter().map(|path| Entry {
            path,
            view: EntryView::Pending,
        }));
    }

    fn pick_images(&mut self, context: &Context) {
        if self.picker.is_some() {
            return;
        }
        self.picker = Some(jobs::pick_images(
            context,
            "JPEG / PNG / WebP / JPEG XL".into(),
            &["jpg", "jpeg", "png", "webp", "jxl"],
        ));
    }

    fn poll_picker(&mut self) {
        let Some(receiver) = &self.picker else {
            return;
        };
        match receiver.try_recv() {
            Ok(files) => {
                self.picker = None;
                self.add(files);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.picker = None,
        }
    }

    fn load_images(&mut self, context: &Context) {
        if let Some(receiver) = &self.loading {
            let entry = &mut self.images[self.next];
            entry.view = match receiver.try_recv() {
                Ok(Ok(image)) => {
                    let [width, height] = image.dimensions;
                    const BUDGET: usize = 512 * 1024 * 1024;
                    let bytes = width * height * 4;
                    if self.texture_bytes + bytes > BUDGET {
                        entry.view = EntryView::Failed(Failure {
                            label: 243,
                            detail: String::new(),
                        });
                        self.next += 1;
                        self.loading = None;
                        context.request_repaint();
                        return;
                    }
                    self.texture_bytes += bytes;
                    let tiles = image
                        .tiles
                        .into_iter()
                        .map(|(bounds, pixels)| {
                            let texture = context.load_texture(
                                file_name(&entry.path),
                                pixels,
                                TextureOptions {
                                    magnification: TextureFilter::Nearest,
                                    ..TextureOptions::LINEAR
                                },
                            );
                            (bounds, texture)
                        })
                        .collect();
                    EntryView::Image {
                        size: vec2(width as f32, height as f32),
                        tiles,
                    }
                }
                Ok(Err(error)) => EntryView::Failed(error),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => EntryView::Failed(Failure {
                    label: 207,
                    detail: String::new(),
                }),
            };
            self.next += 1;
            self.loading = None;
        }
        if let Some(entry) = self.images.get(self.next) {
            let max_texture_side = context.input(|input| input.max_texture_side).max(1);
            self.loading = Some(jobs::load_comparison(
                context,
                entry.path.clone(),
                max_texture_side,
            ));
        }
    }

    fn show_images(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        if self.images.is_empty() {
            let margin = f32::from(DROP_AREA_SIDE_MARGIN);
            let drop_area = Rect::from_min_max(
                area.min + vec2(margin, 15.0),
                area.max - Vec2::splat(margin),
            );
            if ui
                .scope_builder(egui::UiBuilder::new().max_rect(drop_area), |ui| {
                    empty_drop_area(
                        ui,
                        self.catalog.text(11),
                        self.catalog.text(8),
                        self.picker.is_none(),
                    )
                })
                .inner
                .clicked()
            {
                self.pick_images(ui.ctx());
            }
            return;
        }

        let cells = self.layout.cells(area, self.images.len(), false);
        let regions = cells
            .iter()
            .copied()
            .map(|cell| if self.split { cell } else { cell.shrink(1.0) })
            .collect::<Vec<_>>();

        for (index, (entry, &region)) in self.images.iter().zip(&regions).enumerate() {
            let EntryView::Image { size, .. } = &entry.view else {
                continue;
            };
            let frame = if self.split { area } else { region };
            let response = ui.interact(region, ui.scope_id().with(index), Sense::drag());
            let fitted = fit(*size, frame.size());
            if response.dragged_by(PointerButton::Primary) {
                self.camera.pan(response.drag_delta(), fitted);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if let Some(pointer) = response.hover_pos() {
                let scroll = ui.input(|input| input.smooth_scroll_delta().y);
                if scroll != 0.0 {
                    self.camera
                        .zoom_at(scroll, pointer - frame.center(), fitted);
                }
            }
        }

        for (index, (entry, &region)) in self.images.iter().zip(&regions).enumerate() {
            let painter = ui.painter().with_clip_rect(region);
            painter.rect_filled(region, 0, ui.visuals().extreme_bg_color);
            match &entry.view {
                EntryView::Image { size, tiles } => {
                    let frame = if self.split { area } else { region };
                    let image = self.camera.image_rect(frame, *size);
                    for (bounds, texture) in tiles {
                        let tile = Rect::from_min_max(
                            image.lerp_inside(bounds.min.to_vec2()),
                            image.lerp_inside(bounds.max.to_vec2()),
                        );
                        if tile.intersects(region) {
                            painter.image(
                                texture.id(),
                                tile,
                                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                    }
                }
                EntryView::Pending => {
                    egui::Spinner::new().paint_at(
                        ui,
                        Rect::from_center_size(region.center(), Vec2::splat(18.0)),
                    );
                }
                EntryView::Failed(error) => {
                    let color = ui.visuals().error_fg_color;
                    let message = painter.layout(
                        error.summary(&self.catalog),
                        FontId::proportional(14.0),
                        color,
                        (region.width() - 12.0).max(1.0),
                    );
                    let position =
                        Align2::CENTER_CENTER.align_size_within_rect(message.size(), region);
                    painter.galley(position.min.max(region.min), message, color);
                    ui.interact(region, ui.scope_id().with(index), Sense::hover())
                        .on_hover_text(error.description(&self.catalog));
                }
            }
        }

        self.layout.handles(ui, area, &cells);
        if self.split && regions.len() > 1 {
            let painter = ui.painter_at(area);
            for stroke in [
                Stroke::new(3.0_f32, Color32::BLACK),
                Stroke::new(1.0_f32, Color32::WHITE),
            ] {
                for region in &regions {
                    if region.left() > area.left() {
                        painter.vline(region.left(), region.y_range(), stroke);
                    }
                    if region.top() > area.top() {
                        painter.hline(region.x_range(), region.top(), stroke);
                    }
                }
            }
        }
    }

    fn show_captions(&self, ui: &mut Ui) {
        let count = self.images.len();
        if count == 0 {
            return;
        }
        let height = row_count(count) as f32 * 38.0;
        let panel_height = height.min((ui.available_height() / 2.0).max(38.0));
        egui::Panel::bottom("comparison_captions")
            .exact_size(panel_height)
            .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(0))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let (area, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), height),
                            Sense::hover(),
                        );
                        for (entry, cell) in
                            self.images.iter().zip(self.layout.cells(area, count, true))
                        {
                            ui.put(
                                cell.shrink2(vec2(6.0, 0.0)),
                                Label::new(RichText::new(display_name(ui, &entry.path)).size(26.0))
                                    .truncate(),
                            )
                            .on_hover_text(display_path(ui, &entry.path));
                        }
                    });
            });
    }
}

impl eframe::App for Comparison {
    fn persist_egui_memory(&self) -> bool {
        // Keep the old comparison storage read-only while other windows may still use it.
        false
    }

    fn save(&mut self, _: &mut dyn eframe::Storage) {
        if let Err(error) = self.layout.save() {
            eprintln!("[E253] {}\n{error}", self.catalog.text(253));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let context = &ui.ctx().clone();
        if let Some(preferences) = self
            .preferences
            .as_ref()
            .and_then(|changes| changes.try_iter().last())
        {
            self.catalog = Catalog::new(preferences.language);
            self.theme = preferences.theme;
            context.send_viewport_cmd(egui::ViewportCommand::Title(window_title(
                &self.catalog,
                preferences.uppercase,
            )));
        }
        self.system_theme.apply(context, self.theme);
        self.poll_picker();
        self.add(take_dropped_paths(context));
        egui::Panel::top("comparison_controls").show(ui, |ui| {
            let (controls, _) = ui.allocate_exact_size(
                vec2(ui.available_width(), ADD_IMAGES_SIZE.y),
                Sense::hover(),
            );
            let mode = Rect::from_center_size(controls.center(), vec2(76.0, ADD_IMAGES_SIZE.y));
            if ui
                .put(mode, egui::Button::new(self.catalog.text(110)))
                .on_hover_text(self.catalog.text(if self.split { 104 } else { 123 }))
                .clicked()
            {
                self.split = !self.split;
            }
            if !self.images.is_empty()
                && ui
                    .put(
                        Rect::from_min_size(controls.min, ADD_IMAGES_SIZE),
                        |ui: &mut Ui| {
                            add_images_button(ui, self.catalog.text(8), self.picker.is_none())
                        },
                    )
                    .clicked()
            {
                self.pick_images(context);
            }
            if !self.images.is_empty()
                && ui
                    .put(
                        Rect::from_min_size(
                            controls.right_top() - vec2(100.0, 0.0),
                            vec2(100.0, ADD_IMAGES_SIZE.y),
                        ),
                        egui::Button::new(self.catalog.text(23)),
                    )
                    .clicked()
            {
                self.images.clear();
                self.texture_bytes = 0;
                self.next = 0;
                self.loading = None;
                self.camera = Camera::default();
            }
        });
        self.load_images(context);
        self.show_captions(ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(0))
            .show(ui, |ui| self.show_images(ui));
    }
}

pub(super) fn row_count(count: usize) -> usize {
    let columns = count.div_ceil(count.isqrt());
    count.div_ceil(columns)
}

fn fit(image: Vec2, area: Vec2) -> Vec2 {
    image * (area.x / image.x).min(area.y / image.y)
}

struct Camera {
    center: Vec2,
    zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            center: Vec2::splat(0.5),
            zoom: 1.0,
        }
    }
}

impl Camera {
    fn image_rect(&self, area: Rect, size: Vec2) -> Rect {
        let span = fit(size, area.size()) * self.zoom;
        Rect::from_min_size(area.center() - self.center * span, span)
    }

    fn zoom_at(&mut self, scroll: f32, pointer_offset: Vec2, fitted: Vec2) {
        if fitted.x <= 0.0 || fitted.y <= 0.0 || !fitted.is_finite() {
            return;
        }
        let factor = (scroll * 0.01).clamp(-1.0, 1.0).exp();
        let zoom = (self.zoom * factor).clamp(1.0, 1024.0);
        let anchor = self.center + pointer_offset / (fitted * self.zoom);
        let next = anchor - pointer_offset / (fitted * zoom);
        if next.is_finite() {
            self.center = next.clamp(Vec2::ZERO, Vec2::splat(1.0));
            self.zoom = zoom;
        }
    }

    fn pan(&mut self, delta: Vec2, fitted: Vec2) {
        if fitted.x <= 0.0 || fitted.y <= 0.0 || !fitted.is_finite() {
            return;
        }
        let next = self.center - delta / (fitted * self.zoom);
        if next.is_finite() {
            self.center = next.clamp(Vec2::ZERO, Vec2::splat(1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_comparison_wraps_errors_and_keeps_complete_hover_text() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(320.0, 240.0));
        for (locale, theme, scale) in [
            ("ru", ThemePreference::Dark, 1.5),
            ("en", ThemePreference::Light, 1.0),
        ] {
            let context = Context::default();
            context.set_theme(theme);
            context.set_pixels_per_point(scale);
            let catalog = Catalog::new(locale);
            let error = Failure {
                label: 243,
                detail: String::new(),
            };
            let summary = error.summary(&catalog);
            assert_eq!(error.description(&catalog), summary);
            let mut view = Comparison {
                catalog,
                theme,
                preferences: None,
                system_theme: SystemTheme::new(&context),
                images: Vec::new(),
                next: 0,
                texture_bytes: 0,
                loading: None,
                picker: None,
                camera: Camera::default(),
                split: true,
                layout: Default::default(),
            };
            view.add(["画像.jpg", "Фото.jpg", "图片.png"].map(PathBuf::from));
            view.images[0].view = EntryView::Failed(error);
            let frame = crate::tests::render_ui(
                &context,
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    view.show_captions(ui);
                    egui::CentralPanel::default().show(ui, |ui| view.show_images(ui));
                },
            );
            let message = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == summary => Some((s.clip_rect, t)),
                    _ => None,
                })
                .unwrap();
            assert!(message.1.galley.rows.len() > 1);
            assert!(message.0.contains(message.1.pos));
            assert!(message.1.galley.size().x <= message.0.width() + 1.0);
        }
    }

    #[test]
    fn comparison_preferences_apply_one_complete_update() {
        let settings = Preferences::parse("ru dark 1").unwrap();
        assert_eq!(settings.language, "ru");
        assert_eq!(settings.theme, ThemePreference::Dark);
        assert!(settings.uppercase);
        assert!(Preferences::parse("system light").is_none());
        assert!(Preferences::parse("en system 0 extra").is_none());
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor_and_pan_matches_different_resolutions() {
        let mut camera = Camera::default();
        let first = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        let second = first.translate(vec2(400.0, 0.0));
        let original = vec2(1600.0, 900.0);
        let resized = vec2(800.0, 450.0);
        let anchor = vec2(0.7, 0.3);
        let pointer = camera.image_rect(first, original).lerp_inside(anchor);
        let other_pointer = camera.image_rect(second, resized).lerp_inside(anchor);
        let fit = fit(original, first.size());

        camera.zoom_at(40.0, pointer - first.center(), fit);
        assert!(
            camera
                .image_rect(first, original)
                .lerp_inside(anchor)
                .distance(pointer)
                < 0.01
        );
        assert!(
            camera
                .image_rect(second, resized)
                .lerp_inside(anchor)
                .distance(other_pointer)
                < 0.01
        );
        let drag = vec2(-20.0, 10.0);
        camera.pan(drag, fit);
        assert!(
            camera
                .image_rect(first, original)
                .lerp_inside(anchor)
                .distance(pointer + drag)
                < 0.01
        );
        assert!(
            camera
                .image_rect(second, resized)
                .lerp_inside(anchor)
                .distance(other_pointer + drag)
                < 0.01
        );
    }

    #[test]
    fn camera_ignores_degenerate_viewport_sizes_without_nan() {
        let mut camera = Camera::default();
        camera.zoom_at(20.0, vec2(10.0, 10.0), Vec2::ZERO);
        camera.pan(vec2(5.0, -5.0), Vec2::ZERO);
        assert!(camera.center.is_finite());
        assert_eq!(camera.center, Vec2::splat(0.5));
        assert_eq!(camera.zoom, 1.0);
    }
}
