use eframe::egui::{self, Context, ViewportCommand};

use crate::{dialog, icons::Glyph, language::Catalog, theme, workspace::Palette};

const DEFAULT_WIDTH: u16 = 1080;
const DEFAULT_HEIGHT: u16 = 720;
const MIN_WIDTH: u16 = 760;
const MIN_HEIGHT: u16 = 480;
const MAX_DIMENSION: u16 = 8192;
pub const DEFAULT_SIZE: egui::Vec2 = egui::vec2(DEFAULT_WIDTH as f32, DEFAULT_HEIGHT as f32);
pub const MIN_SIZE: egui::Vec2 = egui::vec2(MIN_WIDTH as f32, MIN_HEIGHT as f32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolsPosition {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq)]
struct Settings {
    resizable: bool,
    width: u16,
    height: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            resizable: false,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
        }
    }
}

impl Settings {
    fn size(self) -> egui::Vec2 {
        egui::vec2(f32::from(self.width), f32::from(self.height))
    }

    fn clamp_size(&mut self) {
        self.width = self.width.clamp(MIN_WIDTH, MAX_DIMENSION);
        self.height = self.height.clamp(MIN_HEIGHT, MAX_DIMENSION);
    }
}

pub struct WindowSize {
    settings: Settings,
    uppercase_title: bool,
    tools_position: ToolsPosition,
    last_inner_size: Option<egui::Vec2>,
    resize_pending: bool,
    starting: bool,
}

