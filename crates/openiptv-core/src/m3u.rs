use crate::error::Result;
use serde::{Deserialize, Serialize};

/// One entry from an extended M3U playlist (`#EXTINF` + URL).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct M3uEntry {
    pub title: String,
    pub url: String,
    pub duration_secs: Option<i64>,
    pub tvg_id: Option<String>,
    pub tvg_name: Option<String>,
    pub tvg_logo: Option<String>,
    pub group_title: Option<String>,
    pub user_agent: Option<String>,
    pub referrer: Option<String>,
    pub catchup_mode: Option<String>,
    pub catchup_source: Option<String>,
    pub catchup_days: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct M3uPlaylist {
    pub entries: Vec<M3uEntry>,
    /// Guide URL from the `#EXTM3U` line. May list several, separated by commas.
    pub epg_url: Option<String>,
}

pub fn parse_m3u(text: &str) -> Result<M3uPlaylist> {
    let mut entries = Vec::new();
    let mut pending: Option<M3uEntry> = None;
    let mut epg_url = None;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTM3U") {
            for (key, value) in parse_attrs(rest) {
                if matches!(key.as_str(), "url-tvg" | "x-tvg-url") && epg_url.is_none() && !value.trim().is_empty() {
                    epg_url = Some(value);
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            pending = Some(parse_extinf(rest));
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTVLCOPT:") {
            if let Some(entry) = pending.as_mut() {
                apply_vlc_opt(entry, rest);
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        if let Some(mut entry) = pending.take() {
            entry.url = line.to_string();
            if entry.title.is_empty() {
                entry.title = entry.tvg_name.clone().unwrap_or_else(|| entry.url.clone());
            }
            entries.push(entry);
        } else {
            entries.push(M3uEntry {
                title: line.to_string(),
                url: line.to_string(),
                ..M3uEntry::default()
            });
        }
    }

    Ok(M3uPlaylist { entries, epg_url })
}

/// The title starts after the first comma outside a quoted attribute, so it may
/// contain commas itself. A line with no title leaves it empty.
fn split_extinf(rest: &str) -> (&str, &str) {
    let mut quoted = false;
    for (index, ch) in rest.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            ',' if !quoted => return (&rest[..index], &rest[index + 1..]),
            _ => {}
        }
    }
    if quoted {
        // An unclosed quote hides the separator. The last comma is the best guess.
        return rest.rsplit_once(',').unwrap_or((rest, ""));
    }
    (rest, "")
}

fn parse_extinf(rest: &str) -> M3uEntry {
    let (meta, title) = split_extinf(rest);
    let mut duration_secs = None;
    let mut tvg_id = None;
    let mut tvg_name = None;
    let mut tvg_logo = None;
    let mut group_title = None;
    let mut user_agent = None;
    let mut referrer = None;
    let mut catchup_mode = None;
    let mut catchup_source = None;
    let mut catchup_days = None;
    let mut tvg_rec = None;

    let mut tokens = meta.split_whitespace();
    if let Some(first) = tokens.next() {
        if let Ok(n) = first.parse::<i64>() {
            duration_secs = Some(n);
        }
    }
    let attr_src = if duration_secs.is_some() {
        meta.split_once(char::is_whitespace).map(|x| x.1).unwrap_or("")
    } else {
        meta
    };
    for (key, value) in parse_attrs(attr_src) {
        match key.as_str() {
            "tvg-id" => tvg_id = Some(value),
            "tvg-name" => tvg_name = Some(value),
            "tvg-logo" => tvg_logo = Some(value),
            "group-title" => group_title = Some(value),
            "http-user-agent" | "user-agent" => user_agent = Some(value),
            "http-referrer" | "http-referer" => referrer = Some(value),
            "catchup" | "catchup-type" => catchup_mode = Some(value),
            "catchup-source" => catchup_source = Some(value),
            "catchup-days" => catchup_days = Some(value),
            "tvg-rec" => tvg_rec = Some(value),
            _ => {}
        }
    }

    M3uEntry {
        title: title.trim().to_string(),
        url: String::new(),
        duration_secs,
        tvg_id,
        tvg_name,
        tvg_logo,
        group_title,
        user_agent,
        referrer,
        catchup_mode,
        catchup_source,
        catchup_days: catchup_days.or(tvg_rec),
    }
}

