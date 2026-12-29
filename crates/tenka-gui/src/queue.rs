use std::path::PathBuf;

use eframe::egui::{
    self, Align, Button, CursorIcon, Label, Layout, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder,
    pos2, scroll_area::ScrollBarVisibility, vec2,
};

use crate::{
    Catalog, Conversion, QueueEntry, Status, Tenka, display_name, display_path,
    icons::{self, Glyph},
    image_info::Source,
    jobs, theme,
    workspace::{Palette, divider, label, line, menu_item, popup},
};

struct Columns {
    split: f32,
    min: f32,
    max: f32,
    original: f32,
    actions: f32,
    compact: bool,
}

impl Columns {
    fn new(width: f32, fraction: f32) -> Self {
        let compact = width < 600.0;
        let (original, actions, min_name, min_output) = if compact {
            (87.0_f32, 87.0, 158.0, 112.0)
        } else {
            (107.0, 105.0, 196.0, 171.0)
        };
        let min = (original + min_name).min(width * 0.55);
        let max = (width - actions - min_output).max(min);
        let split = (width * fraction).clamp(min, max);
        Self {
            split,
            min,
            max,
            original,
            actions,
            compact,
        }
    }

    fn cells(&self, row: Rect) -> [Rect; 4] {
        let (source, right) = row.split_left_right_at_x(row.left() + self.split);
        let (file, original) = source.split_left_right_at_x(source.right() - self.original);
        let (output, actions) = right.split_left_right_at_x(row.right() - self.actions);
        let inset = if self.compact {
            0.0
        } else {
            (output.width() - 185.0).clamp(0.0, 20.0)
        };
        let original = original.with_min_x(original.left() + inset);
        let output = output.with_min_x(output.left() + inset);
        [file, original, output, actions]
    }
}

enum RowAction {
    Info(PathBuf, Source),
    Reveal(PathBuf),
    Compare([PathBuf; 2]),
    Reconvert(usize),
    Remove(usize),
}

