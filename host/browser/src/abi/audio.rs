use host_core::Handle;

use crate::js::{self, Arg, Js, Value};
use crate::reactor::{self, Event};

const AUDIO_CONTEXT: &str = "AudioContext";
const AUDIO_WORKLET_NODE: &str = "AudioWorkletNode";
const SAMPLE_RATE: &str = "sampleRate";
const LATENCY_HINT: &str = "latencyHint";
const INTERACTIVE: &str = "interactive";
const ADD_EVENT_LISTENER: &str = "addEventListener";
const STATE_CHANGE: &str = "statechange";
const STATE: &str = "state";
const RESUME: &str = "resume";
const CLOSE: &str = "close";
const AUDIO_WORKLET: &str = "audioWorklet";
const ADD_MODULE: &str = "addModule";
const NUMBER_OF_INPUTS: &str = "numberOfInputs";
const OUTPUT_CHANNEL_COUNT: &str = "outputChannelCount";
const PROCESSOR_OPTIONS: &str = "processorOptions";
const RING: &str = "ring";
const MODULE: &str = "module";
const WORKLET_MODULE: &str = "worklet";
const CONNECT: &str = "connect";
const DESTINATION: &str = "destination";
const WORKLET_FILE: &str = "sound-worklet.js";
const PROCESSOR_NAME: &str = "bekernel-pcm";
const OUTPUT_CHANNELS: u32 = 2;
const NO_INPUTS: u32 = 0;
const STATES: [&str; 4] = ["suspended", "running", "closed", "interrupted"];

#[must_use]
pub fn has_audio() -> bool {
    js::GLOBAL.has(AUDIO_CONTEXT) && js::GLOBAL.has(AUDIO_WORKLET_NODE)
}

pub fn create_audio(rate: u32, tag: u32) -> Result<Handle, Handle> {
    open_context(rate, tag).map_err(Value::into_handle)
}

fn open_context(rate: u32, tag: u32) -> Result<Handle, Value> {
    let options = js::object()?;
    options.set(SAMPLE_RATE, rate)?;
    options.set(LATENCY_HINT, INTERACTIVE)?;
    let context = js::construct_global(AUDIO_CONTEXT, &[Arg::from(&options)])?;
    context.call(ADD_EVENT_LISTENER, &[Arg::from(STATE_CHANGE), Arg::from(&js::callback(tag, false, 0))])?;
    Ok(context.into_handle())
}

#[must_use]
pub fn audio_state_of(context: Handle) -> i32 {
    let state = context.get(STATE).map_or_default(|state| state.text());
    STATES.iter().position(|known| *known == state).and_then(|index| i32::try_from(index).ok()).unwrap_or(-1)
}

pub fn resume_audio(context: Handle) {
    if let Ok(resuming) = context.call(RESUME, &[]) {
        super::ignore_rejection(&resuming);
    }
}

pub fn close_audio(context: Handle) {
    if let Ok(closing) = context.call(CLOSE, &[]) {
        super::ignore_rejection(&closing);
    }
    super::release(context);
}

fn worklet_node(context: Handle, ring: Handle) -> Result<(), Value> {
    let options = js::object()?;
    options.set(NUMBER_OF_INPUTS, NO_INPUTS)?;
    options.set(OUTPUT_CHANNEL_COUNT, &js::array_of(&[js::number(f64::from(OUTPUT_CHANNELS)).handle()]))?;
    let processor = js::object()?;
    processor.set(RING, ring)?;
    processor.set(MODULE, &js::ATTACHMENT.get(WORKLET_MODULE)?)?;
    options.set(PROCESSOR_OPTIONS, &processor)?;
    let node = js::construct_global(
        AUDIO_WORKLET_NODE,
        &[Arg::Handle(context), Arg::from(PROCESSOR_NAME), Arg::from(&options)],
    )?;
    node.call(CONNECT, &[Arg::from(&context.get(DESTINATION)?)]).map(drop)
}

pub fn connect_audio(context: Handle, ring: Handle, tag: u32) {
    let loaded = reactor::once(move |event| {
        let outcome = if event.failed { Err(None) } else { worklet_node(context, ring).map_err(Some) };
        match outcome {
            Ok(()) => reactor::dispatch(tag, &Event::new(false, 0, js::UNDEFINED)),
            Err(Some(error)) => reactor::dispatch(tag, &Event::new(true, 0, error.handle())),
            Err(None) => reactor::dispatch(tag, &Event::new(true, 0, event.value())),
        }
    });
    let module = super::resolve_loader_url(WORKLET_FILE)
        .and_then(|url| context.get(AUDIO_WORKLET)?.call(ADD_MODULE, &[Arg::from(url.as_str())]));
    js::settle(module, loaded);
}
