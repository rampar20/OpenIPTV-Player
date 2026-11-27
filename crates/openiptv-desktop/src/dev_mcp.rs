//! Development-only MCP server, so a coding agent can drive the running app.
//! Built only with `--features dev-mcp`. Listens on 127.0.0.1 and refuses browsers.
//! Such a build also uses its own settings folder and credential namespace.
//!
//! Requests arrive on a server thread and run on the UI thread in `pump`.

use std::collections::VecDeque;
use std::io::{Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use base64::Engine;
use eframe::egui::{self, Event, Key, PointerButton, ViewportCommand};
use openiptv_core::{ItemKind, PlaylistKind, SavedPlaylist, Section, XtreamAccount};
use serde_json::{json, Value};

use crate::OpenIptvApp;

const DEFAULT_PORT: u16 = 8765;
const REPLY_TIMEOUT: Duration = Duration::from_secs(20);

/// Inspect the video element, which egui screenshots cannot show.
const PLAYER_PROBE: &str = "(()=>{const v=window.art&&art.video;if(!v)return {page:location.pathname};return {time:v.currentTime,duration:v.duration,paused:v.paused,ready_state:v.readyState,width:v.videoWidth,height:v.videoHeight,error:v.error&&v.error.message,engine:art.hls?'hls':art.mpegts?'mpegts':'native',live:liveMode};})()";

pub enum Reply {
    Json(Value),
    Png { base64: String, note: String },
    Failed(String),
}

pub struct Request {
    tool: String,
    args: Value,
    reply: Sender<Reply>,
}

pub struct DevBridge {
    rx: Receiver<Request>,
    /// Injected input, one batch per frame.
    input: VecDeque<Vec<Event>>,
    input_done: Vec<Sender<Reply>>,
    screenshot: Option<Sender<Reply>>,
}

impl DevBridge {
    pub fn start(ctx: egui::Context) -> Self {
        let port = std::env::var("OPENIPTV_MCP_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .unwrap_or(DEFAULT_PORT);
        let (tx, rx) = mpsc::channel();
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => {
                eprintln!("dev MCP server: http://127.0.0.1:{port}/mcp");
                std::thread::spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let tx = tx.clone();
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = serve_connection(stream, &tx, &ctx);
                        });
                    }
                });
            }
            Err(err) => eprintln!("dev MCP server could not start on port {port}: {err}"),
        }
        Self {
            rx,
            input: VecDeque::new(),
            input_done: Vec::new(),
            screenshot: None,
        }
    }

    pub fn feed_input(&mut self, raw_input: &mut egui::RawInput) {
        if let Some(batch) = self.input.pop_front() {
            raw_input.events.extend(batch);
        }
    }
}

/// Runs once per frame on the UI thread.
pub fn pump(app: &mut OpenIptvApp, ctx: &egui::Context) {
    if app.dev.screenshot.is_some() {
        let image = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            if let Some(reply) = app.dev.screenshot.take() {
                let _ = reply.send(encode_png(&image, ctx.pixels_per_point()));
            }
        }
        ctx.request_repaint();
    }
    if app.dev.input.is_empty() {
        for reply in app.dev.input_done.drain(..) {
            let _ = reply.send(Reply::Json(json!({ "ok": true })));
        }
    } else {
        ctx.request_repaint();
    }
    while let Ok(request) = app.dev.rx.try_recv() {
        run_tool(app, ctx, request);
    }
}

fn encode_png(image: &egui::ColorImage, pixels_per_point: f32) -> Reply {
    let [width, height] = image.size;
    let Some(buffer) = image::RgbaImage::from_raw(width as u32, height as u32, image.as_raw().to_vec()) else {
        return Reply::Failed("Could not read the screenshot.".into());
    };
    let mut png = Vec::new();
    if let Err(err) = buffer.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png) {
        return Reply::Failed(err.to_string());
    }
    Reply::Png {
        base64: base64::engine::general_purpose::STANDARD.encode(png),
        note: format!(
            "{width}x{height} pixels at {pixels_per_point} pixels per point. Divide pixel positions by that for click. The video webview is not captured; use player_state."
        ),
    }
}

