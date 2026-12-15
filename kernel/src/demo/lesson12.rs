use crate::thread::scheduler::scheduler;

pub fn user_process_demo() {
    let scheduler = scheduler();
    scheduler.spawn_process("/apps/hello");
}
