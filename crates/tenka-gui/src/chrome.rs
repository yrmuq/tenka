use eframe::egui::{
    Color32, CursorIcon, PointerButton, Pos2, Rect, ResizeDirection, Role, Sense, Stroke,
    StrokeKind, Ui, ViewportCommand, WidgetInfo, pos2, vec2,
};

use crate::{Catalog, WindowSize, theme, workspace::Palette};

pub(crate) const CORNER_RADIUS: u8 = 16;

pub(crate) fn fills_screen(context: &eframe::egui::Context) -> bool {
    context.input(|input| {
        let viewport = input.viewport();
        viewport.maximized == Some(true) || viewport.fullscreen == Some(true)
    })
}

pub(crate) fn corner_radius(context: &eframe::egui::Context) -> u8 {
    #[cfg(target_os = "linux")]
    if crate::window_shape::is_masked(context) {
        return 0;
    }
    if fills_screen(context) {
        0
    } else {
        CORNER_RADIUS
    }
}

pub(crate) fn brand(ui: &Ui, area: Rect, title: &str) -> Option<f32> {
    use eframe::egui::{TextStyle, TextWrapMode, WidgetText};
    let y = area.center().y;
    let x = area.left();
    let size = if area.width() < 154.0 { 17.0 } else { 23.0 };
    let ink = Palette::new(ui).ink;
    let brand = theme::text(title, size, 740.0)
        .extra_letter_spacing(-1.1)
        .color(ink);
    let title = WidgetText::from(brand).into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Body,
    );
    let right = x + title.size().x;
    if right > area.right() {
        return None;
    }
    ui.painter()
        .galley(pos2(x, y - title.size().y * 0.5), title, ink);
    Some(right)
}

#[derive(Clone, Copy)]
enum Control {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn button(ui: &Ui, center: Pos2, control: Control, catalog: &Catalog) -> bool {
    let (slot, label) = match control {
        Control::Minimize => ("minimize", 282),
        Control::Maximize => ("maximize", 283),
        Control::Restore => ("maximize", 284),
        Control::Close => ("close", 142),
    };
    let hint = catalog.text(label);
    let id = ui.scope_id().with(("window", slot));
    let rect = Rect::from_center_size(center, vec2(32.0, 32.0));
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(hint);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), hint));
    let p = Palette::new(ui);
    let painter = ui.painter();
    let hover = ui.ctx().animate_bool_responsive(id, response.hovered());
    let press = ui
        .ctx()
        .animate_bool_responsive(id.with("press"), response.is_pointer_button_down_on());
    let (background, foreground) = if matches!(control, Control::Close) {
        (Color32::from_rgb(200, 57, 64), Color32::WHITE)
    } else {
        (p.subtle, p.ink)
    };
    let fill = p.surface.lerp_to_gamma(background, hover);
    painter.rect_filled(rect.shrink(2.0 * press), 8, fill);
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            8,
            Stroke::new(1.5, theme::CONVERT_ACCENT),
            StrokeKind::Inside,
        );
    }
    let stroke = Stroke::new(
        1.3,
        p.ink
            .lerp_to_gamma(p.surface, 0.18)
            .lerp_to_gamma(foreground, hover),
    );
    let square = |at, side| Rect::from_center_size(at, vec2(side, side));
    match control {
        Control::Minimize => {
            painter.hline(center.x - 5.0..=center.x + 5.0, center.y, stroke);
        }
        Control::Maximize => {
            painter.rect_stroke(square(center, 9.0), 2, stroke, StrokeKind::Middle);
        }
        Control::Restore => {
            let shift = vec2(1.5, -1.5);
            painter.rect_stroke(square(center + shift, 8.0), 2, stroke, StrokeKind::Middle);
            painter.rect(
                square(center - shift, 8.0),
                2,
                fill,
                stroke,
                StrokeKind::Middle,
            );
        }
        Control::Close => {
            for offset in [vec2(4.5, 4.5), vec2(4.5, -4.5)] {
                painter.line_segment([center - offset, center + offset], stroke);
            }
        }
    }
    response.clicked()
}

