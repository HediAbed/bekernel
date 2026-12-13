use std::rc::Rc;

use host_core::{Handle, MAX_OBJECTS, Shape, Wire};

use crate::abi;
use crate::js::Js;
use crate::reactor::{Event, on};
use crate::stacks::describe_error;

pub type WireHandler = Rc<dyn Fn(Wire)>;
pub type FailureHandler = Rc<dyn Fn(EndpointFailure)>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointFailure {
    pub described: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy)]
pub struct Endpoint {
    handle: Handle,
}

fn read_wire(event: Event, shape: fn(u32) -> Shape) -> Option<Wire> {
    let data = abi::event_data(event.value())?;
    let kind = abi::message_kind_of(data.handle());
    let shape = shape(kind);
    let bytes = if shape.bytes { abi::message_bytes(data.handle()) } else { Vec::new() };
    let mut wire = Wire::plain(kind, bytes);
    for (index, slot) in wire.objects.iter_mut().enumerate().take(shape.objects.min(MAX_OBJECTS)) {
        *slot = abi::message_object_at(data.handle(), index);
    }
    Some(wire)
}

fn listener(shape: fn(u32) -> Shape, received: WireHandler, failed: FailureHandler) -> u32 {
    on(move |event| {
        if event.failed {
            let error = abi::failure_of(event.value(), event.extra);
            failed(EndpointFailure {
                described: describe_error(error),
                message: abi::error_message_of(error),
            });
            abi::release(error);
        } else if let Some(wire) = read_wire(event, shape) {
            received(wire);
        }
    })
}

impl Endpoint {
    pub fn worker(
        shape: fn(u32) -> Shape,
        received: WireHandler,
        failed: FailureHandler,
    ) -> Result<Self, String> {
        let tag = listener(shape, received, failed);
        abi::spawn_worker(tag).map(|handle| Self { handle }).map_err(|error| {
            let text = describe_error(error);
            abi::release(error);
            text
        })
    }

    #[must_use]
    pub fn current(shape: fn(u32) -> Shape, received: WireHandler, failed: FailureHandler) -> Self {
        let tag = listener(shape, received, failed);
        Self { handle: abi::own_endpoint(tag) }
    }

    pub fn post(self, wire: &Wire) {
        abi::post_message(self.handle, wire);
    }

    pub fn terminate(self) {
        abi::terminate_endpoint(self.handle);
    }
}
