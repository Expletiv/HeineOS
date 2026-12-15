/*
 * All system calls are routed here via the IDT syscall handler (interrupt 0x80).
 * The system call number is passed in the rax register and is used as an index into
 * the syscall table to call the corresponding function.
 *
 * Author: Stefan Lankes, RWTH Aachen University
 *         Licensed under the Apache License, Version 2.0 or MIT license, at your option.
 *
 *         Michael Schoettner, Heinrich Heine University Duesseldorf, 2024-10-23
 *         Fabian Ruhland, Heinrich Heine University Duesseldorf, 2025-10-15
 */

use crate::syscall::functions::hello::sys_hello_world;
use crate::syscall::functions::io::{sys_get_key_event, sys_print};
use crate::syscall::functions::process::sys_process_get_id;
use crate::syscall::functions::thread::{
    sys_thread_exit, sys_thread_get_id, sys_thread_wait, sys_thread_yield,
};
use crate::syscall::functions::time::sys_get_system_time;
use core::arch::naked_asm;
use usrlib::user_api::SyscallFunction;

/// Global syscall function table.
static SYSCALL_TABLE: SyscallFunctionTable = SyscallFunctionTable::new();

/// Struct to hold the syscall function pointers.
#[repr(align(64))]
#[repr(C)]
struct SyscallFunctionTable {
    table: [*const u64; SyscallFunction::NumSyscalls as usize],
}

impl SyscallFunctionTable {
    pub const fn new() -> SyscallFunctionTable {
        SyscallFunctionTable {
            table: [
                sys_hello_world as *const u64,
                sys_thread_yield as *const u64,
                sys_thread_wait as *const u64,
                sys_thread_exit as *const u64,
                sys_thread_get_id as *const u64,
                sys_get_system_time as *const u64,
                sys_print as *const u64,
                sys_get_key_event as *const u64,
                sys_process_get_id as * const u64,
            ],
        }
    }
}

unsafe impl Send for SyscallFunctionTable {}
unsafe impl Sync for SyscallFunctionTable {}

/// System call dispatcher.
/// This function is called from the IDT syscall handler (interrupt 0x80).
/// The syscall number is passed in the rax register and is used as an index into
/// the syscall table to call the corresponding function.
/// All registers (except rax) are saved and restored.
/// The syscall function's return value is passed back in rax.
#[unsafe(naked)]
pub extern "C" fn dispatch_syscall() {
    naked_asm!(
        // Save all registers (except rax, which contains the syscall number)
        // The interrupt has already saved RSP, RFLAGS and RIP on the stack
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "push rbx",
        "push rcx",
        "push rdx",
        "push rsi",
        "push rdi",
        "push rbp",

        // Call syscall handler (or syscall_abort for an invalid syscall number)
        "cmp rax, {NUM_SYSCALLS}",
        "jae syscall_abort", // use jae instead of jge because a signed -1 would be allowed as an index into the table
        "call [{SYSCALL_TABLE} + rax * 8]",

        // Restore all registers (except rax)
        "pop rbp",
        "pop rdi",
        "pop rsi",
        "pop rdx",
        "pop rcx",
        "pop rbx",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",

        // Return from interrupt
        "iretq",

        NUM_SYSCALLS = const SyscallFunction::NumSyscalls as usize,
        SYSCALL_TABLE = sym SYSCALL_TABLE
    )
}

/// This function is called if an invalid syscall number is passed.
/// It panics and halts the system.
#[unsafe(no_mangle)]
extern "C" fn syscall_abort() {
    panic!("Invalid syscall number");
}