fn parse_section(name: &str) -> Option<Section> {
    let wanted: String = name.chars().filter(|ch| ch.is_alphanumeric()).collect::<String>().to_ascii_lowercase();
    Section::all().iter().copied().find(|section| {
        let label: String = section.label().chars().filter(|ch| ch.is_alphanumeric()).collect();
        label.eq_ignore_ascii_case(&wanted)
    })
}

fn run_tool(app: &mut OpenIptvApp, ctx: &egui::Context, request: Request) {
    let Request { tool, args, reply } = request;
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let answer = match tool.as_str() {
        "get_state" => Reply::Json(state(app, ctx)),
        "list_items" => {
            app.ensure_view();
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let rows: Vec<Value> = app
                .visible_indices()
                .into_iter()
                .take(limit)
                .filter_map(|index| app.catalog.get(index))
                .map(|item| {
                    json!({
                        "id": item.id,
                        "title": item.title,
                        "group": item.group,
                        "kind": format!("{:?}", item.kind),
                        "catchup": item.catchup,
                        "locked": app.locks.marked(item),
                        "blocked": app.locks.blocked(item),
                    })
                })
                .collect();
            Reply::Json(json!({ "shown": rows.len(), "total": app.visible_indices().len(), "items": rows }))
        }
        "activate_item" => {
            let id = text("id");
            match app.catalog.iter().find(|item| item.id == id).cloned() {
                Some(item) if item.kind == ItemKind::Live => {
                    app.play_preview(&item);
                    Reply::Json(json!({ "ok": true }))
                }
                Some(item) => {
                    app.open_detail(item);
                    Reply::Json(json!({ "ok": true }))
                }
                None => Reply::Failed(format!("No item with id {id}.")),
            }
        }
        "get_guide" => {
            let id = text("id");
            match app.catalog.iter().find(|item| item.id == id).cloned() {
                Some(item) => {
                    let rows: Vec<Value> = app
                        .guide
                        .programmes(&item)
                        .into_iter()
                        .map(|row| json!({ "start": row.start, "stop": row.stop, "title": row.title }))
                        .collect();
                    Reply::Json(json!({ "available": app.guide.available(), "loading": app.guide.loading(), "programmes": rows }))
                }
                None => Reply::Failed(format!("No item with id {id}.")),
            }
        }
        "navigate" => match parse_section(&text("section")) {
            Some(Section::Playlists) => {
                app.open_playlists(ctx);
                Reply::Json(json!({ "ok": true }))
            }
            Some(section) => {
                let mode = app.view_mode;
                app.go_browse(ctx, section, mode);
                Reply::Json(json!({ "ok": true }))
            }
            None => Reply::Failed("Unknown section. Use a label from get_state.sections.".into()),
        },
        "select_playlist" => {
            let index = args.get("index").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
            if index < app.persist.playlists.len() {
                app.persist.active_playlist = index;
                app.load_active();
                Reply::Json(json!({ "ok": true }))
            } else {
                Reply::Failed("No playlist at that index.".into())
            }
        }
        "add_playlist" => add_playlist(app, &text("name"), &text("m3u_url"), &text("host"), &text("username"), &text("password"), &text("epg_url")),
        "click" => {
            let x = args.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let y = args.get("y").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let pos = egui::pos2(x, y);
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            app.dev.input.extend([vec![Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], Vec::new()]);
            app.dev.input_done.push(reply);
            ctx.request_repaint();
            return;
        }
        "type_text" => {
            app.dev.input.extend([vec![Event::Text(text("text"))], Vec::new()]);
            app.dev.input_done.push(reply);
            ctx.request_repaint();
            return;
        }
        "press_key" => {
            let Some(key) = Key::from_name(&text("key")) else {
                let _ = reply.send(Reply::Failed("Unknown key. Use an egui name such as Enter, Escape, or Tab.".into()));
                return;
            };
            let event = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            app.dev.input.extend([vec![event(true)], vec![event(false)], Vec::new()]);
            app.dev.input_done.push(reply);
            ctx.request_repaint();
            return;
        }
        "screenshot" => {
            app.dev.screenshot = Some(reply);
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
            ctx.request_repaint();
            return;
        }
        "player_state" | "player_eval" => {
            let script = if tool == "player_state" { PLAYER_PROBE.to_string() } else { text("script") };
            let answer = reply.clone();
            let sent = app.player.eval(&script, move |result| {
                let value = serde_json::from_str(&result).unwrap_or(Value::String(result));
                let _ = answer.send(Reply::Json(value));
            });
            if sent {
                return;
            }
            Reply::Failed("No player page is open.".into())
        }
        other => Reply::Failed(format!("Unknown tool {other}.")),
    };
    let _ = reply.send(answer);
}

