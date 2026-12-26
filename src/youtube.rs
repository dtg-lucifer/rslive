use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::sync::watch;
use url::Url;

use crate::auth::{AuthCredential, AuthManager};
use crate::emoji::expand_shortcodes;
use crate::model::{AuthorBadges, ChatMessage, MessageKind, SeenIds, StreamMeta, author_color};

const VIDEOS_API_URL: &str = "https://www.googleapis.com/youtube/v3/videos";
const LIVE_CHAT_MESSAGES_URL: &str = "https://www.googleapis.com/youtube/v3/liveChat/messages";
const LIVE_CHAT_BANS_URL: &str = "https://www.googleapis.com/youtube/v3/liveChat/bans";
const CHANNELS_API_URL: &str = "https://www.googleapis.com/youtube/v3/channels";

#[derive(Debug, Clone)]
pub enum WorkerEvent {
    Connecting,
    Metadata(StreamMeta),
    SelfNeedles(Vec<String>),
    Messages(Vec<ChatMessage>),
    Deleted(String),
    ActionFeedback(String),
    Ended(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub enum ModCommand {
    SendMessage(String),
    DeleteMessage(String),
    TimeoutUser {
        channel_id: String,
        author: String,
        seconds: u64,
    },
    BanUser {
        channel_id: String,
        author: String,
    },
}

#[derive(Debug, Deserialize)]
struct ChannelsListResponse {
    #[serde(default)]
    items: Vec<ChannelItem>,
}

#[derive(Debug, Deserialize)]
struct ChannelItem {
    snippet: Option<ChannelSnippet>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChannelSnippet {
    title: Option<String>,
    custom_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiErrorEnvelope {
    error: ApiErrorBody,
}

#[derive(Debug, Deserialize)]
struct ApiErrorBody {
    code: Option<u16>,
    message: Option<String>,
    #[serde(default)]
    errors: Vec<ApiErrorItem>,
}

#[derive(Debug, Deserialize)]
struct ApiErrorItem {
    reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct VideosListResponse {
    #[serde(default)]
    items: Vec<VideoItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoItem {
    id: String,
    snippet: Option<VideoSnippet>,
    live_streaming_details: Option<LiveStreamingDetails>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoSnippet {
    title: Option<String>,
    channel_title: Option<String>,
    live_broadcast_content: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveStreamingDetails {
    concurrent_viewers: Option<String>,
    active_live_chat_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveChatMessagesResponse {
    polling_interval_millis: Option<u64>,
    next_page_token: Option<String>,
    offline_at: Option<String>,
    #[serde(default)]
    items: Vec<LiveChatItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveChatItem {
    id: String,
    snippet: Option<LiveChatSnippet>,
    author_details: Option<LiveChatAuthor>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveChatSnippet {
    #[serde(rename = "type")]
    kind: Option<String>,
    published_at: Option<String>,
    display_message: Option<String>,
    text_message_details: Option<TextMessageDetails>,
    super_chat_details: Option<SuperChatDetails>,
    super_sticker_details: Option<SuperStickerDetails>,
    new_sponsor_details: Option<NewSponsorDetails>,
    member_milestone_chat_details: Option<MemberMilestoneChatDetails>,
    membership_gifting_details: Option<MembershipGiftingDetails>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextMessageDetails {
    message_text: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SuperChatDetails {
    amount_display_string: Option<String>,
    user_comment: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SuperStickerDetails {
    amount_display_string: Option<String>,
    super_sticker_metadata: Option<SuperStickerMetadata>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SuperStickerMetadata {
    alt_text: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewSponsorDetails {
    member_level_name: Option<String>,
    is_upgrade: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MemberMilestoneChatDetails {
    member_level_name: Option<String>,
    member_month: Option<u32>,
    user_comment: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MembershipGiftingDetails {
    gift_memberships_count: Option<u32>,
    gift_memberships_level_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LiveChatAuthor {
    channel_id: Option<String>,
    display_name: Option<String>,
    is_verified: Option<bool>,
    is_chat_owner: Option<bool>,
    is_chat_sponsor: Option<bool>,
    is_chat_moderator: Option<bool>,
}

pub fn spawn_chat_worker(
    auth: Option<AuthManager>,
    mut target_rx: watch::Receiver<Option<(u64, String)>>,
    events_tx: mpsc::UnboundedSender<WorkerEvent>,
    mut mod_rx: mpsc::UnboundedReceiver<ModCommand>,
) {
    tokio::spawn(async move {
        let http = reqwest::Client::builder()
            .user_agent(concat!(env!("CARGO_PKG_NAME"), "/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()
            .expect("reqwest client");

        loop {
            let current = target_rx.borrow_and_update().clone();
            let Some((_, raw_url)) = current else {
                tokio::select! {
                    changed = target_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                    }
                    Some(_) = mod_rx.recv() => {
                        let _ = events_tx.send(WorkerEvent::ActionFeedback(
                            "Connect to a live stream first".to_string(),
                        ));
                    }
                }
                continue;
            };

            let _ = events_tx.send(WorkerEvent::Connecting);

            tokio::select! {
                _ = run_stream_session(&http, auth.as_ref(), &raw_url, &events_tx, &mut mod_rx) => {
                    if target_rx.changed().await.is_err() {
                        break;
                    }
                }
                changed = target_rx.changed() => {
                    if changed.is_err() {
                        break;
                    }
                }
            }
        }
    });
}

async fn run_stream_session(
    http: &reqwest::Client,
    auth: Option<&AuthManager>,
    raw_url: &str,
    events_tx: &mpsc::UnboundedSender<WorkerEvent>,
    mod_rx: &mut mpsc::UnboundedReceiver<ModCommand>,
) {
    let Some(auth) = auth else {
        match crate::innertube::resolve_innertube_video_id(http, raw_url).await {
            Ok(video_id) => {
                crate::innertube::run_innertube_session(http, &video_id, events_tx).await;
            }
            Err(err) => {
                let _ = events_tx.send(WorkerEvent::Error(err.to_string()));
            }
        }
        return;
    };

    if auth.is_oauth()
        && let Ok(needles) = fetch_self_channel_needles(http, auth).await
        && !needles.is_empty()
    {
        let _ = events_tx.send(WorkerEvent::SelfNeedles(needles));
    }

    let video_id = match resolve_video_id(http, raw_url).await {
        Ok(id) => id,
        Err(err) => {
            let _ = events_tx.send(WorkerEvent::Error(err.to_string()));
            return;
        }
    };

    let (meta, active_chat_id) = match fetch_video_details(http, auth, &video_id).await {
        Ok(Some((meta, Some(chat_id)))) => (meta, chat_id),
        Ok(Some((meta, None))) => {
            let _ = events_tx.send(WorkerEvent::Metadata(meta));
            let _ = events_tx.send(WorkerEvent::Ended(
                "No active live chat on this video (ended, upcoming, or chat disabled)".to_string(),
            ));
            return;
        }
        Ok(None) => {
            let _ = events_tx.send(WorkerEvent::Error(format!(
                "Video `{video_id}` not found"
            )));
            return;
        }
        Err(err) => {
            let _ = events_tx.send(WorkerEvent::Error(err.to_string()));
            return;
        }
    };

    let _ = events_tx.send(WorkerEvent::Metadata(meta));

    let mut page_token: Option<String> = None;
    let mut seen_ids = SeenIds::new(1000);
    let mut last_meta_refresh = Instant::now();
    let mut consecutive_errors = 0u32;

    loop {
        match fetch_chat_page(http, auth, &active_chat_id, page_token.as_deref()).await {
            Ok(resp) => {
                consecutive_errors = 0;
                page_token = resp.next_page_token;

                let mut batch = Vec::new();
                let mut chat_ended = resp.offline_at.is_some();

                for item in resp.items {
                    if !seen_ids.insert(item.id.clone()) {
                        continue;
                    }
                    if let Some(kind) = item
                        .snippet
                        .as_ref()
                        .and_then(|s| s.kind.as_deref())
                        && kind == "chatEndedEvent"
                    {
                        chat_ended = true;
                        continue;
                    }
                    if let Some(msg) = convert_chat_item(item) {
                        batch.push(msg);
                    }
                }

                if !batch.is_empty() {
                    let _ = events_tx.send(WorkerEvent::Messages(batch));
                }

                if chat_ended {
                    let _ = events_tx.send(WorkerEvent::Ended(
                        "Live stream chat has ended".to_string(),
                    ));
                    return;
                }

                if last_meta_refresh.elapsed() >= Duration::from_secs(30) {
                    last_meta_refresh = Instant::now();
                    if let Ok(Some((fresh_meta, _))) =
                        fetch_video_details(http, auth, &video_id).await
                    {
                        let _ = events_tx.send(WorkerEvent::Metadata(fresh_meta));
                    }
                }

                let wait_ms = resp.polling_interval_millis.unwrap_or(5000).clamp(1500, 30_000);
                let sleep_until = tokio::time::Instant::now() + Duration::from_millis(wait_ms);
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep_until(sleep_until) => break,
                        Some(cmd) = mod_rx.recv() => {
                            handle_mod_command(http, auth, &active_chat_id, cmd, &mut seen_ids, events_tx).await;
                        }
                    }
                }
            }
            Err(err) => {
                consecutive_errors += 1;
                let msg = err.to_string();
                if msg.contains("liveChatEnded")
                    || msg.contains("liveChatNotFound")
                    || msg.contains("quotaExceeded")
                    || consecutive_errors >= 5
                {
                    let _ = events_tx.send(WorkerEvent::Error(msg));
                    return;
                }
                let sleep_until =
                    tokio::time::Instant::now() + Duration::from_secs(3 * u64::from(consecutive_errors));
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep_until(sleep_until) => break,
                        Some(cmd) = mod_rx.recv() => {
                            handle_mod_command(http, auth, &active_chat_id, cmd, &mut seen_ids, events_tx).await;
                        }
                    }
                }
            }
        }
    }
}

async fn handle_mod_command(
    http: &reqwest::Client,
    auth: &AuthManager,
    live_chat_id: &str,
    cmd: ModCommand,
    seen_ids: &mut SeenIds,
    events_tx: &mpsc::UnboundedSender<WorkerEvent>,
) {
    if !auth.is_oauth() {
        let _ = events_tx.send(WorkerEvent::ActionFeedback(
            "OAuth secret.json required for sending or moderating".to_string(),
        ));
        return;
    }

    match cmd {
        ModCommand::SendMessage(text) => {
            let body = json!({
                "snippet": {
                    "liveChatId": live_chat_id,
                    "type": "textMessageEvent",
                    "textMessageDetails": { "messageText": text }
                }
            });
            match api_request_json::<LiveChatItem>(
                http,
                auth,
                Method::POST,
                LIVE_CHAT_MESSAGES_URL,
                &[("part", "snippet,authorDetails")],
                Some(&body),
            )
            .await
            {
                Ok(item) => {
                    seen_ids.insert(item.id.clone());
                    if let Some(msg) = convert_chat_item(item) {
                        let _ = events_tx.send(WorkerEvent::Messages(vec![msg]));
                    }
                    let _ = events_tx.send(WorkerEvent::ActionFeedback("Sent message".to_string()));
                }
                Err(err) => {
                    let _ = events_tx.send(WorkerEvent::ActionFeedback(format!("Send failed: {err}")));
                }
            }
        }
        ModCommand::DeleteMessage(msg_id) => {
            match api_request_empty(
                http,
                auth,
                Method::DELETE,
                LIVE_CHAT_MESSAGES_URL,
                &[("id", msg_id.as_str())],
                None,
            )
            .await
            {
                Ok(()) => {
                    let _ = events_tx.send(WorkerEvent::Deleted(msg_id));
                    let _ = events_tx.send(WorkerEvent::ActionFeedback("Deleted message".to_string()));
                }
                Err(err) => {
                    let _ = events_tx.send(WorkerEvent::ActionFeedback(format!("Delete failed: {err}")));
                }
            }
        }
        ModCommand::TimeoutUser {
            channel_id,
            author,
            seconds,
        } => {
            let body = json!({
                "snippet": {
                    "liveChatId": live_chat_id,
                    "type": "temporary",
                    "banDurationSeconds": seconds,
                    "bannedUserDetails": { "channelId": channel_id }
                }
            });
            match api_request_empty(
                http,
                auth,
                Method::POST,
                LIVE_CHAT_BANS_URL,
                &[("part", "snippet")],
                Some(&body),
            )
            .await
            {
                Ok(()) => {
                    let _ = events_tx.send(WorkerEvent::ActionFeedback(format!(
                        "Timed out {author} ({}m)",
                        seconds / 60
                    )));
                }
                Err(err) => {
                    let _ = events_tx.send(WorkerEvent::ActionFeedback(format!("Timeout failed: {err}")));
                }
            }
        }
        ModCommand::BanUser { channel_id, author } => {
            let body = json!({
                "snippet": {
                    "liveChatId": live_chat_id,
                    "type": "permanent",
                    "bannedUserDetails": { "channelId": channel_id }
                }
            });
            match api_request_empty(
                http,
                auth,
                Method::POST,
                LIVE_CHAT_BANS_URL,
                &[("part", "snippet")],
                Some(&body),
            )
            .await
            {
                Ok(()) => {
                    let _ = events_tx.send(WorkerEvent::ActionFeedback(format!("Banned {author}")));
                }
                Err(err) => {
                    let _ = events_tx.send(WorkerEvent::ActionFeedback(format!("Ban failed: {err}")));
                }
            }
        }
    }
}

async fn fetch_self_channel_needles(
    http: &reqwest::Client,
    auth: &AuthManager,
) -> Result<Vec<String>> {
    let resp: ChannelsListResponse = api_get_json(
        http,
        auth,
        CHANNELS_API_URL,
        &[("part", "snippet"), ("mine", "true")],
    )
    .await?;
    let mut out = Vec::new();
    if let Some(snippet) = resp.items.into_iter().next().and_then(|c| c.snippet) {
        if let Some(custom_url) = snippet.custom_url {
            out.push(custom_url);
        }
        if let Some(title) = snippet.title {
            out.push(title);
        }
    }
    Ok(out)
}

async fn api_get_json<T: for<'de> Deserialize<'de>>(
    http: &reqwest::Client,
    auth: &AuthManager,
    base_url: &str,
    params: &[(&str, &str)],
) -> Result<T> {
    api_request_json(http, auth, Method::GET, base_url, params, None).await
}

async fn api_send(
    http: &reqwest::Client,
    auth: &AuthManager,
    method: Method,
    base_url: &str,
    params: &[(&str, &str)],
    json_body: Option<&Value>,
) -> Result<reqwest::Response> {
    let mut retried_auth = false;
    loop {
        let cred = auth.credential().await?;
        let mut req = http.request(method.clone(), base_url).query(params);
        req = match &cred {
            AuthCredential::Bearer(token) => req.bearer_auth(token),
            AuthCredential::ApiKey(key) => req.query(&[("key", key.as_str())]),
        };
        if let Some(body) = json_body {
            req = req.json(body);
        }

        let resp = req.send().await.context("HTTP request to YouTube API failed")?;
        let status = resp.status();

        if status.as_u16() == 401 && !retried_auth {
            retried_auth = true;
            auth.refresh_credential().await?;
            continue;
        }

        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            if let Ok(err_env) = serde_json::from_str::<ApiErrorEnvelope>(&body) {
                let reason = err_env
                    .error
                    .errors
                    .first()
                    .and_then(|e| e.reason.as_deref())
                    .unwrap_or("apiError");
                let msg = err_env
                    .error
                    .message
                    .unwrap_or_else(|| "Unknown YouTube API error".to_string());
                let code = err_env.error.code.unwrap_or(status.as_u16());
                bail!("YouTube API {code} ({reason}): {msg}");
            }
            bail!("YouTube API HTTP {status}: {body}");
        }

        return Ok(resp);
    }
}

async fn api_request_json<T: for<'de> Deserialize<'de>>(
    http: &reqwest::Client,
    auth: &AuthManager,
    method: Method,
    base_url: &str,
    params: &[(&str, &str)],
    json_body: Option<&Value>,
) -> Result<T> {
    let resp = api_send(http, auth, method, base_url, params, json_body).await?;
    resp.json::<T>()
        .await
        .context("Failed to decode YouTube API JSON response")
}

async fn api_request_empty(
    http: &reqwest::Client,
    auth: &AuthManager,
    method: Method,
    base_url: &str,
    params: &[(&str, &str)],
    json_body: Option<&Value>,
) -> Result<()> {
    api_send(http, auth, method, base_url, params, json_body).await?;
    Ok(())
}

async fn fetch_video_details(
    http: &reqwest::Client,
    auth: &AuthManager,
    video_id: &str,
) -> Result<Option<(StreamMeta, Option<String>)>> {
    let resp: VideosListResponse = api_get_json(
        http,
        auth,
        VIDEOS_API_URL,
        &[("part", "liveStreamingDetails,snippet"), ("id", video_id)],
    )
    .await?;

    let Some(item) = resp.items.into_iter().next() else {
        return Ok(None);
    };

    let snippet = item.snippet;
    let title = snippet
        .as_ref()
        .and_then(|s| s.title.clone())
        .unwrap_or_else(|| video_id.to_string());
    let channel = snippet
        .as_ref()
        .and_then(|s| s.channel_title.clone())
        .unwrap_or_default();
    let broadcast = snippet
        .as_ref()
        .and_then(|s| s.live_broadcast_content.as_deref())
        .unwrap_or("none");

    let details = item.live_streaming_details;
    let viewers = details
        .as_ref()
        .and_then(|d| d.concurrent_viewers.as_deref())
        .and_then(|v| v.parse::<u64>().ok());
    let active_chat_id = details
        .and_then(|d| d.active_live_chat_id)
        .filter(|id| !id.is_empty());

    if active_chat_id.is_none() && broadcast == "upcoming" {
        bail!("Stream is upcoming; live chat is not active yet");
    }

    Ok(Some((
        StreamMeta {
            video_id: item.id,
            title,
            channel,
            concurrent_viewers: viewers,
        },
        active_chat_id,
    )))
}

async fn fetch_chat_page(
    http: &reqwest::Client,
    auth: &AuthManager,
    live_chat_id: &str,
    page_token: Option<&str>,
) -> Result<LiveChatMessagesResponse> {
    let mut params = vec![
        ("liveChatId", live_chat_id),
        ("part", "snippet,authorDetails"),
        ("maxResults", "200"),
    ];
    if let Some(token) = page_token {
        params.push(("pageToken", token));
    }
    api_get_json(http, auth, LIVE_CHAT_MESSAGES_URL, &params).await
}

fn convert_chat_item(item: LiveChatItem) -> Option<ChatMessage> {
    let snippet = item.snippet?;
    let kind_str = snippet.kind.as_deref().unwrap_or("textMessageEvent");
    let author = item.author_details.unwrap_or(LiveChatAuthor {
        channel_id: None,
        display_name: None,
        is_verified: None,
        is_chat_owner: None,
        is_chat_sponsor: None,
        is_chat_moderator: None,
    });

    let name = author
        .display_name
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    let channel_id = author.channel_id.unwrap_or_default();
    let color = author_color(&channel_id, &name);
    let timestamp = format_timestamp(snippet.published_at.as_deref());
    let badges = AuthorBadges {
        is_owner: author.is_chat_owner.unwrap_or(false),
        is_moderator: author.is_chat_moderator.unwrap_or(false),
        is_member: author.is_chat_sponsor.unwrap_or(false),
        is_verified: author.is_verified.unwrap_or(false),
    };

    let (kind, raw_text, amount) = match kind_str {
        "superChatEvent" => {
            let sc = snippet.super_chat_details;
            let amt = sc
                .as_ref()
                .and_then(|d| d.amount_display_string.clone())
                .or_else(|| Some("SUPER CHAT".to_string()));
            let body = sc
                .and_then(|d| d.user_comment)
                .or(snippet.display_message)
                .unwrap_or_default();
            (MessageKind::SuperChat, body, amt)
        }
        "superStickerEvent" => {
            let st = snippet.super_sticker_details;
            let amt = st
                .as_ref()
                .and_then(|d| d.amount_display_string.clone())
                .or_else(|| Some("STICKER".to_string()));
            let alt = st
                .and_then(|d| d.super_sticker_metadata)
                .and_then(|m| m.alt_text)
                .unwrap_or_else(|| "sent a Super Sticker".to_string());
            (MessageKind::SuperSticker, alt, amt)
        }
        "newSponsorEvent" => {
            let ns = snippet.new_sponsor_details;
            let text = match ns {
                Some(d) if d.is_upgrade.unwrap_or(false) => {
                    format!(
                        "upgraded membership to {}",
                        d.member_level_name.unwrap_or_else(|| "Member".to_string())
                    )
                }
                Some(d) => {
                    format!(
                        "became a new member ({})",
                        d.member_level_name.unwrap_or_else(|| "Member".to_string())
                    )
                }
                None => "became a new member".to_string(),
            };
            (MessageKind::NewMember, text, None)
        }
        "memberMilestoneChatEvent" => {
            let mm = snippet.member_milestone_chat_details;
            let months = mm.as_ref().and_then(|d| d.member_month).unwrap_or(1);
            let level = mm
                .as_ref()
                .and_then(|d| d.member_level_name.clone())
                .unwrap_or_else(|| "Member".to_string());
            let comment = mm
                .and_then(|d| d.user_comment)
                .or(snippet.display_message)
                .unwrap_or_default();
            let text = if comment.is_empty() {
                format!("{months} mo ({level})")
            } else {
                format!("{months} mo ({level}) · {comment}")
            };
            (MessageKind::MemberMilestone, text, None)
        }
        "membershipGiftingEvent" => {
            let mg = snippet.membership_gifting_details;
            let count = mg.as_ref().and_then(|d| d.gift_memberships_count).unwrap_or(1);
            let level = mg
                .and_then(|d| d.gift_memberships_level_name)
                .unwrap_or_else(|| "member".to_string());
            (
                MessageKind::MembershipGift,
                format!("gifted {count} {level} memberships"),
                None,
            )
        }
        "giftMembershipReceivedEvent" => {
            let text = snippet
                .display_message
                .unwrap_or_else(|| "received a gifted membership".to_string());
            (MessageKind::NewMember, text, None)
        }
        "userBannedEvent" | "messageDeletedEvent" | "messageRetractedEvent" => return None,
        _ => {
            let body = snippet
                .text_message_details
                .and_then(|t| t.message_text)
                .or(snippet.display_message)
                .unwrap_or_default();
            (MessageKind::Text, body, None)
        }
    };

    Some(ChatMessage {
        id: item.id,
        author_channel_id: channel_id,
        kind,
        author: name,
        color,
        timestamp,
        text: expand_shortcodes(&raw_text),
        amount,
        badges,
        is_question: false,
        is_mention: false,
        deleted: false,
    })
}

fn format_timestamp(raw: Option<&str>) -> String {
    if let Some(s) = raw
        && let Ok(dt) = DateTime::parse_from_rfc3339(s)
    {
        return dt.with_timezone(&Local).format("%I:%M %p").to_string();
    }
    Local::now().format("%I:%M %p").to_string()
}

pub fn parse_video_id_sync(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if trimmed.is_empty() {
        return None;
    }

    if is_video_id(trimmed) {
        return Some(trimmed.to_string());
    }

    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };

    let parsed = Url::parse(&candidate).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|seg| !seg.is_empty()).collect())
        .unwrap_or_default();

    if matches!(host, "youtu.be" | "y2u.be")
        && let Some(first) = segments.first()
        && is_video_id(first)
    {
        return Some((*first).to_string());
    }

    if host.contains("youtube") || host.ends_with("youtube-nocookie.com") {
        for (k, v) in parsed.query_pairs() {
            if k == "v" && is_video_id(&v) {
                return Some(v.into_owned());
            }
        }
        if segments.len() >= 2
            && matches!(segments[0], "live" | "embed" | "shorts" | "v")
            && is_video_id(segments[1])
        {
            return Some(segments[1].to_string());
        }
        if segments.len() == 1 && is_video_id(segments[0]) {
            return Some(segments[0].to_string());
        }
    }

    None
}

async fn resolve_video_id(http: &reqwest::Client, raw: &str) -> Result<String> {
    if let Some(id) = parse_video_id_sync(raw) {
        return Ok(id);
    }

    // Fallback for channel /@handle/live or /channel/UC.../live URLs:
    let trimmed = raw.trim();
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };

    let parsed = Url::parse(&candidate)
        .with_context(|| format!("Invalid YouTube URL or video ID: {trimmed}"))?;

    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if !host.contains("youtube") {
        bail!("Could not extract a YouTube video ID from `{trimmed}`");
    }

    let html = http
        .get(parsed.as_str())
        .send()
        .await
        .context("Failed to resolve channel live URL")?
        .text()
        .await
        .unwrap_or_default();

    // Look for canonical watch?v=VIDEOID in the HTML.
    if let Some(idx) = html.find("https://www.youtube.com/watch?v=") {
        let rest = &html[idx + "https://www.youtube.com/watch?v=".len()..];
        let id: String = rest.chars().take(11).collect();
        if is_video_id(&id) {
            return Ok(id);
        }
    }

    bail!("Could not extract an active YouTube video ID from `{trimmed}`")
}

fn is_video_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::parse_video_id_sync;

    #[test]
    fn parses_various_youtube_urls() {
        assert_eq!(
            parse_video_id_sync("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            parse_video_id_sync("https://youtu.be/dQw4w9WgXcQ?t=10"),
            Some("dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            parse_video_id_sync("https://youtube.com/live/dQw4w9WgXcQ?feature=share"),
            Some("dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            parse_video_id_sync("dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            parse_video_id_sync("https://www.youtube.com/@lofi/live"),
            None
        );
    }
}
