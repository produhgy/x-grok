mod auth;
mod xai;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::transport::stdio;
use rmcp::{schemars, tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler, ServiceExt};
use serde::Deserialize;
use serde_json::{json, Value};

const TEXT_MODELS: &[&str] = &[
    "grok-4.3",
    "grok-4.5",
    "grok-4.6",
    "grok-4.7",
    "grok-4.20-0309-reasoning",
    "grok-4.20-0309-non-reasoning",
    "grok-4.20-multi-agent-0309",
];
const IMAGE_MODELS: &[&str] = &["grok-imagine-image", "grok-imagine-image-2.0"];
const VIDEO_MODELS: &[&str] = &[
    "grok-imagine-video-1.5-lite",
    "grok-imagine-video-1.5",
    "grok-imagine-video",
];
const ASPECTS: &[&str] = &["1:1", "16:9", "9:16", "4:3", "3:4", "3:2", "2:3", "21:9", "5:2"];

#[derive(Clone)]
struct XGrok {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct XSearchArgs {
    /// Natural-language search. Ask for post URLs when you need sources.
    query: String,
    /// Text model. Default grok-4.3: cheaper and 1M context. Use grok-4.7 for harder synthesis. grok-4.5, grok-4.6, and grok-4.7 cost more and have 500k context.
    #[serde(default)]
    model: Option<String>,
    /// Search only these accounts. Leading @ is optional. Maximum 10. Do not combine with excluded_x_handles.
    #[serde(default)]
    allowed_x_handles: Vec<String>,
    /// Skip these accounts. Leading @ is optional. Maximum 10.
    #[serde(default)]
    excluded_x_handles: Vec<String>,
    /// Inclusive start date, YYYY-MM-DD.
    #[serde(default)]
    from_date: Option<String>,
    /// End date, YYYY-MM-DD.
    #[serde(default)]
    to_date: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ImageArgs {
    /// What the image should show. For game reference art, describe subject, style, camera, and lighting.
    prompt: String,
    /// grok-imagine-image is $0.02 and good for drafts. grok-imagine-image-2.0 is the better final model at $0.04 for low 1k. Default grok-imagine-image-2.0.
    #[serde(default)]
    model: Option<String>,
    /// Image 2.0 only: low or medium. Default low.
    #[serde(default)]
    quality: Option<String>,
    /// Image 2.0 only: 1k, 1.5k, or 2k. Default 1k. Higher resolutions cost more.
    #[serde(default)]
    resolution: Option<String>,
    /// Optional aspect ratio: 1:1, 16:9, 9:16, 4:3, 3:4, 3:2, 2:3, 21:9, or 5:2.
    #[serde(default)]
    aspect_ratio: Option<String>,
    /// How many images, 1 to 4. Default 1.
    #[serde(default)]
    n: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct EditImageArgs {
    /// The change to make. The source image stays the subject.
    prompt: String,
    /// HTTPS URL of the source image.
    image_url: String,
    /// Default grok-imagine-image-2.0. grok-imagine-image is the cheaper editor.
    #[serde(default)]
    model: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct VideoArgs {
    /// Shot description: subject, motion, camera, and sound.
    prompt: String,
    /// grok-imagine-video-1.5-lite is the cheap default for a simple clip. grok-imagine-video-1.5 is native 1080p with reference images and voices. grok-imagine-video is the older 720p model and the one that edits or extends an existing clip; this tool only generates a new clip.
    #[serde(default)]
    model: Option<String>,
    /// Length in seconds, 1 to 15. Default 5. You pay per second.
    #[serde(default)]
    duration: Option<u32>,
    /// 480p, 720p, or 1080p. Default 720p. On the lite model, 1080p is upscaled from 720p and costs much more.
    #[serde(default)]
    resolution: Option<String>,
    /// Optional aspect ratio. Ignored when image_url is set, because the clip matches the still.
    #[serde(default)]
    aspect_ratio: Option<String>,
    /// Optional HTTPS image used as the first frame.
    #[serde(default)]
    image_url: Option<String>,
}

#[tool_router]
impl XGrok {
    #[tool(
        description = "Search recent public posts on X with the user's X Subscription login. Plus at $8 a month is enough. Returns a short answer plus post citations. Defaults to grok-4.3. This reads public posts; it does not post, like, or send messages."
    )]
    async fn x_search(&self, Parameters(args): Parameters<XSearchArgs>) -> Result<CallToolResult, McpError> {
        let query = args.query.trim().to_string();
        if query.is_empty() {
            return Err(McpError::invalid_params("query is required", None));
        }
        let model = args.model.unwrap_or_else(|| "grok-4.3".to_string());
        if let Err(message) = known(&model, TEXT_MODELS, "text model") {
            return Ok(fail(message));
        }
        let allowed = handles(&args.allowed_x_handles);
        let excluded = handles(&args.excluded_x_handles);
        if !allowed.is_empty() && !excluded.is_empty() {
            return Err(McpError::invalid_params(
                "allowed_x_handles and excluded_x_handles cannot be combined",
                None,
            ));
        }
        if allowed.len() > 10 || excluded.len() > 10 {
            return Err(McpError::invalid_params("a handle list can contain at most 10 accounts", None));
        }
        if let Some(message) = check_date(args.from_date.as_deref(), "from_date")
            .err()
            .or(check_date(args.to_date.as_deref(), "to_date").err())
        {
            return Err(McpError::invalid_params(message, None));
        }

        let body = match xai::x_search(
            &self.http,
            &model,
            &query,
            &allowed,
            &excluded,
            args.from_date.as_deref(),
            args.to_date.as_deref(),
        )
        .await
        {
            Ok(body) => body,
            Err(error) => return Ok(fail(error)),
        };
        let (top, inline) = xai::citations(&body);
        let usage = body.pointer("/usage/server_side_tool_usage_details").cloned().unwrap_or(Value::Null);
        let preview: String = xai::answer_text(&body).chars().take(4000).collect();
        let result = json!({
            "model": model,
            "x_search_calls": usage.get("x_search_calls").and_then(Value::as_u64).unwrap_or(0),
            "x_posts_fetched": usage.get("x_posts_fetched").and_then(Value::as_u64).unwrap_or(0),
            "citations": top.into_iter().chain(inline).take(12).collect::<Vec<_>>(),
            "answer": preview
        });
        Ok(ok(result.to_string()))
    }

    #[tool(
        description = "Generate a still image with Grok for concept and reference art. Saves the files under the connector outputs folder and returns their paths and URLs. Default is grok-imagine-image-2.0 at low quality and 1k, about $0.04. Use grok-imagine-image when a $0.02 draft is enough."
    )]
    async fn generate_image(&self, Parameters(args): Parameters<ImageArgs>) -> Result<CallToolResult, McpError> {
        let prompt = args.prompt.trim().to_string();
        if prompt.is_empty() {
            return Err(McpError::invalid_params("prompt is required", None));
        }
        let model = args.model.unwrap_or_else(|| "grok-imagine-image-2.0".to_string());
        if let Err(message) = known(&model, IMAGE_MODELS, "image model") {
            return Ok(fail(message));
        }
        let n = args.n.unwrap_or(1).clamp(1, 4);
        let quality = args.quality.unwrap_or_else(|| "low".to_string());
        let resolution = args.resolution.unwrap_or_else(|| "1k".to_string());
        if model == "grok-imagine-image-2.0" {
            if quality != "low" && quality != "medium" {
                return Err(McpError::invalid_params("quality must be low or medium", None));
            }
            if !matches!(resolution.as_str(), "1k" | "1.5k" | "2k") {
                return Err(McpError::invalid_params("resolution must be 1k, 1.5k, or 2k", None));
            }
        }
        if let Some(message) = check_aspect(args.aspect_ratio.as_deref()) {
            return Err(McpError::invalid_params(message, None));
        }

        let mut body = json!({
            "model": model,
            "prompt": prompt,
            "n": n,
            "response_format": "url"
        });
        if model == "grok-imagine-image-2.0" {
            body["quality"] = json!(quality);
            body["resolution"] = json!(resolution);
        }
        if let Some(aspect) = args.aspect_ratio.as_deref() {
            body["aspect_ratio"] = json!(aspect);
        }
        let response = match xai::generate_image(&self.http, body).await {
            Ok(response) => response,
            Err(error) => return Ok(fail(error)),
        };
        let saved = match save_images(&self.http, &xai::image_urls(&response), "image").await {
            Ok(saved) => saved,
            Err(error) => return Ok(fail(error)),
        };
        let estimate = if model == "grok-imagine-image" {
            format!("about ${:.2}", 0.02 * n as f64)
        } else {
            format!("about ${:.2}", image2_price(&quality, &resolution) * n as f64)
        };
        Ok(ok(json!({
            "model": model,
            "count": saved.len(),
            "estimated_cost": estimate,
            "images": saved
        })
        .to_string()))
    }

