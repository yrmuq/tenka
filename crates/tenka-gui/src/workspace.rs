pub(super) use crate::segments::segments;
use eframe::egui::{
    self, Align, Atom, Atoms, Button, Color32, CursorIcon, IdSalt, Label, Layout, Rect, Response,
    RichText, Sense, Stroke, ThemePreference, Ui, UiBuilder, pos2, vec2,
};
use tenka_core::{OptimizationMode, OutputFormat};

use crate::{
    Summary, Tenka, ToolsPosition, app_title, display_name, display_path,
    icons::{self, Glyph},
    theme, theme_id,
};
use std::{path::Path, sync::atomic::Ordering, time::Duration};

pub(super) const SIDEBAR_WIDTH: f32 = 320.0;
const MIN_SIDEBAR: f32 = 252.0;
const MIN_QUEUE: f32 = 496.0;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub surface: Color32,
    pub panel: Color32,
    pub subtle: Color32,
    pub line: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub secondary: Color32,
    pub success: Color32,
    pub badge: Color32,
}

impl Palette {
    pub fn new(ui: &Ui) -> Self {
        let dark = ui.visuals().dark_mode;
        if theme::high_contrast(ui.ctx()) {
            theme::contrast_palette(dark)
        } else {
            Self::for_dark(dark)
        }
    }

    pub fn for_dark(dark_mode: bool) -> Self {
        let color = |light: u32, dark: u32| {
            let [_, r, g, b] = if dark_mode { dark } else { light }.to_be_bytes();
            Color32::from_rgb(r, g, b)
        };
        Self {
            surface: color(0xeceeef, 0x242527),
            panel: color(0xe1e3e6, 0x2c2d2f),
            subtle: color(0xd3d6da, 0x3b3c3f),
            line: color(0xc9cdd2, 0x46474a),
            ink: color(0x21252b, 0xf2f2f3),
            muted: color(0x525962, 0xb9b9be),
            secondary: color(0x41464d, 0xd0d0d3),
            success: color(0x116346, 0x80dbb2),
            badge: color(0xd2e9dd, 0x254137),
        }
    }
}

pub(super) fn line(rect: Rect, y: f32, height: f32) -> Rect {
    Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), height))
}

pub(super) fn label(ui: &mut Ui, area: Rect, text: impl Into<egui::WidgetText>) -> Response {
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(area));
    child.add(Label::new(text).truncate())
}

pub(super) fn divider(ui: &mut Ui, area: Rect, id: &str, visible: bool) -> f32 {
    let rect = Rect::from_center_size(area.center(), vec2(9.0, area.height()));
    let response = ui
        .interact(rect, ui.scope_id().with(id), Sense::drag())
        .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
    let active = ui.ctx().animate_bool_responsive(
        response.id.with("focus"),
        response.hovered() || response.dragged(),
    );
    if active > 0.0 || visible {
        let line = if visible {
            Palette::new(ui).line
        } else {
            Color32::TRANSPARENT
        };
        let stroke = Stroke::new(
            1.0 + active,
            line.lerp_to_gamma(theme::CONVERT_ACCENT, active),
        );
        ui.painter().vline(rect.center().x, area.y_range(), stroke);
    }
    response.drag_delta().x
}

pub(super) enum Action {
    Add,
    Clear,
    Pick,
    Compare,
    Import,
    Convert,
    Cancel,
}

fn folder_title(ui: &Ui, path: &Path, width: f32) -> String {
    let tail = path
        .ancestors()
        .nth(2)
        .and_then(|base| path.strip_prefix(base).ok())
        .unwrap_or(path);
    let title = display_path(ui, tail);
    // Leave room for both icons, padding, gaps and the border before dropping the parent.
    let available = width - 2.0 * ui.spacing().button_padding.x - 2.0 * 17.0 - 3.0 * 9.0 - 2.0;
    let text = egui::WidgetText::from(theme::text(&title, 14.0, 480.0));
    let galley = text.into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    if galley.size().x <= available {
        title
    } else {
        display_name(ui, path)
    }
}

