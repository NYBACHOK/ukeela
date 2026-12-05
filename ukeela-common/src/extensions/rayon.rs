use std::future::Future;

use tokio::sync::oneshot;

/// Runs a CPU-bound task on the global rayon thread pool.
pub fn spawn_blocking<T, F>(task: F) -> impl Future<Output = anyhow::Result<T>> + Send
where
    F: FnOnce() -> anyhow::Result<T> + Send + 'static,
    T: Send + 'static,
{
    let (sender, receiver) = oneshot::channel();

    rayon::spawn(move || {
        // A send error means the receiving side is gone (e.g. the pipeline
        // shut down); the task finishes and the result is simply dropped.
        let _ = sender.send(task());
    });

    async move {
        receiver
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!("rayon task exited without a result")))
    }
}
