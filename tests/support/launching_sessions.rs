//! A person's own harness sessions, recorded the way oneharness's hooks record
//! them (`oh-user-hook-events`): each native hook payload handed to
//! `oneharness_core::io::history::record_payload`, and an action item's answer
//! appended through `record_user_turn` under the labels `op-user-words` writes.
//!
//! Nothing here writes a history line itself. The payloads are the captures in
//! `tests/fixtures/hook-payloads`, with `session_id` rewritten to the session a
//! journey names, so a store seeded here is the store a hook would have left.

#![allow(dead_code)] // Each test binary uses the part it needs.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use oneharness_core::domain::history::HistoryLabels;
use oneharness_core::io::history;
use serde_json::{json, Value};

/// The prompt the Claude Code capture opens with: two lines, byte for byte.
pub const CLAUDE_PROMPT: &str = "Second capture, first line: run `echo before-question` with Bash.\nSecond line: then ask me with AskUserQuestion \"Which size?\" (Small or Large) and \"Which shape?\" (Round or Square) in one call, and after I answer run `echo after-answer` with Bash.";

/// The two answers the capture's `AskUserQuestion` was given, each a turn of
/// its own: a picked label and the text typed in place of one.
pub const CLAUDE_ANSWERS: [&str; 2] = ["Large", "Roughly oval, with one flat edge"];

/// The Bash call the capture's first turn made.
pub const CLAUDE_TOOL_COMMAND: &str = "echo before-question";

/// The prompt the Codex payload carries.
pub const CODEX_PROMPT: &str = "Plan the next release.";

/// The label naming the action item an answer turn answers, as the linked
/// engine writes it (`user_words::ITEM_LABEL`, which the engine keeps private).
pub const ITEM_LABEL: &str = "onepipeline.item";

/// The label saying which half of an answer a turn is (`user_words::ANSWER_LABEL`).
pub const ANSWER_LABEL: &str = "onepipeline.answer";

fn payload(name: &str, session: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/hook-payloads")
        .join(name);
    let mut value: Value = serde_json::from_str(
        &fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display())),
    )
    .expect("a hook payload is JSON");
    value["session_id"] = json!(session);
    serde_json::to_vec(&value).expect("serialize")
}

fn record(dir: &Path, harness: &str, name: &str, session: &str) {
    history::record_payload(dir, harness, &payload(name, session))
        .unwrap_or_else(|why| panic!("record {name} for {session}: {why}"));
}

/// Record Claude Code session `session` into the store at `dir` as its hooks
/// would: a two-line prompt, a Bash call, an `AskUserQuestion` the person
/// answered twice (a picked label, then typed text), and the turn's end.
pub fn record_claude_session(dir: &Path, session: &str) {
    for name in [
        "claude-code-user-prompt-submit.json",
        "claude-code-pre-tool-use-bash.json",
        "claude-code-post-tool-use-bash.json",
        "claude-code-pre-tool-use-ask-user-question.json",
        "claude-code-post-tool-use-ask-user-question.json",
        "claude-code-stop.json",
    ] {
        record(dir, "claude-code", name, session);
    }
}

/// Record only the opening of Claude Code session `session`: its prompt and the
/// Bash call it began with, a turn the hooks still hold open.
pub fn record_open_claude_turn(dir: &Path, session: &str) {
    for name in [
        "claude-code-user-prompt-submit.json",
        "claude-code-pre-tool-use-bash.json",
    ] {
        record(dir, "claude-code", name, session);
    }
}

/// Record Codex session `session` as its hooks would: one prompt, then its end.
pub fn record_codex_session(dir: &Path, session: &str) {
    record(dir, "codex", "codex-user-prompt-submit.json", session);
    record(dir, "codex", "codex-stop.json", session);
}

/// Append the person's free-text answer to action item `item` to session
/// `session`, as `op-user-words` records one: its text the answer, and its
/// labels naming the item and saying the answer is text.
pub fn record_item_answer(dir: &Path, harness: &str, session: &str, item: &str, text: &str) {
    let labels = HistoryLabels::new(BTreeMap::from([
        (ITEM_LABEL.to_owned(), item.to_owned()),
        (ANSWER_LABEL.to_owned(), "text".to_owned()),
    ]))
    .expect("the answer's labels are valid");
    history::record_user_turn(dir, harness, session, text, labels)
        .unwrap_or_else(|why| panic!("record the answer to {item}: {why}"));
}

/// The file the store at `dir` keeps session `session` in, as oneharness
/// itself finds it.
pub fn session_file(dir: &Path, session: &str) -> PathBuf {
    history::find_session_path(dir, None, session)
        .expect("the store reads")
        .expect("the session was recorded")
}
