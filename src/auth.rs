use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use url::Url;

const YOUTUBE_CHAT_SCOPE: &str = "https://www.googleapis.com/auth/youtube.force-ssl";
const DEFAULT_AUTH_URI: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const DEFAULT_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";

#[derive(Debug, Clone, Deserialize)]
struct GoogleSecretFile {
    installed: Option<OAuthClientConfig>,
    web: Option<OAuthClientConfig>,
    client_id: Option<String>,
    client_secret: Option<String>,
    auth_uri: Option<String>,
    token_uri: Option<String>,
    api_key: Option<String>,
    key: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OAuthClientConfig {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default = "default_auth_uri")]
    pub auth_uri: String,
    #[serde(default = "default_token_uri")]
    pub token_uri: String,
}

fn default_auth_uri() -> String {
    DEFAULT_AUTH_URI.to_string()
}

fn default_token_uri() -> String {
    DEFAULT_TOKEN_URI.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredToken {
    access_token: String,
    refresh_token: Option<String>,
    expires_at: DateTime<Utc>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenEndpointResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default = "default_expires_in")]
    expires_in: i64,
}

fn default_expires_in() -> i64 {
    3600
}

#[derive(Debug, Clone)]
pub enum AuthCredential {
    Bearer(String),
    ApiKey(String),
}

#[derive(Clone)]
pub struct AuthManager {
    http: reqwest::Client,
    mode: AuthMode,
}

#[derive(Clone)]
enum AuthMode {
    ApiKey(String),
    OAuth {
        client: OAuthClientConfig,
        token_path: PathBuf,
        state: Arc<Mutex<Option<StoredToken>>>,
    },
}

impl AuthManager {
    pub async fn from_paths_required(
        secret_arg: Option<&Path>,
        token_arg: Option<&Path>,
    ) -> Result<Self> {
        let Some(secret_path) = find_secret_path(secret_arg)? else {
            bail!(
                "No secret.json found for Normal (authenticated) mode.\n\
                 Place your Google Cloud Console OAuth client JSON at ./secret.json, next to the binary, or at ~/.config/rslive/secret.json,\n\
                 pass --secret <PATH>, or run with --innertube for zero-config read-only mode."
            );
        };
        Self::from_secret_path(&secret_path, token_arg).await
    }

    pub fn is_oauth(&self) -> bool {
        matches!(self.mode, AuthMode::OAuth { .. })
    }

    async fn from_secret_path(
        secret_path: &Path,
        token_arg: Option<&Path>,
    ) -> Result<Self> {
        let raw = tokio::fs::read_to_string(secret_path).await.with_context(|| {
            format!("Failed to read credentials file at {}", secret_path.display())
        })?;

        let parsed: GoogleSecretFile = serde_json::from_str(&raw).with_context(|| {
            format!(
                "Invalid JSON in {}. Expected Google Cloud Console Desktop OAuth secret.json or {{\"api_key\": \"...\"}}",
                secret_path.display()
            )
        })?;

        let http = reqwest::Client::builder()
            .user_agent(concat!(env!("CARGO_PKG_NAME"), "/", env!("CARGO_PKG_VERSION")))
            .build()?;

        if let Some(api_key) = parsed.api_key.or(parsed.key) {
            let trimmed = api_key.trim().to_string();
            if trimmed.is_empty() {
                bail!("api_key in {} is empty", secret_path.display());
            }
            return Ok(Self {
                http,
                mode: AuthMode::ApiKey(trimmed),
            });
        }

        let client = if let Some(installed) = parsed.installed {
            installed
        } else if let Some(web) = parsed.web {
            web
        } else if let Some(client_id) = parsed.client_id {
            OAuthClientConfig {
                client_id,
                client_secret: parsed.client_secret.unwrap_or_default(),
                auth_uri: parsed.auth_uri.unwrap_or_else(default_auth_uri),
                token_uri: parsed.token_uri.unwrap_or_else(default_token_uri),
            }
        } else {
            bail!(
                "{} does not contain an \"installed\" OAuth client or \"api_key\".",
                secret_path.display()
            );
        };

        let token_path = resolve_token_path(token_arg, secret_path);
        let initial_token = load_stored_token(&token_path).await;

        let manager = Self {
            http,
            mode: AuthMode::OAuth {
                client,
                token_path,
                state: Arc::new(Mutex::new(initial_token)),
            },
        };

        // Ensure we have a valid credential before starting the alternate screen TUI.
        manager.credential().await?;
        Ok(manager)
    }

    pub async fn credential(&self) -> Result<AuthCredential> {
        self.get_credential(false).await
    }

    pub async fn refresh_credential(&self) -> Result<AuthCredential> {
        self.get_credential(true).await
    }

