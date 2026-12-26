mod auth;
mod config;
mod emoji;
mod innertube;
mod model;
mod ui;
mod youtube;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use clap::Parser;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, watch};

use crate::auth::AuthManager;
use crate::config::AppConfig;
use crate::model::{
    AppState, ChatMessage, ConnectionStatus, InputMode, LogEntry, SettingKind, SettingsTab,
    StreamerOptions, normalize_handle,
};
use crate::youtube::{ModCommand, WorkerEvent, spawn_chat_worker};

#[derive(Debug, Parser)]
#[command(
    name = "yt-chat-tui",
    version,
    about = "Minimalist, Vim-keybound YouTube Live Chat TUI"
)]
struct Cli {
    /// YouTube live stream URL or 11-char video ID
    #[arg(short, long)]
    url: Option<String>,

    /// Path to Google Cloud secret.json (defaults to ./secret.json, <exe_dir>/secret.json, or ~/.config/rslive/secret.json)
    #[arg(short, long)]
    secret: Option<PathBuf>,

    /// Path to cached OAuth token JSON (defaults to .token.json in the same directory as secret.json)
    #[arg(short, long)]
    token: Option<PathBuf>,

    /// Path to persistent config JSON (Normal mode; defaults to ./config.json, <exe_dir>/config.json, or ~/.config/rslive/config.json)
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Read-only zero-config InnerTube mode (disables all authenticated streamer tools)
    #[arg(long)]
    innertube: bool,

    /// Maximum chat messages kept in memory (capped at 200)
    #[arg(long, default_value_t = 200)]
    history: usize,

    /// (Normal mode) Highlight messages mentioning these handles/names (repeatable or comma-separated)
    #[arg(long)]
    mention: Vec<String>,

    /// (Normal mode) Comma-separated usernames/bots to hide (e.g. nightbot,streamelements)
    #[arg(long, value_delimiter = ',')]
    ignore_users: Vec<String>,

    /// (Normal mode) Initial pinned note shown at the top of the chat
    #[arg(long)]
    pin: Option<String>,

    /// (Normal mode) Stream incoming chat messages as JSONL to a file without keeping them in RAM
    #[arg(long)]
    log: Option<PathBuf>,

    /// (Normal mode) Send desktop notifications (notify-send) on @mentions
    #[arg(long)]
    notify_mention: bool,

    /// (Normal mode) Send desktop notifications (notify-send) on Super Chats & new members
    #[arg(long)]
    notify_superchat: bool,

    /// (Normal mode) Emit terminal bell on mentions or paid/member events
    #[arg(long)]
    bell: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let streamer_mode = !cli.innertube;

    let auth = if cli.innertube {
        None
    } else {
        Some(AuthManager::from_paths_required(cli.secret.as_deref(), cli.token.as_deref()).await?)
    };

    let is_oauth = auth.as_ref().is_some_and(AuthManager::is_oauth);

    let (opts, mut config_store, saved_last_url) = if streamer_mode {
        let (mut cfg, cfg_path) = AppConfig::load_or_create(cli.config.as_deref())?;
        for raw in &cli.mention {
            for part in raw.split(',') {
                cfg.add_mention(part);
            }
        }
        for u in &cli.ignore_users {
            let norm = normalize_handle(u);
            if !norm.is_empty() && !cfg.ignored_users.iter().any(|x| normalize_handle(x) == norm) {
                cfg.ignored_users.push(norm);
            }
        }
        if let Some(pin) = cli.pin {
            cfg.pinned_banner = Some(pin);
        }
        if cli.notify_mention {
            cfg.notify_mentions = true;
        }
        if cli.notify_superchat {
            cfg.notify_superchats = true;
        }
        if cli.bell {
            cfg.bell_enabled = true;
        }
        if let Some(ref u) = cli.url {
            cfg.last_url = Some(u.clone());
        }
        let _ = cfg.save(&cfg_path);

        let opts = StreamerOptions {
            streamer_mode: true,
            is_oauth,
            mention_needles: cfg
                .mentions
                .iter()
                .map(|m| m.trim().to_ascii_lowercase())
                .filter(|m| !m.is_empty())
                .collect(),
            ignored_users: cfg.ignored_set(),
            pinned_banner: cfg.pinned_banner.clone(),
            show_timestamps: cfg.show_timestamps,
            show_badges: cfg.show_badges,
            highlight_questions: cfg.highlight_questions,
            questions_only: cfg.questions_only,
            events_only: cfg.events_only,
            clean_chat: cfg.clean_chat,
            notify_mentions: cfg.notify_mentions,
            notify_superchats: cfg.notify_superchats,
            bell_enabled: cfg.bell_enabled,
            toast_on_mention: cfg.toast_on_mention,
            log_path: cli.log,
        };
        let last_url = cfg.last_url.clone();
        let last_mtime = file_mtime(&cfg_path);
        (
            opts,
            Some(ConfigStore {
                cfg,
                path: cfg_path,
                last_mtime,
            }),
            last_url,
        )
    } else {
        (StreamerOptions::default(), None, None)
    };