pub(super) fn action(ui: &mut Ui, area: Rect, kind: Action, name: &str, enabled: bool) -> Response {
    use Glyph::*;
    let p = Palette::new(ui);
    let (left, right, color, fill) = match kind {
        Action::Add => (Some(Plus), Some(ChevronDown), p.ink, p.surface),
        Action::Clear => (Some(Trash), None, p.muted, Color32::TRANSPARENT),
        Action::Compare => (Some(Compare), None, p.secondary, Color32::TRANSPARENT),
        Action::Pick => (Some(Folder), Some(FolderOpen), p.ink, p.surface),
        Action::Cancel => (None, None, Color32::WHITE, Color32::from_rgb(181, 47, 55)),
        Action::Convert => (None, Some(Right), theme::ACCENT_TEXT, theme::CONVERT_ACCENT),
        Action::Import => (Some(Plus), None, theme::ACCENT_TEXT, theme::CONVERT_ACCENT),
    };
    let (size, weight) = match kind {
        Action::Convert | Action::Cancel => (16.0, 630.0),
        Action::Import => (14.0, 630.0),
        Action::Compare => (14.0, 500.0),
        Action::Add => (14.0, 570.0),
        Action::Clear => (14.0, 490.0),
        Action::Pick => (14.0, 480.0),
    };
    let text = theme::text(name, size, weight).color(color);
    let id = ui.next_auto_id().with("action");
    let hover = ui
        .ctx()
        .animate_bool_responsive(id, enabled && ui.rect_contains_pointer(area));
    let bordered = matches!(kind, Action::Add | Action::Pick);
    let primary = matches!(kind, Action::Cancel | Action::Convert | Action::Import);
    let fill = if primary {
        fill.lerp_to_gamma(Color32::WHITE, hover * 0.10)
    } else if bordered {
        fill.lerp_to_gamma(p.panel, hover)
    } else {
        p.subtle.gamma_multiply(hover * 0.68)
    };
    if (bordered || primary) && enabled {
        let shadow = egui::Shadow {
            offset: [0, 2],
            blur: 4 + (4.0 * hover) as u8,
            spread: 0,
            color: if primary {
                fill.gamma_multiply(0.10 + 0.15 * hover)
            } else {
                Color32::from_black_alpha(7 + (7.0 * hover) as u8)
            },
        };
        ui.painter().add(shadow.as_shape(area, 10));
    }
    let mut atoms = Atoms::new(text);
    let before = IdSalt::new("before");
    let after = IdSalt::new("after");
    if left.is_some() {
        atoms.push_left(Atom::custom(before, vec2(17.0, 17.0)));
    }
    if matches!(kind, Action::Pick) {
        atoms.push_right(Atom::grow());
    }
    if right.is_some() {
        atoms.push_right(Atom::custom(after, vec2(17.0, 17.0)));
    }
    ui.place(area, |ui: &mut Ui| {
        if !enabled {
            ui.disable();
        }
        let border = if bordered {
            Stroke::new(1.0, p.line.lerp_to_gamma(p.muted, 0.13 + hover * 0.29))
        } else {
            Stroke::NONE
        };
        // egui offsets the content for each state's stroke before applying button overrides.
        let widgets = &mut ui.visuals_mut().widgets;
        for state in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            state.bg_stroke = border;
            state.expansion = 0.0;
        }
        let widget = Button::new(atoms)
            .gap(if matches!(kind, Action::Convert) {
                14.0
            } else {
                9.0
            })
            .truncate()
            .min_size(area.size())
            .fill(fill)
            .corner_radius(10)
            .atom_ui(ui);
        for (glyph, slot) in [(left, before), (right, after)] {
            if let (Some(icon), Some(rect)) = (glyph, widget.rect(slot)) {
                let tint = if matches!(icon, Folder) {
                    theme::CONVERT_ACCENT
                } else {
                    color
                };
                let shift = if matches!(icon, Right) {
                    hover * 3.0
                } else {
                    0.0
                };
                icons::draw(ui, rect.center() + vec2(shift, 0.0), icon, tint);
            }
        }
        let response = widget.response.on_hover_cursor(CursorIcon::PointingHand);
        theme::focus_ring(ui, &response, 10);
        response
    })
}

