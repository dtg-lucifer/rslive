use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState,
};
use unicode_width::UnicodeWidthChar;

use crate::model::{
    AppState, ChatMessage, ConnectionStatus, InputMode, MessageKind, SettingKind, SettingsTab,
};

// Transparent canvas (`Color::Reset`) with crisp foreground accents
const BG_MAIN: Color = Color::Reset;
const BG_BAR: Color = Color::Reset;
const BG_CARD: Color = Color::Reset;
const BG_MODAL: Color = Color::Reset;

const FG_BODY: Color = Color::Rgb(0xe9, 0xe9, 0xe9);
const FG_DIM: Color = Color::Rgb(0x6f, 0x6f, 0x6f);
const FG_MUTED: Color = Color::Rgb(0x9a, 0x9a, 0x9a);
const BORDER_SUBTLE: Color = Color::Rgb(0x28, 0x28, 0x28);

const YT_RED: Color = Color::Rgb(0xff, 0x00, 0x00);
const GOLD: Color = Color::Rgb(0xff, 0xca, 0x28);
const CYAN: Color = Color::Rgb(0x00, 0xb8, 0xd4);
const GREEN: Color = Color::Rgb(0x2b, 0xa6, 0x40);
const MOD_BLUE: Color = Color::Rgb(0x5e, 0x84, 0xf1);
const QUESTION_BLUE: Color = Color::Rgb(0x58, 0xa6, 0xff);
const MENTION_ORANGE: Color = Color::Rgb(0xff, 0x8c, 0x2a);
const OWNER_GOLD: Color = Color::Rgb(0xff, 0xd6, 0x00);

pub struct RenderedFeed {
    pub lines: Vec<Line<'static>>,
    pub msg_start_lines: Vec<(usize, usize)>,
}

pub fn render(frame: &mut Frame, state: &mut AppState) {
    let root = frame.area();
    let has_pin = state.streamer_mode && state.pinned_banner.is_some();
    let has_alert = state.active_sticky_alert().is_some();

    let mut constraints = vec![
        Constraint::Length(1), // Header
        Constraint::Length(1), // Hairline divider
    ];
    if has_pin {
        constraints.push(Constraint::Length(1));
    }
    if has_alert {
        constraints.push(Constraint::Length(3));
    }
    constraints.push(Constraint::Min(1));    // Chat viewport
    constraints.push(Constraint::Length(1)); // Hairline divider
    constraints.push(Constraint::Length(1)); // Footer

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(root);

    let mut idx = 0;
    render_header(frame, chunks[idx], state);
    idx += 1;
    render_divider(frame, chunks[idx]);
    idx += 1;

    if has_pin {
        render_pin_bar(frame, chunks[idx], state);
        idx += 1;
    }
    if has_alert {
        render_sticky_alert(frame, chunks[idx], state);
        idx += 1;
    }

    let chat_area = chunks[idx];
    render_chat(frame, chat_area, state);
    idx += 1;
    render_divider(frame, chunks[idx]);
    idx += 1;
    render_footer(frame, chunks[idx], state);

    if state.mode == InputMode::Help {
        render_settings_or_help_modal(frame, root, state);
    } else if let Some(toast) = state.active_toast().cloned() {
        render_toast(frame, chat_area, &toast);
    }
}

fn render_toast(frame: &mut Frame, chat_area: Rect, toast: &crate::model::ToastNotification) {
    if chat_area.width < 28 || chat_area.height < 4 {
        return;
    }
    let w = 44u16.min(chat_area.width.saturating_sub(2));
    let h = 4u16;
    let x = chat_area.right().saturating_sub(w + 1);
    let y = chat_area.y + 1;
    let area = Rect {
        x,
        y,
        width: w,
        height: h,
    };

    frame.render_widget(Clear, area);

    let inner_w = w.saturating_sub(2) as usize;
    let handle = format_handle(&toast.author);
    let head_spans = truncate_spans(
        vec![
            Span::styled(
                " @ MENTION ",
                Style::default()
                    .fg(Color::Black)
                    .bg(MENTION_ORANGE)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
            Span::styled(
                handle,
                Style::default()
                    .fg(toast.color)
                    .add_modifier(Modifier::BOLD),
            ),
        ],
        inner_w,
        BG_MODAL,
    );

    let body_spans = truncate_spans(
        vec![
            Span::raw(" "),
            Span::styled(toast.body.clone(), Style::default().fg(FG_BODY)),
        ],
        inner_w,
        BG_MODAL,
    );

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(MENTION_ORANGE))
        .style(Style::default().bg(BG_MODAL));

    frame.render_widget(
        Paragraph::new(vec![Line::from(head_spans), Line::from(body_spans)]).block(block),
        area,
    );
}

fn render_divider(frame: &mut Frame, area: Rect) {
    let line = "─".repeat(area.width as usize);
    let p = Paragraph::new(Line::from(Span::styled(
        line,
        Style::default().fg(BORDER_SUBTLE).bg(BG_MAIN),
    )));
    frame.render_widget(p, area);
}

