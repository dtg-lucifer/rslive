use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::emoji::expand_shortcodes;
use crate::model::{AuthorBadges, ChatMessage, MessageKind, SeenIds, StreamMeta, author_color};
use crate::youtube::WorkerEvent;

const DESKTOP_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

struct InitialPageData {
    api_key: String,
    client_version: String,
    continuation: String,
    meta: StreamMeta,
}

pub async fn run_innertube_session(
    http: &reqwest::Client,
    video_id: &str,
    events_tx: &mpsc::UnboundedSender<WorkerEvent>,
) {
    let init = match fetch_initial_page(http, video_id).await {
        Ok(data) => data,
        Err(err) => {
            let _ = events_tx.send(WorkerEvent::Error(err.to_string()));
            return;
        }
    };

    let _ = events_tx.send(WorkerEvent::Metadata(init.meta));

    let mut continuation = init.continuation;
    let mut seen_ids = SeenIds::new(1000);
    let mut consecutive_errors = 0u32;
    let mut first_batch = true;

    let endpoint = format!(
        "https://www.youtube.com/youtubei/v1/live_chat/get_live_chat?key={}",
        init.api_key
    );

    loop {
        let payload = json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": init.client_version,
                }
            },
            "continuation": continuation,
        });

        let resp = match http
            .post(&endpoint)
            .header("User-Agent", DESKTOP_UA)
            .header("Cookie", "CONSENT=YES+cb")
            .json(&payload)
            .send()
            .await
        {
            Ok(r) => r,
            Err(err) => {
                consecutive_errors += 1;
                if consecutive_errors >= 5 {
                    let _ = events_tx.send(WorkerEvent::Error(format!(
                        "Network error polling chat: {err}"
                    )));
                    return;
                }
                tokio::time::sleep(Duration::from_secs(2 * u64::from(consecutive_errors))).await;
                continue;
            }
        };

        if !resp.status().is_success() {
            let status = resp.status();
            consecutive_errors += 1;
            if consecutive_errors >= 5 {
                let _ = events_tx.send(WorkerEvent::Error(format!(
                    "YouTube InnerTube returned HTTP {status}"
                )));
                return;
            }
            tokio::time::sleep(Duration::from_secs(2 * u64::from(consecutive_errors))).await;
            continue;
        }

        let body: Value = match resp.json().await {
            Ok(v) => v,
            Err(err) => {
                consecutive_errors += 1;
                if consecutive_errors >= 5 {
                    let _ = events_tx.send(WorkerEvent::Error(format!(
                        "Failed to parse InnerTube JSON: {err}"
                    )));
                    return;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        };

        consecutive_errors = 0;

        let Some(lc) = body
            .pointer("/continuationContents/liveChatContinuation")
            .filter(|v| !v.is_null())
        else {
            let _ = events_tx.send(WorkerEvent::Ended(
                "Live stream chat has ended".to_string(),
            ));
            return;
        };

        let mut batch = Vec::new();
        if let Some(actions) = lc.get("actions").and_then(Value::as_array) {
            for action in actions {
                if let Some((id, msg)) = parse_action(action)
                    && seen_ids.insert(id)
                {
                    batch.push(msg);
                }
            }
        }

        if !batch.is_empty() {
            let _ = events_tx.send(WorkerEvent::Messages(batch));
        } else if first_batch {
            // Confirm live state even if the initial window had 0 chat messages.
            let _ = events_tx.send(WorkerEvent::Messages(Vec::new()));
        }
        first_batch = false;

        let Some((next_cont, timeout_ms)) = extract_next_continuation(lc) else {
            let _ = events_tx.send(WorkerEvent::Ended(
                "Live stream chat has ended".to_string(),
            ));
            return;
        };
        continuation = next_cont;

        // Keep polling snappy (1.5s..4s) while honoring shorter timeouts if given.
        let wait_ms = timeout_ms.clamp(1500, 4000);
        tokio::time::sleep(Duration::from_millis(wait_ms)).await;
    }
}

