//! A one-shot answer that can be awaited (from gpui's executors) or waited
//! for with a timeout (from the service's own threads). Dropping the
//! receiving side before the answer arrives runs its cancel hook, which is
//! how a request still in flight sends `$/cancelRequest`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

struct State<T> {
    value: Option<T>,
    waker: Option<Waker>,
    /// The sender went away without answering.
    closed: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
}

/// The answering side.
pub struct Sender<T> {
    shared: Arc<Shared<T>>,
    sent: bool,
}

/// The waiting side: a future of `Some(answer)`, or `None` when the sender
/// went away without one.
pub struct Receiver<T> {
    shared: Arc<Shared<T>>,
    on_cancel: Option<Box<dyn FnOnce() + Send>>,
    done: bool,
}

pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared { state: Mutex::new(State { value: None, waker: None, closed: false }), ready: Condvar::new() });
    (Sender { shared: shared.clone(), sent: false }, Receiver { shared, on_cancel: None, done: false })
}

/// An answer that is already known.
pub fn ready<T>(value: T) -> Receiver<T> {
    let (sender, receiver) = channel();
    sender.send(value);
    receiver
}

impl<T> Sender<T> {
    pub fn send(mut self, value: T) {
        self.sent = true;
        let mut state = self.shared.state.lock().unwrap();
        state.value = Some(value);
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
        drop(state);
        self.shared.ready.notify_all();
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        if self.sent {
            return;
        }
        let mut state = self.shared.state.lock().unwrap();
        state.closed = true;
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
        drop(state);
        self.shared.ready.notify_all();
    }
}

impl<T> Receiver<T> {
    /// Runs `cancel` if this receiver is dropped before an answer arrives.
    pub fn on_cancel(mut self, cancel: impl FnOnce() + Send + 'static) -> Self {
        self.on_cancel = Some(Box::new(cancel));
        self
    }

    /// Blocks until the answer, the sender's end, or `timeout`.
    pub fn wait(mut self, timeout: Duration) -> Option<T> {
        let deadline = std::time::Instant::now() + timeout;
        let mut state = self.shared.state.lock().unwrap();
        loop {
            if let Some(value) = state.value.take() {
                self.done = true;
                return Some(value);
            }
            if state.closed {
                self.done = true;
                return None;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return None;
            }
            state = self.shared.ready.wait_timeout(state, deadline - now).unwrap().0;
        }
    }
}

impl<T> Future for Receiver<T> {
    type Output = Option<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let mut state = self.shared.state.lock().unwrap();
        if let Some(value) = state.value.take() {
            drop(state);
            self.done = true;
            return Poll::Ready(Some(value));
        }
        if state.closed {
            drop(state);
            self.done = true;
            return Poll::Ready(None);
        }
        state.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl<T> Unpin for Receiver<T> {}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        if !self.done
            && let Some(cancel) = self.on_cancel.take()
        {
            cancel();
        }
    }
}
