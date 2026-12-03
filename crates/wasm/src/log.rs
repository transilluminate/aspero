//! The engine's diagnostics events, as lines for the page: what `aspero
//! -v` prints (each request, retry and call), without its clock, which
//! the page adds.
//!
//! A small [`Subscriber`] of its own: it keeps INFO and WARN events from
//! aspero's targets, writes each as `name key=value …` (dropping the
//! events' version, `v`) and hands the line to a sink. In the browser the
//! sink is the page's callback ([`set_log`](crate::set_log)).

// Installed only in a browser (`start`); natively only its tests use it.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicU64, Ordering};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

/// Hands each event's line to `sink`.
pub(crate) struct Lines<F> {
    sink: F,
    next_span: AtomicU64,
}

impl<F: Fn(&str) + Send + Sync + 'static> Lines<F> {
    pub(crate) fn new(sink: F) -> Self {
        Lines {
            sink,
            next_span: AtomicU64::new(1),
        }
    }
}

/// An event's line: its message, then its other fields in order.
pub(crate) fn line(event: &Event<'_>) -> String {
    let mut fields = Fields::default();
    event.record(&mut fields);
    let mut line = fields.message;
    if *event.metadata().level() == Level::WARN {
        line.insert_str(0, "warning: ");
    }
    line.push_str(&fields.rest);
    line
}

#[derive(Default)]
struct Fields {
    message: String,
    rest: String,
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        match field.name() {
            "message" => {
                let _ = write!(self.message, "{value:?}");
            }
            // The events' version: the same on every line.
            "v" => {}
            name => {
                let _ = write!(self.rest, " {name}={value:?}");
            }
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_debug(field, &format_args!("{value}"));
    }
}

impl<F: Fn(&str) + Send + Sync + 'static> Subscriber for Lines<F> {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.is_event()
            && *metadata.level() <= Level::INFO
            && metadata.target().starts_with("aspero")
    }

    fn event(&self, event: &Event<'_>) {
        (self.sink)(&line(event));
    }

    // No spans are kept: each gets an id, and nothing else.
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_span.fetch_add(1, Ordering::Relaxed))
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    fn lines(emit: impl FnOnce()) -> Vec<String> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let subscriber = Lines::new(move |l: &str| sink.lock().unwrap().push(l.to_owned()));
        tracing::subscriber::with_default(subscriber, emit);
        std::mem::take(&mut *seen.lock().unwrap())
    }

    #[test]
    fn events_read_as_the_verbose_log_without_its_version() {
        let seen = lines(|| {
            tracing::info!(
                target: "aspero::net",
                v = 2, provider = %"europepmc", op = %"search", status = Option::<u16>::None,
                error = %"timeout", ms = 20002u64, attempt = 1u32, "request"
            );
            tracing::warn!(target: "aspero::engine", error = %"timeout", "retraction_check_failed");
            tracing::debug!(target: "aspero::net", url = %"https://x", "request_url");
            tracing::info!(target: "elsewhere", "not ours");
        });
        assert_eq!(
            seen,
            [
                "request provider=europepmc op=search error=timeout ms=20002 attempt=1",
                "warning: retraction_check_failed error=timeout",
            ]
        );
    }
}