    let initial_target = cli.url.map(|u| (1u64, u));
    let (target_tx, target_rx) = watch::channel(initial_target.clone());
    let (worker_tx, mut worker_rx) = mpsc::unbounded_channel::<WorkerEvent>();
    let (mod_tx, mod_rx) = mpsc::unbounded_channel::<ModCommand>();

    let log_tx = if streamer_mode {
        opts.log_path.clone().map(spawn_log_writer)
    } else {
        None
    };

    spawn_chat_worker(auth, target_rx, worker_tx, mod_rx);

    let (term_tx, mut term_rx) = mpsc::unbounded_channel::<Event>();
    std::thread::spawn(move || {
        while let Ok(ev) = event::read() {
            if term_tx.send(ev).is_err() {
                break;
            }
        }
    });

    let mut terminal = ratatui::init();
    let mut state = AppState::new(
        cli.history,
        initial_target.as_ref().map(|(_, u)| u.clone()),
        opts,
    );
    if state.url_draft.is_empty()
        && let Some(last) = saved_last_url
    {
        state.url_draft = last;
    }
    let mut target_seq = 1u64;
    let mut current_url = initial_target.map(|(_, u)| u);

    let res = run_event_loop(
        &mut terminal,
        &mut state,
        &mut worker_rx,
        &mut term_rx,
        &target_tx,
        &mod_tx,
        log_tx.as_ref(),
        &mut config_store,
        &mut target_seq,
        &mut current_url,
    )
    .await;

    ratatui::restore();
    res
}

struct ConfigStore {
    cfg: AppConfig,
    path: PathBuf,
    last_mtime: Option<SystemTime>,
}

fn file_mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn sync_config_if_dirty(
    config_store: &mut Option<ConfigStore>,
    state: &AppState,
    current_url: Option<&str>,
) {
    let Some(store) = config_store else {
        return;
    };

    let mut ignored: Vec<String> = state.ignored_users.iter().cloned().collect();
    ignored.sort();

    let mut updated = AppConfig {
        mentions: state.mention_needles.clone(),
        ignored_users: ignored,
        pinned_banner: state.pinned_banner.clone(),
        show_timestamps: state.show_timestamps,
        show_badges: state.show_badges,
        clean_chat: state.clean_chat,
        highlight_questions: state.highlight_questions,
        questions_only: state.questions_only,
        events_only: state.events_only,
        notify_mentions: state.notify_mentions,
        notify_superchats: state.notify_superchats,
        bell_enabled: state.bell_enabled,
        toast_on_mention: state.toast_on_mention,
        last_url: current_url
            .map(ToString::to_string)
            .or_else(|| store.cfg.last_url.clone()),
    };
    updated.ensure_default_mention();

    if updated != store.cfg {
        store.cfg = updated;
        if store.cfg.save(&store.path).is_ok() {
            store.last_mtime = file_mtime(&store.path);
        }
    }
}

fn reload_config_if_changed(config_store: &mut Option<ConfigStore>, state: &mut AppState) -> bool {
    let Some(store) = config_store else {
        return false;
    };
    let current_mtime = file_mtime(&store.path);
    if current_mtime.is_none() || current_mtime == store.last_mtime {
        return false;
    }

    let Ok(new_cfg) = AppConfig::load_existing(&store.path) else {
        return false;
    };
    store.last_mtime = current_mtime;
    if new_cfg == store.cfg {
        return false;
    }

    state.highlight_questions = new_cfg.highlight_questions;
    state.questions_only = new_cfg.questions_only;
    state.events_only = new_cfg.events_only;
    state.clean_chat = new_cfg.clean_chat;
    state.show_timestamps = new_cfg.show_timestamps;
    state.show_badges = new_cfg.show_badges;
    state.toast_on_mention = new_cfg.toast_on_mention;
    state.notify_mentions = new_cfg.notify_mentions;
    state.notify_superchats = new_cfg.notify_superchats;
    state.bell_enabled = new_cfg.bell_enabled;
    state.pinned_banner = new_cfg.pinned_banner.clone();
    state.ignored_users = new_cfg.ignored_set();
    state.mention_needles = new_cfg
        .mentions
        .iter()
        .map(|m| m.trim().to_ascii_lowercase())
        .filter(|m| !m.is_empty())
        .collect();
    state.recompute_message_flags();
    store.cfg = new_cfg;
    state.set_flash("Reloaded config.json");
    true
}

