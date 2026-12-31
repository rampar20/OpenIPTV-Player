//! Pause and rewind for live TV (#27). A live MPEG-TS channel is recorded as it plays, in short
//! pieces on disk, and handed to the player as a live HLS playlist from this device, so the
//! player can pause, go back, and return to live itself. Only the newest few minutes are kept,
//! within a size the platform chooses, so a TV's storage and memory stay bounded: the pieces are
//! files, and memory holds only their list.
//!
//! When the panel closes the connection, as some do every minute or so, the recorder reconnects
//! while the player plays what it already has, and marks the join so the player resets its clock.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

const PACKET: usize = 188;
const SYNC: u8 = 0x47;
/// A piece ends at the first keyframe after this long.
const CUT_AFTER_SECS: f64 = 2.0;
/// And at the next frame after this long, keyframe or not.
const CUT_BY_SECS: f64 = 4.0;
/// What the playlist says no piece is longer than.
const TARGET_DURATION: u32 = 5;
/// How far behind the newest piece the player starts and stays when at live.
const HOLD_BACK_SECS: f64 = 8.0;
/// A jump in the stream's clock larger than this is a new start, not time passing.
const CLOCK_JUMP_SECS: f64 = 30.0;
/// So is going back more than this. Frames out of order go back a fraction of a second.
const CLOCK_BACK_SECS: f64 = 1.0;
const PTS_WRAP: u64 = 1 << 33;
/// Without timestamps to go by, a piece ends at this size.
const BYTES_WITHOUT_CLOCK: usize = 1024 * 1024;
const MAX_PIECE_BYTES: usize = 16 * 1024 * 1024;
/// The playlist waits this long for its first pieces, so the player does not start on nothing.
const FIRST_WAIT: Duration = Duration::from_secs(20);
const FIRST_PIECES: usize = 2;
/// A read that waits this long counts as a dropped connection.
const READ_TIMEOUT: Duration = Duration::from_secs(15);
/// After a reconnect, the recorder waits at most this long for the new part to start.
const RESUME_WAIT: Duration = Duration::from_secs(8);

/// Whether a live stream can be recorded: MPEG-TS, as its address says. HLS has its own
/// window, and anything else might not be a stream this can cut.
pub fn recordable(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("");
    path.to_ascii_lowercase().ends_with(".ts") && (path.starts_with("http://") || path.starts_with("https://"))
}

/// How much of a channel to keep. The oldest pieces go once either is passed.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub max_bytes: u64,
    pub max_secs: f64,
}

/// One live channel being recorded and served. Stops, and deletes what it recorded, when dropped.
pub struct Timeshift {
    port: u16,
    token: String,
    shared: Arc<Shared>,
}

struct Shared {
    stop: AtomicBool,
    dir: PathBuf,
    ring: Mutex<Ring>,
    grew: Condvar,
}

#[derive(Default)]
struct Ring {
    pieces: VecDeque<Piece>,
    next_seq: u64,
    /// Joins dropped off the front, for the playlist's discontinuity count.
    dropped_joins: u64,
    bytes: u64,
    secs: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct Piece {
    seq: u64,
    secs: f64,
    bytes: u64,
    /// The stream was joined again before this piece, so its clock starts afresh.
    join: bool,
}

impl Timeshift {
    /// Starts recording `source` into a new folder under `base`, and serving it.
    pub fn start(source: &str, user_agent: Option<&str>, referrer: Option<&str>, base: &Path, limits: Limits) -> std::io::Result<Self> {
        clear_stale(base);
        let token = crate::sync::crypto::new_token();
        let dir = base.join(format!("ts-{token}"));
        std::fs::create_dir_all(&dir)?;
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared { stop: AtomicBool::new(false), dir, ring: Mutex::new(Ring::default()), grew: Condvar::new() });

        let serving = Arc::clone(&shared);
        let prefix = format!("/{token}/");
        std::thread::spawn(move || serve(listener, &prefix, &serving));

        let recording = Arc::clone(&shared);
        let (source, user_agent, referrer) = (source.to_string(), user_agent.map(str::to_string), referrer.map(str::to_string));
        std::thread::spawn(move || record(&source, user_agent.as_deref(), referrer.as_deref(), limits, &recording));
        Ok(Self { port, token, shared })
    }

