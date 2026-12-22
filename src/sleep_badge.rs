//! The battery figure on the sleep screen: a small white label in the
//! bottom-right corner, over whatever standby shows.
//!
//! The label always has the same size, so drawing it again on the frame that
//! is on the glass covers the previous one completely: no copy of the
//! picture without the label is needed.

use core::convert::Infallible;

use embedded_graphics::{
    pixelcolor::BinaryColor,
    prelude::{Drawable, Point, Primitive, Size},
    primitives::{PrimitiveStyleBuilder, Rectangle, RoundedRectangle},
};

use crate::{
    app::{
        display::UiFontSize,
        typography::{style_for, Text, UiTextRole},
        widgets::status_glyphs::{draw_battery_icon, BATTERY_SIZE},
    },
    framebuffer::FrameBuffer,
    orientation::{DisplayOrientation, OrientedFrameBuffer},
    standby::BatteryBadge,
};

/// Gap between the label and the edges of the screen.
const MARGIN: i32 = 14;
const HEIGHT: i32 = 40;
const PAD_X: i32 = 10;
const ICON_GAP: i32 = 6;
const STROKE: u32 = 2;
const CORNER: Size = Size::new(12, 12);

/// Where the label goes, in portrait logical coordinates.
#[must_use]
pub fn badge_bounds() -> Rectangle {
    let style = style_for(UiFontSize::Standard, UiTextRole::Heading, BinaryColor::On);
    let width = PAD_X + BATTERY_SIZE.width as i32 + ICON_GAP + style.text_width("100%") + PAD_X;
    let screen = DisplayOrientation::Portrait.logical_size();
    Rectangle::new(
        Point::new(
            screen.width as i32 - MARGIN - width,
            screen.height as i32 - MARGIN - HEIGHT,
        ),
        Size::new(width as u32, HEIGHT as u32),
    )
}

/// Draw the label on a sleep frame, over the one it already has, if any.
pub fn draw_battery_badge(frame: &mut FrameBuffer, badge: BatteryBadge) {
    let mut display = OrientedFrameBuffer::new(frame, DisplayOrientation::Portrait);
    match draw(&mut display, badge) {
        Ok(()) => {}
        Err(never) => match never {},
    }
}

fn draw(display: &mut OrientedFrameBuffer<'_>, badge: BatteryBadge) -> Result<(), Infallible> {
    let bounds = badge_bounds();
    let label_style = PrimitiveStyleBuilder::new()
        .fill_color(BinaryColor::Off)
        .stroke_color(BinaryColor::On)
        .stroke_width(STROKE)
        .stroke_alignment(embedded_graphics::primitives::StrokeAlignment::Inside)
        .build();
    RoundedRectangle::with_equal_corners(bounds, CORNER)
        .into_styled(label_style)
        .draw(display)?;

    let left = bounds.top_left.x + PAD_X;
    draw_battery_icon(
        display,
        Point::new(
            left,
            bounds.top_left.y + (HEIGHT - BATTERY_SIZE.height as i32) / 2,
        ),
        badge.percent,
        badge.external,
        BinaryColor::On,
    )?;

    let style = style_for(UiFontSize::Standard, UiTextRole::Heading, BinaryColor::On);
    let text = badge.percent.map_or_else(
        || "--%".to_string(),
        |percent| format!("{}%", percent.min(100)),
    );
    let (ink_top, ink_bottom) = style.text_ink_bounds(&text);
    let baseline = bounds.top_left.y + (HEIGHT - (ink_bottom - ink_top)) / 2 - ink_top;
    // Right-aligned, so "7%" does not leave its gap at the edge.
    let right = bounds.top_left.x + bounds.size.width as i32 - PAD_X;
    Text::new(
        &text,
        Point::new(right - style.text_width(&text), baseline),
        style,
    )
    .draw(display)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use embedded_graphics::prelude::Point;

    use super::{badge_bounds, draw_battery_badge};
    use crate::{framebuffer::FrameBuffer, orientation::DisplayOrientation, standby::BatteryBadge};

    fn badge(percent: u8, external: bool) -> BatteryBadge {
        BatteryBadge {
            percent: Some(percent),
            external,
        }
    }

    fn black_frame() -> FrameBuffer {
        let mut frame = FrameBuffer::new_white();
        frame.invert();
        frame
    }

    #[test]
    fn a_new_figure_covers_the_old_one_completely() {
        for (first, second) in [
            (badge(100, true), badge(7, false)),
            (badge(8, false), badge(100, false)),
        ] {
            let mut twice = black_frame();
            draw_battery_badge(&mut twice, first);
            draw_battery_badge(&mut twice, second);
            let mut once = black_frame();
            draw_battery_badge(&mut once, second);
            assert_eq!(twice.as_bytes(), once.as_bytes());
        }
    }

    #[test]
    fn the_picture_outside_the_label_is_left_alone() {
        let mut frame = black_frame();
        draw_battery_badge(&mut frame, badge(100, true));
        let bounds = badge_bounds();
        let screen = DisplayOrientation::Portrait.logical_size();
        let (mut inside_white, mut outside_white) = (0, 0);
        for y in 0..screen.height as i32 {
            for x in 0..screen.width as i32 {
                let point = Point::new(x, y);
                let native = DisplayOrientation::Portrait
                    .map_logical_to_native(point)
                    .unwrap();
                if frame.is_black(native) == Some(false) {
                    let inside = x >= bounds.top_left.x
                        && y >= bounds.top_left.y
                        && x < bounds.top_left.x + bounds.size.width as i32
                        && y < bounds.top_left.y + bounds.size.height as i32;
                    if inside {
                        inside_white += 1;
                    } else {
                        outside_white += 1;
                    }
                }
            }
        }
        assert!(inside_white > 0);
        assert_eq!(outside_white, 0);
    }
}