fn add_playlist(
    app: &mut OpenIptvApp,
    name: &str,
    m3u_url: &str,
    host: &str,
    username: &str,
    password: &str,
    epg_url: &str,
) -> Reply {
    let kind = if !m3u_url.is_empty() {
        PlaylistKind::M3uUrl(m3u_url.to_string())
    } else {
        match XtreamAccount::new(host, username, password) {
            Ok(account) => PlaylistKind::Xtream(account),
            Err(err) => return Reply::Failed(err.to_string()),
        }
    };
    app.persist.playlists.push(SavedPlaylist {
        id: uuid::Uuid::new_v4().to_string(),
        name: if name.is_empty() { "Dev playlist".into() } else { name.to_string() },
        kind,
        expires: None,
        epg_url: epg_url.to_string(),
    });
    app.persist.active_playlist = app.persist.playlists.len() - 1;
    app.save();
    app.load_active();
    Reply::Json(json!({ "ok": true, "index": app.persist.active_playlist }))
}

/// Nothing here includes a password or a stream URL.
fn state(app: &OpenIptvApp, ctx: &egui::Context) -> Value {
    let count = |kind| app.catalog.iter().filter(|item| item.kind == kind).count();
    let screen = ctx.screen_rect();
    json!({
        "sections": Section::all().iter().map(|section| section.label()).collect::<Vec<_>>(),
        "section": app.section.label(),
        "status": app.status,
        "modal": app.modal.title(),
        "detail": app.detail.as_ref().map(|item| item.title.clone()),
        "now_playing": app.now_playing,
        "player": { "playing": app.player.is_playing(), "fills_window": app.player.fills_window() },
        "playlists": app.persist.playlists.iter().map(|playlist| playlist.name.clone()).collect::<Vec<_>>(),
        "active_playlist": app.persist.active_playlist,
        "loading_playlist": app.loading_playlist,
        "catalog": { "live": count(ItemKind::Live), "movies": count(ItemKind::Movie), "series": count(ItemKind::Series) },
        "guide": { "available": app.guide.available(), "loading": app.guide.loading() },
        "parental": {
            "pin_set": !app.persist.parental_pin_hash.is_empty(),
            "enabled": app.persist.parental_enabled,
            "unlocked": app.pin_unlocked,
            "blocking": app.locks.blocking(),
            "locked_items": app.persist.locked_items,
            "locked_categories": app.persist.locked_categories,
        },
        "sync": sync_state(app),
        "window": { "width": screen.width(), "height": screen.height(), "pixels_per_point": ctx.pixels_per_point() },
        // Where the keyboard highlight is, as a rectangle in points, or null.
        "focused": ctx.memory(|memory| memory.focused()).map(|id| match ctx.read_response(id) {
            Some(response) => json!([response.rect.left(), response.rect.top(), response.rect.right(), response.rect.bottom()]),
            None => json!(format!("{id:?}, not drawn")),
        }),
    })
}

