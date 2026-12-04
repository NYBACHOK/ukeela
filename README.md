# Ukeela

Ukeela is a learning project for exploring computer-vision concepts from OpenCV and Rust equivalents. Video stabilization is the practical focus: it provides a way to experiment with feature detection, optical-flow tracking, motion estimation, and smoothing while building a video-processing pipeline in Rust.

The workspace is split into crates for shared frame and middleware types, processing chains, the frame pipeline, video sources, and individual processing steps. The CLI connects these pieces; it is an example and control surface for the project, rather than the project's primary goal.

## Prerequisites

Install Rust on Linux/MacOS with:

```bash
curl --proto '=https' --tlsv1.2 https://sh.rustup.rs -sSf | sh
```

If you need install on Windows visit [this](https://rust-lang.org/tools/install/) page.

## Running

The following example reads from a camera, displays the stabilized video(without cropping) with FPS and feature overlays, and enables the Lucas–Kanade optical-flow path:

```sh
RUSTFLAGS="-C target-cpu=native" cargo run --release -- \
  --scale 100 camera /dev/video0 display \
  --log-level info \
  --features-method fast \
  --show-fps \
  --display-features \
  --display-motion-vectors \
  --smoothing-factor 10 \
  --display-stabilization \
  --processing-type single \
  --optical-flow-lk
```

Use `cargo run -p ukeela-cli -- --help` to see all available sources, outputs, and processing options.

## Streaming over UDP

The `udp` output encodes frames as H.264 (default) or H.265 and streams them over RTP/UDP:

```sh
RUSTFLAGS="-C target-cpu=native" cargo run --release -- \
  --scale 25 camera /dev/video0 udp 127.0.0.1 --port 5000 \
  --optical-flow-lk
```

Receive the H.264 stream with:

```sh
gst-launch-1.0 udpsrc port=5000 \
  caps="application/x-rtp,media=video,clock-rate=90000,encoding-name=H264,payload=96" \
  ! rtph264depay ! h264parse ! avdec_h264 ! videoconvert ! autovideosink
```

For H.265, change the caps and the decode chain:

```sh
gst-launch-1.0 udpsrc port=5000 \
  caps="application/x-rtp,media=video,clock-rate=90000,encoding-name=H265,payload=96" \
  ! rtph265depay ! h265parse ! avdec_h265 ! videoconvert ! autovideosink
```
