/*
 * System call demo (formerly the kernel demo of lesson 9), running as a separate application.
 * Reads a line from the keyboard and, once 'Enter' is pressed, prints it together with the system time.
 * Typing 'exit' terminates the application.
 *
 * Applications have no heap, so the input is collected in a fixed-size buffer on the stack.
 */
#![no_std]

use core::panic::PanicInfo;
use usrlib::user_api::{
    usr_get_key_event, usr_get_system_time, usr_hello_world, usr_print, usr_process_get_id,
    usr_thread_exit, usr_thread_get_id, usr_thread_wait,
};
use usrlib::{print, println};

/// Maximum number of bytes per input line. Further characters are ignored.
const MAX_INPUT: usize = 64;

#[unsafe(link_section = ".main")]
#[unsafe(no_mangle)]
fn main() {
    usr_hello_world();

    usr_print(
        "System Call Demo: Type something and press enter to see the output.\nType 'exit' to exit the app.\n\n",
    );
    println!(
        "Process ID: {}, Thread ID: {}\n",
        usr_process_get_id(),
        usr_thread_get_id()
    );

    let mut buffer = [0u8; MAX_INPUT];

    loop {
        let len = read_line(&mut buffer);
        let input = core::str::from_utf8(&buffer[..len]).unwrap_or("<invalid input>");

        if input == "exit" {
            break;
        }

        println!("You typed: '{}'", input);
        println!("System time: {}s\n", usr_get_system_time() / 1000);
    }

    usr_thread_exit();
}

/// Read characters into `buffer` until 'Enter' is pressed and echo them.
/// Returns the number of bytes written to `buffer`.
fn read_line(buffer: &mut [u8]) -> usize {
    let mut len = 0;

    loop {
        let c = read_char();
        if c == '\r' || c == '\n' {
            // usrlib's println! needs a format string, so print the newline directly
            print!("\n");
            return len;
        }

        // Only store characters that still fit completely into the buffer
        if len + c.len_utf8() <= buffer.len() {
            c.encode_utf8(&mut buffer[len..]);
            len += c.len_utf8();
            print!("{}", c);
        }
    }
}

/// Wait for the next key press with an ASCII representation.
fn read_char() -> char {
    loop {
        if let Some(key) = usr_get_key_event()
            && key.pressed()
            && let Some(c) = key.ascii()
        {
            return c;
        }

        usr_thread_wait(100);
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("{}", info);
    usr_thread_exit();
}