    async fn get_credential(&self, force_refresh: bool) -> Result<AuthCredential> {
        match &self.mode {
            AuthMode::ApiKey(key) => Ok(AuthCredential::ApiKey(key.clone())),
            AuthMode::OAuth {
                client,
                token_path,
                state,
            } => {
                let mut guard = state.lock().await;
                let has_required_scope = guard
                    .as_ref()
                    .and_then(|t| t.scope.as_deref())
                    .is_some_and(|s| s == YOUTUBE_CHAT_SCOPE);

                if has_required_scope {
                    if !force_refresh
                        && let Some(tok) = guard.as_ref()
                        && tok.expires_at > Utc::now() + Duration::seconds(60)
                    {
                        return Ok(AuthCredential::Bearer(tok.access_token.clone()));
                    }

                    if let Some(refresh_token) =
                        guard.as_ref().and_then(|t| t.refresh_token.clone())
                        && let Ok(refreshed) =
                            refresh_access_token(&self.http, client, &refresh_token).await
                    {
                        save_stored_token(token_path, &refreshed).await?;
                        let access = refreshed.access_token.clone();
                        *guard = Some(refreshed);
                        return Ok(AuthCredential::Bearer(access));
                    }
                }

                let fresh = run_interactive_oauth(&self.http, client).await?;
                save_stored_token(token_path, &fresh).await?;
                let access = fresh.access_token.clone();
                *guard = Some(fresh);
                Ok(AuthCredential::Bearer(access))
            }
        }
    }
}

fn find_secret_path(explicit: Option<&Path>) -> Result<Option<PathBuf>> {
    let exe = crate::config::exe_dir();
    let dirs = crate::config::candidate_config_dirs();
    find_secret_path_with(explicit, Path::new("."), exe.as_deref(), &dirs)
}

fn find_secret_path_with(
    explicit: Option<&Path>,
    cwd: &Path,
    exe_dir: Option<&Path>,
    config_dirs: &[PathBuf],
) -> Result<Option<PathBuf>> {
    if let Some(path) = explicit {
        if path.exists() {
            return Ok(Some(path.to_path_buf()));
        }
        bail!("Credentials file not found at {}", path.display());
    }

    let local = cwd.join("secret.json");
    if local.exists() {
        return Ok(Some(local));
    }

    if let Some(dir) = exe_dir {
        let exe_secret = dir.join("secret.json");
        if exe_secret.exists() {
            return Ok(Some(exe_secret));
        }
    }

    for dir in config_dirs {
        let global = dir.join("secret.json");
        if global.exists() {
            return Ok(Some(global));
        }
    }

    Ok(None)
}

fn resolve_token_path(explicit: Option<&Path>, secret_path: &Path) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    if let Some(parent) = secret_path.parent()
        && !parent.as_os_str().is_empty()
    {
        return parent.join(".token.json");
    }
    PathBuf::from(".token.json")
}

async fn load_stored_token(path: &Path) -> Option<StoredToken> {
    let raw = tokio::fs::read_to_string(path).await.ok()?;
    serde_json::from_str(&raw).ok()
}

async fn save_stored_token(path: &Path, token: &StoredToken) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await?;
    }
    let body = serde_json::to_string_pretty(token)?;
    tokio::fs::write(path, body).await?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o600);
        let _ = std::fs::set_permissions(path, perms);
    }

    Ok(())
}

async fn refresh_access_token(
    http: &reqwest::Client,
    client: &OAuthClientConfig,
    refresh_token: &str,
) -> Result<StoredToken> {
    let mut params = HashMap::new();
    params.insert("client_id", client.client_id.as_str());
    if !client.client_secret.is_empty() {
        params.insert("client_secret", client.client_secret.as_str());
    }
    params.insert("refresh_token", refresh_token);
    params.insert("grant_type", "refresh_token");

    let resp = http.post(&client.token_uri).form(&params).send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        bail!("Token refresh failed ({status}): {text}");
    }

    let payload: TokenEndpointResponse = resp.json().await?;
    Ok(StoredToken {
        access_token: payload.access_token,
        refresh_token: payload
            .refresh_token
            .or_else(|| Some(refresh_token.to_string())),
        expires_at: Utc::now() + Duration::seconds(payload.expires_in.max(60)),
        scope: Some(YOUTUBE_CHAT_SCOPE.to_string()),
    })
}

async fn run_interactive_oauth(
    http: &reqwest::Client,
    client: &OAuthClientConfig,
) -> Result<StoredToken> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("Failed to bind local OAuth callback listener on 127.0.0.1")?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}");

    let verifier = random_urlsafe(48);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_urlsafe(24);

    let mut auth_url = Url::parse(&client.auth_uri).context("Invalid auth_uri in secret.json")?;
    auth_url
        .query_pairs_mut()
        .append_pair("client_id", &client.client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", YOUTUBE_CHAT_SCOPE)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &state);

    println!("\nGoogle OAuth login required (first run or expired token).");
    println!("Opening browser for authorization...\n");
    println!("If your browser does not open, visit:\n{}\n", auth_url);
    open_browser(auth_url.as_str());

    let code = wait_for_callback(&listener, &state).await?;
    exchange_auth_code(http, client, &code, &verifier, &redirect_uri).await
}

