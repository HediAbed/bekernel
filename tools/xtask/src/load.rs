use std::fs;
use std::path::Path;

use crate::XtaskError;

const LOAD_FILE: &str = "/proc/loadavg";
const HIGH_LOAD_PER_PROCESSOR: f64 = 0.25;
const AVERAGES: usize = 3;

#[derive(Debug, PartialEq)]
pub struct Load {
    pub averages: [f64; AVERAGES],
    pub processors: usize,
}

fn parse(text: &str) -> Option<[f64; AVERAGES]> {
    let mut fields = text.split_whitespace().map(str::parse::<f64>);
    let first = fields.next()?.ok()?;
    let second = fields.next()?.ok()?;
    let third = fields.next()?.ok()?;
    Some([first, second, third])
}

impl Load {
    pub fn read() -> Result<Self, XtaskError> {
        let path = Path::new(LOAD_FILE);
        let text = fs::read_to_string(path).map_err(XtaskError::io(path))?;
        let averages = parse(&text).ok_or_else(|| XtaskError::LoadAverage(text.trim().to_owned()))?;
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        Ok(Self { averages, processors })
    }

    #[must_use]
    pub fn busy_limit(&self) -> f64 {
        f64::from(u32::try_from(self.processors).unwrap_or(u32::MAX)) * HIGH_LOAD_PER_PROCESSOR
    }

    #[must_use]
    pub const fn one_minute(&self) -> f64 {
        self.averages[0]
    }

    #[must_use]
    pub fn is_high(&self) -> bool {
        self.one_minute() > self.busy_limit()
    }

    #[must_use]
    pub fn describe(&self, moment: &str) -> String {
        let [one, five, fifteen] = self.averages;
        let line = format!(
            "system load at the {moment}: {one:.2} {five:.2} {fifteen:.2} on {} CPUs",
            self.processors
        );
        if self.is_high() {
            format!(
                "{line}\nwarning: the system load is above {HIGH_LOAD_PER_PROCESSOR} per CPU, and the measured times are not reliable"
            )
        } else {
            line
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUSY_ON_FOUR: &str = "1.50 0.80 0.40 3/900 12345\n";
    const CALM_ON_FOUR: &str = "0.50 0.80 0.40 1/900 12345\n";
    const FOUR: usize = 4;

    fn load(text: &str) -> Load {
        Load { averages: parse(text).unwrap(), processors: FOUR }
    }

    #[test]
    fn reads_the_three_averages_from_the_kernel_file() {
        assert_eq!(parse(BUSY_ON_FOUR), Some([1.5, 0.8, 0.4]));
    }

    #[test]
    fn refuses_a_file_that_is_not_load_averages() {
        assert_eq!(parse("busy"), None);
        assert_eq!(parse("1.0 2.0"), None);
    }

    #[test]
    fn calls_the_load_high_when_the_one_minute_average_passes_a_quarter_of_the_processors() {
        assert!(load(BUSY_ON_FOUR).is_high());
        assert!(!load(CALM_ON_FOUR).is_high());
    }

    #[test]
    fn warns_only_when_the_load_is_high() {
        assert!(load(BUSY_ON_FOUR).describe("start").contains("warning"));
        let calm = load(CALM_ON_FOUR).describe("start");
        assert_eq!(calm, "system load at the start: 0.50 0.80 0.40 on 4 CPUs");
    }
}
