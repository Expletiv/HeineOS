/*
 * Contains a demo for user threads running in their own address spaces.
 * Like the thread demo of lesson 5, but with user threads: each thread counts and prints its counter.
 * The address of the counter is on the thread's user stack, so all threads show the same virtual address.
 */

use crate::device::terminal::terminal;
use crate::syscall::user_api::{usr_thread_get_id, usr_thread_yield};
use crate::thread::scheduler::scheduler;
use crate::thread::thread::Thread;
use core::ptr;

/// Start three user threads, each incrementing a counter and printing it to the terminal.
pub fn paging_demo() {
    println!("Paging Demo:");

    let a = Thread::new_user_thread(thread_entry);
    let b = Thread::new_user_thread(thread_entry);
    let c = Thread::new_user_thread(thread_entry);

    let scheduler = scheduler();
    scheduler.ready(a);
    scheduler.ready(b);
    scheduler.ready(c);
}

/// The function executed by each user thread.
/// It increments a counter and prints it together with the counter's (virtual) address on the user stack.
fn thread_entry() {
    let tid = usr_thread_get_id();
    let mut counter = 1;

    loop {
        match (tid % 3, counter) {
            (0, 501) => {
                return;
            }
            (1, 1001) => {
                return;
            }
            (2, 1501) => {
                return;
            }
            _ => {}
        }

        {
            let mut terminal = terminal().lock();
            terminal.set_pos(8, 8 + (tid % 3) * 2);
            print_terminal!(
                &mut terminal,
                "Thread [{}]: {} (counter at {:p})",
                tid,
                counter,
                ptr::from_ref(&counter)
            );
        }

        if counter % 10 == 0 {
            usr_thread_yield();
        }

        counter += 1;
    }
}
