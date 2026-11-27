//! Local media proxy. The embedded player loads this origin, and the proxy
//! follows portal redirects with the same client that already loads playlists.
//! Every URL carries a per-run token, so other pages and programs on this
//! machine cannot use the proxy to reach the network.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

static PORT: OnceLock<u16> = OnceLock::new();

pub fn media_url(original: &str, user_agent: Option<&str>, referrer: Option<&str>) -> String {
    if !original.starts_with("http://") && !original.starts_with("https://") {
        return original.to_string();
    }
    let origin = origin();
    if original.starts_with(&origin) {
        return original.to_string();
    }
    proxied(original, &origin, &query_tail(user_agent, referrer))
}

fn token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(|| uuid::Uuid::new_v4().simple().to_string())
}

/// Query parameters every proxied URL of one stream shares. The stream's headers
/// travel here so that segments of a playlist are fetched the same way.
fn query_tail(user_agent: Option<&str>, referrer: Option<&str>) -> String {
    let mut tail = format!("&t={}", token());
    if let Some(user_agent) = user_agent {
        tail.push_str(&format!("&ua={}", encode_query(user_agent)));
    }
    if let Some(referrer) = referrer {
        tail.push_str(&format!("&ref={}", encode_query(referrer)));
    }
    tail
}

pub fn page_url(media_url: &str, title: &str, live: bool, start_at: f64) -> String {
    let origin = media_url
        .split("/live.m3u8")
        .next()
        .filter(|value| *value != media_url)
        .or_else(|| media_url.split("/media").next())
        .unwrap_or(media_url);
    let query = media_url.split_once('?').map(|(_, query)| query).unwrap_or("");
    format!(
        "{origin}/player?{query}&title={}&live={}&start={:.1}",
        encode_query(title),
        if live { "1" } else { "0" },
        if start_at.is_finite() && start_at > 0.0 { start_at } else { 0.0 }
    )
}

fn listen_port() -> u16 {
    *PORT.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind media proxy");
        let port = listener.local_addr().expect("proxy port").port();
        std::thread::spawn(move || serve(listener));
        port
    })
}

fn serve(listener: TcpListener) {
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || {
            handle(stream);
        });
    }
}

fn handle(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let mut header = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        if header.len() > 64 * 1024 {
            return;
        }
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        header.extend_from_slice(&buf[..n]);
        if header.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let text = String::from_utf8_lossy(&header);
    let mut lines = text.lines();
    let Some(request) = lines.next() else {
        return;
    };
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    if method != "GET" && method != "HEAD" {
        let _ = write_bytes(&mut stream, 405, "text/plain", b"Method not allowed", false);
        return;
    }
    let range = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("range") {
            Some(value.trim().to_string())
        } else {
            None
        }
    });
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if query_value(query, "t").as_deref() != Some(token()) {
        let _ = write_bytes(&mut stream, 403, "text/plain", b"Forbidden", false);
        return;
    }
    let upstream = query_value(query, "u").map(|value| decode_query(&value));
    let user_agent = query_value(query, "ua").map(|value| decode_query(&value));
    let referrer = query_value(query, "ref").map(|value| decode_query(&value));
    if path == "/player" {
        let Some(upstream) = upstream else {
            let _ = write_bytes(&mut stream, 400, "text/plain", b"Missing stream", false);
            return;
        };
        let title = query_value(query, "title")
            .map(|value| decode_query(&value))
            .unwrap_or_default();
        let live = query_value(query, "live").as_deref() == Some("1");
        let start_at = query_value(query, "start")
            .and_then(|value| decode_query(&value).parse::<f64>().ok())
            .unwrap_or(0.0);
        let media = media_url(&upstream, user_agent.as_deref(), referrer.as_deref());
        let html = crate::playback::player_html(&media, &title, live, start_at);
        let _ = write_bytes(&mut stream, 200, "text/html; charset=utf-8", html.as_bytes(), method == "HEAD");
        return;
    }
    let Some(upstream) = upstream else {
        let _ = write_bytes(&mut stream, 404, "text/plain", b"Not found", false);
        return;
    };
    if !upstream.starts_with("http://") && !upstream.starts_with("https://") {
        let _ = write_bytes(&mut stream, 400, "text/plain", b"Unsupported stream", false);
        return;
    }
    let _ = proxy_upstream(
        &mut stream,
        &upstream,
        range.as_deref(),
        method == "HEAD",
        user_agent.as_deref(),
        referrer.as_deref(),
    );
}