fn spawn_log_writer(path: PathBuf) -> mpsc::UnboundedSender<String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let Ok(mut file) = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .await
        else {
            return;
        };

        while let Some(line) = rx.recv().await {
            let _ = file.write_all(line.as_bytes()).await;
            let _ = file.write_all(b"\n").await;
        }
    });
    tx
}

#[allow(clippy::too_many_arguments)]
async fn run_event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    state: &mut AppState,
    worker_rx: &mut mpsc::UnboundedReceiver<WorkerEvent>,
    term_rx: &mut mpsc::UnboundedReceiver<Event>,
    target_tx: &watch::Sender<Option<(u64, String)>>,
    mod_tx: &mpsc::UnboundedSender<ModCommand>,
    log_tx: Option<&mpsc::UnboundedSender<String>>,
    config_store: &mut Option<ConfigStore>,
    target_seq: &mut u64,
    current_url: &mut Option<String>,
) -> Result<()> {
    let mut tick = tokio::time::interval(Duration::from_millis(120));
    let mut last_config_poll = Instant::now();

    loop {
        terminal.draw(|frame| ui::render(frame, state))?;

        tokio::select! {
            Some(ev) = worker_rx.recv() => {
                handle_worker_event(state, ev, log_tx);
                while let Ok(extra) = worker_rx.try_recv() {
                    handle_worker_event(state, extra, log_tx);
                }
                sync_config_if_dirty(config_store, state, current_url.as_deref());
            }
            Some(ev) = term_rx.recv() => {
                if let Event::Key(key) = ev
                    && key.kind == KeyEventKind::Press
                {
                    let content_width = terminal
                        .size()
                        .map(|s| s.width.saturating_sub(1) as usize)
                        .unwrap_or(80);
                    let action = handle_key(state, key, content_width);
                    match action {
                        LoopAction::Quit => break,
                        LoopAction::Connect(url) => {
                            *target_seq += 1;
                            *current_url = Some(url.clone());
                            state.clear_chat();
                            state.meta = Default::default();
                            state.status = ConnectionStatus::Connecting;
                            state.paused = false;
                            state.following = true;
                            let _ = target_tx.send(Some((*target_seq, url)));
                        }
                        LoopAction::Reconnect => {
                            if let Some(url) = current_url.clone() {
                                *target_seq += 1;
                                state.status = ConnectionStatus::Connecting;
                                state.push_system_notice("Reconnecting…");
                                let _ = target_tx.send(Some((*target_seq, url)));
                            } else {
                                state.set_flash("No stream URL set — press i to enter one");
                            }
                        }
                        LoopAction::SendMod(cmd) => {
                            if state.streamer_mode {
                                let _ = mod_tx.send(cmd);
                            }
                        }
                        LoopAction::Continue => {}
                    }
                    sync_config_if_dirty(config_store, state, current_url.as_deref());
                }
            }
            _ = tick.tick() => {
                if let Some(at) = state.pending_g_at
                    && at.elapsed() > Duration::from_millis(600)
                {
                    state.pending_g_at = None;
                }
                if let Some(at) = state.pending_d_at
                    && at.elapsed() > Duration::from_millis(600)
                {
                    state.pending_d_at = None;
                }
                if last_config_poll.elapsed() >= Duration::from_millis(500) {
                    last_config_poll = Instant::now();
                    reload_config_if_changed(config_store, state);
                }
            }
        }
    }

    Ok(())
}

fn handle_worker_event(
    state: &mut AppState,
    event: WorkerEvent,
    log_tx: Option<&mpsc::UnboundedSender<String>>,
) {
    match event {
        WorkerEvent::Connecting => {
            state.status = ConnectionStatus::Connecting;
        }
        WorkerEvent::Metadata(meta) => {
            state.meta = meta;
            if matches!(state.status, ConnectionStatus::Connecting | ConnectionStatus::Idle) {
                state.status = ConnectionStatus::Live;
            }
        }
        WorkerEvent::SelfNeedles(needles) => {
            for n in needles {
                state.add_mention_needle(&n);
            }
        }
        WorkerEvent::Messages(msgs) => {
            state.status = ConnectionStatus::Live;
            let delivered = state.push_messages(msgs);
            if state.streamer_mode {
                process_streamer_side_effects(state, &delivered, log_tx);
            }
        }
        WorkerEvent::Deleted(msg_id) => {
            state.mark_message_deleted(&msg_id);
        }
        WorkerEvent::ActionFeedback(msg) => {
            state.set_flash(msg);
        }
        WorkerEvent::Ended(reason) => {
            state.status = ConnectionStatus::Ended;
            state.push_system_notice(reason);
        }
        WorkerEvent::Error(err) => {
            state.status = ConnectionStatus::Error(err.clone());
            state.push_system_notice(format!("Error: {err}"));
        }
    }
}

