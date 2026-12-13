use std::cell::{Cell, RefCell};
use std::rc::Rc;

use host_core::{Body, Handle, Stream, TransportError};

use crate::abi::BodyReader;
use crate::js::Js;
use crate::reactor::{self, Event};

const NO_READER: &str = "the body reader is closed";

type Reader = Rc<RefCell<Option<BodyReader>>>;

fn failure(error: Handle) -> (Result<Body, TransportError>, bool) {
    (Err(TransportError(crate::abi::error_message_of(error))), true)
}

fn step(reader: &Reader, tag: u32, event: Event) -> (Result<Body, TransportError>, bool) {
    let mut slot = reader.borrow_mut();
    let Some(body) = slot.as_mut() else { return (Err(TransportError(NO_READER.to_owned())), true) };
    if event.failed {
        body.abandon();
        return failure(event.value());
    }
    match body.accept(event.value()) {
        Ok(chunk) => {
            if !chunk.finished
                && let Err(error) = body.request(tag)
            {
                body.abandon();
                return failure(error.handle());
            }
            (Ok(Body { received: chunk.received, finished: chunk.finished }), chunk.finished)
        }
        Err(error) => {
            body.abandon();
            failure(error.handle())
        }
    }
}

pub fn stream(response: Handle, buffer: Handle) -> Stream<Result<Body, TransportError>> {
    let reader: Reader = Rc::default();
    let own_tag = Rc::new(Cell::new(0));
    let (tag, items) = reactor::subscribe({
        let (reader, own_tag) = (Rc::clone(&reader), Rc::clone(&own_tag));
        move |event| step(&reader, own_tag.get(), event)
    });
    own_tag.set(tag);
    match BodyReader::open(response, buffer) {
        Ok(opened) => {
            let started = opened.request(tag);
            *reader.borrow_mut() = Some(opened);
            if let Err(error) = started {
                reactor::dispatch(tag, &Event::new(true, 0, error.handle()));
            }
        }
        Err(error) => reactor::dispatch(tag, &Event::new(true, 0, error.handle())),
    }
    items
}
