//! Gemini CLI.
//!
//! Gemini CLI records every session on disk as it goes, under
//! `~/.gemini/tmp/<project>/chats/` (or `$GEMINI_CLI_HOME/.gemini`): one
//! append-only JSONL file per session in current versions, one JSON file in
//! older ones. Next to `chats/` a `.project_root` file names the project's
//! folder. This reads those files, as it reads Claude Code's and Codex's.
//!
//! The JSONL log is append-only, so a message that changes (a tool call
//! moving from "awaiting approval" to "success", say) is written again with
//! the same id, and the last copy wins. `$rewindTo` drops a message and all
//! that follow, `$patch` can remove messages, and `$set` updates the
//! session's metadata. Those are the rules Gemini CLI itself loads by.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{
    assemble_state, basename, cli_root, command_step, first_line, now_ms, parse_rfc3339_ms,
    truncate, HookStateDto, LocalProviderStateDto, SessionScan, Step, UsageShape,
    MAX_SESSION_FILES, SESSION_MAX_AGE_MS,
};

/// Gemini CLI's free tier counts model requests per day.
const DAY_MS: i64 = 86_400_000;
/// Files up to this size are read whole; larger ones by their head and tail.
const READ_WHOLE: u64 = 4 * 1024 * 1024;
const TAIL: u64 = 2 * 1024 * 1024;

pub(super) fn read_state(cap: i64) -> LocalProviderStateDto {
    let Some(root) = cli_root("gemini-cli") else {
        return LocalProviderStateDto::unavailable("Could not locate your home directory.");
    };
    if !root.exists() {
        return LocalProviderStateDto::unavailable(
            "Gemini CLI state not found — run it at least once.",
        );
    }
    let tmp = root.join("tmp");
    if !tmp.exists() {
        return LocalProviderStateDto::unavailable("No Gemini CLI sessions recorded yet.");
    }
    let now = now_ms();
    let since = now - 2 * DAY_MS;
    let scans = session_files(&tmp, now)
        .into_iter()
        .filter_map(|(path, modified)| scan(&path, since).map(|s| (path, modified, s)))
        .collect();
    assemble_state(
        &UsageShape {
            provider: "gemini-cli",
            unit: "requests",
            window: "daily",
            window_ms: DAY_MS,
        },
        scans,
        cap,
        now,
    )
}

/// Recent session files: `tmp/<project>/chats/**/*.jsonl` (or `.json`).
pub(super) fn session_files(tmp: &Path, now: i64) -> Vec<(PathBuf, i64)> {
    let mut found = Vec::new();
    let Ok(projects) = fs::read_dir(tmp) else {
        return found;
    };
    for project in projects.flatten().take(500) {
        let mut stack = vec![(project.path().join("chats"), 0)];
        while let Some((dir, depth)) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    if depth < 2 {
                        stack.push((path, depth + 1));
                    }
                    continue;
                }
                let ext = path.extension().and_then(|e| e.to_str());
                if !matches!(ext, Some("jsonl") | Some("json")) {
                    continue;
                }
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as i64);
                if now - modified <= SESSION_MAX_AGE_MS {
                    found.push((path, modified));
                }
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.1));
    found.truncate(MAX_SESSION_FILES);
    found
}

/// The session as Gemini CLI would load it: metadata and messages in order.
#[derive(Default)]
struct Conversation {
    session_id: Option<String>,
    start: Option<i64>,
    last_updated: Option<i64>,
    subagent: bool,
    /// Messages in order; a later copy of an id replaces the earlier one.
    messages: Vec<Value>,
}