pub(super) fn popup<T>(
    popup: egui::Popup<'_>,
    width: f32,
    contents: impl FnOnce(&mut Ui) -> T,
) -> Option<T> {
    let frame = egui::Frame::popup(&popup.ctx().global_style())
        .inner_margin(6)
        .corner_radius(13);
    popup
        .frame(frame)
        .show(|ui| {
            // The popup sizes itself again on every open. Restart the short glide there.
            let id = ui.scope_id().with("reveal");
            if ui.is_sizing_pass() {
                ui.ctx().animate_value_with_time(id, 0.0, 0.0);
            }
            let t = ui
                .ctx()
                .animate_value_with_time(id, 1.0, ui.style().animation_time.min(0.12));
            let offset = vec2(0.0, -5.0 * (1.0 - t).powi(3));
            ui.ctx().set_transform_layer(
                ui.layer_id(),
                egui::emath::TSTransform::from_translation(offset),
            );
            ui.set_width(width);
            ui.spacing_mut().button_padding = vec2(12.0, 0.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            contents(ui)
        })
        .map(|response| response.inner)
}

pub(super) fn menu_item(ui: &mut Ui, icon: Glyph, name: &str) -> Response {
    let p = Palette::new(ui);
    let danger = matches!(icon, Glyph::Trash);
    let red = ui.visuals().error_fg_color;
    let slot = IdSalt::new("icon");
    let mut atoms =
        Atoms::new(theme::text(name, 14.0, 520.0).color(if danger { red } else { p.ink }));
    atoms.push_left(Atom::custom(slot, vec2(18.0, 18.0)));
    let background = ui.painter().add(egui::Shape::Noop);
    let row = Button::new(atoms)
        .gap(11.0)
        .min_size(vec2(ui.available_width(), 40.0))
        .fill(Color32::TRANSPARENT)
        .atom_ui(ui);
    let active = row.response.hovered() || row.response.has_focus();
    let hover = ui
        .ctx()
        .animate_bool_responsive(row.response.id.with("hover"), active);
    ui.painter().set(
        background,
        egui::Shape::rect_filled(
            row.response.rect,
            8,
            if danger {
                red.gamma_multiply(hover * 0.12)
            } else {
                p.subtle.gamma_multiply(hover)
            },
        ),
    );
    if let Some(rect) = row.rect(slot) {
        icons::draw(
            ui,
            rect.center(),
            icon,
            if danger { red } else { theme::CONVERT_ACCENT },
        );
    }
    theme::focus_ring(ui, &row.response, 8);
    row.response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn drop_target(
    ui: &mut Ui,
    area: Rect,
    title: &str,
    formats: &str,
    add_label: &str,
    enabled: bool,
    scanning: bool,
) -> bool {
    let p = Palette::new(ui);
    let over = enabled && ui.input(|input| !input.raw.hovered_files.is_empty());
    let lift = ui
        .ctx()
        .animate_bool_responsive(ui.scope_id().with("drop_hover"), over);
    let mut border = vec![];
    egui::epaint::tessellator::path::rounded_rectangle(
        &mut border,
        egui::epaint::RoundedRect::new(area.shrink(1.0), 14.0),
    );
    border.push(border[0]);
    let line_color = p.line.lerp_to_gamma(p.muted, 0.17);
    let stroke = Stroke::new(1.2, line_color.lerp_to_gamma(theme::CONVERT_ACCENT, lift));
    ui.painter().rect_filled(
        area,
        14,
        p.surface.lerp_to_gamma(p.panel, 0.25 + 0.65 * lift),
    );
    ui.painter()
        .extend(egui::Shape::dashed_line(&border, stroke, 6.0, 4.0));
    let art_height = if area.height() > 310.0 {
        136.0
    } else if area.height() > 230.0 {
        92.0
    } else {
        0.0
    };
    let center = area.center() + vec2(0.0, art_height * 0.5 - 44.0);
    if art_height > 0.0 {
        let art = Rect::from_center_size(
            center - vec2(0.0, 23.0 + art_height * 0.5 + lift * 5.0),
            vec2(art_height * 1.47, art_height),
        );
        if scanning {
            ui.place(
                art,
                egui::Spinner::new().size(36.0).color(theme::CONVERT_ACCENT),
            );
        } else {
            icons::empty_art(ui, art);
        }
    }
    let size = if area.width() < 480.0 {
        15.0
    } else if area.width() < 540.0 {
        18.0
    } else {
        21.0
    };
    ui.place(
        line(area, center.y - 15.0, 30.0),
        Label::new(
            theme::text(title, size, 620.0)
                .extra_letter_spacing(-0.7)
                .color(p.ink),
        )
        .truncate(),
    )
    .on_hover_text(title);
    ui.place(
        line(area, center.y + 21.0, 21.0),
        Label::new(theme::text(formats, 14.0, 430.0).color(p.muted)).truncate(),
    );
    let add = Rect::from_center_size(center + vec2(0.0, 86.0), vec2(182.0, 44.0));
    action(ui, add, Action::Import, add_label, enabled).clicked()
}

impl Tenka {
    pub(super) fn show_convert(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let p = Palette::new(ui);
        let top = if area.height() < 610.0 { 50.0 } else { 66.0 };
        let (header, content) = area.split_top_bottom_at_y(area.top() + top);
        ui.painter()
            .rect_filled(area, crate::chrome::corner_radius(ui.ctx()), p.surface);
        self.header(ui, header);
        let minimum = crate::window_size::MIN_SIZE - vec2(0.0, top);
        if content.width() < minimum.x || content.height() < minimum.y {
            // Keep the title bar reachable when keyboard zoom exceeds the viewport.
            let mut child = ui.new_child(UiBuilder::new().max_rect(content));
            child.shrink_clip_rect(content);
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(&mut child, |ui| {
                    let (bounds, _) =
                        ui.allocate_exact_size(ui.available_size().max(minimum), Sense::hover());
                    self.workspace(ui, bounds);
                });
        } else {
            self.workspace(ui, content);
        }
        ui.painter()
            .hline(area.x_range(), header.bottom(), Stroke::new(1.0, p.line));
        crate::chrome::window_edges(ui, area, Some(&self.window_size));
    }

    fn workspace(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let max_width = (area.width() - MIN_QUEUE).clamp(MIN_SIDEBAR, 480.0);
        let width = self.sidebar_width.clamp(MIN_SIDEBAR, max_width);
        let (left, right) = area.split_left_right_at_x(area.right() - width);
        let corners = egui::CornerRadius {
            se: crate::chrome::corner_radius(ui.ctx()),
            ..Default::default()
        };
        ui.painter()
            .rect_filled(right.intersect(ui.clip_rect()), corners, p.panel);
        self.settings(ui, right);
        self.files(ui, left);
        let delta = divider(ui, right.with_max_x(right.left()), "sidebar", true);
        if delta != 0.0 {
            self.sidebar_width = (width - delta).clamp(MIN_SIDEBAR, max_width);
            ui.ctx().request_repaint();
        }
    }

    fn header(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let center_x = area.center().x;
        let area = crate::chrome::title_bar(ui, area, &self.catalog);
        let y = area.center().y;
        let compact = area.width() < 486.0;
        let button =
            |offset: f32| Rect::from_center_size(pos2(area.right() - offset, y), vec2(30.0, 30.0));
        let x = match self.window_size.tools_position() {
            ToolsPosition::Left => area.left() + 286.0,
            ToolsPosition::Center => center_x,
            ToolsPosition::Right => area.right() - 196.0,
        }
        .min(area.right() - 196.0);
        let compare = if compact {
            button(147.0)
        } else {
            Rect::from_center_size(pos2(x, y), vec2(128.0, 35.0))
        };
        let brand = area
            .with_min_x(area.left() + 24.0)
            .with_max_x(compare.left());
        crate::chrome::brand(ui, brand, app_title(self.window_size.uppercase_title()));
        let open = if compact {
            ui.place(compare, |ui: &mut Ui| {
                icons::compare(ui, self.label(109), true)
            })
            .on_hover_text(self.label(109))
            .clicked()
        } else {
            action(ui, compare, Action::Compare, self.label(109), true).clicked()
        };
        if open {
            self.open_comparison(&[]);
        }
        ui.painter().vline(
            area.right() - 126.0,
            y - 11.0..=y + 11.0,
            Stroke::new(1.0, p.line),
        );
        let mut tools = ui.new_child(UiBuilder::new().max_rect(area));
        tools.visuals_mut().override_text_color = Some(p.secondary);
        if tools
            .place(button(23.0), |ui: &mut Ui| {
                icons::about(ui, self.label(153))
            })
            .clicked()
        {
            self.about.open();
        }
        let theme_label = format!("{} · {}", self.label(4), self.label(theme_id(self.theme)));
        if tools
            .place(button(60.0), |ui: &mut Ui| {
                icons::theme(ui, self.theme, &theme_label)
            })
            .clicked()
        {
            self.theme = match self.theme {
                ThemePreference::System => ThemePreference::Light,
                ThemePreference::Light => ThemePreference::Dark,
                ThemePreference::Dark => ThemePreference::System,
            };
            self.system_theme.apply(ui.ctx(), self.theme);
        }
        let language = match self.language.as_str() {
            "en" => "English",
            "ru" => "Русский",
            _ => self.label(407),
        };
        let language_label = format!("{} · {language}", self.label(3));
        if tools
            .place(button(97.0), |ui: &mut Ui| {
                icons::globe(ui, &language_label, self.language == "system")
            })
            .clicked()
        {
            self.language = match self.language.as_str() {
                "en" => "ru",
                "ru" => "system",
                _ => "en",
            }
            .into();
            self.catalog = crate::Catalog::new(&self.language);
        }
    }

    fn files(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let narrow = area.width() < 640.0;
        let padding = if narrow { 13.0 } else { 25.0 };
        let content = area.shrink2(vec2(padding, 0.0));
        let height = if area.height() < 550.0 { 65.0 } else { 90.0 };
        let (head, mut list) = content.split_top_bottom_at_y(content.top() + height);
        list.max.y -= padding;
        let center = head.center().y;
        let title = label(
            ui,
            head.with_max_x(head.left() + 130.0),
            theme::text(self.label(267), if narrow { 20.0 } else { 23.0 }, 670.0)
                .extra_letter_spacing(-0.8)
                .color(p.ink),
        );
        let count = self.queue.len().to_string();
        let count_width = (count.len() as f32 * 9.0 + 15.0).max(25.0);
        let badge = Rect::from_min_size(
            pos2(title.rect.right() + 10.0, center - 12.0),
            vec2(count_width, 24.0),
        );
        ui.painter().rect_filled(badge, 7, p.subtle);
        ui.place(
            badge,
            Label::new(theme::text(count, 14.0, 600.0).color(p.muted)),
        );
        let enabled =
            self.worker.is_none() && self.add_dialog.is_none() && self.folder_picker.is_none();
        let add = Rect::from_min_size(pos2(head.right() - 146.0, center - 20.0), vec2(146.0, 40.0));
        let button =
            action(ui, add, Action::Add, self.label(269), enabled).on_hover_text(self.label(150));
        self.show_add_menu(&button);
        let clear = add
            .translate(vec2(-115.0, 0.0))
            .with_max_x(add.left() - 8.0);
        if action(
            ui,
            clear,
            Action::Clear,
            self.label(23),
            enabled && self.scans_pending == 0 && (!self.queue.is_empty() || self.folder.is_some()),
        )
        .clicked()
        {
            self.queue.clear();
            self.thumbnails.clear();
            self.removed.clear();
            self.reindex();
            self.queue_jump = None;
            self.clear_feedback();
            self.batch_summary = Summary::default();
            self.completed_summary = None;
            self.folder = None;
            self.folder_failure = None;
            self.folder_requests.clear();
            ui.ctx().request_repaint();
        }
        for comparison in [false, true] {
            let Some(error) = (if comparison {
                &self.comparison_failure
            } else {
                &self.folder_failure
            }) else {
                continue;
            };
            let strip = line(list, list.top(), 28.0);
            let (message, close) = strip.split_left_right_at_x(strip.right() - 28.0);
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(message)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            self.show_error(&mut child, error);
            if ui
                .place(close, |ui: &mut Ui| icons::close(ui, self.label(142)))
                .clicked()
            {
                if comparison {
                    self.comparison_failure = None;
                } else {
                    self.folder_failure = None;
                }
                ui.ctx().request_repaint();
            }
            list.min.y += 30.0;
        }
        if self.excluded > 0 {
            label(
                ui,
                line(list, list.top(), 24.0),
                RichText::new(format!("{} · {}", self.label(265), self.excluded))
                    .size(13.0)
                    .color(p.muted),
            );
            list.min.y += 26.0;
        }
        if self.queue.is_empty() {
            self.drop_zone(ui, list, enabled);
        } else {
            let mut queue = ui.new_child(UiBuilder::new().id_salt("queue").max_rect(list));
            self.show_queue(&mut queue, !enabled || self.scans_pending != 0);
        }
    }

    fn show_add_menu(&mut self, button: &Response) {
        popup(
            egui::Popup::menu(button)
                .align(egui::RectAlign::BOTTOM_END)
                .accessible_name(self.label(150))
                .gap(7.0),
            194.0,
            |ui| {
                if !button.enabled() {
                    ui.close();
                    return;
                }
                if menu_item(ui, Glyph::Photo, self.label(151)).clicked() {
                    self.pick_images(ui.ctx());
                    ui.close();
                } else if menu_item(ui, Glyph::Folder, self.label(144)).clicked() {
                    self.add_dialog = Some(crate::jobs::pick_folder_paths(ui.ctx()));
                    ui.close();
                }
            },
        );
    }

    fn pick_images(&mut self, context: &egui::Context) {
        self.add_dialog = Some(crate::jobs::pick_images(
            context,
            self.label(65).into(),
            crate::jobs::IMAGE_EXTENSIONS,
        ));
    }

    fn drop_zone(&mut self, ui: &mut Ui, area: Rect, enabled: bool) {
        let scanning = self.scans_pending != 0;
        if drop_target(
            ui,
            area,
            self.label(if scanning {
                149
            } else if crate::file_drop::supported(ui.ctx()) {
                277
            } else {
                406
            }),
            self.label(278),
            self.label(151),
            enabled,
            scanning,
        ) {
            self.pick_images(ui.ctx());
        }
    }

    fn settings(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let short = area.height() < 600.0;
        let width_padding = if area.width() < 300.0 { 14.0 } else { 24.0 };
        let panel = area.shrink2(vec2(width_padding, if short { 12.0 } else { 26.0 }));
        let top = panel.top();
        let picking = self.folder_picker.is_some() || self.add_dialog.is_some();
        let busy = self.worker.is_some() || picking;
        let heading = line(panel, top, 30.0);
        icons::draw(
            ui,
            heading.left_center() + vec2(9.0, 0.0),
            Glyph::Sliders,
            p.ink,
        );
        label(
            ui,
            heading.with_min_x(panel.left() + 28.0),
            theme::text(self.label(268), 18.0, 650.0)
                .extra_letter_spacing(-0.4)
                .color(p.ink),
        );
        let height = if short { 35.0 } else { 44.0 };
        let gap = if short { 21.0 } else { 28.0 };
        let mut field = |caption: &str, y: f32| {
            label(
                ui,
                line(panel, y, 20.0),
                theme::text(caption, 14.0, 530.0).color(p.secondary),
            );
            line(panel, y + gap, height)
        };
        let format = field(self.label(73), top + if short { 37.0 } else { 61.0 });
        let spacing = if short { 9.0 } else { 24.0 };
        let mode = field(self.label(110), format.bottom() + spacing);
        let folder = field(self.label(9), mode.bottom() + spacing);
        let formats = OutputFormat::ALL.map(|format| (format, format.name(), self.label(73)));
        segments(ui, format, &mut self.format, &formats, !busy);
        let choices = [
            (OptimizationMode::Best, self.label(111), self.label(114)),
            (OptimizationMode::Balance, self.label(112), self.label(115)),
            (OptimizationMode::Cheap, self.label(113), ""),
        ];
        segments(ui, mode, &mut self.mode, &choices, !busy);
        let title = self
            .folder
            .as_deref()
            .map(|path| folder_title(ui, path, folder.width()))
            .unwrap_or_else(|| self.label(271).into());
        let hint = self
            .folder
            .as_deref()
            .map(|path| display_path(ui, path))
            .unwrap_or_else(|| self.label(10).into());
        if action(ui, folder, Action::Pick, &title, !busy)
            .on_disabled_hover_text(&hint)
            .on_hover_text(hint)
            .clicked()
        {
            self.start_output_folder_picker(ui.ctx(), false);
        }

        let button_height = if short { 40.0 } else { 49.0 };
        let convert = line(panel, panel.bottom() - button_height, button_height);
        let stats = panel
            .with_min_y(folder.bottom() + 6.0)
            .with_max_y(convert.top() - if short { 8.0 } else { 18.0 });
        let stopping = self.stopping();
        self.progress(ui, stats, stopping);
        let retry = self.pending_count() == 0 && self.errors > 0;
        let reconvert = !retry && self.pending_count() == 0 && self.can_reconvert();
        let (kind, title, enabled) = if self.worker.is_some() {
            (Action::Cancel, if stopping { 311 } else { 130 }, !stopping)
        } else {
            (
                Action::Convert,
                if retry {
                    241
                } else if reconvert {
                    310
                } else {
                    22
                },
                (self.pending_count() > 0 || retry || reconvert)
                    && self.scans_pending == 0
                    && !picking,
            )
        };
        if action(ui, convert, kind, self.label(title), enabled).clicked() {
            if let Some(worker) = &self.worker {
                worker.cancelled.store(true, Ordering::Relaxed);
                ui.ctx().request_repaint();
            } else if retry {
                self.retry_failures(ui.ctx());
            } else if reconvert {
                self.reconvert(ui.ctx());
            } else {
                self.convert_or_pick_folder(ui.ctx());
            }
        }
    }

    pub(super) fn stopping(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| worker.cancelled.load(Ordering::Relaxed))
    }

    fn progress(&mut self, ui: &mut Ui, area: Rect, stopping: bool) {
        let p = Palette::new(ui);
        let total = self.queue.len().saturating_sub(self.excluded);
        if total == 0 {
            if self.scans_pending > 0 || self.excluded > 0 {
                label(
                    ui,
                    line(area, area.bottom() - 22.0, 22.0),
                    theme::text(
                        self.label(if self.scans_pending > 0 { 149 } else { 312 }),
                        13.0,
                        470.0,
                    )
                    .color(p.muted),
                );
            }
            return;
        }
        let done = total.saturating_sub(self.pending_count());
        let fraction = done as f32 / total as f32;
        let bottom = area.bottom();
        let status = line(area, bottom - 80.0, 22.0);
        let state = self.label(if self.errors > 0 { 275 } else { 135 });
        let count = format!("{done} {} {total}", self.label(276));
        let text = egui::WidgetText::concat(
            ui,
            [
                theme::text(format!("{state} "), 14.0, 440.0).color(p.muted),
                theme::text(&count, 14.0, 600.0).color(p.ink),
            ],
        );
        label(ui, status.with_max_x(status.right() - 45.0), text)
            .on_hover_text(format!("{state} {count}"));
        let percent = format!("{}%", done.saturating_mul(100) / total);
        let right = |ui: &mut Ui, rect: Rect, text: String, color| {
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            child.add(Label::new(theme::text(text, 14.0, 600.0).color(color)).truncate());
        };
        right(ui, status, percent, p.ink);
        let track = line(area, bottom - 49.0, 7.0);
        ui.painter().rect_filled(track, 4, p.subtle);
        let fraction = ui.ctx().animate_value_with_time(
            ui.scope_id().with("completed"),
            fraction,
            if done == 0 {
                0.0
            } else {
                ui.style().animation_time
            },
        );
        if fraction > 0.0 {
            ui.painter().rect_filled(
                track.with_max_x(track.left() + track.width() * fraction),
                4,
                theme::CONVERT_ACCENT,
            );
        }
        let saved = line(area, bottom - 27.0, 22.0);
        let growth = self.saved_bytes < 0;
        let size = self.catalog.file_size(self.saved_bytes.unsigned_abs());
        let value_color = if growth {
            ui.visuals().warn_fg_color
        } else {
            p.success
        };
        label(
            ui,
            saved.with_max_x(saved.right() - 93.0),
            theme::text(self.label(if growth { 139 } else { 138 }), 14.0, 440.0).color(p.muted),
        );
        right(ui, saved, size, value_color);
        let info = line(area, bottom - 111.0, 27.0);
        let working = self.worker.is_some();
        if (working && !stopping) || self.scans_pending > 0 {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
            let estimate = self
                .worker
                .as_mut()
                .and_then(|worker| worker.estimate_seconds(&self.queue));
            let mut message = if working {
                format!("{}  {}", self.label(68), self.pending_count())
            } else {
                self.label(149).to_owned()
            };
            if let Some(seconds) = estimate {
                message.push_str(&format!(" / ≈ {}", self.catalog.duration(seconds)));
            }
            let width = if self.errors > 0 { 78.0 } else { 0.0 };
            label(
                ui,
                info.with_max_x(info.right() - width),
                RichText::new(&message).color(p.muted).size(13.0),
            )
            .on_hover_text(message);
        }
        self.conversion_errors(ui, info.with_min_x(info.right() - 78.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_title_keeps_parent_if_it_fits_and_never_hides_the_leaf() {
        let context = egui::Context::default();
        theme::install_fonts(&context);
        crate::tests::render_ui(&context, Default::default(), |ui| {
            let path = Path::new("/albums/summer/export");
            assert_eq!(folder_title(ui, path, 272.0), "summer/export");
            let path = Path::new("/albums/a-very-long-parent-folder-name/export");
            assert_eq!(folder_title(ui, path, 224.0), "export");
            assert_eq!(folder_title(ui, Path::new("/"), 224.0), "/");
        });
    }

    #[test]
    fn excluded_only_queue_suggests_a_different_destination() {
        let context = egui::Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(context.clone()));
        app.catalog = crate::Catalog::new("en");
        app.add_inputs([crate::InputFile::from(std::path::PathBuf::from(
            "excluded.jpg",
        ))]);
        app.queue[0].status = crate::Status::Excluded;
        app.reindex();
        let area = Rect::from_min_size(pos2(24.0, 20.0), vec2(224.0, 130.0));
        let frame = crate::tests::render_ui(&context, Default::default(), |ui| {
            app.progress(ui, area, false);
        });
        assert!(crate::tests::text_position(&frame, app.label(312)).is_some());
        assert!(crate::tests::text_position(&frame, "Done 0 of 0").is_none());
    }

    #[test]
    fn folder_label_and_icons_stay_in_place_on_hover() {
        let context = egui::Context::default();
        theme::install_fonts(&context);
        let area = Rect::from_min_size(pos2(24.0, 20.0), vec2(272.0, 44.0));
        let render = |pointer| {
            let mut hovered = false;
            let frame = crate::tests::render_ui(
                &context,
                egui::RawInput {
                    events: vec![egui::Event::PointerMoved(pointer)],
                    ..Default::default()
                },
                |ui| hovered = action(ui, area, Action::Pick, "Choose folder", true).hovered(),
            );
            let positions = frame
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(text) => Some(text.pos),
                    egui::Shape::Path(path) => path.points.first().copied(),
                    _ => None,
                })
                .collect::<Vec<_>>();
            (hovered, positions)
        };
        let (idle, before) = render(egui::Pos2::ZERO);
        let (hovered, after) = render(area.center());
        assert!(!idle && hovered && before.len() >= 3);
        assert_eq!(before, after);
    }
}