    /// Where the player finds the channel, on this device only.
    pub fn playlist_url(&self) -> String {
        format!("http://127.0.0.1:{}/{}/live.m3u8", self.port, self.token)
    }

    /// The playlist or a piece by the name the playlist gives it, for a server that passes the
    /// channel on itself instead of sending its player to `playlist_url`, as the Sync Hub does.
    pub fn read(&self, name: &str) -> Option<(&'static str, Vec<u8>)> {
        content(&self.shared, name)
    }

    /// Seconds recorded and kept now.
    pub fn kept_secs(&self) -> f64 {
        self.shared.ring.lock().expect("timeshift").secs
    }
}

impl Drop for Timeshift {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.grew.notify_all();
        let _ = std::fs::remove_dir_all(&self.shared.dir);
    }
}

/// Folders left by a recording the app did not get to stop, such as when it was closed.
fn clear_stale(base: &Path) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let old = |path: &Path| {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > Duration::from_secs(600))
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("ts-")) && old(&path) {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

fn record(source: &str, user_agent: Option<&str>, referrer: Option<&str>, limits: Limits, shared: &Shared) {
    let client = match reqwest::blocking::Client::builder().connect_timeout(Duration::from_secs(10)).timeout(READ_TIMEOUT).build() {
        Ok(client) => client,
        Err(_) => return,
    };
    let mut cutter = Cutter::default();
    let mut joined_before = false;
    let mut failures = 0u32;
    let mut buffer = vec![0u8; 64 * 1024];
    while !shared.stop.load(Ordering::Relaxed) {
        let mut request = client.get(source);
        if let Some(agent) = user_agent {
            request = request.header(reqwest::header::USER_AGENT, agent);
        }
        if let Some(referrer) = referrer {
            request = request.header(reqwest::header::REFERER, referrer);
        }
        match request.send() {
            Ok(mut response) if response.status().is_success() => {
                if joined_before {
                    cutter.rejoin();
                }
                joined_before = true;
                let mut got = false;
                loop {
                    if shared.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    match response.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            got = true;
                            for piece in cutter.push(&buffer[..read]) {
                                keep(shared, piece, limits);
                            }
                        }
                    }
                }
                if let Some(piece) = cutter.flush() {
                    keep(shared, piece, limits);
                }
                failures = if got { 0 } else { failures + 1 };
            }
            _ => failures += 1,
        }
        // At once after a stream that played, a little longer after each that did not.
        let wait = Duration::from_secs(u64::from(failures.min(5)));
        let until = Instant::now() + wait;
        while Instant::now() < until && !shared.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Writes a finished piece and adds it to the list, dropping the oldest past the limits.
fn keep(shared: &Shared, cut: Cut, limits: Limits) {
    if shared.stop.load(Ordering::Relaxed) {
        return;
    }
    let mut ring = shared.ring.lock().expect("timeshift");
    let seq = ring.next_seq;
    if std::fs::write(shared.dir.join(piece_name(seq)), &cut.bytes).is_err() {
        return;
    }
    ring.next_seq += 1;
    ring.bytes += cut.bytes.len() as u64;
    ring.secs += cut.secs;
    ring.pieces.push_back(Piece { seq, secs: cut.secs, bytes: cut.bytes.len() as u64, join: cut.join });
    while ring.pieces.len() > FIRST_PIECES + 1 && (ring.bytes > limits.max_bytes || ring.secs > limits.max_secs) {
        let Some(old) = ring.pieces.pop_front() else {
            break;
        };
        ring.bytes -= old.bytes;
        ring.secs -= old.secs;
        if old.join {
            ring.dropped_joins += 1;
        }
        let _ = std::fs::remove_file(shared.dir.join(piece_name(old.seq)));
    }
    drop(ring);
    shared.grew.notify_all();
}

fn piece_name(seq: u64) -> String {
    format!("{seq}.ts")
}

fn playlist(ring: &Ring) -> String {
    let first = ring.pieces.front().map_or(ring.next_seq, |piece| piece.seq);
    let mut text = format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:{TARGET_DURATION}\n#EXT-X-SERVER-CONTROL:HOLD-BACK={HOLD_BACK_SECS:.1}\n#EXT-X-MEDIA-SEQUENCE:{first}\n#EXT-X-DISCONTINUITY-SEQUENCE:{}\n",
        ring.dropped_joins
    );
    for (index, piece) in ring.pieces.iter().enumerate() {
        // The first piece's join is already counted in the sequence above.
        if piece.join && index > 0 {
            text.push_str("#EXT-X-DISCONTINUITY\n");
        }
        text.push_str(&format!("#EXTINF:{:.3},\n{}\n", piece.secs, piece_name(piece.seq)));
    }
    text
}