fn render_pin_bar(frame: &mut Frame, area: Rect, state: &AppState) {
    let Some(pin) = &state.pinned_banner else {
        return;
    };
    let spans = truncate_spans(
        vec![
            Span::styled(" 📌 ", Style::default().fg(GOLD)),
            Span::styled(
                pin.clone(),
                Style::default().fg(FG_BODY).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  (M unpin)", Style::default().fg(FG_DIM)),
        ],
        area.width as usize,
        BG_BAR,
    );
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_sticky_alert(frame: &mut Frame, area: Rect, state: &AppState) {
    let Some(alert) = state.active_sticky_alert() else {
        return;
    };

    let (border_color, pill_label) = match alert.kind {
        MessageKind::SuperChat => (GOLD, " SUPER CHAT "),
        MessageKind::SuperSticker => (CYAN, " SUPER STICKER "),
        _ => (GREEN, " MEMBER "),
    };

    let handle = format_handle(&alert.author);
    let mut spans = vec![
        Span::raw(" "),
        badge_span(pill_label, Color::Black, border_color),
        Span::raw(" "),
    ];
    if let Some(amt) = &alert.amount {
        spans.push(badge_span(&format!(" {amt} "), Color::Black, border_color));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(
        handle,
        Style::default().fg(alert.color).add_modifier(Modifier::BOLD),
    ));
    if !alert.text.is_empty() {
        spans.push(Span::styled(" ➝ ", Style::default().fg(FG_DIM)));
        spans.push(Span::styled(alert.text.clone(), Style::default().fg(FG_BODY)));
    }

    let inner_w = area.width.saturating_sub(2) as usize;
    let trimmed = truncate_spans(spans, inner_w, BG_MAIN);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(BG_MAIN));
    frame.render_widget(Paragraph::new(Line::from(trimmed)).block(block), area);
}

fn render_header(frame: &mut Frame, area: Rect, state: &mut AppState) {
    let mut left_spans: Vec<Span<'static>> = vec![Span::styled(" ", Style::default().bg(BG_BAR))];

    if !state.meta.title.is_empty() {
        left_spans.push(Span::styled(
            state.meta.title.clone(),
            Style::default()
                .fg(FG_BODY)
                .bg(BG_BAR)
                .add_modifier(Modifier::BOLD),
        ));
        if !state.meta.channel.is_empty() {
            left_spans.push(Span::styled(
                format!("  {}", state.meta.channel),
                Style::default().fg(FG_DIM).bg(BG_BAR),
            ));
        }
    } else if !state.meta.video_id.is_empty() {
        left_spans.push(Span::styled(
            state.meta.video_id.clone(),
            Style::default().fg(FG_MUTED).bg(BG_BAR),
        ));
    }

    let mut right_spans: Vec<Span<'static>> = Vec::new();
    if state.streamer_mode {
        let vel = state.chat_velocity_per_min();
        right_spans.push(Span::styled(
            format!("{vel}/m  "),
            Style::default().fg(FG_DIM).bg(BG_BAR),
        ));
    }
    if let Some(viewers) = state.meta.concurrent_viewers {
        right_spans.push(Span::styled(
            format!("{} watching  ", format_count(viewers)),
            Style::default().fg(FG_MUTED).bg(BG_BAR),
        ));
    }
    right_spans.push(Span::styled(
        format!("{} msgs ", state.messages.len()),
        Style::default().fg(FG_DIM).bg(BG_BAR),
    ));

    let status_pill = build_status_pill(state);
    right_spans.push(status_pill);
    right_spans.push(Span::styled(" ", Style::default().bg(BG_BAR)));

    let right_width: usize = right_spans.iter().map(|s| s.width()).sum();
    let total_width = area.width as usize;
    let avail_left = total_width.saturating_sub(right_width + 1);

    let left_line = truncate_spans(left_spans, avail_left, BG_BAR);
    let left_used: usize = left_line.iter().map(|s| s.width()).sum();
    let gap = total_width.saturating_sub(left_used + right_width);

    let mut all = left_line;
    if gap > 0 {
        all.push(Span::styled(" ".repeat(gap), Style::default().bg(BG_BAR)));
    }
    all.extend(right_spans);

    frame.render_widget(
        Paragraph::new(Line::from(all)).style(Style::default().bg(BG_BAR)),
        area,
    );
}

fn build_status_pill(state: &AppState) -> Span<'static> {
    if state.paused {
        let queued = state.paused_queue.len();
        let label = if queued > 0 {
            format!(" ❚❚ PAUSED +{queued} ")
        } else {
            " ❚❚ PAUSED ".to_string()
        };
        return Span::styled(
            label,
            Style::default()
                .fg(Color::Black)
                .bg(GOLD)
                .add_modifier(Modifier::BOLD),
        );
    }

    match &state.status {
        ConnectionStatus::Live => Span::styled(
            " ● LIVE ",
            Style::default()
                .fg(Color::White)
                .bg(YT_RED)
                .add_modifier(Modifier::BOLD),
        ),
        ConnectionStatus::Connecting => Span::styled(
            " ◌ CONNECTING ",
            Style::default()
                .fg(GOLD)
                .bg(Color::Reset)
                .add_modifier(Modifier::BOLD),
        ),
        ConnectionStatus::Ended => Span::styled(
            " ■ ENDED ",
            Style::default().fg(FG_MUTED).bg(Color::Reset),
        ),
        ConnectionStatus::Error(_) => Span::styled(
            " ! ERROR ",
            Style::default()
                .fg(Color::White)
                .bg(Color::Rgb(0x99, 0x1b, 0x1b))
                .add_modifier(Modifier::BOLD),
        ),
        ConnectionStatus::Idle => Span::styled(
            " ○ IDLE ",
            Style::default().fg(FG_MUTED).bg(Color::Reset),
        ),
    }
}

