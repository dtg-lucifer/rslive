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

pub const APP_CONFIG_DIR_NAME: &str = "rslive";
pub const LEGACY_CONFIG_DIR_NAME: &str = "yt-chat-tui";

pub fn resolve_config_path(explicit: Option<&Path>) -> PathBuf {
    let cwd = Path::new(".");
    let exe = exe_dir();
    let dirs = candidate_config_dirs();
    resolve_config_path_with(explicit, cwd, exe.as_deref(), &dirs)
}

pub fn resolve_config_path_with(
    explicit: Option<&Path>,
    cwd: &Path,
    exe_dir: Option<&Path>,
    config_dirs: &[PathBuf],
) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }

    let local = cwd.join("config.json");
    if local.exists() || cwd.join("secret.json").exists() {
        return local;
    }

    if let Some(dir) = exe_dir {
        let exe_cfg = dir.join("config.json");
        if exe_cfg.exists() {
            return exe_cfg;
        }
    }

    for dir in config_dirs {
        let cfg = dir.join("config.json");
        if cfg.exists() {
            return cfg;
        }
    }

    config_dirs
        .first()
        .map(|dir| dir.join("config.json"))
        .unwrap_or(local)
}

pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

pub fn candidate_config_dirs() -> Vec<PathBuf> {
    let mut bases = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        bases.push(PathBuf::from(xdg));
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        let home_cfg = PathBuf::from(home).join(".config");
        if !bases.contains(&home_cfg) {
            bases.push(home_cfg);
        }
    }
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA")
        && !appdata.is_empty()
    {
        let appdata_dir = PathBuf::from(appdata);
        if !bases.contains(&appdata_dir) {
            bases.push(appdata_dir);
        }
    }
    #[cfg(windows)]
    if let Some(profile) = std::env::var_os("USERPROFILE")
        && !profile.is_empty()
    {
        let profile_cfg = PathBuf::from(profile).join(".config");
        if !bases.contains(&profile_cfg) {
            bases.push(profile_cfg);
        }
    }

    let mut dirs = Vec::with_capacity(bases.len() * 2);
    for base in &bases {
        dirs.push(base.join(APP_CONFIG_DIR_NAME));
    }
    for base in &bases {
        dirs.push(base.join(LEGACY_CONFIG_DIR_NAME));
    }
    dirs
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

    #[test]
    fn resolves_config_path_across_cwd_exe_dir_and_rslive_config_dir() {
        let root = std::env::temp_dir().join(format!("yt_chat_tui_cfg_res_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cwd = root.join("cwd");
        let exe = root.join("bin");
        let rslive = root.join("home/.config/rslive");
        let legacy = root.join("home/.config/yt-chat-tui");
        std::fs::create_dir_all(&cwd).unwrap();
        std::fs::create_dir_all(&exe).unwrap();
        std::fs::create_dir_all(&rslive).unwrap();
        std::fs::create_dir_all(&legacy).unwrap();

        let dirs = vec![rslive.clone(), legacy.clone()];

        // Defaults to $HOME/.config/rslive/config.json when nothing exists yet.
        assert_eq!(
            resolve_config_path_with(None, &cwd, Some(&exe), &dirs),
            rslive.join("config.json")
        );

        // Falls back to legacy config if only legacy exists.
        std::fs::write(legacy.join("config.json"), "{}").unwrap();
        assert_eq!(
            resolve_config_path_with(None, &cwd, Some(&exe), &dirs),
            legacy.join("config.json")
        );

        // Prefers rslive config over legacy config.
        std::fs::write(rslive.join("config.json"), "{}").unwrap();
        assert_eq!(
            resolve_config_path_with(None, &cwd, Some(&exe), &dirs),
            rslive.join("config.json")
        );

        // Prefers binary directory config.json over ~/.config/rslive.
        std::fs::write(exe.join("config.json"), "{}").unwrap();
        assert_eq!(
            resolve_config_path_with(None, &cwd, Some(&exe), &dirs),
            exe.join("config.json")
        );

        // Prefers CWD config.json over everything else.
        std::fs::write(cwd.join("config.json"), "{}").unwrap();
        assert_eq!(
            resolve_config_path_with(None, &cwd, Some(&exe), &dirs),
            cwd.join("config.json")
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
