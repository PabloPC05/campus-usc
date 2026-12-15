//! A GUI-client for the local onboarding contract, in Rust, with no toolkit.
//!
//! This is not a second implementation of the window: it is the proof that the window can stop
//! being Python without porting the login. Everything it knows how to do is speak the protocol
//! of `campus_usc_core.onboarding.engine` (docs/ONBOARDING-ESCRITORIO.md): one JSON line per
//! command, one `state` line back, and `status` lines while a command runs.
//!
//! What it deliberately does **not** do: decide a state, word a failure, open a browser, read a
//! credential or store one. Those live in the Python engine, in `auth_flow`, and moving them is
//! a different decision than choosing a toolkit.
//!
//! ```sh
//! cargo run -- --once state
//! cargo run -- --once log_in          # opens the official window, exactly like the Qt one
//! cargo run -- --once state --python /ruta/al/python/del/runtime
//! ```
//!
//! Exit codes: 0 answered, 3 engine not found, 4 engine answered with an error or died without
//! answering. A Ctrl-C reaches the engine as «cancelar» and ends this process the usual way, so
//! there is no cancellation code to invent here.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use serde_json::{json, Value};

const EXIT_OK: i32 = 0;
const EXIT_NO_ENGINE: i32 = 3;
const EXIT_ENGINE_ERROR: i32 = 4;

/// One line of the engine's output. The framing is the whole protocol: anything that is not
/// these three shapes is ignored, so a future engine can add lines without breaking this.
#[derive(Debug, PartialEq)]
enum Frame {
    Status(String),
    State(Value),
    Error { code: String, message: String },
}

fn parse_line(line: &str) -> Option<Frame> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(line).ok()?;
    match value.get("type")?.as_str()? {
        "status" => Some(Frame::Status(
            value.get("text")?.as_str()?.to_string(),
        )),
        "state" => Some(Frame::State(value.get("state")?.clone())),
        "error" => Some(Frame::Error {
            code: value
                .get("code")
                .and_then(Value::as_str)
                .unwrap_or("engine_error")
                .to_string(),
            message: value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        }),
        _ => None,
    }
}

/// A line splitter that tolerates a line arriving in two reads, which is what a pipe does.
#[derive(Default)]
struct Lines {
    pending: Vec<u8>,
}

impl Lines {
    fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(index) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=index).collect();
            if let Ok(text) = String::from_utf8(line) {
                out.push(text);
            }
        }
        out
    }
}

struct Engine {
    python: PathBuf,
}

impl Engine {
    fn start(&self) -> Result<Child, String> {
        Command::new(&self.python)
            .args(["-m", "campus_usc_core.onboarding.engine"])
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("no se pudo arrancar el motor: {error}"))
    }

    /// One command, one answer. The engine is a short-lived child: no daemon, no state here.
    fn run(&self, command: &str, arguments: Value) -> Result<Value, i32> {
        let mut child = self.start().map_err(|error| {
            eprintln!("{error}");
            EXIT_NO_ENGINE
        })?;
        let mut document = json!({ "command": command });
        if let (Some(map), Some(extra)) = (document.as_object_mut(), arguments.as_object()) {
            for (key, value) in extra {
                map.insert(key.clone(), value.clone());
            }
        }
        let line = format!("{}\n", document);
        if let Some(stdin) = child.stdin.as_mut() {
            if stdin.write_all(line.as_bytes()).is_err() {
                return Err(EXIT_ENGINE_ERROR);
            }
            let _ = stdin.flush();
        }
        let stdout = child.stdout.take().ok_or(EXIT_ENGINE_ERROR)?;
        let mut reader = BufReader::new(stdout);
        let mut lines = Lines::default();
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            let read = reader.read_until(b'\n', &mut bytes).unwrap_or(0);
            if read == 0 {
                break;
            }
            for text in lines.push(&bytes) {
                match parse_line(&text) {
                    Some(Frame::Status(message)) => eprintln!("{message}"),
                    Some(Frame::State(state)) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok(state);
                    }
                    Some(Frame::Error { code, message }) => {
                        eprintln!("error del motor ({code}): {message}");
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(EXIT_ENGINE_ERROR);
                    }
                    None => continue,
                }
            }
        }
        let _ = child.wait();
        eprintln!("el motor terminó sin respuesta");
        Err(EXIT_ENGINE_ERROR)
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut python = std::env::var("CAMPUS_USC_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("python3"));
    let mut command = String::from("state");
    let mut arguments = json!({});
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--once" | "--cmd" => {
                if let Some(value) = args.next() {
                    command = value;
                }
            }
            "--python" => {
                if let Some(value) = args.next() {
                    python = PathBuf::from(value);
                }
            }
            "--safari" => {
                arguments = json!({ "safari": true });
            }
            "--remote" => {
                arguments = json!({ "remote": true });
            }
            other => {
                eprintln!("orden desconocida: {other}");
                std::process::exit(EXIT_ENGINE_ERROR);
            }
        }
    }
    match (Engine { python }).run(&command, arguments) {
        Ok(state) => {
            let summary = json!({
                "campus_state": state.get("campus_state"),
                "connections": state.get("connections"),
                "primary": state.get("screen").and_then(|screen| screen.get("primary")),
                "writes_enabled": state
                    .get("writes")
                    .and_then(|writes| writes.get("enabled")),
            });
            println!("{summary}");
            std::process::exit(EXIT_OK);
        }
        Err(code) => std::process::exit(code),
    }
}

// Cancelling: the engine is a child in the same process group, so the Ctrl-C a terminal sends
// to the foreground job reaches both. The engine turns it into the flag the login ladder checks
// between steps; this client has nothing to add, and inventing a signal handler here would be a
// second, weaker cancellation path.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_line_is_a_frame_and_anything_else_is_ignored() {
        let frame = parse_line(r#"{"type":"state","protocol":1,"state":{"campus_state":"connected"}}"#);
        assert!(matches!(frame, Some(Frame::State(_))));
        assert_eq!(parse_line(""), None);
        assert_eq!(parse_line("no es json"), None);
        assert_eq!(parse_line(r#"{"type":"futuro"}"#), None);
    }

    #[test]
    fn a_status_line_keeps_its_text_and_an_error_its_code() {
        assert_eq!(
            parse_line(r#"{"type":"status","text":"Probando la cuenta"}"#),
            Some(Frame::Status("Probando la cuenta".to_string()))
        );
        assert_eq!(
            parse_line(r#"{"type":"error","code":"busy","message":"espera"}"#),
            Some(Frame::Error {
                code: "busy".to_string(),
                message: "espera".to_string()
            })
        );
    }

    #[test]
    fn a_line_split_across_reads_is_joined_and_then_split() {
        let mut lines = Lines::default();
        assert!(lines.push(br#"{"type":"state","sta"#).is_empty());
        let ready = lines.push(b"te\":{}}\n");
        assert_eq!(ready.len(), 1);
        assert!(matches!(parse_line(&ready[0]), Some(Frame::State(_))));
    }

    #[test]
    fn two_lines_in_one_read_are_two_frames() {
        let mut lines = Lines::default();
        let ready = lines.push(
            b"{\"type\":\"status\",\"text\":\"uno\"}\n{\"type\":\"status\",\"text\":\"dos\"}\n",
        );
        assert_eq!(ready.len(), 2);
        assert_eq!(
            parse_line(&ready[1]),
            Some(Frame::Status("dos".to_string()))
        );
    }
}
