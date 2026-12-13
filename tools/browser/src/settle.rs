use std::time::{Duration, Instant};

use crate::activity::{Sample, quiet_start};
use crate::chrome::Chrome;
use crate::error::Outcome;
use crate::screen::{Area, POLL, bright_count, millis, until};
use crate::tab::Tab;

const WELCOME_TASK_AREA: Area = Area::new(40, 2, 190, 24);
const CLOCK_AREA: Area = Area::new(1255, 2, 105, 24);
const TEXT_LEVEL: u32 = 150;
const CLOCK_PIXELS: f64 = 150.0;
const LABEL_PIXELS: f64 = 100.0;
const WELCOME_DEADLINE: Duration = Duration::from_secs(180);
const QUIET_DEADLINE: Duration = Duration::from_secs(180);
const QUIET_WINDOW: Duration = Duration::from_secs(3);
const QUIET_MAX_CORES: f64 = 1.5;
const CPU_SAMPLE: Duration = Duration::from_secs(1);
const MS_PER_SECOND: f64 = 1000.0;

fn welcome_listed(tab: &Tab) -> Outcome<bool> {
    if bright_count(tab, CLOCK_AREA, TEXT_LEVEL)? < CLOCK_PIXELS {
        return Ok(false);
    }
    Ok(bright_count(tab, WELCOME_TASK_AREA, TEXT_LEVEL)? >= LABEL_PIXELS)
}

pub fn until_quiet(chrome: &Chrome) -> Outcome<Instant> {
    let epoch = Instant::now();
    let mut samples = Vec::new();
    let mut quiet = None;
    until(
        || {
            samples.push(Sample {
                at_ms: epoch.elapsed().as_secs_f64() * MS_PER_SECOND,
                cpu_seconds: chrome.renderer_cpu_seconds()?,
            });
            quiet = quiet_start(&samples, QUIET_WINDOW.as_secs_f64() * MS_PER_SECOND, QUIET_MAX_CORES);
            Ok(quiet.is_some())
        },
        QUIET_DEADLINE,
        CPU_SAMPLE,
        "the guest never went quiet after the welcome file opened",
    )?;
    Ok(epoch + Duration::from_secs_f64(quiet.unwrap_or_default() / MS_PER_SECOND))
}

pub fn settle(chrome: &Chrome, tab: &Tab, started: Instant) -> Outcome<u64> {
    until(|| welcome_listed(tab), WELCOME_DEADLINE, POLL, "the welcome file never reached the panel")?;
    let quiet = until_quiet(chrome)?;
    Ok(millis(quiet.saturating_duration_since(started)))
}
