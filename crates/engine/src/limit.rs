//! A limit set on work already under way: at it, what's still out is given
//! up on, and what has arrived is kept.

use futures::future::{Either, select};
use tokio::sync::watch;

use crate::observe::{self, Why};

/// Whether work may still wait ([`Limit::within`]).
#[derive(Clone, Default)]
pub(crate) struct Limit(Option<watch::Receiver<bool>>);

/// Ends the wait of everything under its [`Limit`].
pub(crate) struct End(watch::Sender<bool>);

impl Limit {
    /// A limit, and what ends it. Never ended, it isn't one.
    pub(crate) fn new() -> (End, Limit) {
        let (end, over) = watch::channel(false);
        (End(end), Limit(Some(over)))
    }

    /// Whether it has come: nothing more is begun.
    pub(crate) fn is_over(&self) -> bool {
        self.0.as_ref().is_some_and(|over| *over.borrow())
    }

    /// `work`'s answer, or `None` when the limit comes first: it's then
    /// dropped, as past its deadline, or not begun.
    pub(crate) async fn within<F: Future>(&self, work: F) -> Option<F::Output> {
        let work = Box::pin(work);
        let Some(over) = &self.0 else {
            return Some(work.await);
        };
        if self.is_over() {
            return None;
        }
        let mut over = over.clone();
        let ended = Box::pin(async move {
            let closed = over.wait_for(|over| *over).await.is_err();
            if closed {
                std::future::pending::<()>().await;
            }
        });
        match select(work, ended).await {
            Either::Left((answer, _)) => Some(answer),
            Either::Right(((), work)) => {
                observe::drop_for(Why::Deadline, work);
                None
            }
        }
    }
}

impl End {
    pub(crate) fn now(&self) {
        self.0.send_replace(true);
    }
}
