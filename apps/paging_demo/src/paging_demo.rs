/*
 * Paging demo (formerly the kernel demo of lesson 11), running as a separate application.
 * The kernel starts this app several times. Each process counts up to its own limit and
 * prints its counter together with the counter's address. Since the counter lives on the
 * user stack and every process has its own address space, all processes show the same
 * virtual address, although the counters are stored in different physical frames.
 */
#![no_std]

use core::panic::PanicInfo;
use core::ptr;
use usrlib::println;
use usrlib::user_api::{usr_process_get_id, usr_thread_exit, usr_thread_yield};

/// Print the counter every `PRINT_INTERVAL` steps.
const PRINT_INTERVAL: usize = 250;

#[unsafe(link_section = ".main")]
#[unsafe(no_mangle)]
fn main() {
    let pid = usr_process_get_id();
    // Let the processes finish at different times: 500, 1000 or 1500 steps
    let limit = 500 * (pid % 3 + 1);
    let mut counter: usize = 0;

    while counter < limit {
        counter += 1;

        if counter % PRINT_INTERVAL == 0 {
            println!(
                "Process [{}]: {} (counter at {:p})",
                pid,
                counter,
                ptr::from_ref(&counter)
            );
        }

        if counter % 10 == 0 {
            usr_thread_yield();
        }
    }

    println!("Process [{}]: done", pid);
    usr_thread_exit();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("{}", info);
    usr_thread_exit();
}
