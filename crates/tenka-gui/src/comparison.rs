use std::{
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
            let mut comparison = Comparison::new(&creation.egui_ctx, catalog, theme, uppercase);
            comparison.layout = crate::comparison_layout::Layout::load(creation.storage)
                .unwrap_or_else(|error| {
                    eprintln!("[E254] {}\n{error}", comparison.catalog.text(254));
                    Default::default()
                });
            comparison.preferences = title_case.map(|_| listen_for_preferences(&creation.egui_ctx));
            comparison.add(paths);
            Ok(Box::new(comparison))
        }),
    )
}

struct Comparison {
    catalog: Catalog,
    uppercase: bool,
    logo: TextureHandle,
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
        bytes: usize,
        tiles: Vec<(Rect, TextureHandle)>,
    },
    Failed(Failure),
}

impl Comparison {
    fn new(context: &Context, catalog: Catalog, theme: ThemePreference, uppercase: bool) -> Self {
        theme::install_fonts(context);
        context.set_theme(theme);
        theme::apply_light_text_contrast(context);
        Self {
            catalog,
            uppercase,
            logo: crate::about::About::default().logo(context).clone(),
            theme,
            preferences: None,
            system_theme: SystemTheme::new(context),
            images: Vec::new(),
            next: 0,
            texture_bytes: 0,
            loading: None,
            picker: None,
            camera: Camera::default(),
            split: true,
            layout: Default::default(),
        }
    }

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
            self.catalog.text(304).into(),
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
        self.header(ui, header, edge);
        if content.width() < 320.0 || content.height() < 192.0 {
            // Keyboard zoom can leave fewer logical points than the native minimum.
            let mut viewport = ui.new_child(UiBuilder::new().max_rect(content));
            ScrollArea::both()
                .auto_shrink([false, false])
                .show(&mut viewport, |ui| {
                    let (bounds, _) = ui.allocate_exact_size(
                        ui.available_size().max(vec2(320.0, 192.0)),
                        Sense::hover(),
                    );
                    self.content(ui, bounds, edge, short);
                });
        } else {
            self.content(ui, content, edge, short);
        }
        chrome::resize_edges(ui, area, None);
    }

    fn content(&mut self, ui: &mut Ui, content: Rect, edge: f32, short: bool) {
        let content = content.shrink2(vec2(edge, 0.0));
        if self.images.is_empty() {
            self.empty(ui, content.shrink2(vec2(0.0, edge)));
        } else {
            let (tools, canvas) =
                content.split_top_bottom_at_y(content.top() + if short { 48.0 } else { 76.0 });
            self.toolbar(ui, tools);
            let row = if short { 38.0 } else { 66.0 };
            let rows = row_count(self.images.len()) as f32;
            let visible = (canvas.height() / (3.0 * row)).floor().max(1.0).min(rows);
            let (preview, captions) = canvas.split_top_bottom_at_y(canvas.bottom() - visible * row);
            if preview.is_positive() {
                self.show_images(ui, preview);
            }
            self.show_captions(ui, captions, row * rows);
        }
    }

    fn header(&mut self, ui: &mut Ui, area: Rect, edge: f32) {
        let p = Palette::new(ui);
        let mut bar = chrome::title_bar(ui, area, &self.catalog, None);
        let y = bar.center().y;
        if !self.images.is_empty() && bar.width() >= 90.0 {
            ui.painter().vline(
                bar.right() - 3.0,
                y - 11.0..=y + 11.0,
                Stroke::new(1.0, p.line),
            );
            let small = bar.width() < 502.0;
            let height = if bar.height() < 60.0 { 32.0 } else { 40.0 };
            if !small {
                bar.max.x -= 9.0;
            }
            let mut button = |ui: &mut Ui, kind, glyph, id, enabled| {
                let w = if small { 34.0 } else { 116.0 };
                bar.max.x -= w + 9.0;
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
                    response
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(title)
                        .clicked()
                } else {
                    action(ui, rect, kind, title, enabled).clicked()
                }
            };
            let add = button(ui, Action::Import, Glyph::Plus, 269, self.picker.is_none());
            if button(ui, Action::Clear, Glyph::Trash, 23, true) {
                self.images.clear();
                self.texture_bytes = 0;
                self.next = 0;
                self.loading = None;
                self.camera = Camera::default();
            }
            if add {
                self.pick_images(ui.ctx());
            }
        }
        let Some(right) = chrome::brand(
            ui,
            bar.with_min_x(bar.left() + edge),
            &self.logo,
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
            self.catalog.text(305),
            self.catalog.text(304),
            self.catalog.text(151),
            self.picker.is_none(),
            false,
        ) {
            self.pick_images(ui.ctx());
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let height = if area.height() < 60.0 { 36.0 } else { 42.0 };
        let y = area.center().y - height * 0.5;
        let zoom_width = if area.width() < 390.0 { 118.0 } else { 148.0 };
        let mode_width = (area.width() - zoom_width - 8.0).clamp(152.0, 224.0);
        let mode = Rect::from_min_size(pos2(area.left(), y), vec2(mode_width, height));
        let choices = [
            (true, self.catalog.text(104), self.catalog.text(306)),
            (false, self.catalog.text(123), self.catalog.text(123)),
        ];
        segments(ui, mode, &mut self.split, &choices, true);
        let zoom =
            Rect::from_min_size(pos2(area.right() - zoom_width, y), vec2(zoom_width, height));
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

    fn show_images(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let cells = self.layout.cells(area, self.images.len(), false);
        let regions = cells
            .iter()
            .copied()
            .map(|cell| {
                if self.split {
                    cell
                } else {
                    cell.shrink(3.0_f32.min(cell.width().min(cell.height()) * 0.1))
                }
            })
            .collect::<Vec<_>>();

        for (index, (entry, &region)) in self.images.iter().zip(&regions).enumerate() {
            let EntryView::Image { size, .. } = &entry.view else {
                continue;
            };
            let frame = if self.split { area } else { region };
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

        self.layout
            .handles(ui, area, &cells, self.split, self.catalog.text(306));
    }

    fn show_captions(&self, ui: &mut Ui, area: Rect, height: f32) {
        let p = Palette::new(ui);
        let mut list = ui.new_child(UiBuilder::new().max_rect(area));
        list.set_clip_rect(area.intersect(ui.clip_rect()));
        list.spacing_mut().scroll = egui::style::ScrollStyle::floating();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .show(&mut list, |ui| {
                let (bounds, _) =
                    ui.allocate_exact_size(vec2(area.width(), height), Sense::hover());
                let cells = self.layout.cells(bounds, self.images.len(), true);
                for (i, (entry, cell)) in self.images.iter().zip(cells).enumerate() {
                    if !ui.is_rect_visible(cell) || cell.width() < 12.0 {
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
                    if cell.width() >= 188.0 {
                        let badge = Rect::from_center_size(
                            text.left_center() + vec2(16.0, 0.0),
                            vec2(32.0, 28.0),
                        );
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
                        text.min.x = badge.right() + 10.0;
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
                            line(text, cell.center().y + 1.0, 21.0),
                            RichText::new(detail).size(12.5).color(p.muted),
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
        self.poll_picker();
        self.add(take_dropped_paths(context));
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
