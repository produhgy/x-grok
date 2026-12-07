use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
const SCOPE: &str = "openid profile email offline_access grok-cli:access api:access";
const ISSUER: &str = "https://auth.x.ai";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

#[derive(Debug, Deserialize, Serialize)]
pub struct Discovery {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obtained_at: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
struct AuthFile {
    version: u8,
    provider: String,
    client_id: String,
    discovery: Discovery,
    tokens: Tokens,
}

pub fn home() -> PathBuf {
    env::var("X_GROK_HOME")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

pub fn auth_path() -> PathBuf {
    home().join("auth.json")
}

pub fn output_dir() -> PathBuf {
    home().join("outputs")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

pub fn redact(input: &str) -> String {
    let mut out = input.to_string();
    for key in ["access_token", "refresh_token", "id_token", "device_code"] {
        let needle = format!("\"{key}\"");
        let mut search_from = 0;
        while let Some(rel) = out[search_from..].find(&needle) {
            let key_at = search_from + rel;
            let after_key = key_at + needle.len();
            let Some(colon) = out[after_key..].find(':') else {
                break;
            };
            let value_from = after_key + colon + 1;
            let Some(open) = out[value_from..].find('"') else {
                break;
            };
            let quote_at = value_from + open;
            let Some(close) = out[quote_at + 1..].find('"') else {
                break;
            };
            let end = quote_at + 1 + close;
            out.replace_range(quote_at + 1..end, "[redacted]");
            search_from = quote_at + "[redacted]".len() + 2;
        }
    }
    out.chars().take(800).collect()
}

fn assert_xai(url: &str, field: &str) -> Result<String, String> {
    let parsed = reqwest::Url::parse(url).map_err(|_| format!("Discovery returned a bad {field}"))?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if parsed.scheme() != "https" || !(host == "x.ai" || host.ends_with(".x.ai")) {
        return Err(format!("Refusing non-xAI {field}: {url}"));
    }
    Ok(parsed.to_string().trim_end_matches('/').to_string())
}

pub fn jwt_exp(token: &str) -> Option<u64> {
    let part = token.split('.').nth(1)?;
    let mut padded = part.replace('-', "+").replace('_', "/");
    while padded.len() % 4 != 0 {
        padded.push('=');
    }
    let bytes = base64_decode(&padded)?;
    let json: Value = serde_json::from_slice(&bytes).ok()?;
    json.get("exp")
        .and_then(Value::as_u64)
        .or_else(|| json.get("exp").and_then(Value::as_i64).map(|n| n as u64))
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 128] = &{
        let mut table = [255u8; 128];
        let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut index = 0;
        while index < alphabet.len() {
            table[alphabet[index] as usize] = index as u8;
            index += 1;
        }
        table
    };
    let cleaned: Vec<u8> = input.bytes().filter(|byte| *byte != b'=').collect();
    let mut out = Vec::with_capacity(cleaned.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits = 0;
    for byte in cleaned {
        if byte >= 128 || TABLE[byte as usize] == 255 {
            return None;
        }
        buf = (buf << 6) | TABLE[byte as usize] as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn load_auth() -> Result<AuthFile, String> {
    let text = fs::read_to_string(auth_path()).map_err(|_| {
        format!(
            "Not logged in. Run `x-grok-mcp login` once. Expected tokens at {}",
            auth_path().display()
        )
    })?;
    serde_json::from_str(&text).map_err(|error| format!("Cannot read auth.json: {error}"))
}

fn save_auth(discovery: &Discovery, tokens: Tokens) -> Result<(), String> {
    let payload = AuthFile {
        version: 1,
        provider: "xai-oauth".to_string(),
        client_id: CLIENT_ID.to_string(),
        discovery: Discovery {
            authorization_endpoint: discovery.authorization_endpoint.clone(),
            token_endpoint: discovery.token_endpoint.clone(),
        },
        tokens,
    };
    let text = serde_json::to_string_pretty(&payload).map_err(|error| error.to_string())?;
    fs::write(auth_path(), format!("{text}\n")).map_err(|error| error.to_string())
}

fn form_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn form_body(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", form_encode(key), form_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn tokens_from_json(json: &Value, fallback_refresh: &str) -> Result<Tokens, String> {
    let access_token = json.get("access_token").and_then(Value::as_str).unwrap_or("").to_string();
    let refresh_token = json
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback_refresh)
        .to_string();
    if access_token.is_empty() || refresh_token.is_empty() {
        return Err("Token response omitted an access or refresh token".to_string());
    }
    Ok(Tokens {
        access_token,
        refresh_token,
        id_token: json.get("id_token").and_then(Value::as_str).map(str::to_string),
        token_type: json
            .get("token_type")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or(Some("Bearer".to_string())),
        expires_in: json.get("expires_in").and_then(Value::as_u64),
        scope: json.get("scope").and_then(Value::as_str).map(str::to_string),
        obtained_at: Some(now_secs().to_string()),
    })
}

fn token_is_fresh(token: &str) -> bool {
    jwt_exp(token).map(|exp| exp > now_secs() + 120).unwrap_or(false)
}

fn auth_gate() -> &'static tokio::sync::Mutex<()> {
    static GATE: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    GATE.get_or_init(|| tokio::sync::Mutex::new(()))
}

pub async fn bearer(client: &reqwest::Client, force_refresh: bool) -> Result<String, String> {
    let _guard = auth_gate().lock().await;
    let auth = load_auth()?;
    if !force_refresh && token_is_fresh(&auth.tokens.access_token) {
        return Ok(auth.tokens.access_token);
    }
    if force_refresh && token_is_fresh(&auth.tokens.access_token) {
        if let Some(obtained) = auth.tokens.obtained_at.as_deref().and_then(|value| value.parse::<u64>().ok()) {
            if now_secs().saturating_sub(obtained) < 20 {
                return Ok(auth.tokens.access_token);
            }
        }
    }
    refresh(client, &auth).await
}

async fn refresh(client: &reqwest::Client, auth: &AuthFile) -> Result<String, String> {
    let endpoint = assert_xai(&auth.discovery.token_endpoint, "token endpoint")?;
    let response = client
        .post(endpoint)
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_body(&[
            ("grant_type", "refresh_token"),
            ("client_id", CLIENT_ID),
            ("refresh_token", auth.tokens.refresh_token.as_str()),
        ]))
        .send()
        .await
        .map_err(|error| format!("Token refresh failed: {error}"))?;
    let status = response.status();
    let text = response.text().await.map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(format!(
            "Token refresh failed (HTTP {status}): {}. Run `x-grok-mcp login` again.",
            redact(&text)
        ));
    }
    let json: Value = serde_json::from_str(&text).map_err(|_| "Token refresh was not JSON".to_string())?;
    let tokens = tokens_from_json(&json, &auth.tokens.refresh_token)?;
    let access_token = tokens.access_token.clone();
    save_auth(&auth.discovery, tokens)?;
    Ok(access_token)
}

async fn discover(client: &reqwest::Client) -> Result<Discovery, String> {
    let response = client
        .get(format!("{ISSUER}/.well-known/openid-configuration"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|error| format!("OIDC discovery failed: {error}"))?;
    let status = response.status();
    let text = response.text().await.map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(format!("OIDC discovery failed (HTTP {status}): {}", redact(&text)));
    }
    let json: Value = serde_json::from_str(&text).map_err(|_| "OIDC discovery was not JSON".to_string())?;
    let authorization_endpoint = json
        .get("authorization_endpoint")
        .and_then(Value::as_str)
        .ok_or_else(|| "Discovery missing authorization_endpoint".to_string())?;
    let token_endpoint = json
        .get("token_endpoint")
        .and_then(Value::as_str)
        .ok_or_else(|| "Discovery missing token_endpoint".to_string())?;
    Ok(Discovery {
        authorization_endpoint: assert_xai(authorization_endpoint, "authorization endpoint")?,
        token_endpoint: assert_xai(token_endpoint, "token endpoint")?,
    })
}

pub async fn login(client: &reqwest::Client) -> Result<(), String> {
    let discovery = discover(client).await?;
    let response = client
        .post(format!("{ISSUER}/oauth2/device/code"))
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(form_body(&[("client_id", CLIENT_ID), ("scope", SCOPE)]))
        .send()
        .await
        .map_err(|error| format!("Device code request failed: {error}"))?;
    let status = response.status();
    let text = response.text().await.map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(format!("Device code request failed (HTTP {status}): {}", redact(&text)));
    }
    let device: Value = serde_json::from_str(&text).map_err(|_| "Device code response was not JSON".to_string())?;
    let device_code = required_str(&device, "device_code")?;
    let user_code = required_str(&device, "user_code")?;
    let verification_uri = required_str(&device, "verification_uri")?;
    let expires_in = device.get("expires_in").and_then(Value::as_u64).unwrap_or(0);
    let mut interval = device.get("interval").and_then(Value::as_u64).unwrap_or(5).max(1);
    if expires_in == 0 {
        return Err("Device code response missing expires_in".to_string());
    }
    let verification_url = device
        .get("verification_uri_complete")
        .and_then(Value::as_str)
        .unwrap_or(&verification_uri)
        .to_string();
    println!("LOGIN_URL: {verification_url}");
    println!("USER_CODE: {user_code}");
    let _ = Command::new("cmd").args(["/c", "start", "", &verification_url]).spawn();
    println!("Opened the xAI verification page. Approve it with the X account on The X Subscription. Plus at $8 a month is enough.");
    println!("Waiting for approval...");

