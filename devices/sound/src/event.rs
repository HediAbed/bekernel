use crate::error::EventError;
use crate::format::StreamFormat;

const CLOSE_CODE: u32 = 0;
const OPEN_CODE: u32 = 1;
const PREPARE_CODE: u32 = 2;
const START_CODE: u32 = 3;
const STOP_CODE: u32 = 4;
const DRAINED_FLAG: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Close,
    Open,
    Prepare(StreamFormat),
    Start,
    Stop { drained: bool },
}

impl Event {
    pub fn parse(code: u32, rate: u32, channels: u32, format: u32) -> Result<Self, EventError> {
        match code {
            CLOSE_CODE => Ok(Self::Close),
            OPEN_CODE => Ok(Self::Open),
            PREPARE_CODE => Ok(Self::Prepare(StreamFormat::from_alsa(rate, channels, format)?)),
            START_CODE => Ok(Self::Start),
            STOP_CODE => Ok(Self::Stop { drained: rate == DRAINED_FLAG }),
            other => Err(EventError::Unknown(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::FormatError;
    use crate::format::{Channels, SampleKind};

    #[test]
    fn names_the_five_events_the_kernel_sends() {
        assert_eq!(Event::parse(0, 0, 0, 0), Ok(Event::Close));
        assert_eq!(Event::parse(1, 0, 0, 0), Ok(Event::Open));
        assert_eq!(Event::parse(3, 0, 0, 0), Ok(Event::Start));
        let format = StreamFormat { rate: 22_050, channels: Channels::Mono, sample: SampleKind::Unsigned8 };
        assert_eq!(Event::parse(2, 22_050, 1, 1), Ok(Event::Prepare(format)));
    }

    #[test]
    fn reads_the_drain_flag_from_the_rate_slot_of_a_stop() {
        assert_eq!(Event::parse(4, 1, 0, 0), Ok(Event::Stop { drained: true }));
        assert_eq!(Event::parse(4, 0, 0, 0), Ok(Event::Stop { drained: false }));
        assert_eq!(Event::parse(4, 2, 0, 0), Ok(Event::Stop { drained: false }));
    }

    #[test]
    fn refuses_unknown_events_and_bad_formats() {
        assert_eq!(Event::parse(5, 0, 0, 0), Err(EventError::Unknown(5)));
        assert_eq!(Event::parse(u32::MAX, 0, 0, 0), Err(EventError::Unknown(u32::MAX)));
        assert_eq!(Event::parse(2, 0, 2, 2), Err(EventError::Format(FormatError::Rate(0))));
        assert_eq!(Event::parse(2, 48_000, 2, 7), Err(EventError::Format(FormatError::Sample(7))));
    }
}