impl Conversation {
    fn upsert(&mut self, message: Value) {
        let id = message
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string);
        match id.and_then(|id| self.index_of(&id)) {
            Some(i) => self.messages[i] = message,
            None => self.messages.push(message),
        }
    }

    fn index_of(&self, id: &str) -> Option<usize> {
        self.messages
            .iter()
            .position(|m| m.get("id").and_then(Value::as_str) == Some(id))
    }

    fn set_metadata(&mut self, meta: &Value) {
        if let Some(id) = meta.get("sessionId").and_then(Value::as_str) {
            self.session_id = Some(id.to_string());
        }
        if let Some(t) = meta
            .get("startTime")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_ms)
        {
            self.start = Some(t);
        }
        if let Some(t) = meta
            .get("lastUpdated")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_ms)
        {
            self.last_updated = Some(t);
        }
        if let Some(kind) = meta.get("kind").and_then(Value::as_str) {
            self.subagent = kind == "subagent";
        }
        // Older logs checkpoint the whole history this way.
        if let Some(messages) = meta.get("messages").and_then(Value::as_array) {
            self.messages = messages.clone();
        }
    }

    fn apply_line(&mut self, record: Value) {
        if let Some(target) = record.get("$rewindTo").and_then(Value::as_str) {
            match self.index_of(target) {
                Some(i) => self.messages.truncate(i),
                None => self.messages.clear(),
            }
        } else if let Some(set) = record.get("$set") {
            self.set_metadata(set);
        } else if let Some(patch) = record.get("$patch") {
            if let Some(ids) = patch.get("removeIds").and_then(Value::as_array) {
                for id in ids.iter().filter_map(Value::as_str) {
                    if let Some(i) = self.index_of(id) {
                        self.messages.remove(i);
                    }
                }
            }
        } else if record.get("id").and_then(Value::as_str).is_some() {
            self.upsert(record);
        } else if record.get("sessionId").is_some() {
            self.set_metadata(&record);
        }
    }
}

fn load(path: &Path) -> Option<Conversation> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut conversation = Conversation::default();

    if path.extension().and_then(|e| e.to_str()) == Some("json") {
        // Older versions: one JSON document per session.
        if size > READ_WHOLE {
            return None;
        }
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        let doc: Value = serde_json::from_str(&text).ok()?;
        conversation.set_metadata(&doc);
        return conversation.session_id.is_some().then_some(conversation);
    }

    let text = if size <= READ_WHOLE {
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        text
    } else {
        // The first line is the session's metadata; the tail is what is
        // happening now. A message whose last copy is in the tail is current.
        let mut head = vec![0u8; 64 * 1024];
        let n = file.read(&mut head).ok()?;
        head.truncate(n);
        let first = String::from_utf8_lossy(&head)
            .lines()
            .next()
            .unwrap_or("")
            .to_string();
        file.seek(SeekFrom::Start(size - TAIL)).ok()?;
        let mut tail = Vec::new();
        file.read_to_end(&mut tail).ok()?;
        let tail = String::from_utf8_lossy(&tail);
        // The tail starts mid-line; drop that partial line.
        let rest = tail.split_once('\n').map_or("", |(_, r)| r);
        format!("{first}\n{rest}")
    };

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(record) = serde_json::from_str::<Value>(line) {
            conversation.apply_line(record);
        }
    }
    (conversation.session_id.is_some() || !conversation.messages.is_empty()).then_some(conversation)
}

