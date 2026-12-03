//! The engine's clock, timers and tasks, one seam for every target.
//!
//! Natively these are tokio's ([`tokio::time`], and its runtime for
//! [`runtime`]), so paused-clock tests drive them as before. In a browser
//! (`wasm32`) there is no tokio timer or runtime and `std`'s clock panics:
//! [`Instant`] is the page's monotonic clock (`performance.now()`, through
//! `web-time`), sleeps are `setTimeout`, and a call that would run as a
//! task of its own runs in place ([`runtime`] is `None`).
//!
//! The browser's futures (timers, `fetch`) aren't `Send`, while the
//! engine's are: a browser one runs as a local task of the page
//! ([`spawn_local`]), and what's awaited here is a channel it answers on.

#[cfg(target_arch = "wasm32")]
pub(crate) use browser::*;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::*;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    pub use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};

    /// The tokio runtime this runs on, to spawn a task that outlives its
    /// caller (`detach`); `None` outside one.
    pub fn runtime() -> Option<tokio::runtime::Handle> {
        tokio::runtime::Handle::try_current().ok()
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::future::Future;
    use std::time::Duration;

    use futures::channel::oneshot;
    use futures::future::{Either, select};

    pub use web_time::Instant;

    /// A timer ran out before the future it bounds finished.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Elapsed;

    /// Never in a browser: a call runs in place, and the page's own task
    /// keeps it going.
    pub fn runtime() -> Option<NoRuntime> {
        None
    }

    /// The runtime a browser hasn't: never made.
    pub struct NoRuntime(std::convert::Infallible);

    impl NoRuntime {
        pub fn spawn<F>(&self, _task: F) -> tokio::task::JoinHandle<F::Output>
        where
            F: Future + Send + 'static,
            F::Output: Send + 'static,
        {
            match self.0 {}
        }
    }

    /// Runs `fut` as a task of the page, `Send` or not.
    pub fn spawn_local<F: Future<Output = ()> + 'static>(fut: F) {
        wasm_bindgen_futures::spawn_local(fut);
    }

    /// The longest `setTimeout` delay: longer ones fire at once.
    const MAX_DELAY_MS: u128 = i32::MAX as u128;

    /// A page timer, cleared if the sleep is dropped first (a deadline
    /// not reached): one left set would keep Node's event loop alive.
    pub async fn sleep(duration: Duration) {
        // Rounded up, so a sleep is never shorter than asked.
        let ms = duration.as_micros().div_ceil(1000).min(MAX_DELAY_MS);
        let ms = u32::try_from(ms).unwrap_or(u32::MAX);
        let (done, waited) = oneshot::channel::<()>();
        let (_cancel, cancelled) = oneshot::channel::<()>();
        spawn_local(async move {
            let timer = gloo_timers::future::TimeoutFuture::new(ms);
            // Dropped, the timer is cleared.
            if let Either::Left(_) = select(timer, cancelled).await {
                let _ = done.send(());
            }
        });
        // `_cancel` is dropped with this future, cancelling the timer if
        // it's still set.
        let _ = waited.await;
    }

    pub async fn sleep_until(deadline: Instant) {
        sleep(deadline.saturating_duration_since(Instant::now())).await;
    }

    pub async fn timeout<F: Future>(duration: Duration, fut: F) -> Result<F::Output, Elapsed> {
        let fut = std::pin::pin!(fut);
        let timer = std::pin::pin!(sleep(duration));
        match select(fut, timer).await {
            Either::Left((output, _)) => Ok(output),
            Either::Right(((), _)) => Err(Elapsed),
        }
    }

    pub async fn timeout_at<F: Future>(deadline: Instant, fut: F) -> Result<F::Output, Elapsed> {
        timeout(deadline.saturating_duration_since(Instant::now()), fut).await
    }
}
