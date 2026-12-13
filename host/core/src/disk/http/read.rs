use std::cell::Cell;
use std::rc::Rc;

use super::fetch::Run;
use super::ranges::{Ahead, Availability, ahead_start, ahead_stop, plan_read};
use super::{CHUNK_BYTES, Chunk, HttpBase, HttpError, Inner};
use crate::disk::segment::{Segment, total_length};
use crate::task::Notify;

impl Inner {
    fn availability(&self, chunk: u64) -> Availability {
        let cache = self.cache.borrow();
        if cache.chunks.contains_key(&chunk) {
            Availability::Stored
        } else if cache.pending.contains_key(&chunk) {
            Availability::Pending
        } else {
            Availability::Missing
        }
    }

    fn all_stored(&self, first: u64, last: u64) -> bool {
        let cache = self.cache.borrow();
        (first..=last).all(|chunk| cache.chunks.contains_key(&chunk))
    }

    fn register(&self, first: u64, end: u64, ahead: bool) -> Run {
        let mut cache = self.cache.borrow_mut();
        let notifies = (first..end)
            .map(|chunk| {
                let notify = Notify::new();
                cache.pending.insert(chunk, notify.clone());
                notify
            })
            .collect();
        Run { first, end, ahead, notifies, settled: Cell::new(0) }
    }

    fn pending_in(&self, first: u64, last: u64) -> Vec<Notify<Result<(), HttpError>>> {
        let cache = self.cache.borrow();
        (first..=last).filter_map(|chunk| cache.pending.get(&chunk).cloned()).collect()
    }

    fn each_span(&self, offset: u64, length: usize, mut visit: impl FnMut(&Chunk, usize, usize, usize)) {
        let cache = self.cache.borrow();
        let chunk_bytes = usize::try_from(CHUNK_BYTES).unwrap_or(usize::MAX);
        let mut done = 0;
        while done < length {
            let at = offset + done as u64;
            let chunk = at / CHUNK_BYTES;
            let within = usize::try_from(at - chunk * CHUNK_BYTES).unwrap_or_default();
            let span = (chunk_bytes - within).min(length - done);
            if let Some(stored) = cache.chunks.get(&chunk) {
                visit(stored, within, span, done);
            }
            done += span;
        }
    }

    fn copy_out(&self, offset: u64, segments: &[Segment]) {
        let mut position = offset;
        for segment in segments {
            self.each_span(position, segment.length, |stored, within, span, done| {
                self.env.transport.copy_to_guest(
                    stored.buffer,
                    stored.offset + within,
                    segment.address + done as u64,
                    span,
                );
            });
            position += segment.length as u64;
        }
    }

    fn copy_into(&self, offset: u64, target: &mut [u8]) {
        let length = target.len();
        self.each_span(offset, length, |stored, within, span, done| {
            self.env.transport.copy_to_memory(
                stored.buffer,
                stored.offset + within,
                &mut target[done..done + span],
            );
        });
    }
}

impl HttpBase {
    pub async fn read(&self, offset: u64, segments: &[Segment]) -> Result<(), HttpError> {
        if self.ensure(offset, total_length(segments)).await? {
            self.0.copy_out(offset, segments);
        }
        Ok(())
    }

    pub async fn read_head(&self, length: usize) -> Result<Vec<u8>, HttpError> {
        let mut head = vec![0; length];
        if self.ensure(0, length as u64).await? {
            self.0.copy_into(0, &mut head);
        }
        Ok(head)
    }

    async fn ensure(&self, offset: u64, length: u64) -> Result<bool, HttpError> {
        if length == 0 {
            return Ok(false);
        }
        let (first, last) = (offset / CHUNK_BYTES, (offset + length - 1) / CHUNK_BYTES);
        loop {
            for wait in self.start(first, last) {
                wait.wait().await?;
            }
            if self.0.all_stored(first, last) {
                return Ok(true);
            }
        }
    }

    fn start(&self, first: u64, last: u64) -> Vec<Notify<Result<(), HttpError>>> {
        let inner = &self.0;
        let plan = plan_read(first, last, inner.max_chunks, |chunk| inner.availability(chunk));
        for (start, end) in plan.runs {
            self.spawn(inner.register(start, end, false));
        }
        self.read_ahead(plan.first_miss, last);
        inner.pending_in(first, last)
    }

    fn read_ahead(&self, first_miss: Option<u64>, last: u64) {
        let inner = &self.0;
        let (ahead, previous_known) = {
            let cache = inner.cache.borrow();
            let previous_known = first_miss.and_then(|miss| miss.checked_sub(1)).is_some_and(|before| {
                cache.chunks.contains_key(&before) || cache.pending.contains_key(&before)
            });
            (Ahead { end: cache.ahead_end, window: cache.ahead_window }, previous_known)
        };
        let Some((from, window)) = ahead_start(first_miss, last, ahead, inner.ahead_max, previous_known)
        else {
            return;
        };
        let count = inner.size.div_ceil(CHUNK_BYTES);
        let to = ahead_stop(from, window, count, |chunk| inner.availability(chunk) != Availability::Missing);
        if to == from {
            return;
        }
        {
            let mut cache = inner.cache.borrow_mut();
            cache.ahead_end = Some(to);
            cache.ahead_window = window;
        }
        self.spawn(inner.register(from, to, true));
    }

    fn spawn(&self, run: Run) {
        let inner = Rc::clone(&self.0);
        self.0.env.executor.spawn(async move { inner.run(&run).await });
    }
}