    #[tool(
        description = "Edit an existing image from an HTTPS URL. Use this to revise game reference art. Default model is grok-imagine-image-2.0. An edit is billed for the source image and the new image."
    )]
    async fn edit_image(&self, Parameters(args): Parameters<EditImageArgs>) -> Result<CallToolResult, McpError> {
        let prompt = args.prompt.trim().to_string();
        if prompt.is_empty() {
            return Err(McpError::invalid_params("prompt is required", None));
        }
        if let Err(message) = https_url(&args.image_url) {
            return Err(McpError::invalid_params(message, None));
        }
        let model = args.model.unwrap_or_else(|| "grok-imagine-image-2.0".to_string());
        if let Err(message) = known(&model, IMAGE_MODELS, "image model") {
            return Ok(fail(message));
        }
        let response = match xai::edit_image(
            &self.http,
            json!({
                "model": model,
                "prompt": prompt,
                "image": { "url": args.image_url, "type": "image_url" },
                "response_format": "url"
            }),
        )
        .await
        {
            Ok(response) => response,
            Err(error) => return Ok(fail(error)),
        };
        let saved = match save_images(&self.http, &xai::image_urls(&response), "edit").await {
            Ok(saved) => saved,
            Err(error) => return Ok(fail(error)),
        };
        Ok(ok(json!({ "model": model, "images": saved }).to_string()))
    }

    #[tool(
        description = "Generate a short Grok video and return its URL. Default is grok-imagine-video-1.5-lite at 720p for 5 seconds, about $0.15. Use grok-imagine-video-1.5 when the shot needs native 1080p. Use a still image_url to animate reference art. This does not edit or extend an existing video."
    )]
    async fn generate_video(&self, Parameters(args): Parameters<VideoArgs>) -> Result<CallToolResult, McpError> {
        let prompt = args.prompt.trim().to_string();
        if prompt.is_empty() {
            return Err(McpError::invalid_params("prompt is required", None));
        }
        let model = args.model.unwrap_or_else(|| "grok-imagine-video-1.5-lite".to_string());
        if let Err(message) = known(&model, VIDEO_MODELS, "video model") {
            return Ok(fail(message));
        }
        let duration = args.duration.unwrap_or(5).clamp(1, 15);
        let resolution = args.resolution.unwrap_or_else(|| "720p".to_string());
        if !matches!(resolution.as_str(), "480p" | "720p" | "1080p") {
            return Err(McpError::invalid_params("resolution must be 480p, 720p, or 1080p", None));
        }
        if model == "grok-imagine-video" && resolution == "1080p" {
            return Err(McpError::invalid_params(
                "grok-imagine-video stops at 720p. Use grok-imagine-video-1.5 for native 1080p.",
                None,
            ));
        }
        if let Some(message) = check_aspect(args.aspect_ratio.as_deref()) {
            return Err(McpError::invalid_params(message, None));
        }
        if let Some(url) = args.image_url.as_deref() {
            if let Err(message) = https_url(url) {
                return Err(McpError::invalid_params(message, None));
            }
        }

        let mut body = json!({
            "model": model,
            "prompt": prompt,
            "duration": duration,
            "resolution": resolution
        });
        if let Some(aspect) = args.aspect_ratio.as_deref() {
            body["aspect_ratio"] = json!(aspect);
        }
        if let Some(url) = args.image_url.as_deref() {
            body["image"] = json!({ "url": url });
        }
        let url = match xai::generate_video(&self.http, body).await {
            Ok(url) => url,
            Err(error) => return Ok(fail(error)),
        };
        Ok(ok(json!({
            "model": model,
            "duration_seconds": duration,
            "resolution": resolution,
            "estimated_cost": format!("about ${:.2}", video_rate(&model, &resolution) * duration as f64),
            "video_url": url
        })
        .to_string()))
    }

    #[tool(description = "List the Grok models this X login can call, with the text and image prices returned by xAI.")]
    async fn list_models(&self) -> Result<CallToolResult, McpError> {
        let body = match xai::list_models(&self.http).await {
            Ok(body) => body,
            Err(error) => return Ok(fail(error)),
        };
        let mut lines = Vec::new();
        let models = body.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
        for model in models {
            let id = model.get("id").and_then(Value::as_str).unwrap_or("");
            if let Some(input) = model.get("prompt_text_token_price").and_then(Value::as_u64) {
                let cached = model.get("cached_prompt_text_token_price").and_then(Value::as_u64).unwrap_or(0);
                let output = model.get("completion_text_token_price").and_then(Value::as_u64).unwrap_or(0);
                lines.push(format!(
                    "{id}: input ${:.2} / cached ${:.2} / output ${:.2} per million tokens",
                    usd_per_million(input),
                    usd_per_million(cached),
                    usd_per_million(output)
                ));
            } else if let Some(price) = model.get("image_price").and_then(Value::as_u64) {
                let mut line = format!("{id}: ${:.2} per image", price as f64 / 10_000_000_000.0);
                if let Some(tiers) = model.get("pricing").and_then(Value::as_array) {
                    let details: Vec<String> = tiers
                        .iter()
                        .filter_map(|tier| {
                            let quality = tier.get("quality")?.as_str()?;
                            let resolution = tier.get("resolution")?.as_str()?;
                            let price = tier.get("price_per_image")?.as_u64()?;
                            Some(format!("{quality} {resolution} ${:.2}", price as f64 / 10_000_000_000.0))
                        })
                        .collect();
                    if !details.is_empty() {
                        line.push_str(&format!(" ({})", details.join(", ")));
                    }
                }
                lines.push(line);
            } else {
                let price = match id {
                    "grok-imagine-video-1.5-lite" => "480p $0.02, 720p $0.03, 1080p $0.14 per second",
                    "grok-imagine-video-1.5" => "480p $0.08, 720p $0.14, 1080p $0.25 per second",
                    "grok-imagine-video" => "480p $0.05, 720p $0.07 per second, no 1080p",
                    _ => "no price field on the model object",
                };
                lines.push(format!("{id}: {price}"));
            }
        }
        Ok(ok(lines.join("\n")))
    }

    #[tool(description = "Operating guide for this server: what each tool does, which model to pick, and what costs money. Call this before the first image or video request.")]
    async fn guide(&self) -> Result<CallToolResult, McpError> {
        Ok(ok(include_str!("../README.md").to_string()))
    }
}

