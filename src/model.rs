use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::style::Color;
use serde::Serialize;

/// Hard upper bound on chat messages retained in memory.
pub const MAX_RETAINED_MESSAGES: usize = 200;

/// Bounded FIFO deduplication cache so long streams use flat memory.
pub struct SeenIds {
    set: HashSet<String>,
    order: VecDeque<String>,
    cap: usize,
}

impl SeenIds {
    pub fn new(cap: usize) -> Self {
        Self {
            set: HashSet::with_capacity(cap),
            order: VecDeque::with_capacity(cap),
            cap: cap.max(1),
        }
    }

    pub fn insert(&mut self, id: String) -> bool {
        if !self.set.insert(id.clone()) {
            return false;
        }
        self.order.push_back(id);
        if self.order.len() > self.cap
            && let Some(oldest) = self.order.pop_front()
        {
            self.set.remove(&oldest);
        }
        true
    }
}

/// Vivid-but-readable per-author color palette inspired by yt-tui.
const AUTHOR_PALETTE: [(u8, u8, u8); 16] = [
    (0x5e, 0xb0, 0xff),
    (0x7b, 0xd8, 0x8f),
    (0xff, 0xb4, 0x54),
    (0xff, 0x8a, 0x80),
    (0xc7, 0x92, 0xea),
    (0x4d, 0xd0, 0xe1),
    (0xf7, 0x8f, 0xb3),
    (0xa5, 0xd6, 0xa7),
    (0xff, 0xd1, 0x66),
    (0x9f, 0xa8, 0xff),
    (0x6e, 0xe7, 0xc7),
    (0xff, 0x9e, 0x64),
    (0x8e, 0xca, 0xe6),
    (0xe6, 0xb0, 0xff),
    (0xb8, 0xe9, 0x86),
    (0xf4, 0xa3, 0xc0),
];