fn scan(path: &Path, since: i64) -> Option<SessionScan> {
    let conversation = load(path)?;
    // A subagent's own log belongs to its parent session.
    if conversation.subagent {
        return None;
    }
    let mut scan = SessionScan {
        session_id: conversation.session_id.clone(),
        first_ts: conversation.start,
        last_ts: conversation.last_updated,
        ..SessionScan::default()
    };
    let (project_path, project_name) = project_of(path);
    scan.cwd = project_path;
    scan.project = project_name;

    let bump = |scan: &mut SessionScan, ts: i64| {
        scan.first_ts = Some(scan.first_ts.map_or(ts, |f| f.min(ts)));
        scan.last_ts = Some(scan.last_ts.map_or(ts, |l| l.max(ts)));
    };

    for message in &conversation.messages {
        let ts = message
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_ms);
        let Some(ts) = ts else { continue };
        bump(&mut scan, ts);
        match message.get("type").and_then(Value::as_str) {
            Some("user") => {
                let text = text_of(message.get("content"));
                let text = text.trim();
                if !text.is_empty() && !text.starts_with('/') {
                    scan.steps.push((
                        Step {
                            kind: "prompt",
                            label: first_line(text, 64),
                            file: None,
                        },
                        ts,
                    ));
                }
                scan.event_count += 1;
            }
            Some("gemini") => {
                // One reply is one model request.
                if ts >= since {
                    scan.uses.push((ts, 1));
                    scan.weighted += 1;
                }
                scan.event_count += 1;
                if let Some(model) = message.get("model").and_then(Value::as_str) {
                    scan.model = Some(model.to_string());
                }
                for call in message
                    .get("toolCalls")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let call_ts = call
                        .get("timestamp")
                        .and_then(Value::as_str)
                        .and_then(parse_rfc3339_ms)
                        .unwrap_or(ts);
                    bump(&mut scan, call_ts);
                    let step = tool_step(call);
                    if step.kind == "command" || step.kind == "test" || step.kind == "git" {
                        if let Some(command) = call
                            .get("args")
                            .and_then(|a| a.get("command"))
                            .and_then(Value::as_str)
                        {
                            scan.outcomes
                                .push((super::normalize_command(command), tool_failed(call)));
                        }
                    }
                    scan.steps.push((step, call_ts));
                }
            }
            _ => {}
        }
    }

    // Where the conversation stands, from its last message.
    if let Some(last) = conversation.messages.last() {
        let calls: Vec<&Value> = last
            .get("toolCalls")
            .and_then(Value::as_array)
            .map(|a| a.iter().collect())
            .unwrap_or_default();
        // After your message the model is working on it; after its reply,
        // it depends on what the reply did.
        if last.get("type").and_then(Value::as_str) == Some("gemini") {
            if let Some(waiting) = calls.iter().find(|c| call_status(c) == "awaiting_approval") {
                // Exact: Gemini CLI wrote down that it is waiting for you.
                scan.pending_tool = true;
                scan.exact = Some(HookStateDto {
                    kind: "needs-you".to_string(),
                    message: Some(format!("Approve: {}", tool_step(waiting).label)),
                    at: scan.last_ts.unwrap_or_else(now_ms),
                });
            } else if calls.is_empty() {
                // A plain reply ends the turn.
                scan.turn_ended = !text_of(last.get("content")).trim().is_empty();
            }
            // Otherwise its tools ran and the model is working on the results.
        }
    }
    Some(scan)
}

fn call_status(call: &Value) -> &str {
    call.get("status").and_then(Value::as_str).unwrap_or("")
}

/// The visible step a tool call represents.
fn tool_step(call: &Value) -> Step {
    let name = call.get("name").and_then(Value::as_str).unwrap_or("");
    let args = call.get("args").cloned().unwrap_or(Value::Null);
    let arg = |key: &str| args.get(key).and_then(Value::as_str);
    let path = arg("file_path").or_else(|| arg("absolute_path"));
    match name {
        "read_file" => Step {
            kind: "read",
            label: format!("Read {}", basename(path)),
            file: path.map(str::to_string),
        },
        "read_many_files" => Step {
            kind: "read",
            label: "Read several files".to_string(),
            file: None,
        },
        "write_file" | "replace" | "edit" => Step {
            kind: "edit",
            label: format!("Edited {}", basename(path)),
            file: path.map(str::to_string),
        },
        "run_shell_command" => command_step(arg("command").unwrap_or(""), arg("description")),
        "grep_search" | "search_file_content" => Step {
            kind: "search",
            label: format!(
                "Searched for {}",
                truncate(arg("pattern").unwrap_or("text"), 40)
            ),
            file: None,
        },
        "glob" => Step {
            kind: "search",
            label: format!("Found {}", truncate(arg("pattern").unwrap_or("files"), 44)),
            file: None,
        },
        "list_directory" => Step {
            kind: "search",
            label: format!(
                "Listed {}",
                basename(arg("dir_path").or_else(|| arg("path")))
            ),
            file: None,
        },
        "google_web_search" => Step {
            kind: "search",
            label: "Searched the web".to_string(),
            file: None,
        },
        "web_fetch" => Step {
            kind: "search",
            label: "Fetched a web page".to_string(),
            file: None,
        },
        "ask_user" => Step {
            kind: "waiting",
            label: "Asked you a question".to_string(),
            file: None,
        },
        _ => {
            let shown = call
                .get("displayName")
                .and_then(Value::as_str)
                .filter(|d| !d.is_empty())
                .unwrap_or(name);
            Step {
                kind: "command",
                label: format!("Used {}", truncate(shown, 44)),
                file: None,
            }
        }
    }
}

