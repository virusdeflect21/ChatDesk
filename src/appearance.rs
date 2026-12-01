use serde_json::{json, Value};

pub fn defaults() -> Value {
    json!({"background":"#151c39", "surface":"#202749", "text":"#f3f5ff", "accent":"#a8bbff", "art":""})
}

pub fn valid(theme: &Value) -> bool {
    ["background", "surface", "text", "accent"]
        .iter()
        .all(|key| {
            theme[*key].as_str().is_some_and(|s| {
                s.len() == 7
                    && s.starts_with('#')
                    && s[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        })
        && theme.get("art").is_none_or(|art| {
            art.as_str().is_some_and(|s| {
                s.len() <= 480 && s.bytes().all(|b| b == b'\n' || (32..=126).contains(&b))
            })
        })
}

pub fn script(theme: &str, custom: &Value, compact: bool) -> String {
    let palette = match theme {
        "ascii" => {
            json!({"background":"#11151b", "surface":"#1c252c", "text":"#e0ffe7", "accent":"#8ef7bd",
            "art":"        .         *       .\n   *         /\\        +\n        /\\  /  \\  /\\\n   ____/  \\/    \\/  \\____"})
        }
        "sunset" => {
            json!({"background":"#321b3e", "surface":"#542c51", "text":"#fff0e5", "accent":"#ffbc9b", "art":""})
        }
        "custom" if valid(custom) => custom.clone(),
        _ => Value::Null,
    };
    let args = json!([palette, compact, theme == "sunset"]);
    format!("({})(...{args})", include_str!("appearance.js"))
}