impl Tenka {
    pub(super) fn show_queue(&mut self, ui: &mut Ui, busy: bool) {
        self.thumbnails.begin_frame(ui.ctx());
        let p = Palette::new(ui);
        let bounds = ui.available_rect_before_wrap();
        let scroll = egui::style::ScrollStyle::solid();
        let row_height = if bounds.width() < 600.0 || bounds.height() < 410.0 {
            64.0
        } else {
            82.0
        };
        let (head, viewport) = bounds.split_top_bottom_at_y(bounds.top() + 37.0);
        let content_height = self.queue.len() as f32 * row_height;
        let scrolls = content_height > viewport.height();
        let width = bounds.width()
            - if scrolls {
                scroll.allocated_width()
            } else {
                0.0
            };
        let columns = Columns::new(width, self.file_column_fraction);
        let table = bounds.with_max_x(bounds.left() + width);
        let header = table.with_max_y(head.bottom());
        ui.painter().rect_filled(header, 7, p.panel);
        for (area, title) in columns.cells(header).into_iter().zip([28, 270, 76]) {
            let inset = if title == 28 { 12.0 } else { 7.0 };
            label(
                ui,
                area.with_min_x(area.left() + inset),
                theme::text(self.label(title), 13.0, 470.0).color(p.muted),
            );
        }
        let mut action = None;
        let mut list = ui.new_child(UiBuilder::new().max_rect(viewport));
        list.spacing_mut().item_spacing.y = 0.0;
        list.spacing_mut().scroll = scroll;
        let mut scroll_area = ScrollArea::vertical()
            .id_salt("queue_rows")
            .auto_shrink([false, false])
            .max_height(viewport.height())
            .min_scrolled_height(0.0)
            .scroll_bar_visibility(if scrolls {
                ScrollBarVisibility::AlwaysVisible
            } else {
                ScrollBarVisibility::AlwaysHidden
            });
        let jump_id = ui.scope_id().with("queue_jump");
        let now = ui.input(|input| input.time);
        if let Some(index) = self.queue_jump.take()
            && let Some(entry) = self.queue.get(index)
        {
            ui.data_mut(|data| data.insert_temp(jump_id, (jump_id.with(&entry.input.key), now)));
            let center = (index as f32 + 0.5) * row_height;
            let offset = (center - viewport.height() * 0.5)
                .clamp(0.0, (content_height - viewport.height()).max(0.0));
            scroll_area = scroll_area.vertical_scroll_offset(offset);
        }
        let jump = ui
            .data(|data| data.get_temp::<(egui::Id, f64)>(jump_id))
            .filter(|(_, start)| now - start < 1.6);
        let allow_reconvert = !busy && self.pending_count() == 0;
        let stopping = self.stopping();
        scroll_area.show_rows(&mut list, row_height, self.queue.len(), |ui, rows| {
            ui.set_clip_rect(ui.clip_rect().intersect(viewport));
            ui.visuals_mut().override_text_color = Some(p.muted);
            for index in rows {
                let (row, _) = ui.allocate_exact_size(vec2(width, row_height), Sense::hover());
                if !ui.is_rect_visible(row) {
                    continue;
                }
                let mut row_ui = ui.new_child(UiBuilder::new().id_salt(index).max_rect(row));
                let ui = &mut row_ui;
                let hovered = ui.rect_contains_pointer(row);
                let highlight = ui
                    .ctx()
                    .animate_bool_responsive(ui.scope_id().with("row_hover"), hovered);
                if highlight > 0.0 {
                    ui.painter()
                        .rect_filled(row, 8, p.panel.gamma_multiply(highlight));
                }
                let [file, original, output, buttons] = columns.cells(row);
                let entry = &self.queue[index];
                if let Some((id, start)) = jump
                    && id == jump_id.with(&entry.input.key)
                {
                    let opacity = ((start + 1.6 - now) / 0.4).min(1.0) as f32;
                    let color = if entry.status.failure().is_some() {
                        ui.visuals().error_fg_color
                    } else {
                        p.secondary
                    }
                    .gamma_multiply(opacity);
                    ui.painter().rect(
                        row,
                        8,
                        color.gamma_multiply(0.1),
                        Stroke::new(1.5, color),
                        egui::StrokeKind::Inside,
                    );
                    ui.ctx()
                        .request_repaint_after_secs((start + 1.2 - now).max(0.0) as f32);
                }
                let path = &entry.input.path;
                let is_file = !matches!(entry.status, Status::ScanFailed { .. });
                let mut name_rect =
                    file.shrink2(vec2(if columns.compact { 6.0 } else { 12.0 }, 0.0));
                let size = if columns.compact {
                    vec2(48.0, 36.0)
                } else {
                    vec2(64.0, 48.0)
                };
                let thumb =
                    Rect::from_center_size(name_rect.left_center() + vec2(size.x / 2.0, 0.0), size);
                let texture = is_file
                    .then(|| self.thumbnails.get(ui.ctx(), path))
                    .flatten();
                ui.painter().rect_filled(thumb, 7, p.subtle);
                if let Some(id) = texture {
                    egui::Image::new((id, size))
                        .corner_radius(7)
                        .paint_at(ui, thumb);
                } else {
                    icons::draw(
                        ui,
                        thumb.center(),
                        if is_file { Glyph::Photo } else { Glyph::Folder },
                        p.muted,
                    );
                }
                if is_file {
                    let preview = ui
                        .interact(thumb, ui.scope_id().with("preview"), Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(self.label(273));
                    preview.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, self.label(273))
                    });
                    theme::focus_ring(ui, &preview, 7);
                    if preview.clicked() {
                        action = Some(RowAction::Info(path.clone(), Source::Original));
                    }
                }
                name_rect.min.x = thumb.right() + if columns.compact { 8.0 } else { 14.0 };
                let dimensions = self
                    .thumbnails
                    .dimensions(path)
                    .or_else(|| entry.size.get()?.dimensions);
                file_label(ui, name_rect, entry, dimensions, &self.catalog);
                let bytes = entry
                    .status
                    .output()
                    .map(|c| c.source_bytes as u64)
                    .or_else(|| entry.size.get()?.bytes);
                let before = bytes
                    .map(|size| self.catalog.file_size(size))
                    .unwrap_or_else(|| "—".into());
                label(
                    ui,
                    original.shrink2(vec2(6.0, 0.0)),
                    theme::text(&before, if columns.compact { 12.5 } else { 14.0 }, 450.0)
                        .color(p.secondary),
                )
                .on_hover_text(before);
                if let Some(output) =
                    output_cell(ui, output, &entry.status, &self.catalog, stopping)
                {
                    action = Some(output);
                }
                let step = buttons.width() / 3.0;
                let button = |col: f32| {
                    Rect::from_center_size(
                        pos2(buttons.left() + step * (col + 0.5), row.center().y),
                        vec2(28.0, 28.0),
                    )
                };
                let previous = entry.status.output().is_none();
                let result = entry
                    .status
                    .output()
                    .or_else(|| self.previous_output(index));
                if let Some(result) = result {
                    let hint = self.label(if !result.can_compare {
                        242
                    } else if previous {
                        315
                    } else {
                        122
                    });
                    if ui
                        .place(button(0.0), |ui: &mut Ui| {
                            icons::compare(ui, hint, result.can_compare)
                        })
                        .on_disabled_hover_text(hint)
                        .clicked()
                    {
                        action = Some(RowAction::Compare([path.to_owned(), result.path.clone()]));
                    }
                }
                if is_file
                    && ui
                        .place(button(1.0), |ui: &mut Ui| icons::about(ui, self.label(273)))
                        .clicked()
                {
                    action = Some(RowAction::Info(path.to_owned(), Source::Original));
                }
                let more = ui
                    .place(button(2.0), Button::new("").frame_when_inactive(false))
                    .on_hover_text(self.label(272));
                more.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, self.label(272))
                });
                icons::draw(ui, more.rect.center(), Glyph::More, p.muted);
                theme::focus_ring(ui, &more, 7);
                popup(
                    egui::Popup::menu(&more)
                        .align(egui::RectAlign::BOTTOM_END)
                        .gap(5.0)
                        .accessible_name(self.label(272)),
                    292.0,
                    |ui| {
                        if is_file && menu_item(ui, Glyph::Photo, self.label(273)).clicked() {
                            action = Some(RowAction::Info(path.to_owned(), Source::Original));
                        }
                        if menu_item(ui, Glyph::Folder, self.label(134)).clicked() {
                            action = Some(RowAction::Reveal(path.to_owned()));
                        }
                        if let Some(result) = result {
                            ui.separator();
                            if menu_item(
                                ui,
                                Glyph::Info,
                                self.label(if previous { 313 } else { 274 }),
                            )
                            .clicked()
                            {
                                action = Some(RowAction::Info(result.path.clone(), Source::Result));
                            }
                            if menu_item(
                                ui,
                                Glyph::FolderOpen,
                                self.label(if previous { 314 } else { 70 }),
                            )
                            .clicked()
                            {
                                action = Some(RowAction::Reveal(result.path.clone()));
                            }
                        }
                        ui.separator();
                        if matches!(entry.status, Status::Done(Ok(_))) {
                            let repeatable = entry.repeatable(self.folder.as_deref(), None);
                            let again = ui
                                .add_enabled_ui(allow_reconvert && repeatable, |ui| {
                                    menu_item(ui, Glyph::Reset, self.label(310))
                                })
                                .inner;
                            if again.clicked() {
                                action = Some(RowAction::Reconvert(index));
                            } else if !repeatable {
                                again.on_disabled_hover_text(
                                    self.label(if self.folder.is_some() { 265 } else { 271 }),
                                );
                            }
                        }
                        if ui
                            .add_enabled_ui(!busy, |ui| {
                                menu_item(ui, Glyph::Trash, self.label(121))
                            })
                            .inner
                            .clicked()
                        {
                            action = Some(RowAction::Remove(index));
                        }
                        if action.is_some() {
                            ui.close();
                        }
                    },
                );
                if index + 1 < self.queue.len() {
                    ui.painter()
                        .hline(row.x_range(), row.bottom(), Stroke::new(1.0, p.line));
                }
            }
        });
        let x = table.left() + columns.split;
        let handle = table.with_min_x(x).with_max_x(x);
        ui.painter().vline(
            x,
            header.top() + 10.0..=header.bottom() - 10.0,
            Stroke::new(1.0, p.line),
        );
        let dx = divider(ui, handle, "queue_column_divider", false);
        if dx != 0.0 {
            self.file_column_fraction =
                (columns.split + dx).clamp(columns.min, columns.max) / width;
            ui.ctx().request_repaint();
        }
        match action {
            Some(RowAction::Reconvert(index)) if allow_reconvert => {
                self.reconvert_entry(ui.ctx(), index);
            }
            Some(RowAction::Remove(index)) if !busy => {
                self.remove_entry(index);
                ui.ctx().request_repaint();
            }
            Some(RowAction::Compare(paths)) => self.open_comparison(&paths),
            Some(RowAction::Info(path, source)) => self.image_info.open(path, source),
            Some(RowAction::Reveal(path)) => {
                self.folder_failure = None;
                self.folder_requests.push(jobs::reveal_file(ui.ctx(), path));
            }
            _ => {}
        }
    }
}

