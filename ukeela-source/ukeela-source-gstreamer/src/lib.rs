use std::path::PathBuf;

pub mod input;
pub mod output;

#[derive(Debug, Clone)]
pub enum GstInputConfig {
    Camera { camera_device: String, fps: u32 },
    Libcamera { fps: u32, width: u32, height: u32 },
    File { path: PathBuf },
    Custom { pipeline: String },
}

/// Video codec used by the encoded `Udp` output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
}

/// Encoder speed preset; the names match the `speed-preset` values accepted
/// by `x264enc` and `x265enc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderPreset {
    Ultrafast,
    Superfast,
    Veryfast,
    Faster,
    Fast,
    Medium,
    Slow,
    Slower,
    Veryslow,
    Placebo,
}

impl std::fmt::Display for EncoderPreset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ultrafast => "ultrafast",
            Self::Superfast => "superfast",
            Self::Veryfast => "veryfast",
            Self::Faster => "faster",
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
            Self::Slower => "slower",
            Self::Veryslow => "veryslow",
            Self::Placebo => "placebo",
        })
    }
}

#[derive(Debug, Clone)]
pub enum GstOutputConfig {
    FakeSink,
    Display,
    File {
        fps: u32,
        path: PathBuf,
    },
    /// H.264 or H.265 over RTP to a UDP destination.
    Udp {
        host: String,
        port: u16,
        fps: u32,
        codec: VideoCodec,
        preset: EncoderPreset,
    },
    Custom {
        pipeline: String,
    },
}