impl WindowSize {
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            uppercase_title: false,
            tools_position: ToolsPosition::Right,
            last_inner_size: None,
            resize_pending: false,
            starting: true,
        }
    }

    pub(crate) fn resizable(&self) -> bool {
        self.settings.resizable
    }

    pub fn uppercase_title(&self) -> bool {
        self.uppercase_title
    }

    pub(crate) fn tools_position(&self) -> ToolsPosition {
        self.tools_position
    }

    pub(crate) fn load(&mut self, storage: Option<&dyn eframe::Storage>) {
        let Some(storage) = storage else {
            return;
        };
        if let Some(resizable) = storage.get_string("window_resizable") {
            match resizable.as_str() {
                "true" => self.settings.resizable = true,
                "false" => self.settings.resizable = false,
                _ => {}
            }
        }
        if let Some(width) = storage
            .get_string("window_width")
            .and_then(|value| value.parse().ok())
        {
            self.settings.width = width;
        }
        if let Some(height) = storage
            .get_string("window_height")
            .and_then(|value| value.parse().ok())
        {
            self.settings.height = height;
        }
        // Older versions saved the locked default even if the user never resized it.
        if storage.get_string("sidebar_width").is_none()
            && !self.settings.resizable
            && (self.settings.width, self.settings.height) == (760, 620)
        {
            self.settings = Settings::default();
        }
        self.settings.clamp_size();
        if let Some(uppercase) = storage.get_string("uppercase_title") {
            match uppercase.as_str() {
                "true" => self.uppercase_title = true,
                "false" => self.uppercase_title = false,
                _ => {}
            }
        }
        if let Some(position) = storage.get_string("tools_position") {
            self.tools_position = match position.as_str() {
                "left" => ToolsPosition::Left,
                "center" => ToolsPosition::Center,
                _ => ToolsPosition::Right,
            };
        }
    }

    pub(crate) fn save(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string("window_resizable", self.settings.resizable.to_string());
        storage.set_string("window_width", self.settings.width.to_string());
        storage.set_string("window_height", self.settings.height.to_string());
        storage.set_string("uppercase_title", self.uppercase_title.to_string());
        let position = match self.tools_position {
            ToolsPosition::Left => "left",
            ToolsPosition::Center => "center",
            ToolsPosition::Right => "right",
        };
        storage.set_string("tools_position", position.into());
    }

    fn apply(&mut self, context: &Context) {
        if let Some(screen) = context.input(|input| input.viewport().monitor_size) {
            let screen = screen * context.zoom_factor();
            self.settings.width = self.settings.width.min(screen.x as u16);
            self.settings.height = self.settings.height.min((screen.y - 60.0) as u16);
            self.settings.clamp_size();
        }

        self.resize_pending = true;
    }

    pub fn update(&mut self, context: &Context) {
        let zoom = context.zoom_factor();
        if std::mem::take(&mut self.starting) {
            // eframe restores zoom before applying the initial native minimum.
            if zoom != 1.0 {
                context.send_viewport_cmd(ViewportCommand::MinInnerSize(MIN_SIZE / zoom));
            }
            self.apply(context);
            // The first show can still restore geometry from an older build.
            context.request_repaint();
            return;
        }
        // Store desktop units, independent of keyboard zoom and available without a window position.
        let (fullscreen, maximized, inner_size) = context.input(|input| {
            let viewport = input.viewport();
            (
                viewport.fullscreen == Some(true),
                viewport.maximized == Some(true),
                (viewport.minimized != Some(true)).then(|| input.viewport_rect().size() * zoom),
            )
        });
        if fullscreen || maximized {
            self.last_inner_size = None;
            if self.resize_pending || (fullscreen && !self.settings.resizable) {
                let command = if fullscreen {
                    ViewportCommand::Fullscreen(false)
                } else {
                    ViewportCommand::Maximized(false)
                };
                context.send_viewport_cmd(command);
            }
            return;
        }

        let previous_size = self.last_inner_size;
        self.last_inner_size = inner_size;
        // Fixed native limits also disable maximize in KWin. Lock normal geometry and edge drags in Tenka.
        if self.resize_pending || !self.settings.resizable {
            let size = self.settings.size();
            if self.resize_pending
                || (previous_size != inner_size
                    && inner_size.is_some_and(|actual| (actual - size).abs().max_elem() > 1.0))
            {
                context.send_viewport_cmd(ViewportCommand::InnerSize(size / zoom));
            }
            self.resize_pending = false;
        } else if let (Some(previous), Some(actual)) = (previous_size, inner_size)
            && previous != actual
        {
            self.settings.width = actual.x.round() as u16;
            self.settings.height = actual.y.round() as u16;
            self.settings.clamp_size();
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, catalog: &Catalog) {
        let previous = self.settings.size();
        dialog::set_width(ui, 398.0);
        dialog::header(ui, catalog, Glyph::Sliders, 178);
        dialog::body(ui, |ui| self.controls(ui, catalog));
        if previous != self.settings.size() {
            self.apply(ui.ctx());
            self.update(ui.ctx());
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui, catalog: &Catalog) {
        dialog::card(ui).show(ui, |ui| {
            toggle(ui, catalog.text(179), &mut self.settings.resizable);
            ui.add_space(4.0);
            ui.columns(2, |cols| {
                for (col, (label, value, minimum)) in cols.iter_mut().zip([
                    (180, &mut self.settings.width, MIN_WIDTH),
                    (181, &mut self.settings.height, MIN_HEIGHT),
                ]) {
                    col.horizontal(|ui| {
                        ui.set_min_height(32.0);
                        ui.label(theme::text(catalog.text(label), 14.0, 490.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_sized(
                                [77.0, 32.0],
                                egui::DragValue::new(value)
                                    .range(minimum..=MAX_DIMENSION)
                                    .update_while_editing(false),
                            );
                        });
                    });
                }
            });
        });
        ui.add_space(6.0);
        dialog::card(ui).show(ui, |ui| {
            toggle(ui, catalog.text(201), &mut self.uppercase_title);
            ui.label(theme::text(catalog.text(370), 14.0, 490.0));
            let (_, area) = ui.allocate_space(egui::vec2(ui.available_width(), 39.0));
            crate::segments::segments(
                ui,
                area,
                &mut self.tools_position,
                &[
                    (ToolsPosition::Left, catalog.text(371), ""),
                    (ToolsPosition::Center, catalog.text(372), ""),
                    (ToolsPosition::Right, catalog.text(373), ""),
                ],
                true,
            );
        });
        ui.add_space(8.0);
        if dialog::action(ui, catalog.text(182), Glyph::Reset).clicked() {
            self.settings = Settings::default();
            self.uppercase_title = false;
            self.tools_position = ToolsPosition::Right;
        }
    }
}

fn toggle(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    use egui::{Rect, Role, Stroke, StrokeKind, WidgetInfo, vec2};
    let p = Palette::new(ui);
    let (rect, mut hit) =
        ui.allocate_exact_size(vec2(ui.available_width(), 35.0), egui::Sense::click());
    if hit.clicked() {
        *value = !*value;
        hit.mark_changed();
    }
    hit.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *value, label));
    let t = ui.ctx().animate_bool_responsive(hit.id, *value);
    let track = Rect::from_center_size(rect.right_center() - vec2(19.0, 0.0), vec2(38.0, 22.0));
    let color = if hit.hovered() || hit.has_focus() {
        p.ink
    } else {
        p.secondary
    };
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::new(14.0, theme::medium()),
        color,
    );
    ui.painter()
        .rect_filled(track, 11, p.subtle.lerp_to_gamma(theme::CONVERT_ACCENT, t));
    if hit.has_focus() || hit.hovered() {
        ui.painter().rect_stroke(
            track.expand(1.0),
            12,
            Stroke::new(1.0, p.muted),
            StrokeKind::Inside,
        );
    }
    ui.painter().circle_filled(
        track.center() + vec2(16.0 * t - 8.0, 0.0),
        8.0,
        p.muted.lerp_to_gamma(theme::ACCENT_TEXT, t),
    );
    hit.on_hover_cursor(egui::CursorIcon::PointingHand);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{click, render_ui, text_position};
    use egui::{Pos2, RawInput, Rect, ViewportId};

    #[test]
    fn restored_zoom_keeps_the_native_minimum_and_starting_size() {
        let context = Context::default();
        context.options_mut(|options| options.zoom_factor = 1.5);
        let mut size = WindowSize::new();
        let mut render = || render_ui(&context, RawInput::default(), |ui| size.update(ui.ctx()));
        assert!(
            render().viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|c| matches!(c, ViewportCommand::MinInnerSize(s) if *s == MIN_SIZE / 1.5))
        );
        assert!(
            render().viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|c| matches!(c, ViewportCommand::InnerSize(s) if *s == DEFAULT_SIZE / 1.5))
        );
    }

    #[test]
    fn keyboard_zoom_preserves_desktop_size_and_saved_dimensions() {
        for unlocked in [false, true] {
            let context = Context::default();
            let mut size = WindowSize::new();
            size.settings.resizable = unlocked;
            let mut render = |points| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, points)),
                    ..Default::default()
                };
                render_ui(&context, input, |ui| size.update(ui.ctx()))
            };
            render(DEFAULT_SIZE);
            render(DEFAULT_SIZE);
            context.set_zoom_factor(1.5);
            for points in [DEFAULT_SIZE, DEFAULT_SIZE / 1.5] {
                let output = render(points);
                assert!(
                    !output.viewport_output[&ViewportId::ROOT]
                        .commands
                        .iter()
                        .any(|c| matches!(c, ViewportCommand::InnerSize(_)))
                );
            }
            assert_eq!(size.settings.size(), DEFAULT_SIZE);
        }
    }

    #[test]
    fn unlocking_resize_keeps_the_window_maximized() {
        let context = Context::default();
        theme::install_fonts(&context);
        let mut size = WindowSize::new();
        size.starting = false;
        let catalog = Catalog::new("en");
        let mut render = |events| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, DEFAULT_SIZE)),
                events,
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .maximized = Some(true);
            render_ui(&context, input, |ui| size.show(ui, &catalog))
        };
        render(vec![]);
        let pos = text_position(&render(vec![]), catalog.text(179)).unwrap();
        let output = render(click(pos));
        assert!(size.resizable());
        assert!(!size.resize_pending);
        assert!(
            !output.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|c| matches!(
                    c,
                    ViewportCommand::InnerSize(_) | ViewportCommand::Maximized(false)
                ))
        );
    }
}
