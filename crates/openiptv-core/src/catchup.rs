//! Catch-up (TV archive) stream URLs: Xtream `tv_archive` and the `catchup` M3U attributes.

use chrono::DateTime;
use serde::{Deserialize, Serialize};

use crate::xtream::XtreamAccount;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CatchupSource {
    Xtream { stream_id: u64 },
    /// `catchup-source` is a full URL template.
    Template(String),
    /// `catchup-source` is added to the end of the stream URL.
    Append(String),
    Shift,
    Flussonic,
    /// M3U exported from an Xtream panel: the login is in the stream path.
    XtreamPath,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catchup {
    /// How many days back the archive reaches.
    pub days: u32,
    pub source: CatchupSource,
}

impl Catchup {
    /// Read the M3U attributes. `mode` is `catchup` or `catchup-type`, and `days`
    /// is `catchup-days` or `tvg-rec`. None means the channel has no archive.
    pub fn from_m3u(mode: Option<&str>, source: Option<&str>, days: Option<&str>) -> Option<Self> {
        let parsed_days = days.and_then(|days| days.trim().parse::<u32>().ok()).unwrap_or(0);
        let template = source.map(str::trim).filter(|source| !source.is_empty());
        let mode = mode.map(|mode| mode.trim().to_ascii_lowercase()).unwrap_or_default();
        let source = match mode.as_str() {
            "append" => CatchupSource::Append(template?.to_string()),
            "shift" | "timeshift" => CatchupSource::Shift,
            "flussonic" | "flussonic-hls" | "flussonic-ts" | "fs" => CatchupSource::Flussonic,
            "xc" => CatchupSource::XtreamPath,
            "default" | "" => match template {
                Some(template) => CatchupSource::Template(template.to_string()),
                // `tvg-rec` alone marks an archive but does not say how to reach it.
                None if mode.is_empty() && parsed_days > 0 => CatchupSource::Shift,
                None => return None,
            },
            _ => return None,
        };
        Some(Self {
            days: if parsed_days > 0 { parsed_days } else { 7 },
            source,
        })
    }
}

/// `server_offset` is seconds east of UTC on the panel. Xtream URLs take the
/// panel's wall clock, not UTC.
pub fn catchup_url(
    catchup: &Catchup,
    play_url: &str,
    account: Option<&XtreamAccount>,
    server_offset: i64,
    start: i64,
    stop: i64,
    now: i64,
) -> Option<String> {
    let seconds = (stop - start).max(60);
    let stamp = || {
        let local = DateTime::from_timestamp(start + server_offset, 0)?;
        Some(local.format("%Y-%m-%d:%H-%M").to_string())
    };
    let minutes = (seconds + 59) / 60;
    match &catchup.source {
        CatchupSource::Xtream { stream_id } => account?
            .timeshift_url(*stream_id, &stamp()?, minutes as u32)
            .ok()
            .map(|url| url.to_string()),
        CatchupSource::Template(template) => Some(expand(template, start, stop, now)),
        CatchupSource::Append(suffix) => Some(format!("{play_url}{}", expand(suffix, start, stop, now))),
        CatchupSource::Shift => {
            let separator = if play_url.contains('?') { '&' } else { '?' };
            Some(format!("{play_url}{separator}utc={start}&lutc={now}"))
        }
        CatchupSource::Flussonic => flussonic_url(play_url, start, seconds),
        CatchupSource::XtreamPath => xtream_path_url(play_url, &stamp()?, minutes),
    }
}

fn flussonic_url(play_url: &str, start: i64, seconds: i64) -> Option<String> {
    let (path, query) = split_query(play_url);
    let (base, file) = path.rsplit_once('/')?;
    let target = if let Some(stem) = file.strip_suffix(".m3u8") {
        format!("{base}/{stem}-{start}-{seconds}.m3u8")
    } else if file == "mpegts" || file.ends_with(".ts") {
        format!("{base}/timeshift_abs-{start}.ts")
    } else {
        return None;
    };
    Some(format!("{target}{query}"))
}

fn xtream_path_url(play_url: &str, stamp: &str, minutes: i64) -> Option<String> {
    let (path, query) = split_query(play_url);
    let (rest, id) = path.rsplit_once('/')?;
    let (rest, password) = rest.rsplit_once('/')?;
    let (rest, username) = rest.rsplit_once('/')?;
    let rest = rest.strip_suffix("/live").unwrap_or(rest);
    let id = if id.contains('.') { id.to_string() } else { format!("{id}.ts") };
    Some(format!("{rest}/timeshift/{username}/{password}/{minutes}/{stamp}/{id}{query}"))
}

fn split_query(url: &str) -> (&str, String) {
    match url.split_once('?') {
        Some((path, query)) => (path, format!("?{query}")),
        None => (url, String::new()),
    }
}

/// The placeholders in common use, written as `{name}` or `${name}`. Times are UTC.
fn expand(template: &str, start: i64, stop: i64, now: i64) -> String {
    let seconds = (stop - start).max(0);
    let mut out = template.replace("${", "{");
    while let Some(open) = out.find("{duration:") {
        let Some(len) = out[open..].find('}') else {
            break;
        };
        let divisor = out[open + "{duration:".len()..open + len].parse::<i64>().unwrap_or(1).max(1);
        out.replace_range(open..=open + len, &(seconds / divisor).to_string());
    }
    let clock = |pattern: &str| {
        DateTime::from_timestamp(start, 0)
            .map(|time| time.format(pattern).to_string())
            .unwrap_or_default()
    };
    let values = [
        ("{utc}", start.to_string()),
        ("{start}", start.to_string()),
        ("{utcend}", stop.to_string()),
        ("{end}", stop.to_string()),
        ("{lutc}", now.to_string()),
        ("{now}", now.to_string()),
        ("{timestamp}", now.to_string()),
        ("{duration}", seconds.to_string()),
        ("{offset}", (now - start).max(0).to_string()),
        ("{Y}", clock("%Y")),
        ("{m}", clock("%m")),
        ("{d}", clock("%d")),
        ("{H}", clock("%H")),
        ("{M}", clock("%M")),
        ("{S}", clock("%S")),
    ];
    for (name, value) in values {
        out = out.replace(name, &value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-01-01 12:00:00 UTC, one hour long, watched an hour after it ended.
    const START: i64 = 1_767_268_800;
    const STOP: i64 = START + 3600;
    const NOW: i64 = STOP + 3600;

    fn url(catchup: Catchup, play_url: &str, offset: i64) -> Option<String> {
        let account = XtreamAccount::new("http://panel.invalid:8080", "alice", "secret").unwrap();
        catchup_url(&catchup, play_url, Some(&account), offset, START, STOP, NOW)
    }

    fn with(source: CatchupSource) -> Catchup {
        Catchup { days: 3, source }
    }

    #[test]
    fn xtream_uses_the_panel_clock() {
        let built = url(with(CatchupSource::Xtream { stream_id: 9 }), "", -5 * 3600).unwrap();
        assert!(built.starts_with("http://panel.invalid:8080/streaming/timeshift.php?"));
        assert!(built.contains("stream=9"));
        assert!(built.contains("duration=60"));
        assert!(built.contains("start=2026-01-01%3A07-00"), "{built}");
    }

    #[test]
    fn templates_fill_every_placeholder_spelling() {
        let source = "http://cdn.invalid/${start}/{utcend}/{duration}/{duration:60}/${offset}/{Y}{m}{d}-{H}{M}{S}.m3u8";
        let built = url(with(CatchupSource::Template(source.into())), "http://x.invalid/a", 0).unwrap();
        assert_eq!(
            built,
            format!("http://cdn.invalid/{START}/{STOP}/3600/60/7200/20260101-120000.m3u8")
        );
    }

    #[test]
    fn append_and_shift_extend_the_stream_url() {
        let appended = url(with(CatchupSource::Append("?from={utc}".into())), "http://x.invalid/a.m3u8", 0);
        assert_eq!(appended.unwrap(), format!("http://x.invalid/a.m3u8?from={START}"));
        let shifted = url(with(CatchupSource::Shift), "http://x.invalid/a.m3u8?k=1", 0);
        assert_eq!(shifted.unwrap(), format!("http://x.invalid/a.m3u8?k=1&utc={START}&lutc={NOW}"));
    }

    #[test]
    fn flussonic_handles_hls_and_mpegts() {
        let hls = url(with(CatchupSource::Flussonic), "http://f.invalid/ch/index.m3u8?t=1", 0);
        assert_eq!(hls.unwrap(), format!("http://f.invalid/ch/index-{START}-3600.m3u8?t=1"));
        let ts = url(with(CatchupSource::Flussonic), "http://f.invalid/ch/mpegts", 0);
        assert_eq!(ts.unwrap(), format!("http://f.invalid/ch/timeshift_abs-{START}.ts"));
        assert_eq!(url(with(CatchupSource::Flussonic), "http://f.invalid/ch/other", 0), None);
    }

    #[test]
    fn xtream_path_rebuilds_the_timeshift_route() {
        let built = url(with(CatchupSource::XtreamPath), "http://p.invalid:80/live/bob/pw/7.m3u8", 3600);
        assert_eq!(built.unwrap(), "http://p.invalid:80/timeshift/bob/pw/60/2026-01-01:13-00/7.m3u8");
        let bare = url(with(CatchupSource::XtreamPath), "http://p.invalid/bob/pw/7", 0);
        assert_eq!(bare.unwrap(), "http://p.invalid/timeshift/bob/pw/60/2026-01-01:12-00/7.ts");
    }

    #[test]
    fn m3u_attributes_choose_the_source() {
        let days = |catchup: Option<Catchup>| catchup.map(|catchup| catchup.days);
        assert_eq!(days(Catchup::from_m3u(Some("xc"), None, Some("5"))), Some(5));
        assert_eq!(days(Catchup::from_m3u(Some("shift"), None, None)), Some(7));
        assert_eq!(
            Catchup::from_m3u(None, Some("http://a/{utc}"), None).unwrap().source,
            CatchupSource::Template("http://a/{utc}".into())
        );
        assert_eq!(Catchup::from_m3u(None, None, Some("2")).unwrap().source, CatchupSource::Shift);
        assert_eq!(Catchup::from_m3u(None, None, None), None);
        assert_eq!(Catchup::from_m3u(None, None, Some("0")), None);
        assert_eq!(Catchup::from_m3u(Some("default"), None, Some("2")), None);
        assert_eq!(Catchup::from_m3u(Some("append"), None, None), None);
        assert_eq!(Catchup::from_m3u(Some("vod"), None, None), None);
    }
}