fn serve(listener: TcpListener, prefix: &str, shared: &Arc<Shared>) {
    while !shared.stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let shared = Arc::clone(shared);
                let prefix = prefix.to_string();
                std::thread::spawn(move || {
                    let _ = answer(stream, &prefix, &shared);
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn answer(stream: TcpStream, prefix: &str, shared: &Shared) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
    }
    let target = first.split_whitespace().nth(1).unwrap_or("");
    let name = target.strip_prefix(prefix).unwrap_or("").split('?').next().unwrap_or("");
    let mut out = stream;
    match content(shared, name) {
        Some((kind, bytes)) => reply(&mut out, "200 OK", kind, &bytes),
        None => reply(&mut out, "404 Not Found", "text/plain", b"Gone."),
    }
}

/// `live.m3u8`, once the first pieces are in, or one piece by its name, with its media type.
fn content(shared: &Shared, name: &str) -> Option<(&'static str, Vec<u8>)> {
    if name == "live.m3u8" {
        let ring = shared.ring.lock().expect("timeshift");
        let (ring, _) = shared
            .grew
            .wait_timeout_while(ring, FIRST_WAIT, |ring| ring.pieces.len() < FIRST_PIECES && !shared.stop.load(Ordering::Relaxed))
            .expect("timeshift");
        return Some(("application/vnd.apple.mpegurl", playlist(&ring).into_bytes()));
    }
    let seq = name.strip_suffix(".ts")?.parse::<u64>().ok()?;
    let listed = shared.ring.lock().expect("timeshift").pieces.iter().any(|piece| piece.seq == seq);
    let bytes = std::fs::read(shared.dir.join(piece_name(seq))).ok().filter(|_| listed)?;
    Some(("video/mp2t", bytes))
}

fn reply(out: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(out, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len())?;
    out.write_all(body)?;
    out.flush()
}

/// A finished piece of the stream.
#[derive(Debug)]
struct Cut {
    bytes: Vec<u8>,
    secs: f64,
    join: bool,
}

/// Cuts an MPEG-TS stream into pieces at keyframes, measuring them by the stream's own clock.
#[derive(Default)]
struct Cutter {
    /// The start of a packet that has not all arrived.
    partial: Vec<u8>,
    piece: Vec<u8>,
    piece_start: Option<u64>,
    last_pts: Option<u64>,
    piece_started_at: Option<Instant>,
    pmt_pid: Option<u16>,
    /// The stream whose timestamps measure the pieces: the video, else the first sound.
    clock_pid: Option<u16>,
    clock_is_video: bool,
    /// The stream marks its keyframes, so pieces wait for one.
    marks_keyframes: bool,
    join_next: bool,
    /// After a reconnect: the clock recorded up to, and when the wait began. Panels often start
    /// a new connection a few seconds back in their buffer, and those seconds played twice, so
    /// what is already recorded is left out, and the new part starts on a keyframe.
    resume_after: Option<(u64, Instant)>,
    /// The streams the programme carries, and where in the piece each last began a frame.
    streams: Vec<u16>,
    frame_starts: Vec<(u16, usize)>,
    /// The latest tables naming the programme and its streams, so every piece can start with
    /// them, as a player joining at any piece needs.
    pat: Option<[u8; PACKET]>,
    pmt: Option<[u8; PACKET]>,
}

impl Cutter {
    fn push(&mut self, data: &[u8]) -> Vec<Cut> {
        let mut cuts = Vec::new();
        self.partial.extend_from_slice(data);
        let mut at = 0;
        while self.partial.len() - at >= PACKET {
            if self.partial[at] != SYNC {
                // Lost the packet boundary: find the next byte that starts two packets in a row.
                match (at + 1..self.partial.len()).find(|&i| self.partial[i] == SYNC && self.partial.get(i + PACKET).is_none_or(|next| *next == SYNC)) {
                    Some(found) => at = found,
                    None => {
                        at = self.partial.len();
                        break;
                    }
                }
                continue;
            }
            let packet: [u8; PACKET] = self.partial[at..at + PACKET].try_into().expect("a whole packet");
            if let Some(cut) = self.packet(&packet) {
                cuts.push(cut);
            }
            at += PACKET;
        }
        self.partial.drain(..at);
        cuts
    }

    fn packet(&mut self, packet: &[u8; PACKET]) -> Option<Cut> {
        let pid = (u16::from(packet[1] & 0x1F) << 8) | u16::from(packet[2]);
        let starts = packet[1] & 0x40 != 0;
        let control = (packet[3] >> 4) & 0x3;
        let has_adaptation = control & 0x2 != 0;
        let adaptation_len = if has_adaptation { usize::from(packet[4]) + 1 } else { 0 };
        let keyframe = has_adaptation && packet[4] > 0 && packet[5] & 0x40 != 0;
        let payload = (control & 0x1 != 0).then(|| packet.get(4 + adaptation_len..)).flatten().unwrap_or(&[]);
        if starts && pid == 0 {
            self.read_pat(payload);
            self.pat = Some(*packet);
        } else if starts && Some(pid) == self.pmt_pid {
            self.read_pmt(payload);
            self.pmt = Some(*packet);
        }
        if let Some((after, waiting_since)) = self.resume_after {
            if !(starts && Some(pid) == self.clock_pid) {
                return None;
            }
            let pts = pes_pts(payload)?;
            let step = secs_between(after, pts);
            let waited = waiting_since.elapsed() >= RESUME_WAIT;
            // A clock far behind is a new start, and keeps everything.
            let repeated = step <= 0.0 && step > -CLOCK_JUMP_SECS;
            let may_start = keyframe || !self.clock_is_video || !self.marks_keyframes;
            if !waited && (repeated || !may_start) {
                return None;
            }
            self.resume_after = None;
        }
        let mut cut = None;
        if starts && Some(pid) == self.clock_pid {
            if keyframe && self.clock_is_video {
                self.marks_keyframes = true;
            }
            if let Some(pts) = pes_pts(payload) {
                cut = self.at_frame(pts, keyframe || !self.clock_is_video || !self.marks_keyframes);
            }
        }
        if cut.is_none() && self.clock_pid.is_none() && self.piece.len() >= BYTES_WITHOUT_CLOCK {
            // No clock found: pieces by size, measured by the time they took to arrive.
            cut = self.finish(None);
        }
        if cut.is_none() && self.piece.len() >= MAX_PIECE_BYTES {
            cut = self.finish(None);
        }
        if self.piece.is_empty() {
            self.piece_started_at = Some(Instant::now());
            self.frame_starts.clear();
            if pid != 0 {
                if let (Some(pat), Some(pmt)) = (self.pat, self.pmt) {
                    self.piece.extend_from_slice(&pat);
                    self.piece.extend_from_slice(&pmt);
                }
            }
        }
        if starts && self.streams.contains(&pid) {
            let at = self.piece.len();
            match self.frame_starts.iter_mut().find(|(known, _)| *known == pid) {
                Some(entry) => entry.1 = at,
                None => self.frame_starts.push((pid, at)),
            }
        }
        self.piece.extend_from_slice(packet);
        cut
    }

    /// A new frame begins: maybe end the piece before it.
    fn at_frame(&mut self, pts: u64, may_cut: bool) -> Option<Cut> {
        let Some(start) = self.piece_start else {
            self.piece_start = Some(pts);
            self.last_pts = Some(pts);
            return None;
        };
        let since = secs_between(start, pts);
        let jumped = self.last_pts.is_some_and(|last| {
            let step = secs_between(last, pts);
            step > CLOCK_JUMP_SECS || step < -CLOCK_BACK_SECS
        });
        if jumped {
            // The stream's clock started again: what came before ends here, measured by the old
            // clock, and the player is told to start its clock afresh.
            self.drop_open_frames();
            let cut = self.finish(None);
            self.last_pts = Some(pts);
            self.join_next = true;
            self.piece_start = Some(pts);
            return cut;
        }
        self.last_pts = Some(pts);
        if (since >= CUT_AFTER_SECS && may_cut) || since >= CUT_BY_SECS {
            let cut = self.finish(Some(since));
            self.piece_start = Some(pts);
            return cut;
        }
        None
    }

    /// Ends the piece so far. Without a length from the clock, it is the time it took to arrive.
    fn finish(&mut self, secs: Option<f64>) -> Option<Cut> {
        if self.piece.is_empty() {
            return None;
        }
        let secs = secs
            .or_else(|| match (self.piece_start, self.last_pts) {
                (Some(start), Some(last)) if secs_between(start, last) > 0.0 && secs_between(start, last) < CLOCK_JUMP_SECS => {
                    Some(secs_between(start, last))
                }
                _ => None,
            })
            .unwrap_or_else(|| self.piece_started_at.map_or(1.0, |at| at.elapsed().as_secs_f64()))
            .clamp(0.04, f64::from(TARGET_DURATION));
        let cut = Cut { bytes: std::mem::take(&mut self.piece), secs, join: std::mem::take(&mut self.join_next) };
        Some(cut)
    }

    /// What is left when the connection ends.
    fn flush(&mut self) -> Option<Cut> {
        self.partial.clear();
        self.drop_open_frames();
        let cut = self.finish(None);
        self.piece_start = None;
        cut
    }

    /// Before a join, the piece ends where its last frames began, since those may be cut short,
    /// and a player starting its clock afresh would decode them broken.
    fn drop_open_frames(&mut self) {
        if let Some(earliest) = self.frame_starts.iter().map(|(_, at)| *at).filter(|at| *at > 0).min() {
            self.piece.truncate(earliest);
        }
        self.frame_starts.clear();
    }

    /// The connection was made again: the next piece starts a new clock.
    fn rejoin(&mut self) {
        self.resume_after = self.last_pts.filter(|_| self.clock_pid.is_some()).map(|pts| (pts, Instant::now()));
        self.partial.clear();
        self.piece.clear();
        self.piece_start = None;
        self.last_pts = None;
        self.join_next = true;
    }

    fn read_pat(&mut self, payload: &[u8]) {
        let Some(section) = section(payload) else {
            return;
        };
        // Programs start after the 8-byte header and stop before the 4-byte check.
        let mut at = 8;
        while at + 4 <= section.len().saturating_sub(4) {
            let program = u16::from_be_bytes([section[at], section[at + 1]]);
            let pid = (u16::from(section[at + 2] & 0x1F) << 8) | u16::from(section[at + 3]);
            if program != 0 {
                self.pmt_pid = Some(pid);
                return;
            }
            at += 4;
        }
    }

    fn read_pmt(&mut self, payload: &[u8]) {
        let Some(section) = section(payload) else {
            return;
        };
        if section.len() < 12 {
            return;
        }
        let info_len = usize::from(u16::from_be_bytes([section[10], section[11]]) & 0x0FFF);
        let mut at = 12 + info_len;
        let mut video = None;
        let mut sound = None;
        self.streams.clear();
        while at + 5 <= section.len().saturating_sub(4) {
            let kind = section[at];
            let pid = (u16::from(section[at + 1] & 0x1F) << 8) | u16::from(section[at + 2]);
            let es_len = usize::from(u16::from_be_bytes([section[at + 3], section[at + 4]]) & 0x0FFF);
            self.streams.push(pid);
            match kind {
                0x01 | 0x02 | 0x10 | 0x1B | 0x24 | 0x42 | 0xD1 | 0xEA if video.is_none() => video = Some(pid),
                0x03 | 0x04 | 0x0F | 0x11 | 0x81 | 0x87 if sound.is_none() => sound = Some(pid),
                _ => {}
            }
            at += 5 + es_len;
        }
        if let Some(pid) = video {
            self.clock_is_video = true;
            self.clock_pid = Some(pid);
        } else if let Some(pid) = sound {
            self.clock_is_video = false;
            self.clock_pid = Some(pid);
        }
    }
}

/// A table's section, after the pointer field, cut to its stated length.
fn section(payload: &[u8]) -> Option<&[u8]> {
    let pointer = usize::from(*payload.first()?);
    let table = payload.get(1 + pointer..)?;
    if table.len() < 3 {
        return None;
    }
    let length = usize::from(u16::from_be_bytes([table[1], table[2]]) & 0x0FFF);
    table.get(..(3 + length).min(table.len()))
}

/// The presentation time a PES packet starts with, in 90 kHz ticks.
fn pes_pts(payload: &[u8]) -> Option<u64> {
    if payload.len() < 14 || payload[..3] != [0, 0, 1] || payload[7] & 0x80 == 0 {
        return None;
    }
    let p = &payload[9..14];
    Some(
        (u64::from(p[0] & 0x0E) << 29) | (u64::from(p[1]) << 22) | (u64::from(p[2] & 0xFE) << 14) | (u64::from(p[3]) << 7) | (u64::from(p[4]) >> 1),
    )
}

/// Seconds from one timestamp to another, across the 33-bit wrap. Negative when it went back.
fn secs_between(from: u64, to: u64) -> f64 {
    let ahead = (to + PTS_WRAP - from) % PTS_WRAP;
    let ticks = if ahead > PTS_WRAP / 2 { ahead as i64 - PTS_WRAP as i64 } else { ahead as i64 };
    ticks as f64 / 90_000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny stream: PAT and PMT naming H.264 on PID 0x100, then one video frame every 40 ms,
    /// a keyframe each second, starting at `pts`.
    fn stream(frames: u64, pts: u64) -> Vec<u8> {
        let mut out = Vec::new();
        let psi = |pid: u16, body: &[u8]| {
            let mut packet = vec![SYNC, 0x40 | (pid >> 8) as u8, pid as u8, 0x10, 0];
            packet.extend_from_slice(body);
            packet.resize(PACKET, 0xFF);
            packet
        };
        // PAT: program 1 on PID 0x1000.
        let pat = psi(0, &[0x00, 0xB0, 13, 0, 1, 0xC1, 0, 0, 0, 1, 0xF0, 0x00, 0, 0, 0, 0]);
        // PMT: no program info, one H.264 stream on PID 0x100.
        let pmt = psi(0x1000, &[0x02, 0xB0, 18, 0, 1, 0xC1, 0, 0, 0xE1, 0x00, 0xF0, 0, 0x1B, 0xE1, 0x00, 0xF0, 0, 0, 0, 0, 0]);
        for frame in 0..frames {
            if frame % 25 == 0 {
                out.extend_from_slice(&pat);
                out.extend_from_slice(&pmt);
            }
            let at = (pts + frame * 3600) % PTS_WRAP;
            let keyframe = frame % 25 == 0;
            let mut packet = vec![SYNC, 0x41, 0x00, 0x30, 7, if keyframe { 0x40 } else { 0 }, 0, 0, 0, 0, 0, 0];
            packet.extend_from_slice(&[0, 0, 1, 0xE0, 0, 0, 0x80, 0x80, 5]);
            packet.extend_from_slice(&[
                0x21 | (((at >> 30) & 0x07) << 1) as u8,
                (at >> 22) as u8,
                0x01 | (((at >> 15) & 0x7F) << 1) as u8,
                (at >> 7) as u8,
                0x01 | ((at & 0x7F) << 1) as u8,
            ]);
            packet.resize(PACKET, 0xAA);
            out.extend_from_slice(&packet);
        }
        out
    }

    #[test]
    fn only_mpeg_ts_addresses_are_recorded() {
        assert!(recordable("http://panel:8080/live/user/pass/101.ts"));
        assert!(recordable("https://cdn.example/channel.TS?token=1"));
        assert!(!recordable("http://panel/live/user/pass/101.m3u8"));
        assert!(!recordable("http://panel/movie/1.mp4"));
        assert!(!recordable("rtmp://host/stream.ts"));
    }

    #[test]
    fn pieces_end_at_keyframes_and_are_measured_by_the_stream() {
        let mut cutter = Cutter::default();
        // Ten seconds, fed in awkward sizes.
        let data = stream(250, 900_000);
        let mut cuts = Vec::new();
        for chunk in data.chunks(1000) {
            cuts.extend(cutter.push(chunk));
        }
        cuts.extend(cutter.flush());
        assert!(cuts.len() >= 4, "{}", cuts.len());
        for cut in &cuts[..cuts.len() - 1] {
            assert!((cut.secs - 2.0).abs() < 0.05, "{}", cut.secs);
            assert_eq!(cut.bytes[0], SYNC);
            assert_eq!(cut.bytes.len() % PACKET, 0);
            assert!(!cut.join);
        }
        let total: f64 = cuts.iter().map(|cut| cut.secs).sum();
        assert!((total - 9.96).abs() < 0.1, "{total}");
    }

    #[test]
    fn the_clock_wrapping_is_time_passing_and_a_jump_is_a_new_start() {
        assert!((secs_between(PTS_WRAP - 90_000, 90_000) - 2.0).abs() < 1e-9);
        assert!((secs_between(90_000, 0) + 1.0).abs() < 1e-9);

        let mut cutter = Cutter::default();
        let mut cuts = cutter.push(&stream(100, PTS_WRAP - 90_000));
        cuts.extend(cutter.push(&stream(100, 50_000_000)));
        cuts.extend(cutter.flush());
        assert!(cuts.iter().all(|cut| cut.secs <= f64::from(TARGET_DURATION)));
        assert_eq!(cuts.iter().filter(|cut| cut.join).count(), 1, "one new start");

        // A stream looping a recording goes back in time at each loop.
        let mut cutter = Cutter::default();
        let mut cuts = cutter.push(&stream(100, 900_000));
        cuts.extend(cutter.push(&stream(100, 900_000)));
        cuts.extend(cutter.flush());
        assert_eq!(cuts.iter().filter(|cut| cut.join).count(), 1, "the loop is a new start");
        let before_loop = cuts.iter().position(|cut| cut.join).unwrap() - 1;
        assert!(cuts[before_loop].secs < 2.0, "measured by the old clock: {}", cuts[before_loop].secs);
        // It ends before its last frame began, which may be cut short.
        assert_eq!(cuts[before_loop].bytes.len() % PACKET, 0);
        assert!(cuts.iter().all(|cut| cut.bytes.len() < 100 * PACKET));
    }

    #[test]
    fn a_rejoin_is_marked_and_a_lost_boundary_is_found_again() {
        let mut cutter = Cutter::default();
        let mut cuts = cutter.push(&stream(60, 0));
        cuts.extend(cutter.flush());
        cutter.rejoin();
        let mut late = vec![1, 2, 3];
        late.extend(stream(60, 9_000_000));
        cuts.extend(cutter.push(&late));
        cuts.extend(cutter.flush());
        let joins: Vec<bool> = cuts.iter().map(|cut| cut.join).collect();
        assert_eq!(joins.iter().filter(|join| **join).count(), 1);
        assert!(cuts.iter().all(|cut| cut.bytes[0] == SYNC));
    }

    /// The clock of every frame the pieces hold, in order.
    fn frame_clocks(cuts: &[Cut]) -> Vec<u64> {
        let mut clocks = Vec::new();
        for cut in cuts {
            for packet in cut.bytes.chunks(PACKET) {
                let pid = (u16::from(packet[1] & 0x1F) << 8) | u16::from(packet[2]);
                if pid == 0x100 && packet[1] & 0x40 != 0 {
                    let adaptation = if packet[3] & 0x20 != 0 { usize::from(packet[4]) + 1 } else { 0 };
                    clocks.extend(pes_pts(&packet[4 + adaptation..]));
                }
            }
        }
        clocks
    }

    #[test]
    fn what_the_panel_sends_again_after_a_reconnect_is_recorded_once() {
        // Four seconds, then the panel drops the connection and starts the next one 1.6 seconds
        // back in its buffer, as panels do: those seconds played twice.
        let mut cutter = Cutter::default();
        let mut cuts = cutter.push(&stream(100, 900_000));
        cuts.extend(cutter.flush());
        cutter.rejoin();
        cuts.extend(cutter.push(&stream(140, 900_000 + 60 * 3600)));
        cuts.extend(cutter.flush());
        let clocks = frame_clocks(&cuts);
        assert!(clocks.windows(2).all(|pair| pair[1] > pair[0]), "a frame came again: {clocks:?}");
        assert!(clocks.contains(&(900_000 + 198 * 3600)), "the new part is kept");
        assert_eq!(cuts.iter().filter(|cut| cut.join).count(), 1);
        // The piece after the join starts on a keyframe, so no frame decodes broken.
        let after = cuts.iter().position(|cut| cut.join).unwrap();
        assert_eq!(frame_clocks(&cuts[after..after + 1])[0], 900_000 + 110 * 3600);

        // A panel whose clock starts again from nothing after a reconnect keeps it all.
        let mut cutter = Cutter::default();
        let mut cuts = cutter.push(&stream(100, 90_000_000));
        cuts.extend(cutter.flush());
        cutter.rejoin();
        cuts.extend(cutter.push(&stream(100, 0)));
        cuts.extend(cutter.flush());
        assert!(frame_clocks(&cuts).contains(&0));
    }

    #[test]
    fn the_playlist_drops_the_oldest_and_counts_the_joins_it_dropped() {
        let dir = std::env::temp_dir().join(format!("openiptv-ts-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shared = Shared { stop: AtomicBool::new(false), dir: dir.clone(), ring: Mutex::new(Ring::default()), grew: Condvar::new() };
        let limits = Limits { max_bytes: u64::MAX, max_secs: 8.0 };
        for index in 0..8 {
            keep(&shared, Cut { bytes: vec![SYNC; PACKET], secs: 2.0, join: index == 1 || index == 6 }, limits);
        }
        let ring = shared.ring.lock().unwrap();
        let text = playlist(&ring);
        assert!(text.contains("#EXT-X-MEDIA-SEQUENCE:4\n"), "{text}");
        assert!(text.contains("#EXT-X-DISCONTINUITY-SEQUENCE:1\n"), "{text}");
        assert_eq!(text.matches("#EXT-X-DISCONTINUITY\n").count(), 1, "{text}");
        assert!(!dir.join("0.ts").exists() && dir.join("7.ts").exists());
        drop(ring);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_channel_is_recorded_and_served_as_a_live_playlist() {
        // A panel that sends 6 seconds of stream, then closes, then sends more.
        let panel = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = panel.local_addr().unwrap();
        std::thread::spawn(move || {
            for (round, start) in [0u64, 20_000_000].into_iter().enumerate() {
                let Ok((mut stream, _)) = panel.accept() else { return };
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                let body = stream_bytes(round, start);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nContent-Length: {}\r\n\r\n", body.len());
                let _ = stream.write_all(&body);
            }
        });
        fn stream_bytes(_round: usize, start: u64) -> Vec<u8> {
            super::tests::stream(150, start)
        }
        let base = std::env::temp_dir().join(format!("openiptv-ts-live-{}", std::process::id()));
        let shift = Timeshift::start(&format!("http://{address}/live/1.ts"), Some("test"), None, &base, Limits { max_bytes: 1 << 30, max_secs: 600.0 }).unwrap();
        let client = reqwest::blocking::Client::new();
        let text = client.get(shift.playlist_url()).send().unwrap().text().unwrap();
        assert!(text.starts_with("#EXTM3U") && text.contains("#EXTINF:"), "{text}");
        // Both connections arrive, joined by one discontinuity.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut text = String::new();
        while Instant::now() < deadline {
            text = client.get(shift.playlist_url()).send().unwrap().text().unwrap();
            if text.contains("#EXT-X-DISCONTINUITY\n") && text.matches("#EXTINF:").count() >= 6 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(text.contains("#EXT-X-DISCONTINUITY\n"), "{text}");
        let first = text.lines().find(|line| line.ends_with(".ts")).unwrap();
        let piece_url = shift.playlist_url().replace("live.m3u8", first);
        let piece = client.get(&piece_url).send().unwrap().bytes().unwrap();
        assert_eq!(piece[0], SYNC);
        assert!(shift.kept_secs() > 8.0);
        let folder = shift.shared.dir.clone();
        drop(shift);
        assert!(!folder.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
