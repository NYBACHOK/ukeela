use anyhow::Context;
use gstreamer::{
    glib::object::{Cast, ObjectExt},
    prelude::{ElementExt, GstBinExt},
};
use ukeela_common::VideoFormat;
use ukeela_pipeline::{FramePipeline, output::OutputHandle};

use crate::{GstOutputConfig, VideoCodec};

pub struct GstOutputWriter {
    pipeline: gstreamer::Pipeline,
    appsrc: gstreamer_app::AppSrc,
    framerate: Option<i32>,
    fps_overlay: Option<gstreamer::Element>,
    frame_pipeline: FramePipeline,
}

impl GstOutputWriter {
    pub fn try_new(
        cfg: GstOutputConfig,
        frame_pipeline: FramePipeline,
        show_fps: bool,
    ) -> anyhow::Result<Self> {
        let overlay_stage = if show_fps {
            " ! textoverlay name=fps_overlay text=\"FPS: --\" halignment=left valignment=top"
        } else {
            ""
        };

        let (pipeline_str, framerate) = match cfg {
            GstOutputConfig::FakeSink => (
                format!("appsrc name=src {overlay_stage} ! fakesink sync=false"),
                None,
            ),
            GstOutputConfig::Display { .. } => (
                format!(
                    "appsrc name=src ! videoconvert{overlay_stage} ! videoconvert ! autovideosink sync=false",
                ),
                None,
            ),
            GstOutputConfig::File { path, fps, .. } => (
                format!(
                    "appsrc name=src ! videoconvert{overlay_stage} ! videoconvert ! \
                     x264enc speed-preset=ultrafast tune=zerolatency ! \
                     h264parse ! mp4mux ! filesink location=\"{}\"",
                    path.to_string_lossy(),
                ),
                Some(i32::try_from(fps).context("Output frame rate exceeds GStreamer limits")?),
            ),
            GstOutputConfig::Udp {
                host,
                port,
                fps,
                codec,
                preset,
            } => {
                let (encoder, parser, payloader) = match codec {
                    VideoCodec::H264 => (
                        format!("x264enc speed-preset={preset} tune=zerolatency key-int-max={fps}"),
                        "h264parse",
                        "rtph264pay config-interval=-1",
                    ),
                    VideoCodec::H265 => (
                        format!("x265enc speed-preset={preset} tune=zerolatency key-int-max={fps}"),
                        "h265parse",
                        "rtph265pay config-interval=-1",
                    ),
                };
                (
                    format!(
                        "appsrc name=src{overlay_stage} ! \
                         videoconvert ! {encoder} ! {parser} ! {payloader} ! \
                         udpsink host=\"{host}\" port={port} sync=false",
                    ),
                    Some(i32::try_from(fps).context("Output frame rate exceeds GStreamer limits")?),
                )
            }
            GstOutputConfig::Custom { pipeline } => (pipeline, None),
        };

        tracing::info!(pipeline = %pipeline_str, "Opening GStreamer Egress pipine");

        let pipeline = gstreamer::parse::launch(&pipeline_str)
            .context("Failed to create GStreamer output pipeline")?
            .downcast::<gstreamer::Pipeline>()
            .unwrap();

        let appsrc = pipeline
            .by_name("src")
            .context("Appsrc not found")?
            .downcast::<gstreamer_app::AppSrc>()
            .unwrap();

        appsrc.set_stream_type(gstreamer_app::AppStreamType::Stream);
        appsrc.set_format(gstreamer::Format::Time);

        let fps_overlay = if show_fps {
            Some(pipeline.by_name("fps_overlay").context(
                "FPS display requested, but output pipeline has no \
                 textoverlay element named fps_overlay",
            )?)
        } else {
            None
        };

        Ok(Self {
            pipeline,
            appsrc,
            framerate,
            fps_overlay,
            frame_pipeline,
        })
    }

