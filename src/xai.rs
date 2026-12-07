use std::time::Duration;

use serde_json::{json, Value};

use crate::auth::{self, redact};

const API: &str = "https://api.x.ai";

pub async fn authed_json(
    client: &reqwest::Client,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, String> {
    let token = auth::bearer(client, false).await?;
    let first = send(client, method.clone(), path, body.as_ref(), &token).await?;
    if first.status == 401 {
        let token = auth::bearer(client, true).await?;
        let second = send(client, method, path, body.as_ref(), &token).await?;
        return finish(second);
    }
    finish(first)
}

struct RawResponse {
    status: u16,
    text: String,
}

async fn send(
    client: &reqwest::Client,
    method: reqwest::Method,
    path: &str,
    body: Option<&Value>,
    token: &str,
) -> Result<RawResponse, String> {
    let url = format!("{API}{path}");
    let mut request = client
        .request(method, &url)
        .bearer_auth(token)
        .header("Accept", "application/json");
    if let Some(body) = body {
        request = request.json(body);
    }
    let response = request.send().await.map_err(|error| format!("Request to {path} failed: {error}"))?;
    let status = response.status().as_u16();
    let text = response.text().await.map_err(|error| error.to_string())?;
    Ok(RawResponse { status, text })
}

fn finish(response: RawResponse) -> Result<Value, String> {
    if !(200..300).contains(&response.status) {
        return Err(format!("xAI HTTP {}: {}", response.status, redact(&response.text)));
    }
    serde_json::from_str(&response.text).map_err(|_| "xAI response was not JSON".to_string())
}

pub fn answer_text(body: &Value) -> String {
    if let Some(text) = body.get("output_text").and_then(Value::as_str) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let mut parts = Vec::new();
    for item in body.get("output").and_then(Value::as_array).into_iter().flatten() {
        if item.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        for content in item.get("content").and_then(Value::as_array).into_iter().flatten() {
            let kind = content.get("type").and_then(Value::as_str).unwrap_or("");
            if kind == "output_text" || kind == "text" {
                if let Some(text) = content.get("text").and_then(Value::as_str) {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_string());
                    }
                }
            }
        }
    }
    parts.join("\n\n")
}

pub fn citations(body: &Value) -> (Vec<String>, Vec<String>) {
    let mut inline = Vec::new();
    for item in body.get("output").and_then(Value::as_array).into_iter().flatten() {
        if item.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        for content in item.get("content").and_then(Value::as_array).into_iter().flatten() {
            for annotation in content.get("annotations").and_then(Value::as_array).into_iter().flatten() {
                if annotation.get("type").and_then(Value::as_str) == Some("url_citation") {
                    if let Some(url) = annotation.get("url").and_then(Value::as_str) {
                        if !inline.contains(&url.to_string()) {
                            inline.push(url.to_string());
                        }
                    }
                }
            }
        }
    }
    let top = body
        .get("citations")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    (top, inline)
}

pub async fn x_search(
    client: &reqwest::Client,
    model: &str,
    query: &str,
    allowed: &[String],
    excluded: &[String],
    from_date: Option<&str>,
    to_date: Option<&str>,
) -> Result<Value, String> {
    let mut tool = json!({ "type": "x_search" });
    if !allowed.is_empty() {
        tool["allowed_x_handles"] = json!(allowed);
    }
    if !excluded.is_empty() {
        tool["excluded_x_handles"] = json!(excluded);
    }
    if let Some(from_date) = from_date {
        tool["from_date"] = json!(from_date);
    }
    if let Some(to_date) = to_date {
        tool["to_date"] = json!(to_date);
    }
    authed_json(
        client,
        reqwest::Method::POST,
        "/v1/responses",
        Some(json!({
            "model": model,
            "input": [{ "role": "user", "content": query }],
            "tools": [tool],
            "store": false
        })),
    )
    .await
}

pub async fn generate_image(client: &reqwest::Client, body: Value) -> Result<Value, String> {
    authed_json(client, reqwest::Method::POST, "/v1/images/generations", Some(body)).await
}

pub async fn edit_image(client: &reqwest::Client, body: Value) -> Result<Value, String> {
    authed_json(client, reqwest::Method::POST, "/v1/images/edits", Some(body)).await
}

pub async fn generate_video(client: &reqwest::Client, body: Value) -> Result<String, String> {
    let started = authed_json(client, reqwest::Method::POST, "/v1/videos/generations", Some(body)).await?;
    let request_id = started
        .get("request_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Video start response had no request_id: {}", redact(&started.to_string())))?
        .to_string();
    let deadline = std::time::Instant::now() + Duration::from_secs(360);
    loop {
        if std::time::Instant::now() >= deadline {
            return Err(format!("Video request {request_id} did not finish within 6 minutes."));
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
        let status_body = authed_json(
            client,
            reqwest::Method::GET,
            &format!("/v1/videos/{request_id}"),
            None,
        )
        .await?;
        let status = status_body.get("status").and_then(Value::as_str).unwrap_or("");
        if status == "done" || status == "completed" || status == "succeeded" {
            return video_url(&status_body).ok_or_else(|| {
                format!("Video finished without a url: {}", redact(&status_body.to_string()))
            });
        }
        if status == "failed" || status == "expired" {
            return Err(format!("Video request {status}: {}", redact(&status_body.to_string())));
        }
    }
}

fn video_url(body: &Value) -> Option<String> {
    body.pointer("/video/url")
        .and_then(Value::as_str)
        .or_else(|| body.get("url").and_then(Value::as_str))
        .filter(|url| url.starts_with("https://"))
        .map(str::to_string)
}

pub fn image_urls(body: &Value) -> Vec<String> {
    let mut urls = Vec::new();
    for item in body.get("data").and_then(Value::as_array).into_iter().flatten() {
        if let Some(url) = item.get("url").and_then(Value::as_str) {
            if url.starts_with("https://") {
                urls.push(url.to_string());
            }
        }
    }
    urls
}

pub async fn list_models(client: &reqwest::Client) -> Result<Value, String> {
    authed_json(client, reqwest::Method::GET, "/v1/models", None).await
}