async fn fetch_initial_page(http: &reqwest::Client, video_id: &str) -> Result<InitialPageData> {
    let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
    let html = http
        .get(&watch_url)
        .header("User-Agent", DESKTOP_UA)
        .header("Accept-Language", "en-US,en;q=0.9")
        .header("Cookie", "CONSENT=YES+cb")
        .send()
        .await
        .context("Failed to fetch YouTube watch page")?
        .text()
        .await
        .context("Failed to read YouTube watch page")?;

    let api_key = extract_json_string_field(&html, "INNERTUBE_API_KEY")
        .context("Could not find YouTube InnerTube API key on watch page")?;
    let client_version = extract_json_string_field(&html, "clientVersion")
        .unwrap_or_else(|| "2.20261222.00.00".to_string());

    let meta = extract_stream_meta(&html, video_id);

    let continuation = if let Some(cont) = extract_continuation_from_html(&html) {
        cont
    } else {
        // Fallback to popout live_chat page in case watch HTML didn't embed the renderer.
        let popout_url = format!("https://www.youtube.com/live_chat?is_popout=1&v={video_id}");
        let popout_html = http
            .get(&popout_url)
            .header("User-Agent", DESKTOP_UA)
            .header("Cookie", "CONSENT=YES+cb")
            .send()
            .await
            .context("Failed to fetch YouTube live_chat popout")?
            .text()
            .await
            .unwrap_or_default();

        extract_continuation_from_html(&popout_html).context(
            "No active live chat found on this stream (it may have ended, be upcoming, or have chat disabled)",
        )?
    };

    Ok(InitialPageData {
        api_key,
        client_version,
        continuation,
        meta,
    })
}

fn extract_stream_meta(html: &str, video_id: &str) -> StreamMeta {
    let title = extract_video_details_title(html)
        .or_else(|| extract_html_title(html))
        .unwrap_or_else(|| video_id.to_string());

    let channel = extract_json_string_field(html, "ownerChannelName").unwrap_or_default();
    let concurrent_viewers = extract_concurrent_viewers(html);

    StreamMeta {
        video_id: video_id.to_string(),
        title,
        channel,
        concurrent_viewers,
    }
}

fn extract_video_details_title(html: &str) -> Option<String> {
    let marker = "\"videoDetails\":{";
    let idx = html.find(marker)?;
    let slice = &html[idx + "\"videoDetails\":".len()..];
    let val: Value = serde_json::Deserializer::from_str(slice)
        .into_iter::<Value>()
        .next()?
        .ok()?;
    val.get("title")
        .and_then(Value::as_str)
        .map(ToString::to_string)
}

fn extract_concurrent_viewers(html: &str) -> Option<u64> {
    let marker = "\"videoViewCountRenderer\":{";
    let idx = html.find(marker)?;
    let slice = &html[idx + "\"videoViewCountRenderer\":".len()..];
    let val: Value = serde_json::Deserializer::from_str(slice)
        .into_iter::<Value>()
        .next()?
        .ok()?;
    if val.get("isLive").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    val.get("originalViewCount")
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok())
}

fn extract_html_title(html: &str) -> Option<String> {
    let start = html.find("<title>")? + "<title>".len();
    let end = start + html[start..].find("</title>")?;
    let raw = html[start..end].trim();
    Some(
        raw.strip_suffix(" - YouTube")
            .unwrap_or(raw)
            .replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#39;", "'"),
    )
}

fn extract_continuation_from_html(html: &str) -> Option<String> {
    let marker = "\"liveChatRenderer\":{";
    let mut offset = 0usize;
    while let Some(rel) = html[offset..].find(marker) {
        let obj_start = offset + rel + "\"liveChatRenderer\":".len();
        if let Some(Ok(val)) = serde_json::Deserializer::from_str(&html[obj_start..])
            .into_iter::<Value>()
            .next()
            && let Some(conts) = val.get("continuations").and_then(Value::as_array)
        {
            for c in conts {
                for key in [
                    "reloadContinuationData",
                    "invalidationContinuationData",
                    "timedContinuationData",
                    "liveChatReplayContinuationData",
                ] {
                    if let Some(token) = c
                        .get(key)
                        .and_then(|d| d.get("continuation"))
                        .and_then(Value::as_str)
                    {
                        return Some(token.to_string());
                    }
                }
            }
        }
        offset = obj_start;
    }

    // Fallback for popout HTML where reloadContinuationData appears directly.
    extract_json_string_field(html, "continuation")
}

