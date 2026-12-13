use serde_json::{Map, Value, json};

pub use super::counter_layout::COUNTER_SLOTS;
use super::counter_layout::CPU_LINK_OFFSET;

pub const REGISTER_FLAG: u32 = 2;
pub const STATS_PREFIX: &str = "[jit-stats] ";
pub const STATS_EVENT: &str = "bekernel-jit-stats";
const MAX_LISTED_CPUS: usize = 1024;
const NO_CPU: u64 = 0;
pub const COUNTER_BYTES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterSnapshot {
    pub cpus: u32,
    pub totals: Vec<u64>,
}

fn list_cpus(registry: u64, word: &mut impl FnMut(u64) -> Option<u64>) -> Vec<u64> {
    let mut cpus = Vec::new();
    let mut at = word(registry).unwrap_or(NO_CPU);
    while at != NO_CPU && cpus.len() < MAX_LISTED_CPUS {
        cpus.push(at);
        at = word(at + CPU_LINK_OFFSET as u64).unwrap_or(NO_CPU);
    }
    cpus
}

impl CounterSnapshot {
    #[must_use]
    pub fn empty() -> Self {
        Self { cpus: 0, totals: vec![0; COUNTER_SLOTS.len()] }
    }

    pub fn read(registry: u64, mut word: impl FnMut(u64) -> Option<u64>) -> Self {
        let cpus = list_cpus(registry, &mut word);
        let mut totals = vec![0_u64; COUNTER_SLOTS.len()];
        for cpu in &cpus {
            for (total, slot) in totals.iter_mut().zip(&COUNTER_SLOTS) {
                *total = total.wrapping_add(word(cpu + slot.offset as u64).unwrap_or_default());
            }
        }
        Self { cpus: u32::try_from(cpus.len()).unwrap_or(u32::MAX), totals }
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        let counters: Map<String, Value> = COUNTER_SLOTS
            .iter()
            .zip(&self.totals)
            .map(|(slot, total)| (slot.name.to_owned(), json!(total)))
            .collect();
        json!({ "cpus": self.cpus, "counters": counters })
    }

    #[must_use]
    pub fn line(&self) -> String {
        format!("{STATS_PREFIX}{}", self.to_json())
    }
}

#[must_use]
pub fn snapshot_in(line: &str) -> Option<Value> {
    let start = line.find(STATS_PREFIX)? + STATS_PREFIX.len();
    serde_json::from_str(line[start..].trim()).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const REGISTRY: u64 = 0x100;
    const FIRST_CPU: u64 = 0x10_0000;
    const SECOND_CPU: u64 = 0x20_0000;

    fn slot_offset(name: &str) -> u64 {
        COUNTER_SLOTS.iter().find(|slot| slot.name == name).map(|slot| slot.offset as u64).unwrap()
    }

    fn memory(cpus: &[(u64, u64)]) -> HashMap<u64, u64> {
        let mut words = HashMap::new();
        words.insert(REGISTRY, cpus.first().map_or(NO_CPU, |cpu| cpu.0));
        for (index, (cpu, compiles)) in cpus.iter().enumerate() {
            let next = cpus.get(index + 1).map_or(NO_CPU, |next| next.0);
            words.insert(cpu + CPU_LINK_OFFSET as u64, next);
            words.insert(cpu + slot_offset("compiles"), *compiles);
        }
        words
    }

    #[test]
    fn the_counters_of_every_listed_cpu_are_summed_and_the_cpus_counted() {
        let words = memory(&[(FIRST_CPU, 5), (SECOND_CPU, 7)]);
        let snapshot = CounterSnapshot::read(REGISTRY, |address| words.get(&address).copied());
        assert_eq!(snapshot.cpus, 2);
        let compiles = COUNTER_SLOTS.iter().position(|slot| slot.name == "compiles").unwrap();
        assert_eq!(snapshot.totals[compiles], 12);
        assert_eq!(snapshot.totals.iter().sum::<u64>(), 12);
    }

    #[test]
    fn the_empty_snapshot_names_no_cpu_and_every_counter_zero() {
        let empty = CounterSnapshot::empty();
        assert_eq!((empty.cpus, empty.totals.len()), (0, COUNTER_SLOTS.len()));
        assert_eq!(empty, CounterSnapshot::read(REGISTRY, |_| Some(NO_CPU)));
    }

    #[test]
    fn a_registry_that_names_no_cpu_gives_an_empty_snapshot() {
        let snapshot = CounterSnapshot::read(REGISTRY, |_| Some(NO_CPU));
        assert_eq!(snapshot.cpus, 0);
        assert!(snapshot.totals.iter().all(|total| *total == 0));
    }

    #[test]
    fn a_list_that_loops_back_is_cut_after_the_listing_limit() {
        let snapshot = CounterSnapshot::read(REGISTRY, |_| Some(FIRST_CPU));
        assert_eq!(snapshot.cpus as usize, MAX_LISTED_CPUS);
    }

    #[test]
    fn the_snapshot_is_named_in_json_and_found_again_in_a_console_line() {
        let words = memory(&[(FIRST_CPU, 9)]);
        let snapshot = CounterSnapshot::read(REGISTRY, |address| words.get(&address).copied());
        let line = format!("noise {}", snapshot.line());
        let value = snapshot_in(&line).unwrap();
        assert_eq!(value["cpus"], 1);
        assert_eq!(value["counters"]["compiles"], 9);
        assert_eq!(snapshot_in("no stats here"), None);
    }

    #[test]
    fn every_counter_slot_has_a_distinct_name_and_a_distinct_aligned_offset() {
        let mut names: Vec<&str> = COUNTER_SLOTS.iter().map(|slot| slot.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), COUNTER_SLOTS.len());
        let mut offsets: Vec<usize> = COUNTER_SLOTS.iter().map(|slot| slot.offset).collect();
        offsets.sort_unstable();
        offsets.dedup();
        assert_eq!(offsets.len(), COUNTER_SLOTS.len());
        assert!(offsets.iter().all(|offset| offset % COUNTER_BYTES == 0));
    }
}