/// The setup token is shown on screen too, and is only for this dev copy's own hub.
fn sync_state(app: &OpenIptvApp) -> Value {
    let view = app.sync.view(&app.persist);
    let active = app.persist.playlists.get(app.persist.active_playlist).map(|playlist| playlist.id.clone()).unwrap_or_default();
    json!({
        "role": format!("{:?}", view.role),
        "mode": format!("{:?}", app.persist.sync_mode()),
        "linked_with": view.linked_with,
        "status": view.status,
        "error": view.error,
        "managed_by": app.persist.managed_by(),
        "active_synced": app.persist.playlist_is_synced(&active),
        "active_categories_own": app.persist.categories_are_own(&active),
        "live_categories": app.persist.live_categories.iter().map(|pref| (pref.name.clone(), pref.hidden)).collect::<Vec<_>>(),
        "profiles": {
            "list": openiptv_core::sync::profiles::list(&app.persist).iter().map(|profile| profile.name.clone()).collect::<Vec<_>>(),
            "choosing": openiptv_core::sync::profiles::needs_pick(&app.persist),
            "current": openiptv_core::sync::profiles::current(&app.persist).map(|profile| profile.name.clone()),
            "favourites": app.persist.favorite_ids,
            "history": app.persist.watch_history.iter().map(|entry| (entry.id.clone(), entry.position_secs)).collect::<Vec<_>>(),
        },
        "hub": {
            "running": view.hub.running,
            "error": view.hub.error,
            "name": view.hub.name,
            "admin_url": view.hub.admin_url,
            "setup_token": view.hub.setup_token,
            "clients": view.hub.clients,
            "playlists": view.hub.playlists,
            "sync_port": view.hub.sync_port,
        },
    })
}

fn tool_list() -> Value {
    let none = json!({ "type": "object", "properties": {} });
    let tool = |name: &str, description: &str, schema: &Value| {
        json!({ "name": name, "description": description, "inputSchema": schema })
    };
    let one = |key: &str, kind: &str| json!({ "type": "object", "properties": { key: { "type": kind } }, "required": [key] });
    json!([
        tool("get_state", "Current section, status text, open dialog, playback, playlists, catalog counts, guide, parental lock, and window size. Contains no passwords or stream URLs.", &none),
        tool("screenshot", "PNG of the app window. The video webview is not captured; use player_state for playback.", &none),
        tool("navigate", "Go to a section by its label (Home, Live TV, Movies, Series, Catch-up, Favorites, Playlists, Settings).", &one("section", "string")),
        tool("list_items", "Items visible in the current section, with id, title, group, and lock state.", &json!({ "type": "object", "properties": { "limit": { "type": "integer" } } })),
        tool("activate_item", "Open an item as a click would: plays a channel, opens the page of a movie or series. A locked item raises the PIN prompt.", &one("id", "string")),
        tool("get_guide", "Programme guide for a channel id.", &one("id", "string")),
        tool("click", "Left click at x, y in points (screenshot pixels divided by pixels per point).", &json!({ "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "required": ["x", "y"] })),
        tool("type_text", "Type into the focused field.", &one("text", "string")),
        tool("press_key", "Press a key by its egui name, such as Enter, Escape, Tab, ArrowDown.", &one("key", "string")),
        tool("player_state", "State of the video element: time, size, paused, engine (hls, mpegts, native), errors.", &none),
        tool("player_eval", "Evaluate JavaScript in the player page and return the result.", &one("script", "string")),
        tool("add_playlist", "Add a playlist and make it active. Give m3u_url, or host with username and password. epg_url is optional.", &json!({ "type": "object", "properties": {
            "name": { "type": "string" }, "m3u_url": { "type": "string" }, "host": { "type": "string" },
            "username": { "type": "string" }, "password": { "type": "string" }, "epg_url": { "type": "string" } } })),
        tool("select_playlist", "Make the playlist at this index active and load it.", &one("index", "integer")),
    ])
}

fn tool_result(reply: Reply) -> Value {
    match reply {
        Reply::Json(value) => json!({ "content": [{ "type": "text", "text": value.to_string() }] }),
        Reply::Png { base64, note } => json!({ "content": [
            { "type": "image", "data": base64, "mimeType": "image/png" },
            { "type": "text", "text": note },
        ] }),
        Reply::Failed(message) => json!({ "content": [{ "type": "text", "text": message }], "isError": true }),
    }
}

fn call_tool(params: &Value, tx: &Sender<Request>, ctx: &egui::Context) -> Value {
    let (reply, answer) = mpsc::channel();
    let request = Request {
        tool: params.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
        args: params.get("arguments").cloned().unwrap_or_else(|| json!({})),
        reply,
    };
    if tx.send(request).is_err() {
        return tool_result(Reply::Failed("The app is closing.".into()));
    }
    ctx.request_repaint();
    match answer.recv_timeout(REPLY_TIMEOUT) {
        Ok(reply) => tool_result(reply),
        Err(_) => tool_result(Reply::Failed("The app did not answer in time.".into())),
    }
}

/// None for a notification, which gets no reply.
fn handle_rpc(message: &Value, call: impl FnOnce(&Value) -> Value) -> Option<Value> {
    let id = message.get("id")?.clone();
    let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
    let outcome = match message.get("method").and_then(Value::as_str).unwrap_or("") {
        "initialize" => Ok(json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "openiptv-dev", "version": env!("CARGO_PKG_VERSION") },
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_list() })),
        "tools/call" => Ok(call(&params)),
        _ => Err(json!({ "code": -32601, "message": "Method not found" })),
    };
    Some(match outcome {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    })
}

