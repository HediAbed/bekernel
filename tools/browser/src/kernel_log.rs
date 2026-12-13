use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::connection::{Event, locked};
use crate::tab::Tab;

const CONSOLE_EVENT: &str = "Runtime.consoleAPICalled";
const CPUS_MARKER: &str = "smp: Brought up ";
const NODE_WORD: &str = " node";
const PLURAL: char = 's';
const NODE_CPU_SEPARATOR: &str = ", ";
const CPU_WORD: &str = " CPU";
const STAMP_OPEN: char = '[';
const STAMP_CLOSE: char = ']';
const STAMP_DOT: char = '.';
const KERNEL_PROBLEMS: [&str; 11] = [
    "failed to come online",
    "Kernel panic",
    "Oops",
    "BUG:",
    "WARNING:",
    "Out of memory",
    "Killed process",
    "segfault",
    "unhandled signal",
    "soft lockup",
    "blocked for more than",
];

#[derive(Debug, Clone)]
pub struct KernelLog {
    text: Arc<Mutex<String>>,
}

fn argument_text(argument: &Value) -> String {
    match argument.get("value") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn digits(text: &str) -> Option<(&str, &str)> {
    let end = text.find(|character: char| !character.is_ascii_digit()).unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

fn cpus_after_marker(rest: &str) -> Option<u64> {
    let (_, rest) = digits(rest)?;
    let rest = rest.strip_prefix(NODE_WORD)?;
    let rest = rest.strip_prefix(PLURAL).unwrap_or(rest);
    let rest = rest.strip_prefix(NODE_CPU_SEPARATOR)?;
    let (count, rest) = digits(rest)?;
    rest.starts_with(CPU_WORD).then(|| count.parse().ok())?
}

fn cpus_in(text: &str) -> u64 {
    text.match_indices(CPUS_MARKER)
        .find_map(|(at, marker)| cpus_after_marker(&text[at + marker.len()..]))
        .unwrap_or(0)
}

fn without_stamp(line: &str) -> &str {
    let stamped = || -> Option<&str> {
        let rest = line.strip_prefix(STAMP_OPEN)?.trim_start_matches(' ');
        let (_, rest) = digits(rest)?;
        let (_, rest) = digits(rest.strip_prefix(STAMP_DOT)?)?;
        Some(rest.strip_prefix(STAMP_CLOSE)?.trim_start_matches(' '))
    };
    stamped().unwrap_or(line)
}

fn problems_in(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .filter(|line| KERNEL_PROBLEMS.iter().any(|problem| line.contains(problem)))
        .map(|line| without_stamp(line).trim().to_owned())
        .collect()
}

pub fn kernel_log(tab: &Tab) -> KernelLog {
    let text = Arc::new(Mutex::new(String::new()));
    let appended = Arc::clone(&text);
    tab.listen(Arc::new(move |event: &Event| {
        if event.method != CONSOLE_EVENT {
            return;
        }
        let arguments = event.params.get("args").and_then(Value::as_array).cloned().unwrap_or_default();
        let line: Vec<String> = arguments.iter().map(argument_text).collect();
        locked(&appended).push_str(&line.join(" "));
    }));
    KernelLog { text }
}

impl KernelLog {
    pub fn said(&self, fragment: &str) -> bool {
        locked(&self.text).contains(fragment)
    }

    pub fn cpus(&self) -> u64 {
        cpus_in(&locked(&self.text))
    }

    pub fn problems(&self) -> Vec<String> {
        problems_in(&locked(&self.text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_processors_are_read_from_the_smp_line() {
        assert_eq!(cpus_in("[ 0.5] smp: Brought up 1 node, 4 CPUs\n"), 4);
        assert_eq!(cpus_in("smp: Brought up 2 nodes, 1 CPU"), 1);
    }

    #[test]
    fn a_log_without_the_smp_line_reports_no_processors() {
        assert_eq!(cpus_in("booting\nsmp: Brought up nothing\n"), 0);
        assert_eq!(cpus_in(""), 0);
    }

    #[test]
    fn the_first_complete_smp_line_wins_over_an_incomplete_one_before_it() {
        assert_eq!(cpus_in("smp: Brought up x\nsmp: Brought up 1 node, 3 CPUs"), 3);
    }

    #[test]
    fn a_problem_line_loses_its_timestamp() {
        let log = "[    1.234567] Kernel panic - not syncing\nall fine\r\n[ 12.5]   BUG: soft thing  \n";
        assert_eq!(problems_in(log), vec!["Kernel panic - not syncing", "BUG: soft thing"]);
    }

    #[test]
    fn a_problem_line_without_a_timestamp_is_kept_whole() {
        assert_eq!(problems_in("segfault at 0\n"), vec!["segfault at 0"]);
    }

    #[test]
    fn ordinary_lines_are_not_problems() {
        assert_eq!(problems_in("[ 1.0] all is well\nnothing to see here\n"), Vec::<String>::new());
    }

    #[test]
    fn console_arguments_without_a_value_add_nothing() {
        let arguments = [serde_json::json!({ "value": "a" }), serde_json::json!({ "type": "object" })];
        let line: Vec<String> = arguments.iter().map(argument_text).collect();
        assert_eq!(line.join(" "), "a ");
    }
}
