//! Read-only validation of the local CC Switch → Codex direct configuration.
//!
//! Only supplied roots, paths named by the device settings, and the explicit
//! `CODEX_HOME` / `CODEX_SQLITE_HOME` path variables are read. Other process
//! environment, keyrings, network access, and unrelated application data are
//! never consulted. Identity claims are metadata, not authentication.

use crate::{Environment, Identity, Paths};
use anyhow::{anyhow, bail, ensure, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use toml::Table;
use url::{Host, Url};

const MAX_TEXT: u64 = 4 * 1024 * 1024;
const MAX_CLAIMS: usize = 256 * 1024;
const MAX_DISPLAY_NAME: usize = 128;
const MAX_DISPLAY_EMAIL: usize = 254;
const MAX_BOUND_ACCOUNT_ID: usize = 256;
const OFFICIAL_ENDPOINT: &str = "https://api.openai.com/v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRecord {
    pub provider: String,
    pub provider_id: String,
    pub provider_name: Option<String>,
    pub endpoint: String,
    pub endpoint_display: String,
    pub(crate) managed_account_id: Option<String>,
    pub(crate) api_revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MetaAuth {
    require_marker: bool,
    bound_account_id: Option<String>,
}

fn inspect_meta(meta_json: Option<&str>, official: bool) -> Result<MetaAuth> {
    let Some(raw) = meta_json.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(MetaAuth {
            require_marker: false,
            bound_account_id: None,
        });
    };
    let value: Value = serde_json::from_str(raw).map_err(|_| invalid("error.provider.invalid"))?;
    let meta = object(&value).ok_or_else(|| invalid("error.provider.invalid"))?;
    let declared = match meta.get("providerType") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        }
        Some(_) => {
            return Err(invalid(if official {
                "error.provider.authBinding"
            } else {
                "error.provider.managed"
            }));
        }
    };
    let binding = meta.get("authBinding").filter(|value| !value.is_null());
    if official {
        if let Some(kind) = declared {
            ensure!(kind == "codex_oauth", "error.provider.authBinding");
        }
        if let Some(binding_val) = binding {
            let obj = object(binding_val).ok_or_else(|| invalid("error.provider.authBinding"))?;
            let source = obj
                .get("source")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            ensure!(source == "managed_account", "error.provider.authBinding");
            let auth_provider = obj
                .get("authProvider")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            ensure!(auth_provider == "codex_oauth", "error.provider.authBinding");
            let account_id = match obj.get("accountId") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => {
                    let trimmed = text.trim();
                    ensure!(
                        !trimmed.is_empty()
                            && trimmed.chars().count() <= MAX_BOUND_ACCOUNT_ID
                            && !trimmed.chars().any(char::is_control),
                        "error.provider.authBinding"
                    );
                    Some(trimmed.to_owned())
                }
                Some(_) => return Err(invalid("error.provider.authBinding")),
            };
            if declared.is_none() {
                ensure!(account_id.is_some(), "error.provider.authBinding");
            }
            return Ok(MetaAuth {
                require_marker: true,
                bound_account_id: account_id,
            });
        }
        return Ok(MetaAuth {
            require_marker: declared == Some("codex_oauth"),
            bound_account_id: None,
        });
    }
    ensure!(declared.is_none(), "error.provider.managed");
    ensure!(binding.is_none(), "error.provider.managed");
    if let Some(format) = meta.get("apiFormat") {
        ensure!(
            format.is_null() || format.as_str() == Some("openai_responses"),
            "error.provider.managed"
        );
    }
    Ok(MetaAuth {
        require_marker: false,
        bound_account_id: None,
    })
}

fn invalid(code: &'static str) -> anyhow::Error {
    anyhow!(code)
}

fn object(value: &Value) -> Option<&Map<String, Value>> {
    value.as_object()
}

fn read_text(path: &Path, error: &'static str) -> Result<String> {
    let meta = fs::symlink_metadata(path).map_err(|_| invalid(error))?;
    ensure!(
        meta.is_file() && !crate::redirected(&meta),
        "path_redirected"
    );
    let file = fs::File::open(path).map_err(|_| invalid(error))?;
    let mut bytes = Vec::new();
    file.take(MAX_TEXT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid(error))?;
    if bytes.len() as u64 > MAX_TEXT {
        return Err(invalid(error));
    }
    let text = String::from_utf8(bytes).map_err(|_| invalid(error))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

fn read_json(path: &Path, error: &'static str) -> Result<Value> {
    serde_json::from_str(&read_text(path, error)?).map_err(|_| invalid(error))
}

fn existing_dir(path: &Path, error: &'static str) -> Result<PathBuf> {
    let meta = fs::symlink_metadata(path).map_err(|_| invalid(error))?;
    ensure!(!crate::redirected(&meta), "path_redirected");
    if !meta.is_dir() {
        return Err(invalid(error));
    }
    fs::canonicalize(path).map_err(|_| invalid(error))
}

fn configured_dir(value: Option<&Value>, home: &Path) -> Result<Option<PathBuf>> {
    let Some(value) = value else { return Ok(None) };
    if value.is_null() {
        return Ok(None);
    }
    let raw = value
        .as_str()
        .ok_or_else(|| invalid("error.directory.invalid"))?
        .trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return Err(invalid("error.directory.invalid"));
    }
    let expanded = if raw == "~" {
        home.to_path_buf()
    } else if raw.starts_with("~/") || raw.starts_with("~\\") {
        home.join(&raw[2..])
    } else {
        PathBuf::from(raw)
    };
    if !expanded.is_absolute() {
        return Err(invalid("error.directory.invalid"));
    }
    existing_dir(&expanded, "error.directory.invalid").map(Some)
}

fn local_v4(ip: &std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 0
        || a == 10
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || ip.is_multicast()
        || ip.is_broadcast()
}

fn local_host(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost"
                || name.ends_with(".localhost")
                || name.ends_with(".local")
                || name.ends_with(".internal")
                || name.ends_with(".home.arpa")
                || !name.contains('.')
                || name.parse::<std::net::IpAddr>().is_ok()
        }
        Host::Ipv4(ip) => local_v4(ip),
        Host::Ipv6(ip) => {
            let first = ip.segments()[0];
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || ip.to_ipv4_mapped().is_some_and(|v4| local_v4(&v4))
        }
    }
}

fn normalize_endpoint(raw: &str) -> Result<String> {
    let raw = raw.trim();
    ensure!(
        !raw.is_empty() && !raw.chars().any(char::is_control),
        "error.endpoint.invalid"
    );
    let url = Url::parse(raw).map_err(|_| invalid("error.endpoint.invalid"))?;
    ensure!(
        matches!(url.scheme(), "http" | "https"),
        "error.endpoint.invalid"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "error.endpoint.credentials"
    );
    ensure!(url.fragment().is_none(), "error.endpoint.fragment");
    ensure!(url.query().is_none(), "error.endpoint.invalid");
    let host = url
        .host()
        .ok_or_else(|| invalid("error.endpoint.invalid"))?;
    ensure!(!local_host(&host), "error.endpoint.local");
    ensure!(url.port() != Some(15721), "error.endpoint.local");
    Ok(url.to_string())
}

/// Returns the live custom route endpoint and whether it carries an explicit
/// API key. Rows saved by CC Switch keep the key in `auth`; the live table has
/// it injected as a bearer token.
fn inspect_custom_table(table: &Table) -> Result<(String, bool)> {
    let raw = table
        .get("base_url")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .ok_or_else(|| invalid("error.provider.missingEndpoint"))?;
    let endpoint = normalize_endpoint(raw)?;
    if let Some(wire) = table.get("wire_api") {
        ensure!(wire.as_str() == Some("responses"), "error.provider.wireApi");
    }
    for key in [
        "env_key",
        "env_key_instructions",
        "http_headers",
        "env_http_headers",
        "auth",
        "aws",
        "query_params",
    ] {
        if let Some(value) = table.get(key) {
            let empty = match value {
                toml::Value::String(text) => text.trim().is_empty(),
                toml::Value::Table(table) => table.is_empty(),
                _ => false,
            };
            ensure!(empty, "error.provider.managed");
        }
    }
    if let Some(required) = table.get("requires_openai_auth") {
        ensure!(required.as_bool().is_some(), "error.provider.invalid");
    }
    let has_key = match table.get("experimental_bearer_token") {
        None => false,
        Some(value) => {
            let token = value
                .as_str()
                .ok_or_else(|| invalid("error.provider.invalid"))?
                .trim();
            ensure!(token != "PROXY_MANAGED", "error.provider.managed");
            !token.is_empty()
        }
    };
    Ok((endpoint, has_key))
}

fn validate_direct_config(config: &Table, official: bool) -> Result<String> {
    if let Some(profile) = config.get("profile") {
        ensure!(
            matches!(profile, toml::Value::String(text) if text.trim().is_empty()),
            "error.config.profile"
        );
    }
    if let Some(store) = config.get("cli_auth_credentials_store") {
        ensure!(store.as_str() == Some("file"), "error.auth.untrustedStore");
    }
    for key in ["openai_base_url", "chatgpt_base_url", "base_url"] {
        if let Some(value) = config.get(key) {
            let harmless = value.as_str().is_some_and(|text| text.trim().is_empty());
            ensure!(harmless, "error.config.redirect");
        }
    }
    let selected = match config.get("model_provider") {
        None => "openai",
        Some(value) => value
            .as_str()
            .ok_or_else(|| invalid("error.config.invalid"))?
            .trim(),
    };
    if official {
        ensure!(selected == "openai", "error.provider.kindMismatch");
        if let Some(providers) = config
            .get("model_providers")
            .and_then(|value| value.as_table())
        {
            ensure!(!providers.contains_key("openai"), "error.config.redirect");
        }
        if let Some(token) = config.get("experimental_bearer_token") {
            ensure!(
                token.as_str().is_some_and(|text| text.trim().is_empty()),
                "error.config.redirect"
            );
        }
        return Ok(OFFICIAL_ENDPOINT.to_owned());
    }
    ensure!(selected == "custom", "error.provider.kindMismatch");
    if let Some(token) = config.get("experimental_bearer_token") {
        ensure!(
            token.as_str().is_some_and(|text| text.trim().is_empty()),
            "error.config.redirect"
        );
    }
    let table = config
        .get("model_providers")
        .and_then(|value| value.as_table())
        .and_then(|providers| providers.get("custom"))
        .and_then(|value| value.as_table())
        .ok_or_else(|| invalid("error.provider.missingEndpoint"))?;
    let (endpoint, has_key) = inspect_custom_table(table)?;
    ensure!(has_key, "error.provider.apiKeyMissing");
    Ok(endpoint)
}

/// Endpoint represented by the provider row's saved config template. Older
/// rows can use a user-chosen provider id or the top-level legacy reroute keys.
fn stored_endpoint(config: &Table) -> Result<String> {
    let selected = match config.get("model_provider") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .ok_or_else(|| invalid("error.provider.invalid"))?
                .trim(),
        ),
    };
    if let Some(id) = selected.filter(|id| !id.is_empty() && *id != "openai") {
        if let Some(raw) = config
            .get("model_providers")
            .and_then(|value| value.as_table())
            .and_then(|providers| providers.get(id))
            .and_then(|value| value.as_table())
            .and_then(|table| table.get("base_url"))
            .and_then(|value| value.as_str())
        {
            return normalize_endpoint(raw);
        }
    }
    let legacy = config
        .get("openai_base_url")
        .or_else(|| config.get("base_url"))
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .ok_or_else(|| invalid("error.provider.missingEndpoint"))?;
    normalize_endpoint(legacy)
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get::<_, i64>(0),
    )
    .map(|count| count != 0)
    .map_err(|_| invalid("error.cc.databaseUnreadable"))
}

fn table_columns(db: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = db
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|_| invalid("error.cc.databaseUnreadable"))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|_| invalid("error.cc.databaseUnreadable"))?;
    let mut columns = Vec::new();
    for row in rows {
        columns.push(row.map_err(|_| invalid("error.cc.databaseUnreadable"))?);
    }
    Ok(columns)
}

