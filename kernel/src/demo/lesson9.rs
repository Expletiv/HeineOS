/*
 * Contains a demo for testing system calls.
 * The demo itself runs as a separate application (see `apps/syscall_demo`).
 *
 * Author: Fabian Ruhland, Heinrich Heine University Duesseldorf, 2026-05-28
 * License: GPLv3
 */

use crate::demo::wait_for_process;
use crate::thread::scheduler::scheduler;

/// Start the syscall demo app and wait until it has terminated (the user typed 'exit').
pub fn syscall_demo() {
    let pid = scheduler()
        .spawn_process("/apps/syscall_demo")
        .expect("failed to start the syscall demo app");

    wait_for_process(pid);
}
