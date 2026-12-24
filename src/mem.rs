//! Giving memory back to the system. Loading briefly needs a few hundred MB of scratch space (the
//! collision meshes the walls are traced from), but what is kept afterwards is only a few MB.
//! glibc's allocator holds on to freed memory by default, so without this the app would idle at
//! the loading peak.

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod imp {
    unsafe extern "C" {
        fn mallopt(param: i32, value: i32) -> i32;
        fn malloc_trim(pad: usize) -> i32;
    }
    const M_MMAP_THRESHOLD: i32 = -3;

    /// Large blocks (the meshes) get their own mappings, returned to the system as soon as
    /// they're freed. A fixed threshold also stops glibc raising it after the first big frees.
    pub fn tune() {
        unsafe { mallopt(M_MMAP_THRESHOLD, 128 * 1024) };
    }

    /// Hand back what the allocator still holds from loading.
    pub fn release() {
        unsafe { malloc_trim(0) };
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
mod imp {
    pub fn tune() {}
    pub fn release() {}
}

pub use imp::{release, tune};
