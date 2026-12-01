/*
 * Contains the interface definition for an Interrupt Service Routine (ISR).
 * This must be implemented by a device driver if it needs to handle interrupts.
 * The ISR is registered using the `register()` function in `intdispatcher.rs`.
 *
 * Author: Michael Schoetter, Heinrich Heine University Duesseldorf, 2024-01-21
 *         Fabian Ruhland, Heinrich Heine University Duesseldorf, 2025-10-31
 * License: GPLv3
 */

use crate::consts::PAGE_SIZE;
use crate::library::spinlock::Spinlock as Mutex;
use core::fmt;
use core::ops::{Add, Sub};

pub static FRAME_ALLOCATOR: Mutex<PfListAllocator> = Mutex::new(PfListAllocator::new());

/// Represents a physical address in memory and allows accessing it via pointers.
/// Basic arithmetic operations are implemented for easy address manipulation.
#[derive(Copy, Clone, PartialOrd, PartialEq)]
pub struct PhysAddr(u64);

impl PhysAddr {
    pub fn new(addr: u64) -> Self {
        PhysAddr(addr)
    }

    pub fn raw(&self) -> u64 {
        self.0
    }

    pub fn as_ptr<T>(&self) -> *const T {
        self.0 as *const T
    }

    pub fn as_mut_ptr<T>(&self) -> *mut T {
        self.0 as *mut T
    }
}

impl fmt::Debug for PhysAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Phys(0x{:016x})", self.0)
    }
}

impl From<PhysAddr> for u64 {
    fn from(addr: PhysAddr) -> Self {
        addr.0
    }
}

impl Add<PhysAddr> for PhysAddr {
    type Output = PhysAddr;

    fn add(self, rhs: PhysAddr) -> Self::Output {
        let res = self.0.checked_add(rhs.0).unwrap();
        PhysAddr(res)
    }
}

impl Sub<PhysAddr> for PhysAddr {
    type Output = PhysAddr;

    fn sub(self, rhs: PhysAddr) -> Self::Output {
        let res = self.0.checked_sub(rhs.0).unwrap();
        PhysAddr(res)
    }
}

impl Add<usize> for PhysAddr {
    type Output = PhysAddr;

    fn add(self, rhs: usize) -> Self::Output {
        let res = self.0.checked_add(rhs as u64).unwrap();
        PhysAddr(res)
    }
}

impl Sub<usize> for PhysAddr {
    type Output = PhysAddr;

    fn sub(self, rhs: usize) -> Self::Output {
        let res = self.0.checked_sub(rhs as u64).unwrap();
        PhysAddr(res)
    }
}

impl Add<u64> for PhysAddr {
    type Output = PhysAddr;

    fn add(self, rhs: u64) -> Self::Output {
        let res = self.0.checked_add(rhs).unwrap();
        PhysAddr(res)
    }
}

impl Sub<u64> for PhysAddr {
    type Output = PhysAddr;

    fn sub(self, rhs: u64) -> Self::Output {
        let res = self.0.checked_sub(rhs).unwrap();
        PhysAddr(res)
    }
}

/// A node in the physical frame free list.
/// Contains the size of the free block and a pointer to the next node.
struct PfListNode {
    size: usize,
    next: Option<&'static mut PfListNode>,
}

impl PfListNode {
    const fn new(size: usize) -> Self {
        PfListNode { size, next: None }
    }

    fn start_addr(&self) -> PhysAddr {
        PhysAddr::new(self as *const Self as u64)
    }

    fn end_addr(&self) -> PhysAddr {
        self.start_addr() + self.size
    }
}

/// A physical frame allocator that uses a linked list to manage free memory blocks.
/// Memory blocks are always aligned to PAGE_SIZE (4096 bytes).
pub struct PfListAllocator {
    head: PfListNode,
    max_addr: PhysAddr,
}

impl PfListAllocator {
    /// Create a new empty physical frame list allocator.
    pub const fn new() -> PfListAllocator {
        PfListAllocator {
            head: PfListNode::new(0),
            max_addr: PhysAddr(0),
        }
    }

    /// Get the maximum physical address ever inserted into the allocator via `free_block()`.
    /// It's the first address after the highest frame.
    pub fn max_phys_addr(&self) -> PhysAddr {
        self.max_addr
    }

    /// Raise the upper bound of `max_phys_addr` (e.g. to cover LOADER_DATA regions holding multiboot info and initrd).
    pub fn extend_max_phys_addr(&mut self, addr: PhysAddr) {
        if addr > self.max_addr {
            self.max_addr = addr;
        }
    }