fn proxy_upstream(
    stream: &mut TcpStream,
    upstream: &str,
    range: Option<&str>,
    head: bool,
    user_agent: Option<&str>,
    referrer: Option<&str>,
) -> Result<(), String> {
    let mut request = http_client().get(upstream);
    if let Some(range) = range {
        request = request.header("Range", range);
    }
    request = with_header(request, reqwest::header::USER_AGENT, user_agent);
    request = with_header(request, reqwest::header::REFERER, referrer);
    let mut response = match request.send() {
        Ok(response) => response,
        Err(err) => {
            return write_bytes(stream, 502, "text/plain", err.without_url().to_string().as_bytes(), head);
        }
    };
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let playlist = upstream.contains(".m3u8") || content_type.to_ascii_lowercase().contains("mpegurl");
    if playlist && range.is_none() {
        let base = response.url().clone();
        let body = match response.text() {
            Ok(body) => body,
            Err(err) => {
                return write_bytes(stream, 502, "text/plain", err.without_url().to_string().as_bytes(), head);
            }
        };
        let rewritten = rewrite_playlist(&body, base.as_str(), &origin(), &query_tail(user_agent, referrer));
        return write_bytes(
            stream,
            200,
            "application/vnd.apple.mpegurl",
            rewritten.as_bytes(),
            head,
        );
    }
    let length = response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let content_range = response
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let accept_ranges = response
        .headers()
        .get(reqwest::header::ACCEPT_RANGES)
        .and_then(|value| value.to_str().ok());
    // A live stream has no length to count from, so it passes through as sent.
    let total = length.as_deref().and_then(|value| value.parse::<u64>().ok());
    if let (200, false, Some(range), Some(total)) = (status, playlist, range, total) {
        match resolve_range(range, total) {
            Some(ByteRange::Span { start, end }) => {
                return serve_span(stream, &mut response, &content_type, start, end, total, head);
            }
            Some(ByteRange::Unsatisfiable) => {
                return write_head(stream, 416, &content_type, Some("0"), Some(&format!("bytes */{total}")), true);
            }
            None => {}
        }
    }
    let seekable = supports_ranges(status, range.is_some(), accept_ranges);
    write_head(stream, status, &content_type, length.as_deref(), content_range.as_deref(), seekable)?;
    if head {
        return Ok(());
    }
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = match response.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if stream.write_all(&buf[..n]).is_err() || stream.flush().is_err() {
            break;
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum ByteRange {
    Span { start: u64, end: u64 },
    Unsatisfiable,
}

/// Reads a `Range` header against a file's size. None means answer with the whole file,
/// which HTTP allows for a form this does not handle, such as several ranges.
fn resolve_range(header: &str, total: u64) -> Option<ByteRange> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let (first, last) = spec.split_once('-')?;
    let (first, last) = (first.trim(), last.trim());
    if first.is_empty() {
        let suffix = last.parse::<u64>().ok()?;
        if suffix == 0 || total == 0 {
            return Some(ByteRange::Unsatisfiable);
        }
        return Some(ByteRange::Span { start: total.saturating_sub(suffix), end: total - 1 });
    }
    let start = first.parse::<u64>().ok()?;
    if start >= total {
        return Some(ByteRange::Unsatisfiable);
    }
    let end = if last.is_empty() { total - 1 } else { last.parse::<u64>().ok()?.min(total - 1) };
    (end >= start).then_some(ByteRange::Span { start, end })
}

/// Answers a range from a server that ignores them, by skipping to it in the whole file.
/// WebKitGTK asks for ranges even when told not to, and never starts on a plain 200.
fn serve_span(
    stream: &mut TcpStream,
    response: &mut impl Read,
    content_type: &str,
    start: u64,
    end: u64,
    total: u64,
    head: bool,
) -> Result<(), String> {
    let length = (end - start + 1).to_string();
    let content_range = format!("bytes {start}-{end}/{total}");
    write_head(stream, 206, content_type, Some(&length), Some(&content_range), true)?;
    if head {
        return Ok(());
    }
    let mut buf = [0u8; 64 * 1024];
    let mut skip = start;
    let mut left = end - start + 1;
    while left > 0 {
        // Nothing is written while skipping, so a seek elsewhere has to be noticed here,
        // or abandoned seeks would keep downloading from the panel.
        if skip > 0 && client_gone(stream) {
            return Ok(());
        }
        let want = if skip > 0 { skip.min(buf.len() as u64) } else { left.min(buf.len() as u64) } as usize;
        let n = match response.read(&mut buf[..want]) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if skip > 0 {
            skip -= n as u64;
        } else {
            if stream.write_all(&buf[..n]).is_err() || stream.flush().is_err() {
                break;
            }
            left -= n as u64;
        }
    }
    Ok(())
}

fn client_gone(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return true;
    }
    let mut byte = [0u8; 1];
    let gone = match stream.peek(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(err) => err.kind() != std::io::ErrorKind::WouldBlock,
    };
    let _ = stream.set_nonblocking(false);
    gone
}

