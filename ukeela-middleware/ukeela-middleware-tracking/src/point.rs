use std::fmt;
use std::sync::Mutex;

use anyhow::anyhow;
use image::GrayImage;
use optical_flow_lk::{
    DEFAULT_FB_THRESHOLD, DEFAULT_MIN_EIGEN_THRESHOLD, TrackParams, TrackStatus, TrackerContext,
};
use purecv::core::{Matrix, Point};
use ukeela_common::extensions::lock::AcquireMutexLock;

use super::*;

const PYRAMID_LEVELS: usize = 3;
const WINDOW_SIZE: usize = 21;
const MAX_ITERATIONS: usize = 30;

#[derive(Clone)]
pub struct TrackingPointMiddleware {
    state: Arc<Mutex<State>>,
}

struct State {
    /// Point tracked into the previous frame; `None` before the first frame.
    point: Option<Point<f32>>,
    tracker: TrackerContext,
    /// Dimensions of the frame the tracked point belongs to.
    previous_dimensions: Option<(u32, u32)>,
}

impl TrackingPointMiddleware {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                point: None,
                tracker: TrackerContext::new(),
                previous_dimensions: None,
            })),
        }
    }

    fn process_frame(&self, mut frame: Frame) -> anyhow::Result<Frame> {
        let grayscale = frame
            .metadata
            .grayscale
            .as_ref()
            .ok_or(anyhow!("frame metadata doesn't contain grayscale"))?;
        let grayscale = gray_image_from_matrix(grayscale)?;
        let dimensions = grayscale.dimensions();

        let mut state = self.state.acquire_lock();
        state.tracker.advance(&grayscale, PYRAMID_LEVELS);

        // Track the point from the previous frame, but only while a point is
        // present and the frame size did not change.
        let previous_point = state
            .point
            .filter(|_| state.previous_dimensions == Some(dimensions));

        let mut tracked = None;
        if let Some(point) = previous_point {
            let params = TrackParams {
                window_size: WINDOW_SIZE,
                max_iterations: MAX_ITERATIONS,
                min_eigen_threshold: DEFAULT_MIN_EIGEN_THRESHOLD,
            };

            tracked = state
                .tracker
                .track_fb(&[(point.x, point.y)], None, params, DEFAULT_FB_THRESHOLD)
                .first()
                .filter(|result| {
                    result.status == TrackStatus::Tracked
                        && point_is_in_bounds(result.pos.0, result.pos.1, dimensions)
                })
                .map(|result| Point::new(result.pos.0, result.pos.1));
        }

        // No point is present (first frame or the track was lost): capture
        // the center of the frame as the point to track.
        let point = tracked.unwrap_or_else(|| frame_center(&frame));

        state.point = Some(point);
        state.previous_dimensions = Some(dimensions);
        frame.metadata.tracked_point = Some(point);

        Ok(frame)
    }
}

impl Default for TrackingPointMiddleware {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for TrackingPointMiddleware {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TrackingPointMiddleware")
            .finish_non_exhaustive()
    }
}

impl Middleware for TrackingPointMiddleware {
    fn name(&self) -> &'static str {
        "tracking_point"
    }

    async fn process_async(&self, frame: Frame) -> ProcessResult {
        tokio::runtime::Handle::current()
            .spawn_blocking({
                let this = self.clone();

                move || this.process_frame(frame)
            })
            .await?
    }

    fn process(&self, frame: Frame) -> ProcessResult {
        self.process_frame(frame)
    }
}

fn frame_center(frame: &Frame) -> Point<f32> {
    Point::new(frame.width as f32 / 2.0, frame.height as f32 / 2.0)
}

fn point_is_in_bounds(x: f32, y: f32, (width, height): (u32, u32)) -> bool {
    x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0 && x < width as f32 && y < height as f32
}