fn open_database(path: &Path) -> Result<Connection> {
    let meta = fs::metadata(path).map_err(|_| invalid("error.cc.databaseUnreadable"))?;
    ensure!(meta.is_file(), "error.cc.databaseUnreadable");
    #[cfg(windows)]
    let open_path = {
        let text = path.to_string_lossy();
        text.strip_prefix(r"\\?\")
            .map(PathBuf::from)
            .unwrap_or_else(|| path.to_path_buf())
    };
    #[cfg(not(windows))]
    let open_path = path.to_path_buf();
    let db = Connection::open_with_flags(
        &open_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| invalid("error.cc.databaseUnreadable"))?;
    db.busy_timeout(Duration::from_millis(250))
        .map_err(|_| invalid("error.cc.databaseUnreadable"))?;
    db.query_row("SELECT count(*) FROM sqlite_master", [], |row| {
        row.get::<_, i64>(0)
    })
    .map_err(|_| invalid("error.cc.databaseUnreadable"))?;
    Ok(db)
}

fn validate_db_routing(db: &Connection) -> Result<bool> {
    if !has_table(db, "proxy_config")? {
        return Ok(false);
    }
    let mut stmt = db
        .prepare("SELECT enabled FROM proxy_config WHERE app_type='codex'")
        .map_err(|_| invalid("error.routing.configUnreadable"))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, Option<i64>>(0))
        .map_err(|_| invalid("error.routing.configUnreadable"))?;
    let mut explicit = true;
    let mut seen = false;
    for row in rows {
        let enabled = row.map_err(|_| invalid("error.routing.configUnreadable"))?;
        ensure!(enabled.unwrap_or(0) == 0, "error.routing.takeover");
        seen = true;
        explicit &= enabled == Some(0);
    }
    Ok(seen && explicit)
}

fn validate_codex_state(state: &Value) -> Result<()> {
    let state = object(state).ok_or_else(|| invalid("error.routing.stateInvalid"))?;
    let mode = match state.get("mode") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text == "direct" => Some("direct"),
        Some(Value::String(text)) if text == "proxy" => bail!("error.routing.takeover"),
        Some(_) => return Err(invalid("error.routing.stateInvalid")),
    };
    match state.get("attached") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(true)) => bail!("error.routing.takeover"),
        Some(Value::Bool(false)) => {}
        Some(_) => return Err(invalid("error.routing.stateInvalid")),
    }
    if state.get("pending").is_some_and(|value| !value.is_null()) {
        bail!("error.routing.pending");
    }
    if mode.is_none()
        && state
            .get("proxy_route")
            .is_some_and(|value| !value.is_null())
    {
        bail!("error.routing.unknownState");
    }
    if let Some(stack) = state.get("stack").filter(|value| !value.is_null()) {
        let stack = object(stack).ok_or_else(|| invalid("error.routing.stateInvalid"))?;
        let enabled = match stack.get("enabled") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(enabled)) => *enabled,
            Some(_) => return Err(invalid("error.routing.stateInvalid")),
        };
        if mode.is_none() {
            ensure!(
                !enabled
                    && stack.get("members").is_none_or(|value| {
                        value.is_null() || value.as_array().is_some_and(|items| items.is_empty())
                    })
                    && stack.get("keys").is_none_or(|value| {
                        value.is_null() || value.as_object().is_some_and(|keys| keys.is_empty())
                    }),
                "error.routing.unknownState"
            );
        }
        if mode.is_none() && state.get("contract").is_some_and(|value| !value.is_null()) {
            bail!("error.routing.unknownState");
        }
    }
    for (key, value) in state {
        if ![
            "mode",
            "attached",
            "proxy_route",
            "contract",
            "written",
            "pending",
            "stack",
        ]
        .contains(&key.as_str())
            && !value.is_null()
        {
            bail!("error.routing.unknownState");
        }
    }
    Ok(())
}

fn validate_live_state(device: &Path) -> Result<bool> {
    let mut explicit_direct = false;
    let path = device.join("live-state.json");
    if path
        .try_exists()
        .map_err(|_| invalid("error.routing.stateInvalid"))?
    {
        let value = read_json(&path, "error.routing.stateInvalid")?;
        let state = object(&value).ok_or_else(|| invalid("error.routing.stateInvalid"))?;
        if let Some(version) = state.get("version") {
            ensure!(version.as_u64() == Some(1), "error.routing.stateVersion");
        }
        if let Some(apps) = state.get("apps") {
            let apps = object(apps).ok_or_else(|| invalid("error.routing.stateInvalid"))?;
            if let Some(codex) = apps.get("codex") {
                validate_codex_state(codex)?;
                explicit_direct = codex.get("mode").and_then(Value::as_str) == Some("direct");
            }
        }
    }
    let entries = fs::read_dir(device).map_err(|_| invalid("error.routing.configUnreadable"))?;
    for entry in entries {
        let name = entry
            .map_err(|_| invalid("error.routing.configUnreadable"))?
            .file_name();
        ensure!(
            !name
                .to_string_lossy()
                .starts_with("live-state.json.corrupt-"),
            "error.routing.stateRecovery"
        );
    }
    Ok(explicit_direct)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_once(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_variants(input: &str) -> Vec<String> {
    let mut out = vec![input.to_owned()];
    let first = percent_decode_once(input);
    if first != input {
        let second = percent_decode_once(&first);
        out.push(first);
        if second != *out.last().unwrap() {
            out.push(second);
        }
    }
    out
}

fn compact_ascii(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_'))
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn is_uuid_like(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(index, byte)| {
            if [8, 13, 18, 23].contains(&index) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn contains_known_secret(text: &str, secrets: &[&str]) -> bool {
    let variants = decode_variants(text);
    for secret in secrets {
        let secret = secret.trim();
        if secret.is_empty() {
            continue;
        }
        let secret_variants = decode_variants(secret);
        let secret_compact = (secret.len() >= 12).then(|| compact_ascii(secret));
        for v in &variants {
            let v_lower = v.to_ascii_lowercase();
            for sv in &secret_variants {
                if !sv.is_empty() && v_lower.contains(&sv.to_ascii_lowercase()) {
                    return true;
                }
            }
            if let Some(sc) = &secret_compact {
                if sc.len() >= 10 && compact_ascii(v).contains(sc.as_str()) {
                    return true;
                }
            }
        }
    }
    false
}

fn looks_like_secret_token(raw: &str) -> bool {
    let tok = raw.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '<' | '>'));
    if tok.len() < 10 {
        return false;
    }
    let lower = tok.to_ascii_lowercase();
    if [
        "sk-",
        "sk_",
        "pk-",
        "pk_",
        "rk-",
        "rk_",
        "ak-",
        "ak_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxr-",
        "aiza",
        "akia",
        "asia",
        "tok_",
        "key_",
        "pat_",
        "sec_",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
    {
        return true;
    }
    // JWT-shaped three-segment token starting with eyJ.
    if tok.starts_with("eyJ") {
        let mut parts = tok.split('.');
        if let (Some(a), Some(b), Some(c), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            if a.len() >= 8 && b.len() >= 8 && !c.is_empty() {
                return true;
            }
        }
    }
    if tok.len() >= 24 && tok.bytes().all(|b| b.is_ascii_hexdigit()) {
        return true;
    }
    if is_uuid_like(tok) {
        return false;
    }
    if tok.len() >= 20
        && !tok.chars().any(char::is_whitespace)
        && tok.bytes().any(|b| b.is_ascii_alphabetic())
        && tok.bytes().any(|b| b.is_ascii_digit())
    {
        if !tok.contains('-') {
            return true;
        }
        let has_upper = tok.bytes().any(|b| b.is_ascii_uppercase());
        let has_lower = tok.bytes().any(|b| b.is_ascii_lowercase());
        let digit_segments = tok
            .split('-')
            .filter(|part| part.bytes().any(|b| b.is_ascii_digit()))
            .count();
        if (has_upper && has_lower) || digit_segments >= 2 {
            return true;
        }
    }
    false
}

fn contains_secret_pattern(text: &str) -> bool {
    for variant in decode_variants(text) {
        let lower = variant.to_ascii_lowercase();
        if lower.contains("://") && variant.contains('@') {
            return true;
        }
        if [
            "api_key=",
            "apikey=",
            "key=",
            "token=",
            "secret=",
            "auth=",
            "pass=",
            "password=",
            "bearer=",
            "sig=",
            "bearer ",
            "api_key:",
            "apikey:",
            "token:",
            "secret:",
            "password:",
            "auth:",
            "key:",
        ]
        .iter()
        .any(|needle| lower.contains(needle))
        {
            return true;
        }
        if let Some(idx) = lower.find("code:") {
            let rest = variant[idx + 5..].trim_start();
            let first = rest.split_whitespace().next().unwrap_or("");
            if first.len() >= 10 {
                return true;
            }
        }
        if variant
            .split(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        ',' | ';' | '|' | '(' | ')' | '[' | ']' | '{' | '}' | ':' | '=' | '&' | '/'
                    )
            })
            .any(looks_like_secret_token)
        {
            return true;
        }
    }
    false
}

fn sanitize_provider_name(raw: Option<&str>, secrets: &[&str]) -> Option<String> {
    let raw = raw?;
    let mut cleaned = String::new();
    let mut last_space = false;
    for ch in raw.chars() {
        if hidden_display_char(ch) {
            continue;
        }
        if ch.is_whitespace() {
            if !cleaned.is_empty() && !last_space {
                cleaned.push(' ');
                last_space = true;
            }
        } else {
            cleaned.push(ch);
            last_space = false;
        }
    }
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        return None;
    }
    if contains_known_secret(cleaned, secrets) || contains_secret_pattern(cleaned) {
        return None;
    }
    let mut out = String::new();
    let mut count = 0usize;
    let mut clipped = false;
    for ch in cleaned.chars() {
        if count < MAX_DISPLAY_NAME {
            out.push(ch);
            count += 1;
        } else {
            clipped = true;
            break;
        }
    }
    if clipped {
        out.push('…');
    }
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_owned())
}

fn is_sensitive_segment(seg: &str, prev_lower: Option<&str>, secrets: &[&str]) -> bool {
    let trimmed = seg.trim();
    if trimmed.is_empty() {
        return false;
    }
    if contains_known_secret(trimmed, secrets) || contains_secret_pattern(trimmed) {
        return true;
    }
    if prev_lower.is_some_and(|p| {
        matches!(
            p,
            "key"
                | "keys"
                | "api-key"
                | "apikey"
                | "api_key"
                | "token"
                | "tokens"
                | "secret"
                | "secrets"
                | "auth"
                | "bearer"
                | "password"
                | "credential"
                | "credentials"
                | "access-key"
                | "access_key"
        )
    }) && trimmed.len() >= 6
    {
        return true;
    }
    false
}