fn render_chat(frame: &mut Frame, area: Rect, state: &mut AppState) {
    let vp_height = area.height as usize;
    state.viewport_height = vp_height;

    if area.width < 10 || vp_height == 0 {
        return;
    }

    let content_width = area.width.saturating_sub(1) as usize;
    let feed = build_chat_lines(state, content_width);

    if feed.lines.is_empty() {
        state.total_lines = 0;
        state.scroll_line = 0;
        render_empty_state(frame, area, state);
        return;
    }

    state.total_lines = feed.lines.len();
    let max_scroll = state.total_lines.saturating_sub(vp_height);

    if (state.following && !state.paused) || state.scroll_line > max_scroll {
        state.scroll_line = max_scroll;
    }

    let start = state.scroll_line;
    let end = (start + vp_height).min(feed.lines.len());
    let slice = feed.lines[start..end].to_vec();

    let chat_rect = Rect {
        x: area.x,
        y: area.y,
        width: area.width.saturating_sub(1),
        height: area.height,
    };

    frame.render_widget(
        Paragraph::new(slice).style(Style::default().bg(BG_MAIN)),
        chat_rect,
    );

    if state.total_lines > vp_height {
        let mut sb_state = ScrollbarState::new(max_scroll + 1).position(state.scroll_line);
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some(" "))
            .thumb_symbol("┃")
            .thumb_style(Style::default().fg(if state.paused {
                GOLD
            } else {
                Color::Rgb(0x3a, 0x3a, 0x3a)
            }));
        frame.render_stateful_widget(scrollbar, area, &mut sb_state);
    }
}

fn render_empty_state(frame: &mut Frame, area: Rect, state: &AppState) {
    let (msg, color) = match &state.status {
        ConnectionStatus::Connecting => ("◌  Connecting to YouTube live chat…", GOLD),
        ConnectionStatus::Error(err) => (err.as_str(), Color::Rgb(0xf8, 0x71, 0x71)),
        ConnectionStatus::Ended => ("Live chat has ended. Press i to open another stream.", FG_MUTED),
        ConnectionStatus::Idle => ("Press i to enter a YouTube live stream URL.", FG_MUTED),
        ConnectionStatus::Live => {
            if state.questions_only {
                ("No questions in chat yet. Press Q to show all messages.", FG_DIM)
            } else if state.events_only {
                ("No Super Chats or Memberships yet. Press s to show all.", FG_DIM)
            } else if state.filter_only && !state.search_query.is_empty() {
                ("No messages match the current filter.", FG_DIM)
            } else {
                ("Connected · waiting for messages…", FG_DIM)
            }
        }
    };

    let y = area.y + area.height / 2;
    let centered = Rect {
        x: area.x + 2,
        y,
        width: area.width.saturating_sub(4),
        height: 1,
    };
    let p = Paragraph::new(Line::from(Span::styled(
        msg.to_string(),
        Style::default().fg(color).bg(BG_MAIN),
    )))
    .alignment(ratatui::layout::Alignment::Center);
    frame.render_widget(p, centered);
}

pub fn build_chat_lines(state: &AppState, max_width: usize) -> RenderedFeed {
    let visible = state.visible_indices();
    let mut lines = Vec::new();
    let mut msg_start_lines = Vec::with_capacity(visible.len());

    let query_lower = state.search_query.to_ascii_lowercase();

    for msg_idx in visible {
        let msg = &state.messages[msg_idx];
        msg_start_lines.push((msg_idx, lines.len()));

        let is_active_match = state.active_match_msg_idx == Some(msg_idx);
        let is_selected = state.streamer_mode && state.selected_msg_idx == Some(msg_idx);
        let msg_lines = format_message_lines(
            msg,
            max_width,
            state.show_timestamps,
            state.show_badges,
            state.streamer_mode,
            state.streamer_mode && state.highlight_questions,
            &query_lower,
            is_active_match,
            is_selected,
        );
        lines.extend(msg_lines);
    }

    RenderedFeed {
        lines,
        msg_start_lines,
    }
}

pub fn scroll_to_message(state: &mut AppState, target_msg_idx: usize, max_width: usize) {
    let feed = build_chat_lines(state, max_width);
    if let Some((_, line_idx)) = feed
        .msg_start_lines
        .iter()
        .find(|&&(idx, _)| idx == target_msg_idx)
    {
        let half = state.viewport_height / 3;
        let max_scroll = feed.lines.len().saturating_sub(state.viewport_height);
        state.scroll_line = line_idx.saturating_sub(half).min(max_scroll);
    }
}

pub fn format_handle(author: &str) -> String {
    if author.starts_with('@') {
        author.to_string()
    } else {
        format!("@{author}")
    }
}

