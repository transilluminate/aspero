//! Retrying one provider operation under its [`ResiliencePolicy`].

use std::future::Future;

use crate::rt::{self, Instant};
use aspero_core::{Error, ResiliencePolicy};

/// Returns a random number from 0 to 1 that scales each backoff sleep: 0
/// means retry immediately, 1 means sleep the full ceiling. Swappable so
/// tests can fix it and get exact timings.
pub type Jitter = fn() -> f64;

/// Runs `op` until it succeeds, fails with a non-retryable error, exhausts
/// `max_retries`, or would overrun `deadline`.
///
/// Sleeps use full-jitter backoff, stretched to a server's `Retry-After` when
/// that is longer. The whole call, sleeps included, is bounded by the
/// deadline; an attempt still running at the deadline is abandoned with
/// [`Error::Timeout`].
pub async fn with_retries<T, F, Fut>(
    policy: &ResiliencePolicy,
    jitter: Jitter,
    mut op: F,
) -> Result<T, Error>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Error>>,
{
    // `None`: a deadline too far off to represent, so no deadline.
    let deadline = Instant::now().checked_add(policy.deadline);
    let mut retry = 0;
    loop {
        let error = match deadline {
            Some(deadline) => {
                // Boxed, so an attempt the deadline cuts off is dropped
                // here, its requests saying why.
                let mut attempt = Box::pin(op());
                match rt::timeout_at(deadline, &mut attempt).await {
                    Ok(Ok(value)) => return Ok(value),
                    Ok(Err(e)) => e,
                    Err(_elapsed) => {
                        crate::observe::drop_for(crate::observe::Why::Deadline, attempt);
                        return Err(Error::Timeout);
                    }
                }
            }
            None => match op().await {
                Ok(value) => return Ok(value),
                Err(e) => e,
            },
        };
        if !error.is_retryable() || retry >= policy.max_retries {
            return Err(error);
        }
        let mut delay = policy.backoff(retry, jitter());
        if let Error::RateLimited {
            retry_after: Some(after),
        } = &error
        {
            delay = delay.max(*after);
        }
        // A wake time that overflows is past any deadline.
        let wake = Instant::now().checked_add(delay);
        if wake.is_none_or(|w| deadline.is_some_and(|d| w >= d)) {
            return Err(error);
        }
        let (provider, op) = crate::observe::retrying().unzip();
        tracing::info!(
            target: "aspero::net",
            v = crate::EVENTS_VERSION, provider = provider.as_ref().map(tracing::field::display),
            op = op.map(tracing::field::display), attempt = retry + 1,
            status = http_status(&error), error = %crate::transport::failure(&error),
            delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
            call = crate::observe::call_id(), "retry"
        );
        tracing::debug!(target: "aspero::net", error = %error, "retry_error");
        crate::progress::waiting(Some(delay));
        rt::sleep(delay).await;
        retry += 1;
    }
}

/// A failure's HTTP code, where it came with one: a `retry`'s `status`.
fn http_status(error: &Error) -> Option<u16> {
    match error {
        Error::Server { status, .. } => Some(*status),
        _ => None,
    }
}

/// Jitter from a thread-local fast RNG.
pub fn random_jitter() -> f64 {
    fastrand::f64()
}

/// Always the full ceiling; for tests.
#[cfg(test)]
pub fn full_jitter() -> f64 {
    1.0
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use super::*;

    fn policy() -> ResiliencePolicy {
        let mut p = ResiliencePolicy::default();
        p.max_retries = 3;
        p.backoff_base = Duration::from_millis(100);
        p.backoff_cap = Duration::from_secs(10);
        p.deadline = Duration::from_secs(60);
        p
    }

    /// An operation failing with `errors` in turn, then succeeding.
    fn scripted(
        errors: Vec<Error>,
    ) -> (
        impl FnMut() -> std::future::Ready<Result<u32, Error>>,
        std::sync::Arc<AtomicU32>,
    ) {
        let calls = std::sync::Arc::new(AtomicU32::new(0));
        let counter = calls.clone();
        let op = move || {
            let n = counter.fetch_add(1, Ordering::SeqCst);
            std::future::ready(match errors.get(n as usize) {
                Some(e) => Err(e.clone()),
                None => Ok(n),
            })
        };
        (op, calls)
    }

    fn server_error() -> Error {
        Error::Server {
            status: 503,
            message: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn retries_transient_errors_with_doubling_backoff() {
        let (op, calls) = scripted(vec![server_error(), Error::Timeout]);
        let start = Instant::now();
        assert_eq!(with_retries(&policy(), full_jitter, op).await.unwrap(), 2);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(start.elapsed(), Duration::from_millis(100 + 200));
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_stretches_the_backoff() {
        let limited = Error::RateLimited {
            retry_after: Some(Duration::from_secs(2)),
        };
        let (op, _) = scripted(vec![limited]);
        let start = Instant::now();
        with_retries(&policy(), full_jitter, op).await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_secs(2));
    }

    #[tokio::test(start_paused = true)]
    async fn non_retryable_errors_return_at_once() {
        let (op, calls) = scripted(vec![Error::QuotaExhausted { resets_at: None }]);
        let err = with_retries(&policy(), full_jitter, op).await.unwrap_err();
        assert!(matches!(err, Error::QuotaExhausted { .. }));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_after_max_retries_with_the_last_error() {
        let (op, calls) = scripted(vec![server_error(); 10]);
        let err = with_retries(&policy(), full_jitter, op).await.unwrap_err();
        assert!(matches!(err, Error::Server { status: 503, .. }));
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn stops_before_a_sleep_would_pass_the_deadline() {
        let mut p = policy();
        p.deadline = Duration::from_millis(250);
        let (op, calls) = scripted(vec![server_error(); 10]);
        let start = Instant::now();
        with_retries(&p, full_jitter, op).await.unwrap_err();
        // Sleeps 100ms; the next 200ms sleep would end at 300ms > 250ms.
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(start.elapsed(), Duration::from_millis(100));
    }

    #[tokio::test(start_paused = true)]
    async fn a_huge_retry_after_gives_up_without_panicking() {
        let limited = Error::RateLimited {
            retry_after: Some(Duration::from_secs(u64::MAX)),
        };
        let (op, calls) = scripted(vec![limited]);
        let err = with_retries(&policy(), full_jitter, op).await.unwrap_err();
        assert!(matches!(err, Error::RateLimited { .. }));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_huge_deadline_means_none() {
        let mut p = policy();
        p.deadline = Duration::MAX;
        let (op, calls) = scripted(vec![server_error()]);
        assert_eq!(with_retries(&p, full_jitter, op).await.unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_hung_attempt_times_out_at_the_deadline() {
        let mut p = policy();
        p.deadline = Duration::from_secs(1);
        let err = with_retries(&p, full_jitter, || {
            std::future::pending::<Result<(), Error>>()
        })
        .await
        .unwrap_err();
        assert!(matches!(err, Error::Timeout));
    }
}