/// Safe API base URL for UI display: keeps scheme, host, non-default port and
/// meaningful path segments (including internal consecutive slashes), strips
/// credentials/query/fragment, and redacts known credentials or secret-shaped
/// path segments. Never alters verification or trust hashing.
pub(crate) fn safe_endpoint_url(raw: &str, secrets: &[&str]) -> String {
    let Ok(mut url) = Url::parse(raw.trim()) else {
        return String::new();
    };
    if !matches!(url.scheme(), "http" | "https") {
        return String::new();
    }
    let Some(host) = url.host_str().map(str::to_owned) else {
        return String::new();
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    // Keep the raw address exclusively for route verification. A hidden authority
    // cannot be represented by a partial, potentially misleading host.
    if contains_known_secret(&format!("{host}{port}"), secrets)
        || host.split('.').any(contains_secret_pattern)
    {
        return "•••".to_owned();
    }
    let path = url.path().trim_end_matches('/');
    if path.is_empty() {
        return format!("{}://{host}{port}", url.scheme());
    }
    let inner = path.strip_prefix('/').unwrap_or(path);
    let mut prev_lower: Option<String> = None;
    let mut safe_segments = Vec::new();
    for seg in inner.split('/') {
        if seg.is_empty() {
            safe_segments.push("");
            prev_lower = None;
            continue;
        }
        let lower = percent_decode_once(seg).to_ascii_lowercase();
        if is_sensitive_segment(seg, prev_lower.as_deref(), secrets) {
            safe_segments.push("•••");
        } else {
            safe_segments.push(seg);
        }
        prev_lower = Some(lower);
    }
    let path = safe_segments.join("/");
    if contains_known_secret(&path, secrets) {
        return format!("{}://{host}{port}/•••", url.scheme());
    }
    format!("{}://{host}{port}/{path}", url.scheme())
}

fn bearer_token_in(config: &Table) -> Option<&str> {
    let id = config.get("model_provider")?.as_str()?.trim();
    config
        .get("model_providers")?
        .get(id)?
        .get("experimental_bearer_token")?
        .as_str()
}

fn api_credential<'a>(auth: Option<&'a Map<String, Value>>, config: &'a Table) -> Option<&'a str> {
    [
        auth.and_then(|a| a.get("OPENAI_API_KEY"))
            .and_then(Value::as_str),
        bearer_token_in(config),
        config
            .get("experimental_bearer_token")
            .and_then(toml::Value::as_str),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .find(|s| !s.is_empty())
}

// Bind approval to the effective credential and transport, never to a display
// name or a ChatGPT login. No credential or standalone revision goes to the UI.
fn direct_revision(config: &Table, credential: &str) -> String {
    use sha2::{Digest, Sha256};
    let id = config
        .get("model_provider")
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .trim();
    let route = config
        .get("model_providers")
        .and_then(|v| v.get(id))
        .and_then(toml::Value::as_table)
        .unwrap_or(config);
    let mut h = Sha256::new();
    for part in [
        "Suisei/direct/v1",
        id,
        credential,
        &route
            .get("wire_api")
            .map(ToString::to_string)
            .unwrap_or_default(),
        &route
            .get("requires_openai_auth")
            .map(ToString::to_string)
            .unwrap_or_default(),
    ] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part.as_bytes());
    }
    URL_SAFE_NO_PAD.encode(h.finalize())
}

fn collect_provider_secrets<'a>(
    stored_auth: Option<&'a Map<String, Value>>,
    stored_config: &'a Table,
    live_config: Option<&'a Table>,
) -> Vec<&'a str> {
    let mut secrets = Vec::new();
    let mut push = |candidate: Option<&'a str>| {
        if let Some(trimmed) = candidate.map(str::trim).filter(|s| !s.is_empty()) {
            if !secrets.contains(&trimmed) {
                secrets.push(trimmed);
            }
        }
    };
    if let Some(auth) = stored_auth {
        push(auth.get("OPENAI_API_KEY").and_then(Value::as_str));
    }
    push(bearer_token_in(stored_config));
    push(
        stored_config
            .get("experimental_bearer_token")
            .and_then(toml::Value::as_str),
    );
    if let Some(live) = live_config {
        push(bearer_token_in(live));
        push(
            live.get("experimental_bearer_token")
                .and_then(toml::Value::as_str),
        );
    }
    secrets
}

struct ValidatedProvider {
    id: String,
    official: bool,
    name: Option<String>,
    stored_endpoint: Option<String>,
    endpoint_display: String,
    meta_auth: MetaAuth,
    api_revision: String,
}

fn validate_provider(
    db: &Connection,
    settings: &Map<String, Value>,
    live: &Table,
    routing_direct: bool,
) -> Result<ValidatedProvider> {
    ensure!(has_table(db, "providers")?, "error.cc.databaseUnreadable");
    let columns = table_columns(db, "providers")?;
    for needed in [
        "id",
        "app_type",
        "category",
        "is_current",
        "settings_config",
    ] {
        ensure!(
            columns.iter().any(|column| column.as_str() == needed),
            "error.cc.databaseUnreadable"
        );
    }
    let meta_expr = if columns.iter().any(|column| column.as_str() == "meta") {
        "meta"
    } else {
        "NULL"
    };
    let queue_expr = if columns
        .iter()
        .any(|column| column.as_str() == "in_failover_queue")
    {
        "in_failover_queue"
    } else {
        "0"
    };
    let name_expr = if columns.iter().any(|column| column.as_str() == "name") {
        "name"
    } else {
        "NULL"
    };
    let sql = format!(
        "SELECT id, category, settings_config, {meta_expr}, {queue_expr}, {name_expr} FROM providers WHERE app_type = 'codex' AND is_current = 1"
    );
    let mut stmt = db
        .prepare(&sql)
        .map_err(|_| invalid("error.cc.databaseUnreadable"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })
        .map_err(|_| invalid("error.cc.databaseUnreadable"))?;
    let mut current = None;
    for row in rows {
        let (id, category, stored_json, meta_json, queued, raw_name) =
            row.map_err(|_| invalid("error.cc.databaseUnreadable"))?;
        ensure!(current.is_none(), "error.provider.switching");
        current = Some((id, category, stored_json, meta_json, queued, raw_name));
    }
    let (id, category, stored_json, meta_json, queued, raw_name) =
        current.ok_or_else(|| invalid("error.provider.missingCurrent"))?;
    let queued = match queued {
        None | Some(0) => false,
        Some(1) => true,
        Some(_) => bail!("error.routing.failover"),
    };
    if let Some(pointer) = settings.get("currentProviderCodex") {
        if !pointer.is_null() {
            let pointer = pointer
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .ok_or_else(|| invalid("error.provider.switching"))?;
            ensure!(pointer == id.as_str(), "error.provider.switching");
        }
    }
    let category = category.as_deref().unwrap_or("").trim();
    let official = category == "official";
    ensure!(category != "aggregator", "error.routing.failover");
    ensure!(
        official || matches!(category, "" | "third_party" | "custom" | "cn_official"),
        "error.provider.categoryMismatch"
    );
    // Queue membership can survive a switch back to a direct, proxy-free relay.
    if queued || category.is_empty() {
        ensure!(!official && routing_direct, "error.routing.failover");
    }
    let stored: Value =
        serde_json::from_str(&stored_json).map_err(|_| invalid("error.provider.invalid"))?;
    let stored = object(&stored).ok_or_else(|| invalid("error.provider.invalid"))?;
    let stored_config_text = match stored.get("config") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return Err(invalid("error.provider.invalid")),
    };
    let stored_config: Table = stored_config_text
        .parse()
        .map_err(|_| invalid("error.provider.invalid"))?;
    let mut api_revision = String::new();
    let (stored_endpoint, provider_name, endpoint_display) = if official {
        (None, Some("OpenAI".to_owned()), String::new())
    } else {
        let empty = Map::new();
        let auth = match stored.get("auth") {
            None | Some(Value::Null) => &empty,
            Some(value) => object(value).ok_or_else(|| invalid("error.provider.invalid"))?,
        };
        for (key, value) in auth {
            if value.is_null() {
                continue;
            }
            ensure!(
                key == "OPENAI_API_KEY" && value.is_string(),
                "error.provider.managed"
            );
        }
        let expected = api_credential(Some(auth), &stored_config)
            .ok_or_else(|| invalid("error.provider.apiKeyMissing"))?;
        api_revision = direct_revision(&stored_config, expected);
        // validate_direct_config rejects missing tokens and identifies managed credentials.
        if let Some(actual) = bearer_token_in(live) {
            ensure!(actual.trim() == expected, "error.provider.switching");
        }
        let secrets = collect_provider_secrets(Some(auth), &stored_config, Some(live));
        let endpoint = stored_endpoint(&stored_config)?;
        let display = safe_endpoint_url(&endpoint, &secrets);
        let name = sanitize_provider_name(raw_name.as_deref(), &secrets);
        (Some(endpoint), name, display)
    };
    let meta_auth = inspect_meta(meta_json.as_deref(), official)?;
    Ok(ValidatedProvider {
        id,
        official,
        name: provider_name,
        stored_endpoint,
        endpoint_display,
        meta_auth,
        api_revision,
    })
}

/// Read-only list of Codex provider records from CC Switch for exact trust-ID
/// matching of saved targets. Malformed or unsafe rows are skipped silently.
pub fn provider_records(cc_dir: &Path) -> Vec<ProviderRecord> {
    provider_inventory(cc_dir).records
}

#[derive(Default)]
pub(crate) struct ProviderInventory {
    pub records: Vec<ProviderRecord>,
    pub stored_accounts: Vec<SeenProfile>,
    pub unavailable: Vec<(String, Option<String>)>,
    pub readable: bool,
}

// An inactive or unsupported row may be displayed. It must never become a verified live route.
pub(crate) fn provider_inventory(cc_dir: &Path) -> ProviderInventory {
    let Ok(cc) = existing_dir(cc_dir, "error.cc.missing") else {
        return ProviderInventory::default();
    };
    let cc_path = cc.join("cc-switch.db");
    let Ok(meta) = fs::symlink_metadata(&cc_path) else {
        return ProviderInventory::default();
    };
    if !meta.is_file() || crate::redirected(&meta) {
        return ProviderInventory::default();
    }
    let Ok(cc_file) = fs::canonicalize(&cc_path) else {
        return ProviderInventory::default();
    };
    if !cc_file.is_file() || cc_file.parent() != Some(cc.as_path()) {
        return ProviderInventory::default();
    }
    let Ok(db) = open_database(&cc_file) else {
        return ProviderInventory::default();
    };
    if !has_table(&db, "providers").unwrap_or(false) {
        return ProviderInventory::default();
    }
    let Ok(columns) = table_columns(&db, "providers") else {
        return ProviderInventory::default();
    };
    for needed in ["id", "app_type", "category", "settings_config"] {
        if !columns.iter().any(|column| column.as_str() == needed) {
            return ProviderInventory::default();
        }
    }
    let name_expr = if columns.iter().any(|column| column.as_str() == "name") {
        "name"
    } else {
        "NULL"
    };
    let binding_expr = if columns.iter().any(|column| column == "meta") {
        "meta"
    } else {
        "NULL"
    };
    let sql = format!(
        "SELECT id, category, settings_config, {name_expr}, {binding_expr} FROM providers WHERE app_type = 'codex'"
    );
    let Ok(mut stmt) = db.prepare(&sql) else {
        return ProviderInventory::default();
    };
    let Ok(rows) = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, String>(2).unwrap_or_default(),
            row.get::<_, Option<String>>(3)?,
            row.get::<_, String>(4).ok(),
        ))
    }) else {
        return ProviderInventory::default();
    };
    let mut inventory = ProviderInventory {
        readable: true,
        ..Default::default()
    };
    for row in rows {
        let Ok((provider_id, category, stored_json, raw_name, meta)) = row else {
            inventory.readable = false;
            continue;
        };
        if provider_id.trim().is_empty() {
            continue;
        }
        let category = category.as_deref().unwrap_or("").trim();
        if category == "official" {
            let binding = inspect_meta(meta.as_deref(), true).ok();
            if binding.as_ref().is_some_and(|auth| !auth.require_marker) {
                if let Some(profile) = stored_profile(&stored_json) {
                    inventory.stored_accounts.push(profile);
                }
            }
            inventory.records.push(ProviderRecord {
                provider: "openai".to_owned(),
                provider_id,
                provider_name: Some("OpenAI".to_owned()),
                endpoint: OFFICIAL_ENDPOINT.to_owned(),
                endpoint_display: String::new(),
                api_revision: String::new(),
                managed_account_id: binding.and_then(|m| m.bound_account_id),
            });
            continue;
        }
        let stored = serde_json::from_str::<Value>(&stored_json).ok();
        let config = stored
            .as_ref()
            .and_then(|v| v.get("config"))
            .and_then(Value::as_str)
            .and_then(|t| t.parse::<Table>().ok());
        let auth = stored.as_ref().and_then(|v| v.get("auth")).and_then(object);
        let empty = Table::new();
        let secrets = collect_provider_secrets(auth, config.as_ref().unwrap_or(&empty), None);
        let name = sanitize_provider_name(raw_name.as_deref(), &secrets);
        let endpoint = config.as_ref().and_then(|t| stored_endpoint(t).ok());
        let Some(endpoint) =
            endpoint.filter(|_| matches!(category, "" | "third_party" | "custom" | "cn_official"))
        else {
            inventory.unavailable.push((provider_id, name));
            continue;
        };
        let endpoint_display = safe_endpoint_url(&endpoint, &secrets);
        let config = config.as_ref().unwrap_or(&empty);
        let api_revision = api_credential(auth, config)
            .map(|key| direct_revision(config, key))
            .unwrap_or_default();
        inventory.records.push(ProviderRecord {
            api_revision,
            provider: "custom".to_owned(),
            provider_id,
            provider_name: name,
            endpoint,
            endpoint_display,
            managed_account_id: None,
        });
    }
    inventory
}

