use eframe::egui::{
    Button, Color32, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, ThemePreference,
    Ui, Vec2, WidgetInfo,
    emath::Rot2,
    epaint::{CubicBezierShape, RectShape},
    vec2,
};

#[derive(Clone, Copy)]
pub(crate) enum Glyph {
    Plus,
    ChevronDown,
    Folder,
    FolderOpen,
    Trash,
    Sliders,
    Right,
    Clock,
    Check,
    Compare,
    Photo,
    More,
    Alert,
    Reset,
    Info,
}

pub(crate) fn draw(ui: &Ui, center: Pos2, glyph: Glyph, color: Color32) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.4, color);
    let at = |(x, y): (i8, i8)| center + vec2(f32::from(x), f32::from(y));
    let line = |points: &[(i8, i8)]| {
        painter.line(points.iter().copied().map(at).collect(), stroke);
    };
    match glyph {
        Glyph::Plus => {
            line(&[(-6, 0), (6, 0)]);
            line(&[(0, -6), (0, 6)]);
        }
        Glyph::ChevronDown => line(&[(-4, -2), (0, 2), (4, -2)]),
        Glyph::Folder | Glyph::FolderOpen => {
            let open = matches!(glyph, Glyph::FolderOpen);
            let edge = if open { 0 } else { 5 };
            line(&[
                (-6, 6),
                (-7, 5),
                (-7, -5),
                (-6, -6),
                (-2, -6),
                (0, -4),
                (6, -4),
                (7, -3),
                (7, edge),
            ]);
            if open {
                line(&[(-6, 6), (-4, 0), (8, 0), (6, 6), (-6, 6)]);
            } else {
                line(&[(7, 5), (6, 6), (-6, 6)]);
            }
        }
        Glyph::Trash => {
            line(&[(-7, -4), (7, -4)]);
            line(&[(-2, -4), (-2, -7), (2, -7), (2, -4)]);
            line(&[(-5, -4), (-5, 6), (-4, 7), (4, 7), (5, 6), (5, -4)]);
            for x in [-2, 2] {
                line(&[(x, -1), (x, 4)]);
            }
        }
        Glyph::Sliders => {
            for (x, y) in [(2, -5), (-3, 0), (3, 5)] {
                line(&[(-7, y), (x - 3, y)]);
                line(&[(x, y - 2), (x, y + 2)]);
                line(&[(x, y), (7, y)]);
            }
        }
        Glyph::Right => {
            line(&[(-7, 0), (6, 0)]);
            line(&[(1, -5), (6, 0), (1, 5)]);
        }
        Glyph::Clock | Glyph::Check => {
            painter.circle_stroke(center, 7.0, stroke);
            if matches!(glyph, Glyph::Clock) {
                line(&[(0, -4), (0, 0), (3, 1)]);
            } else {
                line(&[(-3, 0), (-1, 2), (3, -2)]);
            }
        }
        Glyph::Compare | Glyph::Photo => {
            let frame = Rect::from_center_size(center, vec2(14.0, 14.0));
            painter.rect_stroke(frame, 2, stroke, StrokeKind::Inside);
            if matches!(glyph, Glyph::Compare) {
                line(&[(0, -6), (0, 6)]);
            } else {
                painter.circle_filled(at((3, -3)), 1.4, color);
                line(&[(-6, 3), (-2, -1), (2, 3), (4, 1), (6, 3)]);
            }
        }
        Glyph::Alert | Glyph::Info => {
            painter.circle_stroke(center, 7.0, stroke);
            let dir = if matches!(glyph, Glyph::Info) {
                -1.0
            } else {
                1.0
            };
            painter.line_segment(
                [
                    center + vec2(0.0, -3.5 * dir),
                    center + vec2(0.0, 0.8 * dir),
                ],
                stroke,
            );
            painter.circle_filled(center + vec2(0.0, 3.5 * dir), 1.0, color);
        }
        Glyph::Reset => {
            let path = (0..=22)
                .map(|i| {
                    let a = 2.45 + i as f32 * 0.235;
                    center + vec2(a.cos(), a.sin()) * 6.4
                })
                .collect::<Vec<_>>();
            painter.line(path, stroke);
            line(&[(-6, 0), (-5, 5), (0, 4)]);
        }
        Glyph::More => {
            for x in [-6, 0, 6] {
                painter.circle_filled(at((x, 0)), 1.4, color);
            }
        }
    }
}

