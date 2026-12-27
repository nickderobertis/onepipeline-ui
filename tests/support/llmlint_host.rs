//! What a server is told of llmlint: a history of its workspace's own, and which of
//! the programs that add to it there are.

use std::path::{Path, PathBuf};

/// Where in its workspace a server here reads llmlint's history from.
const HISTORY: &str = "llmlint/history";
/// Where it would read llmlint-test's.
const SUITES: &str = "llmlint/suites";
/// A program no workspace holds.
const ABSENT: &str = "llmlint/no-such-program";

/// An empty history, with neither a discovery plugin nor a program to ask.
///
/// Every server a journey starts is told this first: without it one would serve the
/// history, and start the plugins, of whoever runs the suite.
pub fn unasked(workspace: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("LLMLINT_HISTORY_DIR", workspace.join(HISTORY)),
        ("LLMLINT_HISTORY_DISCOVERY", PathBuf::from("[]")),
        ("LLMLINT_TEST_HISTORY__DIR", workspace.join(SUITES)),
        ("LLMLINT_TEST_HISTORY__DISCOVERY", PathBuf::from("[]")),
        ("LLMLINT_UI_LLMLINT_TEST", workspace.join(ABSENT)),
        ("LLMLINT_UI_ONEVCS", workspace.join(ABSENT)),
    ]
}