fn process_streamer_side_effects(
    state: &AppState,
    delivered: &[ChatMessage],
    log_tx: Option<&mpsc::UnboundedSender<String>>,
) {
    let mut ring_bell = false;

    for msg in delivered {
        if let Some(tx) = log_tx {
            let entry = LogEntry {
                id: &msg.id,
                timestamp: &msg.timestamp,
                kind: &msg.kind,
                author: &msg.author,
                author_channel_id: &msg.author_channel_id,
                amount: msg.amount.as_deref(),
                text: &msg.text,
                is_question: msg.is_question,
                is_mention: msg.is_mention,
            };
            if let Ok(json_line) = serde_json::to_string(&entry) {
                let _ = tx.send(json_line);
            }
        }

        if msg.is_mention {
            if state.bell_enabled {
                ring_bell = true;
            }
            if state.notify_mentions {
                send_desktop_notification(
                    &format!("Mention from {}", ui::format_handle(&msg.author)),
                    &msg.text,
                );
            }
        }

        if msg.is_important_event() {
            if state.bell_enabled {
                ring_bell = true;
            }
            if state.notify_superchats {
                let title = match &msg.amount {
                    Some(amt) => format!("{amt} from {}", ui::format_handle(&msg.author)),
                    None => format!("Member event: {}", ui::format_handle(&msg.author)),
                };
                send_desktop_notification(&title, &msg.text);
            }
        }
    }

    if ring_bell {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(b"\x07");
        let _ = out.flush();
    }
}

fn send_desktop_notification(summary: &str, body: &str) {
    let summary = summary.to_string();
    let body = body.to_string();
    tokio::spawn(async move {
        let _ = tokio::process::Command::new("notify-send")
            .args(["-a", "yt-chat-tui", &summary, &body])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await;
    });
}

enum LoopAction {
    Continue,
    Quit,
    Connect(String),
    Reconnect,
    SendMod(ModCommand),
}

fn handle_key(state: &mut AppState, key: KeyEvent, content_width: usize) -> LoopAction {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return LoopAction::Quit;
    }

    match state.mode.clone() {
        InputMode::Help => handle_settings_or_help_key(state, key),
        InputMode::Search => match key.code {
            KeyCode::Esc => {
                state.search_draft.clear();
                state.search_query.clear();
                state.filter_only = false;
                state.active_match_msg_idx = None;
                state.mode = InputMode::Normal;
            }
            KeyCode::Enter => {
                state.search_query = state.search_draft.trim().to_string();
                state.mode = InputMode::Normal;
                if let Some(idx) = state.step_search_match(true) {
                    ui::scroll_to_message(state, idx, content_width);
                }
            }
            KeyCode::Backspace => {
                state.search_draft.pop();
                state.search_query = state.search_draft.trim().to_string();
            }
            KeyCode::Char(c) => {
                state.search_draft.push(c);
                state.search_query = state.search_draft.trim().to_string();
            }
            _ => {}
        },
        InputMode::UrlInput => match key.code {
            KeyCode::Esc => {
                state.mode = InputMode::Normal;
            }
            KeyCode::Enter => {
                let url = state.url_draft.trim().to_string();
                state.mode = InputMode::Normal;
                if !url.is_empty() {
                    return LoopAction::Connect(url);
                }
            }
            KeyCode::Backspace => {
                state.url_draft.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                state.url_draft.clear();
            }
            KeyCode::Char(c) => {
                state.url_draft.push(c);
            }
            _ => {}
        },
        InputMode::ReplyInput => match key.code {
            KeyCode::Esc => {
                state.reply_draft.clear();
                state.mode = InputMode::Normal;
            }
            KeyCode::Enter => {
                let text = state.reply_draft.trim().to_string();
                state.reply_draft.clear();
                state.mode = InputMode::Normal;
                if !text.is_empty() {
                    return LoopAction::SendMod(ModCommand::SendMessage(text));
                }
            }
            KeyCode::Backspace => {
                state.reply_draft.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                state.reply_draft.clear();
            }
            KeyCode::Char(c) => {
                state.reply_draft.push(c);
            }
            _ => {}
        },
        InputMode::PinInput => match key.code {
            KeyCode::Esc => {
                state.pin_draft.clear();
                state.mode = InputMode::Normal;
            }
            KeyCode::Enter => {
                let note = state.pin_draft.trim().to_string();
                state.pin_draft.clear();
                state.mode = InputMode::Normal;
                state.pinned_banner = if note.is_empty() { None } else { Some(note) };
            }
            KeyCode::Backspace => {
                state.pin_draft.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                state.pin_draft.clear();
            }
            KeyCode::Char(c) => {
                state.pin_draft.push(c);
            }
            _ => {}
        },
        InputMode::ConfirmBan { channel_id, author } => match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                state.mode = InputMode::Normal;
                return LoopAction::SendMod(ModCommand::BanUser { channel_id, author });
            }
            _ => {
                state.mode = InputMode::Normal;
                state.set_flash("Ban cancelled");
            }
        },
        InputMode::Normal => return handle_normal_key(state, key, content_width),
    }

    LoopAction::Continue
}

