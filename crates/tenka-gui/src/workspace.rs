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
use std::{sync::atomic::Ordering, time::Duration};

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
    pub success: Color32,
    pub badge: Color32,
}

impl Palette {
    pub fn new(ui: &Ui) -> Self {
        let color = |light: u32, dark: u32| {
            let [_, r, g, b] = if ui.visuals().dark_mode { dark } else { light }.to_be_bytes();
            Color32::from_rgb(r, g, b)
        };
        Self {
            surface: color(0xffffff, 0x191e26),
            panel: color(0xf7f8fa, 0x202731),
            subtle: color(0xebeef2, 0x303a47),
            line: color(0xdfe4ea, 0x374150),
            ink: color(0x1b2837, 0xeff3fa),
            muted: color(0x5d6a7c, 0xabb9cb),
            success: color(0x157553, 0x74ddb1),
            badge: color(0xe4f6ed, 0x203f39),
        }
    }
}

pub(super) fn line(rect: Rect, y: f32, height: f32) -> Rect {
    Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), height))
}

pub(super) fn label(ui: &mut Ui, area: Rect, text: RichText) -> Response {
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
    let active = response.hovered() || response.dragged();
    if active || visible {
        let stroke = if active {
            Stroke::new(2.0, theme::CONVERT_ACCENT)
        } else {
            Stroke::new(1.0, Palette::new(ui).line)
        };
        ui.painter().vline(rect.center().x, area.y_range(), stroke);
    }
    response.drag_delta().x
}

enum Action {
    Add,
    Clear,
    Pick,
    Compare,
    Import,
    Convert,
    Cancel,
}

