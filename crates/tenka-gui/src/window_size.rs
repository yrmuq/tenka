use eframe::egui::{self, Context, ViewportCommand};

use crate::{icons, language::Catalog};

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

// A window manager can acknowledge a maximize request asynchronously or ignore it.
enum SizeLock {
    Normal,
    Maximizing { deadline: f64 },
    Maximized,
}

pub struct WindowSize {
    settings: Settings,
    uppercase_title: bool,
    tools_position: ToolsPosition,
    last_inner_size: Option<egui::Vec2>,
    resize_pending: bool,
    starting: bool,
    lock: SizeLock,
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
            lock: SizeLock::Normal,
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
            self.settings.width = self.settings.width.min(screen.x as u16);
            self.settings.height = self.settings.height.min((screen.y - 60.0) as u16);
            self.settings.clamp_size();
        }

        self.lock = SizeLock::Normal;
        self.set_constraints(context, self.settings.resizable);
        self.resize_pending = true;
    }

    fn set_constraints(&self, context: &Context, resizable: bool) {
        let size = self.settings.size();
        let minimum = if resizable { MIN_SIZE } else { size };
        let maximum = if resizable {
            egui::Vec2::INFINITY
        } else {
            size
        };
        context.send_viewport_cmd(ViewportCommand::Resizable(resizable));
        context.send_viewport_cmd(ViewportCommand::MinInnerSize(minimum));
        context.send_viewport_cmd(ViewportCommand::MaxInnerSize(maximum));
        context.send_viewport_cmd(ViewportCommand::EnableButtons {
            close: true,
            minimized: true,
            maximize: resizable,
        });
    }

    pub(crate) fn prepare_maximize(&mut self, context: &Context) {
        if !self.settings.resizable {
            const WAIT: std::time::Duration = std::time::Duration::from_secs(2);
            self.set_constraints(context, true);
            self.lock = SizeLock::Maximizing {
                deadline: context.input(|input| input.time) + WAIT.as_secs_f64(),
            };
            context.request_repaint_after(WAIT);
        }
    }

    pub fn update(&mut self, context: &Context) {
        if std::mem::take(&mut self.starting) {
            self.apply(context);
            // The first show can still restore geometry from an older build.
            context.request_repaint();
            return;
        }
        let (fullscreen, maximized, inner_size) = context.input(|input| {
            let viewport = input.viewport();
            (
                viewport.fullscreen == Some(true),
                viewport.maximized == Some(true),
                // Wayland supplies the surface size but no global window position.
                viewport.inner_rect.map(|rect| rect.size()).or_else(|| {
                    (self.settings.resizable && viewport.minimized != Some(true))
                        .then(|| input.viewport_rect().size())
                }),
            )
        });
        match self.lock {
            SizeLock::Normal => {}
            _ if maximized => {
                self.lock = SizeLock::Maximized;
                return;
            }
            SizeLock::Maximizing { deadline } => {
                let remaining = deadline - context.input(|input| input.time);
                if remaining > 0.0 {
                    context.request_repaint_after_secs(remaining as f32);
                    return;
                }
                self.apply(context);
            }
            SizeLock::Maximized => self.apply(context),
        }
        if fullscreen || maximized {
            if self.resize_pending || !self.settings.resizable {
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
        if self.resize_pending || !self.settings.resizable {
            let size = self.settings.size();
            if self.resize_pending
                || inner_size.is_some_and(|actual| (actual - size).abs().max_elem() > 1.0)
            {
                context.send_viewport_cmd(ViewportCommand::InnerSize(size));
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

    pub fn show(&mut self, context: &Context, catalog: &Catalog) -> bool {
        let previous = self.settings;
        let dialog = crate::theme::modal(context, egui::Id::unique("tenka_window_settings")).show(
            context,
            |ui| {
                ui.set_width(310.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.horizontal(|ui| {
                    ui.heading(catalog.text(178));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::close(ui, catalog.text(142)).clicked() {
                            ui.close_kind(egui::UiKind::Modal);
                        }
                    });
                });
                ui.checkbox(&mut self.settings.resizable, catalog.text(179));
                egui::Grid::new("tenka_window_dimensions").show(ui, |ui| {
                    ui.label(catalog.text(180));
                    ui.add(
                        egui::DragValue::new(&mut self.settings.width)
                            .range(MIN_WIDTH..=MAX_DIMENSION)
                            .update_while_editing(false),
                    );
                    ui.end_row();
                    ui.label(catalog.text(181));
                    ui.add(
                        egui::DragValue::new(&mut self.settings.height)
                            .range(MIN_HEIGHT..=MAX_DIMENSION)
                            .update_while_editing(false),
                    );
                    ui.end_row();
                });
                ui.checkbox(&mut self.uppercase_title, catalog.text(201));
                for (position, label) in [(ToolsPosition::Center, 203), (ToolsPosition::Left, 204)]
                {
                    let mut selected = self.tools_position == position;
                    if ui.checkbox(&mut selected, catalog.text(label)).changed() {
                        self.tools_position = if selected {
                            position
                        } else {
                            ToolsPosition::Right
                        };
                    }
                }
                if ui.button(catalog.text(182)).clicked() {
                    self.settings = Settings::default();
                    self.uppercase_title = false;
                    self.tools_position = ToolsPosition::Right;
                }
            },
        );
        if previous != self.settings {
            self.apply(context);
            self.update(context);
        }
        dialog.response.should_close()
            || (dialog.is_top_modal
                && !dialog.any_popup_open
                && context
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
    }
}
