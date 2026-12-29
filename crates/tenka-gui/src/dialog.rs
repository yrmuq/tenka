use crate::{
    Catalog,
    icons::{self, Glyph},
    theme,
    workspace::Palette,
};
use eframe::egui::{self, Align, Context, Frame, Layout, Ui, vec2};

#[derive(Clone, Copy)]
struct DialogPose {
    scale: f32,
    opacity: f32,
}

impl DialogPose {
    const HIDDEN: Self = Self {
        scale: 0.82,
        opacity: 0.0,
    };

    fn animate(self, opening: bool, t: f32) -> Self {
        let target = if opening { 1.0 } else { Self::HIDDEN.scale };
        // Only the scale overshoots. Opacity must never rebound on the way out.
        let spring = (1.0 - t).powi(2) * (1.0 - 2.9 * t);
        let opacity = if opening {
            egui::emath::easing::quadratic_out((t * 1.75).min(1.0))
        } else {
            self.opacity * (1.0 - t * t * (3.0 - 2.0 * t))
        };
        Self {
            scale: target + (self.scale - target) * spring,
            opacity,
        }
    }

    fn show_centered_modal<T>(
        self,
        context: &Context,
        id: egui::Id,
        interactive: bool,
        contents: impl FnOnce(&mut Ui) -> T,
    ) -> egui::ModalResponse<T> {
        let mut modal = crate::theme::modal(context, id, self.opacity);
        modal.area = modal.area.fade_in(false);
        let frame = modal.frame.unwrap_or_default();
        modal.frame(egui::Frame::NONE).show(context, |ui| {
            // Transform the controls and their hit areas together, leaving the backdrop fixed.
            let layer = egui::LayerId::new(ui.layer_id().order, id.with("dialog"));
            let center = context.content_rect().center();
            let offset = center.to_vec2() * (1.0 - self.scale);
            context.set_sublayer(ui.layer_id(), layer);
            context.set_transform_layer(layer, egui::emath::TSTransform::new(offset, self.scale));
            // Route the scroll wheel to the panel in short windows.
            if let Some(bounds) = egui::AreaState::load(context, id) {
                context.memory_mut(|m| m.areas_mut().set_state(layer, bounds));
            }
            let panel = egui::UiBuilder::new()
                .layer_id(layer)
                .sense(egui::Sense::click_and_drag());
            ui.scope_builder(panel, |ui| {
                if !interactive {
                    ui.disable();
                }
                ui.set_opacity(self.opacity);
                frame.show(ui, contents).inner
            })
            .inner
        })
    }
}

/// Keep the content and the modal input barrier alive until the exit animation finishes.
#[derive(Default)]
pub(crate) struct Dialog<T> {
    elapsed: f32,
    closing: Option<(DialogPose, T)>,
}

impl<T: Default> Dialog<T> {
    pub fn show(
        &mut self,
        context: &Context,
        id: egui::Id,
        dismiss_on_backdrop: bool,
        contents: impl FnOnce(&mut Ui) -> Option<T>,
    ) -> Option<T> {
        let opening = self.closing.is_none();
        let duration = context.global_style().animation_time * if opening { 1.55 } else { 1.3 };
        let progress = if duration > 0.0 {
            (self.elapsed / duration).min(1.0)
        } else {
            1.0
        };
        if !opening && progress >= 1.0 {
            self.elapsed = 0.0;
            context.request_repaint();
            return self.closing.take().map(|(_, action)| action);
        }
        let from = self
            .closing
            .as_ref()
            .map_or(DialogPose::HIDDEN, |(pose, _)| *pose);
        let pose = from.animate(opening, progress);
        let response = pose.show_centered_modal(context, id, opening, contents);
        let dismissed = if dismiss_on_backdrop {
            response.should_close()
        } else {
            response.response.should_close()
                || (response.is_top_modal
                    && !response.any_popup_open
                    && context
                        .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
        };
        if opening && let Some(action) = response.inner.or_else(|| dismissed.then(T::default)) {
            self.closing = Some((pose, action));
            self.elapsed = 0.0;
            context.request_repaint();
        } else if progress < 1.0 {
            if !context.will_discard() {
                self.elapsed += context.input(|i| i.stable_dt.min(1.0 / 30.0));
            }
            context.request_repaint();
        }
        None
    }
}

// Reserve the window frame and room for the opening bounce.
const PANEL_INSET: f32 = 60.0;

pub fn set_width(ui: &mut Ui, preferred: f32) {
    let available = (ui.ctx().content_rect().width() - PANEL_INSET).max(1.0);
    ui.set_width(preferred.min(available));
    // Set the limit before the header because set_max_height resets the layout cursor.
    ui.set_max_height((ui.ctx().content_rect().height() - PANEL_INSET).max(48.0));
}

/// Keep the header and close button outside the scrolling region.
pub fn body<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    egui::ScrollArea::vertical()
        .max_height(ui.available_height().max(48.0))
        .auto_shrink([false, true])
        .show(ui, contents)
        .inner
}

