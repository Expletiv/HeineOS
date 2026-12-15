/*
 * Contains the entry point for the kernel, as well as all necessary module declarations.
 *
 * Author: Fabian Ruhland, Heinrich Heine University Duesseldorf, 2026-01-07
 * License: GPLv3
 */

#![no_std]
#![feature(abi_x86_interrupt)]
#![feature(c_size_t)]
#![feature(allocator_api)]
// Silence compiler warnings.
// This is done to avoid overwhelming compiler output when building the OS at the beginning.
// As you move on with the course, the warnings for unused functions or parameters will become less relevant,
// as you will be implementing more and more of the kernel. You can delete the following lines to re-enable the warnings.
#![allow(dead_code)]
#![allow(unreachable_code)]
#![allow(unused_variables)]

extern crate alloc;

use crate::allocator::global::init_allocator;
use crate::consts::{HEAP_SIZE, PAGE_SIZE, kernel_end};
use crate::device::framebuffer::Framebuffer;
use crate::device::serial::COM1;
use crate::device::{cpu, keyboard, pic, pit, rtl8139, terminal};
use crate::filesystem::tarfs;
use crate::interrupt::dispatcher;
use crate::logger::Logger;
use crate::paging::frames::{FRAME_ALLOCATOR, PhysAddr};
use crate::paging::pages;
use crate::process::process::{get_address_space, kernel_process_id};
use log::{debug, error, info};
use uefi::boot::MemoryType;
use uefi::mem::memory_map::{MemoryMap, MemoryMapOwned};

#[macro_use]
mod device;
mod allocator;
mod consts;
mod coroutine;
mod demo;
mod filesystem;
mod interrupt;
mod library;
mod logger;
mod multiboot;
mod paging;
mod process;
mod syscall;
mod thread;

unsafe extern "C" {
    fn load_gdt();
}

/// Global logger instance. This instance is initialized at the start of the kernel.
/// After initialization, it is used by the `log` crate to log messages via macros like `info!()` and `error!()`.
static LOGGER: Logger = Logger::new();

#[unsafe(no_mangle)]
/// The kernel entry point.
/// This function is called from `boot.asm` after the bare minimum setup is done.
/// It sets up all necessary kernel components and then starts the scheduler.
pub extern "C" fn main(multiboot_magic: u32, multiboot: &multiboot::BootInfo) -> ! {
    // The first thing to do is to initialize the serial port and logger.
    // Afterward, we can use logging macros like `info!()` and `error!()` and panic messages will also be logged.
    COM1.lock().init();
    if log::set_logger(&LOGGER).is_err() {
        panic!("Failed to initialize logger");
    }
    log::set_max_level(log::LevelFilter::Debug);

    // Check if the bootloader passed the correct multiboot magic number.
    // If not, panic immediately as we cannot rely on the multiboot information.
    if multiboot_magic != multiboot::MULTIBOOT2_MAGIC {
        panic!("Invalid multiboot magic number: {:#x}", multiboot_magic);
    }

    // Initialize the framebuffer. Afterward, we can draw to the screen.
    // We take the framebuffer information the bootloader provided via multiboot.
    let framebuffer_info = multiboot
        .find_tag::<multiboot::FramebufferInfo>(multiboot::TagType::FramebufferInfo)
        .expect("Missing framebuffer info");

    let framebuffer =
        Framebuffer::from_multiboot(framebuffer_info).expect("Failed to initialize framebuffer");

    // Initialize the terminal for text output.
    // The terminal takes ownership of the framebuffer, so we cannot use it directly anymore after this point.
    // If you want to experiment with the framebuffer, do it before this line or comment this line out.
    // However, the `print!()` and `println!()` macros will not work then.
    terminal::init_terminal(framebuffer);

    // Exit UEFI boot services. At this point, the UEFI boot services are still active.
    // By exiting them, the UEFI BIOS frees up resources and hands over full control to the kernel.
    // Furthermore, we get the memory map, which we need to check which memory regions are free to use.
    let memory_map = exit_uefi_boot_services(multiboot);

    // Load the Global Descriptor Table (code in boot.asm)
    unsafe {
        load_gdt();
    }

    // dump_memory_map(&memory_map);
    init_physical_memory_allocator(&memory_map);
    adjust_max_physical_address(&memory_map);

    let heap_start = unsafe {
        FRAME_ALLOCATOR
            .lock()
            .alloc_block(HEAP_SIZE / PAGE_SIZE)
            .unwrap()
    };

    init_allocator(heap_start.raw() as usize, HEAP_SIZE);

    let pml4 =
        unsafe { get_address_space(kernel_process_id()).expect("kernel process not found") };
    unsafe {
        pages::write_cr3(pml4);
    };

    info!("Kernel initialized successfully!");

    // Find initial ramdisk (initrd) in memory
    let initrd = multiboot
        .find_tag::<multiboot::ModuleTag>(multiboot::TagType::Module)
        .expect("Missing initial ramdisk");

    let tarfs_archive =
        tar_no_std::TarArchiveRef::new(initrd.as_slice()).expect("Failed to parse initrd");

    info!("Initializing tarfs filesystem");
    tarfs::init_filesystem(tarfs_archive);

    info!("Initializing interrupt dispatcher");
    dispatcher::init_interrupt_dispatcher();

    info!("Initializing IDT");
    interrupt::idt::idt().load();

    info!("Initializing PIC");
    pic::PIC.lock().init();

    info!("Initializing PIT");
    pit::plugin();

    info!("Initializing keyboard");
    keyboard::plugin();

    info!("Initializing RTL8139");
    rtl8139::plugin();

    pages::plugin();

    info!("Enabling interrupts");
    cpu::enable_int();

    demo::menu::demo_menu();

    // Endless loop, as we cannot return from main().
    #[allow(clippy::empty_loop)]
    loop {}
}

