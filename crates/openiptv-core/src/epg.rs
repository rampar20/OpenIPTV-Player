//! Programme guides from XMLTV files. Xtream's per-channel listing is in `xtream`.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};

use chrono::NaiveDateTime;
use flate2::bufread::GzDecoder;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programme {
    /// Unix seconds.
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub description: String,
}

/// Oldest and newest programme worth keeping. Full guides can run to gigabytes
/// and catch-up rarely reaches further back than two weeks.
pub fn guide_window(now: i64) -> (i64, i64) {
    (now - 15 * 86_400, now + 4 * 86_400)
}

#[derive(Debug, Default)]
pub struct EpgData {
    by_channel: HashMap<String, Vec<Programme>>,
    /// Normalized `display-name` to channel id, for playlists without a `tvg-id`.
    names: HashMap<String, String>,
}

impl EpgData {
    pub fn is_empty(&self) -> bool {
        self.by_channel.is_empty()
    }

    pub fn merge(&mut self, other: EpgData) {
        for (channel, programmes) in other.by_channel {
            self.by_channel.entry(channel).or_insert(programmes);
        }
        for (name, channel) in other.names {
            self.names.entry(name).or_insert(channel);
        }
    }

    /// Every channel with programmes, by its id in lower case.
    pub fn channel_ids(&self) -> impl Iterator<Item = &String> {
        self.by_channel.keys()
    }

