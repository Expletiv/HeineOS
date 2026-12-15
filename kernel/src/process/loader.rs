use core::slice;

use crate::{
    consts::PAGE_SIZE,
    filesystem::tarfs::filesystem,
    paging::frames::{FRAME_ALLOCATOR, PhysAddr},
};

/// Read the application at the given path from the filesystem.
/// The application is loaded into physical memory, and the address and number of frames are returned.
/// Memory is allocated using the physical page frame allocator and must be freed manually by the caller.
pub fn load_app(app_path: &str) -> (PhysAddr, usize) {
    let fs = filesystem();

    let handle = fs.open(app_path).expect("app not found");

    // size of the binary in bytes
    let size = fs.size(handle).expect("invalid handle");
    let num_frames = size.div_ceil(PAGE_SIZE);

    let phys_addr =
        unsafe { FRAME_ALLOCATOR.lock().alloc_block(num_frames) }.expect("frame allocation failed");
    let buffer = unsafe { slice::from_raw_parts_mut(phys_addr.as_mut_ptr::<u8>(), size) };

    fs.read(handle, buffer).expect("invalid handle");
    fs.close(handle);

    // fill the unused space of the last page with zeros
    let unused = unsafe {
        slice::from_raw_parts_mut(
            (phys_addr + size).as_mut_ptr::<u8>(),
            num_frames * PAGE_SIZE - size,
        )
    };
    unused.fill(0);

    (phys_addr, num_frames)
}