fn start_window_drag(ui: &Ui, command: ViewportCommand) {
    // The window manager can consume the release, leaving egui's button held down.
    ui.ctx().stop_dragging();
    ui.input_mut(|input| input.pointer = Default::default());
    ui.ctx().send_viewport_cmd(command);
}

/// Register the background before placing toolbar controls so they own their clicks.
pub(crate) fn title_bar(ui: &mut Ui, area: Rect, catalog: &Catalog) -> Rect {
    let id = ui.scope_id().with("title_bar");
    let title = ui.interact(area, id, Sense::CLICK);
    let (pressed, dragging, maximized) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            pointer.primary_pressed(),
            pointer.primary_down() && pointer.is_decidedly_dragging(),
            input.viewport().maximized == Some(true),
        )
    });
    // A drag-only layer would also receive drags that began on toolbar buttons.
    if pressed {
        ui.data_mut(|data| data.insert_temp(id, title.is_pointer_button_down_on()));
    }
    if dragging && ui.data_mut(|data| data.remove_temp::<bool>(id)) == Some(true) {
        start_window_drag(ui, ViewportCommand::StartDrag);
    }

    let at = |offset| pos2(area.right() - offset, area.center().y);
    if button(ui, at(101.0), Control::Minimize, catalog) {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }
    let toggle = if maximized {
        Control::Restore
    } else {
        Control::Maximize
    };
    if button(ui, at(66.0), toggle, catalog) || title.double_clicked() {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    if button(ui, at(31.0), Control::Close, catalog) {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }
    area.with_max_x(area.right() - 128.0)
}