pub fn author_color(channel_id: &str, name: &str) -> Color {
    let seed = if channel_id.is_empty() {
        name.as_bytes()
    } else {
        channel_id.as_bytes()
    };
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in seed {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let (r, g, b) = AUTHOR_PALETTE[(hash as usize) % AUTHOR_PALETTE.len()];
    Color::Rgb(r, g, b)
}

pub fn normalize_handle(raw: &str) -> String {
    raw.trim().trim_start_matches('@').to_ascii_lowercase()
}

pub fn is_question_text(text: &str) -> bool {
    // Ignore `?` inside query strings like `https://youtube.com/watch?v=...`
    for token in text.split_whitespace() {
        if (token.starts_with("http://") || token.starts_with("https://"))
            && token.contains('?')
        {
            continue;
        }
        if token.contains('?') {
            return true;
        }
    }
    false
}

pub fn matches_mention(text: &str, needles: &[String]) -> bool {
    if needles.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    needles.iter().any(|n| !n.is_empty() && lower.contains(n))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum MessageKind {
    Text,
    SuperChat,
    SuperSticker,
    NewMember,
    MemberMilestone,
    MembershipGift,
    SystemNotice,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AuthorBadges {
    pub is_owner: bool,
    pub is_moderator: bool,
    pub is_member: bool,
    pub is_verified: bool,
}

#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub id: String,
    pub author_channel_id: String,
    pub kind: MessageKind,
    pub author: String,
    pub color: Color,
    pub timestamp: String,
    pub text: String,
    pub amount: Option<String>,
    pub badges: AuthorBadges,
    pub is_question: bool,
    pub is_mention: bool,
    pub deleted: bool,
}

impl ChatMessage {
    pub fn is_important_event(&self) -> bool {
        matches!(
            self.kind,
            MessageKind::SuperChat
                | MessageKind::SuperSticker
                | MessageKind::NewMember
                | MessageKind::MemberMilestone
                | MessageKind::MembershipGift
        )
    }
}

#[derive(Debug, Serialize)]
pub struct LogEntry<'a> {
    pub id: &'a str,
    pub timestamp: &'a str,
    pub kind: &'a MessageKind,
    pub author: &'a str,
    pub author_channel_id: &'a str,
    pub amount: Option<&'a str>,
    pub text: &'a str,
    pub is_question: bool,
    pub is_mention: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionStatus {
    Idle,
    Connecting,
    Live,
    Ended,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Settings,
    Keybinds,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    HighlightQuestions,
    QuestionsOnly,
    EventsOnly,
    CleanChat,
    ShowTimestamps,
    ShowBadges,
    ToastOnMention,
    NotifyMentions,
    NotifySuperchats,
    BellEnabled,
    AddMention,
    ClearIgnored,
    ClearPin,
}

impl SettingKind {
    pub const ALL: &'static [SettingKind] = &[
        SettingKind::HighlightQuestions,
        SettingKind::QuestionsOnly,
        SettingKind::EventsOnly,
        SettingKind::CleanChat,
        SettingKind::ShowTimestamps,
        SettingKind::ShowBadges,
        SettingKind::ToastOnMention,
        SettingKind::NotifyMentions,
        SettingKind::NotifySuperchats,
        SettingKind::BellEnabled,
        SettingKind::AddMention,
        SettingKind::ClearIgnored,
        SettingKind::ClearPin,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Search,
    UrlInput,
    ReplyInput,
    PinInput,
    ConfirmBan { channel_id: String, author: String },
    Help,
}

#[derive(Debug, Clone, Default)]
pub struct StreamMeta {
    pub video_id: String,
    pub title: String,
    pub channel: String,
    pub concurrent_viewers: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct ToastNotification {
    pub author: String,
    pub color: Color,
    pub body: String,
    pub expires_at: Instant,
}

#[derive(Debug, Clone)]
pub struct StreamerOptions {
    pub streamer_mode: bool,
    pub is_oauth: bool,
    pub mention_needles: Vec<String>,
    pub ignored_users: HashSet<String>,
    pub pinned_banner: Option<String>,
    pub show_timestamps: bool,
    pub show_badges: bool,
    pub highlight_questions: bool,
    pub questions_only: bool,
    pub events_only: bool,
    pub clean_chat: bool,
    pub notify_mentions: bool,
    pub notify_superchats: bool,
    pub bell_enabled: bool,
    pub toast_on_mention: bool,
    pub log_path: Option<PathBuf>,
}

impl Default for StreamerOptions {
    fn default() -> Self {
        Self {
            streamer_mode: false,
            is_oauth: false,
            mention_needles: Vec::new(),
            ignored_users: HashSet::new(),
            pinned_banner: None,
            show_timestamps: true,
            show_badges: true,
            highlight_questions: true,
            questions_only: false,
            events_only: false,
            clean_chat: false,
            notify_mentions: false,
            notify_superchats: false,
            bell_enabled: false,
            toast_on_mention: true,
            log_path: None,
        }
    }
}

pub struct AppState {
    pub messages: VecDeque<ChatMessage>,
    pub paused_queue: VecDeque<ChatMessage>,
    pub max_history: usize,
    pub total_received: usize,

    pub status: ConnectionStatus,
    pub meta: StreamMeta,

    pub paused: bool,
    pub following: bool,
    pub scroll_line: usize,
    pub total_lines: usize,
    pub viewport_height: usize,

    pub mode: InputMode,
    pub search_query: String,
    pub search_draft: String,
    pub filter_only: bool,
    pub active_match_msg_idx: Option<usize>,

    pub url_draft: String,
    pub show_timestamps: bool,
    pub show_badges: bool,

    pub pending_g_at: Option<Instant>,
    pub pending_d_at: Option<Instant>,
    pub count_buf: String,
    pub flash_notice: Option<(String, Instant)>,

    // Normal-mode-only streamer features (disabled in --innertube mode)
    pub streamer_mode: bool,
    pub is_oauth: bool,
    pub mention_needles: Vec<String>,
    pub ignored_users: HashSet<String>,
    pub highlight_questions: bool,
    pub questions_only: bool,
    pub events_only: bool,
    pub clean_chat: bool,
    pub sticky_alert: Option<(ChatMessage, Instant)>,
    pub pinned_banner: Option<String>,
    pub selected_msg_idx: Option<usize>,
    pub reply_draft: String,
    pub pin_draft: String,
    pub notify_mentions: bool,
    pub notify_superchats: bool,
    pub bell_enabled: bool,
    pub toast_on_mention: bool,
    pub active_toast: Option<ToastNotification>,
    pub recent_msg_times: VecDeque<Instant>,
    pub settings_tab: SettingsTab,
    pub settings_cursor: usize,
    pub settings_mention_draft: Option<String>,
}

impl AppState {
    pub fn new(
        max_history: usize,
        initial_url: Option<String>,
        opts: StreamerOptions,
    ) -> Self {
        let cap = max_history.clamp(1, MAX_RETAINED_MESSAGES);
        let streamer = opts.streamer_mode;
        Self {
            messages: VecDeque::with_capacity(cap),
            paused_queue: VecDeque::with_capacity(cap),
            max_history: cap,
            total_received: 0,
            status: if initial_url.is_some() {
                ConnectionStatus::Connecting
            } else {
                ConnectionStatus::Idle
            },
            meta: StreamMeta::default(),
            paused: false,
            following: true,
            scroll_line: 0,
            total_lines: 0,
            viewport_height: 20,
            mode: if initial_url.is_some() {
                InputMode::Normal
            } else {
                InputMode::UrlInput
            },
            search_query: String::new(),
            search_draft: String::new(),
            filter_only: false,
            active_match_msg_idx: None,
            url_draft: initial_url.unwrap_or_default(),
            show_timestamps: opts.show_timestamps,
            show_badges: opts.show_badges,
            pending_g_at: None,
            pending_d_at: None,
            count_buf: String::new(),
            flash_notice: None,
            streamer_mode: streamer,
            is_oauth: streamer && opts.is_oauth,
            mention_needles: if streamer {
                opts.mention_needles
            } else {
                Vec::new()
            },
            ignored_users: if streamer {
                opts.ignored_users
            } else {
                HashSet::new()
            },
            highlight_questions: streamer && opts.highlight_questions,
            questions_only: streamer && opts.questions_only,
            events_only: streamer && opts.events_only,
            clean_chat: streamer && opts.clean_chat,
            sticky_alert: None,
            pinned_banner: if streamer { opts.pinned_banner } else { None },
            selected_msg_idx: None,
            reply_draft: String::new(),
            pin_draft: String::new(),
            notify_mentions: streamer && opts.notify_mentions,
            notify_superchats: streamer && opts.notify_superchats,
            bell_enabled: streamer && opts.bell_enabled,
            toast_on_mention: streamer && opts.toast_on_mention,
            active_toast: None,
            recent_msg_times: VecDeque::with_capacity(256),
            settings_tab: SettingsTab::Settings,
            settings_cursor: 0,
            settings_mention_draft: None,
        }
    }

    pub fn recompute_message_flags(&mut self) {
        if !self.streamer_mode {
            return;
        }
        for msg in &mut self.messages {
            if msg.kind != MessageKind::SystemNotice {
                msg.is_question = is_question_text(&msg.text);
                msg.is_mention = matches_mention(&msg.text, &self.mention_needles);
            }
        }
        for msg in &mut self.paused_queue {
            if msg.kind != MessageKind::SystemNotice {
                msg.is_question = is_question_text(&msg.text);
                msg.is_mention = matches_mention(&msg.text, &self.mention_needles);
            }
        }
    }

    pub fn add_mention_needle(&mut self, raw: &str) {
        if !self.streamer_mode {
            return;
        }
        let clean = raw.trim().to_ascii_lowercase();
        let bare = clean.trim_start_matches('@').to_string();
        if !clean.is_empty() && !self.mention_needles.contains(&clean) {
            self.mention_needles.push(clean);
        }
        if bare.len() >= 3 && !self.mention_needles.contains(&bare) {
            self.mention_needles.push(bare);
        }
    }

    pub fn set_flash(&mut self, msg: impl Into<String>) {
        self.flash_notice = Some((msg.into(), Instant::now()));
    }

    pub fn active_flash(&self) -> Option<&str> {
        self.flash_notice.as_ref().and_then(|(msg, at)| {
            if at.elapsed() < Duration::from_secs(4) {
                Some(msg.as_str())
            } else {
                None
            }
        })
    }

    pub fn active_sticky_alert(&self) -> Option<&ChatMessage> {
        if !self.streamer_mode {
            return None;
        }
        self.sticky_alert.as_ref().and_then(|(msg, at)| {
            if at.elapsed() < Duration::from_secs(25) {
                Some(msg)
            } else {
                None
            }
        })
    }

    pub fn active_toast(&self) -> Option<&ToastNotification> {
        if !self.streamer_mode {
            return None;
        }
        self.active_toast
            .as_ref()
            .filter(|t| Instant::now() < t.expires_at)
    }

    pub fn dismiss_toast(&mut self) {
        self.active_toast = None;
    }

    pub fn chat_velocity_per_min(&mut self) -> usize {
        let now = Instant::now();
        while let Some(&front) = self.recent_msg_times.front() {
            if now.duration_since(front) > Duration::from_secs(60) {
                self.recent_msg_times.pop_front();
            } else {
                break;
            }
        }
        self.recent_msg_times.len()
    }

    pub fn push_messages(&mut self, mut incoming: Vec<ChatMessage>) -> Vec<ChatMessage> {
        if incoming.is_empty() {
            return Vec::new();
        }
        self.total_received += incoming.len();

        let now = Instant::now();
        if self.streamer_mode {
            for msg in &mut incoming {
                msg.is_question = is_question_text(&msg.text);
                msg.is_mention = matches_mention(&msg.text, &self.mention_needles);
                self.recent_msg_times.push_back(now);
                if msg.is_mention && self.toast_on_mention {
                    self.active_toast = Some(ToastNotification {
                        author: msg.author.clone(),
                        color: msg.color,
                        body: msg.text.clone(),
                        expires_at: now + Duration::from_secs(6),
                    });
                }
                if msg.is_important_event() {
                    self.sticky_alert = Some((msg.clone(), now));
                }
            }
            // Keep sliding window bounded too.
            while self.recent_msg_times.len() > 2000 {
                self.recent_msg_times.pop_front();
            }
        }

        let delivered = incoming.clone();

        if self.paused {
            for msg in incoming {
                self.push_paused(msg);
            }
        } else {
            for msg in incoming {
                self.push_visible(msg);
            }
        }

        delivered
    }

    pub fn push_system_notice(&mut self, text: impl Into<String>) {
        let msg = ChatMessage {
            id: String::new(),
            author_channel_id: String::new(),
            kind: MessageKind::SystemNotice,
            author: String::new(),
            color: Color::Rgb(0x6f, 0x6f, 0x6f),
            timestamp: chrono::Local::now().format("%I:%M %p").to_string(),
            text: text.into(),
            amount: None,
            badges: AuthorBadges::default(),
            is_question: false,
            is_mention: false,
            deleted: false,
        };
        if self.paused {
            self.push_paused(msg);
        } else {
            self.push_visible(msg);
        }
    }

    fn push_paused(&mut self, msg: ChatMessage) {
        if self.paused_queue.len() >= self.max_history {
            self.paused_queue.pop_front();
        }
        self.paused_queue.push_back(msg);
    }

    fn push_visible(&mut self, msg: ChatMessage) {
        if self.messages.len() >= self.max_history {
            self.messages.pop_front();
            self.active_match_msg_idx = self.active_match_msg_idx.and_then(|i| i.checked_sub(1));
            self.selected_msg_idx = self.selected_msg_idx.and_then(|i| i.checked_sub(1));
        }
        self.messages.push_back(msg);
    }

    pub fn toggle_pause(&mut self) {
        if self.paused {
            self.resume();
        } else {
            self.pause();
        }
    }

    pub fn pause(&mut self) {
        if !self.paused {
            self.paused = true;
            self.following = false;
            self.scroll_line = self.max_scroll_line();
        }
    }

    pub fn resume(&mut self) {
        self.paused = false;
        self.following = true;
        self.selected_msg_idx = None;
        while let Some(msg) = self.paused_queue.pop_front() {
            self.push_visible(msg);
        }
    }

    pub fn clear_chat(&mut self) {
        self.messages.clear();
        self.paused_queue.clear();
        self.scroll_line = 0;
        self.total_lines = 0;
        self.active_match_msg_idx = None;
        self.selected_msg_idx = None;
        self.sticky_alert = None;
    }

    pub fn max_scroll_line(&self) -> usize {
        self.total_lines.saturating_sub(self.viewport_height)
    }

    pub fn scroll_up(&mut self, lines: usize) {
        if !self.paused {
            self.scroll_line = self.max_scroll_line();
            self.pause();
        }
        self.following = false;
        self.scroll_line = self.scroll_line.saturating_sub(lines);
    }

    pub fn scroll_down(&mut self, lines: usize) {
        let max = self.max_scroll_line();
        self.scroll_line = (self.scroll_line + lines).min(max);
    }

    pub fn jump_top(&mut self) {
        if !self.paused {
            self.pause();
        }
        self.following = false;
        self.scroll_line = 0;
    }

    pub fn jump_bottom_and_resume(&mut self) {
        self.resume();
        self.scroll_line = self.max_scroll_line();
    }

    pub fn take_count(&mut self) -> usize {
        if self.count_buf.is_empty() {
            1
        } else {
            let parsed = self.count_buf.parse::<usize>().unwrap_or(1).clamp(1, 5000);
            self.count_buf.clear();
            parsed
        }
    }

    pub fn visible_indices(&self) -> Vec<usize> {
        let needle = self.search_query.to_ascii_lowercase();
        let mut recent_clean_texts: HashSet<String> = HashSet::new();
        let mut out = Vec::with_capacity(self.messages.len());

        for (idx, m) in self.messages.iter().enumerate() {
            if m.deleted {
                continue;
            }
            if self.streamer_mode {
                if !m.author.is_empty()
                    && self.ignored_users.contains(&normalize_handle(&m.author))
                {
                    continue;
                }
                if self.questions_only && !m.is_question {
                    continue;
                }
                if self.events_only && !m.is_important_event() {
                    continue;
                }
                if self.clean_chat
                    && m.kind == MessageKind::Text
                    && !m.badges.is_owner
                    && !m.badges.is_moderator
                    && !m.badges.is_member
                    && !m.is_question
                    && !m.is_mention
                {
                    let trimmed = m.text.trim();
                    let norm = trimmed.to_ascii_lowercase();
                    if trimmed.chars().count() <= 2 || !recent_clean_texts.insert(norm) {
                        continue;
                    }
                }
            }
            if self.filter_only
                && !needle.is_empty()
                && !m.author.to_ascii_lowercase().contains(&needle)
                && !m.text.to_ascii_lowercase().contains(&needle)
            {
                continue;
            }
            out.push(idx);
        }

        out
    }

    pub fn message_matches_search(&self, msg: &ChatMessage) -> bool {
        if self.search_query.is_empty() {
            return false;
        }
        let needle = self.search_query.to_ascii_lowercase();
        msg.author.to_ascii_lowercase().contains(&needle)
            || msg.text.to_ascii_lowercase().contains(&needle)
    }

    pub fn step_search_match(&mut self, forward: bool) -> Option<usize> {
        if self.search_query.is_empty() {
            return None;
        }
        let visible = self.visible_indices();
        let matching: Vec<usize> = visible
            .into_iter()
            .filter(|&idx| self.message_matches_search(&self.messages[idx]))
            .collect();
        if matching.is_empty() {
            self.active_match_msg_idx = None;
            return None;
        }

        let next = match self.active_match_msg_idx {
            None => {
                if forward {
                    matching[0]
                } else {
                    *matching.last().unwrap()
                }
            }
            Some(curr) => {
                if forward {
                    matching
                        .iter()
                        .copied()
                        .find(|&idx| idx > curr)
                        .unwrap_or(matching[0])
                } else {
                    matching
                        .iter()
                        .copied()
                        .rev()
                        .find(|&idx| idx < curr)
                        .unwrap_or(*matching.last().unwrap())
                }
            }
        };

        self.active_match_msg_idx = Some(next);
        if !self.paused {
            self.pause();
        }
        Some(next)
    }

    pub fn step_selection(&mut self, forward: bool) -> Option<usize> {
        if !self.streamer_mode {
            return None;
        }
        let selectable: Vec<usize> = self
            .visible_indices()
            .into_iter()
            .filter(|&idx| self.messages[idx].kind != MessageKind::SystemNotice)
            .collect();
        if selectable.is_empty() {
            self.selected_msg_idx = None;
            return None;
        }
        if !self.paused {
            self.pause();
        }
        let next = match self.selected_msg_idx {
            None => *selectable.last().unwrap(),
            Some(curr) => {
                if forward {
                    selectable
                        .iter()
                        .copied()
                        .find(|&i| i > curr)
                        .unwrap_or(*selectable.last().unwrap())
                } else {
                    selectable
                        .iter()
                        .copied()
                        .rev()
                        .find(|&i| i < curr)
                        .unwrap_or(selectable[0])
                }
            }
        };
        self.selected_msg_idx = Some(next);
        Some(next)
    }

    pub fn selected_message(&self) -> Option<&ChatMessage> {
        self.selected_msg_idx.and_then(|idx| self.messages.get(idx))
    }

    pub fn mark_message_deleted(&mut self, id: &str) {
        for msg in &mut self.messages {
            if msg.id == id {
                msg.deleted = true;
            }
        }
        if let Some(idx) = self.selected_msg_idx
            && self.messages.get(idx).is_some_and(|m| m.deleted)
        {
            self.selected_msg_idx = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_msg(id: &str, author: &str, text: &str) -> ChatMessage {
        ChatMessage {
            id: id.to_string(),
            author_channel_id: format!("UC_{author}"),
            kind: MessageKind::Text,
            author: author.to_string(),
            color: author_color(id, author),
            timestamp: "08:15 PM".to_string(),
            text: text.to_string(),
            amount: None,
            badges: AuthorBadges::default(),
            is_question: false,
            is_mention: false,
            deleted: false,
        }
    }

    #[test]
    fn pause_queues_and_resume_flushes() {
        let mut state = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions::default(),
        );
        state.push_messages(vec![sample_msg("1", "alice", "hello")]);
        assert_eq!(state.messages.len(), 1);
        assert!(!state.paused);

        state.toggle_pause();
        assert!(state.paused);

        state.push_messages(vec![
            sample_msg("2", "bob", "while paused"),
            sample_msg("3", "carol", "second msg"),
        ]);
        assert_eq!(state.messages.len(), 1);
        assert_eq!(state.paused_queue.len(), 2);

        state.toggle_pause();
        assert!(!state.paused);
        assert!(state.following);
        assert_eq!(state.paused_queue.len(), 0);
        assert_eq!(state.messages.len(), 3);
    }

    #[test]
    fn scrolling_up_auto_pauses_and_g_resumes() {
        let mut state = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions::default(),
        );
        state.viewport_height = 10;
        state.total_lines = 40;
        assert!(!state.paused);

        state.scroll_up(3);
        assert!(state.paused);
        assert!(!state.following);
        assert_eq!(state.scroll_line, 27);

        state.jump_top();
        assert!(state.paused);
        assert_eq!(state.scroll_line, 0);

        state.jump_bottom_and_resume();
        assert!(!state.paused);
        assert!(state.following);
    }

    #[test]
    fn evicts_oldest_messages_past_200_limit() {
        let mut state = AppState::new(
            5000,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions::default(),
        );
        assert_eq!(state.max_history, 200);

        let batch: Vec<_> = (0..350)
            .map(|i| sample_msg(&i.to_string(), "user", &format!("msg-{i}")))
            .collect();
        state.push_messages(batch);

        assert_eq!(state.messages.len(), 200);
        assert_eq!(state.messages.front().unwrap().text, "msg-150");
        assert_eq!(state.messages.back().unwrap().text, "msg-349");
    }

    #[test]
    fn streamer_filters_only_active_in_streamer_mode() {
        let opts = StreamerOptions {
            streamer_mode: true,
            mention_needles: vec!["@piush".to_string()],
            ignored_users: ["nightbot".to_string()].into_iter().collect(),
            ..Default::default()
        };
        let mut state = AppState::new(200, Some("dQw4w9WgXcQ".to_string()), opts);
        state.push_messages(vec![
            sample_msg("1", "@nightbot", "bot spam?"),
            sample_msg("2", "alice", "hey @piush how does this work?"),
            sample_msg("3", "bob", "check https://example.com/?a=1"),
        ]);

        // Nightbot ignored
        assert_eq!(state.visible_indices(), vec![1, 2]);
        assert!(state.messages[1].is_mention);
        assert!(state.messages[1].is_question);
        // URL query string '?' should not count as a question
        assert!(!state.messages[2].is_question);

        state.questions_only = true;
        assert_eq!(state.visible_indices(), vec![1]);
    }

    #[test]
    fn mention_triggers_toast_only_in_streamer_mode() {
        let mut normal = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions {
                streamer_mode: true,
                mention_needles: vec!["thesolodevpiush".to_string()],
                toast_on_mention: true,
                ..Default::default()
            },
        );
        normal.push_messages(vec![sample_msg("1", "fan", "yo thesolodevpiush nice stream")]);
        assert!(normal.active_toast().is_some());
        assert_eq!(normal.active_toast().unwrap().author, "fan");
        normal.dismiss_toast();
        assert!(normal.active_toast().is_none());

        let mut innertube = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions::default(),
        );
        innertube.push_messages(vec![sample_msg("1", "fan", "yo thesolodevpiush nice stream")]);
        assert!(innertube.active_toast().is_none());
    }
}