// A display field can accidentally contain the credential stored beside it.
fn safe_profile_text(text: &str, tokens: &Map<String, Value>) -> bool {
    !contains_secret_pattern(text)
        && [
            "access_token",
            "refresh_token",
            "id_token",
            "OPENAI_API_KEY",
        ]
        .iter()
        .filter_map(|key| tokens.get(*key)?.as_str())
        .map(str::trim)
        .all(|secret| secret.is_empty() || !text.contains(secret))
}

// Some official rows store a standalone Codex auth snapshot rather than a managed binding.
fn stored_profile(json: &str) -> Option<SeenProfile> {
    let stored: Value = serde_json::from_str(json).ok()?;
    let auth = stored.get("auth")?;
    if auth
        .get("auth_mode")
        .is_some_and(|v| !v.is_null() && v.as_str() != Some("chatgpt"))
        || auth.get("OPENAI_API_KEY").is_some_and(|v| !v.is_null())
    {
        return None;
    }
    let tokens = auth.get("tokens")?.as_object()?;
    let (identity, claims, email) = validate_identity(
        tokens.get("id_token")?.as_str()?,
        tokens.get("account_id")?.as_str(),
    )
    .ok()?;
    let email = email.filter(|text| safe_profile_text(text, tokens));
    let name = display_name(&claims, email.as_deref())
        .filter(|n| safe_profile_text(n, tokens))
        .unwrap_or_default();
    Some(SeenProfile {
        identity,
        name,
        email: email.unwrap_or_default(),
    })
}

fn decode_jwt_part(part: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(part.trim_end_matches('=')).ok()
}

fn hidden_display_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c as u32,
            0x00AD
                | 0x061C
                | 0x180E
                | 0x200B
                | 0x200E
                | 0x200F
                | 0x2028..=0x202E
                | 0x2060..=0x206F
                | 0xFEFF
                | 0xFFF9..=0xFFFB
        )
}

pub(crate) fn display_name_value(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|c| !hidden_display_char(*c)).collect();
    let cleaned = cleaned.trim();
    let count = cleaned.chars().count();
    (count > 0 && count <= MAX_DISPLAY_NAME).then(|| cleaned.to_owned())
}

fn display_name(claims: &Map<String, Value>, email: Option<&str>) -> Option<String> {
    for key in [
        "preferred_username",
        "name",
        "username",
        "nickname",
        "display_name",
        "full_name",
        "given_name",
    ] {
        if let Some(name) = claims
            .get(key)
            .and_then(Value::as_str)
            .and_then(display_name_value)
            .filter(|name| !email.is_some_and(|mail| mail.eq_ignore_ascii_case(name)))
        {
            return Some(name);
        }
    }
    // Only the UI uses an email prefix as a fallback. It must not replace a verified name.
    None
}

pub(crate) fn display_email(raw: &str) -> Option<String> {
    if raw.chars().any(hidden_display_char) {
        return None;
    }
    let email = raw.trim();
    let count = email.chars().count();
    if count == 0 || count > MAX_DISPLAY_EMAIL || email.chars().any(char::is_whitespace) {
        return None;
    }
    let (local, domain) = email.rsplit_once('@')?;
    if local.is_empty()
        || domain.is_empty()
        || local.contains('@')
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local.chars().all(|c| {
            c.is_alphanumeric()
                || "!#$%&'*+-/=?^_`{|}~.".contains(c)
                || (!c.is_ascii() && !c.is_whitespace())
        })
    {
        return None;
    }
    if !domain.contains('.')
        || !domain.split('.').all(|label| {
            !label.is_empty()
                && label.chars().count() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
        || !domain.rsplit('.').next()?.chars().any(char::is_alphabetic)
    {
        return None;
    }
    Some(email.to_owned())
}

fn validate_identity(
    token: &str,
    stored_account: Option<&str>,
) -> Result<(Identity, Map<String, Value>, Option<String>)> {
    let mut parts = token.split('.');
    let header = parts.next().filter(|part| !part.is_empty());
    let payload = parts.next().filter(|part| !part.is_empty());
    let signature = parts.next().filter(|part| !part.is_empty());
    ensure!(
        header.is_some() && payload.is_some() && signature.is_some() && parts.next().is_none(),
        "error.auth.identity"
    );
    let header: Value = decode_jwt_part(header.unwrap())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or_else(|| invalid("error.auth.identity"))?;
    ensure!(
        object(&header)
            .and_then(|header| header.get("alg"))
            .and_then(Value::as_str)
            .is_some_and(|alg| !alg.trim().is_empty()),
        "error.auth.identity"
    );
    let claim_bytes =
        decode_jwt_part(payload.unwrap()).ok_or_else(|| invalid("error.auth.identity"))?;
    ensure!(claim_bytes.len() <= MAX_CLAIMS, "error.auth.identity");
    let claims: Value =
        serde_json::from_slice(&claim_bytes).map_err(|_| invalid("error.auth.identity"))?;
    let claims = object(&claims).ok_or_else(|| invalid("error.auth.identity"))?;
    let info = claims
        .get("https://api.openai.com/auth")
        .and_then(object)
        .ok_or_else(|| invalid("error.auth.identity"))?;
    let user_a = info
        .get("chatgpt_user_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let user_b = info
        .get("user_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty());
    if let (Some(a), Some(b)) = (user_a, user_b) {
        ensure!(a == b, "error.auth.conflictingUser");
    }
    let user = user_a
        .or(user_b)
        .ok_or_else(|| invalid("error.auth.identity"))?;
    ensure!(
        user.strip_prefix("user-").is_some_and(|rest| {
            !rest.is_empty()
                && rest.len() <= 100
                && rest
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }),
        "error.auth.identity"
    );
    let account = info
        .get("chatgpt_account_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid("error.auth.identity"))?;
    ensure!(
        account.len() == 36
            && account.bytes().enumerate().all(|(index, byte)| {
                if [8, 13, 18, 23].contains(&index) {
                    byte == b'-'
                } else {
                    byte.is_ascii_hexdigit()
                }
            }),
        "error.auth.identity"
    );
    ensure!(
        stored_account.is_some_and(|stored| stored.trim().eq_ignore_ascii_case(account)),
        "error.auth.workspaceMismatch"
    );
    let identity = Identity {
        user: user.to_owned(),
        account: account.to_owned(),
    };
    let email = claims
        .get("email")
        .and_then(Value::as_str)
        .and_then(display_email);
    Ok((identity, claims.clone(), email))
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct SeenProfile {
    pub identity: Identity,
    pub name: String,
    pub email: String,
}

impl std::fmt::Debug for SeenProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SeenProfile").finish_non_exhaustive()
    }
}

pub(crate) const MANAGED_ACCOUNTS: &str = "codex_oauth_auth.json";

fn managed_profile(id: &str, record: &Value) -> Option<SeenProfile> {
    if record.get("account_id")?.as_str()? != id {
        return None;
    }
    let (identity, claims, claim_email) = validate_identity(
        record.get("id_token")?.as_str()?.trim(),
        record.get("chatgpt_account_id")?.as_str(),
    )
    .ok()?;
    if claims.get("email").is_some_and(|v| !v.is_null()) && claim_email.is_none() {
        return None;
    }
    let stored_email = match record.get("email") {
        None | Some(Value::Null) => None,
        Some(value) => Some(display_email(value.as_str()?)?),
    };
    if let (Some(stored), Some(claim)) = (&stored_email, &claim_email) {
        if !stored.eq_ignore_ascii_case(claim) {
            return None;
        }
    }
    let tokens = record.as_object()?;
    let email = claim_email
        .or(stored_email)
        .filter(|text| safe_profile_text(text, tokens));
    let name = display_name(&claims, email.as_deref())
        .filter(|n| safe_profile_text(n, tokens))
        .unwrap_or_default();
    let email = email.unwrap_or_default();
    // Display fields are optional. The full user and workspace pair was checked above.
    Some(SeenProfile {
        identity,
        name,
        email,
    })
}

#[derive(Default)]
pub(crate) struct ManagedDirectory {
    pub verified: BTreeMap<String, SeenProfile>,
    // These rows cannot flow into a binding, a trust lookup or the persistent profile cache.
    pub pending: BTreeMap<String, String>,
}

fn pending_email(id: &str, row: &Value) -> Option<String> {
    // A locally named entry can predate the first ID token. Do not show a hint on
    // contradictory evidence or treat the email as a stable account identifier.
    if row.get("account_id")?.as_str()? != id
        || row
            .get("id_token")
            .is_some_and(|v| !v.is_null() && v.as_str() != Some(""))
    {
        return None;
    }
    let email = display_email(row.get("email")?.as_str()?)?;
    safe_profile_text(&email, row.as_object()?).then_some(email)
}

pub(crate) fn managed_directory(device: &Path) -> Result<ManagedDirectory> {
    let device = existing_dir(device, "error.cc.missing")?;
    let path = device.join(MANAGED_ACCOUNTS);
    if !path
        .try_exists()
        .map_err(|_| invalid("error.cc.settingsUnavailable"))?
    {
        return Ok(ManagedDirectory::default());
    }
    let doc = read_json(&path, "error.cc.settingsUnavailable")?;
    ensure!(
        doc.get("version").and_then(Value::as_u64) == Some(2),
        "error.cc.settingsUnavailable"
    );
    let accounts = doc
        .get("accounts")
        .and_then(object)
        .ok_or_else(|| invalid("error.cc.settingsUnavailable"))?;
    let mut directory = ManagedDirectory::default();
    for (id, row) in accounts {
        let valid = !id.trim().is_empty()
            && id.len() <= MAX_BOUND_ACCOUNT_ID
            && !id.chars().any(char::is_control);
        if let Some(profile) = valid.then(|| managed_profile(id, row)).flatten() {
            directory.verified.insert(id.clone(), profile);
        } else {
            let hint = valid
                .then(|| pending_email(id, row))
                .flatten()
                .unwrap_or_default();
            directory.pending.insert(id.clone(), hint);
        }
    }
    Ok(directory)
}

fn validate_marker(
    device: &Path,
    login: Option<&Identity>,
    claims: Option<&Map<String, Value>>,
    required: bool,
    bound_account_id: Option<&str>,
) -> Result<Option<String>> {
    let marker_path = device.join("codex_managed_oauth_live_auth.json");
    if !marker_path
        .try_exists()
        .map_err(|_| invalid("error.auth.managedMarker"))?
    {
        if required {
            return Err(invalid("error.auth.managedMarker"));
        }
        return Ok(None);
    }
    let login = login.ok_or_else(|| invalid("error.auth.liveMismatch"))?;
    let claims = claims.ok_or_else(|| invalid("error.auth.liveMismatch"))?;
    let value = read_json(&marker_path, "error.auth.managedMarker")?;
    let marker = object(&value).ok_or_else(|| invalid("error.auth.managedMarker"))?;
    let version = marker
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| invalid("error.auth.managedMarker"))?;
    ensure!(version == 3, "error.auth.managedMarker");
    let marker_account_id = marker
        .get("account_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| {
            !text.is_empty()
                && text.chars().count() <= MAX_BOUND_ACCOUNT_ID
                && !text.chars().any(char::is_control)
        })
        .ok_or_else(|| invalid("error.auth.managedMarker"))?;
    if let Some(expected) = bound_account_id {
        ensure!(marker_account_id == expected, "error.auth.liveMismatch");
    }
    let workspace = marker
        .get("chatgpt_account_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid("error.auth.managedMarker"))?;
    ensure!(
        workspace.eq_ignore_ascii_case(&login.account),
        "error.auth.liveMismatch"
    );
    let recorded = marker
        .get("user_identity")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid("error.auth.managedMarker"))?;
    let recorded_subject = recorded
        .strip_prefix("sub:")
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid("error.auth.managedMarker"))?;
    let subject = claims
        .get("sub")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| invalid("error.auth.managedMarker"))?;
    ensure!(recorded_subject == subject, "error.auth.liveMismatch");
    Ok(Some(marker_account_id.to_owned()))
}

