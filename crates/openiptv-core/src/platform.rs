//! Install targets OpenIPTV is built for. Each one names the video backend
//! the shell should use. Catalog code stays in this crate on every target.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallTarget {
    Windows,
    Linux,
    Macos,
    Android,
    AndroidTv,
    Ios,
    AppleTv,
    Web,
}

impl InstallTarget {
    pub fn all() -> [InstallTarget; 8] {
        [
            Self::Windows,
            Self::Linux,
            Self::Macos,
            Self::Android,
            Self::AndroidTv,
            Self::Ios,
            Self::AppleTv,
            Self::Web,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::Macos => "macOS",
            Self::Android => "Android",
            Self::AndroidTv => "Android TV",
            Self::Ios => "iOS",
            Self::AppleTv => "Apple TV",
            Self::Web => "Web",
        }
    }

    /// Native player for HLS and progressive streams.
    pub fn playback_backend(self) -> &'static str {
        match self {
            Self::Windows | Self::Linux | Self::Macos => "wry-webview-hls",
            Self::Android | Self::AndroidTv => "exoplayer-hls",
            Self::Ios | Self::AppleTv => "avplayer-hls",
            Self::Web => "html-video-hls",
        }
    }

    /// Target selected by the compiler, with Android TV distinguished at runtime
    /// by `OPENIPTV_LEANBACK=1` on the same Android binary.
    // One block per platform, and whichever is built is last, so each has its return.
    #[allow(clippy::needless_return)]
    pub fn current() -> Self {
        #[cfg(target_arch = "wasm32")]
        {
            return Self::Web;
        }
        #[cfg(target_os = "android")]
        {
            return if std::env::var_os("OPENIPTV_LEANBACK").is_some() {
                Self::AndroidTv
            } else {
                Self::Android
            };
        }
        #[cfg(target_os = "ios")]
        {
            return Self::Ios;
        }
        #[cfg(target_os = "tvos")]
        {
            return Self::AppleTv;
        }
        #[cfg(target_os = "windows")]
        {
            return Self::Windows;
        }
        #[cfg(target_os = "macos")]
        {
            return Self::Macos;
        }
        #[cfg(target_os = "linux")]
        {
            return Self::Linux;
        }
        #[cfg(not(any(
            target_arch = "wasm32",
            target_os = "android",
            target_os = "ios",
            target_os = "tvos",
            target_os = "windows",
            target_os = "macos",
            target_os = "linux"
        )))]
        {
            Self::Linux
        }
    }
}

#[cfg(test)]
mod tests {
    use super::InstallTarget;

    #[test]
    fn every_target_has_a_player_and_a_name() {
        for target in InstallTarget::all() {
            assert!(!target.label().is_empty());
            assert!(target.playback_backend().ends_with("-hls"));
        }
    }

    #[test]
    fn this_host_is_one_of_the_install_targets() {
        assert!(InstallTarget::all().contains(&InstallTarget::current()));
    }
}
