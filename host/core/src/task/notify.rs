use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

#[derive(Debug)]
struct State<T> {
    value: Option<T>,
    wakers: Vec<Waker>,
}

#[derive(Debug)]
pub struct Notify<T>(Rc<RefCell<State<T>>>);

#[derive(Debug)]
pub struct Waiting<T>(Rc<RefCell<State<T>>>);

impl<T> Clone for Notify<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Default for Notify<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Notify<T> {
    #[must_use]
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(State { value: None, wakers: Vec::new() })))
    }

    pub fn settle(&self, value: T) {
        let wakers = {
            let mut state = self.0.borrow_mut();
            if state.value.is_some() {
                return;
            }
            state.value = Some(value);
            std::mem::take(&mut state.wakers)
        };
        for waker in wakers {
            waker.wake();
        }
    }

    #[must_use]
    pub fn wait(&self) -> Waiting<T> {
        Waiting(Rc::clone(&self.0))
    }
}

impl<T: Clone> Future for Waiting<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let mut state = self.0.borrow_mut();
        if let Some(value) = &state.value {
            return Poll::Ready(value.clone());
        }
        state.wakers.push(context.waker().clone());
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;

    use super::*;

    #[derive(Default)]
    struct Counting(AtomicUsize);

    impl Wake for Counting {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn wakes_every_waiter_once_when_settled_and_keeps_the_first_value() {
        let notify = Notify::new();
        let counting = Arc::new(Counting::default());
        let waker = Waker::from(Arc::clone(&counting));
        let mut context = Context::from_waker(&waker);
        let mut first = notify.wait();
        let mut second = notify.wait();
        assert_eq!(Pin::new(&mut first).poll(&mut context), Poll::Pending);
        assert_eq!(Pin::new(&mut second).poll(&mut context), Poll::Pending);
        notify.settle("a");
        notify.settle("b");
        assert_eq!(counting.0.load(Ordering::SeqCst), 2);
        assert_eq!(Pin::new(&mut first).poll(&mut context), Poll::Ready("a"));
        assert_eq!(Pin::new(&mut second).poll(&mut context), Poll::Ready("a"));
    }
}
