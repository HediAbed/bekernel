use serde::{Deserialize, Serialize};

use crate::bytes::u32_at;
use crate::checksum::crc32;

pub const BLOCK_BYTES: usize = 4096;
pub const HEADER_SLOT_BYTES: usize = 4096;
const SLOT_COUNT: usize = 2;
const MAGIC: &[u8; 8] = b"KWOPFSH1";
const LENGTH_AT: usize = 8;
const CHECKSUM_AT: usize = 12;
const JSON_AT: usize = 16;
const HEADER_VERSION: u8 = 1;

pub const HEADER_BYTES: usize = HEADER_SLOT_BYTES * SLOT_COUNT;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpfsHeader {
    pub v: u8,
    pub seq: u64,
    pub identity: String,
    pub size: u64,
    pub extent: u64,
    pub uid: String,
    #[serde(rename = "gen")]
    pub generation: u64,
    #[serde(default)]
    pub complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("opfs disk: header too large")]
pub struct HeaderTooLarge;

#[must_use]
pub fn slot_offset(sequence: u64) -> u64 {
    (sequence % SLOT_COUNT as u64) * HEADER_SLOT_BYTES as u64
}

pub fn encode_slot(header: &OpfsHeader) -> Result<Vec<u8>, HeaderTooLarge> {
    let json = serde_json::to_vec(header).map_err(|_| HeaderTooLarge)?;
    if json.len() > HEADER_SLOT_BYTES - JSON_AT {
        return Err(HeaderTooLarge);
    }
    let mut slot = vec![0; HEADER_SLOT_BYTES];
    slot[..MAGIC.len()].copy_from_slice(MAGIC);
    let length = u32::try_from(json.len()).map_err(|_| HeaderTooLarge)?;
    slot[LENGTH_AT..LENGTH_AT + size_of::<u32>()].copy_from_slice(&length.to_le_bytes());
    slot[CHECKSUM_AT..CHECKSUM_AT + size_of::<u32>()].copy_from_slice(&crc32(&json).to_le_bytes());
    slot[JSON_AT..JSON_AT + json.len()].copy_from_slice(&json);
    Ok(slot)
}

fn is_valid(header: &OpfsHeader) -> bool {
    header.v == HEADER_VERSION && header.extent > 0 && header.extent.is_multiple_of(BLOCK_BYTES as u64)
}

fn decode_slot(slot: &[u8]) -> Option<OpfsHeader> {
    if slot.len() < JSON_AT || &slot[..MAGIC.len()] != MAGIC {
        return None;
    }
    let length = usize::try_from(u32_at(slot, LENGTH_AT)).ok()?;
    if length > slot.len() - JSON_AT {
        return None;
    }
    let json = &slot[JSON_AT..JSON_AT + length];
    if crc32(json) != u32_at(slot, CHECKSUM_AT) {
        return None;
    }
    serde_json::from_slice::<OpfsHeader>(json).ok().filter(is_valid)
}

