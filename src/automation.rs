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

// A 4 MiB photo expands to just under 5.6 MiB in JSON's base64 field.
const MAX_PHOTO_BASE64: usize = (4_usize * 1024 * 1024).div_ceil(3) * 4;
const MAX_REQUEST: usize = MAX_PHOTO_BASE64 + 16_384;

pub fn serve(mut stream: TcpStream, proxy: &EventLoopProxy<UserEvent>, token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let mut line = String::new();
    match BufReader::new(&stream)
        .take((MAX_REQUEST + 1) as u64)
        .read_line(&mut line)
    {
        Ok(0) => {
            let _ = proxy.send_event(UserEvent::Show);
            return;
        }
        Ok(1..=MAX_REQUEST) if line.ends_with('\n') => {}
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
    let mut photo = Value::Null;
    match cmd {
        "status" | "list" | "read" => {}
        "open" if valid_space => {}
        "send"
            if valid_space
                && request["confirm"] == true
                && !message.trim().is_empty()
                && message.len() <= 4000
                && !message.contains(['\r', '\n', '\0']) => {}
        "drive-search" | "drive-pick" | "drive-send" | "photo-send" | "photo-paste"
            if valid_space
                && request["confirm"] == true
                && !message.trim().is_empty()
                && message.len() <= 255
                && !message.contains(['\r', '\n', '\0']) =>
        {
            if cmd == "photo-paste" {
                let bytes = request["photo"]["bytes"].as_str()?;
                let kind = request["photo"]["type"].as_str()?;
                if !matches!(
                    kind,
                    "image/png" | "image/jpeg" | "image/gif" | "image/webp"
                ) || message.contains(['/', '\\'])
                    || bytes.is_empty()
                    || bytes.len() > MAX_PHOTO_BASE64
                    || bytes.len() % 4 != 0
                    || !bytes
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
                {
                    return None;
                }
                photo = json!({"type":kind,"bytes":bytes});
            }
        }
        _ => return None,
    }
    let deadline = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis() as u64
        + 2000;
    let args = json!([cmd, space, message, deadline, photo]);
    // Encode data as JSON, then pass only the validated arguments to the page.
    Some(format!("({})(...{args})", include_str!("chat_cli.js")))
}
