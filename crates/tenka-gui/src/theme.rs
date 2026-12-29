use std::sync::mpsc::{self, Receiver};

use crate::workspace::Palette;
use eframe::egui::{
    self, Color32, Context, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke,
    TextStyle, Theme, ThemePreference, Ui,
};

const GOLOS: &[u8] = include_bytes!("../../../assets/fonts/GolosText.ttf");

pub(crate) fn medium() -> FontFamily {
    FontFamily::Name("Golos Medium".into())
}

pub(crate) fn heading() -> FontFamily {
    FontFamily::Name("Golos Semibold".into())
}

pub(crate) fn text(value: impl Into<String>, size: f32, weight: f32) -> RichText {
    RichText::new(value)
        .size(size)
        .variation(b"wght", weight)
        .extra_letter_spacing(-0.2)
}

pub(crate) fn install_fonts(context: &Context) {
    let mut fonts = FontDefinitions::default();
    let fallbacks = fonts.families[&FontFamily::Proportional].clone();
    let face = FontData::from_static(GOLOS);
    for (family, weight) in [
        (FontFamily::Proportional, 400.0),
        (medium(), 500.0),
        (heading(), 600.0),
    ] {
        let mut data = face.clone();
        data.tweak.coords.push(b"wght", weight);
        let name = format!("Golos Text {weight}");
        fonts.font_data.insert(name.clone(), data.into());
        let mut chain = fallbacks.clone();
        chain.insert(0, name);
        fonts.families.insert(family, chain);
    }
    context.set_fonts(fonts);
    context.all_styles_mut(|style| {
        style
            .text_styles
            .insert(TextStyle::Heading, FontId::new(18.0, heading()));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::new(13.5, medium()));
        style
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(12.0));
        style.spacing.menu_margin = 7.into();
        style.spacing.window_margin = 16.into();
    });
    apply_style(context, high_contrast(context));
}

pub(crate) fn high_contrast(context: &Context) -> bool {
    context.data(|data| {
        data.get_temp(egui::Id::unique("high_contrast"))
            .unwrap_or(false)
    })
}

pub(crate) fn contrast_palette(dark: bool) -> Palette {
    let gray = |light, night| Color32::from_gray(if dark { night } else { light });
    Palette {
        surface: gray(246, 17),
        panel: gray(233, 27),
        subtle: gray(208, 54),
        line: gray(105, 166),
        ink: gray(0, 255),
        secondary: gray(18, 245),
        muted: gray(32, 235),
        ..Palette::for_dark(dark)
    }
}

fn apply_style(context: &Context, contrast: bool) {
    for theme in [Theme::Light, Theme::Dark] {
        context.style_mut_of(theme, |style| {
            let p = if contrast {
                contrast_palette(theme == Theme::Dark)
            } else {
                Palette::for_dark(theme == Theme::Dark)
            };
            let v = &mut style.visuals;
            v.window_corner_radius = crate::chrome::CORNER_RADIUS.into();
            v.menu_corner_radius = 10.into();
            v.window_fill = p.surface;
            v.panel_fill = p.surface;
            v.selection.bg_fill = p.subtle.lerp_to_gamma(CONVERT_ACCENT, 0.26);
            v.selection.stroke.color = p.ink;
            v.extreme_bg_color = p.panel;
            v.faint_bg_color = p.panel;
            v.override_text_color = Some(if theme == Theme::Dark {
                p.secondary
            } else {
                p.ink
            });
            v.weak_text_color = match theme {
                _ if contrast => Some(p.muted),
                Theme::Light => Some(Color32::from_gray(77)),
                Theme::Dark => None,
            };
            v.warn_fg_color = if theme == Theme::Dark {
                Color32::from_rgb(255, 185, 108)
            } else {
                Color32::from_rgb(133, 59, 0)
            };
            v.error_fg_color = if theme == Theme::Dark {
                Color32::from_rgb(255, 154, 151)
            } else {
                Color32::from_rgb(173, 50, 60)
            };
            v.window_shadow = egui::Shadow {
                offset: [0, 8],
                blur: 32,
                spread: 0,
                color: Color32::from_black_alpha(46),
            };
            v.popup_shadow = egui::Shadow {
                offset: [0, 4],
                blur: 16,
                spread: 0,
                color: Color32::from_black_alpha(28),
            };
            v.window_stroke = Stroke::new(1.0, p.line);
            v.widgets.noninteractive.bg_stroke = v.window_stroke;
            v.widgets.noninteractive.fg_stroke.color = p.ink;
            v.widgets.inactive.weak_bg_fill = p.subtle;
            v.widgets.hovered.weak_bg_fill = p.subtle;
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.line);
            v.widgets.active.bg_stroke = Stroke::new(1.0, CONVERT_ACCENT);
            v.widgets.hovered.expansion = 0.0;
            v.widgets.active.expansion = 0.0;
            for widget in [
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
            ] {
                widget.corner_radius = 7.into();
            }
        });
    }
}