#[tool_handler(
    name = "x-grok",
    version = "0.1.0",
    instructions = "Tools for public X search, image generation, image edits, and short videos. The X Subscription Plus plan at $8 a month is enough. Call guide for the full reference. Use x_search with grok-4.3 unless the question needs grok-4.7. Use grok-imagine-image for cheap drafts and grok-imagine-image-2.0 for final reference art. Use grok-imagine-video-1.5-lite only when the user asked for motion. Never post, like, or message on X. A search answer is not proof that a post was created."
)]
impl ServerHandler for XGrok {}

fn ok(text: String) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text)])
}

fn fail(text: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text)])
}

fn known(model: &str, allowed: &[&str], label: &str) -> Result<(), String> {
    if allowed.contains(&model) {
        Ok(())
    } else {
        Err(format!("Unknown {label} `{model}`. Choose one of: {}", allowed.join(", ")))
    }
}

fn handles(values: &[String]) -> Vec<String> {
    values
        .iter()
        .map(|value| value.trim().trim_start_matches('@').to_string())
        .filter(|value| !value.is_empty())
        .collect()
}

fn check_date(value: Option<&str>, name: &str) -> Result<(), String> {
    let Some(value) = value else {
        return Ok(());
    };
    let bytes = value.as_bytes();
    let ok = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes.iter().enumerate().all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(format!("{name} must be YYYY-MM-DD"))
    }
}