#[allow(clippy::too_many_arguments)]
fn format_message_lines(
    msg: &ChatMessage,
    max_width: usize,
    show_timestamps: bool,
    show_badges: bool,
    streamer_mode: bool,
    highlight_questions: bool,
    search_lower: &str,
    is_active_match: bool,
    is_selected: bool,
) -> Vec<Line<'static>> {
    if msg.kind == MessageKind::SystemNotice {
        return vec![Line::from(vec![
            Span::styled("  ─ ", Style::default().fg(BORDER_SUBTLE)),
            Span::styled(msg.text.clone(), Style::default().fg(FG_DIM)),
        ])];
    }

    let (row_bg, accent_color) = match msg.kind {
        MessageKind::SuperChat => (Some(BG_CARD), Some(GOLD)),
        MessageKind::SuperSticker => (Some(BG_CARD), Some(CYAN)),
        MessageKind::NewMember | MessageKind::MemberMilestone | MessageKind::MembershipGift => {
            (Some(BG_CARD), Some(GREEN))
        }
        _ => (
            if is_active_match {
                Some(Color::Rgb(0x22, 0x22, 0x16))
            } else {
                None
            },
            if streamer_mode && msg.is_mention {
                Some(MENTION_ORANGE)
            } else if highlight_questions && msg.is_question {
                Some(QUESTION_BLUE)
            } else {
                None
            },
        ),
    };

    let bg = row_bg.unwrap_or(BG_MAIN);

    // Inner left padding inside each message row
    let mut prefix_spans: Vec<Span<'static>> = vec![Span::styled(" ", Style::default().bg(bg))];

    if is_selected {
        prefix_spans.push(Span::styled(
            "▸ ",
            Style::default()
                .fg(GOLD)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if let Some(accent) = accent_color {
        prefix_spans.push(Span::styled("┃ ", Style::default().fg(accent).bg(bg)));
    }

    if show_timestamps {
        prefix_spans.push(Span::styled(
            format!("{} ", msg.timestamp),
            Style::default().fg(FG_DIM).bg(bg),
        ));
    }

    if matches!(
        msg.kind,
        MessageKind::NewMember | MessageKind::MemberMilestone | MessageKind::MembershipGift
    ) {
        prefix_spans.push(Span::styled("★ ", Style::default().fg(GREEN).bg(bg)));
    }

    let display_author = format_handle(&msg.author);
    let author_style = Style::default()
        .fg(msg.color)
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    prefix_spans.extend(highlight_spans(&display_author, author_style, search_lower));
    prefix_spans.push(Span::styled(" ", Style::default().bg(bg)));

    if show_badges {
        if msg.badges.is_owner {
            prefix_spans.push(badge_span(" OWNER ", Color::Black, OWNER_GOLD));
            prefix_spans.push(Span::styled(" ", Style::default().bg(bg)));
        }
        if msg.badges.is_moderator {
            prefix_spans.push(badge_span(" MOD ", Color::White, MOD_BLUE));
            prefix_spans.push(Span::styled(" ", Style::default().bg(bg)));
        }
        if msg.badges.is_member {
            prefix_spans.push(badge_span(" MEMBER ", Color::White, GREEN));
            prefix_spans.push(Span::styled(" ", Style::default().bg(bg)));
        }
        if msg.badges.is_verified && !msg.badges.is_owner {
            prefix_spans.push(Span::styled("✓ ", Style::default().fg(FG_MUTED).bg(bg)));
        }
    }

    if streamer_mode {
        if msg.is_mention {
            prefix_spans.push(badge_span(" @ ", Color::Black, MENTION_ORANGE));
            prefix_spans.push(Span::styled(" ", Style::default().bg(bg)));
        } else if msg.is_question {
            prefix_spans.push(Span::styled(
                "? ",
                Style::default()
                    .fg(QUESTION_BLUE)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    }

    if let Some(amount) = &msg.amount {
        let chip_bg = match msg.kind {
            MessageKind::SuperSticker => CYAN,
            _ => GOLD,
        };
        prefix_spans.push(badge_span(&format!(" {amount} "), Color::Black, chip_bg));
        prefix_spans.push(Span::styled(" ", Style::default().bg(bg)));
    }

    let body_color = match msg.kind {
        MessageKind::SuperChat => Color::Rgb(0xff, 0xe0, 0x82),
        MessageKind::SuperSticker => Color::Rgb(0x80, 0xde, 0xea),
        MessageKind::NewMember | MessageKind::MemberMilestone | MessageKind::MembershipGift => {
            Color::Rgb(0x7b, 0xd8, 0x8f)
        }
        _ => FG_BODY,
    };
    let body_style = Style::default().fg(body_color).bg(bg);

    let cont_prefix = if let Some(accent) = accent_color {
        vec![Span::styled(" ┃   ", Style::default().fg(accent).bg(bg))]
    } else {
        vec![Span::styled("   ", Style::default().bg(bg))]
    };
    let cont_width: usize = cont_prefix.iter().map(|s| s.width()).sum();

    let card_split = matches!(
        msg.kind,
        MessageKind::SuperChat | MessageKind::SuperSticker
    ) && !msg.text.is_empty();

    let mut out_lines: Vec<Line<'static>> = Vec::new();

    if msg.text.is_empty() {
        out_lines.push(pad_line(prefix_spans, max_width, bg));
        return out_lines;
    }

    if card_split {
        out_lines.push(pad_line(prefix_spans, max_width, bg));
        let arrow = Span::styled("➝ ", Style::default().fg(FG_DIM).bg(bg));
        let arrow_w = arrow.width();
        let first_avail = max_width.saturating_sub(cont_width + arrow_w + 1).max(8);
        let cont_avail = max_width.saturating_sub(cont_width + 1).max(8);
        let wrapped = wrap_text_two_widths(&msg.text, first_avail, cont_avail);
        for (i, segment) in wrapped.into_iter().enumerate() {
            let mut spans = cont_prefix.clone();
            if i == 0 {
                spans.push(arrow.clone());
            }
            spans.extend(highlight_spans(&segment, body_style, search_lower));
            out_lines.push(pad_line(spans, max_width, bg));
        }
        return out_lines;
    }

    prefix_spans.push(Span::styled("➝ ", Style::default().fg(FG_DIM).bg(bg)));
    let prefix_width: usize = prefix_spans.iter().map(|s| s.width()).sum();

    let first_avail = max_width.saturating_sub(prefix_width + 1).max(10);
    let cont_avail = max_width.saturating_sub(cont_width + 1).max(10);
    let wrapped = wrap_text_two_widths(&msg.text, first_avail, cont_avail);

    for (i, segment) in wrapped.into_iter().enumerate() {
        let mut spans = if i == 0 {
            prefix_spans.clone()
        } else {
            cont_prefix.clone()
        };
        spans.extend(highlight_spans(&segment, body_style, search_lower));
        out_lines.push(pad_line(spans, max_width, bg));
    }

    out_lines
}

fn badge_span(text: &str, fg: Color, bg: Color) -> Span<'static> {
    Span::styled(
        text.to_string(),
        Style::default()
            .fg(fg)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    )
}

fn pad_line(mut spans: Vec<Span<'static>>, width: usize, bg: Color) -> Line<'static> {
    if bg != BG_MAIN {
        let used: usize = spans.iter().map(|s| s.width()).sum();
        if used < width {
            spans.push(Span::styled(" ".repeat(width - used), Style::default().bg(bg)));
        }
    }
    Line::from(spans)
}

fn highlight_spans(
    text: &str,
    base_style: Style,
    needle_lower: &str,
) -> Vec<Span<'static>> {
    if needle_lower.is_empty() {
        return vec![Span::styled(text.to_string(), base_style)];
    }

    let lower = text.to_ascii_lowercase();
    if !lower.contains(needle_lower) || lower.len() != text.len() {
        return vec![Span::styled(text.to_string(), base_style)];
    }

    let hl_style = Style::default()
        .fg(Color::Black)
        .bg(GOLD)
        .add_modifier(Modifier::BOLD);
    let mut out = Vec::new();
    let mut pos = 0;

    while let Some(rel) = lower[pos..].find(needle_lower) {
        let start = pos + rel;
        let end = start + needle_lower.len();
        if start > pos {
            out.push(Span::styled(text[pos..start].to_string(), base_style));
        }
        out.push(Span::styled(text[start..end].to_string(), hl_style));
        pos = end;
    }

    if pos < text.len() {
        out.push(Span::styled(text[pos..].to_string(), base_style));
    }
    out
}

fn wrap_text_two_widths(text: &str, first_width: usize, next_width: usize) -> Vec<String> {
    let mut result = Vec::new();
    let mut limit = first_width;

    for raw_line in text.split('\n') {
        let mut current = String::new();
        let mut cur_w = 0usize;

        for word in raw_line.split_inclusive(' ') {
            let word_w = str_width(word);
            if cur_w > 0 && cur_w + word_w > limit {
                result.push(current.trim_end().to_string());
                current.clear();
                cur_w = 0;
                limit = next_width;
            }

            if word_w > limit {
                for ch in word.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if cur_w > 0 && cur_w + cw > limit {
                        result.push(current.trim_end().to_string());
                        current.clear();
                        cur_w = 0;
                        limit = next_width;
                    }
                    current.push(ch);
                    cur_w += cw;
                }
            } else {
                current.push_str(word);
                cur_w += word_w;
            }
        }

        result.push(current.trim_end().to_string());
        limit = next_width;
    }

    if result.is_empty() {
        result.push(String::new());
    }
    result
}

fn str_width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}

fn truncate_spans(
    spans: Vec<Span<'static>>,
    max_width: usize,
    bg: Color,
) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut used = 0usize;

    for span in spans {
        let w = span.width();
        if used + w <= max_width {
            used += w;
            out.push(span);
        } else {
            let rem = max_width.saturating_sub(used);
            if rem > 1 {
                let mut acc = String::new();
                let mut acc_w = 0usize;
                for ch in span.content.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if acc_w + cw + 1 > rem {
                        break;
                    }
                    acc.push(ch);
                    acc_w += cw;
                }
                acc.push('…');
                out.push(Span::styled(acc, span.style.bg(bg)));
            }
            break;
        }
    }
    out
}