    let deadline = now_secs() + expires_in;
    loop {
        if now_secs() >= deadline {
            return Err("Timed out waiting for xAI approval.".to_string());
        }
        tokio::time::sleep(Duration::from_secs(interval)).await;
        let token_response = client
            .post(&discovery.token_endpoint)
            .header("Accept", "application/json")
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(form_body(&[
                ("grant_type", DEVICE_GRANT),
                ("client_id", CLIENT_ID),
                ("device_code", device_code.as_str()),
            ]))
            .send()
            .await
            .map_err(|error| format!("Token poll failed: {error}"))?;
        let token_status = token_response.status();
        let token_text = token_response.text().await.map_err(|error| error.to_string())?;
        let token_json: Value = serde_json::from_str(&token_text).unwrap_or(Value::Null);
        if token_status.as_u16() == 200 {
            let tokens = tokens_from_json(&token_json, "")?;
            let exp = jwt_exp(&tokens.access_token)
                .map(|secs| secs.to_string())
                .unwrap_or_else(|| "unknown".to_string());
            save_auth(&discovery, tokens)?;
            println!("LOGIN_OK expires_at_unix={exp}");
            println!("Saved {}", auth_path().display());
            return Ok(());
        }
        let error = token_json.get("error").and_then(Value::as_str).unwrap_or("");
        if error == "authorization_pending" {
            continue;
        }
        if error == "slow_down" {
            interval = (interval + 1).min(30);
            continue;
        }
        let detail = token_json
            .get("error_description")
            .and_then(Value::as_str)
            .unwrap_or(if error.is_empty() { token_text.as_str() } else { error });
        return Err(format!("Token poll failed (HTTP {token_status}): {}", redact(detail)));
    }
}

fn required_str(value: &Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("Device code response missing {key}"))
}