pub fn header(ui: &mut Ui, catalog: &Catalog, icon: Glyph, title: u16) {
    let p = Palette::new(ui);
    ui.horizontal(|ui| {
        let (_, mark) = ui.allocate_space(vec2(32.0, 32.0));
        ui.painter()
            .rect_filled(mark, 9, theme::CONVERT_ACCENT.gamma_multiply(0.15));
        icons::draw(
            ui,
            mark.center(),
            icon,
            if ui.visuals().dark_mode {
                theme::CONVERT_ACCENT
            } else {
                egui::Color32::from_rgb(170, 73, 3)
            },
        );
        ui.label(theme::text(catalog.text(title), 19.0, 650.0).color(p.ink));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icons::close(ui, catalog.text(142)).clicked() {
                ui.close_kind(egui::UiKind::Modal);
            }
        });
    });
    ui.add_space(10.0);
}

pub fn card(ui: &Ui) -> Frame {
    Frame::new()
        .fill(Palette::new(ui).panel)
        .corner_radius(11)
        .inner_margin(12)
}

/// A full-width action with the same icon, padding and corner treatment in every dialog.
pub fn action(ui: &mut Ui, title: &str, icon: Glyph) -> egui::Response {
    use egui::{Atom, Atoms, Button, IdSalt};
    let p = Palette::new(ui);
    let (ink, fill) = match icon {
        Glyph::Alert => {
            let red = ui.visuals().error_fg_color;
            (red, red.gamma_multiply(0.10))
        }
        Glyph::FolderOpen => (theme::ACCENT_TEXT, theme::CONVERT_ACCENT),
        _ => (p.ink, p.panel),
    };
    let slot = IdSalt::new("icon");
    let mut atoms = Atoms::new(theme::text(title, 14.0, 600.0).color(ink));
    atoms.push_left(Atom::custom(slot, vec2(17.0, 17.0)));
    atoms.push_left(Atom::grow());
    atoms.push_right(Atom::grow());
    let size = vec2(ui.available_width(), 40.0);
    let rect = egui::Rect::from_min_size(ui.next_widget_position(), size);
    let hover = ui.ctx().animate_bool_responsive(
        ui.next_auto_id().with("over"),
        ui.rect_contains_pointer(rect),
    );
    let button = Button::new(atoms)
        .gap(9.0)
        .min_size(size)
        .fill(fill.lerp_to_gamma(ink, 0.07 * hover))
        .corner_radius(10)
        .atom_ui(ui);
    if let Some(rect) = button.rect(slot) {
        icons::draw(ui, rect.center(), icon, ink);
    }
    theme::focus_ring(ui, &button.response, 10);
    button
        .response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn row(ui: &mut Ui, name: &str, values: impl FnOnce(&mut Ui)) {
    let p = Palette::new(ui);
    ui.horizontal(|ui| {
        ui.label(theme::text(name, 14.0, 470.0).color(p.muted));
        ui.with_layout(Layout::right_to_left(Align::Center), values);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dialog_bounces_in_both_directions_but_fades_out_monotonically() {
        let hidden = DialogPose::HIDDEN;
        let visible = hidden.animate(true, 1.0);
        assert!(hidden.animate(true, 0.6).scale > visible.scale);
        assert!(visible.animate(false, 0.6).scale < hidden.scale);
        for from in [hidden.animate(true, 0.2), visible] {
            let mut last = from;
            for tick in 1..=16 {
                let pose = from.animate(false, tick as f32 / 16.0);
                assert!(pose.opacity < last.opacity);
                last = pose;
            }
            assert_eq!(last.opacity, 0.0);
            assert_eq!(last.scale, hidden.scale);
        }
    }
}