/// Finish the window above its content, including the sidebar and title bar.
pub(crate) fn window_edges(ui: &mut Ui, area: Rect, window: Option<&WindowSize>) {
    use CursorIcon::*;
    use ResizeDirection::*;

    if fills_screen(ui.ctx()) {
        return;
    }

    // The X11 mask clips the background, but the stroke still needs the full radius.
    ui.painter().rect_stroke(
        area,
        CORNER_RADIUS,
        ui.visuals().window_stroke(),
        StrokeKind::Inside,
    );

    if window.is_some_and(|window| !window.resizable()) {
        return;
    }
    const EDGE: f32 = 6.0;
    let area = area.intersect(ui.clip_rect());
    let corner = |pos| Rect::from_center_size(pos, vec2(22.0, 22.0)).intersect(area);
    let sides = [
        (area.with_max_y(area.top() + EDGE), North, ResizeVertical),
        (area.with_min_y(area.bottom() - EDGE), South, ResizeVertical),
        (area.with_max_x(area.left() + EDGE), West, ResizeHorizontal),
        (area.with_min_x(area.right() - EDGE), East, ResizeHorizontal),
        (corner(area.left_top()), NorthWest, ResizeNwSe),
        (corner(area.right_top()), NorthEast, ResizeNeSw),
        (corner(area.left_bottom()), SouthWest, ResizeNeSw),
        (corner(area.right_bottom()), SouthEast, ResizeNwSe),
    ];
    let id = ui.scope_id().with("window_edges");
    for (i, (rect, direction, cursor)) in sides.into_iter().enumerate() {
        let response = ui
            .interact(rect, id.with(i), Sense::DRAG)
            .on_hover_and_drag_cursor(cursor);
        if response.drag_started_by(PointerButton::Primary) {
            start_window_drag(ui, ViewportCommand::BeginResize(direction));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        tests::{click, render_ui},
        window_size::DEFAULT_SIZE,
    };
    use eframe::egui::{Context, Event, RawInput, ViewportId};

    #[test]
    fn both_windows_match_dialog_borders_and_drop_them_while_filling_the_screen() {
        use eframe::egui::{CornerRadius, Frame, Shape, Theme};

        let context = Context::default();
        theme::install_fonts(&context);
        let locked = WindowSize::new();
        assert!(!locked.resizable());
        let area = Rect::from_min_size(Pos2::ZERO, DEFAULT_SIZE);
        for appearance in [Theme::Light, Theme::Dark] {
            context.set_theme(appearance);
            let stroke = Stroke::new(1.0, Palette::for_dark(appearance == Theme::Dark).line);
            for window in [Some(&locked), None] {
                for (maximized, fullscreen) in
                    [(false, false), (true, false), (false, true), (false, false)]
                {
                    let mut input = RawInput {
                        screen_rect: Some(area),
                        ..Default::default()
                    };
                    let viewport = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
                    viewport.maximized = Some(maximized);
                    viewport.fullscreen = Some(fullscreen);
                    let output = render_ui(&context, input, |ui| {
                        let dialog = Frame::window(ui.style());
                        assert_eq!(dialog.corner_radius, CornerRadius::same(16));
                        assert_eq!(dialog.stroke, stroke);
                        window_edges(ui, area, window);
                    });
                    let mut borders = output.shapes.iter().filter_map(|s| match &s.shape {
                        Shape::Rect(r) if r.rect == area && r.stroke.width > 0.0 => Some(r),
                        _ => None,
                    });
                    if !maximized && !fullscreen {
                        let border = borders.next().expect("missing window border");
                        assert_eq!(border.corner_radius, CornerRadius::same(16));
                        assert_eq!(border.stroke, stroke);
                        assert_eq!(border.stroke_kind, StrokeKind::Inside);
                    }
                    assert!(borders.next().is_none());
                }
            }
        }
    }

    fn frame(
        context: &Context,
        mut window: Option<&mut WindowSize>,
        scale: f32,
        maximized: bool,
        events: Vec<Event>,
    ) -> Vec<ViewportCommand> {
        let area = Rect::from_min_size(Pos2::ZERO, DEFAULT_SIZE);
        let mut input = RawInput {
            screen_rect: Some(area),
            events,
            ..Default::default()
        };
        let viewport = input.viewports.get_mut(&ViewportId::ROOT).unwrap();
        viewport.native_pixels_per_point = Some(scale);
        viewport.maximized = Some(maximized);
        let catalog = Catalog::new("ru");
        let output = render_ui(context, input, |ui| {
            if let Some(size) = window.as_deref_mut() {
                size.update(ui.ctx());
            }
            title_bar(ui, area.with_max_y(66.0), &catalog);
            window_edges(ui, area, window.as_deref());
        });
        output.viewport_output[&ViewportId::ROOT].commands.clone()
    }

    #[test]
    fn edges_and_corners_resize_without_stealing_title_controls() {
        use ResizeDirection::*;
        for scale in [1.0, 1.5, 2.0] {
            let context = Context::default();
            let draw = |events| frame(&context, None, scale, false, events);
            draw(vec![]);
            for (x, y, direction) in [
                (4., 300., West),
                (1076., 300., East),
                (500., 4., North),
                (500., 716., South),
                (8., 8., NorthWest),
                (1072., 8., NorthEast),
                (8., 712., SouthWest),
                (1072., 712., SouthEast),
            ] {
                let mut press = click(pos2(x, y));
                press.pop();
                assert!(
                    draw(press).contains(&ViewportCommand::BeginResize(direction)),
                    "{scale} {direction:?}"
                );
                draw(vec![Event::PointerGone]);
            }
            for (x, expected) in [
                (979., ViewportCommand::Minimized(true)),
                (1049., ViewportCommand::Close),
            ] {
                assert!(draw(click(pos2(x, 33.))).contains(&expected));
            }
            for (x, drags) in [(979., false), (400., true)] {
                let mut press = click(pos2(x, 33.));
                let release = press.pop().unwrap();
                draw(press);
                let moved = draw(vec![Event::PointerMoved(pos2(x + 30., 33.))]);
                assert_eq!(moved.contains(&ViewportCommand::StartDrag), drags);
                draw(vec![release]);
            }
        }
    }

    #[test]
    fn title_controls_hover_after_the_window_manager_takes_the_release() {
        let context = Context::default();
        let catalog = Catalog::new("en");
        let area = Rect::from_min_size(Pos2::ZERO, DEFAULT_SIZE);
        let draw = |events| {
            let input = RawInput {
                screen_rect: Some(area),
                events,
                ..Default::default()
            };
            render_ui(&context, input, |ui| {
                title_bar(ui, area.with_max_y(66.0), &catalog);
                window_edges(ui, area, None);
            })
        };
        draw(vec![]);
        for start in [pos2(400., 33.), pos2(4., 300.)] {
            let mut press = click(start);
            press.pop();
            draw(press);
            draw(vec![Event::PointerMoved(start + vec2(30., 0.))]);
            // The compositor returns the pointer without sending a button release.
            draw(vec![Event::PointerGone]);
            for x in [979., 1014., 1049.] {
                let hovered = draw(vec![Event::PointerMoved(pos2(x, 33.))]);
                assert_eq!(
                    hovered.platform_output.cursor_icon,
                    CursorIcon::PointingHand,
                    "from {start:?} to {x}"
                );
            }
        }
    }

    #[test]
    fn both_windows_maximize_immediately_and_accept_a_retry_if_ignored() {
        let toggle = || click(pos2(1014., 33.));
        let title = || click(pos2(400., 33.));
        let maximize = ViewportCommand::Maximized(true);
        for main in [true, false] {
            for double_click in [false, true] {
                let context = Context::default();
                let mut size = main.then(WindowSize::new);
                let mut draw = |maximized, events| {
                    let commands = frame(&context, size.as_mut(), 1.0, maximized, events);
                    assert!(!commands.iter().any(|cmd| matches!(
                        cmd,
                        ViewportCommand::Resizable(false)
                            | ViewportCommand::MaxInnerSize(_)
                            | ViewportCommand::EnableButtons {
                                maximize: false,
                                ..
                            }
                    )));
                    commands
                };
                draw(false, vec![]);
                draw(false, vec![]);
                let request = if double_click {
                    assert!(!draw(false, title()).contains(&maximize));
                    draw(false, title())
                } else {
                    draw(false, toggle())
                };
                assert!(request.contains(&maximize));
                assert!(!draw(false, vec![]).contains(&maximize));
                assert!(draw(false, toggle()).contains(&maximize));
                assert!(!draw(true, vec![]).contains(&ViewportCommand::Maximized(false)));
                assert!(draw(true, toggle()).contains(&ViewportCommand::Maximized(false)));
                draw(false, vec![]);
                assert!(draw(false, toggle()).contains(&maximize));
            }
        }
    }

    #[test]
    fn locked_main_window_rejects_edge_drags_and_restores_its_size_after_maximizing() {
        let context = Context::default();
        let mut size = WindowSize::new();
        let mut draw = |events| frame(&context, Some(&mut size), 1.0, false, events);
        draw(vec![]);
        draw(vec![]);
        let mut press = click(pos2(4., 300.));
        press.pop();
        assert!(!draw(press).contains(&ViewportCommand::BeginResize(ResizeDirection::West)));
        draw(vec![Event::PointerGone]);

        // Wayland reports a surface size without supplying a global window rectangle.
        let mut resize = |maximized, width| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 900.))),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .maximized = Some(maximized);
            let output = render_ui(&context, input, |ui| size.update(ui.ctx()));
            output.viewport_output[&ViewportId::ROOT].commands.clone()
        };
        let restore = ViewportCommand::InnerSize(DEFAULT_SIZE);
        assert!(!resize(true, 1600.).contains(&restore));
        assert!(resize(false, 1200.).contains(&restore));
        assert!(!resize(false, 1200.).contains(&restore));
        assert!(resize(false, 1300.).contains(&restore));
        assert!(!size.resizable());
    }
}
