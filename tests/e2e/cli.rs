//! The binary's own argument journeys.
//!
//! What `serve` *serves* is `server.rs`; this is everything a user meets before
//! a port is taken — the version, the help, and every argument the process
//! refuses rather than starting on. The exit codes here are the contract
//! AGENTS.md fixes, spelled out as the numbers a shell sees.

use std::process::Command;

use crate::answered::{answer, server_binary};

/// Clap's usage-error status.
const USAGE: i32 = 2;

fn cli() -> Command {
    Command::new(server_binary())
}

#[test]
fn version_reports_the_crate_version() {
    answer(cli().arg("--version"))
        .success()
        .stdout_has(env!("CARGO_PKG_VERSION"))
        .stdout_has("onepipeline-api");
}

#[test]
fn help_documents_the_serve_command() {
    answer(cli().arg("--help"))
        .success()
        .stdout_has("serve")
        .stdout_has("Serve the read API");
}

#[test]
fn removed_driver_commands_are_usage_errors() {
    for command in ["drive", "drive-run"] {
        answer(cli().args([command, "--help"]))
            .code(USAGE)
            .stderr_has(format!("unrecognized subcommand '{command}'"))
            .stderr_has("Usage");
    }
}

#[test]
fn serve_help_documents_its_arguments() {
    answer(cli().args(["serve", "--help"]))
        .success()
        .stdout_has("--runs-root")
        .stdout_has("--bind")
        .stdout_has("--poll-interval-ms")
        .stdout_has("127.0.0.1:8765");
}

#[test]
fn a_bind_something_else_is_holding_is_a_usage_error_that_names_it() {
    let held = std::net::TcpListener::bind("127.0.0.1:0").expect("hold a port");
    let address = held.local_addr().expect("the held address");
    let runs = tempfile::tempdir().expect("temp dir");
    answer(
        cli()
            .args(["serve", "--runs-root"])
            .arg(runs.path())
            .args(["--bind", &address.to_string()]),
    )
    .code(USAGE)
    .stderr_has(format!("cannot bind {address}"))
    .stderr_has("ACTION:");
}

#[test]
fn serve_needs_a_runs_root() {
    answer(cli().arg("serve"))
        .code(USAGE)
        .stderr_has("--runs-root")
        .stderr_has("Usage");
}

/// A poll of no milliseconds is refused rather than corrected: the operator has
/// to learn that the number they typed is not what the stream would do.
#[test]
fn a_poll_of_no_milliseconds_is_a_usage_error() {
    let runs = tempfile::tempdir().expect("temp dir");
    answer(
        cli()
            .args(["serve", "--runs-root"])
            .arg(runs.path())
            .args(["--poll-interval-ms", "0"]),
    )
    .code(USAGE)
    .stderr_has("--poll-interval-ms");
}

#[test]
fn a_runs_root_that_does_not_exist_is_rejected_before_anything_starts() {
    answer(cli().args(["serve", "--runs-root", "/no/such/runs/root"]))
        .code(USAGE)
        .stderr_has("/no/such/runs/root is not a readable directory");
}

#[test]
fn a_runs_root_that_is_a_file_is_rejected() {
    let file = tempfile::NamedTempFile::new().expect("temp file");
    answer(cli().args(["serve", "--runs-root"]).arg(file.path()))
        .code(USAGE)
        // The reason the OS gave, not one this crate guessed: a root that
        // exists but is a file, one whose permissions deny the read, and one
        // that is missing all reach the user as what actually stopped them.
        .stderr_has("is not a readable directory: not a directory");
}

/// A directory that exists but cannot be opened. Unix-only: this is a POSIX
/// permission bit, and Windows denies a directory read through an ACL the same
/// journey cannot set.
#[cfg(unix)]
#[test]
fn a_runs_root_that_cannot_be_read_is_rejected() {
    use std::os::unix::fs::PermissionsExt;

    let runs = tempfile::tempdir().expect("temp dir");
    std::fs::set_permissions(runs.path(), std::fs::Permissions::from_mode(0o000))
        .expect("drop the read bit");
    let assertion = answer(cli().args(["serve", "--runs-root"]).arg(runs.path()));
    // Restored before asserting, so a failure here cannot also leave an
    // unremovable directory behind.
    std::fs::set_permissions(runs.path(), std::fs::Permissions::from_mode(0o700))
        .expect("restore the read bit");
    assertion
        .code(USAGE)
        .stderr_has("is not a readable directory: permission denied");
}

#[test]
fn a_bind_address_is_validated_at_the_edge() {
    let runs = tempfile::tempdir().expect("temp dir");
    answer(
        cli()
            .args(["serve", "--runs-root"])
            .arg(runs.path())
            .args(["--bind", "not-an-address"]),
    )
    .code(USAGE)
    .stderr_has("not-an-address");
}

/// The session the environment names crosses the same boundary the flag does:
/// a value the flag would refuse is a usage error rather than a server acting
/// as nobody, which would be a quiet change of identity.
#[test]
fn a_session_the_environment_names_that_is_not_one_is_a_usage_error() {
    let runs = tempfile::tempdir().expect("temp dir");
    answer(
        cli()
            .args(["serve", "--runs-root"])
            .arg(runs.path())
            .env(onepipeline_ui::cli::SESSION_ENV, "has a space"),
    )
    .code(USAGE)
    .stderr_has("ONEPIPELINE_LAUNCHER_SESSION is not a session id")
    .stderr_has("ACTION:");
}

#[test]
fn a_command_the_cli_does_not_have_is_a_usage_error() {
    answer(cli().arg("browse"))
        .code(USAGE)
        .stderr_has("unrecognized subcommand 'browse'")
        .stderr_has("try '--help'");
}

#[test]
fn no_command_at_all_is_a_usage_error() {
    answer(&mut cli()).code(USAGE).stderr_has("Usage");
}