async fn wait_for_callback(listener: &TcpListener, expected_state: &str) -> Result<String> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut reader = BufReader::new(&mut stream);
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).await? == 0 {
            continue;
        }

        // Drain headers cleanly.
        let mut header_line = String::new();
        loop {
            header_line.clear();
            let n = reader.read_line(&mut header_line).await?;
            if n == 0 || header_line == "\r\n" || header_line == "\n" {
                break;
            }
        }

        let target = request_line.split_whitespace().nth(1).unwrap_or("/");
        if target.starts_with("/favicon.ico") {
            let _ = stream
                .write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n")
                .await;
            continue;
        }

        let full_url = format!("http://127.0.0.1{target}");
        let parsed = Url::parse(&full_url)?;
        let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();

        if let Some(err) = params.get("error") {
            let body = format!(
                "<html><body style='background:#0f0f0f;color:#f1f1f1;font-family:sans-serif;padding:40px'>\
                 <h2>Authorization failed</h2><p>Google returned: {err}</p></body></html>"
            );
            let resp = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes()).await;
            bail!("Google OAuth returned error: {err}");
        }

        let Some(code) = params.get("code").cloned() else {
            let _ = stream
                .write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nMissing code")
                .await;
            continue;
        };

        if params.get("state").map(String::as_str) != Some(expected_state) {
            let _ = stream
                .write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nState mismatch")
                .await;
            bail!("OAuth state mismatch");
        }

        let html = "<!doctype html><html><body style='background:#0f0f0f;color:#e9e9e9;font-family:system-ui,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'>\
            <div style='text-align:center;border:1px solid #2c2c2c;padding:28px 36px;border-radius:10px;background:#181818'>\
            <h2 style='margin:0 0 8px 0;color:#7bd88f'>Authenticated</h2>\
            <p style='margin:0;color:#9a9a9a'>You can close this tab and return to rslive.</p>\
            </div></body></html>";
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(resp.as_bytes()).await;
        return Ok(code);
    }
}

async fn exchange_auth_code(
    http: &reqwest::Client,
    client: &OAuthClientConfig,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<StoredToken> {
    let mut params = HashMap::new();
    params.insert("code", code);
    params.insert("client_id", client.client_id.as_str());
    if !client.client_secret.is_empty() {
        params.insert("client_secret", client.client_secret.as_str());
    }
    params.insert("redirect_uri", redirect_uri);
    params.insert("grant_type", "authorization_code");
    params.insert("code_verifier", verifier);

    let resp = http.post(&client.token_uri).form(&params).send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        bail!("OAuth token exchange failed ({status}): {text}");
    }

    let payload: TokenEndpointResponse = resp.json().await?;
    Ok(StoredToken {
        access_token: payload.access_token,
        refresh_token: payload.refresh_token,
        expires_at: Utc::now() + Duration::seconds(payload.expires_in.max(60)),
        scope: Some(YOUTUBE_CHAT_SCOPE.to_string()),
    })
}

fn random_urlsafe(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    rand::rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

fn open_browser(url: &str) {
    #[cfg(target_os = "linux")]
    let cmd = ("xdg-open", vec![url]);
    #[cfg(target_os = "macos")]
    let cmd = ("open", vec![url]);
    #[cfg(target_os = "windows")]
    let cmd = ("cmd", vec!["/C", "start", "", url]);

    let _ = std::process::Command::new(cmd.0)
        .args(cmd.1)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_secret_in_cwd_exe_dir_or_rslive_and_places_token_alongside() {
        let root = std::env::temp_dir().join(format!("yt_chat_tui_auth_{}", std::process::id()));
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

        assert_eq!(find_secret_path_with(None, &cwd, Some(&exe), &dirs).unwrap(), None);

        // Falls back to ~/.config/rslive/secret.json and stores .token.json there.
        std::fs::write(rslive.join("secret.json"), "{}").unwrap();
        let found = find_secret_path_with(None, &cwd, Some(&exe), &dirs).unwrap().unwrap();
        assert_eq!(found, rslive.join("secret.json"));
        assert_eq!(resolve_token_path(None, &found), rslive.join(".token.json"));

        // Prefers binary directory secret.json and stores .token.json in binary directory.
        std::fs::write(exe.join("secret.json"), "{}").unwrap();
        let found = find_secret_path_with(None, &cwd, Some(&exe), &dirs).unwrap().unwrap();
        assert_eq!(found, exe.join("secret.json"));
        assert_eq!(resolve_token_path(None, &found), exe.join(".token.json"));

        // Prefers CWD secret.json and stores .token.json in CWD.
        std::fs::write(cwd.join("secret.json"), "{}").unwrap();
        let found = find_secret_path_with(None, &cwd, Some(&exe), &dirs).unwrap().unwrap();
        assert_eq!(found, cwd.join("secret.json"));
        assert_eq!(resolve_token_path(None, &found), cwd.join(".token.json"));

        let _ = std::fs::remove_dir_all(&root);
    }
}