fn apply_vlc_opt(entry: &mut M3uEntry, rest: &str) {
    let rest = rest.trim();
    if let Some(value) = rest.strip_prefix("http-user-agent=") {
        entry.user_agent = Some(clean_opt(value));
    } else if let Some(value) = rest
        .strip_prefix("http-referrer=")
        .or_else(|| rest.strip_prefix("http-referer="))
    {
        entry.referrer = Some(clean_opt(value));
    }
}

fn clean_opt(value: &str) -> String {
    value.trim().trim_matches('"').to_string()
}

fn parse_attrs(src: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key = src[key_start..i].trim().to_string();
        i += 1;
        if i >= bytes.len() {
            break;
        }
        let value = if bytes[i] == b'"' {
            i += 1;
            let v_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let v = src[v_start..i].to_string();
            if i < bytes.len() {
                i += 1;
            }
            v
        } else {
            let v_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            src[v_start..i].to_string()
        };
        if !key.is_empty() {
            out.push((key, value));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_extended_m3u() {
        let text = r#"#EXTM3U
#EXTINF:-1 tvg-id="bbc1" tvg-name="BBC One" tvg-logo="http://logo/bbc.png" http-user-agent="VLC/3.0" group-title="UK",BBC One
#EXTVLCOPT:http-referrer=https://example.invalid/player
http://example.invalid/live/bbc1.m3u8
#EXTINF:120,Trailer
http://example.invalid/vod/trailer.mp4
"#;
        let playlist = parse_m3u(text).unwrap();
        assert_eq!(playlist.entries.len(), 2);
        assert_eq!(playlist.entries[0].title, "BBC One");
        assert_eq!(playlist.entries[0].tvg_id.as_deref(), Some("bbc1"));
        assert_eq!(playlist.entries[0].group_title.as_deref(), Some("UK"));
        assert_eq!(playlist.entries[0].user_agent.as_deref(), Some("VLC/3.0"));
        assert_eq!(playlist.entries[0].referrer.as_deref(), Some("https://example.invalid/player"));
        assert_eq!(playlist.entries[1].duration_secs, Some(120));
    }

    #[test]
    fn reads_the_guide_url_and_catchup_attributes() {
        let text = r#"#EXTM3U x-tvg-url="http://g.invalid/a.xml.gz" refresh="3600"
#EXTINF:-1 tvg-id="a" catchup="flussonic" catchup-days="5" catchup-source="http://c/{utc}",A
http://example.invalid/a.m3u8
#EXTINF:-1 tvg-rec="3",B
http://example.invalid/b.m3u8
"#;
        let playlist = parse_m3u(text).unwrap();
        assert_eq!(playlist.epg_url.as_deref(), Some("http://g.invalid/a.xml.gz"));
        assert_eq!(playlist.entries[0].catchup_mode.as_deref(), Some("flussonic"));
        assert_eq!(playlist.entries[0].catchup_source.as_deref(), Some("http://c/{utc}"));
        assert_eq!(playlist.entries[0].catchup_days.as_deref(), Some("5"));
        assert_eq!(playlist.entries[1].catchup_days.as_deref(), Some("3"));
        assert_eq!(parse_m3u("#EXTM3U\n").unwrap().epg_url, None);
    }

    #[test]
    fn titles_keep_their_commas() {
        let text = r#"#EXTM3U
#EXTINF:-1 tvg-name="News, World" group-title="UK, News",Hello, World, Tonight
http://example.invalid/a.m3u8
"#;
        let entry = &parse_m3u(text).unwrap().entries[0];
        assert_eq!(entry.title, "Hello, World, Tonight");
        assert_eq!(entry.tvg_name.as_deref(), Some("News, World"));
        assert_eq!(entry.group_title.as_deref(), Some("UK, News"));
    }

    #[test]
    fn a_line_without_a_title_does_not_fail_the_playlist() {
        let text = r#"#EXTM3U
#EXTINF:-1 tvg-name="Named"
http://example.invalid/a.m3u8
#EXTINF:-1
http://example.invalid/b.m3u8
#EXTINF:-1 tvg-name="Open, Title
http://example.invalid/c.m3u8
#EXTINF:-1,Fine
http://example.invalid/d.m3u8
"#;
        let entries = parse_m3u(text).unwrap().entries;
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].title, "Named");
        assert_eq!(entries[1].title, "http://example.invalid/b.m3u8");
        assert_eq!(entries[2].title, "Title");
        assert_eq!(entries[3].title, "Fine");
    }
}
