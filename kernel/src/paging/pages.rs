/*
 * Contains the interface definition for an Interrupt Service Routine (ISR).
 * This must be implemented by a device driver if it needs to handle interrupts.
 * The ISR is registered using the `register()` function in `intdispatcher.rs`.
 *
 * Author: Michael Schoetter, Heinrich Heine University Duesseldorf, 2024-01-24
 *         Fabian Ruhland, Heinrich Heine University Duesseldorf, 2026-05-27
 * License: GPLv3
 */
use crate::allocator::noop::NoOpAllocator;
use crate::consts::{PAGE_SIZE, STACK_SIZE, USER_CODE_VIRT_START, USER_STACK_VIRT_START};
use crate::device::terminal::framebuffer;
use crate::interrupt::dispatcher::{IntVectors, InterruptVector};
use crate::interrupt::isr::ISR;
use crate::paging::frames::{FRAME_ALLOCATOR, PhysAddr};
use alloc::boxed::Box;
use alloc::vec::Vec;
use bitflags::bitflags;
use core::arch::asm;
use core::{fmt, ptr};
use usrlib::once::Once;

/// Global reference to kernel page tables.
/// These are initialized once during boot and remain valid as long as the operating system runs.
static KERNEL_PAGE_TABLES: Once<&'static mut PageTable> = Once::new();

/// Get a reference to the kernel page tables.
/// During the first call to this function, the pages tables are created and initialized.
/// CAUTION: This means, that this function should only be called
///          after the page frame allocator has been initialized.
pub fn kernel_page_tables() -> &'static mut PageTable {
    KERNEL_PAGE_TABLES.init(|| create_kernel_mapping());

    // This is somewhat tricky:
    // The `Once` stores a mutable reference to the page tables and hands out a const reference to this mutable reference.
    // We need to convert the const reference to a mutable one, by calling `get_mut()`.
    unsafe { KERNEL_PAGE_TABLES.get_mut().unwrap() }
}

/// Number of entries in a page table.
const PAGE_TABLE_ENTRIES: usize = 512;

bitflags! {
    #[derive(Debug, Clone, Copy)]
    /// Flags for a page table entry.
    pub struct PageFlags: u64 {
        const PRESENT = 1 << 0;
        const WRITEABLE = 1 << 1;
        const USER_ACCESSIBLE = 1 << 2;
        const WRITE_THROUGH = 1 << 3;
        const CACHE_DISABLE = 1 << 4;
        const ACCESSED = 1 << 5;
        const DIRTY = 1 << 6;
        const HUGE_PAGE = 1 << 7;
        const GLOBAL = 1 << 8;
    }
}

impl PageFlags {
    /// Flags used for page table entries referring to kernel memory (i.e., not accessible from user space).
    fn kernel_flags() -> Self {
        PageFlags::PRESENT | PageFlags::WRITEABLE | PageFlags::USER_ACCESSIBLE
    }

    /// Flags used for page table entries referring to user space memory (e.g., user stack, application code).
    fn user_flags() -> Self {
        PageFlags::PRESENT | PageFlags::WRITEABLE | PageFlags::USER_ACCESSIBLE
    }
}

#[repr(transparent)]
#[derive(Copy, Clone)]
/// Represents an entry inside a page table.
/// Each page table is made up of 512 of these 64-bit wide entries.
pub struct PageTableEntry(u64);

impl PageTableEntry {
    /// Create a new page table entry from the given physical address and flags
    fn new(addr: PhysAddr, flags: PageFlags) -> Self {
        let addr: u64 = addr.into();
        assert_eq!(
            addr & !0x000f_ffff_ffff_f000,
            0,
            "invalid physical address for a page table entry: {addr:#x}"
        );

        Self(addr | flags.bits())
    }

    /// Overwrite the physical address and flags of the page table entry
    pub fn set(&mut self, addr: PhysAddr, flags: PageFlags) {
        *self = PageTableEntry::new(addr, flags);
    }

    /// Get the physical address that the page table entry refers to
    pub fn addr(&self) -> PhysAddr {
        PhysAddr::new(self.0 & 0x000f_ffff_ffff_f000)
    }

