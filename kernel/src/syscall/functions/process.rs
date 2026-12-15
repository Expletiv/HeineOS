use crate::thread::scheduler::scheduler;

pub extern "C" fn sys_process_get_id() -> u64 {
    scheduler().get_active_pid() as u64
}