#[derive(Default)]
struct LoginInfo {
    identity: Option<Identity>,
    email: Option<String>,
    name: Option<String>,
    managed_account_id: Option<String>,
}

fn read_identity(
    home: &Path,
    device: &Path,
    official: bool,
    meta_auth: &MetaAuth,
) -> Result<LoginInfo> {
    let require_marker = meta_auth.require_marker;
    let bound_account_id = meta_auth.bound_account_id.as_deref();
    let auth_path = home.join("auth.json");
    let value = if auth_path
        .try_exists()
        .map_err(|_| invalid("error.auth.invalid"))?
    {
        read_json(&auth_path, "error.auth.invalid")?
    } else {
        Value::Object(Map::new())
    };
    let auth = object(&value).ok_or_else(|| invalid("error.auth.invalid"))?;
    let mode = match auth.get("auth_mode") {
        None | Some(Value::Null) => "chatgpt",
        Some(Value::String(text)) => text.as_str(),
        Some(_) => return Err(invalid("error.auth.invalid")),
    };
    ensure!(
        mode == "chatgpt" || mode == "apikey",
        "error.auth.unknownMode"
    );
    if let Some(key) = auth.get("OPENAI_API_KEY") {
        if require_marker {
            ensure!(key.is_null(), "error.auth.invalid");
        } else {
            ensure!(key.is_null() || key.is_string(), "error.auth.invalid");
        }
    }
    let tokens = match auth.get("tokens") {
        None | Some(Value::Null) => None,
        Some(Value::Object(tokens)) => Some(tokens),
        Some(_) => return Err(invalid("error.auth.invalid")),
    };
    let mut has_tokens = false;
    if let Some(tokens) = tokens {
        for value in tokens.values() {
            if let Some(text) = value.as_str() {
                if !text.trim().is_empty() {
                    has_tokens = true;
                }
            } else if !value.is_null() {
                return Err(invalid("error.auth.invalid"));
            }
        }
    }
    let parsed = if has_tokens {
        ensure!(mode == "chatgpt", "error.auth.invalid");
        let tokens = tokens.ok_or_else(|| invalid("error.auth.invalid"))?;
        let token = tokens
            .get("id_token")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| invalid("error.auth.identity"))?;
        Some(validate_identity(
            token,
            tokens.get("account_id").and_then(Value::as_str),
        )?)
    } else {
        if official
            || auth.get("auth_mode").and_then(Value::as_str) == Some("chatgpt")
            || tokens.is_some()
        {
            return Err(invalid("error.auth.missing"));
        }
        None
    };
    if let Some((identity, claims, email)) = parsed {
        let managed_account_id = validate_marker(
            device,
            Some(&identity),
            Some(&claims),
            require_marker,
            bound_account_id,
        )?;
        // Still validate stale login data and managed markers during a provider switch.
        if !official {
            return Ok(LoginInfo::default());
        }
        let tokens = tokens.ok_or_else(|| invalid("error.auth.identity"))?;
        let email = email.filter(|text| safe_profile_text(text, tokens));
        Ok(LoginInfo {
            identity: Some(identity),
            name: display_name(&claims, email.as_deref()).filter(|n| safe_profile_text(n, tokens)),
            email,
            managed_account_id,
        })
    } else {
        validate_marker(device, None, None, require_marker, bound_account_id)?;
        if require_marker {
            return Err(invalid("error.auth.managedMarker"));
        }
        Ok(LoginInfo::default())
    }
}

struct Locations {
    paths: Paths,
    device: PathBuf,
    cc_file: PathBuf,
    settings: Value,
    config: Table,
}

fn locations(
    user_home: &Path,
    codex_override: Option<&Path>,
    cc_override: Option<&Path>,
    codex_env: Option<&Path>,
    sqlite_env: Option<&Path>,
) -> Result<Locations> {
    ensure!(user_home.is_absolute(), "error.directory.invalid");
    let user_home = existing_dir(user_home, "error.directory.missing")?;
    let device = existing_dir(&user_home.join(".cc-switch"), "error.cc.missing")?;
    let settings_value = read_json(
        &device.join("settings.json"),
        "error.cc.settingsUnavailable",
    )?;
    let settings =
        object(&settings_value).ok_or_else(|| invalid("error.cc.settingsUnavailable"))?;
    match settings.get("unifyCodexSessionHistory") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => {}
        Some(_) => bail!("error.cc.unifiedHistory"),
    }
    let configured = configured_dir(settings.get("codexConfigDir"), &user_home)?;
    let home = if let Some(path) = codex_override {
        ensure!(path.is_absolute(), "error.directory.invalid");
        existing_dir(path, "error.directory.missing")?
    } else {
        let env_codex = match codex_env {
            Some(path) => {
                ensure!(path.is_absolute(), "error.directory.invalid");
                Some(existing_dir(path, "error.directory.invalid")?)
            }
            None => None,
        };
        match (configured.as_ref(), env_codex.as_ref()) {
            (Some(configured), Some(from_env)) => {
                ensure!(configured == from_env, "error.directory.conflict");
                configured.clone()
            }
            (Some(configured), None) => configured.clone(),
            (None, Some(from_env)) => from_env.clone(),
            (None, None) => existing_dir(&user_home.join(".codex"), "error.directory.missing")?,
        }
    };
    let cc = if let Some(path) = cc_override {
        ensure!(path.is_absolute(), "error.directory.invalid");
        existing_dir(path, "error.cc.missing")?
    } else {
        device.clone()
    };
    let cc_path = cc.join("cc-switch.db");
    let meta = fs::symlink_metadata(&cc_path).map_err(|_| invalid("error.cc.missing"))?;
    ensure!(!crate::redirected(&meta), "path_redirected");
    let cc_file = fs::canonicalize(cc_path).map_err(|_| invalid("error.cc.missing"))?;
    ensure!(
        cc_file.is_file() && cc_file.parent() == Some(cc.as_path()),
        "error.cc.databaseUnreadable"
    );
    let config_text = read_text(&home.join("config.toml"), "error.config.missing")?;
    let config: Table = config_text
        .parse()
        .map_err(|_| invalid("error.config.invalid"))?;
    let sqlite = match (config.get("sqlite_home"), sqlite_env) {
        (None, Some(path)) => {
            let raw = path.to_string_lossy();
            ensure!(
                !raw.trim().is_empty() && !raw.chars().any(char::is_control) && path.is_absolute(),
                "error.directory.sqliteInvalid"
            );
            existing_dir(path, "error.directory.sqliteInvalid")?
        }
        (None, None) => home.clone(),
        (Some(value), _) => {
            let raw = value
                .as_str()
                .ok_or_else(|| invalid("error.directory.sqliteInvalid"))?
                .trim();
            let path = PathBuf::from(raw);
            ensure!(
                !raw.is_empty() && !raw.chars().any(char::is_control) && path.is_absolute(),
                "error.directory.sqliteInvalid"
            );
            existing_dir(&path, "error.directory.sqliteInvalid")?
        }
    };
    Ok(Locations {
        paths: Paths { home, sqlite, cc },
        device,
        cc_file,
        settings: settings_value,
        config,
    })
}

// Resolve the preference scope without treating a saved account as a live sign-in.
pub(crate) fn preference_paths(
    home: &Path,
    codex: Option<&Path>,
    cc: Option<&Path>,
) -> Result<Paths> {
    locations(
        home,
        codex,
        cc,
        env_path("CODEX_HOME").as_deref(),
        env_path("CODEX_SQLITE_HOME").as_deref(),
    )
    .map(|l| l.paths)
}

/// Discover and validate a verified direct Codex provider for this device.
///
/// Explicit overrides take precedence over configured and default locations.
/// Without an explicit override, a configured Codex directory and CODEX_HOME
/// must agree when both are present. SQLite directory precedence is top-level
/// `sqlite_home`, CODEX_SQLITE_HOME, then the Codex root. Missing files are
/// never created.
fn detect_with_env(
    user_home: &Path,
    codex_override: Option<&Path>,
    cc_override: Option<&Path>,
    codex_env: Option<&Path>,
    sqlite_env: Option<&Path>,
) -> Result<Environment> {
    let Locations {
        paths,
        device,
        cc_file,
        settings,
        config,
    } = locations(
        user_home,
        codex_override,
        cc_override,
        codex_env,
        sqlite_env,
    )?;
    let settings = object(&settings).ok_or_else(|| invalid("error.cc.settingsUnavailable"))?;
    let direct_state = validate_live_state(&device)?;
    let db = open_database(&cc_file)?;
    let proxy_disabled = validate_db_routing(&db)?;
    let provider = validate_provider(&db, settings, &config, direct_state && proxy_disabled)?;
    let endpoint = validate_direct_config(&config, provider.official)?;
    if let Some(stored) = provider.stored_endpoint {
        ensure!(stored == endpoint, "error.endpoint.providerMismatch");
    }
    let login = read_identity(&paths.home, &device, provider.official, &provider.meta_auth)?;
    Ok(Environment {
        paths,
        provider: if provider.official {
            "openai"
        } else {
            "custom"
        }
        .to_owned(),
        provider_id: provider.id,
        provider_name: provider.name,
        endpoint,
        api_revision: provider.api_revision,
        endpoint_display: provider.endpoint_display,
        managed_account_id: login.managed_account_id,
        login: login.identity,
        email: login.email,
        name: login.name,
    })
}