fn render_footer(frame: &mut Frame, area: Rect, state: &AppState) {
    let spans: Vec<Span<'static>> = match &state.mode {
        InputMode::Search => vec![
            Span::styled(
                " /",
                Style::default()
                    .fg(GOLD)
                    .bg(BG_BAR)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                state.search_draft.clone(),
                Style::default().fg(Color::White).bg(BG_BAR),
            ),
            Span::styled("█", Style::default().fg(GOLD).bg(BG_BAR)),
            Span::styled(
                "   Enter confirm · Esc clear",
                Style::default().fg(FG_DIM).bg(BG_BAR),
            ),
        ],
        InputMode::UrlInput => vec![
            Span::styled(
                " url: ",
                Style::default()
                    .fg(YT_RED)
                    .bg(BG_BAR)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                state.url_draft.clone(),
                Style::default().fg(Color::White).bg(BG_BAR),
            ),
            Span::styled("█", Style::default().fg(Color::White).bg(BG_BAR)),
            Span::styled(
                "   Enter connect · Esc cancel",
                Style::default().fg(FG_DIM).bg(BG_BAR),
            ),
        ],
        InputMode::ReplyInput => vec![
            Span::styled(
                " reply: ",
                Style::default()
                    .fg(GREEN)
                    .bg(BG_BAR)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                state.reply_draft.clone(),
                Style::default().fg(Color::White).bg(BG_BAR),
            ),
            Span::styled("█", Style::default().fg(GREEN).bg(BG_BAR)),
            Span::styled(
                "   Enter send · Esc cancel",
                Style::default().fg(FG_DIM).bg(BG_BAR),
            ),
        ],
        InputMode::PinInput => vec![
            Span::styled(
                " pin: ",
                Style::default()
                    .fg(GOLD)
                    .bg(BG_BAR)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                state.pin_draft.clone(),
                Style::default().fg(Color::White).bg(BG_BAR),
            ),
            Span::styled("█", Style::default().fg(GOLD).bg(BG_BAR)),
            Span::styled(
                "   Enter pin · Esc cancel",
                Style::default().fg(FG_DIM).bg(BG_BAR),
            ),
        ],
        InputMode::ConfirmBan { author, .. } => vec![
            Span::styled(
                format!(" Ban {} permanently? ", format_handle(author)),
                Style::default()
                    .fg(Color::Rgb(0xf8, 0x71, 0x71))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("[y/N]", Style::default().fg(GOLD)),
        ],
        InputMode::Normal | InputMode::Help => {
            if let Some(flash) = state.active_flash() {
                vec![Span::styled(
                    format!(" {flash}"),
                    Style::default().fg(GOLD).bg(BG_BAR),
                )]
            } else {
                let mut s = Vec::new();
                if state.paused {
                    s.push(Span::styled(
                        " Space",
                        Style::default()
                            .fg(GOLD)
                            .bg(BG_BAR)
                            .add_modifier(Modifier::BOLD),
                    ));
                    s.push(Span::styled(" resume", Style::default().fg(FG_MUTED).bg(BG_BAR)));
                } else {
                    s.push(Span::styled(
                        " Space",
                        Style::default().fg(FG_BODY).bg(BG_BAR),
                    ));
                    s.push(Span::styled(" pause", Style::default().fg(FG_DIM).bg(BG_BAR)));
                }

                let hints: &[(&str, &str)] = if state.streamer_mode {
                    &[
                        ("j/k", "scroll"),
                        ("J/K", "select"),
                        ("m", "reply"),
                        ("Q/s/w", "filters"),
                        ("/", "search"),
                        ("?", "settings"),
                        ("q", "quit"),
                    ]
                } else {
                    &[
                        ("j/k", "scroll"),
                        ("gg/G", "top/live"),
                        ("/", "search"),
                        ("f", if state.filter_only { "unfilter" } else { "filter" }),
                        ("i", "url"),
                        ("?", "help"),
                        ("q", "quit"),
                    ]
                };

                for (key, label) in hints {
                    s.push(Span::styled("  ", Style::default().bg(BG_BAR)));
                    s.push(Span::styled(*key, Style::default().fg(FG_BODY).bg(BG_BAR)));
                    s.push(Span::styled(
                        format!(" {label}"),
                        Style::default().fg(FG_DIM).bg(BG_BAR),
                    ));
                }

                if state.streamer_mode {
                    if state.questions_only {
                        s.push(Span::styled("  [QUESTIONS]", Style::default().fg(GOLD)));
                    }
                    if state.events_only {
                        s.push(Span::styled("  [EVENTS]", Style::default().fg(GREEN)));
                    }
                    if state.clean_chat {
                        s.push(Span::styled("  [CLEAN]", Style::default().fg(CYAN)));
                    }
                    if state.bell_enabled {
                        s.push(Span::styled("  [BELL]", Style::default().fg(FG_MUTED)));
                    }
                    if state.notify_mentions || state.notify_superchats {
                        s.push(Span::styled("  [NOTIFY]", Style::default().fg(FG_MUTED)));
                    }
                }

                if !state.search_query.is_empty() {
                    let mode_tag = if state.filter_only { "FILTER" } else { "MATCH" };
                    s.push(Span::styled(
                        format!("   {mode_tag}: \"{}\" (n/N · Esc)", state.search_query),
                        Style::default().fg(GOLD).bg(BG_BAR),
                    ));
                } else if !state.count_buf.is_empty() {
                    s.push(Span::styled(
                        format!("   count: {}", state.count_buf),
                        Style::default().fg(CYAN).bg(BG_BAR),
                    ));
                }
                s
            }
        }
    };

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(BG_BAR)),
        area,
    );
}

