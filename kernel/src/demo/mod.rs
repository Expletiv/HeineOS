mod lesson1;
mod lesson10;
mod lesson11;
mod lesson12;
mod lesson2;
mod lesson3;
mod lesson4;
mod lesson5;
mod lesson6;
mod lesson7;
mod lesson9;
pub mod menu;

use crate::process::process;
use crate::thread::scheduler::scheduler;

/// Yield the CPU until the process with the given ID has terminated
/// (i.e., the idle thread has cleaned up its thread and removed the process).
fn wait_for_process(pid: usize) {
    while process::get_app_name(pid).is_some() {
        scheduler().yield_cpu();
    }
}