fn handle_normal_key(state: &mut AppState, key: KeyEvent, content_width: usize) -> LoopAction {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let half_page = (state.viewport_height / 2).max(1);
    let full_page = state.viewport_height.saturating_sub(2).max(1);

    if !ctrl
        && let KeyCode::Char(c @ '0'..='9') = key.code
        && (c != '0' || !state.count_buf.is_empty())
    {
        if state.count_buf.len() < 4 {
            state.count_buf.push(c);
        }
        return LoopAction::Continue;
    }

    match key.code {
        KeyCode::Char(' ') => {
            state.count_buf.clear();
            state.pending_g_at = None;
            state.pending_d_at = None;
            state.toggle_pause();
        }
        KeyCode::Char('j') | KeyCode::Down => {
            state.pending_g_at = None;
            state.pending_d_at = None;
            let n = state.take_count();
            state.scroll_down(n);
        }
        KeyCode::Char('k') | KeyCode::Up => {
            state.pending_g_at = None;
            state.pending_d_at = None;
            let n = state.take_count();
            state.scroll_up(n);
        }
        KeyCode::Char('d') if ctrl => {
            state.count_buf.clear();
            state.scroll_down(half_page);
        }
        KeyCode::Char('u') if ctrl => {
            state.count_buf.clear();
            state.scroll_up(half_page);
        }
        KeyCode::Char('f') if ctrl => {
            state.count_buf.clear();
            state.scroll_down(full_page);
        }
        KeyCode::Char('b') if ctrl => {
            state.count_buf.clear();
            state.scroll_up(full_page);
        }
        KeyCode::PageDown => {
            state.count_buf.clear();
            state.scroll_down(full_page);
        }
        KeyCode::PageUp => {
            state.count_buf.clear();
            state.scroll_up(full_page);
        }
        KeyCode::Char('g') if !ctrl => {
            state.count_buf.clear();
            state.pending_d_at = None;
            if let Some(at) = state.pending_g_at
                && at.elapsed() <= Duration::from_millis(600)
            {
                state.pending_g_at = None;
                state.jump_top();
            } else {
                state.pending_g_at = Some(Instant::now());
            }
        }
        KeyCode::Char('G') => {
            state.count_buf.clear();
            state.pending_g_at = None;
            state.pending_d_at = None;
            state.jump_bottom_and_resume();
        }
        KeyCode::Char('/') => {
            state.count_buf.clear();
            state.pending_g_at = None;
            state.search_draft = state.search_query.clone();
            state.mode = InputMode::Search;
        }
        KeyCode::Char('f') => {
            state.count_buf.clear();
            if state.search_query.is_empty() {
                state.filter_only = true;
                state.search_draft.clear();
                state.mode = InputMode::Search;
            } else {
                state.filter_only = !state.filter_only;
                state.scroll_line = state.max_scroll_line();
            }
        }
        KeyCode::Char('n') => {
            state.count_buf.clear();
            if let Some(idx) = state.step_search_match(true) {
                ui::scroll_to_message(state, idx, content_width);
            } else if !state.search_query.is_empty() {
                state.set_flash("No matches found");
            }
        }
        KeyCode::Char('N') => {
            state.count_buf.clear();
            if let Some(idx) = state.step_search_match(false) {
                ui::scroll_to_message(state, idx, content_width);
            } else if !state.search_query.is_empty() {
                state.set_flash("No matches found");
            }
        }
        KeyCode::Esc => {
            state.count_buf.clear();
            state.pending_g_at = None;
            state.pending_d_at = None;
            state.search_query.clear();
            state.search_draft.clear();
            state.filter_only = false;
            state.active_match_msg_idx = None;
            state.selected_msg_idx = None;
            state.questions_only = false;
            state.events_only = false;
            state.dismiss_toast();
        }
        KeyCode::Char('t') => {
            state.count_buf.clear();
            state.show_timestamps = !state.show_timestamps;
        }
        KeyCode::Char('b') => {
            state.count_buf.clear();
            state.show_badges = !state.show_badges;
        }
        KeyCode::Char('i') | KeyCode::Char('o') => {
            state.count_buf.clear();
            state.mode = InputMode::UrlInput;
        }
        KeyCode::Char('c') => {
            state.count_buf.clear();
            state.clear_chat();
            state.set_flash("Chat cleared");
        }
        KeyCode::Char('r') => {
            state.count_buf.clear();
            return LoopAction::Reconnect;
        }
        KeyCode::Char('?') => {
            state.count_buf.clear();
            state.settings_tab = SettingsTab::Settings;
            state.settings_mention_draft = None;
            state.mode = InputMode::Help;
        }
        KeyCode::Char('q') => {
            return LoopAction::Quit;
        }

        // ---- Streamer-mode-only keybindings (ignored in --innertube mode) ----
        KeyCode::Char('J') if state.streamer_mode => {
            state.count_buf.clear();
            if let Some(idx) = state.step_selection(true) {
                ui::scroll_to_message(state, idx, content_width);
            }
        }
        KeyCode::Char('K') if state.streamer_mode => {
            state.count_buf.clear();
            if let Some(idx) = state.step_selection(false) {
                ui::scroll_to_message(state, idx, content_width);
            }
        }
        KeyCode::Char('m') if state.streamer_mode => {
            state.count_buf.clear();
            if !state.is_oauth {
                state.set_flash("OAuth secret.json required to send messages");
            } else {
                state.reply_draft = state
                    .selected_message()
                    .map(|m| format!("{} ", ui::format_handle(&m.author)))
                    .unwrap_or_default();
                state.mode = InputMode::ReplyInput;
            }
        }
        KeyCode::Char('x') if state.streamer_mode => {
            state.count_buf.clear();
            if let Some(action) = delete_selected_action(state) {
                return action;
            }
        }
        KeyCode::Char('d') if state.streamer_mode && !ctrl => {
            state.count_buf.clear();
            if let Some(at) = state.pending_d_at
                && at.elapsed() <= Duration::from_millis(600)
            {
                state.pending_d_at = None;
                if let Some(action) = delete_selected_action(state) {
                    return action;
                }
            } else {
                state.pending_d_at = Some(Instant::now());
            }
        }
        KeyCode::Char('T') if state.streamer_mode => {
            state.count_buf.clear();
            if !state.is_oauth {
                state.set_flash("OAuth secret.json required for moderation");
            } else if let Some(msg) = state.selected_message().cloned() {
                if msg.author_channel_id.is_empty() {
                    state.set_flash("Selected message has no channel ID");
                } else {
                    return LoopAction::SendMod(ModCommand::TimeoutUser {
                        channel_id: msg.author_channel_id,
                        author: ui::format_handle(&msg.author),
                        seconds: 300,
                    });
                }
            } else {
                state.set_flash("Select a message with J/K first");
            }
        }
        KeyCode::Char('B') if state.streamer_mode => {
            state.count_buf.clear();
            if !state.is_oauth {
                state.set_flash("OAuth secret.json required for moderation");
            } else if let Some(msg) = state.selected_message().cloned() {
                if msg.author_channel_id.is_empty() {
                    state.set_flash("Selected message has no channel ID");
                } else {
                    state.mode = InputMode::ConfirmBan {
                        channel_id: msg.author_channel_id,
                        author: msg.author,
                    };
                }
            } else {
                state.set_flash("Select a message with J/K first");
            }
        }
        KeyCode::Char('M') if state.streamer_mode => {
            state.count_buf.clear();
            if let Some(msg) = state.selected_message().cloned() {
                let candidate = format!("{}: {}", ui::format_handle(&msg.author), msg.text);
                if state.pinned_banner.as_deref() == Some(candidate.as_str()) {
                    state.pinned_banner = None;
                } else {
                    state.pinned_banner = Some(candidate);
                }
            } else if state.pinned_banner.is_some() {
                state.pinned_banner = None;
            } else {
                state.pin_draft.clear();
                state.mode = InputMode::PinInput;
            }
        }
        KeyCode::Char('Q') if state.streamer_mode => {
            state.count_buf.clear();
            state.questions_only = !state.questions_only;
            if state.questions_only {
                state.events_only = false;
            }
            state.scroll_line = state.max_scroll_line();
        }
        KeyCode::Char('s') if state.streamer_mode => {
            state.count_buf.clear();
            state.events_only = !state.events_only;
            if state.events_only {
                state.questions_only = false;
            }
            state.scroll_line = state.max_scroll_line();
        }
        KeyCode::Char('w') if state.streamer_mode => {
            state.count_buf.clear();
            state.clean_chat = !state.clean_chat;
            state.set_flash(if state.clean_chat {
                "Clean/Top filter ON"
            } else {
                "Showing all messages"
            });
            state.scroll_line = state.max_scroll_line();
        }
        KeyCode::Char('X') if state.streamer_mode => {
            state.count_buf.clear();
            if let Some(msg) = state.selected_message().cloned() {
                let norm = normalize_handle(&msg.author);
                state.ignored_users.insert(norm);
                state.selected_msg_idx = None;
                state.set_flash(format!("Hid {}", ui::format_handle(&msg.author)));
            } else {
                state.set_flash("Select a message with J/K first");
            }
        }
        KeyCode::Char('D') if state.streamer_mode => {
            state.count_buf.clear();
            let enable = !(state.notify_mentions || state.notify_superchats);
            state.notify_mentions = enable;
            state.notify_superchats = enable;
            state.set_flash(if enable {
                "Desktop notifications ON"
            } else {
                "Desktop notifications OFF"
            });
        }
        KeyCode::Char('A') if state.streamer_mode => {
            state.count_buf.clear();
            state.bell_enabled = !state.bell_enabled;
            state.set_flash(if state.bell_enabled {
                "Terminal bell ON"
            } else {
                "Terminal bell OFF"
            });
        }

        _ => {
            state.count_buf.clear();
            state.pending_g_at = None;
            state.pending_d_at = None;
        }
    }

    LoopAction::Continue
}