    /// Get the flags of the page table entry
    pub fn flags(&self) -> PageFlags {
        PageFlags::from_bits_truncate(self.0)
    }
}

impl fmt::Debug for PageTableEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[addr={:?}, flags={:?}]", self.addr(), self.flags())
    }
}

#[repr(transparent)]
/// A page table made up of 512 entries.
pub struct PageTable {
    entries: [PageTableEntry; PAGE_TABLE_ENTRIES],
}

impl PageTable {
    /// Create a page table by allocating a 4 KiB page frame.
    /// A page frame is exactly the size of a page table (512 entries * 64 byte = 4096 byte = 4 KiB).
    /// The address of the page frame is converted to a `PageTable` reference and returned.
    /// CAUTION: Page tables are not dropped automatically.
    fn new<'a>() -> Option<&'a mut PageTable> {
        let table = unsafe {
            FRAME_ALLOCATOR
                .lock()
                .alloc_block(1)?
                .as_mut_ptr::<PageTable>()
                .as_mut()?
        };

        table.entries.fill(PageTableEntry(0));

        Some(table)
    }

    /// Get the start address of this page table.
    pub fn as_phys_addr(&self) -> PhysAddr {
        PhysAddr::new(ptr::from_ref(self) as u64)
    }

    /// Recursive function to map memory inside a virtual address space.
    /// If kernel is `true`, an identity mapping of `virt_addr` is created (virtual address = physical address).
    /// This is used to map the kernel (and physical memory) into an address space.
    /// If kernel is `false`, new page frames are allocated and mapped to `virt_addr`.
    /// The `level` should start at 4 and is decreased with each recursion until the last page table level is reached.
    /// Missing page tables are allocated as needed.
    fn map(
        &mut self,
        virt_addr: u64,
        num_pages: usize,
        level: usize,
        kernel: bool,
        device: bool,
        phys_addr: Option<PhysAddr> // Physical address of already allocated frames by the caller
    ) -> usize {
        assert!(level > 0 && level <= 4, "invalid level {level} given");
        assert!(
            virt_addr.is_multiple_of(PAGE_SIZE as u64),
            "virtual address {virt_addr:#x} is not aligned"
        );

        let mut addr = virt_addr;
        let mut phys_addr = phys_addr;
        let mut mapped = 0;

        // Shifts the virt_addr to get the index into the page table
        let shift = 12 + (level - 1) * 9;
        let index = ((addr >> shift) & 0x1FF) as usize;

        let mut flags = if kernel {
            PageFlags::kernel_flags()
        } else {
            PageFlags::user_flags()
        };

        // disable cache for entries in the lowest level if device == true
        if device && level == 1 {
            flags |= PageFlags::CACHE_DISABLE;
        }

        for entry in self.entries.iter_mut().skip(index) {
            if mapped == num_pages {
                break;
            };

            let entry_addr;

            // check whether the entry is present
            if entry.flags().contains(PageFlags::PRESENT) {
                entry_addr = entry.addr();

                if level > 1 {
                    // Update the entry's flags only if it refers to a page table and not a
                    // page frame (page tables can have kernel and user pages)
                    entry.set(entry_addr, entry.flags() | flags);
                }
            } else {
                if kernel && level == 1 {
                    entry_addr = PhysAddr::new(addr);
                } else if level == 1 && let Some(phys_addr) = phys_addr {
                    // Use the provided frames by the caller at the given address (only on the lowest level)
                    entry_addr = phys_addr
                } else {
                    // Only allocate a new page if a page frame is needed or we are not on level 1
                    // doing a 1:1 mapping (kernel = true)
                    // PageTable::new allocates a new page frame
                    let frame = PageTable::new().expect("page frame cannot be allocated");

                    entry_addr = frame.as_phys_addr();
                }

                entry.set(entry_addr, flags);
            }

            if level == 1 {
                mapped += 1;
                addr += PAGE_SIZE as u64;
                phys_addr = phys_addr.map(|p| p + PAGE_SIZE);
            } else {
                // entry_addr refers to a page table
                let page_table = unsafe { entry_addr.as_mut_ptr::<PageTable>().as_mut() }.unwrap();

                let n_mapped = page_table.map(addr, num_pages - mapped, level - 1, kernel, device, phys_addr);
                mapped += n_mapped;
                addr += (n_mapped * PAGE_SIZE) as u64;
                phys_addr = phys_addr.map(|p| p + n_mapped * PAGE_SIZE);
            }
        }

        mapped
    }
}

