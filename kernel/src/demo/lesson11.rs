/*
 * Contains a demo for processes running in their own address spaces.
 * The same app (see `apps/paging_demo`) is started three times. Each process counts and prints its counter.
 * The counter is on the process's user stack, so all processes show the same virtual address.
 */

use crate::demo::wait_for_process;
use crate::thread::scheduler::scheduler;

/// Start three processes of the paging demo app and wait until all of them have terminated.
pub fn paging_demo() {
    println!("Paging Demo:\n");

    let scheduler = scheduler();
    let pids = [0, 1, 2].map(|_| {
        scheduler
            .spawn_process("/apps/paging_demo")
            .expect("failed to start the paging demo app")
    });

    for pid in pids {
        wait_for_process(pid);
    }
}
