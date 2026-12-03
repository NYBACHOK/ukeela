use std::path::PathBuf;

pub mod input;
pub mod output;

/// Run `app_body` with the macOS main event loop kept alive.
///
/// GStreamer's macOS video sinks (`osxvideosink`, `glimagesink`) dispatch
/// their window handling to the main thread's run loop, and never open a
/// window while that loop is not running. Their runtime warning points at
/// `gst_macos_main()`, which runs the AppKit event loop on the main thread
/// for C applications; this does the same: `app_body` runs on a
/// background thread while `NSApplication` spins the event loop on the
/// main thread. Once the body finished, the process exits directly,
/// because the event loop keeps the main thread alive.
#[cfg(target_os = "macos")]
pub fn run_with_macos_video_display<F>(app_body: F) -> !
where
    F: FnOnce() -> Result<(), Box<dyn std::error::Error>> + Send + 'static,
{
    let Some(main_thread) = objc2::MainThreadMarker::new() else {
        eprintln!("fatal: the application must start on the main thread");
        std::process::exit(1);
    };

    let app = objc2_app_kit::NSApplication::sharedApplication(main_thread);

    std::thread::Builder::new()
        .name("ukeela-app".into())
        .spawn(move || {
            let status = match app_body() {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("Error: {error}");
                    1
                }
            };
            std::process::exit(status);
        })
        .unwrap_or_else(|error| {
            eprintln!("fatal: failed to spawn the application thread: {error}");
            std::process::exit(1);
        });

    app.run();
    std::process::exit(0);
}

#[derive(Debug, Clone)]
pub enum GstInputConfig {
    Camera { camera_device: String, fps: u32 },
    Libcamera { fps: u32, width: u32, height: u32 },
    File { path: PathBuf },
    Custom { pipeline: String },
}

#[derive(Debug, Clone)]
pub enum GstOutputConfig {
    FakeSink,
    Display {},
    File { fps: u32, path: PathBuf },
    Custom { pipeline: String },
}
