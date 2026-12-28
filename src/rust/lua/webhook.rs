//! `Webhook.sendMessage`: messages for Discord, sent one at a time by their own thread.
//!
//! C++ side: `server/network/webhook/webhook.cpp`.

use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::time::Duration;

use mlua::prelude::*;
use serde_json::{json, Value};

const TIMEOUT: Duration = Duration::from_secs(30);
const TOO_MANY_REQUESTS: u16 = 429;
const GATEWAY_TIMEOUT: u16 = 504;

struct Message {
    url: String,
    body: String,
}

fn text_only(text: &str) -> Value {
    json!({ "content": text })
}

fn embedded(title: &str, message: &str, color: i64, footer: Option<String>) -> Value {
    let mut embed = json!({ "title": title, "description": message });
    if let Some(footer) = footer {
        embed["footer"] = json!({ "text": footer });
    }
    if color >= 0 {
        embed["color"] = json!(color);
    }
    json!({ "embeds": [embed] })
}

fn footer() -> Option<String> {
    crate::config::get_boolean("discordSendFooter").then(|| {
        let now = crate::items::description::date_text(crate::game::kv_store::now_seconds() as i64);
        format!("{} | {now}", crate::config::get_string("serverName"))
    })
}

/// The address is a secret: it is never logged.
fn deliver(message: &Message, delay: Duration) {
    let agent: ureq::Agent =
        ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).build().into();
    loop {
        let request = agent.post(&message.url).header("Content-Type", "application/json");
        match request.send(message.body.as_bytes()) {
            Ok(_) => return,
            Err(ureq::Error::StatusCode(code @ (TOO_MANY_REQUESTS | GATEWAY_TIMEOUT))) => {
                tracing::warn!("Webhook: error {code}, trying again");
                std::thread::sleep(delay.max(Duration::from_secs(1)));
            }
            Err(ureq::Error::StatusCode(code)) => {
                tracing::error!("Webhook: error {code} for {}", message.body);
                return;
            }
            Err(_) => {
                tracing::error!("Webhook: the message could not be sent");
                return;
            }
        }
    }
}

fn queue() -> &'static Sender<Message> {
    static QUEUE: OnceLock<Sender<Message>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (sender, receiver) = channel::<Message>();
        std::thread::spawn(move || {
            for message in receiver {
                let delay = Duration::from_millis(crate::config::get_unsigned("discordWebhookDelayMs"));
                deliver(&message, delay);
                std::thread::sleep(delay);
            }
        });
        sender
    })
}

fn send(url: Option<String>, body: &Value) {
    let url = url.filter(|url| !url.is_empty()).unwrap_or_else(|| crate::config::get_string("discordWebhookURL"));
    if !url.is_empty() && queue().send(Message { url, body: body.to_string() }).is_err() {
        tracing::error!("Webhook: the thread that sends the messages is gone");
    }
}

/// `Webhook.sendMessage(title, message, color[, url[, embed = true]])` or
/// `Webhook.sendMessage(message[, url])`.
fn send_message(_: &Lua, args: LuaMultiValue) -> LuaResult<()> {
    let count = args.len();
    let text = |index: usize| args.get(index).and_then(|value| value.to_string().ok()).filter(|_| !args[index].is_nil());
    let Some(first) = text(0).filter(|text| !text.is_empty()) else { return Ok(()) };
    if count <= 2 {
        send(text(1), &text_only(&first));
        return Ok(());
    }
    let Some(message) = text(1).filter(|text| !text.is_empty()) else { return Ok(()) };
    let color = args[2].as_i64().or(args[2].as_f64().map(|color| color as i64)).unwrap_or(0);
    let embed = args.get(4).and_then(LuaValue::as_boolean).unwrap_or(true);
    let body = if embed { embedded(&first, &message, color, footer()) } else { text_only(&message) };
    send(text(3), &body);
    Ok(())
}

pub fn register(lua: &Lua) -> LuaResult<()> {
    let class = lua.create_table()?;
    class.set("sendMessage", lua.create_function(send_message)?)?;
    lua.globals().set("Webhook", class)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn messages_arrive_in_order_and_well_formed() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/hook", server.local_addr().unwrap());
        let lua = Lua::new();
        register(&lua).unwrap();
        lua.globals().set("url", url).unwrap();
        lua.load(r#"Webhook.sendMessage('He said "hi"', url) Webhook.sendMessage("Title", "Body", 255, url)"#)
            .exec()
            .unwrap();
        let next = || -> Value {
            let (mut stream, _) = server.accept().unwrap();
            let mut request = String::new();
            let mut part = [0; 1024];
            loop {
                let read = stream.read(&mut part).unwrap();
                request.push_str(&String::from_utf8_lossy(&part[..read]));
                let Some((_, body)) = request.split_once("\r\n\r\n") else { continue };
                if let Ok(body) = serde_json::from_str(body) {
                    stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").unwrap();
                    return body;
                }
            }
        };
        assert_eq!(next()["content"], "He said \"hi\"");
        let embed = &next()["embeds"][0];
        assert_eq!((&embed["title"], &embed["description"], &embed["color"]), (&json!("Title"), &json!("Body"), &json!(255)));
    }
}
