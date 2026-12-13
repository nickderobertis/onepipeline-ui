//! Count individual directory opens in strace's syscall record. Unlike inotify,
//! consecutive opens cannot coalesce, even while both descriptors remain open.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};

use crate::cost_support::{Reach, Watch};

/// A directory's opens by this test and every child it starts after the watch.
/// Install before starting the server, so the tracer follows its threads too.
pub struct Listings {
    trace: Option<Watch>,
    directory: PathBuf,
    taken: usize,
}

impl Listings {
    /// Watch `directory` from now on, through individual kernel syscalls.
    #[must_use]
    pub fn watch(directory: &Path) -> Self {
        Self {
            trace: Some(Watch::this_process()),
            directory: directory.to_path_buf(),
            taken: 0,
        }
    }

    /// Directory opens completed since the last call. Call after the request
    /// returns: its syscalls are then already recorded, without a timing wait.
    pub fn take(&mut self) -> usize {
        let total = self
            .trace
            .as_ref()
            .expect("an active watch")
            .accesses_so_far()
            .iter()
            .filter(|access| access.kind == Reach::Open && access.path == self.directory)
            .count();
        let newly_listed = total.checked_sub(self.taken).expect("the trace only grows");
        self.taken = total;
        newly_listed
    }
}

impl Drop for Listings {
    fn drop(&mut self) {
        if let Some(trace) = self.trace.take() {
            trace.finish();
        }
    }
}
