use std::io;
use std::process::{self, Child};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process_group};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

const INTERRUPTING_SIGNALS: [i32; 2] = [SIGINT, SIGTERM];
const SIGNAL_EXIT_CODE_BASE: i32 = 128;

static LIVE_GROUPS: Mutex<Vec<Pid>> = Mutex::new(Vec::new());

fn live_groups() -> MutexGuard<'static, Vec<Pid>> {
    LIVE_GROUPS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn kill_group(pid: Pid) -> io::Result<()> {
    match kill_process_group(pid, Signal::KILL) {
        Ok(()) | Err(Errno::SRCH) => Ok(()),
        Err(errno) => Err(errno.into()),
    }
}

#[derive(Debug)]
pub struct Group {
    pid: Pid,
}

impl Group {
    pub fn of(child: &Child) -> Self {
        let pid = Pid::from_child(child);
        live_groups().push(pid);
        Self { pid }
    }

    pub fn kill(&self) -> io::Result<()> {
        kill_group(self.pid)
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = kill_group(self.pid);
        live_groups().retain(|pid| *pid != self.pid);
    }
}

fn kill_all(groups: &[Pid]) {
    for pid in groups {
        let _ = kill_group(*pid);
    }
}

pub fn stop_trees_on_interrupt() -> io::Result<()> {
    let mut signals = Signals::new(INTERRUPTING_SIGNALS)?;
    thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            kill_all(&live_groups());
            process::exit(SIGNAL_EXIT_CODE_BASE + signal);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::Command;

    use super::*;

    const SHELL: &str = "sh";
    const LONG_SLEEP: &str = "sleep 30";

    fn grouped_sleeper() -> Child {
        Command::new(SHELL).args(["-c", LONG_SLEEP]).process_group(0).spawn().unwrap()
    }

    #[test]
    fn kills_a_whole_group_on_demand() {
        let mut child = grouped_sleeper();
        let group = Group::of(&child);
        group.kill().unwrap();
        assert_eq!(child.wait().unwrap().signal(), Some(Signal::KILL.as_raw()));
    }

    #[test]
    fn kills_every_group_it_is_given() {
        let mut first = grouped_sleeper();
        let mut second = grouped_sleeper();
        kill_all(&[Pid::from_child(&first), Pid::from_child(&second)]);
        assert_eq!(first.wait().unwrap().signal(), Some(Signal::KILL.as_raw()));
        assert_eq!(second.wait().unwrap().signal(), Some(Signal::KILL.as_raw()));
    }

    #[test]
    fn forgets_a_group_once_it_is_dropped() {
        let mut child = grouped_sleeper();
        let pid = Pid::from_child(&child);
        drop(Group::of(&child));
        assert!(!live_groups().contains(&pid));
        child.wait().unwrap();
    }

    #[test]
    fn accepts_a_group_that_is_already_gone() {
        let mut child = Command::new(SHELL).args(["-c", "exit 0"]).process_group(0).spawn().unwrap();
        let group = Group::of(&child);
        child.wait().unwrap();
        group.kill().unwrap();
    }
}
