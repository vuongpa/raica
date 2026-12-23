use std::{future::Future, sync::LazyLock};

use raica_domain::{Error, Refusal, Result};
use tokio::runtime::{Builder, Runtime};

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    Builder::new_multi_thread()
        .worker_threads(4)
        .thread_name("raica-db")
        .enable_all()
        .build()
        .expect("database runtime")
});

pub(crate) fn runtime() -> &'static Runtime {
    &RUNTIME
}

pub(crate) async fn on_runtime<T: Send + 'static>(
    task: impl Future<Output = Result<T>> + Send + 'static,
) -> Result<T> {
    runtime()
        .spawn(task)
        .await
        .unwrap_or_else(|error| Err(Error::Refused(Refusal::Driver(error.to_string()))))
}
