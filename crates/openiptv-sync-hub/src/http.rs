//! Just enough HTTP for the admin page. One thread for each request and one request for each
//! connection.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;

use serde::Serialize;

const MAX_HEAD: usize = 16 * 1024;
/// A login, a button press, or a form.
const MAX_BODY: usize = 16 * 1024;
/// What a device may send here, as on the sync port: a profile's favourites and history are
/// the largest.
pub const MAX_DEVICE_BODY: usize = 8 * 1024 * 1024;
/// An uploaded M3U file. A large provider's list runs to tens of megabytes.
pub const MAX_UPLOAD: usize = 100 * 1024 * 1024;

pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

/// `large` sees the request before its body is read, and says whether it may send an upload,
/// so that nobody can make the hub hold a large body without logging in first.
pub fn read_request(stream: &mut TcpStream, large: impl Fn(&Request) -> bool) -> Option<Request> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(at) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        if data.len() > MAX_HEAD {
            return None;
        }
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&data[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let (method, target) = (first.next()?, first.next()?);
    let headers: HashMap<String, String> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let length: usize = headers.get("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    let mut request = Request { method: method.to_string(), path: path.to_string(), headers, body: Vec::new() };
    let limit = if length > MAX_BODY && large(&request) { MAX_UPLOAD } else { MAX_BODY };
    if length > limit {
        return None;
    }
    let mut body = data[head_end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(length);
    request.body = body;
    Some(request)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        301 => "Moved Permanently",
        400 => "Bad Request",
        413 => "Payload Too Large",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        423 => "Locked",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        _ => "OK",
    }
}

/// The page may load only its own files, and no other site may frame it, so nobody can trick
/// an admin into pressing Unlink on a page they cannot see.
const SECURITY: &str = "X-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; frame-ancestors 'none'\r\n";

pub fn write_reply(stream: &mut TcpStream, status: u16, content_type: &str, extra: &str, body: &[u8]) {
    write_reply_secured(stream, status, content_type, extra, SECURITY, body);
}

/// Watch plays through hls.js, which needs `blob:` media and workers, so its files bring their
/// own policy. It may still load nothing from another site.
pub const WATCH_SECURITY: &str = "X-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; media-src 'self' blob:; worker-src 'self' blob:; img-src 'self' data: blob:; frame-ancestors 'none'\r\n";

pub fn write_reply_secured(stream: &mut TcpStream, status: u16, content_type: &str, extra: &str, security: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{extra}{security}Connection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    if stream.write_all(head.as_bytes()).is_ok() {
        let _ = stream.write_all(body);
    }
}

/// A reply to a device, as core's hub protocol made it. Written in pieces, then the device is
/// left to close first, as on the sync port, so a large file such as an app update arrives whole.
pub fn write_device_reply(stream: &mut TcpStream, status: &str, content_type: &str, etag: Option<&str>, body: &[u8]) {
    let etag = etag.map_or(String::new(), |etag| format!("ETag: {etag}\r\n"));
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{etag}Cache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    for piece in body.chunks(64 * 1024) {
        if stream.write_all(piece).is_err() {
            return;
        }
    }
    let _ = stream.flush();
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut rest = [0_u8; 1024];
    while matches!(stream.read(&mut rest), Ok(read) if read > 0) {}
}

pub fn respond(stream: &mut TcpStream, status: u16, value: &impl Serialize) {
    respond_with(stream, status, "", value);
}

pub fn respond_with(stream: &mut TcpStream, status: u16, extra: &str, value: &impl Serialize) {
    let body = serde_json::to_vec(value).unwrap_or_default();
    write_reply(stream, status, "application/json", &format!("{extra}Cache-Control: no-store\r\n"), &body);
}