pub(crate) fn modal(context: &Context, id: egui::Id, opacity: f32) -> egui::Modal {
    let modal = egui::Modal::new(id)
        .frame(egui::Frame::window(&context.global_style()))
        .backdrop_color(Color32::TRANSPARENT);
    // Keep the modal's click catcher, but dim only the visible window.
    context.layer_painter(modal.area.layer()).rect_filled(
        context.content_rect(),
        crate::chrome::corner_radius(context),
        Color32::from_black_alpha((opacity * 85.0).round() as u8),
    );
    modal
}

pub(crate) const CONVERT_ACCENT: Color32 = Color32::from_rgb(250, 146, 56);
pub(crate) const ACCENT_TEXT: Color32 = Color32::from_rgb(41, 26, 13);

/// Two contrasting edges keep keyboard focus visible even over thumbnails and accent fills.
pub(crate) fn focus_ring(ui: &Ui, response: &egui::Response, radius: u8) {
    if response.has_focus() {
        let p = Palette::new(ui);
        for (width, color) in [(3.0, p.surface), (1.5, p.ink)] {
            ui.painter().rect_stroke(
                response.rect,
                radius,
                Stroke::new(width, color),
                egui::StrokeKind::Inside,
            );
        }
    }
}

pub(crate) fn accent_selection(ui: &mut Ui) {
    let visuals = ui.visuals_mut();
    visuals.override_text_color = None;
    visuals.selection.bg_fill = CONVERT_ACCENT;
    visuals.selection.stroke.color = ACCENT_TEXT;
}

enum Appearance {
    Scheme(ThemePreference),
    Contrast(bool),
}

pub(crate) struct SystemTheme {
    updates: Receiver<Appearance>,
    system: Option<ThemePreference>,
    applied: Option<ThemePreference>,
}

impl SystemTheme {
    pub(crate) fn new(context: &Context) -> Self {
        Self {
            updates: watch_system_theme(context),
            system: None,
            applied: None,
        }
    }