fn file_label(
    ui: &mut Ui,
    area: Rect,
    entry: &QueueEntry,
    dimensions: Option<(u32, u32)>,
    catalog: &Catalog,
) {
    let p = Palette::new(ui);
    let path = &entry.input.path;
    let error = entry.status.failure();
    let sub = error
        .map(|e| e.summary(catalog))
        .or_else(|| dimensions.map(|(w, h)| format!("{w} × {h}")));
    let center = area.center().y;
    let y = if sub.is_some() {
        center - 22.0
    } else {
        center - 11.0
    };
    label(
        ui,
        line(area, y, 22.0),
        theme::text(
            display_name(ui, path),
            if area.width() < 125.0 { 13.0 } else { 15.0 },
            590.0,
        )
        .color(p.ink),
    )
    .on_hover_text(display_path(ui, path));
    if let Some(text) = sub {
        let color = if error.is_some() {
            ui.visuals().error_fg_color
        } else {
            p.muted
        };
        let hint = error
            .map(|e| e.description(catalog))
            .unwrap_or_else(|| text.clone());
        label(
            ui,
            line(area, center + 2.0, 20.0),
            theme::text(text, 13.0, 400.0).color(color),
        )
        .on_hover_text(hint);
    }
}

fn output_cell(
    ui: &mut Ui,
    area: Rect,
    status: &Status,
    catalog: &Catalog,
    stopping: bool,
) -> Option<RowAction> {
    let p = Palette::new(ui);
    let area = area.shrink2(vec2(7.0, 0.0));
    let mut origin = area.left_center() + vec2(8.0, 0.0);
    if let Some(result) = status.output() {
        let growth = result.bytes > result.source_bytes;
        let color = if growth {
            ui.visuals().warn_fg_color
        } else {
            p.success
        };
        let stacked = area.width() < 215.0;
        if stacked {
            origin.y -= 12.0;
        }
        icons::draw(ui, origin, Glyph::Check, color);
        let badge = Rect::from_min_size(
            if stacked {
                pos2(
                    (area.left() + 63.0).min(area.right() - 54.0),
                    area.center().y + 2.0,
                )
            } else {
                pos2(area.left() + 161.0, origin.y - 12.0)
            },
            vec2(54.0, 24.0),
        );
        let format = badge
            .translate(vec2(-44.0, 0.0))
            .with_max_x(badge.left() - 4.0);
        if let Some(ext) = result.path.extension().and_then(|ext| ext.to_str()) {
            label(
                ui,
                format,
                theme::text(format!(".{ext}"), 12.0, 530.0).color(p.secondary),
            )
            .on_hover_text(display_path(ui, &result.path));
        }
        let value = line(area, origin.y - 11.0, 22.0)
            .with_min_x(area.left() + if stacked { 19.0 } else { 24.0 });
        let value = if stacked {
            value
        } else {
            value.with_max_x(format.left() - 4.0)
        };
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(value)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let mut action = None;
        let response = child
            .add(
                Label::new(
                    theme::text(
                        catalog.file_size(result.bytes as u64),
                        if stacked { 12.5 } else { 14.0 },
                        500.0,
                    )
                    .color(p.ink),
                )
                .truncate()
                .sense(Sense::click()),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(display_path(ui, &result.path));
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect.expand(1.0),
                4,
                Stroke::new(2.0, p.ink),
                egui::StrokeKind::Outside,
            );
        }
        if response.clicked() {
            action = Some(RowAction::Info(result.path.clone(), Source::Result));
        }
        popup(egui::Popup::context_menu(&response), 264.0, |ui| {
            if menu_item(ui, Glyph::FolderOpen, catalog.text(70)).clicked() {
                action = Some(RowAction::Reveal(result.path.clone()));
                ui.close();
            }
        });
        ui.painter().rect_filled(
            badge,
            6,
            if growth {
                color.gamma_multiply(0.16)
            } else {
                p.badge
            },
        );
        let change = ui.place(
            badge,
            Label::new(theme::text(size_change(result), 13.0, 600.0).color(color)).truncate(),
        );
        if growth {
            change.on_hover_text(catalog.text(129));
        }
        return action;
    }
    let (id, detail, color) = match status {
        Status::Pending => (24, 24, p.muted),
        Status::Running if stopping => (311, 311, p.ink),
        Status::Running => (25, 25, p.ink),
        Status::Excluded => (266, 265, p.muted),
        Status::Done(Ok(None)) => (141, 107, p.muted),
        Status::ScanFailed { .. } | Status::Done(Err(_)) => (280, 280, ui.visuals().error_fg_color),
        Status::Done(Ok(Some(_))) => unreachable!(),
    };
    let mut text = area;
    if matches!(status, Status::Pending | Status::Running) {
        if matches!(status, Status::Running) {
            ui.place(
                Rect::from_center_size(origin, vec2(16.0, 16.0)),
                egui::Spinner::new().size(15.0).color(theme::CONVERT_ACCENT),
            );
        } else {
            icons::draw(ui, origin, Glyph::Clock, color);
        }
        text.min.x += 22.0;
    }
    let hint = status
        .failure()
        .map(|error| error.description(catalog))
        .unwrap_or_else(|| catalog.text(detail).to_owned());
    label(
        ui,
        text,
        theme::text(catalog.text(id), 13.0, 430.0).color(color),
    )
    .on_hover_text(hint);
    None
}

