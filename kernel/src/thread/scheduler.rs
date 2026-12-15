/*
 * A basic round-robin scheduler for cooperative threads.
 * Priorities are not supported.
 *
 * Author: Michael Schoettner, Heinrich Heine University Duesseldorf, 2023-05-15
 *         Fabian Ruhland, Heinrich Heine University Duesseldorf, 2026-01-15
 * License: GPLv3
 */

use crate::allocator;
use crate::consts::USER_CODE_VIRT_START;
use crate::library::queue::LinkedQueue;
use crate::paging::pages;
use crate::process::process::Process;
use crate::process::{loader, process};
use crate::thread::idle_thread::idle_thread;
use crate::thread::thread::Thread;
use alloc::boxed::Box;
use core::fmt::Display;
use core::{fmt, ptr};
use usrlib::once::Once;
use usrlib::spinlock::Spinlock;

/// Global scheduler instance
static SCHEDULER: Once<Scheduler> = Once::new();

/// Global access to the scheduler.
pub fn scheduler() -> &'static Scheduler {
    SCHEDULER.init(Scheduler::new)
}

/// Unlock the scheduler state.
/// This function is called from assembly code.
/// Usually, the mutex would be unlocked automatically when going out of scope.
/// However, since we switch to a different thread in `yield_cpu()` and `exit()`,
/// the scope is not left and the mutex remains locked.
/// As a workaround, we provide this function to unlock the scheduler manually.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn unlock_scheduler() {
    unsafe {
        scheduler().state.force_unlock();
    }
}

/// The state of the scheduler.
/// It contains the active thread and the ready queue with all other threads.
/// The state is contained in its own struct so that it can be locked via a mutex.
struct SchedulerState {
    active_thread: Option<Box<Thread>>,
    ready_queue: LinkedQueue<Box<Thread>>,
    terminated_threads: LinkedQueue<Box<Thread>>,
    initialized: bool,
}

/// Represents the scheduler.
/// It is round-robin-based and uses a queue to manage the threads.
pub struct Scheduler {
    state: Spinlock<SchedulerState>,
}

impl Scheduler {
    /// Create a new scheduler instance with an empty ready queue
    /// and an idle thread as the active thread.
    pub fn new() -> Self {
        let state = SchedulerState {
            active_thread: Some(Thread::new_kernel_thread(idle_thread)),
            ready_queue: LinkedQueue::new(),
            terminated_threads: LinkedQueue::new(),
            initialized: false,
        };

        Scheduler {
            state: Spinlock::new(state),
        }
    }

    /// Get the ID of the currently active process.
    pub fn get_active_pid(&self) -> usize {
        let state = self.state.lock();

        state.active_thread.as_ref().unwrap().process_id()
    }

    /// Get the ID of the currently active thread.
    pub fn get_active_tid(&self) -> usize {
        let state = self.state.lock();

        state.active_thread.as_ref().unwrap().id()
    }

    /// Start the scheduler.
    /// This function must only be called once.
    pub fn schedule(&self) {
        let mut state = self.state.lock();
        state.initialized = true;

        // The active thread is never None, since we must at least have the idle thread.
        state.active_thread.as_mut().unwrap().start();
    }

    /// Create a new process that runs the given application. Returns its PID.
    pub fn spawn_process(&self, app_path: &str) -> Option<usize> {
        let (phys_addr, num_frames) = loader::load_app(app_path);

        // Set the entry function to `USER_CODE_VIRT_START`
        let entry = unsafe { core::mem::transmute(USER_CODE_VIRT_START as *const u8) };

        let process = Process::new(app_path);
        let pt = unsafe { process.address_space() };
        unsafe { pages::map_user_code(pt, phys_addr, num_frames) };
        let pid = process.id();

        process::add_process(process);

        let thread = Thread::new_user_thread(entry, pid);

        self.ready(thread);
        Some(pid)
    }

    /// Register a new thread in the ready queue.
    pub fn ready(&self, thread: Box<Thread>) {
        let mut state = self.state.lock();

        state.ready_queue.enqueue(thread);
    }

    /// Terminate the current (calling) thread and switch to the next one.
    pub fn exit(&self) {
        let mut state = self.state.lock();

        // The active thread is never None, since we must at least have the idle thread.
        let mut current = state.active_thread.take().unwrap();
        let current_ptr = ptr::from_mut(current.as_mut());

        // The idle thread never exits, so there must be at least one thread in the queue.
        let next = state.ready_queue.dequeue().unwrap();

        // Set the dequeued thread as the active thread,
        // overwriting the current one, which we want to exit.
        state.active_thread = Some(next);
        state.terminated_threads.enqueue(current);

        unsafe {
            // Switch to the next thread.
            // `current` still contains the old thread we want to exit,
            // while `state.active_thread` contains the next one.
            Thread::switch(current_ptr, state.active_thread.as_mut().unwrap().as_mut());
        }
    }

    pub fn cleanup_terminated_threads(&self) {
        loop {
            // Take one terminated thread out of the queue, but release the scheduler lock before
            // removing its process: if a preempted thread holds the process lock, it must still be
            // possible to switch back to it, otherwise we would spin forever.
            let thread = {
                let Some(mut state) = self.state.try_lock() else {
                    return;
                };
                state.terminated_threads.dequeue()
            };

            let Some(thread) = thread else {
                return;
            };

            // Remove the process if it is not the kernel process
            if thread.process_id() != process::kernel_process_id() {
                process::remove_process(thread.process_id());
            }

            // The thread (and its kernel stack) is dropped here
        }
    }

    /// Yield the CPU and switch to the next thread in the ready queue.
    pub fn yield_cpu(&self) {
        let Some(mut state) = self.state.try_lock() else {
            return;
        };

        // If the scheduler is not initialized, we cannot yield the CPU
        if !state.initialized {
            return;
        }

        // If the allocator is locked, we cannot modify the ready queue
        if allocator::global::is_allocator_locked() {
            return;
        }

        // Continue if there is no other thread in the queue
        let Some(next) = state.ready_queue.dequeue() else {
            return;
        };

        let mut current = state.active_thread.take().unwrap();
        let current_ptr = ptr::from_mut(current.as_mut());

        state.active_thread = Some(next);
        state.ready_queue.enqueue(current);

        unsafe {
            Thread::switch(current_ptr, state.active_thread.as_mut().unwrap().as_mut());
        }
    }

    /// Kill the thread with the given ID by removing it from the ready queue.
    pub fn kill(&self, to_kill_id: usize) {
        let mut state = self.state.lock();

        state.ready_queue.remove(|thread| thread.id() == to_kill_id);
    }
}

impl Display for Scheduler {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let state = self.state.lock();
        let active = state.active_thread.as_ref().unwrap();

        write!(f, "active: {}, ready: {}", active, state.ready_queue)
    }
}