fn check_aspect(value: Option<&str>) -> Option<String> {
    let value = value?;
    if ASPECTS.contains(&value) {
        None
    } else {
        Some(format!("aspect_ratio must be one of: {}", ASPECTS.join(", ")))
    }
}

fn https_url(value: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(value).map_err(|_| "image_url must be an HTTPS URL".to_string())?;
    if parsed.scheme() == "https" {
        Ok(())
    } else {
        Err("image_url must start with https://".to_string())
    }
}

fn usd_per_million(raw: u64) -> f64 {
    raw as f64 / 10_000.0
}

fn image2_price(quality: &str, resolution: &str) -> f64 {
    match (quality, resolution) {
        ("low", "1k") => 0.04,
        ("low", "1.5k") => 0.05,
        ("low", "2k") => 0.06,
        ("medium", "1k") => 0.06,
        ("medium", "1.5k") => 0.07,
        ("medium", "2k") => 0.08,
        _ => 0.04,
    }
}

fn video_rate(model: &str, resolution: &str) -> f64 {
    match (model, resolution) {
        ("grok-imagine-video-1.5-lite", "480p") => 0.02,
        ("grok-imagine-video-1.5-lite", "720p") => 0.03,
        ("grok-imagine-video-1.5-lite", "1080p") => 0.14,
        ("grok-imagine-video-1.5", "480p") => 0.08,
        ("grok-imagine-video-1.5", "720p") => 0.14,
        ("grok-imagine-video-1.5", "1080p") => 0.25,
        ("grok-imagine-video", "480p") => 0.05,
        ("grok-imagine-video", "720p") => 0.07,
        _ => 0.0,
    }
}

