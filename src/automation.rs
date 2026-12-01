use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    sync::{atomic::Ordering, mpsc},
    time::Duration,
};

use super::{app_data_dir, UserEvent};
use tao::event_loop::EventLoopProxy;

pub fn new_token() -> anyhow::Result<String> {
    let path = app_data_dir().join("cli-token");
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| anyhow::anyhow!("CLI randomness: {err}"))?;
    let token = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat();
    fs::create_dir_all(app_data_dir())?;
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(token.as_bytes())?;
    Ok(token)
}

pub fn serve(mut stream: TcpStream, proxy: &EventLoopProxy<UserEvent>, token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let mut line = String::new();
    match BufReader::new(&stream).take(16_385).read_line(&mut line) {
        Ok(0) => {
            let _ = proxy.send_event(UserEvent::Show);
            return;
        }
        Ok(1..=16_384) if line.ends_with('\n') => {}
        _ => return,
    }
    let response = match serde_json::from_str::<Value>(&line) {
        Ok(req) if !token.is_empty() && req["token"].as_str() == Some(token) => {
            if !super::CLI_ENABLED.load(Ordering::Acquire) {
                json!({"error": "Enable the CLI in ChatDesk Settings first."})
            } else {
                let (tx, rx) = mpsc::sync_channel(1);
                let _ = proxy.send_event(UserEvent::Cli(
                    req,
                    std::time::Instant::now() + Duration::from_secs(4),
                    tx,
                ));
                rx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| {
                    json!({"error": "ChatDesk did not confirm the operation. Check Chat before retrying a send."})
                })
            }
        }
        _ => json!({"error": "Invalid ChatDesk CLI token."}),
    };
    let _ = writeln!(stream, "{response}");
}

pub fn script(request: &Value) -> Option<String> {
    let cmd = request["command"].as_str()?;
    let space = request["space"].as_str().unwrap_or_default();
    let message = request["message"].as_str().unwrap_or_default();
    let valid_space = (1..=128).contains(&space.len())
        && space
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    match cmd {
        "status" | "list" | "read" => {}
        "open" if valid_space => {}
        "send"
            if valid_space
                && request["confirm"] == true
                && !message.trim().is_empty()
                && message.len() <= 4000
                && !message.contains(['\r', '\n', '\0']) => {}
        _ => return None,
    }
    let deadline = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as u64
        + 2000;
    let args = json!([cmd, space, message, deadline]);
    // Encode data as JSON, then pass only the validated arguments to the page.
    Some(format!("({})(...{args})", include_str!("chat_cli.js")))
}
