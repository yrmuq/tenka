use std::sync::mpsc::{self, Receiver};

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
    for theme in [Theme::Light, Theme::Dark] {
        context.style_mut_of(theme, |style| {
            style
                .text_styles
                .insert(TextStyle::Heading, FontId::new(18.0, heading()));
            style
                .text_styles
                .insert(TextStyle::Button, FontId::new(13.5, medium()));
            style
                .text_styles
                .insert(TextStyle::Small, FontId::proportional(12.0));
            let p = crate::workspace::Palette::for_dark(theme == Theme::Dark);
            let v = &mut style.visuals;
            v.window_corner_radius = 15.into();
            v.menu_corner_radius = 10.into();
            v.window_fill = p.surface;
            v.panel_fill = p.surface;
            v.selection.bg_fill = p.subtle.lerp_to_gamma(CONVERT_ACCENT, 0.26);
            v.selection.stroke.color = p.ink;
            v.extreme_bg_color = p.panel;
            v.faint_bg_color = p.panel;
            if theme == Theme::Dark {
                v.override_text_color = Some(p.secondary);
            }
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
            style.spacing.menu_margin = 7.into();
            style.spacing.window_margin = 16.into();
        });
    }
}

pub(crate) fn modal(context: &Context, id: egui::Id) -> egui::Modal {
    modal_with_opacity(context, id, 1.0)
}

pub(crate) fn modal_with_opacity(context: &Context, id: egui::Id, opacity: f32) -> egui::Modal {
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

pub(crate) fn apply_light_text_contrast(context: &Context) {
    context.style_mut_of(Theme::Light, |style| {
        style.visuals.override_text_color = Some(crate::workspace::Palette::for_dark(false).ink);
        style.visuals.weak_text_color = Some(Color32::from_gray(77));
    });
}

pub(crate) fn accent_selection(ui: &mut Ui) {
    let visuals = ui.visuals_mut();
    visuals.override_text_color = None;
    visuals.selection.bg_fill = CONVERT_ACCENT;
    visuals.selection.stroke.color = ACCENT_TEXT;
}

pub(crate) struct SystemTheme {
    updates: Receiver<ThemePreference>,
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
        if let Some(system) = self.updates.try_iter().last() {
            self.system = Some(system);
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
fn watch_system_theme(_: &Context) -> Receiver<ThemePreference> {
    mpsc::channel().1
}

#[cfg(target_os = "linux")]
fn watch_system_theme(context: &Context) -> Receiver<ThemePreference> {
    use futures_lite::StreamExt;
    use zbus::{Connection, OwnedVariant, Proxy, block_on};

    const APPEARANCE: &str = "org.freedesktop.appearance";
    const COLOR_SCHEME: &str = "color-scheme";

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
            let publish = |value: &OwnedVariant| {
                if send.send(portal_theme(value)).is_err() {
                    return false;
                }
                context.request_repaint();
                true
            };
            if let Ok(value) = proxy.call("Read", &(APPEARANCE, COLOR_SCHEME)).await
                && !publish(&value)
            {
                return Ok(());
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
                    && key == COLOR_SCHEME
                    && !publish(&value)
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
fn portal_theme(mut value: &zbus::Variant<'_>) -> ThemePreference {
    use zbus::Variant;

    while let Variant::Variant(inner) = value {
        value = inner;
    }
    match value {
        Variant::U32(1) => ThemePreference::Dark,
        // The portal's no-preference value is also the light default on some desktops.
        Variant::U32(_) => ThemePreference::Light,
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
    fn selected_conversion_options_use_dark_text_on_the_orange_accent() {
        for theme in [Theme::Light, Theme::Dark] {
            let context = Context::default();
            context.set_theme(theme);
            apply_light_text_contrast(&context);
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
