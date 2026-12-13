use device_kit::words::{Ragged, words_u32};

use crate::event::Event;

const EVENT_WORDS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotError {
    #[error(transparent)]
    Ragged(#[from] Ragged),
    #[error("the input snapshot is incomplete")]
    Short,
    #[error("the input snapshot contains additional data")]
    Long,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub mask: u32,
    pub keys: Vec<u32>,
    pub buttons: Vec<u32>,
    pub tablet_buttons: Vec<u32>,
    pub queue: Vec<Event>,
}

fn push_list(words: &mut Vec<u32>, list: &[u32]) {
    words.push(u32::try_from(list.len()).unwrap_or(u32::MAX));
    words.extend(list);
}

struct Words<'a> {
    rest: &'a [u32],
}

impl Words<'_> {
    fn word(&mut self) -> Result<u32, SnapshotError> {
        let (first, rest) = self.rest.split_first().ok_or(SnapshotError::Short)?;
        self.rest = rest;
        Ok(*first)
    }

    fn list(&mut self, words_per_item: usize) -> Result<Vec<u32>, SnapshotError> {
        let items = usize::try_from(self.word()?).map_err(|_| SnapshotError::Short)?;
        let length = items.checked_mul(words_per_item).filter(|length| *length <= self.rest.len());
        let (list, rest) = self.rest.split_at(length.ok_or(SnapshotError::Short)?);
        self.rest = rest;
        Ok(list.to_vec())
    }
}

fn event(words: &[u32]) -> Option<Event> {
    match words {
        [device, kind, code, value] => Some(Event {
            device: *device,
            kind: *kind,
            code: *code,
            value: i32::from_le_bytes(value.to_le_bytes()),
        }),
        _ => None,
    }
}

impl Snapshot {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut words = vec![self.mask];
        push_list(&mut words, &self.keys);
        push_list(&mut words, &self.buttons);
        push_list(&mut words, &self.tablet_buttons);
        words.push(u32::try_from(self.queue.len()).unwrap_or(u32::MAX));
        for event in &self.queue {
            let value = u32::from_le_bytes(event.value.to_le_bytes());
            words.extend([event.device, event.kind, event.code, value]);
        }
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, SnapshotError> {
        let all: Vec<u32> = words_u32(bytes)?.collect();
        let mut words = Words { rest: &all };
        let snapshot = Self {
            mask: words.word()?,
            keys: words.list(1)?,
            buttons: words.list(1)?,
            tablet_buttons: words.list(1)?,
            queue: words.list(EVENT_WORDS)?.chunks(EVENT_WORDS).filter_map(event).collect(),
        };
        if words.rest.is_empty() { Ok(snapshot) } else { Err(SnapshotError::Long) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EV_KEY, EV_REL, REL_Y};
    use device_kit::words::WORD_BYTES;

    fn snapshot() -> Snapshot {
        Snapshot {
            mask: 0b101,
            keys: vec![30, 48],
            buttons: vec![],
            tablet_buttons: vec![0x110],
            queue: vec![
                Event { device: 0, kind: EV_KEY, code: 30, value: 1 },
                Event { device: 1, kind: EV_REL, code: REL_Y, value: -7 },
            ],
        }
    }

    #[test]
    fn survives_a_round_trip_through_its_bytes() {
        assert_eq!(Snapshot::decode(&snapshot().encode()).unwrap(), snapshot());
        assert_eq!(Snapshot::decode(&Snapshot::default().encode()).unwrap(), Snapshot::default());
    }

    #[test]
    fn refuses_bytes_that_are_not_whole_words() {
        let mut bytes = snapshot().encode();
        bytes.pop();
        assert_eq!(Snapshot::decode(&bytes), Err(SnapshotError::Ragged(Ragged)));
    }

    #[test]
    fn refuses_a_list_longer_than_the_bytes_that_follow() {
        let mut bytes = snapshot().encode();
        bytes.truncate(bytes.len() - WORD_BYTES);
        assert_eq!(Snapshot::decode(&bytes), Err(SnapshotError::Short));
        let huge = [0_u32, u32::MAX].iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<_>>();
        assert_eq!(Snapshot::decode(&huge), Err(SnapshotError::Short));
        assert_eq!(Snapshot::decode(&[]), Err(SnapshotError::Short));
    }

    #[test]
    fn refuses_bytes_left_over_after_its_lists() {
        let mut bytes = snapshot().encode();
        bytes.extend([0; WORD_BYTES]);
        assert_eq!(Snapshot::decode(&bytes), Err(SnapshotError::Long));
    }
}