fn gray_image_from_matrix(matrix: &Matrix<u8>) -> anyhow::Result<GrayImage> {
    let width = u32::try_from(matrix.cols)?;
    let height = u32::try_from(matrix.rows)?;
    GrayImage::from_raw(width, height, matrix.data.clone())
        .ok_or_else(|| anyhow!("grayscale matrix dimensions do not match its data"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use purecv::core::Matrix;
    use ukeela_common::{Frame, FrameData, Middleware, VideoFormat};

    use super::TrackingPointMiddleware;

    const WIDTH: usize = 96;
    const HEIGHT: usize = 96;

    #[test]
    fn first_frame_seeds_point_at_frame_center() {
        let middleware = TrackingPointMiddleware::new();

        let processed = middleware
            .process(textured_frame(0, 0))
            .expect("tracking processing succeeds");

        let point = processed
            .metadata
            .tracked_point
            .expect("tracked point should be seeded");
        assert!((point.x - 48.0).abs() <= f32::EPSILON);
        assert!((point.y - 48.0).abs() <= f32::EPSILON);
    }

    #[test]
    fn tracked_point_follows_translated_texture() {
        let middleware = TrackingPointMiddleware::new();

        let first = middleware
            .process(textured_frame(0, 0))
            .expect("tracking processing succeeds");
        let first_point = first
            .metadata
            .tracked_point
            .expect("tracked point should be seeded");

        // The whole texture moves right by 4 and down by 2 pixels.
        let second = middleware
            .process(textured_frame(4, 2))
            .expect("tracking processing succeeds");
        let second_point = second
            .metadata
            .tracked_point
            .expect("tracked point should be tracked");

        assert!((second_point.x - (first_point.x + 4.0)).abs() < 0.5);
        assert!((second_point.y - (first_point.y + 2.0)).abs() < 0.5);
    }

    #[test]
    fn lost_track_recaptures_frame_center() {
        let middleware = TrackingPointMiddleware::new();

        let _ = middleware
            .process(textured_frame(0, 0))
            .expect("tracking processing succeeds");
        let second = middleware
            .process(textured_frame(4, 2))
            .expect("tracking processing succeeds");
        let second_point = second
            .metadata
            .tracked_point
            .expect("tracked point should be tracked");

        // A flat frame cannot be tracked, so the point is lost and the
        // center is captured again.
        let lost = middleware
            .process(flat_frame())
            .expect("tracking processing succeeds");

        let point = lost
            .metadata
            .tracked_point
            .expect("tracked point should be re-captured");
        assert!(second_point.x > 52.0 && second_point.y > 50.0);
        assert!((point.x - 48.0).abs() <= f32::EPSILON);
        assert!((point.y - 48.0).abs() <= f32::EPSILON);
    }

    #[test]
    fn dimension_change_recaptures_frame_center() {
        let middleware = TrackingPointMiddleware::new();

        let _ = middleware
            .process(textured_frame(0, 0))
            .expect("tracking processing succeeds");

        let processed = middleware
            .process(textured_frame_with_size(128, 128, 0, 0))
            .expect("tracking processing succeeds");

        let point = processed
            .metadata
            .tracked_point
            .expect("tracked point should be re-captured");
        assert!((point.x - 64.0).abs() <= f32::EPSILON);
        assert!((point.y - 64.0).abs() <= f32::EPSILON);
    }

    #[test]
    fn missing_grayscale_fails_the_frame() {
        let middleware = TrackingPointMiddleware::new();
        let frame = Frame::new(
            FrameData::new(WIDTH as u32, HEIGHT as u32),
            WIDTH,
            HEIGHT,
            VideoFormat::RGBA,
        );

        let result = middleware.process(frame);

        assert!(result.is_err());
    }

    fn textured_frame(offset_x: i32, offset_y: i32) -> Frame {
        textured_frame_with_size(WIDTH, HEIGHT, offset_x, offset_y)
    }

    fn textured_frame_with_size(
        width: usize,
        height: usize,
        offset_x: i32,
        offset_y: i32,
    ) -> Frame {
        let texture = Matrix::from_vec(
            height,
            width,
            1,
            (0..height)
                .flat_map(|y| {
                    (0..width).map(move |x| {
                        let x = x as i32 - offset_x;
                        let y = y as i32 - offset_y;
                        ((x * 73 + y * 151 + x * y * 17) ^ (x * 31 + y * 47)) as u8
                    })
                })
                .collect(),
        );

        frame_with_grayscale(width, height, texture)
    }

    fn flat_frame() -> Frame {
        frame_with_grayscale(
            WIDTH,
            HEIGHT,
            Matrix::from_vec(HEIGHT, WIDTH, 1, vec![0; WIDTH * HEIGHT]),
        )
    }

    fn frame_with_grayscale(width: usize, height: usize, grayscale: Matrix<u8>) -> Frame {
        let mut frame = Frame::new(
            FrameData::new(width as u32, height as u32),
            width,
            height,
            VideoFormat::RGBA,
        );
        frame.metadata.grayscale = Some(Arc::new(grayscale));
        frame
    }
}
