//! How many times a directory was opened for listing, counted by the kernel.
//!
//! An `inotify` watch on the directory reports `IN_OPEN` with `IN_ISDIR` and no
//! name each time any process opens that directory itself — which is what a
//! listing of it is — and a name for each file opened inside it, which is not.
//! So the count is the kernel's record of what the server actually did rather
//! than a guess at it, without a tracer in front of the server: a journey that
//! counts listings this way needs nothing a bare `just test` does not have.
//!
//! Linux only, and compiled away elsewhere for the reason `cost.rs` gives.

#![cfg(target_os = "linux")]

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// One watch on one directory, counting the opens of that directory itself.
pub struct Listings {
    fd: libc::c_int,
}

impl Listings {
    /// Watch `directory` from now on.
    #[must_use]
    pub fn watch(directory: &Path) -> Self {
        // SAFETY: plain syscalls over a descriptor this value owns and closes.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        assert!(
            fd >= 0,
            "inotify_init1: {}",
            std::io::Error::last_os_error()
        );
        let path = CString::new(directory.as_os_str().as_bytes()).expect("a path with no NUL");
        // SAFETY: `path` is a valid C string and `fd` an inotify descriptor.
        let watch = unsafe { libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN) };
        assert!(
            watch >= 0,
            "inotify_add_watch {}: {}",
            directory.display(),
            std::io::Error::last_os_error()
        );
        Self { fd }
    }

    /// How many times the directory was listed since the last call.
    ///
    /// The kernel queues an event when the open is made, so every listing a
    /// request made is counted once that request has been answered.
    pub fn take(&mut self) -> usize {
        let mut listed = 0;
        let mut buffer = [0_u8; 4096];
        loop {
            // SAFETY: `buffer` is writable for its whole length.
            let read = unsafe { libc::read(self.fd, buffer.as_mut_ptr().cast(), buffer.len()) };
            if read <= 0 {
                break;
            }
            let read = usize::try_from(read).expect("a positive count");
            let mut at = 0;
            let header = std::mem::size_of::<libc::inotify_event>();
            while at + header <= read {
                // SAFETY: the kernel wrote a whole event header at `at`; it is
                // read unaligned because the buffer is a byte array.
                let event: libc::inotify_event =
                    unsafe { std::ptr::read_unaligned(buffer.as_ptr().add(at).cast()) };
                if event.mask & libc::IN_ISDIR != 0 && event.len == 0 {
                    listed += 1;
                }
                at += header + event.len as usize;
            }
        }
        listed
    }
}

impl Drop for Listings {
    fn drop(&mut self) {
        // SAFETY: the descriptor is this value's own.
        unsafe { libc::close(self.fd) };
    }
}