fn handle_settings_or_help_key(state: &mut AppState, key: KeyEvent) {
    if !state.streamer_mode {
        if matches!(
            key.code,
            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q')
        ) {
            state.mode = InputMode::Normal;
        }
        return;
    }

    if let Some(mut draft) = state.settings_mention_draft.take() {
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter => {
                let trimmed = draft.trim().to_string();
                if !trimmed.is_empty() {
                    state.add_mention_needle(&trimmed);
                    state.recompute_message_flags();
                    state.set_flash(format!("Added mention '{trimmed}'"));
                }
            }
            KeyCode::Backspace => {
                draft.pop();
                state.settings_mention_draft = Some(draft);
            }
            KeyCode::Char(c) => {
                draft.push(c);
                state.settings_mention_draft = Some(draft);
            }
            _ => {
                state.settings_mention_draft = Some(draft);
            }
        }
        return;
    }

    let len = SettingKind::ALL.len();
    match key.code {
        KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => {
            state.mode = InputMode::Normal;
        }
        KeyCode::Tab => {
            state.settings_tab = match state.settings_tab {
                SettingsTab::Settings => SettingsTab::Keybinds,
                SettingsTab::Keybinds => SettingsTab::Settings,
            };
        }
        KeyCode::Char('j') | KeyCode::Down if state.settings_tab == SettingsTab::Settings => {
            state.settings_cursor = (state.settings_cursor + 1) % len;
        }
        KeyCode::Char('k') | KeyCode::Up if state.settings_tab == SettingsTab::Settings => {
            state.settings_cursor = if state.settings_cursor == 0 {
                len - 1
            } else {
                state.settings_cursor - 1
            };
        }
        KeyCode::Char('g') if state.settings_tab == SettingsTab::Settings => {
            state.settings_cursor = 0;
        }
        KeyCode::Char('G') if state.settings_tab == SettingsTab::Settings => {
            state.settings_cursor = len - 1;
        }
        KeyCode::Char(' ')
        | KeyCode::Enter
        | KeyCode::Char('l')
        | KeyCode::Char('h')
        | KeyCode::Right
        | KeyCode::Left
            if state.settings_tab == SettingsTab::Settings =>
        {
            if let Some(&kind) = SettingKind::ALL.get(state.settings_cursor) {
                apply_setting_toggle(state, kind);
            }
        }
        _ => {}
    }
}

