use std::fmt;

use crate::drive::Activity;
use crate::suite::Report;

const END_NAMES: [&str; 7] =
    ["budget", "syscall", "fault", "illegal", "breakpoint", "misaligned", "interrupt"];
const PERCENT: u64 = 100;
const TOP_CAUSES: usize = 12;

fn percent(part: u64, whole: u64) -> u64 {
    (part * PERCENT).checked_div(whole).unwrap_or(0)
}

fn end_name(kind: u32) -> &'static str {
    END_NAMES.get(kind as usize).copied().unwrap_or("unknown")
}

fn write_line(formatter: &mut fmt::Formatter<'_>, label: &str, activity: &Activity) -> fmt::Result {
    writeln!(
        formatter,
        "{label}: {} instructions, about {}% retired inside modules, {} entries, {}% handed back",
        activity.instructions,
        percent(activity.compiled_instructions, activity.instructions),
        activity.entries,
        percent(activity.handbacks, activity.entries),
    )
}

fn write_counts<K: fmt::Display>(
    formatter: &mut fmt::Formatter<'_>,
    title: &str,
    counts: impl IntoIterator<Item = (K, u64)>,
) -> fmt::Result {
    write!(formatter, "{title}:")?;
    for (name, count) in counts {
        write!(formatter, " {name} {count},")?;
    }
    writeln!(formatter)
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "{} programs in {:?}", self.programs, self.elapsed)?;
        for (caps, activity) in &self.by_caps {
            write_line(formatter, &format!("{caps:?}"), activity)?;
        }
        write_line(formatter, "all", &self.activity)?;
        let activity = &self.activity;
        writeln!(
            formatter,
            "memory accesses in emitted modules: {} checked, {} sharing a check",
            activity.checks, activity.shared
        )?;
        writeln!(
            formatter,
            "transfers between modules: {} chained, {} returned to the run loop",
            activity.chain_hits, activity.chain_misses
        )?;
        write_counts(
            formatter,
            "final stops",
            activity.ends.iter().map(|(kind, count)| (end_name(*kind), *count)),
        )?;
        write_counts(formatter, "variants", activity.variants.iter().map(|(name, count)| (*name, *count)))?;
        let mut causes: Vec<_> = activity.causes.iter().collect();
        causes.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        write_counts(
            formatter,
            "hand-back causes",
            causes.into_iter().take(TOP_CAUSES).map(|(cause, count)| (cause.as_str(), *count)),
        )
    }
}
