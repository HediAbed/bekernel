use std::future::Future;

use host_browser::Answer;
use host_core::{DiskSet, Env, OpfsDisk};

const DONE: u32 = 0;

fn persistent_disks(disks: &DiskSet) -> Vec<OpfsDisk> {
    disks.all().iter().filter_map(|disk| disk.persistent().cloned()).collect()
}

pub fn persistent_count(disks: &DiskSet) -> u32 {
    u32::try_from(persistent_disks(disks).len()).unwrap_or(u32::MAX)
}

pub fn settled(env: &Env, disks: &DiskSet, done: Answer) {
    let waiting = persistent_disks(disks);
    env.executor.spawn(async move {
        for disk in waiting {
            disk.settled().await;
        }
        done(DONE, "");
    });
    env.executor.run();
}

pub fn flushed(disks: &DiskSet) -> impl Future<Output = ()> + use<> {
    let marks: Vec<(OpfsDisk, u64)> = persistent_disks(disks)
        .into_iter()
        .map(|disk| {
            let mark = disk.flushes_started();
            (disk, mark)
        })
        .collect();
    async move {
        for (disk, mark) in marks {
            disk.when_flushed(mark).await;
        }
    }
}
