//! WebSocket push event subscriber for `aria2c` notifications.

use futures_util::StreamExt;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Aria2Event {
    Start { gid: String },
    Pause { gid: String },
    Stop { gid: String },
    Complete { gid: String },
    Error { gid: String },
    BtComplete { gid: String },
}

pub fn parse_ws_notification(raw: &str) -> Option<Aria2Event> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let method = v.get("method")?.as_str()?;
    let gid = v
        .get("params")?
        .as_array()?
        .first()?
        .get("gid")?
        .as_str()?
        .to_string();
    match method {
        "aria2.onDownloadStart" => Some(Aria2Event::Start { gid }),
        "aria2.onDownloadPause" => Some(Aria2Event::Pause { gid }),
        "aria2.onDownloadStop" => Some(Aria2Event::Stop { gid }),
        "aria2.onDownloadComplete" => Some(Aria2Event::Complete { gid }),
        "aria2.onDownloadError" => Some(Aria2Event::Error { gid }),
        "aria2.onBtDownloadComplete" => Some(Aria2Event::BtComplete { gid }),
        _ => None,
    }
}

/// Spawns a resilient WebSocket listener that reconnects automatically if `aria2c` restarts.
pub fn spawn_ws_listener(ws_url: String) -> mpsc::Receiver<Aria2Event> {
    let (tx, rx) = mpsc::channel(128);
    tokio::spawn(async move {
        loop {
            if tx.is_closed() {
                break;
            }
            match connect_async(&ws_url).await {
                Ok((stream, _)) => {
                    let (_, mut read) = stream.split();
                    while let Some(msg) = read.next().await {
                        if tx.is_closed() {
                            return;
                        }
                        if let Ok(Message::Text(text)) = msg
                            && let Some(ev) = parse_ws_notification(&text)
                        {
                            let _ = tx.send(ev).await;
                        }
                    }
                }
                Err(e) => {
                    log::debug!("aria2 ws reconnect pending: {e}");
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_aria2_ws_events() {
        let raw = r#"{"jsonrpc":"2.0","method":"aria2.onDownloadError","params":[{"gid":"2089b05ecca3d829"}]}"#;
        assert_eq!(
            parse_ws_notification(raw),
            Some(Aria2Event::Error { gid: "2089b05ecca3d829".into() })
        );
    }
}