pub(crate) fn empty_art(ui: &Ui, rect: Rect) {
    let painter = ui.painter();
    let scale = (rect.width() / 200.0).min(rect.height() / 136.0);
    if scale <= 0.0 {
        return;
    }
    let at = |x: u8, y: u8| rect.center() + vec2(f32::from(x) - 100.0, f32::from(y) - 68.0) * scale;
    let (orange, pale, paper) = if ui.visuals().dark_mode {
        (
            Color32::from_rgb(255, 162, 85),
            Color32::from_rgb(89, 58, 38),
            Color32::from_rgb(35, 40, 48),
        )
    } else {
        (
            Color32::from_rgb(233, 129, 41),
            Color32::from_rgb(255, 234, 210),
            Color32::WHITE,
        )
    };
    let stroke = Stroke::new(2.0 * scale, orange);
    let tilt = 9_f32.to_radians();
    let bounds = |x1, y1, x2, y2| Rect::from_min_max(at(x1, y1), at(x2, y2));
    let card = |pivot, angle, frame, inside, fill, tint| {
        painter.add(
            RectShape::new(frame, 11.0 * scale, fill, stroke, StrokeKind::Middle)
                .with_angle_and_pivot(angle, pivot),
        );
        painter
            .add(RectShape::filled(inside, 5.0 * scale, tint).with_angle_and_pivot(angle, pivot));
    };
    card(
        at(92, 61),
        -13_f32.to_radians(),
        bounds(49, 21, 142, 98),
        bounds(57, 29, 134, 82),
        pale,
        orange.gamma_multiply(0.28),
    );
    card(
        at(110, 75),
        tilt,
        bounds(65, 34, 155, 111),
        bounds(72, 41, 148, 96),
        paper,
        pale,
    );
    let pivot = at(110, 75);
    let rotation = Rot2::from_angle(tilt);
    let photo = |(x, y)| pivot + rotation * (at(x, y) - pivot);
    for peak in [
        [(72, 84), (95, 60), (129, 96), (76, 96), (72, 92)],
        [(106, 96), (129, 71), (148, 89), (148, 92), (144, 96)],
    ] {
        painter.add(Shape::convex_polygon(
            peak.map(photo).to_vec(),
            orange,
            Stroke::NONE,
        ));
    }
    painter.circle_filled(photo((127, 56)), 7.0 * scale, orange);
    let badge = at(149, 102);
    painter.circle(badge, 17.0 * scale, orange, Stroke::new(4.0 * scale, paper));
    for (center, size, pen) in [
        (badge, 8.0, Stroke::new(2.6 * scale, paper)),
        (at(30, 39), 5.0, stroke),
        (at(176, 73), 6.0, stroke),
        (at(48, 114), 3.0, stroke),
    ] {
        for d in [Vec2::X, Vec2::Y] {
            let offset = d * size * scale;
            painter.line_segment([center - offset, center + offset], pen);
        }
    }
    painter.circle_stroke(at(158, 21), 2.7 * scale, stroke);
    painter.circle_stroke(at(20, 84), 2.0 * scale, stroke);
}

pub(crate) fn globe(ui: &mut Ui, label: &str, auto: bool) -> Response {
    let response = icon_button(ui, label);
    let center = response.rect.center();
    let painter = ui.painter();
    let stroke = Stroke::new(1.3, ui.visuals().text_color());
    if auto {
        painter.circle_stroke(center, 9.0, stroke);
        painter.add(Shape::ellipse_stroke(center, vec2(6.5, 9.0), stroke));
        for side in [-1.0, 1.0] {
            painter.line_segment(
                [
                    center + vec2(5.0 * side, 0.0),
                    center + vec2(9.0 * side, 0.0),
                ],
                stroke,
            );
        }
        painter.text(
            center,
            eframe::egui::Align2::CENTER_CENTER,
            "A",
            eframe::egui::FontId::new(13.0, crate::theme::heading()),
            stroke.color,
        );
    } else {
        painter.circle_stroke(center, 8.0, stroke);
        painter.line_segment([center - vec2(8.0, 0.0), center + vec2(8.0, 0.0)], stroke);
        painter.add(Shape::ellipse_stroke(center, vec2(3.5, 8.0), stroke));
    }
    response
}