/// A web page must not reach this server: a page's request carries its own Origin,
/// and a rebound DNS name shows up in Host.
fn request_allowed(host: Option<&str>, origin: Option<&str>) -> bool {
    let local = |value: &str| {
        let name = value.rsplit_once(':').map_or(value, |(name, _)| name);
        matches!(name, "127.0.0.1" | "localhost")
    };
    let host_ok = host.is_some_and(local);
    let origin_ok = origin.is_none_or(|origin| {
        origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")).is_some_and(local)
    });
    host_ok && origin_ok
}

fn serve_connection(mut stream: TcpStream, tx: &Sender<Request>, ctx: &egui::Context) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end = loop {
        if let Some(at) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        let read = stream.read(&mut buf)?;
        if read == 0 || data.len() > 64 * 1024 {
            return Ok(());
        }
        data.extend_from_slice(&buf[..read]);
    };
    let head = String::from_utf8_lossy(&data[..header_end]).into_owned();
    let mut lines = head.lines();
    let start = lines.next().unwrap_or("");
    let header = |name: &str| {
        head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim().to_string())
        })
    };
    if !request_allowed(header("host").as_deref(), header("origin").as_deref()) {
        return respond(&mut stream, "403 Forbidden", "");
    }
    if !start.starts_with("POST /mcp") {
        return respond(&mut stream, "405 Method Not Allowed", "");
    }
    if !header("content-type").is_some_and(|kind| kind.to_ascii_lowercase().starts_with("application/json")) {
        return respond(&mut stream, "415 Unsupported Media Type", "");
    }
    let length: usize = header("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
    let mut body = data[header_end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut buf)?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&buf[..read]);
    }
    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        return respond(&mut stream, "400 Bad Request", "");
    };
    match handle_rpc(&message, |params| call_tool(params, tx, ctx)) {
        Some(reply) => respond(&mut stream, "200 OK", &reply.to_string()),
        None => respond(&mut stream, "202 Accepted", ""),
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsers_and_rebound_names_are_refused() {
        assert!(request_allowed(Some("127.0.0.1:8765"), None));
        assert!(request_allowed(Some("localhost:8765"), Some("http://localhost:3000")));
        assert!(!request_allowed(Some("evil.example:8765"), None));
        assert!(!request_allowed(Some("127.0.0.1:8765"), Some("https://evil.example")));
        assert!(!request_allowed(None, None));
    }

    #[test]
    fn rpc_answers_the_handshake_and_lists_tools() {
        let call = |_: &Value| json!("unused");
        let init = handle_rpc(&json!({ "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }), call).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert!(init["result"]["capabilities"]["tools"].is_object());

        let list = handle_rpc(&json!({ "id": 2, "method": "tools/list" }), call).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().all(|tool| tool["inputSchema"]["type"] == "object"));
        assert!(tools.iter().any(|tool| tool["name"] == "screenshot"));

        assert!(handle_rpc(&json!({ "method": "notifications/initialized" }), call).is_none());
        let missing = handle_rpc(&json!({ "id": 3, "method": "nope" }), call).unwrap();
        assert_eq!(missing["error"]["code"], -32601);
    }

    #[test]
    fn sections_are_found_by_label() {
        assert_eq!(parse_section("Live TV"), Some(Section::Live));
        assert_eq!(parse_section("catch-up"), Some(Section::CatchUp));
        assert_eq!(parse_section("nope"), None);
    }
}