/// Playlists supply these values, so one a header cannot hold is skipped and not sent.
fn with_header(
    request: reqwest::blocking::RequestBuilder,
    name: reqwest::header::HeaderName,
    value: Option<&str>,
) -> reqwest::blocking::RequestBuilder {
    match value.and_then(|value| reqwest::header::HeaderValue::from_str(value).ok()) {
        Some(value) => request.header(name, value),
        None => request,
    }
}

fn origin() -> String {
    format!("http://127.0.0.1:{}", listen_port())
}

fn http_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36")
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::limited(8))
            // Core turns gzip on for catalogs. Media passes through untouched.
            .no_gzip()
            .build()
            .expect("media client")
    })
}

/// Whether to tell the player it can ask for byte ranges. A player told yes by a
/// server that ignores them can retry forever without starting (WebKitGTK does).
fn supports_ranges(status: u16, range_requested: bool, accept_ranges: Option<&str>) -> bool {
    if status == 206 {
        return true;
    }
    status == 200
        && !range_requested
        && accept_ranges.is_some_and(|value| value.to_ascii_lowercase().contains("bytes"))
}

fn write_head(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    length: Option<&str>,
    content_range: Option<&str>,
    accept_ranges: bool,
) -> Result<(), String> {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        502 => "Bad Gateway",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nCache-Control: no-store\r\nConnection: close\r\n"
    );
    if accept_ranges {
        head.push_str("Accept-Ranges: bytes\r\n");
    }
    if let Some(length) = length {
        head.push_str(&format!("Content-Length: {length}\r\n"));
    }
    if let Some(content_range) = content_range {
        head.push_str(&format!("Content-Range: {content_range}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).map_err(|err| err.to_string())
}

fn write_bytes(stream: &mut TcpStream, status: u16, content_type: &str, body: &[u8], head: bool) -> Result<(), String> {
    write_head(stream, status, content_type, Some(&body.len().to_string()), None, false)?;
    if !head {
        stream.write_all(body).map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn query_value(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if decode_query(name) == key {
            return Some(value.to_string());
        }
    }
    None
}

fn encode_query(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn decode_query(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Some(decoded) = value.get(index + 1..index + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(decoded);
                index += 3;
                continue;
            }
        }
        if bytes[index] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[index]);
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn rewrite_playlist(body: &str, base: &str, origin: &str, tail: &str) -> String {
    let mut out = String::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            out.push_str(&rewrite_tag_uri(line, base, origin, tail));
        } else {
            let absolute = resolve_url(base, trimmed);
            out.push_str(&proxied(&absolute, origin, tail));
        }
        out.push('\n');
    }
    out
}

fn rewrite_tag_uri(line: &str, base: &str, origin: &str, tail: &str) -> String {
    let key = "URI=\"";
    let Some(start) = line.find(key) else {
        return line.to_string();
    };
    let rest = &line[start + key.len()..];
    let Some(end) = rest.find('"') else {
        return line.to_string();
    };
    let absolute = resolve_url(base, &rest[..end]);
    format!(
        "{}{}{}",
        &line[..start + key.len()],
        proxied(&absolute, origin, tail),
        &rest[end..]
    )
}

fn proxied(absolute: &str, origin: &str, tail: &str) -> String {
    let route = if absolute.to_ascii_lowercase().contains(".m3u8") {
        "live.m3u8"
    } else {
        "media"
    };
    format!("{origin}/{route}?u={}{tail}", encode_query(absolute))
}

fn resolve_url(base: &str, reference: &str) -> String {
    reqwest::Url::parse(base)
        .ok()
        .and_then(|base| base.join(reference).ok())
        .map(|url| url.to_string())
        .unwrap_or_else(|| reference.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_offered_only_when_the_upstream_supports_them() {
        assert!(supports_ranges(206, true, None));
        assert!(supports_ranges(200, false, Some("bytes")));
        assert!(supports_ranges(200, false, Some("Bytes")));
        assert!(!supports_ranges(200, false, None));
        assert!(!supports_ranges(200, false, Some("none")));
        // Asked for a range and got the whole file, whatever the header claims.
        assert!(!supports_ranges(200, true, Some("bytes")));
        assert!(!supports_ranges(404, false, Some("bytes")));
    }

    #[test]
    fn range_headers_resolve_against_the_file_size() {
        let span = |start, end| Some(ByteRange::Span { start, end });
        assert_eq!(resolve_range("bytes=0-", 10), span(0, 9));
        assert_eq!(resolve_range("bytes=4-", 10), span(4, 9));
        assert_eq!(resolve_range("bytes=2-5", 10), span(2, 5));
        assert_eq!(resolve_range("bytes=2-99", 10), span(2, 9));
        assert_eq!(resolve_range("bytes=-3", 10), span(7, 9));
        assert_eq!(resolve_range("bytes=-99", 10), span(0, 9));
        assert_eq!(resolve_range("bytes=10-", 10), Some(ByteRange::Unsatisfiable));
        assert_eq!(resolve_range("bytes=0-", 0), Some(ByteRange::Unsatisfiable));
        assert_eq!(resolve_range("bytes=-0", 10), Some(ByteRange::Unsatisfiable));
        // Whole file for anything else.
        assert_eq!(resolve_range("bytes=0-1,4-5", 10), None);
        assert_eq!(resolve_range("bytes=5-2", 10), None);
        assert_eq!(resolve_range("items=0-1", 10), None);
    }

    /// Sends the whole of `body` as a plain 200, whatever range was asked for.
    fn upstream_ignoring_ranges(head: &'static str, body: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\n{head}Connection: close\r\n\r\n{body}");
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        port
    }

    fn get_range(url: &str, range: &str) -> reqwest::blocking::Response {
        reqwest::blocking::Client::new().get(url).header("Range", range).send().unwrap()
    }

    #[test]
    fn a_server_ignoring_ranges_still_gets_them_answered() {
        let port = upstream_ignoring_ranges("Content-Length: 10\r\n", "0123456789");
        let url = media_url(&format!("http://127.0.0.1:{port}/clip.mp4"), None, None);
        let response = get_range(&url, "bytes=4-7");
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(response.headers()["content-range"], "bytes 4-7/10");
        assert_eq!(response.headers()["content-length"], "4");
        assert_eq!(response.text().unwrap(), "4567");
        let response = get_range(&url, "bytes=0-");
        assert_eq!(response.status().as_u16(), 206);
        assert_eq!(response.text().unwrap(), "0123456789");
        let response = get_range(&url, "bytes=10-");
        assert_eq!(response.status().as_u16(), 416);
        assert_eq!(response.headers()["content-range"], "bytes */10");
    }

    #[test]
    fn a_stream_with_no_length_is_not_cut_into_ranges() {
        let port = upstream_ignoring_ranges("", "live");
        let url = media_url(&format!("http://127.0.0.1:{port}/channel.ts"), None, None);
        let response = get_range(&url, "bytes=0-");
        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(response.text().unwrap(), "live");
    }

    #[test]
    fn playlist_segments_are_rewritten_to_the_proxy() {
        let body = "#EXTM3U\n#EXTINF:10,\n/hls/a/1.ts\n";
        let rewritten = rewrite_playlist(body, "http://cdn.example/live/play/token/9", "http://127.0.0.1:9", "&t=abc&ua=VLC");
        assert!(rewritten.contains("http://127.0.0.1:9/media?u="));
        assert!(rewritten.contains("http%3A%2F%2Fcdn.example%2Fhls%2Fa%2F1.ts&t=abc&ua=VLC"));
        assert!(!rewritten.contains("\n/hls/"));
    }

    /// Answers one request and hands back the request text it received.
    fn one_shot_upstream() -> (u16, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                request.extend_from_slice(&buf[..n]);
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            tx.send(String::from_utf8_lossy(&request).to_ascii_lowercase()).unwrap();
        });
        (port, rx)
    }

    #[test]
    fn stream_headers_reach_the_upstream() {
        let (port, seen) = one_shot_upstream();
        let url = media_url(
            &format!("http://127.0.0.1:{port}/clip.mp4"),
            Some("Custom/1.0"),
            Some("https://ref.example/page"),
        );
        let response = reqwest::blocking::get(&url).unwrap();
        assert_eq!(response.status().as_u16(), 200);
        assert!(response.headers().get("access-control-allow-origin").is_none());
        assert_eq!(response.text().unwrap(), "ok");
        let request = seen.recv().unwrap();
        assert!(request.contains("user-agent: custom/1.0\r\n"), "{request}");
        assert!(request.contains("referer: https://ref.example/page\r\n"), "{request}");
    }

    #[test]
    fn a_stream_without_headers_keeps_the_default_user_agent() {
        let (port, seen) = one_shot_upstream();
        let url = media_url(&format!("http://127.0.0.1:{port}/clip.mp4"), None, Some("bad\r\nvalue"));
        assert_eq!(reqwest::blocking::get(&url).unwrap().status().as_u16(), 200);
        let request = seen.recv().unwrap();
        assert!(request.contains("user-agent: mozilla/5.0"), "{request}");
        assert!(!request.contains("referer:"), "{request}");
    }

    #[test]
    fn requests_without_the_token_are_refused() {
        let (port, _seen) = one_shot_upstream();
        let good = media_url(&format!("http://127.0.0.1:{port}/clip.mp4"), None, None);
        let forged = good.replace(token(), "wrong");
        let missing = good.split("&t=").next().unwrap().to_string();
        for url in [forged, missing] {
            assert_eq!(reqwest::blocking::get(&url).unwrap().status().as_u16(), 403);
        }
        let page = page_url(&good, "Title", false, 0.0);
        assert!(page.contains(token()));
        assert_eq!(reqwest::blocking::get(&page).unwrap().status().as_u16(), 200);
    }

    /// A panel's address carries its login, so a failure is told without it.
    #[test]
    fn an_upstream_failure_does_not_repeat_its_address() {
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let url = media_url(&format!("http://127.0.0.1:{closed}/live/user/secretpass/1.ts"), None, None);
        let answer = reqwest::blocking::get(&url).unwrap();
        assert_eq!(answer.status().as_u16(), 502);
        assert_eq!(answer.status().canonical_reason(), Some("Bad Gateway"));
        let body = answer.text().unwrap();
        assert!(!body.contains("secretpass") && !body.is_empty(), "{body}");
    }

    #[test]
    fn a_percent_before_other_text_is_kept_as_it_is() {
        assert_eq!(decode_query("a%2Fb"), "a/b");
        assert_eq!(decode_query("100%"), "100%");
        assert_eq!(decode_query("%aé"), "%aé");
    }
}