pub(crate) fn theme(ui: &mut Ui, preference: ThemePreference, label: &str) -> Response {
    let response = icon_button(ui, label);
    let center = response.rect.center();
    let painter = ui.painter();
    let stroke = Stroke::new(1.4, ui.visuals().text_color());
    match preference {
        ThemePreference::System => {
            let display = Rect::from_center_size(center - vec2(0.0, 1.5), vec2(16.0, 11.0));
            painter.rect_stroke(display, 2, stroke, StrokeKind::Middle);
            painter.line_segment([display.center_bottom(), center + vec2(0.0, 7.0)], stroke);
            painter.hline(center.x - 4.0..=center.x + 4.0, center.y + 7.0, stroke);
        }
        ThemePreference::Light => {
            painter.circle_stroke(center, 3.3, stroke);
            for i in 0..8 {
                let ray = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                painter.line_segment([center + ray * 5.8, center + ray * 8.1], stroke);
            }
        }
        ThemePreference::Dark => {
            let at = |(x, y)| center + vec2(x, y);
            for arc in [
                [(-1.0, -7.0), (-9.0, -6.0), (-9.0, 7.0), (0.0, 7.0)],
                [(0.0, 7.0), (4.0, 7.0), (7.0, 4.0), (7.0, 1.0)],
                [(7.0, 1.0), (1.0, 3.0), (-3.0, -2.0), (-1.0, -7.0)],
            ] {
                painter.add(CubicBezierShape::from_points_stroke(
                    arc.map(at),
                    false,
                    Color32::TRANSPARENT,
                    stroke,
                ));
            }
        }
    }
    response
}

pub(crate) fn compare(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let response = icon_button(ui, label);
        draw(
            ui,
            response.rect.center(),
            Glyph::Compare,
            ui.visuals().text_color(),
        );
        response
    })
    .inner
}

pub(crate) fn errors(ui: &mut Ui, label: &str, count: usize) -> Response {
    let text = count.to_string();
    let width = (text.len() as f32 * 9.0 + 34.0).min(ui.available_width());
    let response = ui.add(
        Button::new("")
            .min_size(vec2(width, 26.0))
            .frame_when_inactive(false),
    );
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, ui.is_enabled(), format!("{label} · {count}"))
    });
    let response = response.on_hover_text(label);
    let center = response.rect.right_center() - vec2(14., 0.);
    let painter = ui.painter();
    painter.text(
        center - vec2(15., 0.),
        eframe::egui::Align2::RIGHT_CENTER,
        text,
        eframe::egui::FontId::new(14., crate::theme::medium()),
        ui.visuals().error_fg_color,
    );
    painter.circle_filled(center, 9.0, ui.visuals().error_fg_color);
    let mark = ui.visuals().panel_fill;
    painter.line_segment(
        [center + vec2(0.0, -4.0), center + vec2(0.0, 1.0)],
        Stroke::new(1.7_f32, mark),
    );
    painter.circle_filled(center + vec2(0.0, 4.0), 1.0, mark);
    crate::theme::focus_ring(ui, &response, 8);
    response
}

pub(crate) fn about(ui: &mut Ui, label: &str) -> Response {
    let response = icon_button(ui, label);
    let center = response.rect.center();
    let painter = ui.painter();
    let color = ui.visuals().text_color();
    let stroke = Stroke::new(1.4, color);
    painter.circle_stroke(center, 7.0, stroke);
    painter.circle_filled(center - vec2(0.0, 3.0), 0.9, color);
    painter.line_segment([center, center + vec2(0.0, 3.5)], stroke);
    response
}

pub(crate) fn copy(ui: &mut Ui, label: &str) -> Response {
    let response = icon_button(ui, label);
    let at = response.rect.center();
    let stroke = Stroke::new(1.4, ui.style().interact(&response).text_color());
    ui.painter().rect_stroke(
        Rect::from_center_size(at + vec2(2.0, 2.0), vec2(10.0, 11.0)),
        2,
        stroke,
        StrokeKind::Middle,
    );
    ui.painter().line(
        vec![
            at + vec2(-7.0, 3.0),
            at + vec2(-7.0, -7.0),
            at + vec2(3.0, -7.0),
        ],
        stroke,
    );
    response
}

pub(crate) fn close(ui: &mut Ui, label: &str) -> Response {
    let response = icon_button(ui, label);
    let center = response.rect.center();
    let stroke = Stroke::new(1.3_f32, ui.style().interact(&response).text_color());
    for offset in [vec2(4.5, 4.5), vec2(4.5, -4.5)] {
        ui.painter()
            .line_segment([center - offset, center + offset], stroke);
    }
    response
}

pub(crate) fn right_arrow(ui: &mut Ui) {
    let height = ui.text_style_height(&eframe::egui::TextStyle::Body);
    let (rect, _) = ui.allocate_exact_size(vec2(12.0, height), Sense::hover());
    ui.painter().arrow(
        rect.center() - vec2(5.0, 0.0),
        vec2(10.0, 0.0),
        Stroke::new(1.2_f32, ui.visuals().text_color()),
    );
}

fn icon_button(ui: &mut Ui, label: &str) -> Response {
    let response = ui.add(
        Button::new("")
            .min_size(vec2(28.0, 26.0))
            .frame_when_inactive(false),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    crate::theme::focus_ring(ui, &response, 7);
    response.on_hover_text(label)
}
