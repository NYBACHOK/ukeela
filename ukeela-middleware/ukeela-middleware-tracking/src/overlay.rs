use super::*;

const PURPLE_PIXEL: Rgba<u8> = image::Rgba([128, 0, 128, 255]);
const POINT_RADIUS: i32 = 4;

#[derive(Debug, Clone, Copy)]
pub struct TrackingPointOverlayMiddleware {}

impl TrackingPointOverlayMiddleware {
    #[must_use]
    pub fn new() -> Self {
        Self {}
    }

    pub fn process_frame(&self, mut frame: Frame) -> ProcessResult {
        let Some(point) = frame.metadata.tracked_point else {
            return Ok(frame);
        };

        // Unique ownership of the Arc buffer (Clone-on-Write)
        if Arc::strong_count(&frame.data) > 1 {
            let inner = (*frame.data).clone();
            frame.data = Arc::new(inner);
        }

        let raw_data =
            Arc::get_mut(&mut frame.data).expect("Frame data should be uniquely owned after clone");

        draw_point(raw_data, (point.x, point.y));

        Ok(frame)
    }
}

impl Default for TrackingPointOverlayMiddleware {
    fn default() -> Self {
        Self::new()
    }
}

impl Middleware for TrackingPointOverlayMiddleware {
    fn name(&self) -> &'static str {
        "tracking_point_overlay"
    }

    fn process_async(&self, frame: Frame) -> impl std::future::Future<Output = ProcessResult> {
        std::future::ready(self.process_frame(frame))
    }

    fn process(&self, frame: Frame) -> ProcessResult {
        self.process_frame(frame)
    }
}

/// Draw the tracked point as a small purple disc.
fn draw_point(image: &mut FrameData, point: (f32, f32)) {
    if !point.0.is_finite() || !point.1.is_finite() {
        return;
    }

    let center_x = point.0.round() as i32;
    let center_y = point.1.round() as i32;
    let radius_squared = POINT_RADIUS * POINT_RADIUS;

    for dy in -POINT_RADIUS..=POINT_RADIUS {
        for dx in -POINT_RADIUS..=POINT_RADIUS {
            if dx * dx + dy * dy > radius_squared {
                continue;
            }

            let x = center_x + dx;
            let y = center_y + dy;
            if x >= 0 && y >= 0 && (x as u32) < image.width() && (y as u32) < image.height() {
                image.put_pixel(x as u32, y as u32, PURPLE_PIXEL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ukeela_common::{Frame, FrameData, Middleware, VideoFormat};

    use super::{PURPLE_PIXEL, TrackingPointOverlayMiddleware};

    fn frame(tracked_point: Option<purecv::core::Point<f32>>) -> Frame {
        let mut frame = Frame::new(FrameData::new(16, 16), 16, 16, VideoFormat::RGBA);
        frame.metadata.tracked_point = tracked_point;
        frame
    }

    #[test]
    fn overlay_draws_purple_pixel_at_tracked_point() {
        let middleware = TrackingPointOverlayMiddleware::new();

        let processed = middleware
            .process(frame(Some(purecv::core::Point::new(8.0, 8.0))))
            .expect("overlay processing succeeds");

        assert_eq!(processed.data.get_pixel(8, 8), &PURPLE_PIXEL);
    }

    #[test]
    fn overlay_leaves_frames_without_tracked_point_untouched() {
        let middleware = TrackingPointOverlayMiddleware::new();

        let processed = middleware
            .process(frame(None))
            .expect("overlay processing succeeds");

        assert_eq!(processed.data.get_pixel(8, 8), &image::Rgba([0, 0, 0, 0]));
    }
}
