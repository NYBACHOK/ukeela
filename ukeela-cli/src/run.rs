use std::time::Duration;

use ukeela_pipeline::FramePipeline;
use ukeela_processing_chain::{
    ProcessingChain, multi::MultiProcessingChain, single::SingleProcessingChain,
};
use ukeela_source_gstreamer::{
    GstInputConfig, GstOutputConfig, input::GstInputReader, output::GstOutputWriter,
};

use crate::{
    args::{ProcessingFlags, ProcessingType},
    middleware::build_processing_chain,
};

/// Exit code reported when the user force-closes the app with a second
/// Ctrl+C, matching the conventional `128 + SIGINT` shell status.
const FORCED_SHUTDOWN_EXIT_CODE: i32 = 130;
const TELEMETRY_INTERVAL: Duration = Duration::from_secs(10);

pub async fn run(
    show_fps: bool,
    input_cfg: GstInputConfig,
    output_cfg: GstOutputConfig,
    flags: ProcessingFlags,
    processing_type: ProcessingType,
) -> Result<(), Box<dyn std::error::Error>> {
    gstreamer::init()?;

    let middlewares = build_processing_chain(flags)?;
    let (pipeline, input_handle, output_handle) = match processing_type {
        ProcessingType::Single => {
            let mut chain = MultiProcessingChain::new();
            for middleware in middlewares {
                chain.add_middleware(middleware);
            }
            FramePipeline::from_chain(chain, TELEMETRY_INTERVAL)
        }
        ProcessingType::Multi => {
            let mut chain = SingleProcessingChain::new();
            for middleware in middlewares {
                chain.add_middleware(middleware);
            }
            FramePipeline::from_chain(chain, TELEMETRY_INTERVAL)
        }
    };

    let output_writer = GstOutputWriter::try_new(output_cfg, pipeline.clone(), show_fps)?;
    let input_reader = GstInputReader::try_new(input_cfg, pipeline.clone())?;

    output_writer.start_output_thread(output_handle);
    input_reader.start_input_thread(input_handle);

    let mut close_signal = pipeline.subscribe();
    tokio::select! {
        _ctrl_c_result = tokio::signal::ctrl_c() => {
            tracing::warn!("Ctrl+C received, initiating graceful shutdown...");
            pipeline.shutdown();
        }
        _signal = close_signal.recv() => {}
    }
    drop(close_signal);

    tracing::info!("Waiting for resource cleanup...");

    let _force_shutdown = tokio::spawn(async {
        match tokio::signal::ctrl_c().await {
            Ok(()) => {
                tracing::warn!("Ctrl+C received while shutting down, forcing process exit");
                std::process::exit(FORCED_SHUTDOWN_EXIT_CODE);
            }
            Err(error) => tracing::error!(%error, "Failed to listen for force-shutdown signal"),
        }
    });
    pipeline.closed().await;

    Ok(())
}