#[must_use]
pub fn decode_header(bytes: &[u8]) -> Option<OpfsHeader> {
    let first = decode_slot(bytes.get(..HEADER_SLOT_BYTES).unwrap_or(bytes));
    let second = bytes.get(HEADER_SLOT_BYTES..HEADER_BYTES.min(bytes.len())).and_then(decode_slot);
    match (first, second) {
        (Some(first), Some(second)) => Some(if first.seq >= second.seq { first } else { second }),
        (first, second) => first.or(second),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(seq: u64) -> OpfsHeader {
        OpfsHeader {
            v: 1,
            seq,
            identity: "bekernel-v3 size=17179869184 bs=4096".to_owned(),
            size: 17_179_869_184,
            extent: 8 * 1_048_576,
            uid: "0123456789abcdef0123456789abcdef".to_owned(),
            generation: 0,
            complete: true,
            origin: Some("template".to_owned()),
            from: None,
            created: Some(1_700_000_000_000),
            updated: Some(1_700_000_000_500),
        }
    }

    fn both(first: &OpfsHeader, second: &OpfsHeader) -> Vec<u8> {
        let mut bytes = vec![0; HEADER_BYTES];
        for header in [first, second] {
            let at = usize::try_from(slot_offset(header.seq)).unwrap();
            bytes[at..at + HEADER_SLOT_BYTES].copy_from_slice(&encode_slot(header).unwrap());
        }
        bytes
    }

    #[test]
    fn reads_a_header_in_the_stored_layout() {
        let json = br#"{"v":1,"identity":"bekernel-v3 size=17179869184 bs=4096","size":17179869184,"extent":8388608,"uid":"aa","gen":0,"complete":true,"origin":"template","created":1700000000000,"seq":3,"updated":1700000000500}"#;
        let mut slot = vec![0; HEADER_SLOT_BYTES];
        slot[..MAGIC.len()].copy_from_slice(MAGIC);
        slot[LENGTH_AT..LENGTH_AT + 4].copy_from_slice(&u32::try_from(json.len()).unwrap().to_le_bytes());
        slot[CHECKSUM_AT..CHECKSUM_AT + 4].copy_from_slice(&crc32(json).to_le_bytes());
        slot[JSON_AT..JSON_AT + json.len()].copy_from_slice(json);
        let mut bytes = vec![0; HEADER_BYTES];
        bytes[HEADER_SLOT_BYTES..].copy_from_slice(&slot);
        let decoded = decode_header(&bytes).unwrap();
        assert_eq!(
            (decoded.seq, decoded.size, decoded.extent, decoded.complete),
            (3, 17_179_869_184, 8_388_608, true)
        );
        assert_eq!(decoded.origin.as_deref(), Some("template"));
    }

    #[test]
    fn writes_json_with_the_stored_field_names() {
        let slot = encode_slot(&header(1)).unwrap();
        let length = usize::try_from(u32_at(&slot, LENGTH_AT)).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&slot[JSON_AT..JSON_AT + length]).unwrap();
        for field in [
            "v", "seq", "identity", "size", "extent", "uid", "gen", "complete", "origin", "created",
            "updated",
        ] {
            assert!(value.get(field).is_some(), "{field}");
        }
        assert!(value.get("from").is_none());
        assert_eq!(value["gen"], 0);
    }

    #[test]
    fn the_slot_with_the_higher_sequence_wins_and_a_damaged_slot_is_ignored() {
        let mut bytes = both(&header(2), &header(3));
        assert_eq!(decode_header(&bytes).unwrap().seq, 3);
        bytes[HEADER_SLOT_BYTES + JSON_AT + 2] ^= 1;
        assert_eq!(decode_header(&bytes).unwrap().seq, 2);
        bytes[JSON_AT + 2] ^= 1;
        assert_eq!(decode_header(&bytes), None);
    }

    #[test]
    fn a_header_with_an_extent_that_is_not_whole_blocks_is_refused() {
        let mut odd = header(1);
        odd.extent = 100;
        let bytes = both(&odd, &header(2));
        assert_eq!(decode_header(&bytes).unwrap().seq, 2);
        let mut versioned = header(1);
        versioned.v = 2;
        assert_eq!(decode_header(&both(&versioned, &versioned)), None);
    }

    #[test]
    fn sequences_alternate_between_the_two_slots() {
        assert_eq!(slot_offset(1), HEADER_SLOT_BYTES as u64);
        assert_eq!(slot_offset(2), 0);
    }

    #[test]
    fn a_header_that_does_not_fit_a_slot_is_refused() {
        let mut huge = header(1);
        huge.identity = "x".repeat(HEADER_SLOT_BYTES);
        assert_eq!(encode_slot(&huge), Err(HeaderTooLarge));
    }

    #[test]
    fn short_input_decodes_to_nothing() {
        assert_eq!(decode_header(&[]), None);
        assert_eq!(decode_header(&[0; 8]), None);
    }
}
