/*
 * Contains a demo for physical memory allocations.
 *
 * Author: Fabian Ruhland, Heinrich Heine University Duesseldorf, 2026-03-06
 * License: GPLv3
 */

use crate::consts::PAGE_SIZE;
use crate::library::input;
use crate::paging::frames::{FRAME_ALLOCATOR, PhysAddr};

pub fn page_frame_demo() {
    let (initial_blocks, initial_frames) = stats();

    dump_free_list("1. INITIAL FREE LIST");

    let a = alloc(1);
    let b = alloc(2);
    let c = alloc(4);
    println!(
        "\na: {:?} (1 frame)\nb: {:?} (2 frames)\nc: {:?} (4 frames)",
        a, b, c
    );

    dump_free_list("2. AFTER ALLOCATING a, b, c");

    // Write a pattern into frame a and read it back
    unsafe {
        a.as_mut_ptr::<u8>().write_bytes(0xAB, PAGE_SIZE);
        for i in 0..PAGE_SIZE {
            assert_eq!(*a.as_ptr::<u8>().add(i), 0xAB);
        }
    }
    println!("\nWrote and read back 0xAB in frame a");

    free(a, 1);
    dump_free_list("3. AFTER FREEING a");

    free(c, 4);
    dump_free_list("4. AFTER FREEING c");

    free(b, 2);
    dump_free_list("5. AFTER FREEING b");

    // Uncomment to check the double free detection (panics and halts the kernel):
    // let d = alloc(1);
    // free(d, 1);
    // free(d, 1);

    println!("\nAll page frame tests passed");
}

fn alloc(num_frames: usize) -> PhysAddr {
    unsafe { FRAME_ALLOCATOR.lock().alloc_block(num_frames) }.expect("Out of physical memory")
}

fn free(addr: PhysAddr, num_frames: usize) {
    unsafe { FRAME_ALLOCATOR.lock().free_block(addr, num_frames) }
}

fn stats() -> (usize, usize) {
    FRAME_ALLOCATOR.lock().free_list_stats()
}

/// Wait for 'Enter', then print the given title and the free list.
fn dump_free_list(title: &str) {
    println!("\nPress 'Enter' to show: {}", title);
    input::wait_for_return();

    println!("\n--- {} ---", title);
    FRAME_ALLOCATOR.lock().dump_free_list();
}