async fn save_images(client: &reqwest::Client, urls: &[String], prefix: &str) -> Result<Vec<Value>, String> {
    if urls.is_empty() {
        return Err("xAI returned no image URLs. The response may have used a format this connector does not save.".to_string());
    }
    let dir = auth::output_dir();
    tokio::fs::create_dir_all(&dir).await.map_err(|error| error.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let mut saved = Vec::new();
    for (index, url) in urls.iter().enumerate() {
        let response = client
            .get(url)
            .send()
            .await
            .map_err(|error| format!("Could not download image: {error}"))?;
        if !response.status().is_success() {
            saved.push(json!({ "url": url, "saved_path": null }));
            continue;
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_string();
        let bytes = response.bytes().await.map_err(|error| error.to_string())?;
        if bytes.len() > 25_000_000 {
            saved.push(json!({ "url": url, "saved_path": null, "note": "image was larger than 25MB and was not saved" }));
            continue;
        }
        let extension = if content_type.contains("jpeg") {
            "jpg"
        } else if content_type.contains("webp") {
            "webp"
        } else {
            "png"
        };
        let path: PathBuf = dir.join(format!("{prefix}-{stamp}-{index}.{extension}"));
        tokio::fs::write(&path, &bytes).await.map_err(|error| error.to_string())?;
        saved.push(json!({ "url": url, "saved_path": path.display().to_string() }));
    }
    Ok(saved)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let http = reqwest::Client::builder()
        .user_agent("x-grok-mcp/0.1")
        .timeout(std::time::Duration::from_secs(180))
        .build()?;
    match std::env::args().nth(1).as_deref() {
        Some("login") => {
            auth::login(&http).await.map_err(|error| -> Box<dyn std::error::Error> { error.into() })?;
            Ok(())
        }
        Some(other) => Err(format!("Unknown command `{other}`. Run with no arguments to serve MCP, or `login`.").into()),
        None => {
            let server = XGrok { http };
            let running = server.serve(stdio()).await?;
            running.waiting().await?;
            Ok(())
        }
    }
}
