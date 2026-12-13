use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpuPlan {
    pub cpus: u32,
    pub log: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocker {
    NoSharedMemory,
    NoWorkers,
    NoWaitAsync,
}

impl fmt::Display for Blocker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NoSharedMemory => {
                "shared memory requires a cross-origin isolated page: COOP same-origin and COEP require-corp over HTTPS or on localhost"
            }
            Self::NoWorkers => "this thread cannot start Web Workers",
            Self::NoWaitAsync => "the browser does not support Atomics.waitAsync",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSupport {
    pub shared_memory: bool,
    pub workers: bool,
    pub wait_async: bool,
}

impl CpuSupport {
    #[must_use]
    pub const fn blocker(self) -> Option<Blocker> {
        if !self.shared_memory {
            Some(Blocker::NoSharedMemory)
        } else if !self.workers {
            Some(Blocker::NoWorkers)
        } else if !self.wait_async {
            Some(Blocker::NoWaitAsync)
        } else {
            None
        }
    }
}

#[must_use]
pub fn wanted_cpus(wanted: f64) -> u32 {
    let whole = wanted.floor();
    if whole >= 1.0 && whole.is_finite() {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = whole.min(f64::from(u32::MAX)) as u32;
        count
    } else {
        1
    }
}

pub fn plan(wanted: u32, smp_kernel: bool, blocker: impl FnOnce() -> Option<Blocker>) -> CpuPlan {
    let single = |log: Option<String>| CpuPlan { cpus: 1, log };
    if wanted > 1 && !smp_kernel {
        return single(Some(format!(
            "[host] the kernel does not support SMP: {wanted} CPUs requested, 1 CPU used"
        )));
    }
    if !smp_kernel || wanted <= 1 {
        return single(None);
    }
    match blocker() {
        Some(why) => single(Some(format!("[host] cannot start additional CPUs ({why}): 1 CPU used"))),
        None => CpuPlan { cpus: wanted, log: None },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUPPORTED: CpuSupport = CpuSupport { shared_memory: true, workers: true, wait_async: true };

    #[test]
    fn a_fractional_or_missing_count_means_whole_cpus_and_at_least_one() {
        assert_eq!(wanted_cpus(3.9), 3);
        assert_eq!(wanted_cpus(0.2), 1);
        assert_eq!(wanted_cpus(f64::NAN), 1);
        assert_eq!(wanted_cpus(-4.0), 1);
    }

    #[test]
    fn an_smp_kernel_on_a_platform_without_a_blocker_gets_the_cpus_it_asked_for() {
        assert_eq!(plan(4, true, || SUPPORTED.blocker()), CpuPlan { cpus: 4, log: None });
    }

    #[test]
    fn a_kernel_that_is_not_smp_runs_on_one_cpu_and_says_so() {
        let planned = plan(4, false, || None);
        assert_eq!(planned.cpus, 1);
        assert_eq!(
            planned.log.as_deref(),
            Some("[host] the kernel does not support SMP: 4 CPUs requested, 1 CPU used")
        );
        assert_eq!(plan(1, false, || None), CpuPlan { cpus: 1, log: None });
    }

    #[test]
    fn a_blocker_keeps_one_cpu_and_names_the_reason() {
        let blocked = plan(2, true, || Some(Blocker::NoSharedMemory));
        assert_eq!(blocked.cpus, 1);
        assert_eq!(
            blocked.log.as_deref(),
            Some(
                "[host] cannot start additional CPUs (shared memory requires a cross-origin isolated page: COOP same-origin and COEP require-corp over HTTPS or on localhost): 1 CPU used"
            )
        );
    }

    #[test]
    fn the_blocker_is_only_asked_when_more_than_one_cpu_is_wanted() {
        let planned = plan(1, true, || Some(Blocker::NoWorkers));
        assert_eq!(planned, CpuPlan { cpus: 1, log: None });
    }

    #[test]
    fn the_first_missing_capability_is_the_one_named() {
        let none = CpuSupport { shared_memory: false, workers: false, wait_async: false };
        assert_eq!(none.blocker(), Some(Blocker::NoSharedMemory));
        assert_eq!(CpuSupport { shared_memory: true, ..none }.blocker(), Some(Blocker::NoWorkers));
        assert_eq!(CpuSupport { workers: true, ..none }.blocker(), Some(Blocker::NoSharedMemory));
        assert_eq!(
            CpuSupport { shared_memory: true, workers: true, wait_async: false }.blocker(),
            Some(Blocker::NoWaitAsync)
        );
        assert_eq!(SUPPORTED.blocker(), None);
    }

    #[test]
    fn a_blocker_reads_as_the_reason_the_page_showed_before() {
        assert_eq!(Blocker::NoWorkers.to_string(), "this thread cannot start Web Workers");
        assert_eq!(Blocker::NoWaitAsync.to_string(), "the browser does not support Atomics.waitAsync");
    }
}