fn render_settings_or_help_modal(frame: &mut Frame, root: Rect, state: &AppState) {
    if !state.streamer_mode || state.settings_tab == SettingsTab::Keybinds {
        render_keybinds_modal(frame, root, state.streamer_mode);
        return;
    }

    let rows = SettingKind::ALL;
    let w = 68u16.min(root.width.saturating_sub(4));
    let h = (rows.len() as u16 + 7).min(root.height.saturating_sub(2));
    let x = root.x + (root.width.saturating_sub(w)) / 2;
    let y = root.y + (root.height.saturating_sub(h)) / 2;
    let area = Rect {
        x,
        y,
        width: w,
        height: h,
    };

    frame.render_widget(Clear, area);

    let mut lines = Vec::with_capacity(rows.len() + 5);
    lines.push(Line::from(vec![
        badge_span(" Settings ", Color::Black, CYAN),
        Span::raw("  "),
        Span::styled("Keybindings (Tab)", Style::default().fg(FG_DIM)),
    ]));
    lines.push(Line::from(""));

    for (idx, kind) in rows.iter().enumerate() {
        let selected = idx == state.settings_cursor;
        let pointer = if selected { "▸ " } else { "  " };
        let pointer_style = Style::default().fg(GOLD).add_modifier(Modifier::BOLD);

        let (label, value_span) = setting_row_display(state, *kind);
        let label_style = if selected {
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(FG_BODY)
        };

        lines.push(Line::from(vec![
            Span::styled(format!(" {pointer}"), pointer_style),
            Span::styled(format!("{label:<34}"), label_style),
            value_span,
        ]));
    }

    lines.push(Line::from(""));
    if let Some(draft) = &state.settings_mention_draft {
        lines.push(Line::from(vec![
            Span::styled(" Add mention: ", Style::default().fg(CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(draft.clone(), Style::default().fg(Color::White)),
            Span::styled("█", Style::default().fg(CYAN)),
            Span::styled("  (Enter save · Esc cancel)", Style::default().fg(FG_DIM)),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            " j/k move · Space/Enter toggle · Tab keybinds · ?/Esc close",
            Style::default().fg(FG_DIM),
        )));
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(MENTION_ORANGE))
        .style(Style::default().bg(BG_MODAL));

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn setting_row_display(state: &AppState, kind: SettingKind) -> (&'static str, Span<'static>) {
    let toggle = |on: bool| -> Span<'static> {
        if on {
            badge_span(" ON ", Color::Black, GREEN)
        } else {
            Span::styled(" OFF ", Style::default().fg(FG_DIM))
        }
    };

    match kind {
        SettingKind::HighlightQuestions => {
            ("Question Blue Left Border", toggle(state.highlight_questions))
        }
        SettingKind::QuestionsOnly => ("Questions-Only Filter (Q)", toggle(state.questions_only)),
        SettingKind::EventsOnly => ("Super Chats & Members Only (s)", toggle(state.events_only)),
        SettingKind::CleanChat => ("Clean / Top Chat Filter (w)", toggle(state.clean_chat)),
        SettingKind::ShowTimestamps => ("Show Timestamps (t)", toggle(state.show_timestamps)),
        SettingKind::ShowBadges => ("Show Role Badges (b)", toggle(state.show_badges)),
        SettingKind::ToastOnMention => ("In-TUI Mention Toast", toggle(state.toast_on_mention)),
        SettingKind::NotifyMentions => (
            "Desktop Notify on @Mentions (D)",
            toggle(state.notify_mentions),
        ),
        SettingKind::NotifySuperchats => (
            "Desktop Notify on Super Chats",
            toggle(state.notify_superchats),
        ),
        SettingKind::BellEnabled => ("Terminal Bell Alerts (A)", toggle(state.bell_enabled)),
        SettingKind::AddMention => (
            "Add Mention Handle",
            Span::styled(
                format!("{} active (Enter)", state.mention_needles.len()),
                Style::default().fg(CYAN),
            ),
        ),
        SettingKind::ClearIgnored => (
            "Ignored Users",
            Span::styled(
                if state.ignored_users.is_empty() {
                    "none".to_string()
                } else {
                    format!("{} hidden (Enter clear)", state.ignored_users.len())
                },
                Style::default().fg(FG_MUTED),
            ),
        ),
        SettingKind::ClearPin => (
            "Pinned Banner",
            Span::styled(
                if state.pinned_banner.is_some() {
                    "active (Enter clear)".to_string()
                } else {
                    "none".to_string()
                },
                Style::default().fg(FG_MUTED),
            ),
        ),
    }
}

fn render_keybinds_modal(frame: &mut Frame, root: Rect, streamer_mode: bool) {
    let base_rows = [
        ("Space", "Pause / resume live chat scrolling"),
        ("j / k  or  ↓ / ↑", "Scroll down / up (auto-pauses on scroll up)"),
        ("Ctrl-d / Ctrl-u", "Scroll half page down / up"),
        ("Ctrl-f / Ctrl-b", "Scroll full page down / up"),
        ("gg / G", "Jump to top / jump to bottom & resume"),
        ("<N>j / <N>k", "Scroll N lines (Vim count prefix)"),
        ("/  then  n / N", "Search chat & jump to next / prev match"),
        ("f / Esc", "Toggle filter mode / clear search & selection"),
        ("t / b", "Toggle timestamps / role badges"),
        ("i  or  o", "Enter or switch YouTube stream URL"),
        ("c / r", "Clear messages / reconnect stream"),
        ("? / q", "Close help / quit"),
    ];

    let streamer_rows = [
        ("J / K", "Select next / prev message (▸ cursor)"),
        ("m", "Reply / send message (prefills @user if selected)"),
        ("x  or  dd", "Delete selected message"),
        ("T / B", "Timeout 5m / Ban selected author"),
        ("M", "Pin / unpin selected message or note"),
        ("Q / s / w", "Toggle Questions / Paid Events / Clean chat"),
        ("X", "Hide selected user for this session"),
        ("D / A", "Toggle desktop notifications / terminal bell"),
    ];

    let row_count = base_rows.len()
        + if streamer_mode {
            streamer_rows.len() + 2
        } else {
            0
        };
    let w = 66u16.min(root.width.saturating_sub(4));
    let h = (row_count as u16 + 4).min(root.height.saturating_sub(2));
    let x = root.x + (root.width.saturating_sub(w)) / 2;
    let y = root.y + (root.height.saturating_sub(h)) / 2;
    let area = Rect {
        x,
        y,
        width: w,
        height: h,
    };

    frame.render_widget(Clear, area);

    let mut lines = Vec::with_capacity(row_count + 3);
    if streamer_mode {
        lines.push(Line::from(vec![
            Span::styled(" Settings (Tab)  ", Style::default().fg(FG_DIM)),
            badge_span(" Keybindings ", Color::Black, CYAN),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            " Vim Keybindings",
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::from(""));

    for (key, desc) in base_rows {
        lines.push(Line::from(vec![
            Span::styled(format!(" {key:<18}"), Style::default().fg(GOLD)),
            Span::styled(desc, Style::default().fg(FG_BODY)),
        ]));
    }

    if streamer_mode {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            " Streamer Tools (Normal Mode)",
            Style::default()
                .fg(CYAN)
                .add_modifier(Modifier::BOLD),
        )));
        for (key, desc) in streamer_rows {
            lines.push(Line::from(vec![
                Span::styled(format!(" {key:<18}"), Style::default().fg(GOLD)),
                Span::styled(desc, Style::default().fg(FG_BODY)),
            ]));
        }
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(BORDER_SUBTLE))
        .style(Style::default().bg(BG_MODAL));

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn format_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AuthorBadges, StreamerOptions, author_color};

    #[test]
    fn builds_wrapped_and_special_card_lines() {
        let mut state = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions::default(),
        );
        state.push_messages(vec![
            ChatMessage {
                id: "1".to_string(),
                author_channel_id: "c1".to_string(),
                kind: MessageKind::Text,
                author: "alice".to_string(),
                color: author_color("c1", "alice"),
                timestamp: "08:15 PM".to_string(),
                text: "a very long chat message that should wrap cleanly across narrow widths"
                    .to_string(),
                amount: None,
                badges: AuthorBadges {
                    is_moderator: true,
                    ..Default::default()
                },
                is_question: false,
                is_mention: false,
                deleted: false,
            },
            ChatMessage {
                id: "2".to_string(),
                author_channel_id: "c2".to_string(),
                kind: MessageKind::SuperChat,
                author: "@bigfan".to_string(),
                color: author_color("c2", "bigfan"),
                timestamp: "08:16 PM".to_string(),
                text: "keep going!".to_string(),
                amount: Some("$10.00".to_string()),
                badges: AuthorBadges {
                    is_member: true,
                    ..Default::default()
                },
                is_question: false,
                is_mention: false,
                deleted: false,
            },
        ]);

        let feed = build_chat_lines(&state, 60);
        let first_text: String = feed.lines[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(first_text.starts_with(" 08:15 PM @alice "));
        assert!(first_text.contains("➝ "));
        assert!(feed.lines.len() >= 4);
        assert_eq!(feed.msg_start_lines.len(), 2);
    }

    #[test]
    fn question_row_highlights_full_row_with_subtle_light_blue() {
        let mut state = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions {
                streamer_mode: true,
                ..Default::default()
            },
        );
        state.push_messages(vec![
            ChatMessage {
                id: "1".to_string(),
                author_channel_id: "c1".to_string(),
                kind: MessageKind::Text,
                author: "alice".to_string(),
                color: author_color("c1", "alice"),
                timestamp: "08:15 PM".to_string(),
                text: "what crate is this?".to_string(),
                amount: None,
                badges: AuthorBadges::default(),
                is_question: false,
                is_mention: false,
                deleted: false,
            },
            ChatMessage {
                id: "2".to_string(),
                author_channel_id: "c2".to_string(),
                kind: MessageKind::Text,
                author: "bob".to_string(),
                color: author_color("c2", "bob"),
                timestamp: "08:16 PM".to_string(),
                text: "just vibing".to_string(),
                amount: None,
                badges: AuthorBadges::default(),
                is_question: false,
                is_mention: false,
                deleted: false,
            },
        ]);

        let feed = build_chat_lines(&state, 60);
        assert!(feed.lines[0].spans.iter().all(|s| s.style.bg == Some(Color::Reset)));
        assert!(feed.lines[0]
            .spans
            .iter()
            .any(|s| s.content == "┃ " && s.style.fg == Some(QUESTION_BLUE)));
        assert!(!feed.lines[1].spans.iter().any(|s| s.content == "┃ "));

        state.highlight_questions = false;
        let feed_off = build_chat_lines(&state, 60);
        assert!(!feed_off.lines[0].spans.iter().any(|s| s.content == "┃ "));
    }

    #[test]
    fn mention_row_has_orange_left_border() {
        let mut state = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions {
                streamer_mode: true,
                mention_needles: vec!["thesolodevpiush".to_string()],
                ..Default::default()
            },
        );
        state.push_messages(vec![ChatMessage {
            id: "1".to_string(),
            author_channel_id: "c1".to_string(),
            kind: MessageKind::Text,
            author: "fan".to_string(),
            color: author_color("c1", "fan"),
            timestamp: "08:20 PM".to_string(),
            text: "hey @thesolodevpiush check this!".to_string(),
            amount: None,
            badges: AuthorBadges::default(),
            is_question: false,
            is_mention: false,
            deleted: false,
        }]);

        let feed = build_chat_lines(&state, 60);
        assert!(feed.lines[0].spans.iter().all(|s| s.style.bg == Some(Color::Reset) || s.content == " @ "));
        assert!(feed.lines[0]
            .spans
            .iter()
            .any(|s| s.content == "┃ " && s.style.fg == Some(MENTION_ORANGE)));
    }
}
