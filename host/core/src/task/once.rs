use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

#[derive(Debug)]
struct Slot<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

#[derive(Debug)]
pub struct Sender<T>(Rc<RefCell<Slot<T>>>);

#[derive(Debug)]
pub struct Completion<T>(Rc<RefCell<Slot<T>>>);

#[must_use]
pub fn oneshot<T>() -> (Sender<T>, Completion<T>) {
    let slot = Rc::new(RefCell::new(Slot { value: None, waker: None }));
    (Sender(Rc::clone(&slot)), Completion(slot))
}

#[cfg(test)]
#[must_use]
pub fn ready<T>(value: T) -> Completion<T> {
    let (sender, completion) = oneshot();
    sender.send(value);
    completion
}

impl<T> Sender<T> {
    pub fn send(self, value: T) {
        let waker = {
            let mut slot = self.0.borrow_mut();
            slot.value = Some(value);
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Future for Completion<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let mut slot = self.0.borrow_mut();
        if let Some(value) = slot.value.take() {
            return Poll::Ready(value);
        }
        slot.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll_once<T>(completion: &mut Completion<T>) -> Poll<T> {
        Pin::new(completion).poll(&mut Context::from_waker(Waker::noop()))
    }

    #[test]
    fn stays_pending_until_the_sender_sends_and_then_yields_the_value_once() {
        let (sender, mut completion) = oneshot();
        assert_eq!(poll_once(&mut completion), Poll::Pending);
        sender.send(7);
        assert_eq!(poll_once(&mut completion), Poll::Ready(7));
        assert_eq!(poll_once(&mut completion), Poll::Pending);
    }

    #[test]
    fn a_ready_completion_yields_at_the_first_poll() {
        assert_eq!(poll_once(&mut ready("done")), Poll::Ready("done"));
    }
}