/// Whether a shell command failed: an error status, or a non-zero exit code
/// in its result.
fn tool_failed(call: &Value) -> bool {
    if call.get("status").and_then(Value::as_str) == Some("error") {
        return true;
    }
    let shown = call
        .get("resultDisplay")
        .map(Value::to_string)
        .unwrap_or_default();
    let result = call.get("result").map(Value::to_string).unwrap_or_default();
    [shown, result].iter().any(|text| {
        text.split("Exit Code: ").skip(1).any(|rest| {
            rest.chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit() && c != '0')
        })
    })
}

/// The text of a message's content: a string, or the `text` of its parts.
fn text_of(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| match p {
                Value::String(s) => Some(s.as_str()),
                other => other.get("text").and_then(Value::as_str),
            })
            .collect::<Vec<_>>()
            .join(" "),
        Some(other) => other
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        None => String::new(),
    }
}

/// The project a session file belongs to: the folder named in
/// `tmp/<project>/.project_root`, or, for older versions that only kept a
/// hash, a plain name.
fn project_of(path: &Path) -> (Option<String>, Option<String>) {
    let Some(project_dir) = path.ancestors().find(|a| {
        a.parent()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n == "tmp")
    }) else {
        return (None, Some("Gemini CLI".to_string()));
    };
    if let Ok(root) = fs::read_to_string(project_dir.join(".project_root")) {
        let root = root.trim();
        if !root.is_empty() {
            return (Some(root.to_string()), None);
        }
    }
    let id = project_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    // Older versions name the folder by a SHA-256 of the path: not a name.
    let hashed = id.len() == 64 && id.chars().all(|c| c.is_ascii_hexdigit());
    (
        None,
        Some(if hashed || id.is_empty() {
            "Gemini CLI".to_string()
        } else {
            id.to_string()
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn project(name: &str, root: Option<&str>) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("acc-gemini-{name}-{}", std::process::id()))
            .join("tmp")
            .join(name);
        fs::create_dir_all(dir.join("chats")).unwrap();
        if let Some(root) = root {
            fs::write(dir.join(".project_root"), root).unwrap();
        }
        dir
    }

    fn write(path: &Path, lines: &[&str]) {
        let mut f = File::create(path).unwrap();
        for line in lines {
            writeln!(f, "{line}").unwrap();
        }
    }

    const META: &str = r#"{"sessionId":"s1","projectHash":"abc","startTime":"2026-12-14T10:00:00.000Z","lastUpdated":"2026-12-14T10:00:00.000Z","kind":"main"}"#;

    #[test]
    fn a_session_waiting_for_approval_is_exactly_needs_you() {
        let dir = project("my-app", Some("/home/me/code/my-app"));
        let file = dir
            .join("chats")
            .join("session-2026-12-14T10-00-a1b2c3d4.jsonl");
        write(
            &file,
            &[
                META,
                r#"{"id":"u1","timestamp":"2026-12-14T10:00:01.000Z","type":"user","content":[{"text":"Fix the failing test"}]}"#,
                r#"{"id":"g1","timestamp":"2026-12-14T10:00:05.000Z","type":"gemini","content":"","model":"gemini-2.5-pro","toolCalls":[{"id":"t1","name":"read_file","args":{"file_path":"/home/me/code/my-app/src/lib.rs"},"status":"success","timestamp":"2026-12-14T10:00:06.000Z"}]}"#,
                // The same message written again as its tool calls change: the last copy wins.
                r#"{"id":"g1","timestamp":"2026-12-14T10:00:05.000Z","type":"gemini","content":"","model":"gemini-2.5-pro","toolCalls":[{"id":"t1","name":"read_file","args":{"file_path":"/home/me/code/my-app/src/lib.rs"},"status":"success","timestamp":"2026-12-14T10:00:06.000Z"},{"id":"t2","name":"run_shell_command","args":{"command":"cargo test","description":"Run the tests"},"status":"awaiting_approval","timestamp":"2026-12-14T10:00:09.000Z"}]}"#,
                r#"{"$set":{"lastUpdated":"2026-12-14T10:00:09.000Z"}}"#,
            ],
        );
        let scan = scan(&file, 0).unwrap();
        assert_eq!(scan.session_id.as_deref(), Some("s1"));
        assert_eq!(scan.cwd.as_deref(), Some("/home/me/code/my-app"));
        assert_eq!(scan.model.as_deref(), Some("gemini-2.5-pro"));
        let labels: Vec<&str> = scan.steps.iter().map(|(s, _)| s.label.as_str()).collect();
        assert_eq!(
            labels,
            ["Fix the failing test", "Read lib.rs", "Run the tests"]
        );
        assert_eq!(scan.uses.len(), 1, "one reply is one request");
        assert!(scan.pending_tool);
        let exact = scan.exact.unwrap();
        assert_eq!(exact.kind, "needs-you");
        assert_eq!(exact.message.as_deref(), Some("Approve: Run the tests"));
    }

    #[test]
    fn a_plain_reply_ends_the_turn_and_rewinds_are_followed() {
        let dir = project("notes", None);
        let file = dir.join("chats").join("session-b.jsonl");
        write(
            &file,
            &[
                META,
                r#"{"id":"u1","timestamp":"2026-12-14T10:00:01.000Z","type":"user","content":"First idea"}"#,
                r#"{"id":"g1","timestamp":"2026-12-14T10:00:02.000Z","type":"gemini","content":"Sure."}"#,
                r#"{"id":"u2","timestamp":"2026-12-14T10:00:03.000Z","type":"user","content":"Second idea"}"#,
                // Rewound to before the second idea.
                r#"{"$rewindTo":"u2"}"#,
            ],
        );
        let scan = scan(&file, 0).unwrap();
        let labels: Vec<&str> = scan.steps.iter().map(|(s, _)| s.label.as_str()).collect();
        assert_eq!(labels, ["First idea"]);
        assert!(scan.turn_ended);
        assert!(!scan.pending_tool);
        // No .project_root: the folder's own name stands in.
        assert_eq!(scan.project.as_deref(), Some("notes"));
    }

    #[test]
    fn older_single_json_sessions_and_hashed_folders() {
        let hash = "a".repeat(64);
        let dir = project(&hash, None);
        let file = dir.join("chats").join("session-old.json");
        fs::write(&file, r#"{"sessionId":"old","projectHash":"x","startTime":"2026-12-14T09:00:00Z","lastUpdated":"2026-12-14T09:05:00Z","messages":[
            {"id":"u","timestamp":"2026-12-14T09:00:00Z","type":"user","content":"Hello"},
            {"id":"g","timestamp":"2026-12-14T09:00:04Z","type":"gemini","content":"Hi","toolCalls":[{"id":"t","name":"run_shell_command","args":{"command":"npm test"},"status":"error","timestamp":"2026-12-14T09:00:03Z"}]}
        ]}"#).unwrap();
        let scan = scan(&file, 0).unwrap();
        assert_eq!(scan.session_id.as_deref(), Some("old"));
        assert_eq!(scan.project.as_deref(), Some("Gemini CLI"));
        assert_eq!(scan.outcomes, vec![("npm test".to_string(), true)]);
        // Its tools ran: the model is still working on the results.
        assert!(!scan.turn_ended);
    }

    #[test]
    fn subagent_logs_are_not_sessions_of_their_own() {
        let dir = project("sub", None);
        let file = dir.join("chats").join("session-sub.jsonl");
        write(
            &file,
            &[r#"{"sessionId":"s2","projectHash":"abc","kind":"subagent"}"#],
        );
        assert!(scan(&file, 0).is_none());
    }

    #[test]
    fn finds_session_files_under_chats_only() {
        let dir = project("finder", None);
        write(&dir.join("chats").join("session-1.jsonl"), &[META]);
        fs::create_dir_all(dir.join("chats").join("parent-id")).unwrap();
        write(
            &dir.join("chats").join("parent-id").join("session-2.jsonl"),
            &[META],
        );
        write(&dir.join("logs.json"), &["[]"]);
        let tmp = dir.parent().unwrap();
        let found = session_files(tmp, now_ms());
        let names: Vec<String> = found
            .iter()
            .filter(|(p, _)| p.starts_with(&dir))
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names.len(), 2);
        assert!(!names.iter().any(|n| n == "logs.json"));
    }

    #[test]
    fn the_app_reads_a_live_gemini_session_end_to_end() {
        // A home folder, as GEMINI_CLI_HOME points the CLI at one.
        let home = std::env::temp_dir().join(format!("acc-gemini-home-{}", std::process::id()));
        let project = home.join(".gemini/tmp/shop-site");
        fs::create_dir_all(project.join("chats")).unwrap();
        fs::write(project.join(".project_root"), "/home/me/shop-site").unwrap();
        let now = now_ms();
        let iso = |ms: i64| {
            // RFC 3339 for a time a few seconds ago, built from the epoch.
            let secs = ms / 1000;
            let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
            let (y, m, d) = civil(days);
            format!(
                "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z",
                rem / 3600,
                rem % 3600 / 60,
                rem % 60
            )
        };
        write(
            &project.join("chats/session-live.jsonl"),
            &[
                &format!(
                    r#"{{"sessionId":"live","projectHash":"h","startTime":"{}","lastUpdated":"{}","kind":"main"}}"#,
                    iso(now - 20_000),
                    iso(now - 5_000)
                ),
                &format!(
                    r#"{{"id":"u","timestamp":"{}","type":"user","content":"Add a checkout page"}}"#,
                    iso(now - 20_000)
                ),
                &format!(
                    r#"{{"id":"g","timestamp":"{}","type":"gemini","content":"","model":"gemini-2.5-pro","toolCalls":[{{"id":"t","name":"write_file","args":{{"file_path":"/home/me/shop-site/checkout.tsx"}},"status":"awaiting_approval","timestamp":"{}"}}]}}"#,
                    iso(now - 6_000),
                    iso(now - 5_000)
                ),
            ],
        );
        std::env::set_var("GEMINI_CLI_HOME", &home);
        let state = super::super::read_provider_state("gemini-cli", 1000);
        std::env::remove_var("GEMINI_CLI_HOME");

        assert!(state.available, "{:?}", state.detail);
        assert_eq!(state.sessions.len(), 1);
        let session = &state.sessions[0];
        assert_eq!(session.project, "shop-site");
        assert_eq!(session.project_path, "/home/me/shop-site");
        assert_eq!(session.model.as_deref(), Some("gemini-2.5-pro"));
        assert_eq!(
            session.hook.as_ref().map(|h| h.kind.as_str()),
            Some("needs-you")
        );
        assert_eq!(session.files_changed, 1);
        let usage = state.usage.unwrap();
        assert_eq!(
            (usage.used, usage.cap, usage.unit.as_str()),
            (1, 1000, "requests")
        );
    }

    /// Days since 1970-01-01 to (year, month, day).
    fn civil(days: i64) -> (i64, i64, i64) {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + i64::from(m <= 2), m, d)
    }
}
