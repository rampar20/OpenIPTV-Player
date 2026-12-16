const HLS_JS: &str = include_str!("../vendor/hls.min.js");
const ART_JS: &str = include_str!("../vendor/artplayer.js");
const MPEGTS_JS: &str = include_str!("../vendor/mpegts.min.js");

pub fn player_html(url: &str, title: &str, live: bool, start_at: f64) -> String {
    let safe_url = escape_js(url);
    let safe_title = escape_html(title);
    let live_display = if live { "inline-flex" } else { "none" };
    let live_flag = if live { "true" } else { "false" };
    let body_class = if live { "openiptv-live" } else { "openiptv-fill" };
    let start_at = if start_at.is_finite() && start_at > 0.0 {
        format!("{start_at:.1}")
    } else {
        "0".into()
    };
    localize(r##"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8"/>
  <title>__STREAM_TITLE__</title>
  <style>
    html, body {
      margin: 0;
      width: 100vw;
      height: 100vh;
      overflow: hidden;
      background: #000;
    }
    #player, .art-video-player {
      position: absolute !important;
      inset: 0 !important;
      width: 100vw !important;
      height: 100vh !important;
      max-width: none !important;
      max-height: none !important;
    }
    .art-video, video {
      position: absolute !important;
      inset: 0 !important;
      width: 100% !important;
      height: 100% !important;
      max-width: none !important;
      max-height: none !important;
      object-fit: contain !important;
      object-position: center center !important;
      /* Keeps the video out of the hardware overlay, which draws the first frames small in the corner. */
      opacity: 0.999 !important;
    }
    .art-bottom, .art-controls, .art-settings, .art-contextmenu {
      display: none !important;
    }
    .openiptv-back, .openiptv-vod, .openiptv-live-mark {
      position: absolute;
      z-index: 40;
      color: #fff;
      font-family: "Segoe UI", sans-serif;
    }
    .openiptv-back {
      display: none;
      top: 18px;
      left: 18px;
      width: 46px;
      height: 46px;
      border: 0;
      border-radius: 23px;
      background: rgba(0, 0, 0, 0.55);
      color: #fff;
      cursor: pointer;
      align-items: center;
      justify-content: center;
    }
    body.openiptv-fill .openiptv-back { display: flex; }
    /* The title, or series and episode, beside the back arrow: the same top and height as the
       arrow's button, with the text centred in it. */
    .openiptv-heading {
      display: none;
      position: absolute;
      z-index: 40;
      top: 18px;
      left: 76px;
      right: 76px;
      height: 46px;
      align-items: center;
      color: #fff;
      font: 600 20px "Segoe UI", sans-serif;
      text-shadow: 0 1px 4px rgba(0, 0, 0, 0.9);
      pointer-events: none;
      transition: opacity 0.25s ease;
    }
    .openiptv-heading span {
      line-height: 1.2;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
    body.openiptv-fill .openiptv-heading { display: flex; }
    body.openiptv-idle .openiptv-heading { opacity: 0; }
    .openiptv-vod {
      display: block;
      inset: 0;
      pointer-events: none;
    }
    .openiptv-vod button, .openiptv-vod input { pointer-events: auto; }
    body.openiptv-live .openiptv-vod { display: none; }
    .openiptv-live-mark { display: none; left: 18px; bottom: 18px; }
    body.openiptv-live .openiptv-live-mark { display: block; }
    /* A live channel full window has the film's controls (#39): pause, and back and forward
       through what a recorded channel has kept. Its live pill, top right, says how far behind it
       is, or that it is paused, and goes back to live when clicked. */
    body.openiptv-live.openiptv-fill .openiptv-vod { display: block; }
    body.openiptv-live.openiptv-fill .openiptv-live-mark { left: auto; right: 18px; bottom: auto; top: 28px; cursor: pointer; }
    body.openiptv-live.openiptv-fill .openiptv-live-full { display: none !important; }
    .openiptv-live.behind { background: #4a5568 !important; }
    .openiptv-volume {
      position: absolute;
      left: 22px;
      top: 50%;
      transform: translateY(-50%);
      display: flex;
      flex-direction: column;
      align-items: center;
      gap: 8px;
    }
    .openiptv-volume input {
      /* WebKitGTK ignores vertical writing-mode on a range input, so rotate it. The
         margins shrink its layout box from 140x28 to the 28x140 it appears as. */
      width: 140px;
      height: 28px;
      margin: 56px -56px;
      transform: rotate(-90deg);
      accent-color: #ff2d55;
      background: transparent;
    }
    .openiptv-bar {
      position: absolute;
      left: 0;
      right: 0;
      bottom: 0;
      padding: 8px 28px 18px;
      background: linear-gradient(transparent, rgba(0, 0, 0, 0.72));
    }
    .openiptv-times {
      display: grid;
      grid-template-columns: auto 1fr auto;
      gap: 12px;
      align-items: center;
      color: #ddd;
      font-size: 13px;
    }
    .openiptv-times input { width: 100%; accent-color: #ff2d55; }
    .openiptv-transport {
      display: flex;
      justify-content: center;
      align-items: center;
      gap: 28px;
      margin-top: 8px;
    }
    .openiptv-transport button, .openiptv-volume button, .openiptv-tools > button, .openiptv-live-full {
      width: 42px;
      height: 42px;
      border: 0;
      background: transparent;
      color: #fff;
      cursor: pointer;
      display: inline-flex;
      align-items: center;
      justify-content: center;
    }
    .openiptv-transport button.play { width: 54px; height: 54px; }
    .openiptv-vod, .openiptv-back, .openiptv-live-mark, .openiptv-live-full { transition: opacity 0.25s ease; }
    body.openiptv-idle .openiptv-vod,
    body.openiptv-idle .openiptv-back,
    body.openiptv-idle .openiptv-live-mark,
    body.openiptv-idle .openiptv-live-full {
      opacity: 0;
      pointer-events: none;
    }
    body.openiptv-idle, body.openiptv-idle * { cursor: none !important; }
    .openiptv-tools {
      position: absolute;
      right: 22px;
      bottom: 18px;
      display: flex;
      gap: 6px;
      z-index: 2;
    }
    .openiptv-menu {
      display: none;
      position: absolute;
      right: 0;
      bottom: 84px;
      scrollbar-width: thin;
      scrollbar-color: rgba(255, 255, 255, 0.4) transparent;
      min-width: 168px;
      max-height: 240px;
      overflow: auto;
      padding: 6px;
      border-radius: 8px;
      background: rgba(0, 0, 0, 0.65);
      box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    }
    .openiptv-menu.open { display: block; }
    .openiptv-menu button {
      width: 100%;
      height: 34px;
      justify-content: flex-start;
      padding: 0 10px;
      border: 0;
      border-radius: 6px;
      background: transparent;
      display: flex;
      align-items: center;
      cursor: pointer;
      font: 14px/1 "Segoe UI", sans-serif;
      color: #fff;
    }
    .openiptv-menu button:hover { background: rgba(255, 255, 255, 0.12); }
    .openiptv-menu button.on { background: rgba(255, 255, 255, 0.22); font-weight: 700; }
    /* Subtitles, while the video has none to offer. */
    .openiptv-tools button[disabled] { opacity: 0.35; cursor: default; }
    .openiptv-toast {
      position: absolute;
      top: 24px;
      left: 50%;
      transform: translateX(-50%);
      z-index: 45;
      padding: 10px 18px;
      border-radius: 8px;
      background: rgba(0, 0, 0, 0.65);
      color: #fff;
      font: 15px/1.2 "Segoe UI", sans-serif;
      opacity: 0;
      pointer-events: none;
      transition: opacity 0.2s ease;
    }
    .openiptv-toast.show { opacity: 1; }
    /* Near an episode's end: the next one, low in the picture above the controls, with Play Now
       and Cancel (#59, #92). */
    .openiptv-up-next {
      display: none;
      position: absolute;
      bottom: 110px;
      left: 50%;
      transform: translateX(-50%);
      z-index: 50;
      padding: 20px 24px;
      border-radius: 12px;
      background: rgba(16, 24, 40, 0.6);
      color: #fff;
      font: 18px/1.35 "Segoe UI", sans-serif;
      text-align: center;
      white-space: pre-line;
      max-width: 70vw;
    }
    .openiptv-up-next.show { display: block; }
    .openiptv-up-next .row { display: flex; gap: 12px; justify-content: center; margin-top: 14px; }
    .openiptv-up-next button {
      height: 40px;
      padding: 0 20px;
      border: 0;
      border-radius: 8px;
      background: #2d3748;
      color: #fff;
      font: 16px "Segoe UI", sans-serif;
      cursor: pointer;
    }
    .openiptv-up-next button.primary { background: #008080; }
    .openiptv-up-next button:focus-visible, .openiptv-up-next button:hover { outline: 3px solid #aaf5f5; }
    .openiptv-live-full { display: none !important; position: absolute; right: 16px; bottom: 12px; z-index: 40; }
    body:not(.openiptv-steps) [data-act='prev'], body:not(.openiptv-steps) [data-act='next'] { display: none; }
    body.openiptv-noseek .openiptv-times,
    body.openiptv-noseek [data-act='back10'],
    body.openiptv-noseek [data-act='fwd10'] { opacity: 0.35; pointer-events: none; }
    body.openiptv-live .openiptv-live-full { display: inline-flex !important; }
    .art-control-live {
      width: auto !important;
      min-width: 0 !important;
      padding: 0 4px !important;
      overflow: visible !important;
    }
    .art-control-live:has(.openiptv-live[style*="display:none"]) {
      display: none !important;
    }
  </style>
</head>
<body class="__BODY_CLASS__">
  <div id="player"></div>
  <button class="openiptv-back" type="button" aria-label="Back" data-act="back">
    <svg viewBox="0 0 24 24" width="26" height="26" aria-hidden="true"><path fill="currentColor" d="M15.4 5.4 9 11.8l6.4 6.4-1.4 1.4L6.2 11.8 14 4z"/></svg>
  </button>
  <div class="openiptv-heading"><span>__STREAM_TITLE__</span></div>
  <div class="openiptv-toast" role="status"></div>
  <div class="openiptv-up-next" role="dialog">
    <div class="text"></div>
    <div class="row">
      <button type="button" class="primary" data-act="up-next-play">Play Now</button>
      <button type="button" data-act="up-next-cancel">Cancel</button>
    </div>
  </div>
  <div class="openiptv-vod">
    <div class="openiptv-volume">
      <button type="button" data-act="vol-up" aria-label="Volume up"><svg viewBox="0 0 24 24" width="22" height="22"><path fill="currentColor" d="M3 9v6h4l5 4V5L7 9H3zm15-1h2v3h3v2h-3v3h-2v-3h-3v-2h3V8z"/></svg></button>
      <input class="openiptv-vol" type="range" min="0" max="1" step="0.01" value="0.8" aria-label="Volume"/>
      <button type="button" data-act="mute" aria-label="Mute"><svg viewBox="0 0 24 24" width="20" height="20"><path fill="currentColor" d="M4 9v6h4l5 4V5L8 9H4z"/></svg></button>
    </div>
    <div class="openiptv-bar">
      <div class="openiptv-times">
        <span class="openiptv-cur">00:00</span>
        <input class="openiptv-seek" type="range" min="0" max="0" step="0.1" value="0" aria-label="Position"/>
        <span class="openiptv-dur">00:00</span>
      </div>
      <div class="openiptv-transport">
        <button type="button" data-act="prev" aria-label="Previous"><svg viewBox="0 0 24 24" width="28" height="28"><path fill="currentColor" d="M6 6h2v12H6zm3.5 6 8.5 6V6z"/></svg></button>
        <button type="button" data-act="back10" aria-label="Back 10 seconds"><svg viewBox="0 0 24 24" width="30" height="30"><path fill="currentColor" d="m11 7-5 5 5 5V7zm6 0-5 5 5 5V7z"/></svg></button>
        <button class="play" type="button" data-act="play" aria-label="Play or pause"><svg viewBox="0 0 24 24" width="34" height="34"><path fill="currentColor" d="M8 5v14l11-7z"/></svg></button>
        <button type="button" data-act="fwd10" aria-label="Forward 10 seconds"><svg viewBox="0 0 24 24" width="30" height="30"><path fill="currentColor" d="m4 7 5 5-5 5V7zm7 0 5 5-5 5V7z"/></svg></button>
        <button type="button" data-act="next" aria-label="Next"><svg viewBox="0 0 24 24" width="28" height="28"><path fill="currentColor" d="M16 6h2v12h-2zM6 18l8.5-6L6 6z"/></svg></button>
      </div>
      <div class="openiptv-tools">
        <button type="button" data-act="subs" aria-label="Subtitles"><svg viewBox="0 0 24 24" width="24" height="24"><path fill="currentColor" d="M20 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2zM4 18V6h16v12H4zm2-5h6v2H6zm8 0h4v2h-4zM6 9h4v2H6zm6 0h6v2h-6z"/></svg></button>
        <button type="button" data-act="settings" aria-label="Video settings"><svg viewBox="0 0 24 24" width="24" height="24"><path fill="currentColor" d="M19.14 12.94c.04-.3.06-.61.06-.94 0-.32-.02-.64-.07-.94l2.03-1.58a.49.49 0 0 0 .12-.61l-1.92-3.32a.488.488 0 0 0-.59-.22l-2.39.96c-.5-.38-1.03-.7-1.62-.94l-.36-2.54a.484.484 0 0 0-.48-.41h-3.84c-.24 0-.43.17-.47.41l-.36 2.54c-.59.24-1.13.57-1.62.94l-2.39-.96c-.22-.08-.47 0-.59.22L2.74 8.87c-.12.21-.08.47.12.61l2.03 1.58c-.05.3-.09.63-.09.94s.02.64.07.94l-2.03 1.58a.49.49 0 0 0-.12.61l1.92 3.32c.12.22.37.29.59.22l2.39-.96c.5.38 1.03.7 1.62.94l.36 2.54c.05.24.24.41.48.41h3.84c.24 0 .44-.17.47-.41l.36-2.54c.59-.24 1.13-.56 1.62-.94l2.39.96c.22.08.47 0 .59-.22l1.92-3.32c.12-.22.07-.47-.12-.61l-2.01-1.58zM12 15.6c-1.98 0-3.6-1.62-3.6-3.6s1.62-3.6 3.6-3.6 3.6 1.62 3.6 3.6-1.62 3.6-3.6 3.6z"/></svg></button>
        <button type="button" data-act="monitor" aria-label="Full screen"><svg viewBox="0 0 24 24" width="24" height="24"><path fill="currentColor" d="M7 14H5v5h5v-2H7v-3zm-2-4h2V7h3V5H5v5zm12 7h-3v2h5v-5h-2v3zM14 5v2h3v3h2V5h-5z"/></svg></button>
        <div class="openiptv-menu" id="subs-menu"></div>
        <div class="openiptv-menu" id="settings-menu"></div>
      </div>
    </div>
  </div>
  <div class="openiptv-live-mark"><span class="openiptv-live" style="display:__LIVE_DISPLAY__;align-items:center;gap:6px;height:22px;padding:0 10px 0 8px;border-radius:999px;background:#e10600;color:#fff;font:700 12px/1 Segoe UI,sans-serif;letter-spacing:.06em"><i style="width:8px;height:8px;border-radius:50%;background:#fff;display:inline-block"></i>LIVE</span></div>
  <button class="openiptv-live-full" type="button" data-act="monitor" aria-label="Fullscreen"><svg viewBox="0 0 24 24" width="22" height="22"><path fill="currentColor" d="M7 14H5v5h5v-2H7v-3zm-2-4h2V7h3V5H5v5zm12 7h-3v2h5v-5h-2v3zM14 5v2h3v3h2V5h-5z"/></svg></button>
  <script>__HLS_JS__</script>
  <script>__MPEGTS_JS__</script>
  <script>__ART_JS__</script>
  <script>
    const src = "__STREAM_URL__";
    function post(msg) {
      if (window.ipc && window.ipc.postMessage) window.ipc.postMessage(msg);
    }
    function targetOf(url) {
      var match = url.match(/[?&]u=([^&]*)/);
      if (!match) return url;
      try { return decodeURIComponent(match[1]); } catch (err) { return url; }
    }
    function streamKind(url) {
      if (/\/live\.m3u8\?/.test(url)) return "hls";
      var target = targetOf(url);
      if (/\.m3u8(?:$|\?)/i.test(target)) return "hls";
      if (/\.(?:ts|mts|m2ts|mpegts)(?:$|\?)/i.test(target) || /timeshift/i.test(target) || liveMode) return "mpegts";
      return "file";
    }
    function detach(art) {
      if (!art) return;
      if (art.hls) {
        try { art.hls.destroy(); } catch (err) {}
        art.hls = null;
      }
      if (art.mpegts) {
        try { art.mpegts.destroy(); } catch (err) {}
        art.mpegts = null;
      }
    }
    var currentUrl = src;
    /* A live channel this app records as it plays, served from this computer: it can pause and
       go back within what it has kept. */
    var shiftMode = false;
    function isShift(url) {
      return /^http:\/\/127\.0\.0\.1:\d+\/\d+\/live\.m3u8$/.test(targetOf(url));
    }
    /* The recording keeps the player this far behind its newest part when at live. */
    var SHIFT_HOLD_BACK = 8;
    function goLive() {
      var video = videoEl();
      var hls = window.art && window.art.hls;
      if (!video) return;
      if (!shiftMode) {
        /* A channel that is not recorded only has live: open it again there. */
        userPaused = false;
        if (window.art) attachStream(video, currentUrl, window.art);
        return;
      }
      var edge = hls && isFinite(hls.liveSyncPosition) ? hls.liveSyncPosition : null;
      if (edge === null && liveWindow) edge = liveWindow.end - SHIFT_HOLD_BACK;
      if (edge !== null) video.currentTime = edge;
      userPaused = false;
      var started = video.play();
      if (started && started.catch) started.catch(function () {});
    }
    /* A "movie" from a playlist is often really a live stream. It can only rewind
       through the short window the server keeps, and it has no end to save progress against. */
    var streamLive = false;
    /* The part of a live stream the server still holds. The video element's own
       seekable range also counts segments the server has since dropped. */
    var liveWindow = null;
    /* Subtitles start off, even a track the video marks as its default, until the viewer
       picks one from the subtitle menu. */
    var subsPicked = false;
    function subsOff(video) {
      if (subsPicked || !video || !video.textTracks) return;
      for (var i = 0; i < video.textTracks.length; i++) video.textTracks[i].mode = "disabled";
    }
    function attachStream(video, url, art) {
      currentUrl = url;
      /* Artplayer's own retry after an error reloads this, so it must be the stream playing,
         not the one the page opened with. */
      if (art && art.option) art.option.url = url;
      streamLive = false;
      liveWindow = null;
      subsPicked = false;
      detach(art);
      if (video.audioTracks && !video.openiptvEnglish) {
        video.openiptvEnglish = true;
        video.audioTracks.addEventListener("addtrack", function () { englishAudio(video); });
        video.addEventListener("loadedmetadata", function () { englishAudio(video); });
      }
      if (video.textTracks && !video.openiptvSubsOff) {
        video.openiptvSubsOff = true;
        video.textTracks.addEventListener("addtrack", function () { subsOff(video); });
        video.addEventListener("loadedmetadata", function () { subsOff(video); });
      }
      shiftMode = liveMode && isShift(url);
      document.body.classList.toggle("openiptv-shift", shiftMode);
      /* A reconnect while the viewer has paused stays paused. */
      video.autoplay = !userPaused;
      var kind = streamKind(url);
      if (kind === "hls" && window.Hls && Hls.isSupported()) attachHls(video, url, art);
      else if (kind === "mpegts" && window.mpegts && mpegts.isSupported()) attachMpegts(video, url, art);
      else {
        video.src = url;
        kick(video);
      }
    }
    /* English plays whenever a title has it, not the file's first track (#113). */
    function isEnglish(lang, name) {
      return /^en(g)?([-_]|$)/i.test(lang || "") || /english/i.test(name || "");
    }
    function englishAudio(video) {
      var tracks = video.audioTracks;
      if (!tracks || tracks.length < 2) return;
      var english = -1;
      for (var i = 0; i < tracks.length; i++) {
        if (english < 0 && isEnglish(tracks[i].language, tracks[i].label)) english = i;
      }
      if (english < 0 || tracks[english].enabled) return;
      for (var n = 0; n < tracks.length; n++) tracks[n].enabled = n === english;
    }
    function kick(video) {
      if (userPaused) return;
      var started = video.play();
      if (started && started.catch) started.catch(function () {});
    }
    function attachMpegts(video, url, art) {
      // Archive streams arrive as one open-ended response, so they read like live ones.
      var open = liveMode || /timeshift/i.test(targetOf(url));
      var player = mpegts.createPlayer({ type: "mpegts", isLive: open, url: url }, { enableWorker: false, lazyLoad: false });
      player.on(mpegts.Events.ERROR, function () {
        if (liveMode) setTimeout(reloadLive, 1000);
      });
      player.attachMediaElement(video);
      player.load();
      if (art) art.mpegts = player;
      kick(video);
    }
    function attachHls(video, url, art) {
      function kickVideo() { kick(video); }
      var hls = new Hls({
        enableWorker: false,
        lowLatencyMode: false,
        liveDurationInfinity: !!liveMode && !shiftMode,
        liveSyncDurationCount: 3,
        /* A recorded channel may be far behind live on purpose. */
        liveMaxLatencyDurationCount: liveMode && !shiftMode ? 8 : Infinity,
        maxBufferLength: 20,
        backBufferLength: 30,
        startFragPrefetch: true,
        manifestLoadingTimeOut: 12000,
        manifestLoadingMaxRetry: 4,
        fragLoadingTimeOut: 20000,
        fragLoadingMaxRetry: 6
      });
      var tries = 0;
      hls.on(Hls.Events.ERROR, function (_evt, data) {
        if (!data || !data.fatal) return;
        if (data.type === Hls.ErrorTypes.MEDIA_ERROR) {
          hls.recoverMediaError();
          return;
        }
        if (tries < 4) {
          tries += 1;
          setTimeout(function () { hls.startLoad(-1); }, 400 * tries);
        }
      });
      hls.on(Hls.Events.LEVEL_UPDATED, function (_evt, data) {
        if (!data || !data.details || !data.details.live) return;
        streamLive = true;
        var first = data.details.fragments[0];
        if (first) liveWindow = { start: first.start, end: data.details.edge };
      });
      hls.on(Hls.Events.AUDIO_TRACKS_UPDATED, function (_evt, data) {
        var tracks = (data && data.audioTracks) || [];
        for (var i = 0; i < tracks.length; i++) {
          if (isEnglish(tracks[i].lang, tracks[i].name)) {
            if (hls.audioTrack !== i) hls.audioTrack = i;
            return;
          }
        }
      });
      hls.on(Hls.Events.MANIFEST_PARSED, kickVideo);
      hls.on(Hls.Events.FRAG_BUFFERED, kickVideo);
      // hls.js turns on a track marked DEFAULT or AUTOSELECT by itself.
      hls.subtitleDisplay = false;
      hls.on(Hls.Events.SUBTITLE_TRACKS_UPDATED, function () {
        if (!subsPicked) hls.subtitleTrack = -1;
      });
      hls.loadSource(url);
      hls.attachMedia(video);
      if (art) art.hls = hls;
    }
    function setLive(on) {
      var badge = document.querySelector(".openiptv-live-mark .openiptv-live");
      if (!badge) return;
      badge.style.display = on ? "inline-flex" : "none";
      var holder = badge.closest(".art-control");
      if (holder) holder.style.display = on ? "flex" : "none";
    }
    var startAt = __START_AT__;
    var didSeek = false;
    function seekStart() {
      var video = window.art && window.art.video;
      if (!video || didSeek || !(startAt > 1)) return;
      if (!isFinite(video.duration) || video.duration < 1) return;
      didSeek = true;
      try { video.currentTime = Math.min(startAt, Math.max(0, video.duration - 1)); } catch (err) {}
    }
    window.openIptvPlay = function (url, title, live) {
      if (!window.art || !window.art.video) return;
      liveMode = !!live;
      if (window.art.option) window.art.option.isLive = liveMode;
      startAt = Number(window.openIptvStart || 0);
      didSeek = false;
      userPaused = false;
      sawPicture = false;
      reconnects = 0;
      document.body.classList.toggle("openiptv-live", liveMode);
      showChrome();
      try {
        if (title && window.art.option) window.art.option.title = title;
      } catch (err) {}
      var heading = document.querySelector(".openiptv-heading span");
      if (heading && title) heading.textContent = title;
      setLive(liveMode);
      attachStream(window.art.video, url, window.art);
    };
    const liveModeInit = __LIVE_FLAG__;
    var liveMode = liveModeInit;
    var userPaused = false;
    const firstKind = streamKind(src);
    var liveReloadAt = 0;
    function reloadLive() {
      if (!liveMode || !window.art || !window.art.video) return;
      var now = Date.now();
      if (now - liveReloadAt < 2500) return;
      liveReloadAt = now;
      attachStream(window.art.video, currentUrl, window.art);
    }
    const options = {
      container: "#player",
      url: src,
      title: "__STREAM_TITLE__",
      volume: 0.8,
      autoplay: true,
      pip: false,
      setting: false,
      playbackRate: false,
      aspectRatio: false,
      fullscreen: false,
      fullscreenWeb: false,
      isLive: liveMode,
      theme: "#008080",
      lang: "en",
      moreVideoAttr: { playsInline: true, autoplay: true },
      controls: []
    };
    if (firstKind !== "file") {
      options.type = firstKind;
      options.customType = { hls: attachStream, mpegts: attachStream };
    }
    const art = new Artplayer(options);
    window.art = art;
    function fit() {
      var nodes = document.querySelectorAll("#player, .art-video-player, .art-video, video");
      for (var i = 0; i < nodes.length; i++) {
        nodes[i].style.removeProperty("width");
        nodes[i].style.removeProperty("height");
        nodes[i].style.removeProperty("left");
        nodes[i].style.removeProperty("top");
      }
      if (art && art.resize) art.resize();
    }
    window.openIptvFit = fit;
    window.addEventListener("resize", fit);
    if (window.ResizeObserver) {
      new ResizeObserver(fit).observe(document.documentElement);
    }
    requestAnimationFrame(fit);
    var fitTicks = 0;
    var fitTimer = setInterval(function () {
      fit();
      fitTicks += 1;
      if (fitTicks >= 30) clearInterval(fitTimer);
    }, 100);
    var reconnects = 0;
    var sawPicture = false;
    art.on("ready", function () {
      fit();
      setLive(__LIVE_FLAG__);
      seekStart();
      post("player-ready");
    });
    art.on("video:loadedmetadata", function () { fit(); seekStart(); });
    art.on("video:timeupdate", function () {
      var video = art.video;
      if (!video) return;
      if (liveMode) {
        if (shiftMode) return;
        if (isFinite(video.duration) && video.duration > 1 && video.currentTime >= video.duration - 0.4) {
          reloadLive();
        }
        return;
      }
      if (streamLive || !isFinite(video.duration) || video.duration <= 0) return;
      var now = Date.now();
      if (window.openIptvProgressAt && now - window.openIptvProgressAt < 5000) return;
      window.openIptvProgressAt = now;
      post("progress|" + video.currentTime.toFixed(1) + "|" + video.duration.toFixed(1));
    });
    art.on("video:ended", function () {
      if (liveMode) {
        reloadLive();
        return;
      }
      if (streamLive) return;
      post("ended");
    });
    art.on("video:canplay", function () {
      if (userPaused) return;
      var started = art.video && art.video.play();
      if (started && started.catch) started.catch(function () {});
    });
    art.on("video:playing", function () {
      sawPicture = true;
      reconnects = 0;
    });
    art.on("video:pause", function () {
      if (userPaused || !window.openIptvKeep || !art.video) return;
      var started = art.video.play();
      if (started && started.catch) started.catch(function () {});
    });
    art.on("video:error", function () {
      if (!window.art) return;
      if (liveMode) {
        reloadLive();
        return;
      }
      if (sawPicture || reconnects >= 4) return;
      reconnects += 1;
      setTimeout(function () {
        if (sawPicture || !window.art) return;
        attachStream(window.art.video, currentUrl, window.art);
      }, 450 * reconnects);
    });
    requestAnimationFrame(fit);
    var playIcon = '<svg viewBox="0 0 24 24" width="34" height="34"><path fill="currentColor" d="M8 5v14l11-7z"/></svg>';
    var pauseIcon = '<svg viewBox="0 0 24 24" width="34" height="34"><path fill="currentColor" d="M7 5h4v14H7zm6 0h4v14h-4z"/></svg>';
    var soundIcon = '<svg viewBox="0 0 24 24" width="20" height="20"><path fill="currentColor" d="M4 9v6h4l5 4V5L8 9H4zm11.5 3a4.5 4.5 0 0 0-2.5-4.03v8.06A4.5 4.5 0 0 0 15.5 12z"/></svg>';
    var mutedIcon = '<svg viewBox="0 0 24 24" width="20" height="20"><path fill="currentColor" d="M4 9v6h4l5 4V5L8 9H4zm11-.5 1.4-1.4 2.1 2.1 2.1-2.1 1.4 1.4-2.1 2.1 2.1 2.1-1.4 1.4-2.1-2.1-2.1 2.1-1.4-1.4 2.1-2.1z"/></svg>';
    var enterFullIcon = '<svg viewBox="0 0 24 24" width="24" height="24"><path fill="currentColor" d="M7 14H5v5h5v-2H7v-3zm-2-4h2V7h3V5H5v5zm12 7h-3v2h5v-5h-2v3zM14 5v2h3v3h2V5h-5z"/></svg>';
    var exitFullIcon = '<svg viewBox="0 0 24 24" width="24" height="24"><path fill="currentColor" d="M5 16h3v3h2v-5H5v2zm3-8H5v2h5V5H8v3zm6 11h2v-3h3v-2h-5v5zm2-11V5h-2v5h5V8h-3z"/></svg>';
    function setIcon(selector, icon) {
      document.querySelectorAll(selector).forEach(function (button) {
        if (button.getAttribute("data-icon") === icon) return;
        button.setAttribute("data-icon", icon);
        button.innerHTML = icon;
      });
    }
    /* Which slider the pointer is holding. It must not be overwritten while dragging. */
    var dragging = null;
    function clock(value) {
      if (!isFinite(value) || value < 0) value = 0;
      var total = Math.floor(value);
      var hours = Math.floor(total / 3600);
      var mins = Math.floor((total % 3600) / 60);
      var secs = total % 60;
      function pad(n) { return (n < 10 ? "0" : "") + n; }
      return hours > 0 ? hours + ":" + pad(mins) + ":" + pad(secs) : pad(mins) + ":" + pad(secs);
    }
    function videoEl() { return window.art && window.art.video; }
    /* What can be reached right now. For a film this is the whole length. */
    function seekRange(video) {
      if (streamLive && liveWindow && liveWindow.end - liveWindow.start >= 1) return liveWindow;
      var ranges = video.seekable;
      if (!ranges || !ranges.length) return null;
      var start = ranges.start(0);
      var end = ranges.end(ranges.length - 1);
      return isFinite(end) && end - start >= 1 ? { start: start, end: end } : null;
    }
    function paintTransport() {
      var video = videoEl();
      paintSubtitles();
      setIcon("[data-act='play']", video && !video.paused ? pauseIcon : playIcon);
      if (video && liveMode) paintBehind(video);
      if (!video) return;
      setIcon("[data-act='mute']", video.muted ? mutedIcon : soundIcon);
      var vol = document.querySelector(".openiptv-vol");
      if (vol && dragging !== vol) vol.value = String(video.muted ? 0 : video.volume);
      /* A live channel that is not recorded can only pause. */
      if (liveMode && !shiftMode) {
        document.body.classList.add("openiptv-noseek");
        return;
      }
      var range = seekRange(video);
      document.body.classList.toggle("openiptv-noseek", video.readyState > 0 && !range);
      var cur = document.querySelector(".openiptv-cur");
      var dur = document.querySelector(".openiptv-dur");
      var seek = document.querySelector(".openiptv-seek");
      var from = range ? range.start : 0;
      if (cur) cur.textContent = clock(video.currentTime - from);
      if (dur) dur.textContent = clock(range ? range.end - from : video.duration);
      if (seek && dragging !== seek && range) {
        seek.min = String(range.start);
        seek.max = String(range.end);
        seek.value = String(video.currentTime);
      }
    }
    /* "LIVE" at the newest part, else how far behind it, or PAUSED for a channel that is not
       recorded, as the live pill. */
    function paintBehind(video) {
      var badge = document.querySelector(".openiptv-live-mark .openiptv-live");
      if (!badge) return;
      var text = "LIVE";
      if (shiftMode) {
        var range = seekRange(video);
        if (!range) return;
        var behind = Math.max(0, range.end - video.currentTime - SHIFT_HOLD_BACK);
        if (behind >= 10 || video.paused) text = "-" + clock(behind);
      } else if (video.paused && userPaused) {
        text = "PAUSED";
      }
      var atLive = text === "LIVE";
      badge.classList.toggle("behind", !atLive);
      if (badge.lastChild.textContent !== text) badge.lastChild.textContent = text;
      badge.title = atLive ? "" : "Go back to live";
    }
    function seekBy(delta) {
      var video = videoEl();
      if (!video || (liveMode && !shiftMode)) return;
      var range = seekRange(video);
      if (!range) return;
      /* Forward close to the newest part is live itself. */
      if (shiftMode && delta > 0 && video.currentTime + delta >= range.end - SHIFT_HOLD_BACK - 2) {
        goLive();
        paintTransport();
        return;
      }
      video.currentTime = Math.min(Math.max(range.start, video.currentTime + delta), range.end - 0.4);
      paintTransport();
    }
    function togglePlay() {
      var video = videoEl();
      if (!video) return;
      if (video.paused) {
        if (liveMode && !shiftMode) {
          goLive();
          paintTransport();
          return;
        }
        userPaused = false;
        video.autoplay = true;
        var started = video.play();
        if (started && started.catch) started.catch(function () {});
      } else {
        userPaused = true;
        video.autoplay = false;
        video.pause();
        showChrome();
      }
      paintTransport();
    }
    var idleAt = Date.now();
    function showChrome() {
      idleAt = Date.now();
      document.body.classList.remove("openiptv-idle");
    }
    function hideChrome() {
      /* The small Live TV preview keeps its badge and button. */
      if (!document.body.classList.contains("openiptv-fill")) {
        document.body.classList.remove("openiptv-idle");
        return;
      }
      var video = videoEl();
      if (!video || video.paused || userPaused) return;
      if (document.querySelector(".openiptv-menu.open")) return;
      if (Date.now() - idleAt < 2800) return;
      if (pointerOnControls()) return;
      document.body.classList.add("openiptv-idle");
    }
    /* Only real movement counts. A browser can also send this for a pointer that is still. */
    var pointerX = -1;
    var pointerY = -1;
    document.addEventListener("mousemove", function (e) {
      if (e.clientX === pointerX && e.clientY === pointerY) return;
      pointerX = e.clientX;
      pointerY = e.clientY;
      showChrome();
    });
    document.documentElement.addEventListener("mouseenter", showChrome);
    document.documentElement.addEventListener("mouseleave", function () {
      pointerX = -1;
      pointerY = -1;
    });
    /* By position, because most of these areas let the pointer through to the video. */
    function pointerOnControls() {
      if (pointerX < 0) return false;
      var areas = document.querySelectorAll(".openiptv-back, .openiptv-volume, .openiptv-bar, .openiptv-live-full");
      for (var i = 0; i < areas.length; i++) {
        var box = areas[i].getBoundingClientRect();
        if (pointerX >= box.left && pointerX <= box.right && pointerY >= box.top && pointerY <= box.bottom) return true;
      }
      return false;
    }
    document.addEventListener("pointerdown", showChrome);
    function closeMenus() {
      document.querySelectorAll(".openiptv-menu.open").forEach(function (menu) {
        menu.classList.remove("open");
      });
    }
    function menuButton(label, act, value, on) {
      return '<button type="button" data-act="' + act + '" data-value="' + value + '"' + (on ? ' class="on"' : '') + '>' + label + '</button>';
    }
    /* A language code such as "en" or "fre" as its name, in the viewer's language. */
    var languageNames = null;
    try { languageNames = new Intl.DisplayNames([navigator.language || "en"], { type: "language" }); } catch (e) {}
    function languageName(code) {
      if (!code) return "";
      try { return (languageNames && languageNames.of(code)) || code; } catch (e) { return code; }
    }
    /* The subtitles this video offers, as menu choices. Empty when it has none. */
    function subtitleChoices() {
      var video = videoEl();
      var hls = window.art && window.art.hls;
      var choices = [];
      if (hls && hls.subtitleTracks && hls.subtitleTracks.length) {
        var current = hls.subtitleTrack;
        hls.subtitleTracks.forEach(function (track, index) {
          var label = track.name || languageName(track.lang) || ("Subtitle " + (index + 1));
          choices.push({ label: label, value: "h" + index, on: hls.subtitleDisplay && current === index });
        });
      } else if (video && video.textTracks) {
        for (var n = 0; n < video.textTracks.length; n++) {
          var track = video.textTracks[n];
          if (track.kind !== "subtitles" && track.kind !== "captions") continue;
          var name = track.label || languageName(track.language) || ("Subtitle " + (n + 1));
          choices.push({ label: name, value: "t" + n, on: track.mode === "showing" });
        }
      }
      return choices;
    }
    function fillSubtitles() {
      var menu = document.getElementById("subs-menu");
      if (!menu) return;
      var choices = subtitleChoices();
      var html = menuButton("Off", "pick-sub", "off", !choices.some(function (choice) { return choice.on; }));
      choices.forEach(function (choice) { html += menuButton(choice.label, "pick-sub", choice.value, choice.on); });
      menu.innerHTML = html;
    }
    /* The button works only once the video says it has subtitles, which can come a little after it starts. */
    function paintSubtitles() {
      var button = document.querySelector("[data-act='subs']");
      if (!button) return;
      var none = subtitleChoices().length === 0;
      button.disabled = none;
      button.title = none ? "No subtitles for this video" : "Subtitles";
      if (none) {
        var menu = document.getElementById("subs-menu");
        if (menu) menu.classList.remove("open");
      }
    }
    function fillSettings() {
      var menu = document.getElementById("settings-menu");
      var video = videoEl();
      if (!menu || !video) return;
      var rate = video.playbackRate || 1;
      var html = "";
      [0.5, 0.75, 1, 1.25, 1.5, 2].forEach(function (value) {
        html += menuButton(value === 1 ? "Normal" : value + "x", "pick-rate", String(value), Math.abs(rate - value) < 0.01);
      });
      var hls = window.art && window.art.hls;
      if (hls && hls.levels && hls.levels.length > 1) {
        html += menuButton("Auto quality", "pick-level", "-1", hls.autoLevelEnabled || hls.currentLevel < 0);
        hls.levels.forEach(function (level, index) {
          var label = level.height ? level.height + "p" : ("Level " + (index + 1));
          html += menuButton(label, "pick-level", String(index), hls.currentLevel === index);
        });
      }
      menu.innerHTML = html;
    }
    function applySub(value) {
      var video = videoEl();
      var hls = window.art && window.art.hls;
      subsPicked = true;
      if (value === "off") {
        if (hls && typeof hls.subtitleTrack === "number") hls.subtitleTrack = -1;
        if (video && video.textTracks) {
          for (var i = 0; i < video.textTracks.length; i++) video.textTracks[i].mode = "disabled";
        }
        return;
      }
      if (value.charAt(0) === "h" && hls) {
        hls.subtitleTrack = Number(value.slice(1));
        hls.subtitleDisplay = true;
        return;
      }
      if (value.charAt(0) === "t" && video && video.textTracks) {
        var pick = Number(value.slice(1));
        for (var n = 0; n < video.textTracks.length; n++) {
          video.textTracks[n].mode = n === pick ? "showing" : "disabled";
        }
      }
    }
    var toastTimer = 0;
    window.openIptvToast = function (text) {
      var box = document.querySelector(".openiptv-toast");
      if (!box) return;
      box.textContent = text;
      box.classList.add("show");
      clearTimeout(toastTimer);
      toastTimer = setTimeout(function () { box.classList.remove("show"); }, 2500);
    };
    /* Shows the next episode's box with this text, or hides it when the text is empty. */
    window.openIptvUpNext = function (text) {
      var box = document.querySelector(".openiptv-up-next");
      if (!box) return;
      var shown = box.classList.contains("show");
      box.querySelector(".text").textContent = text;
      box.classList.toggle("show", !!text);
      if (text && !shown) box.querySelector("[data-act='up-next-play']").focus();
    };
    window.openIptvChrome = function (fill, steps, monitor) {
      if (document.body.classList.contains("openiptv-fill") !== !!fill) showChrome();
      document.body.classList.toggle("openiptv-fill", !!fill);
      document.body.classList.toggle("openiptv-steps", !!steps);
      setIcon("[data-act='monitor']", monitor ? exitFullIcon : enterFullIcon);
    };
    document.addEventListener("click", function (e) {
      var act = e.target && e.target.closest ? e.target.closest("[data-act]") : null;
      if (!act) return;
      e.preventDefault();
      /* Also stops the handler below. Pressing Play swaps the icon that was clicked, and
         that handler would then take the detached icon for a click on the video. */
      e.stopImmediatePropagation();
      window.openIptvKeep = false;
      var name = act.getAttribute("data-act");
      var video = videoEl();
      if (name === "back") post("back");
      else if (name === "up-next-play" || name === "up-next-cancel") {
        window.openIptvUpNext("");
        post(name);
        return;
      }
      else if (name === "monitor") post("monitor-toggle");
      else if (name === "play") togglePlay();
      else if (name === "back10") seekBy(-10);
      else if (name === "fwd10") seekBy(10);
      else if (name === "prev") {
        post("title-prev");
      } else if (name === "next") {
        post("title-next");
      } else if (name === "vol-up" && video) {
        video.muted = false;
        video.volume = Math.min(1, video.volume + 0.05);
      }
      else if (name === "mute" && video) video.muted = !video.muted;
      else if (name === "subs" || name === "settings") {
        var menu = document.getElementById(name === "subs" ? "subs-menu" : "settings-menu");
        var open = menu && menu.classList.contains("open");
        closeMenus();
        if (menu && !open) {
          if (name === "subs") fillSubtitles();
          else fillSettings();
          menu.classList.add("open");
        }
        showChrome();
      } else if (name === "pick-sub") {
        applySub(act.getAttribute("data-value") || "off");
        closeMenus();
      } else if (name === "pick-rate" && video) {
        video.playbackRate = Number(act.getAttribute("data-value") || "1");
        closeMenus();
      } else if (name === "pick-level" && window.art && window.art.hls) {
        window.art.hls.currentLevel = Number(act.getAttribute("data-value"));
        closeMenus();
      }
      paintTransport();
      showChrome();
    }, true);
    var seek = document.querySelector(".openiptv-seek");
    if (seek) seek.addEventListener("input", function () {
      var video = videoEl();
      if (video) video.currentTime = Number(seek.value);
    });
    var vol = document.querySelector(".openiptv-vol");
    if (vol) vol.addEventListener("input", function () {
      var video = videoEl();
      if (!video) return;
      video.muted = false;
      video.volume = Number(vol.value);
    });
    [seek, vol].forEach(function (slider) {
      if (slider) slider.addEventListener("pointerdown", function () { dragging = slider; });
    });
    window.addEventListener("pointerup", function () {
      if (!dragging) return;
      /* Give up focus too, so the arrow keys go back to seeking and volume. */
      dragging.blur();
      dragging = null;
    });
    setInterval(function () { paintTransport(); hideChrome(); }, 400);
    document.addEventListener("click", function (e) {
      const t = e.target;
      if (!t || !t.closest) return;
      if (liveMode && document.body.classList.contains("openiptv-fill") && t.closest(".openiptv-live-mark")) {
        e.preventDefault();
        e.stopPropagation();
        goLive();
        return;
      }
      if (t.closest(".openiptv-back, .openiptv-vod, .openiptv-live-full, .art-bottom, .art-controls, .art-settings, .art-contextmenu")) {
        window.openIptvKeep = false;
        return;
      }
      if (document.body.classList.contains("openiptv-fill")) {
        e.preventDefault();
        e.stopPropagation();
        togglePlay();
        return;
      }
      window.openIptvKeep = true;
      e.preventDefault();
      e.stopPropagation();
      post("select-player");
      var video = window.art && window.art.video;
      if (video) {
        var started = video.play();
        if (started && started.catch) started.catch(function () {});
      }
      setTimeout(function () { window.openIptvKeep = false; }, 800);
    }, true);
    window.addEventListener("keydown", function (e) {
      const back = e.key === "Escape" || e.key === "BrowserBack" || e.key === "GoBack"
        || e.key === "Back" || e.key === "XF86Back"
        || e.keyCode === 4 || e.keyCode === 27 || e.keyCode === 461 || e.keyCode === 10009;
      if (back) {
        e.preventDefault();
        e.stopPropagation();
        if (document.querySelector(".openiptv-menu.open")) {
          closeMenus();
          showChrome();
          return;
        }
        post("back");
        return;
      }
      showChrome();
      // A live channel full window: Up and Down change channel, digits choose one by number,
      // and Backspace goes back to the one before.
      if (liveMode && document.body.classList.contains("openiptv-fill") && !(e.target && e.target.tagName === "INPUT")) {
        var channel = null;
        if (e.key === "ArrowUp" || e.key === "PageUp" || e.key === "ChannelUp" || e.keyCode === 19 || e.keyCode === 166) channel = "channel-up";
        else if (e.key === "ArrowDown" || e.key === "PageDown" || e.key === "ChannelDown" || e.keyCode === 20 || e.keyCode === 167) channel = "channel-down";
        else if (e.key === "Backspace") channel = "channel-last";
        else if (/^[0-9]$/.test(e.key)) channel = "channel-digit|" + e.key;
        if (channel) {
          e.preventDefault();
          e.stopPropagation();
          post(channel);
          return;
        }
      }
      if (!document.body.classList.contains("openiptv-fill")) return;
      if (e.target && e.target.tagName === "INPUT") return;
      var code = e.keyCode;
      /* Up next has the keys: Left and Right between its buttons, Enter presses one. */
      var upNext = document.querySelector(".openiptv-up-next.show");
      if (upNext) {
        var buttons = Array.prototype.slice.call(upNext.querySelectorAll("button"));
        var at = buttons.indexOf(document.activeElement);
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") buttons[e.key === "ArrowLeft" ? 0 : 1].focus();
        else if (e.key === "Enter" || e.key === " ") (buttons[at] || buttons[0]).click();
        else return;
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      if (e.key === "ArrowLeft" || code === 21) seekBy(-10);
      else if (e.key === "ArrowRight" || code === 22) seekBy(10);
      else if (e.key === "ArrowUp" || code === 19) {
        var up = videoEl();
        if (up) up.volume = Math.min(1, up.volume + 0.05);
      } else if (e.key === "ArrowDown" || code === 20) {
        var down = videoEl();
        if (down) down.volume = Math.max(0, down.volume - 0.05);
      } else if (e.key === "Enter" || e.key === " " || e.key === "MediaPlayPause" || code === 23) togglePlay();
      else return;
      e.preventDefault();
      e.stopPropagation();
    }, true);
  </script>
</body>
</html>
"##)
    .replace("__STREAM_URL__", &safe_url)
    .replace("__STREAM_TITLE__", &safe_title)
    .replace("__LIVE_DISPLAY__", live_display)
    .replace("__LIVE_FLAG__", live_flag)
    .replace("__BODY_CLASS__", body_class)
    .replace("__START_AT__", &start_at)
    .replace("__HLS_JS__", HLS_JS)
    .replace("__MPEGTS_JS__", MPEGTS_JS)
    .replace("__ART_JS__", ART_JS)
}

/// The page's own words in the language shown. Only the page's markup and script are changed,
/// before the stream and the players' libraries go in.
fn localize(page: &str) -> String {
    use openiptv_core::i18n::{language, tr, Language};
    let mut page = page.replace("<html lang=\"en\">", &format!("<html lang=\"{}\">", language().code()));
    if language() == Language::English {
        return page;
    }
    const LABELS: [&str; 15] = [
        "Back 10 seconds", "Back", "Forward 10 seconds", "Full screen", "Fullscreen", "Mute", "Next", "Play or pause",
        "Position", "Previous", "Subtitles", "Video settings", "Volume up", "Volume", "Go back to live",
    ];
    for label in LABELS {
        page = page.replace(&format!("aria-label=\"{label}\""), &format!("aria-label=\"{}\"", escape_html(tr(label))));
    }
    for words in ["Play Now", "Cancel"] {
        page = page.replace(&format!(">{words}<"), &format!(">{}<", escape_html(tr(words))));
    }
    page = page.replace("</i>LIVE</span>", &format!("</i>{}</span>", escape_html(tr("LIVE"))));
    for words in ["LIVE", "PAUSED", "Go back to live", "Off", "No subtitles for this video", "Subtitles", "Normal", "Auto quality", "Subtitle ", "Level "] {
        page = page.replace(&format!("\"{words}\""), &format!("\"{}\"", escape_js(tr(words.trim_end())) + if words.ends_with(' ') { " " } else { "" }));
    }
    page
}

pub fn switch_script(url: &str, title: &str, live: bool, start_at: f64) -> String {
    let start_at = if start_at.is_finite() && start_at > 0.0 { start_at } else { 0.0 };
    format!(
        "window.openIptvStart={start_at:.1};if(window.openIptvPlay)window.openIptvPlay(\"{}\",\"{}\",{});",
        escape_js(url),
        escape_js(title),
        if live { "true" } else { "false" }
    )
}

pub fn resume_script() -> &'static str {
    r#"(function(){var v=window.art&&window.art.video;if(!v)return;var p=v.play();if(p&&p.catch)p.catch(function(){});})();"#
}

pub fn fit_script() -> &'static str {
    "if(window.openIptvFit)window.openIptvFit();"
}

pub fn toast_script(text: &str) -> String {
    format!("if(window.openIptvToast)window.openIptvToast(\"{}\");", escape_js(text))
}

/// Shows the centred Up next box with this text, or hides it when the text is empty.
pub fn up_next_script(text: &str) -> String {
    format!("if(window.openIptvUpNext)window.openIptvUpNext(\"{}\");", escape_js(text))
}

pub fn chrome_script(fill: bool, steps: bool, monitor: bool) -> String {
    format!("if(window.openIptvChrome)window.openIptvChrome({fill},{steps},{monitor});")
}

pub fn idle_html() -> String {
    let words = escape_html(openiptv_core::i18n::tr("Select a channel to play"));
    r#"<!DOCTYPE html><html><body style="margin:0;background:#020617;color:#94a3b8;font-family:sans-serif;display:flex;align-items:center;justify-content:center;height:100vh">__IDLE__</body></html>"#.replace("__IDLE__", &words)
}

fn escape_js(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('<', "\\u003c")
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_includes_stream_url() {
        let html = player_html("https://example.invalid/live.m3u8", "Demo <News>", false, 0.0);
        assert!(html.contains("https://example.invalid/live.m3u8"));
        assert!(html.contains("Demo &lt;News&gt;"));
        assert!(html.contains("artplayer"));
        assert!(html.contains("mpegts.createPlayer"));
        assert!(html.contains("function streamKind"));
        assert!(html.contains("window.openIptvToast"));
        assert!(html.contains("class=\"openiptv-toast\""));
        assert_eq!(
            toast_script("No \"other\" <movie>"),
            "if(window.openIptvToast)window.openIptvToast(\"No \\\"other\\\" \\u003cmovie>\");"
        );
        assert!(html.contains("e.stopImmediatePropagation()"));
        assert!(html.contains("opacity: 0.999"));
        assert!(html.contains("bottom: 12px; z-index: 40"));
        assert!(html.contains("monitor-toggle"));
        assert!(html.contains("select-player"));
        assert!(html.contains("post(\"back\")"));
        assert!(html.contains("lowLatencyMode: false"));
        assert!(html.contains("isLive: liveMode"));
        assert!(html.contains("const liveModeInit = false"));
        assert!(html.contains("liveDurationInfinity: !!liveMode"));
        assert!(html.contains("openIptvPlay"));
        assert!(html.contains("openIptvKeep"));
        assert!(html.contains("style=\"display:none;"));
        assert!(!html.contains("cdn.jsdelivr.net"));
        let live = player_html("https://example.invalid/live.m3u8", "News", true, 0.0);
        assert!(live.contains("style=\"display:inline-flex;"));
        assert!(live.contains(">LIVE</span>"));
        assert!(live.contains("const liveModeInit = true"));
    }
}