    pub(crate) fn apply(&mut self, context: &Context, preference: ThemePreference) {
        for update in self.updates.try_iter() {
            match update {
                Appearance::Scheme(system) => self.system = Some(system),
                Appearance::Contrast(enabled) if high_contrast(context) != enabled => {
                    context.data_mut(|d| d.insert_temp(egui::Id::unique("high_contrast"), enabled));
                    apply_style(context, enabled);
                    context.request_repaint();
                }
                Appearance::Contrast(_) => {}
            }
        }
        let effective = match preference {
            ThemePreference::System => self.system.unwrap_or(preference),
            _ => preference,
        };
        if self.applied != Some(effective) {
            context.set_theme(effective);
            self.applied = Some(effective);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn watch_system_theme(_: &Context) -> Receiver<Appearance> {
    mpsc::channel().1
}

#[cfg(target_os = "linux")]
fn watch_system_theme(context: &Context) -> Receiver<Appearance> {
    use futures_lite::StreamExt;
    use zbus::{Connection, OwnedVariant, Proxy, block_on};

    const APPEARANCE: &str = "org.freedesktop.appearance";
    const COLOR_SCHEME: &str = "color-scheme";
    const CONTRAST: &str = "contrast";

    let context = context.clone();
    let (send, updates) = mpsc::channel();
    std::thread::spawn(move || {
        block_on(async move {
            let connection = Connection::session().await?;
            let proxy = Proxy::new(
                &connection,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
            )
            .await?;
            let signals = proxy.receive_signal("SettingChanged").await;
            let publish = |key: &str, value: &OwnedVariant| {
                let update = match key {
                    COLOR_SCHEME => Appearance::Scheme(portal_theme(value)),
                    CONTRAST => Appearance::Contrast(portal_value(value) == Some(1)),
                    _ => return true,
                };
                if send.send(update).is_err() {
                    return false;
                }
                context.request_repaint();
                true
            };
            for key in [COLOR_SCHEME, CONTRAST] {
                if let Ok(value) = proxy.call("Read", &(APPEARANCE, key)).await
                    && !publish(key, &value)
                {
                    return Ok(());
                }
            }
            let mut signals = match signals {
                Ok(signals) => signals,
                Err(_) => proxy.receive_signal("SettingChanged").await?,
            };
            while let Some(message) = signals.next().await {
                if let Ok((namespace, key, value)) = message
                    .body()
                    .deserialize::<(String, String, OwnedVariant)>()
                    && namespace == APPEARANCE
                    && !publish(&key, &value)
                {
                    break;
                }
            }
            Ok::<_, zbus::Error>(())
        })
    });
    updates
}

#[cfg(target_os = "linux")]
fn portal_value(mut value: &zbus::Variant<'_>) -> Option<u32> {
    use zbus::Variant;

    while let Variant::Variant(inner) = value {
        value = inner;
    }
    match value {
        Variant::U32(v) => Some(*v),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn portal_theme(value: &zbus::Variant<'_>) -> ThemePreference {
    match portal_value(value) {
        Some(1) => ThemePreference::Dark,
        // The portal's no-preference value is also the light default on some desktops.
        Some(_) => ThemePreference::Light,
        _ => ThemePreference::System,
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use zbus::Variant;

    #[test]
    fn portal_schemes_and_wrapped_values_resolve_to_the_expected_theme() {
        assert_eq!(portal_theme(&Variant::U32(1)), ThemePreference::Dark);
        assert_eq!(portal_theme(&Variant::U32(2)), ThemePreference::Light);
        assert_eq!(portal_theme(&Variant::U32(0)), ThemePreference::Light);
        let wrapped = Variant::Variant(Box::new(Variant::U32(2)));
        assert_eq!(portal_theme(&wrapped), ThemePreference::Light);
    }

    #[test]
    fn contrast_tracks_desktop_changes_even_with_a_manual_theme() {
        let context = Context::default();
        install_fonts(&context);
        context.all_styles_mut(|style| {
            style.text_styles.get_mut(&TextStyle::Button).unwrap().size = 14.0;
        });
        let (send, updates) = mpsc::channel();
        let mut theme = SystemTheme {
            updates,
            system: None,
            applied: None,
        };
        send.send(Appearance::Scheme(ThemePreference::Dark))
            .unwrap();
        for enabled in [true, false] {
            send.send(Appearance::Contrast(enabled)).unwrap();
            theme.apply(&context, ThemePreference::Light);
            assert_eq!(context.theme(), Theme::Light);
            assert_eq!(high_contrast(&context), enabled);
            let p = if enabled {
                contrast_palette(false)
            } else {
                Palette::for_dark(false)
            };
            let style = context.style_of(Theme::Light);
            assert_eq!(style.text_styles[&TextStyle::Button].size, 14.0);
            assert_eq!(style.visuals.window_stroke.color, p.line);
            assert!(style.visuals.warn_fg_color.r() < 150);
        }
        theme.apply(&context, ThemePreference::System);
        assert_eq!(context.theme(), Theme::Dark);
    }

    #[test]
    fn selected_conversion_options_use_dark_text_on_the_orange_accent() {
        for theme in [Theme::Light, Theme::Dark] {
            let context = Context::default();
            context.set_theme(theme);
            install_fonts(&context);
            let output = crate::tests::render_ui(&context, Default::default(), |ui| {
                accent_selection(ui);
                let _ = ui.selectable_label(true, "Selected");
            });
            assert!(output.shapes.iter().any(|shape| matches!(
                &shape.shape,
                eframe::egui::Shape::Rect(rect) if rect.fill == CONVERT_ACCENT
            )));
            assert!(output.shapes.iter().any(|shape| matches!(
                &shape.shape,
                eframe::egui::Shape::Text(text) if text.galley.text() == "Selected"
                    && text.override_text_color.unwrap_or(text.fallback_color) == ACCENT_TEXT
            )));
        }
    }
}
