use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

#[derive(Debug)]
struct Queue<T> {
    items: VecDeque<T>,
    waker: Option<Waker>,
}

#[derive(Debug)]
pub struct Feed<T>(Rc<RefCell<Queue<T>>>);

#[derive(Debug)]
pub struct Stream<T>(Rc<RefCell<Queue<T>>>);

#[derive(Debug)]
pub struct Next<'a, T>(&'a Stream<T>);

#[must_use]
pub fn stream<T>() -> (Feed<T>, Stream<T>) {
    let queue = Rc::new(RefCell::new(Queue { items: VecDeque::new(), waker: None }));
    (Feed(Rc::clone(&queue)), Stream(queue))
}

impl<T> Feed<T> {
    pub fn push(&self, item: T) {
        let waker = {
            let mut queue = self.0.borrow_mut();
            queue.items.push_back(item);
            queue.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Clone for Feed<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Stream<T> {
    #[must_use]
    pub const fn next(&self) -> Next<'_, T> {
        Next(self)
    }
}

impl<T> Future for Next<'_, T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let mut queue = self.0.0.borrow_mut();
        if let Some(item) = queue.items.pop_front() {
            return Poll::Ready(item);
        }
        queue.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll_once<T>(next: &mut Next<'_, T>) -> Poll<T> {
        Pin::new(next).poll(&mut Context::from_waker(Waker::noop()))
    }

    #[test]
    fn yields_the_items_in_the_order_they_were_pushed() {
        let (feed, stream) = stream();
        assert_eq!(poll_once(&mut stream.next()), Poll::Pending);
        feed.push(1);
        feed.push(2);
        assert_eq!(poll_once(&mut stream.next()), Poll::Ready(1));
        assert_eq!(poll_once(&mut stream.next()), Poll::Ready(2));
        assert_eq!(poll_once(&mut stream.next()), Poll::Pending);
    }
}
