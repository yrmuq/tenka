use eframe::egui::{self, Button, Color32, CursorIcon, Rect, Shadow, Stroke, Ui, pos2};

use crate::{theme, workspace::Palette};

// Store edge positions in tab units so resizing a panel mid-transition stays continuous.
#[derive(Clone, Copy)]
struct Slide {
    from: [f32; 2],
    target: f32,
    start: f64,
}

impl Slide {
    fn at(target: f32) -> Self {
        Self {
            from: [target, target + 1.0],
            target,
            start: f64::NEG_INFINITY,
        }
    }

    fn edges(self, time: f64, duration: f32) -> [f32; 2] {
        let t = ((time - self.start) as f32 / duration).clamp(0.0, 1.0);
        let to = [self.target, self.target + 1.0];
        if t >= 1.0 || duration <= 0.0 {
            return to;
        }
        // The leading edge glides out first, then the trailing edge catches up.
        let eased = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        let lead = eased(t / 0.79);
        let follow = eased((t - 0.21) / 0.79);
        std::array::from_fn(|i| {
            let delta = to[i] - self.from[i];
            let expanding = if i == 0 { delta < 0.0 } else { delta > 0.0 };
            self.from[i] + delta * if expanding { lead } else { follow }
        })
    }

    fn update(&mut self, time: f64, target: f32, duration: f32) -> [f32; 2] {
        let edges = self.edges(time, duration);
        if self.target != target {
            *self = Self {
                from: edges,
                target,
                start: time,
            };
        }
        if duration <= 0.0 {
            [target, target + 1.0]
        } else {
            edges
        }
    }
}

pub(crate) fn segments<T: Copy + Eq>(
    ui: &mut Ui,
    area: Rect,
    selected: &mut T,
    choices: &[(T, &str, &str)],
    enabled: bool,
) {
    let p = Palette::new(ui);
    let inner = area.shrink(4.0);
    let width = inner.width() / choices.len() as f32;
    let bounds = |l: f32, r: f32| {
        Rect::from_min_max(
            pos2(inner.left() + width * l, inner.top()),
            pos2(inner.left() + width * r, inner.bottom()),
        )
    };
    let id = ui.next_auto_id().with("selection");
    let now = ui.input(|input| input.time);
    let duration = ui.style().animation_time * 1.55;
    let target = choices
        .iter()
        .position(|v| v.0 == *selected)
        .unwrap_or_default() as f32;
    let [l, r] = ui.data_mut(|data| {
        data.get_temp_mut_or_insert_with(id, || Slide::at(target))
            .update(now, target, duration)
    });
    if l != target || r != target + 1.0 {
        ui.ctx().request_repaint();
    }
    let track = bounds(l, r);
    ui.painter().rect_filled(area, 10, p.subtle);
    let shadow = Shadow {
        offset: [0, 1],
        blur: 5,
        spread: 0,
        color: Color32::from_black_alpha(if ui.visuals().dark_mode { 68 } else { 30 }),
    };
    ui.painter().add(shadow.as_shape(track, 7));
    ui.painter().rect_filled(track, 7, p.surface);
    for (i, &(value, title, hint)) in choices.iter().enumerate() {
        let rect = bounds(i as f32, i as f32 + 1.0);
        let current = value == *selected;
        let hover_id = id.with(i);
        let amount = ui.ctx().animate_bool_with_time(
            hover_id,
            enabled && ui.rect_contains_pointer(rect),
            ui.style().animation_time * 0.6,
        );
        let overlap = (track.intersect(rect).width() / width).clamp(0.0, 1.0);
        let color = p.muted.lerp_to_gamma(p.ink, overlap.max(amount * 0.7));
        let name = theme::text(
            title,
            if width < 79.0 { 13.0 } else { 14.0 },
            if current { 630.0 } else { 570.0 },
        )
        .color(color);
        let response = ui
            .place(rect, |ui: &mut Ui| {
                theme::accent_selection(ui);
                ui.spacing_mut().button_padding.x = 2.0;
                ui.add_enabled(
                    enabled,
                    Button::selectable(current, name)
                        .truncate()
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(7),
                )
            })
            .on_hover_cursor(CursorIcon::PointingHand);
        if response.has_focus() || amount > 0.0 {
            let focus = response.has_focus() && !response.hovered();
            let color = if focus {
                theme::CONVERT_ACCENT
            } else {
                p.muted.gamma_multiply(0.22 * amount)
            };
            ui.painter()
                .rect_stroke(rect, 7, Stroke::new(1.0, color), egui::StrokeKind::Inside);
        }
        if response.clicked() && !current {
            *selected = value;
            ui.ctx().request_repaint();
        }
        if !hint.is_empty() {
            response.on_hover_text(hint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_stretches_in_both_directions_and_retargets_without_jumping() {
        let mut slide = Slide::at(0.0);
        assert_eq!(slide.update(1.0, 2.0, 1.0), [0.0, 1.0]);
        let middle = slide.edges(1.5, 1.0);
        assert!(middle[1] - middle[0] > 1.4);
        assert_eq!(slide.update(1.5, 0.0, 1.0), middle);
        assert_eq!(slide.edges(1.5, 1.0), middle);
        let reverse = slide.edges(1.8, 1.0);
        assert!(reverse[0] < middle[0] && reverse[1] - reverse[0] > 1.0);
        assert_eq!(slide.edges(2.5, 1.0), [0.0, 1.0]);
        assert_eq!(slide.update(3.0, 1.0, 0.0), [1.0, 2.0]);
    }
}
