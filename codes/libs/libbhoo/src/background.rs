//! Work on another thread that reports to the window.
//!
//! The view stays immediate: it keeps a [`Background`], takes what has arrived in each frame, and
//! draws. The window sleeps until something arrives.
use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Asks for a frame from any thread. Without a window that listens it does nothing.
#[derive(Clone, Default)]
pub struct Waker(Option<Arc<Wake>>);

struct Wake {
    wake: Box<dyn Fn() + Send + Sync>,
    /// Asked, and the frame has not begun. Asking again would only wake the processor.
    asked: AtomicBool,
}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Waker").field(&self.0.is_some()).finish()
    }
}

impl Waker {
    /// For a host: `wake` runs on the thread that asks, and has to lead to a frame.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(Wake {
            wake: Box::new(wake),
            asked: AtomicBool::new(false),
        })))
    }

    pub fn wake(&self) {
        if let Some(wake) = &self.0
            && !wake.asked.swap(true, Ordering::AcqRel)
        {
            (wake.wake)();
        }
    }

    /// The frame begins. What arrives from now on needs another one.
    pub(crate) fn answer(&self) {
        if let Some(wake) = &self.0 {
            wake.asked.store(false, Ordering::Release);
        }
    }
}

struct Shared<M> {
    state: Mutex<State<M>>,
    arrived: Condvar,
    cancelled: AtomicBool,
}

struct State<M> {
    messages: VecDeque<M>,
    /// The newest message is an `update`, and the next one takes its place.
    updating: bool,
    finished: bool,
}

impl<M> Shared<M> {
    fn state(&self) -> MutexGuard<'_, State<M>> {
        // Nothing that can panic runs while it is held.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Work that goes on beside the window. Keep it to receive its messages. Dropping it tells the
/// work to stop, and nothing it still sends arrives anywhere.
pub struct Background<M>(Arc<Shared<M>>);

/// The sending end, for the work. The work has finished when this is dropped.
pub struct Reporter<M> {
    shared: Arc<Shared<M>>,
    waker: Waker,
}

impl<M> Background<M> {
    /// Both ends, for work that runs on a thread of its own choosing.
    pub fn pair(waker: Waker) -> (Self, Reporter<M>) {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                messages: VecDeque::new(),
                updating: false,
                finished: false,
            }),
            arrived: Condvar::new(),
            cancelled: AtomicBool::new(false),
        });
        let reporter = Reporter {
            shared: Arc::clone(&shared),
            waker,
        };
        (Self(shared), reporter)
    }

    /// Run `work` on a new thread. Work that panics, or that no thread could be started for,
    /// finishes with what it has sent so far.
    pub fn start(waker: Waker, work: impl FnOnce(&Reporter<M>) + Send + 'static) -> Self
    where
        M: Send + 'static,
    {
        let (background, reporter) = Self::pair(waker);
        // When there can be no thread, this drops the reporter, which finishes the work.
        let _ = std::thread::Builder::new()
            .name("bhoo-background".into())
            .spawn(move || work(&reporter));
        background
    }

    /// The oldest message that has not been taken yet.
    pub fn take(&self) -> Option<M> {
        let mut state = self.0.state();
        let message = state.messages.pop_front();
        if state.messages.is_empty() {
            state.updating = false;
        }
        message
    }

    /// The work has finished, and all its messages were taken.
    pub fn is_done(&self) -> bool {
        let state = self.0.state();
        state.finished && state.messages.is_empty()
    }

    /// Wait until there is a message, the work has finished, or the time is over.
    #[cfg_attr(not(feature = "desktop"), allow(dead_code))]
    pub(crate) fn wait(&self, until: Instant) {
        let mut state = self.0.state();
        while state.messages.is_empty() && !state.finished {
            let left = until.saturating_duration_since(Instant::now());
            if left == Duration::ZERO {
                return;
            }
            state = self
                .0
                .arrived
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl<M> Drop for Background<M> {
    fn drop(&mut self) {
        self.0.cancelled.store(true, Ordering::Release);
        let unread = std::mem::take(&mut self.0.state().messages);
        drop(unread);
    }
}

impl<M> Reporter<M> {
    /// Nobody listens any more. Long work should look now and then, and stop.
    pub fn is_cancelled(&self) -> bool {
        self.shared.cancelled.load(Ordering::Acquire)
    }

    /// A message that has to arrive, such as a result.
    pub fn send(&self, message: M) {
        self.put(message, false);
    }

    /// A message that only matters until the next one, such as progress. It takes the place of
    /// an update the window has not taken yet, so they never pile up.
    pub fn update(&self, message: M) {
        self.put(message, true);
    }

    fn put(&self, message: M, update: bool) {
        if self.is_cancelled() {
            return;
        }
        let mut state = self.shared.state();
        let replaced = if update && state.updating {
            state.messages.pop_back()
        } else {
            None
        };
        state.updating = update;
        state.messages.push_back(message);
        drop(state);
        self.shared.arrived.notify_all();
        // For one that nobody has taken yet, the window was woken already.
        if replaced.is_none() {
            self.waker.wake();
        }
    }
}

impl<M> Drop for Reporter<M> {
    fn drop(&mut self) {
        self.shared.state().finished = true;
        self.shared.arrived.notify_all();
        if !self.is_cancelled() {
            self.waker.wake();
        }
    }
}

#[cfg(test)]
#[path = "background.spec.rs"]
mod tests;