/// Read the CR3 register and return a reference to the currently active page map level 4 (PML4).
pub fn read_cr3() -> &'static mut PageTable {
    let value: u64;
    unsafe { asm!("mov {}, cr3", out(reg) value) }

    unsafe {
        PhysAddr::new(value & 0xffff_ffff_ffff_f000)
            .as_mut_ptr::<PageTable>()
            .as_mut()
            .unwrap()
    }
}

/// Load the given page map level 4 (PML4) into the CR3 register.
pub unsafe fn write_cr3(pml4: &PageTable) {
    let addr: u64 = ptr::from_ref(pml4) as u64;
    unsafe {
        asm!("mov cr3, {}", in(reg) addr);
    }
}

/// Create a new Page Map Level 4 (PML4) and initialize it with a mapping of the full physical memory.
/// CAUTION: This only maps real physical memory. Device memory like the framebuffer must be mapped manually afterward.
pub fn create_kernel_mapping() -> &'static mut PageTable {
    let max_phys_addr = FRAME_ALLOCATOR.lock().max_phys_addr();
    let num_pages = (max_phys_addr.raw() as usize).div_ceil(PAGE_SIZE);

    let pml4 = PageTable::new().expect("Failed to allocate frame for PML4!");
    // Do not map the first page due to null pointer bugs
    pml4.map(PAGE_SIZE as u64, num_pages - 1, 4, true, false, None);

    pml4
}

/// Create a new Page Map Level 4 (PML4) and initialize it with a mapping of the full physical memory.
/// Copies all the entries of the kernel page table (which has to be initialized first)
pub fn create_user_mapping() -> &'static mut PageTable {
    let pml4 = PageTable::new().expect("failed to allocate frame for PML4");
    pml4.entries.copy_from_slice(&kernel_page_tables().entries);

    pml4
}

/// Create an identity (1:1) mapping for the framebuffer in the given virtual address space.
pub unsafe fn map_framebuffer(pml4_table: &mut PageTable) {
    let framebuffer = framebuffer().lock();
    let num_pages = framebuffer.size_in_bytes().div_ceil(PAGE_SIZE);

    pml4_table.map(framebuffer.address(), num_pages, 4, true, true, None);
}

/// Create a mapping for the user stack in the given virtual address space.
/// The stack is mapped to the address range [USER_STACK_VIRT_START, USER_STACK_VIRT_END).
/// Physical page frames for the stack are automatically allocated.
pub unsafe fn map_user_stack(pml4_table: &mut PageTable) -> Vec<u64, NoOpAllocator> {
    let stack_size = STACK_SIZE / size_of::<u64>();

    let num_pages = STACK_SIZE.div_ceil(PAGE_SIZE);
    pml4_table.map(USER_STACK_VIRT_START as u64, num_pages, 4, false, false, None);

    unsafe {
        Vec::<u64, NoOpAllocator>::from_raw_parts_in(
            USER_STACK_VIRT_START as *mut u64,
            stack_size,
            stack_size,
            NoOpAllocator::new(),
        )
    }
}

pub unsafe fn map_user_code(pml4_table: &mut PageTable, code_start: PhysAddr, num_frames: usize) {
    pml4_table.map(USER_CODE_VIRT_START as u64, num_frames, 4, false, false, Some(code_start));
}

struct PageFaultISR;

impl ISR for PageFaultISR {
    fn trigger(&self) {
        let value: u64;
        unsafe { asm!("mov {}, cr2", out(reg) value) }

        panic!("Read CR2 on page fault: {:#x}", value)
    }
}

pub fn plugin() {
    IntVectors::register(InterruptVector::PageFault, Box::new(PageFaultISR));
}