fn size_change(output: &Conversion) -> String {
    let delta = output.savings();
    if delta == 0 || output.source_bytes == 0 {
        return "0%".into();
    }
    let amount = (delta.unsigned_abs() as f64 * 100.0 / output.source_bytes as f64).round();
    let sign = if delta < 0 { "+" } else { "−" };
    if amount < 1.0 {
        format!("{sign}<1%")
    } else {
        format!("{sign}{amount:.0}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{render_ui, text_position};

    #[test]
    fn result_extension_is_visible_next_to_savings_at_both_widths() {
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let catalog = Catalog::new("en");
        for width in [112.0, 260.0] {
            let area = Rect::from_min_size(pos2(24.0, 20.0), vec2(width, 64.0));
            let status = Status::Done(Ok(Some(Conversion {
                path: "photo.webp".into(),
                can_compare: true,
                source_bytes: 2048,
                bytes: 1024,
            })));
            let frame = render_ui(&ctx, Default::default(), |ui| {
                output_cell(ui, area, &status, &catalog, false);
            });
            let extension = text_position(&frame, ".webp").unwrap();
            let savings = text_position(&frame, "−50%").unwrap();
            assert!(extension.x < savings.x && area.contains(extension) && area.contains(savings));
            assert!(text_position(&frame, "1.0 KiB").is_some());
        }
    }

    #[test]
    fn divider_keeps_names_and_results_visible_at_both_limits() {
        for width in [453.0, 470.0, 599.0, 600.0, 710.0, 1400.0] {
            for fraction in [0.0, 0.5, 1.0] {
                let cols = Columns::new(width, fraction);
                let row = Rect::from_min_size(pos2(25.0, 80.0), vec2(width, 64.0));
                let [file, original, output, actions] = cols.cells(row);
                assert!(file.width() >= 150.0 && original.width() >= 87.0);
                assert!(output.width() >= 112.0 && actions.width() >= 87.0);
                assert_eq!(actions.right(), row.right());
            }
        }
    }

    #[test]
    fn size_change_distinguishes_growth_small_savings_and_no_change() {
        for (bytes, expected) in [
            (380, "−62%"),
            (999, "−<1%"),
            (1000, "0%"),
            (1001, "+<1%"),
            (1100, "+10%"),
        ] {
            let output = Conversion {
                path: "photo.jxl".into(),
                can_compare: true,
                source_bytes: 1000,
                bytes,
            };
            assert_eq!(size_change(&output), expected);
        }
    }
}