fn env_path(name: &str) -> Option<PathBuf> {
    let raw = std::env::var_os(name)?;
    let text = raw.to_string_lossy().trim().to_owned();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// Read the CODEX_HOME / CODEX_SQLITE_HOME environment values and discover the
/// currently configured direct Codex target. Missing files are never created.
pub fn detect(
    user_home: &Path,
    codex_override: Option<&Path>,
    cc_override: Option<&Path>,
) -> Result<Environment> {
    let codex_env = env_path("CODEX_HOME");
    let sqlite_env = env_path("CODEX_SQLITE_HOME");
    detect_with_env(
        user_home,
        codex_override,
        cc_override,
        codex_env.as_deref(),
        sqlite_env.as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use serde_json::json;
    use tempfile::TempDir;

    const MAIN: &str = "00000000-0000-0000-0000-000000000001";
    const WORK: &str = "00000000-0000-0000-0000-000000000002";
    const ENDPOINT: &str = "https://relay.example.test:8443/team/v1";
    const SECRET: &str = "synthetic-credential-for-tests-only";

    struct Fixture {
        root: TempDir,
        home: PathBuf,
    }

    impl Fixture {
        fn official() -> Self {
            Self::with_provider("official", true)
        }

        fn custom() -> Self {
            Self::with_provider("third_party", false)
        }

        fn with_provider(category: &str, official: bool) -> Self {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().join("home");
            fs::create_dir_all(home.join(".cc-switch")).unwrap();
            fs::create_dir_all(home.join(".codex")).unwrap();
            let db = Connection::open(home.join(".cc-switch/cc-switch.db")).unwrap();
            db.execute_batch(
                "CREATE TABLE providers (id TEXT, app_type TEXT, category TEXT, is_current INTEGER,
                    settings_config TEXT, meta TEXT, in_failover_queue INTEGER);
                 CREATE TABLE proxy_config (app_type TEXT, enabled INTEGER, auto_failover_enabled INTEGER);
                 INSERT INTO proxy_config VALUES ('codex',0,0);",
            )
            .unwrap();
            let fixture = Self { root, home };
            fixture.settings(json!({
                "currentProviderCodex": "slot",
                "unifyCodexSessionHistory": false,
            }));
            if official {
                fixture.write(".codex/config.toml", "model = \"test\"\n");
                fixture.row(category, json!({}));
            } else {
                fixture.install_custom(ENDPOINT);
            }
            fixture
        }

        fn device(&self) -> PathBuf {
            self.home.join(".cc-switch")
        }

        fn codex(&self) -> PathBuf {
            self.home.join(".codex")
        }

        fn write(&self, relative: &str, content: &str) {
            fs::write(self.home.join(relative), content).unwrap();
        }

        fn settings(&self, value: Value) {
            self.write(".cc-switch/settings.json", &value.to_string());
        }

        fn row(&self, category: &str, stored: Value) {
            let db = Connection::open(self.device().join("cc-switch.db")).unwrap();
            db.execute("DELETE FROM providers", []).unwrap();
            db.execute(
                "INSERT INTO providers VALUES ('slot','codex',?1,1,?2,'{}',0)",
                params![category, stored.to_string()],
            )
            .unwrap();
        }

        fn install_custom(&self, endpoint: &str) {
            let live = format!(
                "model_provider = \"custom\"\nmodel = \"test\"\n\
                 [model_providers.custom]\nbase_url = \"{endpoint}\"\nwire_api = \"responses\"\n\
                 experimental_bearer_token = \"{SECRET}\"\nrequires_openai_auth = false\n"
            );
            let stored = format!(
                "model_provider = \"custom\"\n[model_providers.custom]\nbase_url = \"{endpoint}\"\nwire_api = \"responses\"\n"
            );
            self.write(".codex/config.toml", &live);
            self.row(
                "third_party",
                json!({"auth": {"OPENAI_API_KEY": SECRET}, "config": stored}),
            );
        }

        fn auth(&self, content: &str) {
            self.write(".codex/auth.json", content);
        }

        fn detect(&self) -> Result<Environment> {
            detect_with_env(&self.home, None, None, None, None)
        }

        fn fail(&self, code: &str) {
            let error = self.detect().unwrap_err().to_string();
            assert_eq!(error, code);
            assert!(!error.contains(SECRET));
            assert!(!error.contains("relay.example"));
        }
    }

    fn verified_queued(category: Option<&str>) -> Fixture {
        let f = Fixture::custom();
        f.write(
            ".cc-switch/live-state.json",
            &json!({
                "version": 1,
                "apps": {"codex": {"mode": "direct", "attached": false}}
            })
            .to_string(),
        );
        let db = Connection::open(f.device().join("cc-switch.db")).unwrap();
        db.execute(
            "UPDATE proxy_config SET enabled=0, auto_failover_enabled=1 WHERE app_type='codex'",
            [],
        )
        .unwrap();
        db.execute(
            "UPDATE providers SET category=?1, in_failover_queue=1 WHERE id='slot'",
            params![category],
        )
        .unwrap();
        f
    }

    fn jwt(claims: &Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        format!("{header}.{payload}.synthetic-signature")
    }

    fn auth_with(token: &str, account: &str, mode: &str) -> String {
        json!({
            "auth_mode": mode,
            "OPENAI_API_KEY": null,
            "tokens": {
                "account_id": account,
                "id_token": token,
                "access_token": SECRET,
                "refresh_token": SECRET
            }
        })
        .to_string()
    }

    fn login(user: &str, account: &str) -> String {
        let claims = json!({
            "email": "account@example.test",
            "https://api.openai.com/auth": {
                "chatgpt_user_id": user,
                "chatgpt_account_id": account
            }
        });
        auth_with(&jwt(&claims), account, "chatgpt")
    }

    fn with_top_level_string(config: &str, key: &str, value: &str) -> String {
        format!(
            "{key} = {}\n{config}",
            toml::Value::String(value.to_owned())
        )
    }

    #[test]
    fn direct_defaults_include_dormant_official_table_and_key_only_third_party() {
        let official = Fixture::official();
        official.auth(&login("user-main", MAIN));
        let env = official.detect().unwrap();
        assert_eq!(env.paths.home, official.codex().canonicalize().unwrap());
        assert_eq!(env.paths.sqlite, env.paths.home);
        assert_eq!(env.paths.cc, official.device().canonicalize().unwrap());
        assert_eq!(env.provider, "openai");
        assert_eq!(env.provider_id, "slot");
        assert_eq!(env.endpoint, OFFICIAL_ENDPOINT);
        assert_eq!(env.login.as_ref().unwrap().account, MAIN);

        // CC Switch leaves a sleeping custom table after returning to direct official.
        official.write(
            ".codex/config.toml",
            "model = \"test\"\n[model_providers.custom]\nbase_url = \"http://127.0.0.1:15721/v1\"\n\
             wire_api = \"responses\"\nexperimental_bearer_token = \"PROXY_MANAGED\"\n",
        );
        assert_eq!(official.detect().unwrap().endpoint, OFFICIAL_ENDPOINT);

        let relay = Fixture::custom();
        let env = relay.detect().unwrap();
        assert_eq!(env.provider, "custom");
        assert_eq!(env.provider_id, "slot");
        assert_eq!(env.endpoint, ENDPOINT);
        assert!(env.login.is_none());
        assert!(env.email.is_none());
    }

    #[test]
    fn identity_requires_complete_file_tokens_and_allows_explicit_key_only() {
        let relay = Fixture::custom();
        relay.auth(&login("user-work", WORK));
        let env = relay.detect().unwrap();
        assert!(env.login.is_none() && env.managed_account_id.is_none());
        assert!(env.email.is_none() && env.name.is_none());

        let official = Fixture::official();
        official.auth(&login("user-main", MAIN));
        assert_eq!(official.detect().unwrap().login.unwrap().account, MAIN);
        let missing = Fixture::official();
        missing.fail("error.auth.missing");
        missing.auth(r#"{"tokens":{"account_id":"incomplete"}}"#);
        missing.fail("error.auth.identity");

        relay.auth(r#"{"auth_mode":"apikey"}"#);
        assert!(relay.detect().unwrap().login.is_none());
        relay.auth("{");
        relay.fail("error.auth.invalid");
        let mismatch = json!({
            "https://api.openai.com/auth": {
                "chatgpt_user_id": "user-work", "chatgpt_account_id": WORK
            }
        });
        relay.auth(&auth_with(&jwt(&mismatch), MAIN, "chatgpt"));
        relay.fail("error.auth.workspaceMismatch");
        let claims = json!({
            "https://api.openai.com/auth": {
                "chatgpt_user_id": "user-even", "user_id": "user-odd",
                "chatgpt_account_id": WORK
            }
        });
        relay.auth(&auth_with(&jwt(&claims), WORK, "chatgpt"));
        relay.fail("error.auth.conflictingUser");
    }

    #[test]
    fn display_fields_are_clean_bounded_and_do_not_invent_a_name() {
        let f = Fixture::official();
        let check = |extra: Value| {
            let mut claims = json!({
                "https://api.openai.com/auth": {
                    "chatgpt_user_id": "user-main", "chatgpt_account_id": MAIN
                }
            });
            for (key, value) in extra.as_object().unwrap() {
                claims[key.as_str()] = value.clone();
            }
            f.auth(&auth_with(&jwt(&claims), MAIN, "chatgpt"));
            f.detect().unwrap()
        };
        let env = check(json!({
            "email": "林.小明+测试@例子.公司",
            "preferred_username": "林\u{202E}小明\u{200F}",
            "name": "不优先显示"
        }));
        assert_eq!(env.name.as_deref(), Some("林小明"));
        assert_eq!(env.email.as_deref(), Some("林.小明+测试@例子.公司"));

        let long = "名".repeat(MAX_DISPLAY_NAME + 1);
        let env = check(json!({
            "email": "person@example.test",
            "preferred_username": long,
            "username": "有用名字"
        }));
        assert_eq!(env.name.as_deref(), Some("有用名字"));
        let env = check(json!({"email": "person@example.test"}));
        assert!(env.name.is_none());
        assert_eq!(env.email.as_deref(), Some("person@example.test"));
        let env = check(
            json!({"email":"lin@example.test","preferred_username":"lin@example.test","name":"Lin Hu"}),
        );
        assert_eq!(env.name.as_deref(), Some("Lin Hu"));
        let env = check(json!({"email": "not-an-email", "name": "Only Name"}));
        assert_eq!(env.name.as_deref(), Some("Only Name"));
        assert!(env.email.is_none());

        for email in [
            "person@example.test\n",
            "person\u{202E}@example.test",
            "user@example",
            "a b@example.test",
            "a..b@example.test",
            "user@-example.test",
        ] {
            assert!(display_email(email).is_none(), "{email:?}");
        }
        let unicode = format!("{}🙂", "山".repeat(MAX_DISPLAY_NAME - 1));
        let env = check(json!({"preferred_username": unicode}));
        assert_eq!(env.name.as_deref(), Some(unicode.as_str()));
        assert!(env.email.is_none());
    }

    #[test]
    fn managed_official_requires_a_matching_workspace_and_subject_marker() {
        let official = Fixture::official();
        let claims = json!({
            "sub": "subject-test",
            "https://api.openai.com/auth": {
                "chatgpt_user_id": "user-main", "chatgpt_account_id": MAIN
            }
        });
        official.auth(&auth_with(&jwt(&claims), MAIN, "chatgpt"));
        let db = Connection::open(official.device().join("cc-switch.db")).unwrap();
        db.execute(
            "UPDATE providers SET meta = ?1",
            [json!({
                "providerType": "codex_oauth",
                "authBinding": {"source": "managed_account", "authProvider": "codex_oauth"}
            })
            .to_string()],
        )
        .unwrap();
        official.fail("error.auth.managedMarker");
        official.write(
            ".cc-switch/codex_managed_oauth_live_auth.json",
            &json!({
                "version": 3, "account_id": "internal", "chatgpt_account_id": MAIN,
                "user_identity": "sub:subject-test"
            })
            .to_string(),
        );
        assert_eq!(official.detect().unwrap().login.unwrap().account, MAIN);
        official.write(
            ".cc-switch/codex_managed_oauth_live_auth.json",
            &json!({
                "version": 3, "account_id": "internal", "chatgpt_account_id": MAIN,
                "user_identity": "sub:someone-else"
            })
            .to_string(),
        );
        official.fail("error.auth.liveMismatch");
        // Missing required account_id or user_identity or legacy v2 marker must fail with managedMarker.
        for bad_marker in [
            json!({"version": 3, "chatgpt_account_id": MAIN, "user_identity": "sub:subject-test"}),
            json!({"version": 3, "account_id": "internal", "chatgpt_account_id": MAIN}),
            json!({"version": 2, "account_id": "internal", "chatgpt_account_id": MAIN, "user_identity": "sub:subject-test"}),
        ] {
            official.write(
                ".cc-switch/codex_managed_oauth_live_auth.json",
                &bad_marker.to_string(),
            );
            official.fail("error.auth.managedMarker");
        }
    }

    #[test]
    fn configured_paths_override_roots_and_sqlite_home_are_checked() {
        let f = Fixture::custom();
        let codex = f.root.path().join("中文 # % codex");
        let sqlite = f.root.path().join("sqlite # %");
        fs::create_dir_all(&codex).unwrap();
        fs::create_dir_all(&sqlite).unwrap();
        fs::rename(f.codex().join("config.toml"), codex.join("config.toml")).unwrap();
        let original = fs::read_to_string(codex.join("config.toml")).unwrap();
        let text = with_top_level_string(&original, "sqlite_home", &sqlite.to_string_lossy());
        fs::write(codex.join("config.toml"), &text).unwrap();
        f.settings(json!({
            "currentProviderCodex": "slot", "unifyCodexSessionHistory": false,
            "codexConfigDir": codex.to_string_lossy(),
            "enableLocalProxy": true, "enableStackMode": true
        }));
        let env = detect_with_env(&f.home, Some(&codex), None, None, None).unwrap();
        assert_eq!(env.paths.home, codex.canonicalize().unwrap());
        assert_eq!(env.paths.sqlite, sqlite.canonicalize().unwrap());

        let error = detect_with_env(&f.home, Some(&f.codex()), None, None, None)
            .unwrap_err()
            .to_string();
        assert_eq!(error, "error.config.missing");

        let cc = f.root.path().join("cc database");
        fs::create_dir(&cc).unwrap();
        fs::copy(f.device().join("cc-switch.db"), cc.join("cc-switch.db")).unwrap();
        let env = detect_with_env(&f.home, None, Some(&cc), None, None).unwrap();
        assert_eq!(env.paths.cc, cc.canonicalize().unwrap());
        assert_eq!(env.paths.home, codex.canonicalize().unwrap());

        let default = Fixture::official();
        default.settings(json!({
            "currentProviderCodex": "slot", "unifyCodexSessionHistory": false,
            "codexConfigDir": "relative-codex"
        }));
        default.fail("error.directory.invalid");

        let missing_sqlite = Fixture::official();
        missing_sqlite.auth(&login("user-main", MAIN));
        let absent = missing_sqlite.root.path().join("absent sqlite");
        fs::write(
            missing_sqlite.codex().join("config.toml"),
            format!(
                "sqlite_home = {}\n",
                toml::Value::String(absent.to_string_lossy().into_owned())
            ),
        )
        .unwrap();
        missing_sqlite.fail("error.directory.sqliteInvalid");
        assert!(!absent.exists());
    }

    #[test]
    fn synthetic_environment_paths_and_explicit_codex_override_are_honored() {
        let f = Fixture::custom();
        let env_codex = f.root.path().join("env codex");
        let env_sqlite = f.root.path().join("env sqlite");
        let configured_sqlite = f.root.path().join("configured sqlite");
        for path in [&env_codex, &env_sqlite, &configured_sqlite] {
            fs::create_dir(path.as_path()).unwrap();
        }
        fs::rename(f.codex().join("config.toml"), env_codex.join("config.toml")).unwrap();
        // No codexConfigDir is configured: an explicit directory can replace the default.
        let env = detect_with_env(&f.home, Some(&env_codex), None, None, None).unwrap();
        assert_eq!(env.paths.home, env_codex.canonicalize().unwrap());
        assert_eq!(env.paths.sqlite, env_codex.canonicalize().unwrap());

        let env =
            detect_with_env(&f.home, None, None, Some(&env_codex), Some(&env_sqlite)).unwrap();
        assert_eq!(env.paths.home, env_codex.canonicalize().unwrap());
        assert_eq!(env.paths.sqlite, env_sqlite.canonicalize().unwrap());

        let original = fs::read_to_string(env_codex.join("config.toml")).unwrap();
        let text = with_top_level_string(
            &original,
            "sqlite_home",
            &configured_sqlite.to_string_lossy(),
        );
        fs::write(env_codex.join("config.toml"), &text).unwrap();
        let env =
            detect_with_env(&f.home, None, None, Some(&env_codex), Some(&env_sqlite)).unwrap();
        assert_eq!(env.paths.sqlite, configured_sqlite.canonicalize().unwrap());
    }

    #[test]
    fn direct_state_allows_inactive_stack_but_rejects_active_proxy_and_failover() {
        let f = Fixture::custom();
        f.write(
            ".cc-switch/live-state.json",
            &json!({
                "version": 1,
                "apps": {"codex": {
                    "mode": "direct", "attached": false, "proxy_route": "previous",
                    "stack": {"enabled": true, "members": ["member"], "keys": {"slot": "member"}}
                }}
            })
            .to_string(),
        );
        assert_eq!(f.detect().unwrap().provider, "custom");
        f.write(
            ".cc-switch/live-state.json",
            &json!({"version": 1, "apps": {"codex": {"mode": "proxy"}}}).to_string(),
        );
        f.fail("error.routing.takeover");
        f.write(
            ".cc-switch/live-state.json",
            &json!({"version": 1, "apps": {"codex": {"mode": "direct", "pending": {"op": "route"}}}})
                .to_string(),
        );
        f.fail("error.routing.pending");
        fs::remove_file(f.device().join("live-state.json")).unwrap();

        let db = Connection::open(f.device().join("cc-switch.db")).unwrap();
        db.execute(
            "UPDATE proxy_config SET enabled=1 WHERE app_type='codex'",
            [],
        )
        .unwrap();
        f.fail("error.routing.takeover");
        db.execute(
            "UPDATE proxy_config SET enabled=0, auto_failover_enabled=1",
            [],
        )
        .unwrap();
        assert_eq!(f.detect().unwrap().provider, "custom");
        db.execute(
            "UPDATE providers SET in_failover_queue=1 WHERE id='slot'",
            [],
        )
        .unwrap();
        f.fail("error.routing.failover");
        db.execute("UPDATE providers SET in_failover_queue=0", [])
            .unwrap();
        drop(db);

        let original = fs::read_to_string(f.codex().join("config.toml")).unwrap();
        let config = format!("cli_auth_credentials_store = \"keyring\"\n{original}");
        fs::write(f.codex().join("config.toml"), &config).unwrap();
        f.fail("error.auth.untrustedStore");
        fs::write(
            f.codex().join("config.toml"),
            config.replace("\"keyring\"", "\"file\""),
        )
        .unwrap();
        assert_eq!(f.detect().unwrap().provider, "custom");
    }

    #[test]
    fn queued_direct_third_party_allows_third_party_null_and_empty_categories() {
        assert_eq!(Fixture::custom().detect().unwrap().provider, "custom");
        for category in [Some("third_party"), None, Some("")] {
            let f = verified_queued(category);
            let env = f.detect().unwrap();
            assert_eq!(env.provider, "custom");
            assert_eq!(env.provider_id, "slot");
            assert_eq!(env.endpoint, ENDPOINT);
            assert!(env.login.is_none() && env.email.is_none());
            let db = Connection::open(f.device().join("cc-switch.db")).unwrap();
            db.execute("UPDATE providers SET in_failover_queue=0", [])
                .unwrap();
            assert_eq!(f.detect().unwrap().provider, "custom");
        }
    }

    #[test]
    fn queued_direct_rejects_unverified_routing_and_invalid_sources() {
        let unclear = verified_queued(Some("third_party"));
        unclear.write(
            ".cc-switch/live-state.json",
            &json!({"version": 1, "apps": {"codex": {"attached": false}}}).to_string(),
        );
        unclear.fail("error.routing.failover");

        let proxy = verified_queued(Some("third_party"));
        let db = Connection::open(proxy.device().join("cc-switch.db")).unwrap();
        db.execute(
            "UPDATE proxy_config SET enabled=1 WHERE app_type='codex'",
            [],
        )
        .unwrap();
        drop(db);
        proxy.fail("error.routing.takeover");

        let unknown_proxy = verified_queued(Some("third_party"));
        let db = Connection::open(unknown_proxy.device().join("cc-switch.db")).unwrap();
        db.execute(
            "UPDATE proxy_config SET enabled=NULL WHERE app_type='codex'",
            [],
        )
        .unwrap();
        drop(db);
        unknown_proxy.fail("error.routing.failover");

        let missing_proxy = verified_queued(Some("third_party"));
        let db = Connection::open(missing_proxy.device().join("cc-switch.db")).unwrap();
        db.execute("DELETE FROM proxy_config", []).unwrap();
        drop(db);
        missing_proxy.fail("error.routing.failover");

        verified_queued(Some("aggregator")).fail("error.routing.failover");
        verified_queued(Some("local")).fail("error.provider.categoryMismatch");

        let token = verified_queued(None);
        let file = token.codex().join("config.toml");
        let config = fs::read_to_string(&file)
            .unwrap()
            .replace(SECRET, "other-test-value");
        fs::write(file, config).unwrap();
        token.fail("error.provider.switching");

        let missing = verified_queued(None);
        missing.write(
            ".codex/config.toml",
            &format!("model_provider='custom'\n[model_providers.custom]\nbase_url='{ENDPOINT}'\n"),
        );
        missing.fail("error.provider.apiKeyMissing");

        let endpoint = verified_queued(Some("third_party"));
        let live = fs::read_to_string(endpoint.codex().join("config.toml")).unwrap();
        endpoint.install_custom("https://other.example.test/v1");
        let db = Connection::open(endpoint.device().join("cc-switch.db")).unwrap();
        db.execute(
            "UPDATE providers SET in_failover_queue=1 WHERE id='slot'",
            [],
        )
        .unwrap();
        drop(db);
        fs::write(endpoint.codex().join("config.toml"), live).unwrap();
        endpoint.fail("error.endpoint.providerMismatch");

        let multiple = verified_queued(Some("third_party"));
        let db = Connection::open(multiple.device().join("cc-switch.db")).unwrap();
        db.execute(
            "INSERT INTO providers SELECT 'dup', app_type, category, is_current,
             settings_config, meta, in_failover_queue FROM providers WHERE id='slot'",
            [],
        )
        .unwrap();
        drop(db);
        multiple.fail("error.provider.switching");
    }

    #[test]
    fn mismatched_rows_managed_third_party_redirects_and_unknown_categories_fail() {
        let f = Fixture::custom();
        f.settings(json!({"currentProviderCodex":"other","unifyCodexSessionHistory":false}));
        f.fail("error.provider.switching");
        f.settings(json!({"currentProviderCodex":"slot","unifyCodexSessionHistory":true}));
        f.fail("error.cc.unifiedHistory");
        f.settings(json!({"currentProviderCodex":"slot","unifyCodexSessionHistory":false}));

        let live = fs::read_to_string(f.codex().join("config.toml")).unwrap();
        f.install_custom("https://other.example.test/v1");
        fs::write(f.codex().join("config.toml"), live).unwrap();
        f.fail("error.endpoint.providerMismatch");
        let switched = Fixture::custom();
        let file = switched.codex().join("config.toml");
        let other = fs::read_to_string(&file)
            .unwrap()
            .replace(SECRET, "other-test-value");
        fs::write(file, other).unwrap();
        switched.fail("error.provider.switching");

        let copilot = Fixture::custom();
        let db = Connection::open(copilot.device().join("cc-switch.db")).unwrap();
        db.execute(
            "UPDATE providers SET meta = ?1",
            [json!({"providerType":"github_copilot"}).to_string()],
        )
        .unwrap();
        drop(db);
        copilot.fail("error.provider.managed");

        let header = Fixture::custom();
        header.write(
            ".codex/config.toml",
            &format!(
                "model_provider = \"custom\"\n[model_providers.custom]\nbase_url = \"{ENDPOINT}\"\n\
                 env_key = \"RELAY_KEY\"\n"
            ),
        );
        header.fail("error.provider.managed");

        let official = Fixture::official();
        official.write(
            ".codex/config.toml",
            "openai_base_url = \"https://relay.example.test/v1\"\n",
        );
        official.fail("error.config.redirect");

        let local = Fixture::custom();
        local.install_custom("http://127.0.0.1:15721/v1");
        local.fail("error.endpoint.local");

        let category = Fixture::custom();
        let db = Connection::open(category.device().join("cc-switch.db")).unwrap();
        db.execute("UPDATE providers SET category='local'", [])
            .unwrap();
        drop(db);
        category.fail("error.provider.categoryMismatch");
        let aggregator = Fixture::custom();
        let db = Connection::open(aggregator.device().join("cc-switch.db")).unwrap();
        db.execute("UPDATE providers SET category='aggregator'", [])
            .unwrap();
        drop(db);
        aggregator.fail("error.routing.failover");

        let inactive = Fixture::official();
        inactive.auth(&login("user-main", MAIN));
        let db = Connection::open(inactive.device().join("cc-switch.db")).unwrap();
        db.execute(
            "INSERT INTO providers VALUES ('old','codex',NULL,0,NULL,NULL,1)",
            [],
        )
        .unwrap();
        drop(db);
        assert_eq!(inactive.detect().unwrap().provider, "openai");

        let stored_bare = Fixture::custom();
        stored_bare.row(
            "third_party",
            json!({
                "auth": {"OPENAI_API_KEY": SECRET},
                "config": format!("base_url = \"{ENDPOINT}\"\n")
            }),
        );
        assert_eq!(stored_bare.detect().unwrap().endpoint, ENDPOINT);

        let query = Fixture::custom();
        query.install_custom("https://other.example.test/v1?target=other");
        query.fail("error.endpoint.invalid");
        let fragment = Fixture::custom();
        fragment.install_custom("https://other.example.test/v1#fragment");
        fragment.fail("error.endpoint.fragment");
        let auth = Fixture::custom();
        auth.install_custom("https://user:pass@other.example.test/v1");
        auth.fail("error.endpoint.credentials");
    }

    #[test]
    fn official_oauth_binding_without_provider_type_is_accepted_with_strict_checks() {
        const MANAGED_A: &str = "managed-slot-alpha";
        const MANAGED_B: &str = "managed-slot-beta";
        let f = Fixture::official();
        let claims = json!({
            "sub": "subject-oauth",
            "email": "oauth@example.test",
            "https://api.openai.com/auth": {
                "chatgpt_user_id": "user-oauth", "chatgpt_account_id": MAIN
            }
        });
        f.auth(&auth_with(&jwt(&claims), MAIN, "chatgpt"));
        let db = Connection::open(f.device().join("cc-switch.db")).unwrap();
        // Real CC Switch official OAuth metadata: providerType absent, authBinding uses a distinct local accountId.
        db.execute(
            "UPDATE providers SET meta = ?1",
            [json!({
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "codex_oauth",
                    "accountId": MANAGED_A
                }
            })
            .to_string()],
        )
        .unwrap();
        // Missing live auth marker must fail.
        f.fail("error.auth.managedMarker");
        // Matching v3 marker with three independent values succeeds.
        f.write(
            ".cc-switch/codex_managed_oauth_live_auth.json",
            &json!({
                "version": 3, "account_id": MANAGED_A, "chatgpt_account_id": MAIN,
                "user_identity": "sub:subject-oauth"
            })
            .to_string(),
        );
        let env = f.detect().unwrap();
        assert_eq!(env.provider, "openai");
        assert_eq!(env.provider_name.as_deref(), Some("OpenAI"));
        assert_eq!(env.managed_account_id.as_deref(), Some(MANAGED_A));
        assert_eq!(env.login.unwrap().account, MAIN);

        // Two managed accounts sharing the same workspace must NOT substitute for each other.
        f.write(
            ".cc-switch/codex_managed_oauth_live_auth.json",
            &json!({
                "version": 3, "account_id": MANAGED_B, "chatgpt_account_id": MAIN,
                "user_identity": "sub:subject-oauth"
            })
            .to_string(),
        );
        f.fail("error.auth.liveMismatch");

        // Even when authBinding.accountId coincidentally equals the workspace UUID,
        // a marker whose local account_id points to another account must be rejected.
        db.execute(
            "UPDATE providers SET meta = ?1",
            [json!({
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "codex_oauth",
                    "accountId": MAIN
                }
            })
            .to_string()],
        )
        .unwrap();
        f.write(
            ".cc-switch/codex_managed_oauth_live_auth.json",
            &json!({
                "version": 3, "account_id": MANAGED_B, "chatgpt_account_id": MAIN,
                "user_identity": "sub:subject-oauth"
            })
            .to_string(),
        );
        f.fail("error.auth.liveMismatch");

        // Missing v3 marker fields, legacy v1/v2 markers, or wrong user_identity fail.
        db.execute(
            "UPDATE providers SET meta = ?1",
            [json!({
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "codex_oauth",
                    "accountId": MANAGED_A
                }
            })
            .to_string()],
        )
        .unwrap();
        for bad_marker in [
            json!({"version": 3, "chatgpt_account_id": MAIN, "user_identity": "sub:subject-oauth"}),
            json!({"version": 3, "account_id": MANAGED_A, "chatgpt_account_id": MAIN}),
            json!({"version": 3, "account_id": MANAGED_A, "user_identity": "sub:subject-oauth"}),
            json!({"version": 1, "account_id": MANAGED_A, "chatgpt_account_id": MAIN, "user_identity": "sub:subject-oauth"}),
            json!({"version": 2, "account_id": MANAGED_A, "chatgpt_account_id": MAIN, "user_identity": "sub:subject-oauth"}),
            json!({"version": 4, "account_id": MANAGED_A, "chatgpt_account_id": MAIN, "user_identity": "sub:subject-oauth"}),
            json!({"account_id": MANAGED_A, "chatgpt_account_id": MAIN, "user_identity": "sub:subject-oauth"}),
            json!({"version": 3, "account_id": MANAGED_A, "chatgpt_account_id": MAIN, "user_identity": "user-oauth"}),
        ] {
            f.write(
                ".cc-switch/codex_managed_oauth_live_auth.json",
                &bad_marker.to_string(),
            );
            f.fail("error.auth.managedMarker");
        }
        f.write(
            ".cc-switch/codex_managed_oauth_live_auth.json",
            &json!({
                "version": 3, "account_id": MANAGED_A, "chatgpt_account_id": WORK,
                "user_identity": "sub:subject-oauth"
            })
            .to_string(),
        );
        f.fail("error.auth.liveMismatch");
        f.write(
            ".cc-switch/codex_managed_oauth_live_auth.json",
            &json!({
                "version": 3, "account_id": MANAGED_A, "chatgpt_account_id": MAIN,
                "user_identity": "sub:other-subject"
            })
            .to_string(),
        );
        f.fail("error.auth.liveMismatch");

        // Restore matching marker and test invalid / conflicting authBinding metadata.
        f.write(
            ".cc-switch/codex_managed_oauth_live_auth.json",
            &json!({
                "version": 3, "account_id": MANAGED_A, "chatgpt_account_id": MAIN,
                "user_identity": "sub:subject-oauth"
            })
            .to_string(),
        );
        for bad_meta in [
            json!({"authBinding": {"source": "managed_account", "authProvider": "codex_oauth"}}),
            json!({"authBinding": {"source": "managed_account", "authProvider": "codex_oauth", "accountId": "   "}}),
            json!({"authBinding": {"source": "managed_account", "authProvider": "codex_oauth", "accountId": 123}}),
            json!({"authBinding": {"source": "other_source", "authProvider": "codex_oauth", "accountId": MANAGED_A}}),
            json!({"authBinding": {"source": "managed_account", "authProvider": "github_copilot", "accountId": MANAGED_A}}),
            json!({"providerType": "github_copilot", "authBinding": {"source": "managed_account", "authProvider": "codex_oauth", "accountId": MANAGED_A}}),
            json!({"providerType": 42}),
            json!({"authBinding": "invalid"}),
        ] {
            db.execute("UPDATE providers SET meta = ?1", [bad_meta.to_string()])
                .unwrap();
            f.fail("error.provider.authBinding");
        }
        // Valid meta with proxy takeover must still report error.routing.takeover (distinct from authBinding).
        db.execute(
            "UPDATE providers SET meta = ?1",
            [json!({
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "codex_oauth",
                    "accountId": MANAGED_A
                }
            })
            .to_string()],
        )
        .unwrap();
        db.execute(
            "UPDATE proxy_config SET enabled=1 WHERE app_type='codex'",
            [],
        )
        .unwrap();
        f.fail("error.routing.takeover");
        drop(db);

        // Non-official provider with authBinding must still fail with error.provider.managed.
        let relay = Fixture::custom();
        let db = Connection::open(relay.device().join("cc-switch.db")).unwrap();
        db.execute(
            "UPDATE providers SET meta = ?1",
            [json!({
                "authBinding": {
                    "source": "managed_account",
                    "authProvider": "codex_oauth",
                    "accountId": MANAGED_A
                }
            })
            .to_string()],
        )
        .unwrap();
        drop(db);
        relay.fail("error.provider.managed");
    }

    #[test]
    fn provider_name_is_read_sanitized_and_handles_missing_column_and_records() {
        let f = Fixture::custom();
        // Fixture table has no `name` column: detection works and provider_name is None.
        let env = f.detect().unwrap();
        assert_eq!(env.provider_name, None);

        // Add `name` column and populate real name + another inactive row.
        let db = Connection::open(f.device().join("cc-switch.db")).unwrap();
        db.execute("ALTER TABLE providers ADD COLUMN name TEXT", [])
            .unwrap();
        db.execute(
            "UPDATE providers SET name = ?1 WHERE id = 'slot'",
            ["  公司\u{202e}中转站  "],
        )
        .unwrap();
        let inactive_stored = json!({
            "auth": {"OPENAI_API_KEY": SECRET},
            "config": "model_provider = \"custom\"\n[model_providers.custom]\nbase_url = \"https://second.example.test/team/v1\"\n"
        });
        db.execute(
            "INSERT INTO providers VALUES ('second','codex','third_party',0,?1,'{}',0,'备用网关')",
            [inactive_stored.to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO providers VALUES ('bad_local','codex','third_party',0,?1,'{}',0,'本机')",
            [json!({"config": "base_url = \"http://127.0.0.1:8080/v1\""}).to_string()],
        )
        .unwrap();
        drop(db);
        let env = f.detect().unwrap();
        assert_eq!(env.provider_name.as_deref(), Some("公司中转站"));

        let records = provider_records(&f.device());
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].provider_id, "slot");
        assert_eq!(records[0].provider_name.as_deref(), Some("公司中转站"));
        assert_eq!(records[1].provider_id, "second");
        assert_eq!(records[1].provider_name.as_deref(), Some("备用网关"));
        assert_eq!(records[1].endpoint, "https://second.example.test/team/v1");

        // Secret-looking provider names and known credentials are dropped.
        assert_eq!(
            sanitize_provider_name(Some("sk-1234567890abcdef"), &[]),
            None
        );
        assert_eq!(
            sanitize_provider_name(Some("https://user:pass@relay.test/v1"), &[]),
            None
        );
        assert_eq!(sanitize_provider_name(Some("api_key=abc123"), &[]), None);
        assert_eq!(
            sanitize_provider_name(Some("Bearer synthetic-token-value"), &[]),
            None
        );
        assert_eq!(
            sanitize_provider_name(Some(&format!("QA - code:{SECRET}")), &[SECRET]),
            None
        );
        assert_eq!(
            sanitize_provider_name(Some("Relay (sk%2D1234567890abcdef)"), &[]),
            None
        );
        assert_eq!(sanitize_provider_name(Some("   "), &[]), None);
        assert_eq!(
            sanitize_provider_name(Some("Acme Gateway / EU"), &[SECRET]),
            Some("Acme Gateway / EU".into())
        );

        // Endpoint sanitization preserves internal double slashes and redacts known & encoded secrets.
        assert_eq!(
            safe_endpoint_url("https://relay.example.test/team//a/v1", &[SECRET]),
            "https://relay.example.test/team//a/v1"
        );
        assert_eq!(
            safe_endpoint_url("https://relay.example.test/team/a/v1", &[SECRET]),
            "https://relay.example.test/team/a/v1"
        );
        assert_eq!(
            safe_endpoint_url(
                &format!("https://relay.example.test/api/{SECRET}/v1"),
                &[SECRET]
            ),
            "https://relay.example.test/api/•••/v1"
        );
        let encoded = SECRET.replace('-', "%2D");
        assert_eq!(
            safe_endpoint_url(
                &format!("https://relay.example.test/api/{encoded}/v1"),
                &[SECRET]
            ),
            "https://relay.example.test/api/•••/v1"
        );
        assert_eq!(
            safe_endpoint_url(
                "https://relay.example.test/api/sk%2D1234567890abcdef/v1",
                &[]
            ),
            "https://relay.example.test/api/•••/v1"
        );
    }

    #[test]
    fn missing_inputs_are_reported_and_never_created() {
        let settings = Fixture::official();
        fs::remove_file(settings.device().join("settings.json")).unwrap();
        settings.fail("error.cc.settingsUnavailable");
        assert!(!settings.device().join("settings.json").exists());

        let config = Fixture::official();
        fs::remove_file(config.codex().join("config.toml")).unwrap();
        config.fail("error.config.missing");
        assert!(!config.codex().join("config.toml").exists());

        let cc = Fixture::official();
        fs::remove_dir_all(cc.device()).unwrap();
        assert_eq!(
            detect_with_env(&cc.home, None, None, None, None)
                .unwrap_err()
                .to_string(),
            "error.cc.missing"
        );
        assert!(!cc.device().exists());
    }
}
