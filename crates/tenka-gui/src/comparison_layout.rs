use crate::{theme, workspace::Palette};
use eframe::egui::{self, Color32, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

const LAYOUT_FILE: &str = "comparison-layouts.json";

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Layout {
    // Each image count has its own row heights and one set of column widths per row.
    grids: BTreeMap<usize, Vec<Vec<f32>>>,
    #[serde(skip)]
    changed: BTreeSet<usize>,
    #[serde(skip)]
    import_legacy: bool,
}

fn boundaries(count: usize, length: f32, saved: &[f32]) -> Vec<f32> {
    let minimum = 64.0_f32.min(length / count as f32 * 0.8);
    let mut result = vec![0.0];
    for index in 1..count {
        let desired = saved
            .get(index - 1)
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(index as f32 / count as f32)
            * length;
        let last = length - minimum * (count - index) as f32;
        let first = (result[index - 1] + minimum).min(last);
        result.push(desired.clamp(first, last));
    }
    result.push(length);
    result
}

impl Layout {
    fn directory() -> Option<PathBuf> {
        eframe::storage_dir(&format!("{}.compare", crate::APP_ID))
    }

    fn read(dir: &Path) -> io::Result<Option<Self>> {
        match fs::read(dir.join(LAYOUT_FILE)) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn load(storage: Option<&dyn eframe::Storage>) -> io::Result<Self> {
        let legacy = storage.and_then(|s| s.get_string("comparison_layout"));
        Self::load_from(Self::directory().as_deref(), legacy.as_deref())
    }

    fn load_from(dir: Option<&Path>, legacy: Option<&str>) -> io::Result<Self> {
        if let Some(dir) = dir
            && let Some(saved) = Self::read(dir)?
        {
            return Ok(saved);
        }
        let Some(json) = legacy else {
            return Ok(Self::default());
        };
        let mut layout: Self = serde_json::from_str(json)?;
        layout.import_legacy = true;
        Ok(layout)
    }

    pub(super) fn save(&mut self) -> io::Result<()> {
        if self.changed.is_empty() && !self.import_legacy {
            return Ok(());
        }
        let dir = Self::directory().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        fs::create_dir_all(&dir)?;
        self.save_to(&dir)
    }

    fn save_to(&mut self, dir: &Path) -> io::Result<()> {
        if self.changed.is_empty() && !self.import_legacy {
            return Ok(());
        }
        // eframe keeps a private snapshot per process. Merge under a stable lock before replacing the file.
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("comparison-layouts.lock"))?;
        lock.lock()?;
        let mut latest = Self::read(dir)?.unwrap_or_default();
        for (&count, grid) in &self.grids {
            if self.changed.contains(&count) || !latest.grids.contains_key(&count) {
                latest.grids.insert(count, grid.clone());
            }
        }
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, &latest)?;
        file.as_file().sync_all()?;
        file.persist(dir.join(LAYOUT_FILE))?;
        *self = latest;
        Ok(())
    }

    pub(super) fn cells(&self, area: Rect, count: usize, captions: bool) -> Vec<Rect> {
        let rows = super::comparison::row_count(count);
        let cuts = |axis| {
            self.grids
                .get(&count)
                .and_then(|grid| grid.get(axis))
                .map_or(&[][..], Vec::as_slice)
        };
        let y = boundaries(
            rows,
            area.height().max(0.0),
            if captions { &[] } else { cuts(0) },
        );
        let mut cells = Vec::with_capacity(count);
        for row in 0..rows {
            let columns = count / rows + usize::from(row < count % rows);
            let x = boundaries(columns, area.width().max(0.0), cuts(row + 1));
            for pair in x.windows(2) {
                cells.push(Rect::from_min_max(
                    area.min + vec2(pair[0], y[row]),
                    area.min + vec2(pair[1], y[row + 1]),
                ));
            }
        }
        cells
    }

    pub(super) fn handles(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        cells: &[Rect],
        split: bool,
        hint: &str,
    ) -> bool {
        let count = cells.len();
        let rows = super::comparison::row_count(count);
        let mut offset = 0;
        let mut released = false;
        for row in 0..rows {
            let columns = count / rows + usize::from(row < count % rows);
            for col in 0..columns {
                let cell = cells[offset + col];
                let (axis, index, length, parts, hit, cursor) = if col > 0 {
                    (
                        row + 1,
                        col,
                        area.width(),
                        columns,
                        Rect::from_center_size(cell.left_center(), vec2(10.0, cell.height())),
                        egui::CursorIcon::ResizeHorizontal,
                    )
                } else if row > 0 {
                    (
                        0,
                        row,
                        area.height(),
                        rows,
                        Rect::from_center_size(
                            pos2(area.center().x, cell.top()),
                            vec2(area.width(), 10.0),
                        ),
                        egui::CursorIcon::ResizeVertical,
                    )
                } else {
                    continue;
                };
                let id = ui.scope_id().with(("divider", count, axis, index));
                let mut response = ui.interact(hit, id, Sense::drag());
                let grip = split
                    && hit.width().max(hit.height()) > 60.0
                    && cell.width().min(cell.height()) >= 40.0;
                let center = if axis == 0 {
                    cell.center_top()
                } else {
                    cell.left_center()
                };
                if grip {
                    response |= ui.interact(
                        Rect::from_center_size(center, Vec2::splat(30.0)),
                        id.with("grip"),
                        Sense::drag(),
                    );
                }
                released |= response.drag_stopped();
                let response = response
                    .on_hover_and_drag_cursor(cursor)
                    .on_hover_text(hint);
                let active = ui
                    .ctx()
                    .animate_bool_responsive(id, response.hovered() || response.dragged());
                let tangent = if axis == 0 { Vec2::X } else { Vec2::Y };
                let normal = if axis == 0 { Vec2::Y } else { Vec2::X };
                let span = tangent * hit.size() * 0.5;
                let line = [hit.center() - span, hit.center() + span];
                let painter = ui.painter_at(area);
                if split {
                    painter.line_segment(line, Stroke::new(3.0, Color32::from_black_alpha(95)));
                    painter.line_segment(
                        line,
                        Stroke::new(
                            1.5,
                            Color32::WHITE.lerp_to_gamma(theme::CONVERT_ACCENT, active),
                        ),
                    );
                    if grip {
                        let radius = 13.0 + 1.5 * active;
                        painter.circle(
                            center,
                            radius,
                            Color32::WHITE.lerp_to_gamma(theme::CONVERT_ACCENT, active),
                            Stroke::new(1.0, Color32::from_black_alpha(45)),
                        );
                        for side in [-1.0, 1.0] {
                            let tip = center + normal * side * 6.0;
                            let start = center + normal * side * 3.0;
                            painter.line(
                                vec![start - tangent * 3.0, tip, start + tangent * 3.0],
                                Stroke::new(1.6, theme::ACCENT_TEXT),
                            );
                        }
                    }
                } else {
                    let p = Palette::new(ui);
                    let color = p.muted.lerp_to_gamma(theme::CONVERT_ACCENT, active);
                    painter
                        .line_segment(line, Stroke::new(1.0, p.line.lerp_to_gamma(color, active)));
                    let offset = tangent * (span.length() * 0.5).min(12.0);
                    painter
                        .line_segment([center - offset, center + offset], Stroke::new(2.5, color));
                }
                if length > 0.0 && response.dragged() {
                    let grid = self.grids.entry(count).or_default();
                    grid.resize_with(rows + 1, Vec::new);
                    let mut cuts = boundaries(parts, length, &grid[axis]);
                    let minimum = 64.0_f32.min(length / parts as f32 * 0.8);
                    let delta = if axis == 0 {
                        response.drag_delta().y
                    } else {
                        response.drag_delta().x
                    };
                    let low = cuts[index - 1] + minimum;
                    let high = cuts[index + 1] - minimum;
                    cuts[index] = (cuts[index] + delta).clamp(low, high.max(low));
                    grid[axis] = cuts[1..parts].iter().map(|value| value / length).collect();
                    self.changed.insert(count);
                    ui.ctx().request_repaint();
                }
            }
            offset += columns;
        }
        released
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_windows_merge_changes_and_leave_unmodified_grids_alone() {
        let legacy = r#"{"grids":{"2":[[],[0.5]],"4":[[0.55],[],[]]}}"#;
        for reverse in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path();
            let load = || Layout::load_from(Some(dir), Some(legacy)).unwrap();
            let mut first = load();
            let mut second = load();
            first.grids.insert(2, vec![vec![], vec![0.6]]);
            first.changed.insert(2);
            second.grids.insert(3, vec![vec![], vec![0.2, 0.7]]);
            second.changed.insert(3);
            if reverse {
                second.save_to(dir).unwrap();
                first.save_to(dir).unwrap();
            } else {
                first.save_to(dir).unwrap();
                second.save_to(dir).unwrap();
            }
            let restarted = load();
            assert_eq!(restarted.grids[&2][1], [0.6]);
            assert_eq!(restarted.grids[&3][1], [0.2, 0.7]);
            assert_eq!(restarted.grids[&4][0], [0.55]);
            assert!(!restarted.import_legacy);
            assert!(restarted.changed.is_empty());
        }
    }

    #[test]
    fn failed_migration_is_retryable_and_does_not_overwrite_unreadable_data() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let legacy = r#"{"grids":{"2":[[],[0.4]]}}"#;
        let mut layout = Layout::load_from(Some(dir), Some(legacy)).unwrap();
        let path = dir.join(LAYOUT_FILE);
        fs::write(&path, b"incomplete").unwrap();
        assert!(layout.save_to(dir).is_err());
        assert!(layout.import_legacy);
        assert_eq!(fs::read(&path).unwrap(), b"incomplete");
        fs::remove_file(&path).unwrap();
        layout.save_to(dir).unwrap();
        let restarted = Layout::load_from(Some(dir), None).unwrap();
        assert_eq!(restarted.grids[&2][1], [0.4]);
    }

    #[test]
    fn narrow_windows_allow_fractional_minimums() {
        for count in 2..40 {
            for width in 1..900 {
                let cuts = boundaries(count, width as f32, &[1.0; 40]);
                assert!(cuts.windows(2).all(|p| p[0] < p[1]));
            }
        }
    }

    #[test]
    fn dragging_each_axis_changes_only_its_neighbors() {
        use egui::{Context, Event, RawInput, Theme};
        for theme in [Theme::Light, Theme::Dark] {
            for (start, delta) in [
                (pos2(300.0, 100.0), vec2(45.0, 0.0)),
                (pos2(150.0, 200.0), vec2(0.0, 30.0)),
            ] {
                let mut layout = Layout::default();
                let ctx = Context::default();
                ctx.set_theme(theme);
                let area = Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 400.0));
                let mut frame = |events| {
                    let mut released = false;
                    crate::tests::render_ui(
                        &ctx,
                        RawInput {
                            screen_rect: Some(area),
                            events,
                            ..Default::default()
                        },
                        |ui| {
                            let cells = layout.cells(area, 4, false);
                            for (i, &cell) in cells.iter().enumerate() {
                                ui.interact(cell, ui.scope_id().with(i), Sense::drag());
                            }
                            released |= layout.handles(ui, area, &cells, true, "Drag");
                        },
                    );
                    released
                };
                frame(vec![]);
                let mut press = crate::tests::click(start);
                press.pop();
                frame(press);
                assert!(!frame(vec![Event::PointerMoved(start + delta)]));
                let release = crate::tests::click(start + delta).pop().unwrap();
                assert!(frame(vec![release]));
                let cells = layout.cells(area, 4, false);
                assert_eq!(cells[0].size(), vec2(300.0, 200.0) + delta);
                assert_eq!(cells[3].max, area.max);
            }
        }
    }

    #[test]
    fn proportions_survive_resize_and_invalid_cuts_cannot_collapse_cells() {
        let mut layout = Layout::default();
        layout
            .grids
            .insert(5, vec![vec![0.4], vec![0.2, 0.8], vec![0.6]]);
        let layout: Layout =
            serde_json::from_str(&serde_json::to_string(&layout).unwrap()).unwrap();
        for scale in [1.0, 1.5, 2.0] {
            let area = Rect::from_min_size(pos2(10.0, 15.0), vec2(500.0, 400.0) * scale);
            let cells = layout.cells(area, 5, false);
            assert_eq!(cells[0].size(), vec2(100.0, 160.0) * scale);
            assert_eq!(cells[0].right(), cells[1].left());
            assert_eq!(cells[1].bottom(), cells[3].top());
            assert_eq!(cells[4].max, area.max);
            assert_eq!(layout.cells(area, 5, true)[1].x_range(), cells[1].x_range());
        }
        for width in [12.0, 500.0] {
            let cuts = boundaries(4, width, &[2.0, -1.0, f32::NAN]);
            assert!(cuts.windows(2).all(|p| p[0] < p[1]));
        }
    }
}