fn apply_setting_toggle(state: &mut AppState, kind: SettingKind) {
    match kind {
        SettingKind::HighlightQuestions => {
            state.highlight_questions = !state.highlight_questions;
        }
        SettingKind::QuestionsOnly => {
            state.questions_only = !state.questions_only;
            if state.questions_only {
                state.events_only = false;
            }
        }
        SettingKind::EventsOnly => {
            state.events_only = !state.events_only;
            if state.events_only {
                state.questions_only = false;
            }
        }
        SettingKind::CleanChat => {
            state.clean_chat = !state.clean_chat;
        }
        SettingKind::ShowTimestamps => {
            state.show_timestamps = !state.show_timestamps;
        }
        SettingKind::ShowBadges => {
            state.show_badges = !state.show_badges;
        }
        SettingKind::ToastOnMention => {
            state.toast_on_mention = !state.toast_on_mention;
            if !state.toast_on_mention {
                state.dismiss_toast();
            }
        }
        SettingKind::NotifyMentions => {
            state.notify_mentions = !state.notify_mentions;
        }
        SettingKind::NotifySuperchats => {
            state.notify_superchats = !state.notify_superchats;
        }
        SettingKind::BellEnabled => {
            state.bell_enabled = !state.bell_enabled;
        }
        SettingKind::AddMention => {
            state.settings_mention_draft = Some(String::new());
        }
        SettingKind::ClearIgnored => {
            state.ignored_users.clear();
            state.set_flash("Cleared ignored users");
        }
        SettingKind::ClearPin => {
            state.pinned_banner = None;
        }
    }
}