    pub fn start_output_thread(self, mut output_handle: OutputHandle) {
        let Self {
            pipeline,
            appsrc,
            framerate,
            fps_overlay,
            frame_pipeline,
        } = self;

        if let Err(e) = pipeline.set_state(gstreamer::State::Playing) {
            tracing::error!(error = ?e, "Changing state of Egress");

            frame_pipeline.shutdown();
            return;
        }

        tokio::spawn(async move {
            let mut fps_window_start = std::time::Instant::now();
            let mut frames_in_window = 0u64;
            let mut fps = None;
            let mut last_caps: Option<(i32, i32, &'static str)> = None;

            let mut shutdown_rx = frame_pipeline.subscribe();

            tracing::info!("Started output gst pipeline");

            loop {
                let mut frame = tokio::select! {
                    _signal = shutdown_rx.recv() => {
                        break;
                    }
                    frame = output_handle.receive_frame()=> {
                        match frame {
                            Some(frame) =>frame,
                            _ => break,
                        }
                    }
                };

                let (Ok(width), Ok(height)) =
                    (i32::try_from(frame.width), i32::try_from(frame.height))
                else {
                    tracing::error!("Frame dimensions exceed GStreamer limits");
                    continue;
                };

                let format = match &frame.format {
                    VideoFormat::BGR => "BGR",
                    VideoFormat::BGRA => "BGRA",
                    VideoFormat::RGBA => "RGBA",
                };
                if last_caps != Some((width, height, format)) {
                    let mut caps_builder = gstreamer::Caps::builder("video/x-raw")
                        .field("width", width)
                        .field("height", height)
                        .field("format", format);

                    if let Some(framerate) = framerate {
                        caps_builder =
                            caps_builder.field("framerate", gstreamer::Fraction::new(framerate, 1));
                    }

                    appsrc.set_caps(Some(&caps_builder.build()));
                    tracing::info!(width, height, "Output resolution changed");
                    last_caps = Some((width, height, format));
                }

                if let (Some(overlay), Some(fps_val)) = (&fps_overlay, fps) {
                    overlay.set_property("text", format!("FPS: {fps_val:.1}"));
                }

                let frame_data = frame.data.as_raw();

                // Convert Frame to GStreamer buffer
                let mut buffer = gstreamer::Buffer::with_size(frame_data.len())
                    .expect("Failed to create buffer");

                {
                    let buffer_mut = buffer.get_mut().unwrap();
                    let pts =
                        gstreamer::ClockTime::from_nseconds(frame.timestamp.as_nanos() as u64);
                    buffer_mut.set_pts(pts);

                    let mut map = buffer_mut.map_writable().unwrap();
                    map.copy_from_slice(frame_data);
                }

                // Push buffer to pipeline
                let push_result = appsrc.push_buffer(buffer);
                let (original_order, changed_order, arrival_time) = {
                    let metadata = &mut frame.metadata;
                    (
                        metadata.original_order,
                        metadata.order,
                        metadata.arrival_time,
                    )
                };
                let processed_time = arrival_time.map(|arrival| arrival.elapsed());
                tracing::debug!(
                    frame_id = frame.id,
                    original_order = ?original_order,
                    changed_order = ?changed_order,
                    processed_time_ms = ?processed_time
                        .map(|duration| duration.as_secs_f64() * 1000.0),
                    egress_success = push_result.is_ok(),
                    "Frame processing completed from ingress to egress"
                );

                if let Err(error) = push_result {
                    tracing::warn!("Failed to push frame to output sink: {error}");
                } else {
                    frames_in_window += 1;
                }

                let elapsed = fps_window_start.elapsed();
                if elapsed >= std::time::Duration::from_secs(1) {
                    fps = Some(frames_in_window as f64 / elapsed.as_secs_f64());
                    frames_in_window = 0;
                    fps_window_start = std::time::Instant::now();
                }
            }

            frame_pipeline.shutdown();

            let _ = pipeline.set_state(gstreamer::State::Null);

            tracing::info!("Closed output gst pipeline");
        });
    }
}
