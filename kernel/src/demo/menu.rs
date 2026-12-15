use crate::demo::{
    lesson1, lesson2, lesson4, lesson5, lesson6, lesson7, lesson8, lesson9, lesson10, lesson11, lesson12,
};
use crate::device::terminal::{framebuffer, terminal};
use crate::library::bitmap::Bitmap;
use crate::library::input;
use crate::library::input::read_char;
use crate::thread::scheduler::scheduler;
use crate::thread::thread::Thread;
use core::sync::atomic::Ordering;

pub fn demo_menu() {
    let scheduler = scheduler();
    let demo_thread = Thread::new_kernel_thread(demo_loop);
    scheduler.ready(demo_thread);
    scheduler.schedule();
}

fn demo_loop() {
    loop {
        terminal().lock().clear();
        println!("Demo Menu:\n");

        println!("1. Text Demo");
        println!("2. Keyboard Demo");
        println!("3. Heap Demo");
        println!("4. Speaker Demo");
        println!("5. Coroutine Demo");
        println!("6. Thread Demo");
        println!("7. Peanut GB Demo");
        println!("8. Print PCI Devices");
        println!("9. RTL8139 Demo");
        println!("a. User & Kernel Thread Demo");
        println!("b. Sycall Demo");
        println!("c. Page Frame Demo");
        println!("d. Paging Demo");
        println!("e. User Process Demo");

        let bitmap = Bitmap::read_from_file("heine.bmp");
        match bitmap {
            Ok(Some(bitmap)) => {
                framebuffer().lock().draw_bitmap(&bitmap, 280, 164);
            }
            Ok(None) => println!("Invalid or unsupported BMP file"),
            Err(_) => println!("Error reading BMP file"),
        }

        let c = read_char();

        match c {
            '1'..='9' => {
                terminal().lock().clear();

                match c {
                    '1' => lesson1::text_demo(),
                    '2' => lesson1::keyboard_demo(),
                    '3' => lesson2::heap_demo(),
                    '4' => lesson2::speaker_demo(),
                    '5' => lesson4::coroutine_demo(),
                    '6' => lesson5::thread_demo(),
                    '7' => lesson6::peanut_gb::play("/roms/2048.gb"),
                    '8' => lesson7::print_pci_devices(),
                    '9' => lesson7::rtl8139_demo(),
                    _ => {}
                }

                println!("\nPress 'Enter' to return to the demo selector.");
                input::wait_for_return();

                if c == '9' {
                    lesson7::DEMO_RUNNING.store(false, Ordering::Relaxed);
                }
            }
            'a'..='e' => {
                terminal().lock().clear();

                match c {
                    'a' => lesson8::user_thread_demo(),
                    'b' => lesson9::syscall_demo(),
                    'c' => lesson10::page_frame_demo(),
                    'd' => lesson11::paging_demo(),
                    'e' => lesson12::user_process_demo(),
                    _ => {}
                }

                println!("\nPress 'Enter' to return to the demo selector.");
                input::wait_for_return();
            }
            _ => {
                continue;
            }
        }
    }
}
