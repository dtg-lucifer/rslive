use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::model::normalize_handle;

pub const DEFAULT_YOUTUBE_USERNAME: &str = "thesolodevpiush";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub mentions: Vec<String>,
    pub ignored_users: Vec<String>,
    pub pinned_banner: Option<String>,
    pub show_timestamps: bool,
    pub show_badges: bool,
    pub clean_chat: bool,
    pub highlight_questions: bool,
    pub questions_only: bool,
    pub events_only: bool,
    pub notify_mentions: bool,
    pub notify_superchats: bool,
    pub bell_enabled: bool,
    pub toast_on_mention: bool,
    pub last_url: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            mentions: vec![
                DEFAULT_YOUTUBE_USERNAME.to_string(),
                format!("@{DEFAULT_YOUTUBE_USERNAME}"),
            ],
            ignored_users: Vec::new(),
            pinned_banner: None,
            show_timestamps: true,
            show_badges: true,
            clean_chat: false,
            highlight_questions: true,
            questions_only: false,
            events_only: false,
            notify_mentions: false,
            notify_superchats: false,
            bell_enabled: false,
            toast_on_mention: true,
            last_url: None,
        }
    }
}

impl AppConfig {
    pub fn load_or_create(explicit: Option<&Path>) -> Result<(Self, PathBuf)> {
        let path = resolve_config_path(explicit);
        if path.exists() {
            let cfg = Self::load_existing(&path)?;
            return Ok((cfg, path));
        }

        let cfg = AppConfig::default();
        cfg.save(&path)?;
        Ok((cfg, path))
    }

    pub fn load_existing(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path).with_context(|| {
            format!("Failed to read config file at {}", path.display())
        })?;
        let mut cfg: AppConfig = serde_json::from_str(&raw).with_context(|| {
            format!("Invalid JSON in config file at {}", path.display())
        })?;
        cfg.ensure_default_mention();
        Ok(cfg)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)?;
        std::fs::write(path, body)?;
        Ok(())
    }

    pub fn ensure_default_mention(&mut self) {
        let has_default = self
            .mentions
            .iter()
            .any(|m| normalize_handle(m) == DEFAULT_YOUTUBE_USERNAME);
        if !has_default {
            self.mentions.push(DEFAULT_YOUTUBE_USERNAME.to_string());
            self.mentions.push(format!("@{DEFAULT_YOUTUBE_USERNAME}"));
        }
    }

    pub fn add_mention(&mut self, raw: &str) {
        let trimmed = raw.trim().to_ascii_lowercase();
        if !trimmed.is_empty() && !self.mentions.iter().any(|m| m.eq_ignore_ascii_case(&trimmed)) {
            self.mentions.push(trimmed);
        }
    }

    pub fn ignored_set(&self) -> HashSet<String> {
        self.ignored_users
            .iter()
            .map(|u| normalize_handle(u))
            .filter(|u| !u.is_empty())
            .collect()
    }
}

pub fn resolve_config_path(explicit: Option<&Path>) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }

    let local = PathBuf::from("config.json");
    if local.exists() || Path::new("secret.json").exists() {
        return local;
    }

    if let Some(dir) = config_dir() {
        return dir.join("config.json");
    }

    local
}

fn config_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .map(|base| base.join("yt-chat-tui"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_loads_and_persists_config() {
        let dir = std::env::temp_dir().join(format!("yt_chat_tui_cfg_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg_path = dir.join("config.json");

        let (mut cfg, loaded_path) = AppConfig::load_or_create(Some(&cfg_path)).unwrap();
        assert_eq!(loaded_path, cfg_path);
        assert!(cfg.mentions.iter().any(|m| m == "thesolodevpiush"));
        assert!(cfg.toast_on_mention);
        assert!(cfg.highlight_questions);

        cfg.questions_only = true;
        cfg.highlight_questions = false;
        cfg.ignored_users.push("nightbot".to_string());
        cfg.save(&cfg_path).unwrap();

        let (reloaded, _) = AppConfig::load_or_create(Some(&cfg_path)).unwrap();
        assert!(reloaded.questions_only);
        assert!(!reloaded.highlight_questions);
        assert_eq!(reloaded.ignored_users, vec!["nightbot".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