/// Exit UEFI boot services.
/// When the kernel starts, the UEFI boot services are still active.
/// This function exits the UEFI boot services and returns the memory map.
///
/// The memory map contains information about the system memory layout,
/// showing which regions are free, reserved, or used by hardware components.
fn exit_uefi_boot_services(multiboot: &multiboot::BootInfo) -> MemoryMapOwned {
    // Check if the bootloader terminated the EFI boot services.
    // The bootloader provides this information via a multiboot tag.
    // If this tag is not present, the boot services were terminated and we cannot proceed.
    if multiboot
        .find_tag::<multiboot::EfiBootServicesNotTerminatedTag>(
            multiboot::TagType::EfiBootServicesNotTerminated,
        )
        .is_none()
    {
        panic!("EFI boot services were terminated by the bootloader");
    }

    // Retrieve the EFI image handle from the multiboot information.
    // The map_or_else() function takes two closures:
    // The first one is called if the tag is not found, causing a panic.
    // The second one is called if the tag is found, where we set the image handle and system table.
    if let Some(image_handle_tag) = multiboot.find_tag::<multiboot::Efi64BitImageHandleTag>(
        multiboot::TagType::Efi64BitImageHandlePointer,
    ) {
        // The tag is found, we can log the image handle address.
        debug!(
            "EFI image is located at: {:#x}",
            image_handle_tag.as_ptr() as usize
        );

        // We use the `uefi` crate to communicate with the UEFI firmware.
        // For that, we first need to set the EFI image handle and system table pointers in the `uefi` crate.
        unsafe {
            let image_handle = uefi::Handle::from_ptr(image_handle_tag.as_ptr())
                .expect("Failed to get EFI image handle");
            uefi::boot::set_image_handle(image_handle);
        }

        // Now we retrieve the EFI system table pointer from the multiboot information.
        multiboot
            .find_tag::<multiboot::Efi64BitSystemTableTag>(
                multiboot::TagType::Efi64BitSystemTablePointer,
            )
            .map_or_else(
                || {
                    // If the tag is not found, panic with an error message.
                    panic!("Missing EFI system table pointer tag");
                },
                |efi_system_table_tag| {
                    // The tag is found, we can log the system table address and set it in the `uefi` crate.
                    debug!(
                        "EFI system table is located at: {:#x}",
                        efi_system_table_tag.as_ptr() as usize
                    );
                    unsafe {
                        uefi::table::set_system_table(efi_system_table_tag.as_ptr());
                    }
                },
            );
    } else {
        // If the tag is not found, panic with an error message.
        panic!("Missing EFI image handle pointer tag")
    }

    // If we reach this point, both the EFI image handle and system table have been set successfully.
    // We can now exit the UEFI boot services and retrieve the memory map.
    info!("Exiting UEFI boot services...");
    unsafe { uefi::boot::exit_boot_services(None) }
}