    /// One channel's programmes by its id in lower case, as `channel_ids` gives it.
    pub fn programmes_of(&self, channel: &str) -> &[Programme] {
        self.by_channel.get(channel).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The guide id wins. The channel title is the fallback, because many M3U lists leave `tvg-id` out.
    pub fn programmes(&self, epg_id: Option<&str>, title: &str) -> &[Programme] {
        let by_id = epg_id
            .map(|id| id.trim().to_ascii_lowercase())
            .filter(|id| !id.is_empty())
            .and_then(|id| self.by_channel.get(&id));
        by_id
            .or_else(|| {
                let channel = self.names.get(&normalize_name(title))?;
                self.by_channel.get(channel)
            })
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

fn normalize_name(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// XMLTV times are `YYYYMMDDHHMMSS +ZZZZ`. A missing zone means UTC.
pub fn parse_xmltv_time(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    let stamp = raw.get(..14)?;
    let utc = NaiveDateTime::parse_from_str(stamp, "%Y%m%d%H%M%S").ok()?.and_utc().timestamp();
    let zone = raw[14..].trim();
    if zone.is_empty() {
        return Some(utc);
    }
    let (sign, digits) = match zone.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return Some(utc),
    };
    let hours: i64 = digits.get(..2)?.parse().ok()?;
    let minutes: i64 = digits.get(2..4)?.parse().ok()?;
    Some(utc - sign * (hours * 3600 + minutes * 60))
}

fn attr(tag: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    tag.attributes()
        .flatten()
        .find(|attribute| attribute.key.as_ref() == name)
        .and_then(|attribute| attribute.unescape_value().ok())
        .map(|value| value.into_owned())
}

#[derive(Clone, Copy, PartialEq)]
enum Capture {
    Nothing,
    DisplayName,
    Title,
    Description,
}

/// Reads the file as a stream and keeps only programmes inside `window`.
/// A file cut off partway still yields what was read before the damage.
pub fn parse_xmltv(reader: impl BufRead, window: (i64, i64)) -> Result<EpgData> {
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);
    let mut data = EpgData::default();
    let mut buf = Vec::new();
    let mut capture = Capture::Nothing;
    let mut channel_id: Option<String> = None;
    let mut current: Option<(String, Programme)> = None;
    loop {
        let event = match xml.read_event_into(&mut buf) {
            Ok(event) => event,
            Err(err) if data.is_empty() => return Err(Error::Epg(err.to_string())),
            Err(_) => break,
        };
        match event {
            Event::Start(tag) => match tag.name().as_ref() {
                b"channel" => channel_id = attr(&tag, b"id").map(|id| id.trim().to_ascii_lowercase()),
                b"display-name" if channel_id.is_some() => capture = Capture::DisplayName,
                b"programme" => current = start_programme(&tag, window),
                b"title" if current.is_some() => capture = Capture::Title,
                b"desc" if current.is_some() => capture = Capture::Description,
                _ => {}
            },
            Event::Text(text) => {
                if let Ok(text) = text.unescape() {
                    keep_text(&mut data, capture, &channel_id, &mut current, &text);
                }
            }
            Event::CData(text) => {
                let text = String::from_utf8_lossy(&text).into_owned();
                keep_text(&mut data, capture, &channel_id, &mut current, &text);
            }
            Event::End(tag) => match tag.name().as_ref() {
                b"channel" => channel_id = None,
                b"programme" => {
                    if let Some((channel, programme)) = current.take() {
                        if !programme.title.is_empty() {
                            data.by_channel.entry(channel).or_default().push(programme);
                        }
                    }
                }
                b"display-name" | b"title" | b"desc" => capture = Capture::Nothing,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    for programmes in data.by_channel.values_mut() {
        programmes.sort_by_key(|programme| programme.start);
        programmes.dedup_by_key(|programme| programme.start);
    }
    Ok(data)
}

fn start_programme(tag: &BytesStart<'_>, window: (i64, i64)) -> Option<(String, Programme)> {
    let start = parse_xmltv_time(&attr(tag, b"start")?)?;
    let stop = parse_xmltv_time(&attr(tag, b"stop")?)?;
    if stop < window.0 || start > window.1 {
        return None;
    }
    let channel = attr(tag, b"channel")?.trim().to_ascii_lowercase();
    Some((
        channel,
        Programme {
            start,
            stop,
            title: String::new(),
            description: String::new(),
        },
    ))
}

fn keep_text(
    data: &mut EpgData,
    capture: Capture,
    channel_id: &Option<String>,
    current: &mut Option<(String, Programme)>,
    text: &str,
) {
    match capture {
        Capture::DisplayName => {
            if let Some(id) = channel_id {
                data.names.entry(normalize_name(text)).or_insert_with(|| id.clone());
            }
        }
        Capture::Title => {
            if let Some((_, programme)) = current {
                if programme.title.is_empty() {
                    programme.title = text.to_string();
                }
            }
        }
        Capture::Description => {
            if let Some((_, programme)) = current {
                if programme.description.is_empty() {
                    programme.description = text.to_string();
                }
            }
        }
        Capture::Nothing => {}
    }
}

/// Fetch one guide, plain or gzip. Guide files are often served as `.xml.gz`
/// with no `Content-Encoding`, so the check is on the first bytes.
pub fn fetch_xmltv(url: &str, user_agent: &str, window: (i64, i64)) -> Result<EpgData> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(user_agent)
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let response = client.get(url).send()?.error_for_status()?;
    read_xmltv(BufReader::new(response), window)
}

fn read_xmltv(mut reader: impl BufRead, window: (i64, i64)) -> Result<EpgData> {
    let gzipped = reader
        .fill_buf()
        .map_err(|err| Error::Epg(err.to_string()))?
        .starts_with(&[0x1f, 0x8b]);
    if gzipped {
        parse_xmltv(BufReader::new(GzDecoder::new(reader)), window)
    } else {
        parse_xmltv(reader, window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const WIDE: (i64, i64) = (0, i64::MAX);
    const GUIDE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="BBC1.uk"><display-name>BBC One</display-name><display-name>BBC 1 HD</display-name></channel>
  <programme start="20260101120000 +0000" stop="20260101130000 +0000" channel="BBC1.uk">
    <title lang="en">Noon &amp; News</title><title lang="fr">Midi</title>
    <desc>Daily <![CDATA[bulletin]]></desc>
  </programme>
  <programme start="20260101110000 +0100" stop="20260101120000 +0000" channel="bbc1.uk"><title>Earlier</title></programme>
  <programme start="20260101120000 +0000" stop="20260101130000 +0000" channel="other"><title><![CDATA[Other show]]></title></programme>
</tv>"#;

    #[test]
    fn times_honor_the_zone() {
        assert_eq!(parse_xmltv_time("20260101120000 +0000"), Some(1_767_268_800));
        assert_eq!(parse_xmltv_time("20260101130000 +0100"), Some(1_767_268_800));
        assert_eq!(parse_xmltv_time("20260101070000 -0500"), Some(1_767_268_800));
        assert_eq!(parse_xmltv_time("20260101120000"), Some(1_767_268_800));
        assert_eq!(parse_xmltv_time("soon"), None);
    }

    #[test]
    fn parses_programmes_and_finds_them_by_id_or_name() {
        let data = parse_xmltv(GUIDE.as_bytes(), WIDE).unwrap();
        let by_id = data.programmes(Some(" bbc1.UK "), "unrelated");
        assert_eq!(by_id.len(), 2);
        assert_eq!(by_id[0].title, "Earlier");
        assert_eq!(by_id[1].title, "Noon & News");
        assert_eq!(by_id[1].description, "Daily");
        assert_eq!(data.programmes(None, "BBC-1 hd").len(), 2);
        assert_eq!(data.programmes(Some("missing"), "bbc one").len(), 2);
        assert_eq!(data.programmes(Some("other"), "x")[0].title, "Other show");
        assert!(data.programmes(Some("missing"), "missing").is_empty());
    }

    #[test]
    fn programmes_outside_the_window_are_dropped() {
        let data = parse_xmltv(GUIDE.as_bytes(), (1_767_272_400, i64::MAX)).unwrap();
        assert_eq!(data.programmes(Some("bbc1.uk"), "").len(), 1);
        let none = parse_xmltv(GUIDE.as_bytes(), (0, 10)).unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn gzip_is_detected_from_the_bytes() {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(GUIDE.as_bytes()).unwrap();
        let gz = encoder.finish().unwrap();
        assert_eq!(read_xmltv(gz.as_slice(), WIDE).unwrap().programmes(Some("other"), "").len(), 1);
        assert_eq!(read_xmltv(GUIDE.as_bytes(), WIDE).unwrap().programmes(Some("other"), "").len(), 1);
    }

    #[test]
    fn a_truncated_file_keeps_what_was_read() {
        let cut = GUIDE.split("<programme start=\"20260101110000").next().unwrap().to_string() + "</wrong>";
        let data = parse_xmltv(cut.as_bytes(), WIDE).unwrap();
        assert_eq!(data.programmes(Some("bbc1.uk"), "").len(), 1);
    }
}
