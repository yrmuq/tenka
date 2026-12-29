use std::{
    collections::HashSet,
    io::{self, BufRead},
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use eframe::egui::{
    self, Align2, Button, Color32, Context, CursorIcon, FontId, IconData, Label, PointerButton,
    Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextureFilter, TextureHandle,
    TextureOptions, ThemePreference, Ui, UiBuilder, Vec2, pos2, vec2,
};

use crate::{
    app_title, chrome, display_name, display_path,
    file_drop::take_dropped_paths,
    file_name,
    icons::{self, Glyph},
    jobs::{self, ComparisonPixels, Failure},
    language::Catalog,
    theme::{self, SystemTheme},
    workspace::{Action, Palette, action, label, line, segments},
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
    let uppercase = title_case.as_deref() == Some(title_case_code(true));
    let title = window_title(&catalog, uppercase);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(format!("{}.compare", crate::APP_ID))
            .with_icon(icon)
            .with_decorations(false)
            .with_transparent(true)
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
            #[cfg(target_os = "linux")]
            crate::window_shape::install(creation);
            #[cfg(target_os = "linux")]
            crate::file_drop::install(creation);
            let mut comparison = Comparison::new(&creation.egui_ctx, catalog, theme, uppercase);
            match crate::comparison_layout::Layout::load(creation.storage) {
                Ok(layout) => comparison.layout = layout,
                Err(error) => comparison.layout_error(254, error),
            }
            comparison.preferences = title_case.map(|_| listen_for_preferences(&creation.egui_ctx));
            comparison.add(paths);
            Ok(Box::new(comparison))
        }),
    )
}

struct Comparison {
    catalog: Catalog,
    uppercase: bool,
    preferences: Option<Receiver<Preferences>>,
    theme: ThemePreference,
    system_theme: SystemTheme,
    images: Vec<Entry>,
    next: usize,
    texture_bytes: usize,
    loading: Option<Receiver<Result<ComparisonPixels, Failure>>>,
    picker: Option<jobs::Picker<Vec<PathBuf>>>,
    failure: Option<Failure>,
    skipped_duplicates: bool,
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
        bytes: usize,
        tiles: Vec<(Rect, TextureHandle)>,
    },
    Failed(Failure),
}

impl Comparison {
    fn new(context: &Context, catalog: Catalog, theme: ThemePreference, uppercase: bool) -> Self {
        theme::install_fonts(context);
        context.set_theme(theme);
        Self {
            catalog,
            uppercase,
            theme,
            preferences: None,
            system_theme: SystemTheme::new(context),
            images: Vec::new(),
            next: 0,
            texture_bytes: 0,
            loading: None,
            picker: None,
            failure: None,
            skipped_duplicates: false,
            camera: Camera::default(),
            split: true,
            layout: Default::default(),
        }
    }

    fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut paths = paths.into_iter().peekable();
        if paths.peek().is_none() {
            return;
        }
        let mut known: HashSet<_> = self.images.iter().map(|e| e.path.clone()).collect();
        self.skipped_duplicates = false;
        for path in paths {
            if known.insert(path.clone()) {
                self.images.push(Entry {
                    path,
                    view: EntryView::Pending,
                });
            } else {
                self.skipped_duplicates = true;
            }
        }
    }

    fn remove(&mut self, index: usize) {
        let removed = self.images.remove(index);
        if let EntryView::Image { tiles, .. } = removed.view {
            self.texture_bytes -= tiles
                .iter()
                .map(|(_, texture)| texture.byte_size())
                .sum::<usize>();
        }
        // The outstanding receiver always belongs to the entry at next.
        if index < self.next {
            self.next -= 1;
        } else if index == self.next {
            self.loading = None;
        }
        if self.images.is_empty() {
            self.camera = Camera::default();
        }
        self.skipped_duplicates = false;
    }

    fn layout_error(&mut self, label: u16, error: io::Error) {
        let failure = Failure {
            label,
            detail: error.to_string(),
        };
        eprintln!("{}", failure.description(&self.catalog));
        self.failure = Some(failure);
    }

    fn save_layout(&mut self) {
        if let Err(error) = self.layout.save() {
            self.layout_error(253, error);
        }
    }

    fn pick_images(&mut self, context: &Context) {
        if self.picker.is_some() {
            return;
        }
        self.picker = Some(jobs::pick_images(
            context,
            self.catalog.text(304).into(),
            &["jpg", "jpeg", "png", "webp", "jxl"],
        ));
    }

    fn poll_picker(&mut self) {
        let Some(receiver) = &self.picker else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(jobs::picker_failure()),
        };
        self.picker = None;
        match result {
            Ok(files) => {
                if self.failure.as_ref().is_some_and(|e| e.label == 258) {
                    self.failure = None;
                }
                self.add(files);
            }
            Err(error) => self.failure = Some(error),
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
                        bytes: image.bytes,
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

    fn workspace(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let p = Palette::new(ui);
        let short = area.height() < 480.0;
        let edge = if short || area.width() < 680.0 {
            10.0
        } else {
            24.0
        };
        let (header, content) =
            area.split_top_bottom_at_y(area.top() + if short { 48.0 } else { 66.0 });
        ui.painter()
            .rect_filled(area, chrome::corner_radius(ui.ctx()), p.surface);
        ui.painter()
            .hline(area.x_range(), header.bottom(), Stroke::new(1.0, p.line));
        let title = chrome::title_bar(ui, header, &self.catalog);
        let wrap = !self.images.is_empty() && title.width() < 80.0;
        if !wrap {
            self.header(ui, title, edge);
        }
        let minimum = vec2(202.0, if wrap { 232.0 } else { 192.0 });
        if wrap || content.width() < minimum.x || content.height() < minimum.y {
            // Keyboard zoom can leave fewer logical points than the native minimum.
            let mut viewport = ui.new_child(UiBuilder::new().max_rect(content));
            viewport.shrink_clip_rect(content);
            ScrollArea::both()
                .auto_shrink([false, false])
                .show(&mut viewport, |ui| {
                    let (mut bounds, _) =
                        ui.allocate_exact_size(ui.available_size().max(minimum), Sense::hover());
                    if wrap {
                        let (actions, rest) = bounds.split_top_bottom_at_y(bounds.top() + 40.0);
                        self.header(
                            ui,
                            actions.with_max_x(actions.left() + area.width().max(80.0)),
                            edge,
                        );
                        bounds = rest;
                    }
                    self.content(ui, bounds, edge, short);
                });
        } else {
            self.content(ui, content, edge, short);
        }
        chrome::window_edges(ui, area, None);
    }

    fn content(&mut self, ui: &mut Ui, content: Rect, edge: f32, short: bool) {
        let mut content = content.shrink2(vec2(edge, 0.0));
        let picking = self.picker.is_some() && !self.images.is_empty();
        if self.failure.is_some() || self.skipped_duplicates || picking {
            let (notice, rest) = content.split_top_bottom_at_y(content.top() + 32.0);
            let (text, dismiss) = notice.split_left_right_at_x(notice.right() - 28.0);
            let (message, hint, color) = if let Some(error) = &self.failure {
                (
                    error.summary(&self.catalog),
                    error.description(&self.catalog),
                    ui.visuals().error_fg_color,
                )
            } else {
                let message = self.catalog.text(if picking { 402 } else { 346 });
                (
                    message.to_owned(),
                    message.to_owned(),
                    Palette::new(ui).secondary,
                )
            };
            label(ui, text, theme::text(message, 13.0, 500.0).color(color)).on_hover_text(hint);
            if (!picking || self.failure.is_some())
                && ui
                    .place(dismiss, |ui: &mut Ui| {
                        icons::close(ui, self.catalog.text(142))
                    })
                    .clicked()
            {
                if self.failure.is_some() {
                    self.failure = None;
                } else {
                    self.skipped_duplicates = false;
                }
            }
            content = rest;
        }
        if self.images.is_empty() {
            self.empty(ui, content.shrink2(vec2(0.0, edge)));
        } else {
            let height = if content.width() < 278.0 {
                80.0
            } else if short {
                48.0
            } else {
                76.0
            };
            let (tools, canvas) = content.split_top_bottom_at_y(content.top() + height);
            self.toolbar(ui, tools);
            let row = if short { 38.0 } else { 66.0 };
            let rows = row_count(self.images.len()) as f32;
            let visible = (canvas.height() / (3.0 * row)).floor().max(1.0).min(rows);
            let (preview, captions) = canvas.split_top_bottom_at_y(canvas.bottom() - visible * row);
            let bounds = self.show_images(ui, preview);
            self.show_captions(ui, captions, row, bounds);
        }
    }

    fn header(&mut self, ui: &mut Ui, mut bar: Rect, edge: f32) {
        let p = Palette::new(ui);
        let y = bar.center().y;
        if !self.images.is_empty() {
            ui.painter().vline(
                bar.right() - 3.0,
                y - 11.0..=y + 11.0,
                Stroke::new(1.0, p.line),
            );
            let small = bar.width() < 502.0;
            let narrow = bar.width() < 110.0;
            let height = if bar.height() < 60.0 { 32.0 } else { 40.0 };
            if !small {
                bar.max.x -= 9.0;
            }
            let mut button = |ui: &mut Ui, kind, glyph, id, enabled| {
                let w = if narrow {
                    30.0
                } else if small {
                    34.0
                } else {
                    116.0
                };
                bar.max.x -= w + if narrow { 6.0 } else { 9.0 };
                let rect =
                    Rect::from_min_size(pos2(bar.right(), y - height * 0.5), vec2(w, height));
                let title = self.catalog.text(id);
                if small {
                    let response = ui.place(rect, |ui: &mut Ui| {
                        ui.add_enabled(
                            enabled,
                            Button::new("").corner_radius(8).frame_when_inactive(false),
                        )
                    });
                    icons::draw(
                        ui,
                        rect.center(),
                        glyph,
                        if enabled { p.ink } else { p.muted },
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, enabled, title)
                    });
                    theme::focus_ring(ui, &response, 8);
                    response
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(title)
                        .clicked()
                } else {
                    action(ui, rect, kind, title, enabled).clicked()
                }
            };
            let add = button(ui, Action::Import, Glyph::Plus, 269, self.picker.is_none());
            if button(ui, Action::Clear, Glyph::Trash, 23, self.picker.is_none()) {
                self.images.clear();
                self.texture_bytes = 0;
                self.next = 0;
                self.loading = None;
                self.camera = Camera::default();
                self.skipped_duplicates = false;
            }
            if add {
                self.pick_images(ui.ctx());
            }
        }
        let Some(right) = chrome::brand(
            ui,
            bar.with_min_x(bar.left() + edge),
            app_title(self.uppercase),
        ) else {
            return;
        };
        let painter = ui.painter_at(bar);
        if bar.right() - right > 166.0 {
            let x = right + 19.0;
            painter.vline(x, y - 11.0..=y + 11.0, Stroke::new(1.0, p.line));
            painter.text(
                pos2(x + 19.0, y),
                Align2::LEFT_CENTER,
                self.catalog.text(109),
                FontId::new(18.0, theme::heading()),
                p.muted,
            );
        }
    }

    fn empty(&mut self, ui: &mut Ui, area: Rect) {
        if crate::workspace::drop_target(
            ui,
            area,
            self.catalog.text(if self.picker.is_some() {
                402
            } else if crate::file_drop::supported(ui.ctx()) {
                305
            } else {
                341
            }),
            self.catalog.text(304),
            self.catalog.text(151),
            self.picker.is_none(),
            false,
        ) {
            self.pick_images(ui.ctx());
        }
    }

    fn ready(&self) -> usize {
        self.images
            .iter()
            .filter(|entry| matches!(entry.view, EntryView::Image { .. }))
            .count()
    }

    fn toolbar(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let ready = self.ready();
        if ready == 0 {
            let text = self.catalog.text(if self.next < self.images.len() {
                195
            } else {
                343
            });
            label(ui, area, theme::text(text, 13.0, 490.0).color(p.muted)).on_hover_text(text);
            return;
        }
        let stacked = area.width() < 278.0;
        let height = if stacked || area.height() < 60.0 {
            36.0
        } else {
            42.0
        };
        let y = if stacked {
            area.top() + 2.0
        } else {
            area.center().y - height * 0.5
        };
        let zoom_width = if area.width() < 390.0 { 118.0 } else { 148.0 };
        let mode_width = if stacked {
            area.width()
        } else {
            (area.width() - zoom_width - 8.0).clamp(152.0, 224.0)
        };
        let mode = Rect::from_min_size(pos2(area.left(), y), vec2(mode_width, height));
        if ready == 1 {
            let hint = self.catalog.text(if self.next < self.images.len() {
                195
            } else {
                340
            });
            label(ui, mode, theme::text(hint, 13.0, 490.0).color(p.secondary)).on_hover_text(hint);
        } else {
            let choices = [
                (true, self.catalog.text(104), self.catalog.text(306)),
                (false, self.catalog.text(123), self.catalog.text(123)),
            ];
            segments(ui, mode, &mut self.split, &choices, true);
        }
        let zoom = if stacked {
            mode.translate(vec2(0.0, height + 4.0))
        } else {
            Rect::from_min_size(pos2(area.right() - zoom_width, y), vec2(zoom_width, height))
        };
        let hint = self.catalog.text(307);
        if zoom.left() - mode.right() > 466.0 {
            let center = area
                .with_min_x(mode.right() + 15.0)
                .with_max_x(zoom.left() - 15.0);
            ui.place(
                center,
                Label::new(RichText::new(hint).color(p.muted).size(13.0)).truncate(),
            );
        }
        ui.painter()
            .rect_stroke(zoom, 10, Stroke::new(1.0, p.line), StrokeKind::Inside);
        let inner = zoom.shrink(4.0);
        let width = if zoom_width < 140.0 { 26.0 } else { 32.0 };
        let (less, rest) = inner.split_left_right_at_x(inner.left() + width);
        let (fit, more) = rest.split_left_right_at_x(inner.right() - width);
        let button = |ui: &mut Ui, rect, text: &str, size, id, enabled| {
            let title = self.catalog.text(id);
            let response = ui.place(rect, |ui: &mut Ui| {
                ui.spacing_mut().button_padding = Vec2::ZERO;
                let text = RichText::new(text)
                    .size(size)
                    .color(p.ink)
                    .family(theme::medium());
                ui.add_enabled(
                    enabled,
                    Button::new(text)
                        .corner_radius(6)
                        .frame_when_inactive(false),
                )
            });
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, title));
            theme::focus_ring(ui, &response, 6);
            response
                .on_hover_text(title)
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
        };
        let scale = format!("{:.2}", self.camera.zoom);
        let scale = scale
            .trim_end_matches('0')
            .trim_end_matches('.')
            .replace('.', self.catalog.text(120));
        if button(ui, less, "−", 18.0, 301, self.camera.zoom > 1.0) {
            self.camera.zoom = (self.camera.zoom / 1.25).max(1.0);
        }
        if button(ui, fit, &format!("{scale}×"), 13.0, 303, true) {
            self.camera = Camera::default();
        }
        if button(ui, more, "+", 18.0, 302, self.camera.zoom < 1024.0) {
            self.camera.zoom = (self.camera.zoom * 1.25).min(1024.0);
        }
    }

    fn split_bounds(&self, area: Rect) -> Rect {
        // Keep every divider inside the part of the shared frame occupied by all images.
        self.images.iter().fold(area, |bounds, entry| {
            if let EntryView::Image { size, .. } = &entry.view {
                bounds.intersect(self.camera.image_rect(area, *size))
            } else {
                bounds
            }
        })
    }

    fn show_images(&mut self, ui: &mut Ui, area: Rect) -> Rect {
        let p = Palette::new(ui);
        let split = self.split && self.ready() >= 2;
        let bounds = if split { self.split_bounds(area) } else { area };
        let cells = self.layout.cells(bounds, self.images.len(), false);
        let regions = cells
            .iter()
            .copied()
            .map(|cell| {
                if split {
                    extend_outer_edges(cell, bounds, area)
                } else {
                    cell.shrink(3.0_f32.min(cell.width().min(cell.height()) * 0.1))
                }
            })
            .collect::<Vec<_>>();

        for (index, (entry, &region)) in self.images.iter().zip(&regions).enumerate() {
            let EntryView::Image { size, .. } = &entry.view else {
                continue;
            };
            let frame = if split { area } else { region };
            let response = ui
                .interact(region, ui.scope_id().with(index), Sense::drag())
                .on_hover_cursor(CursorIcon::Grab);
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
            painter.rect_filled(region, 0, p.subtle);
            match &entry.view {
                EntryView::Image { size, tiles, .. } => {
                    let frame = if split { area } else { region };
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
                    egui::Spinner::new().color(theme::CONVERT_ACCENT).paint_at(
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

        if self
            .layout
            .handles(ui, bounds, &cells, split, self.catalog.text(306))
        {
            self.save_layout();
            ui.ctx().request_repaint();
        }
        bounds
    }

    fn show_captions(&mut self, ui: &mut Ui, area: Rect, row: f32, columns: Rect) {
        let p = Palette::new(ui);
        let mut remove = None;
        // A very thin split may not have room for even the remove button.
        let count = self.images.len();
        let stacked = self
            .layout
            .cells(columns, count, true)
            .into_iter()
            .any(|cell| extend_outer_edges(cell, columns, area).width() < 60.0);
        let rows = if stacked { count } else { row_count(count) };
        let mut list = ui.new_child(UiBuilder::new().max_rect(area));
        list.set_clip_rect(area.intersect(ui.clip_rect()));
        list.spacing_mut().scroll = egui::style::ScrollStyle::floating();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .show(&mut list, |ui| {
                let (bounds, _) =
                    ui.allocate_exact_size(vec2(area.width(), row * rows as f32), Sense::hover());
                let columns = bounds
                    .with_min_x(columns.left())
                    .with_max_x(columns.right());
                let cells = self.layout.cells(columns, count, true);
                for (i, (entry, cell)) in self.images.iter().zip(cells).enumerate() {
                    let cell = if stacked {
                        line(bounds, bounds.top() + i as f32 * row, row)
                    } else {
                        extend_outer_edges(cell, columns, bounds)
                    };
                    if !ui.is_rect_visible(cell) {
                        continue;
                    }
                    if cell.left() > area.left() {
                        ui.painter().vline(
                            cell.left(),
                            cell.top() + 9.0..=cell.bottom() - 9.0,
                            Stroke::new(1.0, p.line),
                        );
                    }
                    let mut text = cell.shrink2(vec2(9.0_f32.min(cell.width() * 0.2), 0.0));
                    let remove_rect = Rect::from_center_size(
                        cell.right_center() - vec2(16.0, 0.0),
                        vec2(28.0, 26.0),
                    );
                    let remove_label = format!(
                        "{} · {}",
                        self.catalog.text(342),
                        display_name(ui, &entry.path)
                    );
                    if ui
                        .place(remove_rect, |ui: &mut Ui| icons::close(ui, &remove_label))
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    text.max.x = remove_rect.left() - 3.0;
                    if text.width() < 12.0 {
                        continue;
                    }
                    let compact = cell.width() < 188.0 && cell.height() > 52.0;
                    let details = text;
                    if cell.width() >= 188.0 || (compact && cell.width() >= 115.0) {
                        let (offset, size) = if compact {
                            (vec2(11., -11.), vec2(22., 20.))
                        } else {
                            (vec2(16., 0.), vec2(32., 28.))
                        };
                        let badge = Rect::from_center_size(text.left_center() + offset, size);
                        ui.painter().rect_filled(badge, 8, p.subtle);
                        ui.place(
                            badge,
                            Label::new(
                                RichText::new((i + 1).to_string())
                                    .family(theme::heading())
                                    .color(p.muted)
                                    .size(13.0),
                            )
                            .truncate(),
                        );
                        text.min.x = badge.right() + if compact { 5. } else { 10. };
                    }
                    let detail = match &entry.view {
                        EntryView::Image { size, bytes, .. } => format!(
                            "{} × {}  ·  {}",
                            size.x,
                            size.y,
                            self.catalog.file_size(*bytes as u64)
                        ),
                        EntryView::Pending => self.catalog.text(195).into(),
                        EntryView::Failed(error) => error.summary(&self.catalog),
                    };
                    let tooltip = format!("{}\n{detail}", display_path(ui, &entry.path));
                    if cell.height() > 52.0 {
                        label(
                            ui,
                            line(
                                if compact { details } else { text },
                                cell.center().y + 1.0,
                                21.0,
                            ),
                            RichText::new(detail)
                                .size(if compact { 11.5 } else { 12.5 })
                                .color(p.muted),
                        )
                        .on_hover_text(&tooltip);
                        text = line(text, cell.center().y - 22.0, 22.0);
                    }
                    label(
                        ui,
                        text,
                        theme::text(display_name(ui, &entry.path), 15.0, 590.0).color(p.ink),
                    )
                    .on_hover_text(tooltip);
                }
            });
        if let Some(index) = remove {
            self.remove(index);
            ui.ctx().request_repaint();
        }
    }
}

fn extend_outer_edges(mut cell: Rect, bounds: Rect, area: Rect) -> Rect {
    if cell.left() <= bounds.left() {
        cell.min.x = area.left();
    }
    if cell.right() >= bounds.right() {
        cell.max.x = area.right();
    }
    if cell.top() <= bounds.top() {
        cell.min.y = area.top();
    }
    if cell.bottom() >= bounds.bottom() {
        cell.max.y = area.bottom();
    }
    cell
}

impl eframe::App for Comparison {
    fn persist_egui_memory(&self) -> bool {
        // Keep the old comparison storage read-only while other windows may still use it.
        false
    }

    fn save(&mut self, _: &mut dyn eframe::Storage) {
        self.save_layout();
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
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
            self.uppercase = preferences.uppercase;
            context.send_viewport_cmd(egui::ViewportCommand::Title(window_title(
                &self.catalog,
                preferences.uppercase,
            )));
        }
        self.system_theme.apply(context, self.theme);
        let drops = take_dropped_paths(context);
        if self.picker.is_none() {
            self.add(drops);
        }
        self.poll_picker();
        self.load_images(context);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.workspace(ui));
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

    fn ready_image(size: Vec2) -> EntryView {
        EntryView::Image {
            size,
            bytes: 42,
            tiles: Vec::new(),
        }
    }

    #[test]
    fn split_keeps_all_three_portraits_visible_and_aligns_the_caption_cuts() {
        let context = Context::default();
        let mut view = Comparison::new(&context, Catalog::new("ru"), ThemePreference::Dark, false);
        view.add(["left.png", "middle.png", "right.png"].map(PathBuf::from));
        let size = vec2(1000., 1500.);
        for entry in &mut view.images {
            entry.view = ready_image(size);
        }
        let area = Rect::from_min_size(pos2(24., 142.), vec2(1552., 692.));
        for zoom in [1.0, 1.6] {
            view.camera.zoom = zoom;
            let visible = view.camera.image_rect(area, size).intersect(area);
            let bounds = view.split_bounds(area);
            let cells = view.layout.cells(bounds, 3, false);
            let captions = view.layout.cells(bounds.translate(vec2(0., 800.)), 3, true);
            for (cell, caption) in cells.into_iter().zip(captions) {
                let clip = extend_outer_edges(cell, bounds, area);
                assert!(clip.intersect(visible).width() >= 150.);
                assert_eq!(caption.x_range(), cell.x_range());
            }
        }
    }

    #[test]
    fn duplicates_and_removal_preserve_the_matching_loader_and_free_textures() {
        let context = Context::default();
        let mut view = Comparison::new(&context, Catalog::new("en"), ThemePreference::Dark, false);
        view.add(["a", "b", "b", "c"].map(PathBuf::from));
        view.add([PathBuf::from("a")]);
        assert!(view.skipped_duplicates);
        assert_eq!(view.images.len(), 3);
        let texture = context.load_texture(
            "a",
            egui::ColorImage::filled([3, 5], Color32::WHITE),
            TextureOptions::LINEAR,
        );
        view.texture_bytes = texture.byte_size();
        view.images[0].view = EntryView::Image {
            size: vec2(3., 5.),
            bytes: 11,
            tiles: vec![(Rect::EVERYTHING, texture)],
        };
        let (sender, receiver) = mpsc::channel();
        view.next = 1;
        view.loading = Some(receiver);
        view.remove(0);
        assert_eq!(view.texture_bytes, 0);
        assert_eq!(view.images[view.next].path, PathBuf::from("b"));
        assert!(view.loading.is_some());
        view.remove(0);
        assert!(view.loading.is_none());
        assert!(
            sender
                .send(Err(Failure {
                    label: 207,
                    detail: String::new()
                }))
                .is_err()
        );
        assert_eq!(view.images[view.next].path, PathBuf::from("c"));
        view.add([PathBuf::from("b")]);
        assert_eq!(view.images.len(), 2);
        assert!(!view.skipped_duplicates);
    }

    #[test]
    fn picker_cancellation_is_silent_and_disconnects_are_visible() {
        let context = Context::default();
        let mut view = Comparison::new(&context, Catalog::new("ru"), ThemePreference::Dark, false);
        let (sender, receiver) = mpsc::channel();
        view.picker = Some(receiver);
        sender.send(Ok(Vec::new())).unwrap();
        view.poll_picker();
        assert!(view.picker.is_none() && view.failure.is_none());
        let (sender, receiver) = mpsc::channel();
        view.picker = Some(receiver);
        drop(sender);
        view.poll_picker();
        assert!(view.picker.is_none());
        let message = jobs::picker_failure().summary(&view.catalog);
        let output = crate::tests::render_ui(&context, Default::default(), |ui| {
            view.content(
                ui,
                Rect::from_min_size(Pos2::ZERO, vec2(900., 540.)),
                24.,
                false,
            );
        });
        assert!(crate::tests::text_position(&output, &message).is_some());
    }

    #[test]
    fn one_image_prompts_for_a_second_and_failed_images_cannot_zoom() {
        let context = Context::default();
        let mut view = Comparison::new(&context, Catalog::new("en"), ThemePreference::Light, false);
        view.add([PathBuf::from("a")]);
        view.images[0].view = ready_image(vec2(40., 80.));
        view.next = 1;
        let draw = |view: &mut Comparison, events| {
            crate::tests::render_ui(
                &context,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    view.toolbar(ui, Rect::from_min_size(Pos2::ZERO, vec2(952., 76.)));
                },
            )
        };
        let output = draw(&mut view, vec![]);
        assert!(crate::tests::text_position(&output, view.catalog.text(340)).is_some());
        assert!(crate::tests::text_position(&output, view.catalog.text(104)).is_none());
        view.images[0].view = EntryView::Failed(Failure {
            label: 207,
            detail: String::new(),
        });
        let output = draw(&mut view, crate::tests::click(pos2(932., 38.)));
        assert!(crate::tests::text_position(&output, view.catalog.text(343)).is_some());
        assert_eq!(view.camera.zoom, 1.);
    }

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
            let mut view = Comparison::new(&context, catalog, theme, false);
            view.add(["画像.jpg", "Фото.jpg", "图片.png"].map(PathBuf::from));
            view.images[0].view = EntryView::Failed(error);
            let frame = crate::tests::render_ui(
                &context,
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| view.workspace(ui));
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
    fn comparison_controls_switch_layout_reset_zoom_and_clear_both_views() {
        for (locale, theme, size, mode, zoom, reset, clear) in [
            (
                "ru",
                ThemePreference::Light,
                vec2(320., 240.) / 1.5,
                pos2(155., 68.),
                pos2(185., 108.),
                pos2(106., 108.),
                pos2(28., 24.),
            ),
            (
                "ru",
                ThemePreference::Dark,
                vec2(320.0, 240.0),
                pos2(136.0, 72.0),
                pos2(293.0, 72.0),
                pos2(251.0, 72.0),
                pos2(123.0, 24.0),
            ),
            (
                "en",
                ThemePreference::Light,
                vec2(1000.0, 680.0),
                pos2(192.0, 104.0),
                pos2(956.0, 104.0),
                pos2(902.0, 104.0),
                pos2(680.0, 33.0),
            ),
        ] {
            let context = Context::default();
            let mut view = Comparison::new(&context, Catalog::new(locale), theme, false);
            view.add(["source.jpg", "result.jxl"].map(PathBuf::from));
            for entry in &mut view.images {
                entry.view = ready_image(vec2(300., 200.));
            }
            view.next = 2;
            let draw = |view: &mut Comparison, events| {
                crate::tests::render_ui(
                    &context,
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ui, |ui| view.workspace(ui));
                    },
                )
            };
            draw(&mut view, vec![]);
            draw(&mut view, crate::tests::click(mode));
            assert!(!view.split);
            draw(&mut view, crate::tests::click(zoom));
            assert!(view.camera.zoom > 1.0);
            view.camera.center = vec2(0.3, 0.6);
            draw(&mut view, crate::tests::click(reset));
            assert_eq!(view.camera.zoom, 1.0);
            assert_eq!(view.camera.center, Vec2::splat(0.5));
            draw(&mut view, crate::tests::click(clear));
            assert!(view.images.is_empty());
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
