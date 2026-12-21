//! Memory housekeeping.

/// Give freed heap pages back to the OS. glibc keeps them for reuse, so after a burst (indexing,
/// parsing a workbook) the process would otherwise stay near its peak size. It walks the whole
/// heap: call it after big jobs, not per request.
pub fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim has no preconditions and may be called from any thread.
    unsafe {
        libc::malloc_trim(0);
    }
}
