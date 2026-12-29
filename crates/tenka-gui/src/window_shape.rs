//! X11 without a compositor displays zero-alpha pixels as black. Clip the native window there.

use std::sync::Arc;

use eframe::egui::{Context, Id};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::{
    connection::Connection,
    protocol::{
        shape::{ConnectionExt as _, SK, SO},
        xproto::{ClipOrdering, ConnectionExt as _, Rectangle},
    },
};

use crate::chrome;

type Mask = (u16, u16, u16);

fn mask_id() -> Id {
    Id::unique("x11_window_shape")
}

pub(super) fn is_masked(context: &Context) -> bool {
    context.data(|data| data.get_temp::<Mask>(mask_id()).is_some())
}

pub(super) fn install(creation: &eframe::CreationContext<'_>) {
    let Ok(handle) = creation.window_handle() else {
        return;
    };
    let window = match handle.as_raw() {
        RawWindowHandle::Xlib(handle) => handle.window as u32,
        RawWindowHandle::Xcb(handle) => handle.window.get(),
        _ => return,
    };
    let Ok((connection, screen)) = x11rb::connect(None) else {
        return;
    };
    let manager = format!("_NET_WM_CM_S{screen}");
    let Ok(cookie) = connection.intern_atom(true, manager.as_bytes()) else {
        return;
    };
    let Ok(reply) = cookie.reply() else { return };
    if reply.atom != x11rb::NONE {
        let Ok(cookie) = connection.get_selection_owner(reply.atom) else {
            return;
        };
        if !matches!(cookie.reply(), Ok(owner) if owner.owner == x11rb::NONE) {
            return;
        }
    }

    creation.egui_ctx.on_begin_pass(
        "X11 window shape",
        Arc::new(move |ctx| {
            let scale = ctx.pixels_per_point();
            let size = (ctx.viewport_rect().size() * scale).round();
            let radius = if chrome::fills_screen(ctx) {
                0
            } else {
                (chrome::CORNER_RADIUS as f32 * scale).round() as u16
            };
            let mask = (size.x as u16, size.y as u16, radius);
            if ctx.data(|d| d.get_temp::<Mask>(mask_id())) == Some(mask) {
                return;
            }
            let request = if radius == 0 {
                connection.shape_mask(SO::SET, SK::BOUNDING, window, 0, 0, x11rb::NONE)
            } else {
                connection.shape_rectangles(
                    SO::SET,
                    SK::BOUNDING,
                    ClipOrdering::UNSORTED,
                    window,
                    0,
                    0,
                    &rows(mask),
                )
            };
            if request.is_ok() && connection.flush().is_ok() {
                ctx.data_mut(|d| d.insert_temp(mask_id(), mask));
            }
        }),
    );
}

fn rows((width, height, radius): Mask) -> Vec<Rectangle> {
    let r = radius.min(width / 2).min(height / 2);
    let mut rows = vec![Rectangle {
        x: 0,
        y: r as i16,
        width,
        height: height - 2 * r,
    }];
    for y in 0..r {
        let dy = f32::from(r - y) - 0.5;
        let inset = (f32::from(r) - (f32::from(r).powi(2) - dy * dy).sqrt()).round() as u16;
        for line in [y, height - 1 - y] {
            rows.push(Rectangle {
                x: inset as i16,
                y: line as i16,
                width: width - 2 * inset,
                height: 1,
            });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_is_symmetric_and_covers_each_scanline_once() {
        for r in [16, 24, 32] {
            let mask = rows((1080, 720, r));
            let mut widths = [0; 720];
            for rect in mask {
                assert_eq!(rect.width + 2 * rect.x as u16, 1080);
                let top = rect.y as usize;
                for line in &mut widths[top..top + rect.height as usize] {
                    assert_eq!(*line, 0);
                    *line = rect.width;
                }
            }
            assert!(widths.iter().all(|w| *w > 0));
            assert!(widths.iter().eq(widths.iter().rev()));
            assert!(widths[0] < widths[1] && widths[r as usize] == 1080);
        }
    }
}