    /// Try to allocate a block of 'num_frames' physical frames.
    /// Returns the starting physical address of the allocated block on success.
    /// If the block is larger than requested,
    /// the remaining part is added back to the free list.
    /// If no suitable block is found, returns None.
    pub unsafe fn alloc_block(&mut self, num_frames: usize) -> Option<PhysAddr> {
        assert!(num_frames > 0);

        let size = num_frames * PAGE_SIZE;
        let block = self.find_free_block(size)?;

        if block.size > size {
            // Block is larger than requested: cutoff the block at the end
            // Insert the rest back into the list
            let start_addr = block.end_addr() - size;

            self.add_free_block(block.start_addr().raw() as usize, block.size - size);

            return Some(start_addr);
        }

        Some(block.start_addr())
    }

    /// Search a free block with the given size and remove it from the list.
    fn find_free_block(&mut self, size: usize) -> Option<&'static mut PfListNode> {
        let mut current = &mut self.head;

        while let Some(ref mut block) = current.next {
            if block.size >= size {
                let next = block.next.take();

                // block is large enough, remove it from the list
                let ret = Some(current.next.take().unwrap());

                // link the previous block to the next block
                current.next = next;

                return ret;
            } else {
                // block too small, try next block
                current = current.next.as_mut().unwrap();
            }
        }

        // no block found
        None
    }

    /// Free a previously allocated block of 'num_frames' physical frames starting at 'addr'.
    /// The address must be aligned to PAGE_SIZE (4096 bytes).
    /// The freed block is merged with adjacent free blocks if possible.
    pub unsafe fn free_block(&mut self, addr: PhysAddr, num_frames: usize) {
        assert!(addr.raw().is_multiple_of(PAGE_SIZE as u64));

        self.extend_max_phys_addr(PhysAddr::new(addr.raw() + (num_frames * PAGE_SIZE) as u64));
        self.add_free_block(addr.raw() as usize, num_frames * PAGE_SIZE);
    }

    /// Sorts the given free memory block 'addr' into the list. Merges with adjacent blocks if possible.
    fn add_free_block(&mut self, addr: usize, size: usize) {
        let node = PfListNode::new(size);
        let node_ptr = addr as *mut PfListNode;

        unsafe {
            node_ptr.write(node);
        }

        let new_node = unsafe { &mut *node_ptr };
        let mut current = &mut self.head;

        // The new node will already have a valid next pointer once the while loop is finished
        while let Some(ref mut next) = current.next {
            // check for overlapping blocks
            if new_node.start_addr() >= next.start_addr() && new_node.start_addr() < next.end_addr()
            {
                panic!(
                    "Double free or overlapping block detected at {:?}",
                    new_node.start_addr()
                );
            }

            // new node comes after current and before next
            if new_node.end_addr() < next.start_addr() {
                new_node.next = current.next.take();
                break;
            }

            // merge the new node with the next node
            if new_node.end_addr() == next.start_addr() {
                unsafe {
                    Self::merge_blocks(new_node, next);
                }
                break;
            }

            // the new node comes after the next node, continue searching
            current = current.next.as_mut().unwrap();
        }

        // Insert the new node after current or merge it with current (only if current != head)
        if current.size > 0 && current.end_addr() == new_node.start_addr() {
            unsafe {
                Self::merge_blocks(current, new_node);
            }
        } else {
            current.next = Some(new_node);
        }
    }

    unsafe fn merge_blocks(prev: &mut PfListNode, next: &mut PfListNode) {
        if prev.end_addr() == next.start_addr() {
            prev.size += (next).size;
            prev.next = (next).next.take();
        } else {
            panic!(
                "Cannot merge blocks at {:?} and {:?}",
                prev.end_addr(),
                next.start_addr()
            );
        }
    }

    /// Print the list of free physical memory.
    pub fn dump_free_list(&self) {
        println!("Free memory blocks:");
        let mut current = &self.head;

        while let Some(ref block) = current.next {
            println!(
                "  {:?} - {:?} ({} frames)",
                block.start_addr(),
                block.end_addr(),
                block.size / PAGE_SIZE
            );

            current = block;
        }
    }

    /// Count the free blocks and free frames in the list. Returns (blocks, frames).
    pub fn free_list_stats(&self) -> (usize, usize) {
        let mut blocks = 0;
        let mut frames = 0;
        let mut current = &self.head;

        while let Some(ref block) = current.next {
            blocks += 1;
            frames += block.size / PAGE_SIZE;

            current = block;
        }

        (blocks, frames)
    }
}