fn action(ui: &mut Ui, area: Rect, kind: Action, name: &str, enabled: bool) -> Response {
    use Glyph::*;
    let p = Palette::new(ui);
    let (left, right, color, fill) = match kind {
        Action::Add => (Some(Plus), Some(ChevronDown), p.ink, p.surface),
        Action::Clear => (Some(Trash), None, p.muted, Color32::TRANSPARENT),
        Action::Compare => (Some(Compare), None, p.ink, Color32::TRANSPARENT),
        Action::Pick => (Some(Folder), Some(FolderOpen), p.ink, p.surface),
        Action::Cancel => (None, None, Color32::WHITE, Color32::from_rgb(181, 47, 55)),
        Action::Convert => (None, Some(Right), theme::ACCENT_TEXT, theme::CONVERT_ACCENT),
        Action::Import => (Some(Plus), None, theme::ACCENT_TEXT, theme::CONVERT_ACCENT),
    };
    let font = if matches!(kind, Action::Convert | Action::Cancel) {
        16.0
    } else {
        14.0
    };
    let mut text = RichText::new(name).color(color).size(font);
    if matches!(kind, Action::Convert | Action::Import | Action::Cancel) {
        text = text.family(theme::heading());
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
        let border = if matches!(kind, Action::Add | Action::Pick) {
            Stroke::new(1.0, p.line)
        } else {
            Stroke::NONE
        };
        let widget = Button::new(atoms)
            .gap(9.0)
            .truncate()
            .min_size(area.size())
            .fill(fill)
            .stroke(border)
            .corner_radius(10)
            .atom_ui(ui);
        for (glyph, slot) in [(left, before), (right, after)] {
            if let (Some(icon), Some(rect)) = (glyph, widget.rect(slot)) {
                let tint = if matches!(icon, Folder) {
                    theme::CONVERT_ACCENT
                } else {
                    color
                };
                icons::draw(ui, rect.center(), icon, tint);
            }
        }
        let response = widget.response.on_hover_cursor(CursorIcon::PointingHand);
        if response.hovered() || response.has_focus() {
            ui.painter().rect_stroke(
                area,
                10,
                Stroke::new(1.5, theme::CONVERT_ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        response
    })
}

fn segments<T: Copy + Eq>(
    ui: &mut Ui,
    area: Rect,
    selected: &mut T,
    choices: &[(T, &str, &str)],
    enabled: bool,
) {
    let p = Palette::new(ui);
    ui.painter().rect_filled(area, 10, p.subtle);
    let inner = area.shrink(4.0);
    let width = inner.width() / choices.len() as f32;
    for (i, &(value, title, hint)) in choices.iter().enumerate() {
        let rect = Rect::from_min_size(
            inner.min + vec2(width * i as f32, 0.0),
            vec2(width, inner.height()),
        );
        let current = value == *selected;
        let response = ui
            .place(rect, |ui: &mut Ui| {
                theme::accent_selection(ui);
                ui.spacing_mut().button_padding.x = 2.0;
                let name = RichText::new(title)
                    .size(if width < 79.0 { 13.0 } else { 14.0 })
                    .color(if current { p.ink } else { p.muted });
                ui.add_enabled(
                    enabled,
                    Button::selectable(
                        current,
                        if current {
                            name.family(theme::heading())
                        } else {
                            name
                        },
                    )
                    .truncate()
                    .fill(if current {
                        p.surface
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(Stroke::NONE)
                    .corner_radius(7),
                )
            })
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(hint);
        if response.hovered() || response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                7,
                Stroke::new(1.0, theme::CONVERT_ACCENT),
                egui::StrokeKind::Inside,
            );
        }
        if response.clicked() {
            *selected = value;
        }
    }
}

impl Tenka {
    pub(super) fn show_convert(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let minimum = crate::window_size::MIN_SIZE;
        if area.width() < minimum.x || area.height() < minimum.y {
            // Keyboard zoom can leave fewer logical points than the native window minimum.
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let (bounds, _) =
                        ui.allocate_exact_size(ui.available_size().max(minimum), Sense::hover());
                    self.workspace(ui, bounds);
                });
        } else {
            self.workspace(ui, area);
        }
    }

    fn workspace(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let short = area.height() < 610.0;
        let top = if short { 50.0 } else { 66.0 };
        let (header, content) = area.split_top_bottom_at_y(area.top() + top);
        let max_width = (area.width() - MIN_QUEUE).clamp(MIN_SIDEBAR, 480.0);
        let width = self.sidebar_width.clamp(MIN_SIDEBAR, max_width);
        let (left, right) = content.split_left_right_at_x(area.right() - width);
        ui.painter().rect_filled(area, 0, p.surface);
        ui.painter().rect_filled(right, 0, p.panel);
        ui.painter()
            .hline(area.x_range(), header.bottom(), Stroke::new(1.0, p.line));
        self.header(ui, header);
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
        let y = area.center().y;
        let mark = Rect::from_center_size(pos2(area.left() + 40.0, y), vec2(32.0, 32.0));
        ui.place(
            mark,
            egui::Image::new(self.about.logo(ui.ctx())).fit_to_exact_size(mark.size()),
        );
        let title = app_title(self.window_size.uppercase_title());
        label(
            ui,
            area.with_min_x(mark.right() + 10.0)
                .with_max_x(mark.right() + 166.0),
            RichText::new(title)
                .size(23.0)
                .family(theme::heading())
                .color(p.ink),
        );
        let button =
            |offset: f32| Rect::from_center_size(pos2(area.right() - offset, y), vec2(30.0, 30.0));
        let x = match self.window_size.tools_position() {
            ToolsPosition::Left => area.left() + 286.0,
            ToolsPosition::Center => area.center().x,
            ToolsPosition::Right => area.right() - 236.0,
        };
        let compare = Rect::from_center_size(pos2(x, y), vec2(144.0, 35.0));
        if action(ui, compare, Action::Compare, self.label(109), true).clicked() {
            self.open_comparison(&[]);
        }
        ui.painter().vline(
            area.right() - 150.0,
            y - 11.0..=y + 11.0,
            Stroke::new(1.0, p.line),
        );
        let mut tools = ui.new_child(UiBuilder::new().max_rect(area));
        tools.visuals_mut().override_text_color = Some(p.muted);
        if tools
            .place(button(37.0), |ui: &mut Ui| {
                icons::about(ui, self.label(153))
            })
            .clicked()
        {
            self.about.open();
        }
        let theme_label = format!("{} · {}", self.label(4), self.label(theme_id(self.theme)));
        if tools
            .place(button(76.0), |ui: &mut Ui| {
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
            _ => self.label(5),
        };
        let language_label = format!("{} · {language}", self.label(3));
        if tools
            .place(button(115.0), |ui: &mut Ui| {
                icons::globe(ui, &language_label)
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
            RichText::new(self.label(267))
                .size(if narrow { 20.0 } else { 23.0 })
                .family(theme::heading())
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
            Label::new(RichText::new(count).color(p.muted).size(14.0)),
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
            self.batch_summary = Summary::default();
            self.completed_summary = None;
            self.folder = None;
            self.folder_failure = None;
            self.folder_requests.clear();
            ui.ctx().request_repaint();
        }
        for error in [&self.folder_failure, &self.comparison_failure]
            .into_iter()
            .flatten()
        {
            let strip = line(list, list.top(), 24.0);
            let mut child = ui.new_child(UiBuilder::new().max_rect(strip));
            self.show_error(&mut child, error);
            list.min.y += 26.0;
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
            self.show_queue(&mut queue, self.worker.is_some());
        }
    }

    fn drop_zone(&mut self, ui: &mut Ui, area: Rect, enabled: bool) {
        let p = Palette::new(ui);
        let over = ui.input(|input| !input.raw.hovered_files.is_empty());
        let mut border = vec![];
        egui::epaint::tessellator::path::rounded_rectangle(
            &mut border,
            egui::epaint::RoundedRect::new(area.shrink(1.0), 14.0),
        );
        border.push(border[0]);
        let stroke = Stroke::new(1.5, if over { theme::CONVERT_ACCENT } else { p.line });
        ui.painter()
            .extend(egui::Shape::dashed_line(&border, stroke, 7.0, 5.0));
        let center = area.center();
        let compact = area.height() < 310.0;
        let art = if compact {
            Rect::from_center_size(center - vec2(0.0, 48.0), vec2(145.0, 99.0))
        } else {
            Rect::from_center_size(center - vec2(0.0, 53.0), vec2(200.0, 136.0))
        };
        let center = center - vec2(0.0, if compact { 24.0 } else { 0.0 });
        if self.scans_pending == 0 {
            icons::empty_art(ui, art);
        } else {
            ui.place(art, egui::Spinner::new().size(36.0));
        }
        let hint = self.label(if self.scans_pending > 0 { 149 } else { 277 });
        ui.place(
            line(area, center.y + 22.0, 30.0),
            Label::new(
                RichText::new(hint)
                    .size(if area.width() < 540.0 { 18.0 } else { 21.0 })
                    .family(theme::heading())
                    .color(p.ink),
            )
            .truncate(),
        );
        ui.place(
            line(area, center.y + 57.0, 21.0),
            Label::new(RichText::new(self.label(278)).size(14.0).color(p.muted)),
        );
        let add = Rect::from_center_size(center + vec2(0.0, 118.0), vec2(210.0, 44.0));
        if action(ui, add, Action::Import, self.label(151), enabled).clicked() {
            self.add_dialog = Some(crate::jobs::pick_images(
                ui.ctx(),
                self.label(65).into(),
                crate::jobs::IMAGE_EXTENSIONS,
            ));
        }
    }

    fn settings(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let short = area.height() < 600.0;
        let width_padding = if area.width() < 300.0 { 14.0 } else { 24.0 };
        let panel = area.shrink2(vec2(width_padding, if short { 12.0 } else { 26.0 }));
        let top = panel.top();
        let busy = self.worker.is_some();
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
            RichText::new(self.label(268))
                .family(theme::heading())
                .size(18.0)
                .color(p.ink),
        );
        let height = if short { 35.0 } else { 44.0 };
        let gap = if short { 21.0 } else { 28.0 };
        let mut field = |caption: &str, y: f32| {
            label(
                ui,
                line(panel, y, 20.0),
                RichText::new(caption).size(14.0).color(p.ink),
            );
            line(panel, y + gap, height)
        };
        let format = field(self.label(73), top + if short { 37.0 } else { 60.0 });
        let mode = field(
            self.label(110),
            format.bottom() + if short { 9.0 } else { 24.0 },
        );
        let folder = field(
            self.label(9),
            mode.bottom() + if short { 9.0 } else { 56.0 },
        );
        let formats = OutputFormat::ALL.map(|format| (format, format.name(), self.label(73)));
        segments(ui, format, &mut self.format, &formats, !busy);
        let choices = [
            (OptimizationMode::Best, self.label(111), self.label(114)),
            (OptimizationMode::Balance, self.label(112), self.label(115)),
            (OptimizationMode::Cheap, self.label(113), self.label(116)),
        ];
        segments(ui, mode, &mut self.mode, &choices, !busy);
        if !short {
            let hint = choices
                .iter()
                .find(|(value, ..)| self.mode == *value)
                .unwrap()
                .2;
            let mut hint_ui =
                ui.new_child(UiBuilder::new().max_rect(line(panel, mode.bottom() + 7.0, 40.0)));
            hint_ui.add(Label::new(RichText::new(hint).size(12.5).color(p.muted)).wrap());
        }
        let picking = self.folder_picker.is_some() || self.add_dialog.is_some();
        let title = self
            .folder
            .as_deref()
            .map(|path| display_name(ui, path))
            .unwrap_or_else(|| self.label(271).into());
        let hint = self
            .folder
            .as_deref()
            .map(|path| display_path(ui, path))
            .unwrap_or_else(|| self.label(10).into());
        if action(ui, folder, Action::Pick, &title, !busy && !picking)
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
        self.progress(ui, stats);
        let retry = self.pending_count() == 0 && self.errors > 0;
        let (kind, title, enabled) = if let Some(worker) = &self.worker {
            (
                Action::Cancel,
                130,
                !worker.cancelled.load(Ordering::Relaxed),
            )
        } else {
            (
                Action::Convert,
                if retry { 241 } else { 22 },
                (self.pending_count() > 0 || retry) && self.scans_pending == 0 && !picking,
            )
        };
        if action(ui, convert, kind, self.label(title), enabled).clicked() {
            if let Some(worker) = &self.worker {
                worker.cancelled.store(true, Ordering::Relaxed);
            } else if retry {
                self.retry_failures(ui.ctx());
            } else {
                self.convert_or_pick_folder(ui.ctx());
            }
        }
    }

    fn progress(&mut self, ui: &mut Ui, area: Rect) {
        let p = Palette::new(ui);
        let total = self.queue.len().saturating_sub(self.excluded);
        if self.queue.is_empty() {
            let mut child =
                ui.new_child(UiBuilder::new().max_rect(line(area, area.bottom() - 40.0, 40.0)));
            child.add(
                Label::new(
                    RichText::new(self.label(if self.scans_pending > 0 { 149 } else { 279 }))
                        .size(13.0)
                        .color(p.muted),
                )
                .wrap(),
            );
            return;
        }
        let done = total.saturating_sub(self.pending_count());
        let fraction = done as f32 / total.max(1) as f32;
        let bottom = area.bottom();
        let status = line(area, bottom - 80.0, 22.0);
        let text = format!(
            "{}  {} {} {}",
            self.label(if self.errors > 0 { 275 } else { 135 }),
            done,
            self.label(276),
            total
        );
        label(
            ui,
            status.with_max_x(status.right() - 45.0),
            RichText::new(&text).color(p.ink).size(14.0),
        )
        .on_hover_text(text);
        let percent = format!("{}%", done.saturating_mul(100) / total.max(1));
        let right = |ui: &mut Ui, rect: Rect, text: String, color| {
            let mut child = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            child.add(Label::new(RichText::new(text).size(14.0).color(color)).truncate());
        };
        right(ui, status, percent, p.muted);
        let track = line(area, bottom - 49.0, 7.0);
        ui.painter().rect_filled(track, 4, p.subtle);
        if done > 0 {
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
            RichText::new(self.label(if growth { 139 } else { 138 }))
                .size(13.5)
                .color(p.muted),
        );
        right(ui, saved, size, value_color);
        let info = line(area, bottom - 111.0, 27.0);
        let working = self.worker.is_some();
        if working || self.scans_pending > 0 {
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
