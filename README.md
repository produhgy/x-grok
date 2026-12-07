# x-grok

MCP server for [The X Subscription](https://grok.com/help/the-x-subscription/overview). It searches public posts on X, generates and edits still images, and generates short videos. There is no API key. The login is a device-code OAuth flow, and the tokens stay on the machine that logged in.

Plus, the $8 a month plan, is enough. Premium, Super, and Ultra work too. An older X Premium or SuperGrok login still works if that account has not moved to the unified subscription.

It does not post, reply, like, follow, or send messages.

## Start here

Call `guide` if you need this page again from inside the server. The tool schemas already describe every argument. These are the rules that matter before the first paid call:

- `x_search` reads public posts. Use it freely when the user wants current discussion on X.
- `generate_image` and `edit_image` spend money. Use `grok-imagine-image` ($0.02) for drafts and `grok-imagine-image-2.0` for finished reference art.
- `generate_video` spends more, by the second. Generate a clip only when the user asked for motion.
- Default text search to `grok-4.3`. Use `grok-4.7` when the question is hard enough to justify about twice the price and a smaller context window.
- A search answer is not proof that anyone posted, liked, or deleted anything.
- Prices below were checked against the API in December 2026. Call `list_models` if you need the live list.

## Tools

| Tool | What it does | Default | Spends money |
|---|---|---|---|
| `guide` | Returns this document |  | No |
| `list_models` | Lists models this login can call, with prices |  | No |
| `x_search` | Searches public X posts and returns an answer plus citations | `grok-4.3` | A text response |
| `generate_image` | Makes stills and saves them under `outputs/` | `grok-imagine-image-2.0`, low, 1k | Per image |
| `edit_image` | Revises an existing image from an HTTPS URL | `grok-imagine-image-2.0` | Source plus new image |
| `generate_video` | Makes a new clip and returns its URL | lite, 720p, 5 seconds | Per second |

### `x_search`

Search current public posts, profiles, and threads. Grok runs the search and answers with citations.

| Argument | Required | Notes |
|---|---|---|
| `query` | yes | Natural language. Ask for post URLs when you need sources. |
| `model` | no | One of `grok-4.3`, `grok-4.5`, `grok-4.6`, `grok-4.7`, `grok-4.20-0309-reasoning`, `grok-4.20-0309-non-reasoning`, `grok-4.20-multi-agent-0309`. Default `grok-4.3`. |
| `allowed_x_handles` | no | Only these accounts. Up to 10. A leading `@` is optional. Cannot be combined with `excluded_x_handles`. |
| `excluded_x_handles` | no | Skip these accounts. Up to 10. |
| `from_date` | no | `YYYY-MM-DD`, inclusive. |
| `to_date` | no | `YYYY-MM-DD`. |

```json
{
  "query": "What are people on X saying about Grok today? Include post URLs.",
  "model": "grok-4.3"
}
```

A filtered search that returns no citations did run, but the answer is unsourced. Broaden the handles or dates and try again before treating it as fact.

The result includes `x_search_calls`, `x_posts_fetched`, `citations`, and `answer`.

### `generate_image`

Make a still. The server downloads each result into `outputs/` and returns the file path plus the remote URL.

| Argument | Required | Notes |
|---|---|---|
| `prompt` | yes | Subject, style, camera, and lighting. |
| `model` | no | `grok-imagine-image` ($0.02) or `grok-imagine-image-2.0`. Default is 2.0. |
| `quality` | no | Image 2.0 only: `low` or `medium`. Default `low`. |
| `resolution` | no | Image 2.0 only: `1k`, `1.5k`, or `2k`. Default `1k`. |
| `aspect_ratio` | no | `1:1`, `16:9`, `9:16`, `4:3`, `3:4`, `3:2`, `2:3`, `21:9`, or `5:2`. |
| `n` | no | 1 to 4. Default 1. |

```json
{
  "prompt": "Three-quarter portrait of a lantern-lit harbor scout, painterly game reference art, plain background",
  "model": "grok-imagine-image",
  "n": 1
}
```

Image 2.0 prices: low 1k $0.04, low 1.5k $0.05, low 2k $0.06, medium 1k $0.06, medium 1.5k $0.07, medium 2k $0.08.

Use the cheap model while exploring a character. Switch to 2.0, still at low 1k, for the sheet you want to keep. Raise quality or resolution only for a final.

### `edit_image`

Change an image you already have. Pass an HTTPS URL, not a local path. The source subject stays; the prompt is the change.

| Argument | Required | Notes |
|---|---|---|
| `prompt` | yes | The revision. |
| `image_url` | yes | `https://` URL of the source. |
| `model` | no | Default `grok-imagine-image-2.0`. `grok-imagine-image` is the cheaper editor. |

```json
{
  "prompt": "Keep the same scout. Repaint the coat moss green and move the lantern to their left hand.",
  "image_url": "https://example.com/scout.jpg"
}
```

An edit is billed for the source image and the new image. The new file is saved under `outputs/`.

### `generate_video`

Make a new clip. The tool waits until xAI finishes, then returns `video_url`. It does not download the file.

| Argument | Required | Notes |
|---|---|---|
| `prompt` | yes | Subject, motion, camera, and sound. |
| `model` | no | `grok-imagine-video-1.5-lite` (default), `grok-imagine-video-1.5`, or `grok-imagine-video`. |
| `duration` | no | Seconds, 1 to 15. Default 5. |
| `resolution` | no | `480p`, `720p`, or `1080p`. Default `720p`. The original model cannot do 1080p. |
| `aspect_ratio` | no | Same set as images. Ignored when `image_url` is set, because the clip matches the still. |
| `image_url` | no | HTTPS still used as the first frame. This is how you animate reference art. |

```json
{
  "prompt": "The scout turns toward camera and the lantern flame gutters. Slow push-in.",
  "image_url": "https://example.com/scout.jpg",
  "model": "grok-imagine-video-1.5-lite",
  "duration": 5,
  "resolution": "720p"
}
```

Per-second prices:

| Model | 480p | 720p | 1080p |
|---|---:|---:|---:|
| `grok-imagine-video-1.5-lite` | $0.02 | $0.03 | $0.14 |
| `grok-imagine-video-1.5` | $0.08 | $0.14 | $0.25 |
| `grok-imagine-video` | $0.05 | $0.07 |  |

The default 5-second 720p lite clip is about $0.15. Lite 1080p is a 720p frame scaled up, so it is a poor trade. Use `grok-imagine-video-1.5` when you need native 1080p. This tool cannot edit or extend an existing video, and it cannot take a set of reference images or voice ids. The original `grok-imagine-video` model is the one xAI uses for edit and extend, but those modes are not exposed here.

### `list_models`

No arguments. Returns the model ids this login can see, with text prices per million tokens and image prices per image. Video prices in that list are the table above, because those model objects do not carry a price field.

### `guide`

No arguments. Returns this document.

## Choosing a model

Latest is the right call when quality is the whole job. It is the wrong default for everything else.

Text:

- `grok-4.3` and the `grok-4.20-0309` models are $1.25 input / $2.50 output per million tokens under 200k, and they have a 1,000,000-token window.
- `grok-4.5`, `grok-4.6`, and `grok-4.7` are $2 input / $6 output, with a 500,000-token window. At 200k prompt tokens and above, every one of these text models bills the whole request at the long-context rate, which is double.
- `grok-4.7` is the strongest general model. Use it for hard synthesis.
- `grok-4.20-0309-non-reasoning` is the same low price without a reasoning pass.
- `grok-4.20-multi-agent-0309` is a different mode, not a newer `grok-4.7`.

Images:

- `grok-imagine-image` for a batch of drafts.
- `grok-imagine-image-2.0` for the reference you will keep, and for edits. Start at low 1k.

Video:

- `grok-imagine-video-1.5-lite` for a simple text-to-video or image-to-video test.
- `grok-imagine-video-1.5` for native 1080p.
- `grok-imagine-video` when 720p is enough and you are comparing against the older look. Edit and extend are not available in this server.

## Setup

Prebuilt binaries for v0.1.0 are attached to the [release](https://github.com/produhgy/x-grok/releases/tag/v0.1.0):

| File | Machine |
|---|---|
| `x-grok-mcp-linux-x64` | Linux, 64-bit Intel or AMD |
| `x-grok-mcp-linux-arm64` | Linux, 64-bit ARM |
| `x-grok-mcp-macos-arm64` | macOS, Apple silicon |
| `x-grok-mcp-macos-x64` | macOS, Intel |
| `x-grok-mcp-windows-x64.exe` | Windows, 64-bit |

The Linux binaries need OpenSSL (`libssl.so.3`), which current Ubuntu, Debian, and Fedora already have. On macOS and Linux, mark the file executable with `chmod +x` before running it.

To build from source instead, install Rust from [https://rustup.rs](https://rustup.rs), then:

```bash
git clone https://github.com/produhgy/x-grok.git
cd x-grok
cargo build --release
```

The binary is `target/release/x-grok-mcp` (`x-grok-mcp.exe` on Windows).

### Login

Pick one directory for `auth.json` and use it both here and in the client config below. A downloaded v0.1.0 binary needs `X_GROK_HOME`. A source build uses the project directory when that variable is unset.

macOS and Linux:

```bash
export X_GROK_HOME="$HOME/.x-grok"
chmod +x ./x-grok-mcp-macos-arm64
./x-grok-mcp-macos-arm64 login
```

Use `x-grok-mcp-macos-x64`, `x-grok-mcp-linux-x64`, or `x-grok-mcp-linux-arm64` for the other builds. A source build is `./target/release/x-grok-mcp login`.

Windows:

```powershell
$env:X_GROK_HOME = "$env:USERPROFILE\.x-grok"
.\x-grok-mcp-windows-x64.exe login
```

A source build on Windows is `.\target\release\x-grok-mcp.exe login`.

The command prints a URL and a short code, and opens the browser. Approve it with the X account on The X Subscription. Plus at $8 a month is enough. The access token is refreshed automatically. If refresh fails, run `login` again.

`auth.json` is a credential. Do not commit it or paste it into a chat.

### Connect a client

Every example below starts the server over stdio. `X_GROK_HOME` must be the same directory you used for `login`, or the client will not see `auth.json`. The snippets use `/absolute/path/to/x-grok` for that directory and `/absolute/path/to/x-grok-mcp` for the binary. On Windows, escape backslashes in JSON (`C:\\Users\\you\\x-grok-mcp-windows-x64.exe`). The process speaks MCP on stdout, so do not wrap it in a command that prints extra text there.

#### Cursor

`~/.cursor/mcp.json`

```json
{
  "mcpServers": {
    "x-grok": {
      "command": "/absolute/path/to/x-grok-mcp",
      "env": {
        "X_GROK_HOME": "/absolute/path/to/x-grok"
      }
    }
  }
}
```

Reload MCP servers after saving.

#### Claude Code

User scope, available in every project:

```bash
claude mcp add --scope user --transport stdio x-grok \
  --env X_GROK_HOME=/absolute/path/to/x-grok \
  -- /absolute/path/to/x-grok-mcp
```

Or commit a project `.mcp.json`:

```json
{
  "mcpServers": {
    "x-grok": {
      "type": "stdio",
      "command": "/absolute/path/to/x-grok-mcp",
      "env": {
        "X_GROK_HOME": "/absolute/path/to/x-grok"
      }
    }
  }
}
```

#### Codex

`~/.codex/config.toml`, shared by the CLI and the IDE extension. Video generation can take several minutes, so the tool timeout is longer than Codex's one-minute default.

```toml
[mcp_servers.x-grok]
command = "/absolute/path/to/x-grok-mcp"
tool_timeout_sec = 360

[mcp_servers.x-grok.env]
X_GROK_HOME = "/absolute/path/to/x-grok"
```

The same command is `codex mcp add x-grok --env X_GROK_HOME=/absolute/path/to/x-grok -- /absolute/path/to/x-grok-mcp`. Add the timeout in the file after that.

#### OpenCode

`~/.config/opencode/opencode.json` for every project, or `opencode.json` in one project. `opencode.jsonc` works in the same places. Tool calls can run for hours, so the default timeout is already long enough for video.

```bash
opencode mcp add --global --env X_GROK_HOME=/absolute/path/to/x-grok -- /absolute/path/to/x-grok-mcp
```

Or edit the file:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "servers": {
      "x-grok": {
        "type": "local",
        "command": ["/absolute/path/to/x-grok-mcp"],
        "environment": {
          "X_GROK_HOME": "/absolute/path/to/x-grok"
        }
      }
    }
  }
}
```

#### Qwen Code

`~/.qwen/settings.json` for every project, or `.qwen/settings.json` in one project:

```json
{
  "mcpServers": {
    "x-grok": {
      "command": "/absolute/path/to/x-grok-mcp",
      "env": {
        "X_GROK_HOME": "/absolute/path/to/x-grok"
      }
    }
  }
}
```

#### Gemini CLI

Same JSON as Qwen Code. The file is `~/.gemini/settings.json`, or `.gemini/settings.json` in one project.

## Limits

- Search is read-only.
- Image count is capped at 4 per call.
- Video length is capped at 15 seconds, and the server stops waiting after 6 minutes.
- Image files larger than 25 MB are left as remote URLs.
- Only HTTPS image URLs are accepted.

## License

MIT. See [LICENSE](LICENSE).
