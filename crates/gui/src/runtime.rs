//! Bridge between GPUI's executor and the tokio runtime the network stack needs.

use std::future::Future;
use std::sync::{Arc, LazyLock};

use gpui::{App, Global};
use lyricbridge_core::Engine;

static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .thread_name("lyricbridge-io")
        .enable_all()
        .build()
        .expect("tokio runtime")
});

/// Runs `fut` on the tokio runtime; the returned future can be awaited from GPUI tasks.
pub fn io<T: Send + 'static>(
    fut: impl Future<Output = T> + Send + 'static,
) -> impl Future<Output = T> {
    let handle = RUNTIME.spawn(fut);
    async move {
        match handle.await {
            Ok(v) => v,
            Err(e) => std::panic::resume_unwind(e.into_panic()),
        }
    }
}

/// The engine, shared by every view.
pub struct EngineGlobal(pub Arc<Engine>);

impl Global for EngineGlobal {}

pub fn engine(cx: &App) -> Arc<Engine> {
    cx.global::<EngineGlobal>().0.clone()
}