fn extract_next_continuation(lc: &Value) -> Option<(String, u64)> {
    let conts = lc.get("continuations")?.as_array()?;
    for c in conts {
        for key in [
            "invalidationContinuationData",
            "timedContinuationData",
            "reloadContinuationData",
            "liveChatReplayContinuationData",
        ] {
            if let Some(data) = c.get(key)
                && let Some(token) = data.get("continuation").and_then(Value::as_str)
            {
                let timeout = data
                    .get("timeoutMs")
                    .and_then(Value::as_u64)
                    .unwrap_or(3000);
                return Some((token.to_string(), timeout));
            }
        }
    }
    None
}

fn extract_json_string_field(text: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\":\"");
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let mut end = 0usize;
    let bytes = rest.as_bytes();
    while end < bytes.len() {
        if bytes[end] == b'\\' {
            end += 2;
            continue;
        }
        if bytes[end] == b'"' {
            let quoted = format!("\"{}\"", &rest[..end]);
            return serde_json::from_str::<String>(&quoted).ok();
        }
        end += 1;
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn build_innertube_message(
    id: String,
    author_channel_id: String,
    kind: MessageKind,
    author: String,
    timestamp: String,
    text: String,
    amount: Option<String>,
    badges: AuthorBadges,
) -> (String, ChatMessage) {
    let color = author_color(&author_channel_id, &author);
    (
        id.clone(),
        ChatMessage {
            id,
            author_channel_id,
            kind,
            author,
            color,
            timestamp,
            text,
            amount,
            badges,
            is_question: false,
            is_mention: false,
            deleted: false,
        },
    )
}

fn parse_action(action: &Value) -> Option<(String, ChatMessage)> {
    let item = action.pointer("/addChatItemAction/item")?;

    if let Some(r) = item.get("liveChatTextMessageRenderer") {
        let id = r.get("id")?.as_str()?.to_string();
        let (author, channel_id, badges) = parse_author(r);
        let text = extract_runs_text(r.get("message"));
        let timestamp = format_usec(r.get("timestampUsec").and_then(Value::as_str));
        return Some(build_innertube_message(
            id,
            channel_id,
            MessageKind::Text,
            author,
            timestamp,
            text,
            None,
            badges,
        ));
    }

    if let Some(r) = item.get("liveChatPaidMessageRenderer") {
        let id = r.get("id")?.as_str()?.to_string();
        let (author, channel_id, badges) = parse_author(r);
        let amount = r
            .pointer("/purchaseAmountText/simpleText")
            .and_then(Value::as_str)
            .unwrap_or("SUPER CHAT")
            .to_string();
        let text = extract_runs_text(r.get("message"));
        let timestamp = format_usec(r.get("timestampUsec").and_then(Value::as_str));
        return Some(build_innertube_message(
            id,
            channel_id,
            MessageKind::SuperChat,
            author,
            timestamp,
            text,
            Some(amount),
            badges,
        ));
    }

    if let Some(r) = item.get("liveChatPaidStickerRenderer") {
        let id = r.get("id")?.as_str()?.to_string();
        let (author, channel_id, badges) = parse_author(r);
        let amount = r
            .pointer("/purchaseAmountText/simpleText")
            .and_then(Value::as_str)
            .unwrap_or("STICKER")
            .to_string();
        let label = r
            .pointer("/sticker/accessibility/accessibilityData/label")
            .and_then(Value::as_str)
            .unwrap_or("sent a Super Sticker")
            .to_string();
        let timestamp = format_usec(r.get("timestampUsec").and_then(Value::as_str));
        return Some(build_innertube_message(
            id,
            channel_id,
            MessageKind::SuperSticker,
            author,
            timestamp,
            label,
            Some(amount),
            badges,
        ));
    }

    if let Some(r) = item.get("liveChatMembershipItemRenderer") {
        let id = r.get("id")?.as_str()?.to_string();
        let (author, channel_id, badges) = parse_author(r);
        let primary = extract_runs_text(r.get("headerPrimaryText"));
        let sub = extract_runs_text(r.get("headerSubtext"));
        let body = extract_runs_text(r.get("message"));
        let mut parts = Vec::new();
        if !primary.is_empty() {
            parts.push(primary);
        } else if !sub.is_empty() {
            parts.push(sub);
        } else {
            parts.push("became a new member".to_string());
        }
        if !body.is_empty() {
            parts.push(body);
        }
        let kind = if r.get("headerPrimaryText").is_some() {
            MessageKind::MemberMilestone
        } else {
            MessageKind::NewMember
        };
        let timestamp = format_usec(r.get("timestampUsec").and_then(Value::as_str));
        return Some(build_innertube_message(
            id,
            channel_id,
            kind,
            author,
            timestamp,
            parts.join(" · "),
            None,
            badges,
        ));
    }

    if let Some(r) = item.get("liveChatSponsorshipsGiftPurchaseAnnouncementRenderer") {
        let id = r.get("id")?.as_str()?.to_string();
        let header = r.pointer("/header/liveChatSponsorshipsHeaderRenderer");
        let author = header
            .and_then(|h| h.pointer("/authorName/simpleText"))
            .and_then(Value::as_str)
            .unwrap_or("someone")
            .to_string();
        let channel_id = r
            .get("authorExternalChannelId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let text = extract_runs_text(header.and_then(|h| h.get("primaryText")));
        let timestamp = format_usec(r.get("timestampUsec").and_then(Value::as_str));
        return Some(build_innertube_message(
            id,
            channel_id,
            MessageKind::MembershipGift,
            author,
            timestamp,
            if text.is_empty() {
                "gifted memberships".to_string()
            } else {
                text
            },
            None,
            AuthorBadges::default(),
        ));
    }

    if let Some(r) = item.get("liveChatSponsorshipsGiftRedemptionAnnouncementRenderer") {
        let id = r.get("id")?.as_str()?.to_string();
        let (author, channel_id, badges) = parse_author(r);
        let text = extract_runs_text(r.get("message"));
        let timestamp = format_usec(r.get("timestampUsec").and_then(Value::as_str));
        return Some(build_innertube_message(
            id,
            channel_id,
            MessageKind::NewMember,
            author,
            timestamp,
            if text.is_empty() {
                "received a gifted membership".to_string()
            } else {
                text
            },
            None,
            badges,
        ));
    }

    None
}

fn parse_author(r: &Value) -> (String, String, AuthorBadges) {
    let author = r
        .pointer("/authorName/simpleText")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("unknown")
        .to_string();

    let channel_id = r
        .get("authorExternalChannelId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let mut badges = AuthorBadges::default();
    if let Some(arr) = r.get("authorBadges").and_then(Value::as_array) {
        for badge in arr {
            let Some(br) = badge.get("liveChatAuthorBadgeRenderer") else {
                continue;
            };
            if let Some(icon) = br.pointer("/icon/iconType").and_then(Value::as_str) {
                match icon {
                    "OWNER" => badges.is_owner = true,
                    "MODERATOR" => badges.is_moderator = true,
                    "VERIFIED" => badges.is_verified = true,
                    _ => {}
                }
            }
            let tooltip = br
                .get("tooltip")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            if br.get("customThumbnail").is_some() || tooltip.contains("member") {
                badges.is_member = true;
            }
        }
    }

    (author, channel_id, badges)
}

fn extract_runs_text(msg: Option<&Value>) -> String {
    let Some(msg) = msg else {
        return String::new();
    };
    if let Some(simple) = msg.get("simpleText").and_then(Value::as_str) {
        return expand_shortcodes(simple);
    }
    let Some(runs) = msg.get("runs").and_then(Value::as_array) else {
        return String::new();
    };

    let mut out = String::new();
    for run in runs {
        if let Some(t) = run.get("text").and_then(Value::as_str) {
            out.push_str(t);
        } else if let Some(emoji) = run.get("emoji") {
            let is_custom = emoji
                .get("isCustomEmoji")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let emoji_id = emoji.get("emojiId").and_then(Value::as_str).unwrap_or("");
            let shortcut = emoji
                .get("shortcuts")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .unwrap_or("");

            if !is_custom && !emoji_id.is_empty() && !emoji_id.contains('/') {
                out.push_str(emoji_id);
            } else if !shortcut.is_empty() {
                out.push_str(&expand_shortcodes(shortcut));
            } else if !emoji_id.is_empty() {
                out.push_str(&expand_shortcodes(emoji_id));
            }
        }
    }
    out
}

fn format_usec(raw: Option<&str>) -> String {
    if let Some(s) = raw
        && let Ok(usec) = s.parse::<i64>()
        && let Some(dt) = DateTime::from_timestamp_micros(usec)
    {
        return dt.with_timezone(&Local).format("%I:%M %p").to_string();
    }
    Local::now().format("%I:%M %p").to_string()
}

pub async fn resolve_innertube_video_id(http: &reqwest::Client, raw: &str) -> Result<String> {
    if let Some(id) = crate::youtube::parse_video_id_sync(raw) {
        return Ok(id);
    }

    let trimmed = raw.trim();
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&candidate)
        .with_context(|| format!("Invalid YouTube URL or video ID: {trimmed}"))?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if !host.contains("youtube") {
        bail!("Could not extract a YouTube video ID from `{trimmed}`");
    }

    let html = http
        .get(parsed.as_str())
        .header("User-Agent", DESKTOP_UA)
        .header("Cookie", "CONSENT=YES+cb")
        .send()
        .await
        .context("Failed to resolve channel live URL")?
        .text()
        .await
        .unwrap_or_default();

    if let Some(idx) = html.find("https://www.youtube.com/watch?v=") {
        let rest = &html[idx + "https://www.youtube.com/watch?v=".len()..];
        let id: String = rest.chars().take(11).collect();
        if id.len() == 11
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Ok(id);
        }
    }

    bail!("Could not find an active stream video ID at `{trimmed}`")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_text_and_custom_emoji_runs() {
        let msg = json!({
            "runs": [
                {"text": "hi "},
                {"emoji": {"emojiId": "🔥", "shortcuts": [":fire:"]}},
                {"text": " "},
                {"emoji": {"emojiId": "UCxyz/123", "isCustomEmoji": true, "shortcuts": [":face-orange-frowning:"]}}
            ]
        });
        assert_eq!(extract_runs_text(Some(&msg)), "hi 🔥 ☹️");
    }

    #[tokio::test]
    #[ignore = "hits live YouTube endpoint"]
    async fn live_innertube_smoke() {
        let http = reqwest::Client::builder()
            .user_agent(concat!(env!("CARGO_PKG_NAME"), "/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap();
        let vid = resolve_innertube_video_id(&http, "https://www.youtube.com/@LofiGirl/live")
            .await
            .expect("resolve video id");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let http_clone = http.clone();
        let handle = tokio::spawn(async move {
            run_innertube_session(&http_clone, &vid, &tx).await;
        });

        let mut got_meta = false;
        let mut got_msgs = 0usize;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_secs(3), rx.recv()).await {
                match ev {
                    WorkerEvent::Metadata(m) => {
                        println!("META: {} | {} | {:?}", m.title, m.channel, m.concurrent_viewers);
                        got_meta = true;
                    }
                    WorkerEvent::Messages(batch) => {
                        got_msgs += batch.len();
                        for m in batch.iter().take(3) {
                            println!("MSG: [{}] {}: {}", m.timestamp, m.author, m.text);
                        }
                        if got_meta && got_msgs > 0 {
                            break;
                        }
                    }
                    WorkerEvent::Error(e) => panic!("worker error: {e}"),
                    WorkerEvent::Ended(r) => panic!("ended unexpectedly: {r}"),
                    WorkerEvent::Connecting
                    | WorkerEvent::SelfNeedles(_)
                    | WorkerEvent::Deleted(_)
                    | WorkerEvent::ActionFeedback(_) => {}
                }
            }
        }
        handle.abort();
        assert!(got_meta);
        assert!(got_msgs > 0);
    }
}