fn delete_selected_action(state: &mut AppState) -> Option<LoopAction> {
    if !state.is_oauth {
        state.set_flash("OAuth secret.json required to delete messages");
        return None;
    }
    let Some(msg) = state.selected_message().cloned() else {
        state.set_flash("Select a message with J/K first");
        return None;
    };
    if msg.id.is_empty() {
        state.set_flash("Cannot delete system notice");
        return None;
    }
    Some(LoopAction::SendMod(ModCommand::DeleteMessage(msg.id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    #[test]
    fn innertube_mode_ignores_streamer_keys() {
        let mut state = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions {
                streamer_mode: false,
                is_oauth: false,
                ..Default::default()
            },
        );
        for c in ['Q', 's', 'w', 'm', 'M', 'D', 'A', 'J', 'K', 'x'] {
            let _ = handle_key(&mut state, key(c), 80);
            assert_eq!(state.mode, InputMode::Normal);
            assert!(!state.questions_only);
            assert!(!state.events_only);
            assert!(!state.clean_chat);
            assert!(!state.bell_enabled);
            assert!(state.selected_msg_idx.is_none());
        }
    }

    #[test]
    fn normal_mode_enables_streamer_keys() {
        let mut state = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions {
                streamer_mode: true,
                is_oauth: true,
                ..Default::default()
            },
        );
        let _ = handle_key(&mut state, key('Q'), 80);
        assert!(state.questions_only);

        let _ = handle_key(&mut state, key('m'), 80);
        assert_eq!(state.mode, InputMode::ReplyInput);
    }

    #[test]
    fn settings_popup_vim_nav_updates_and_live_reloads_config() {
        let dir = std::env::temp_dir().join(format!("yt_chat_tui_live_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg_path = dir.join("config.json");
        let (cfg, _) = AppConfig::load_or_create(Some(&cfg_path)).unwrap();

        let mut store = Some(ConfigStore {
            cfg: cfg.clone(),
            path: cfg_path.clone(),
            last_mtime: file_mtime(&cfg_path),
        });

        let mut state = AppState::new(
            200,
            Some("dQw4w9WgXcQ".to_string()),
            StreamerOptions {
                streamer_mode: true,
                highlight_questions: cfg.highlight_questions,
                ..Default::default()
            },
        );
        assert!(state.highlight_questions);

        // Open settings with '?' and toggle HighlightQuestions (index 0) with Space
        let _ = handle_key(&mut state, key('?'), 80);
        assert_eq!(state.mode, InputMode::Help);
        let _ = handle_key(&mut state, key(' '), 80);
        assert!(!state.highlight_questions);

        sync_config_if_dirty(&mut store, &state, None);
        let disk = AppConfig::load_existing(&cfg_path).unwrap();
        assert!(!disk.highlight_questions);

        // Simulate external edit to config.json and test live reload
        std::thread::sleep(Duration::from_millis(20));
        let mut edited = disk;
        edited.highlight_questions = true;
        edited.save(&cfg_path).unwrap();
        // Force mtime difference on coarse filesystems
        store.as_mut().unwrap().last_mtime = None;

        assert!(reload_config_if_changed(&mut store, &mut state));
        assert!(state.highlight_questions);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
