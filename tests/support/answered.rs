//! The built server's command, and what one run of it answered.
//!
//! Over `std::process` rather than `assert_cmd` and `predicates`: their dependencies
//! turn on features the server's own build of the same crates leaves off, and cargo
//! then compiles the engine a second time for the tests
//! (docs/linux-cold-cache-timing.md).

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a command that is to answer and exit may take. One that serves instead
/// of refusing is stopped here, as a failed journey rather than a hung suite.
const PATIENCE: Duration = Duration::from_secs(30);

/// The `onepipeline-api` this suite was built beside.
pub fn server_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_onepipeline-api"))
}

/// What a command answered, each expectation failing with the whole of it.
#[derive(Debug)]
pub struct Answer {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Answer {
    pub fn success(self) -> Self {
        self.code(0)
    }

    pub fn code(self, expected: i32) -> Self {
        assert_eq!(self.code, Some(expected), "the exit code of {self:#?}");
        self
    }

    pub fn stdout_has(self, text: impl AsRef<str>) -> Self {
        let text = text.as_ref();
        assert!(
            self.stdout.contains(text),
            "no {text:?} on the stdout of {self:#?}"
        );
        self
    }

    pub fn stderr_has(self, text: impl AsRef<str>) -> Self {
        let text = text.as_ref();
        assert!(
            self.stderr.contains(text),
            "no {text:?} on the stderr of {self:#?}"
        );
        self
    }

    pub fn stdout_is_empty(self) -> Self {
        assert!(self.stdout.is_empty(), "nothing on the stdout of {self:#?}");
        self
    }
}

/// Run `command` to its end, with nothing on its standard input.
pub fn answer(command: &mut Command) -> Answer {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{command:?} did not start: {error}"));
    // Read as it is written, so a command that fills a pipe is not left waiting on it.
    let stdout = read(child.stdout.take().expect("a pipe"));
    let stderr = read(child.stderr.take().expect("a pipe"));
    let deadline = Instant::now() + PATIENCE;
    let status = loop {
        if let Some(status) = child.try_wait().expect("the command is waited for") {
            break Some(status);
        }
        if Instant::now() >= deadline {
            child.kill().expect("the command is stopped");
            child.wait().expect("the stopped command is waited for");
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let answer = Answer {
        code: status.and_then(|status| status.code()),
        stdout: stdout.join().expect("stdout is read"),
        stderr: stderr.join().expect("stderr is read"),
    };
    assert!(
        status.is_some(),
        "{command:?} was still running after {PATIENCE:?}: {answer:#?}"
    );
    answer
}

fn read(mut pipe: impl Read + Send + 'static) -> JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.read_to_end(&mut bytes).expect("the pipe is read");
        String::from_utf8_lossy(&bytes).into_owned()
    })
}