/// Initialize the physical memory allocator.
/// This function iterates through the memory map and inserts all available blocks into the page frame allocator.
/// It should only be called once during startup, after the UEFI boot services have been exited.
fn init_physical_memory_allocator(memory_map: &MemoryMapOwned) {
    let kernel_end = kernel_end() as u64;
    let mut allocator = FRAME_ALLOCATOR.lock();

    for entry in memory_map
        .entries()
        .filter(|entry| entry.ty == MemoryType::CONVENTIONAL)
    {
        let mut start = entry.phys_start;
        let mut end = entry.phys_start + entry.page_count * PAGE_SIZE as u64;

        // Check for overlap with kernel memory
        if start < kernel_end {
            start = kernel_end;
            if start >= end {
                continue;
            }
        }

        // Align start and end address to 4096 bytes
        if start % (PAGE_SIZE as u64) != 0 {
            start = (start / (PAGE_SIZE as u64) + 1) * (PAGE_SIZE as u64);
        }
        if !end.is_multiple_of(PAGE_SIZE as u64) {
            end = (end / (PAGE_SIZE as u64)) * (PAGE_SIZE as u64);
        }

        // Insert block into physical memory allocator
        let num_frames = ((end - start) / (PAGE_SIZE as u64)) as usize;
        if num_frames > 0 {
            debug!(
                "Inserting physical memory block (Addr: 0x{:x}, Size: {} frames)",
                start, num_frames
            );
            unsafe {
                allocator.free_block(PhysAddr::new(start), num_frames);
            }
        }
    }
}

const NUM_MEMORY_TYPES: usize = 16;

fn dump_memory_map(memory_map: &MemoryMapOwned) {
    let mut pages_per_type = [0u64; NUM_MEMORY_TYPES];
    let mut pages_unknown = 0u64; // OEM- oder herstellerspezifische Typen
    let mut num_entries = 0usize;

    debug!("===== UEFI Memory Map =====");
    debug!("Start              - Ende                 Seiten  Typ");

    for entry in memory_map.entries() {
        let end = entry.phys_start + entry.page_count * PAGE_SIZE as u64;

        debug!(
            "0x{:016x} - 0x{:016x} {:>8}  {:?}",
            entry.phys_start, end, entry.page_count, entry.ty
        );

        let ty = entry.ty.0 as usize;
        if ty < NUM_MEMORY_TYPES {
            pages_per_type[ty] += entry.page_count;
        } else {
            pages_unknown += entry.page_count;
        }
        num_entries += 1;
    }

    debug!("===== Zusammenfassung ({} Einträge) =====", num_entries);

    let mut total_ram_pages = 0u64;
    for (ty, &pages) in pages_per_type.iter().enumerate() {
        if pages == 0 {
            continue;
        }

        let memory_type = MemoryType(ty as u32);
        // 1 Seite = 4 KiB, also 256 Seiten = 1 MiB
        debug!(
            "{:>8} Seiten = {:>6} KiB = {:>4} MiB  {:?}",
            pages,
            pages * 4,
            pages / 256,
            memory_type
        );

        // MMIO-Bereiche sind kein RAM und zählen nicht zum eingestellten Speicher
        if memory_type != MemoryType::MMIO && memory_type != MemoryType::MMIO_PORT_SPACE {
            total_ram_pages += pages;
        }
    }
    if pages_unknown > 0 {
        debug!("{:>8} Seiten  (unbekannte/OEM-Typen)", pages_unknown);
        total_ram_pages += pages_unknown;
    }

    debug!(
        "Summe aller Einträge ohne MMIO: {} Seiten = {} MiB",
        total_ram_pages,
        total_ram_pages / 256
    );
    debug!("Kernel-Ende (kernel_end): 0x{:x}", kernel_end() as u64);
}

/// There might be memory beyond free RAM, e.g. LOAD_DATA (multiboot info and initrd)
/// We need to adjust `max_phys_addr` in the allocator so kernel mapping includes everything
fn adjust_max_physical_address(memory_map: &MemoryMapOwned) {
    let mut allocator = FRAME_ALLOCATOR.lock();

    // Map all RAM, not only free RAM: multiboot info and initrd live in LOADER_DATA
    let ram_end = memory_map
        .entries()
        .filter(|e| {
            e.ty != MemoryType::MMIO
                && e.ty != MemoryType::MMIO_PORT_SPACE
                && e.ty != MemoryType::RESERVED
        })
        .map(|e| e.phys_start + e.page_count * PAGE_SIZE as u64)
        .max()
        .unwrap_or(0);
    allocator.extend_max_phys_addr(PhysAddr::new(ram_end));

    info!("maxphys-addr = {:?}", allocator.max_phys_addr());
}

#[panic_handler]
/// The panic handler for the kernel.
/// It logs the panic information and enters an infinite loop, halting the system.
fn panic(info: &core::panic::PanicInfo) -> ! {
    error!("Kernel panic: {}", info);
    loop {}
}
