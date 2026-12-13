pub const WHEEL_PIXELS_PER_STEP: f64 = 100.0;
const PIXEL_CENTER: f64 = 0.5;
const CENTERING_DIVISOR: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pixels {
    pub width: f64,
    pub height: f64,
}

#[must_use]
pub fn picture_box(rect: Rect, canvas: Pixels) -> Rect {
    let scale = (rect.width / canvas.width).min(rect.height / canvas.height);
    let width = canvas.width * scale;
    let height = canvas.height * scale;
    Rect {
        left: rect.left + (rect.width - width) / CENTERING_DIVISOR,
        top: rect.top + (rect.height - height) / CENTERING_DIVISOR,
        width,
        height,
    }
}

#[must_use]
pub fn pixel_center_fraction(offset: f64, extent: f64, pixels: f64) -> f64 {
    let pixel = ((offset / extent) * pixels).floor().clamp(0.0, pixels - 1.0);
    (pixel + PIXEL_CENTER) / pixels
}

#[must_use]
pub fn aim(client_x: f64, client_y: f64, rect: Rect, canvas: Pixels) -> (f64, f64) {
    let picture = picture_box(rect, canvas);
    (
        pixel_center_fraction(client_x - picture.left, picture.width, canvas.width),
        pixel_center_fraction(client_y - picture.top, picture.height, canvas.height),
    )
}

#[derive(Debug, Default)]
pub struct WheelAccumulator {
    pixels: f64,
}

impl WheelAccumulator {
    pub fn pixel_clicks(&mut self, delta_y: f64) -> i32 {
        self.pixels += delta_y;
        let steps = (self.pixels / WHEEL_PIXELS_PER_STEP).trunc();
        if steps == 0.0 {
            return 0;
        }
        self.pixels -= steps * WHEEL_PIXELS_PER_STEP;
        whole(-steps)
    }
}

#[must_use]
pub fn line_clicks(delta_y: f64) -> i32 {
    if delta_y == 0.0 || delta_y.is_nan() { 0 } else { whole(-delta_y.signum()) }
}

fn whole(clicks: f64) -> i32 {
    #[expect(clippy::cast_possible_truncation)]
    let rounded = clicks.round() as i32;
    rounded
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: Pixels = Pixels { width: 200.0, height: 100.0 };

    fn element(width: f64, height: f64) -> Rect {
        Rect { left: 10.0, top: 20.0, width, height }
    }

    #[test]
    fn a_picture_that_fits_exactly_fills_the_element() {
        assert_eq!(picture_box(element(200.0, 100.0), CANVAS), element(200.0, 100.0));
    }

    #[test]
    fn a_taller_element_letterboxes_the_picture_vertically() {
        let picture = picture_box(element(200.0, 300.0), CANVAS);
        assert_eq!(picture, Rect { left: 10.0, top: 120.0, width: 200.0, height: 100.0 });
    }

    #[test]
    fn a_wider_element_pillarboxes_the_picture_horizontally() {
        let picture = picture_box(element(400.0, 100.0), CANVAS);
        assert_eq!(picture, Rect { left: 110.0, top: 20.0, width: 200.0, height: 100.0 });
    }

    #[test]
    fn a_position_becomes_the_centre_of_its_pixel_and_stays_inside_the_picture() {
        assert_eq!(pixel_center_fraction(0.0, 200.0, 200.0), 0.5 / 200.0);
        assert_eq!(pixel_center_fraction(-30.0, 200.0, 200.0), 0.5 / 200.0);
        assert_eq!(pixel_center_fraction(9_999.0, 200.0, 200.0), 199.5 / 200.0);
        assert_eq!(pixel_center_fraction(100.0, 200.0, 200.0), 100.5 / 200.0);
    }

    #[test]
    fn aiming_subtracts_the_picture_origin_before_scaling() {
        let (x, y) = aim(110.0, 70.0, element(200.0, 100.0), CANVAS);
        assert_eq!((x, y), (100.5 / 200.0, 50.5 / 100.0));
    }

    #[test]
    fn pixel_wheel_deltas_add_up_to_whole_steps_and_keep_the_rest() {
        let mut wheel = WheelAccumulator::default();
        assert_eq!(wheel.pixel_clicks(60.0), 0);
        assert_eq!(wheel.pixel_clicks(60.0), -1);
        assert_eq!(wheel.pixel_clicks(280.0), -3);
        assert_eq!(wheel.pixel_clicks(-20.0), 0);
        assert_eq!(wheel.pixel_clicks(-120.0), 1);
    }

    #[test]
    fn a_line_wheel_turns_one_click_whatever_its_size() {
        assert_eq!(line_clicks(7.0), -1);
        assert_eq!(line_clicks(-3.0), 1);
        assert_eq!(line_clicks(0.0), 0);
    }
}
