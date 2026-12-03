use std::path::PathBuf;

use clap::Parser;
use ukeela_cli::{CliInputConfig, ProcessingFlags, ProcessingType, run};

#[derive(clap::Parser, Clone)]
pub struct Args {
    #[command(subcommand)]
    pub input: CliInputConfig,

    #[arg(long, global = true, default_value_t = ProcessingType::Single, required = false)]
    processing_type: ProcessingType,

    /// Display output FPS as a `GStreamer` video overlay.
    #[arg(long, global = true, default_value_t = false)]
    pub show_fps: bool,

    #[arg(long, global = true, required = false, default_value_t = default_log_level())]
    pub log_level: tracing::Level,
    /// Directory where all logs will be placed
    #[arg(long, required = false, default_value_os_t = dirs::home_dir().unwrap_or_default().join("logs") )]
    pub log_output_dir: PathBuf,

    /// Format logs as JSON
    #[arg(long, default_value_t = false)]
    pub json: bool,

    #[command(flatten)]
    pub chain_flags: ProcessingFlags,
}

fn default_log_level() -> tracing::Level {
    if cfg!(debug_assertions) {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    }
}

#[cfg(target_os = "macos")]
fn main() -> ! {
    // GStreamer's video sinks need the AppKit event loop running on the
    // main thread to open their window, so the application itself moves to
    // a background thread (what `gst_macos_main()` does for C apps).
    ukeela_source_gstreamer::run_with_macos_video_display(app_main)
}

#[cfg(not(target_os = "macos"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    app_main()
}

fn app_main() -> Result<(), Box<dyn std::error::Error>> {
    let Args {
        input,
        chain_flags,
        show_fps,
        log_level,
        log_output_dir,
        json,
        processing_type,
        ..
    } = Args::parse();

    let _guard = setup_logger(log_level, log_output_dir, "ukeela", json);

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    let output = input.output().into();
    let input = input.into();
    runtime.block_on(run(show_fps, input, output, chain_flags, processing_type))?;

    Ok(())
}

pub fn setup_logger(
    log_level: tracing::Level,
    log_output_dir: PathBuf,
    name: &str,
    json: bool,
) -> tracing_appender::non_blocking::WorkerGuard {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    // Set up daily rolling file appender (creates logs/app.log.YYYY-MM-DD)
    let file_appender = tracing_appender::rolling::hourly(log_output_dir, name);
    let (non_blocking_appender, guard) = tracing_appender::non_blocking(file_appender);

    let filter = tracing_subscriber::EnvFilter::builder()
        .with_default_directive(log_level.into())
        .from_env()
        .expect("default level is set")
        .add_directive("reqwest=warn".parse().unwrap())
        .add_directive("wgpu_core=warn".parse().unwrap())
        .add_directive("wgpu=warn".parse().unwrap())
        .add_directive("hyper_util=warn".parse().unwrap());

    let is_show_file = true; // cfg!(debug_assertions);
    if json {
        let file_layer = tracing_subscriber::fmt::layer()
            .json()
            .with_ansi(false)
            .with_writer(non_blocking_appender);
        let fmt_layer = tracing_subscriber::fmt::layer()
            .json()
            .with_ansi(false)
            .with_file(is_show_file)
            .with_line_number(is_show_file)
            .with_target(false);
        tracing_subscriber::registry()
            .with(fmt_layer)
            .with(filter)
            .with(file_layer)
            .init();
    } else {
        let file_layer = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(non_blocking_appender);
        let fmt_layer = tracing_subscriber::fmt::layer()
            .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
            .with_file(is_show_file)
            .with_line_number(is_show_file)
            .with_target(false);
        tracing_subscriber::registry()
            .with(fmt_layer)
            .with(filter)
            .with(file_layer)
            .init();
    }

    guard
}
