use std::future::Future;
use std::pin::Pin;
use std::task::Poll;

pub async fn all_succeed<F, E>(futures: Vec<F>) -> Result<(), E>
where
    F: Future<Output = Result<(), E>>,
{
    let mut pending: Vec<Option<Pin<Box<F>>>> =
        futures.into_iter().map(|future| Some(Box::pin(future))).collect();
    let mut failure = None;
    std::future::poll_fn(|context| {
        for slot in &mut pending {
            if let Some(future) = slot
                && let Poll::Ready(result) = future.as_mut().poll(context)
            {
                *slot = None;
                if let Err(error) = result {
                    failure.get_or_insert(error);
                }
            }
        }
        if pending.iter().all(Option::is_none) { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
    failure.map_or(Ok(()), Err)
}

pub async fn both<A, B>(first: impl Future<Output = A>, second: impl Future<Output = B>) -> (A, B) {
    let mut first = Box::pin(first);
    let mut second = Box::pin(second);
    let (mut left, mut right) = (None, None);
    std::future::poll_fn(|context| {
        if left.is_none()
            && let Poll::Ready(value) = first.as_mut().poll(context)
        {
            left = Some(value);
        }
        if right.is_none()
            && let Poll::Ready(value) = second.as_mut().poll(context)
        {
            right = Some(value);
        }
        if left.is_some() && right.is_some() { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
    match (left, right) {
        (Some(left), Some(right)) => (left, right),
        _ => unreachable!("both futures finished"),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::task::{Executor, oneshot};

    type Boxed = Pin<Box<dyn Future<Output = Result<(), u32>>>>;

    #[test]
    fn waits_for_every_future_even_after_one_failed_and_reports_the_first_failure() {
        let executor = Executor::default();
        let (release, held) = oneshot::<()>();
        let finished = Rc::new(Cell::new(false));
        let outcome = Rc::new(Cell::new(None));
        let seen = Rc::clone(&finished);
        let result = Rc::clone(&outcome);
        executor.spawn(async move {
            let slow = async move {
                held.await;
                seen.set(true);
                Ok(())
            };
            let failing = async { Err::<(), u32>(7) };
            let joined: Vec<Boxed> = vec![Box::pin(slow), Box::pin(failing)];
            result.set(Some(all_succeed(joined).await));
        });
        executor.run();
        assert_eq!(outcome.take(), None);
        release.send(());
        executor.run();
        assert!(finished.get());
        assert_eq!(outcome.take(), Some(Err(7)));
    }

    #[test]
    fn nothing_to_wait_for_is_success() {
        let executor = Executor::default();
        let done = Rc::new(Cell::new(false));
        let flag = Rc::clone(&done);
        executor.spawn(async move {
            let none: Vec<std::future::Ready<Result<(), u32>>> = Vec::new();
            flag.set(all_succeed(none).await.is_ok());
        });
        executor.run();
        assert!(done.get());
    }
}
