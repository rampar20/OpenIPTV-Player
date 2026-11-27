//! App updates. The Sync Hub reads the project's releases, with a read-only token when the
//! repository is private, keeps the newest Android APK, and paired devices ask it whether that
//! is newer than theirs. Android installs the APK only when it is signed with the installed
//! app's key, so a download over plain HTTP cannot be swapped for another. The desktop only
//! finds out that a newer release exists and opens its page.
//!
//! The releases can be on Gitea (or Forgejo, as Codeberg), GitHub, or GitLab. The repository is
//! named by its web address, as `https://github.com/owner/OpenIPTV`, and its API worked out from
//! that (`Repository::parse`).

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// The project's repository, whose releases the desktop links to and a hub reads unless told
/// otherwise. A copy built from a fork names its own with `OPENIPTV_REPOSITORY` at build time.
pub const PROJECT_REPOSITORY: &str = match option_env!("OPENIPTV_REPOSITORY") {
    Some(repository) => repository,
    None => "https://github.com/rampar20/OpenIPTV-Player",
};
/// The release file an Android device installs. Before 0.1.45 it ended `-androidtv.apk`, which
/// is still taken from older releases.
pub const APK_SUFFIX: &str = "-android.apk";
const OLD_APK_SUFFIX: &str = "-androidtv.apk";

/// True for a release file an Android device installs.
pub fn is_android_build(name: &str) -> bool {
    name.ends_with(APK_SUFFIX) || name.ends_with(OLD_APK_SUFFIX)
}

/// What a hub offers devices: the newest Android build it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUpdate {
    /// As in the workspace Cargo.toml, such as "0.1.30".
    pub version: String,
    /// The release's description, the little Markdown `about::notes` reads.
    pub notes: String,
    /// The APK's size in bytes.
    pub size: u64,
    /// The release's web page. Empty from a hub before 0.1.45.
    #[serde(default)]
    pub page: String,
}

/// Where releases are kept: the kinds of site whose release API is understood.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forge {
    /// Gitea, and Forgejo, which answers the same way.
    Gitea,
    GitHub,
    GitLab,
}

impl Forge {
    /// "gitea", "forgejo", "github", or "gitlab", in any case.
    pub fn named(name: &str) -> Option<Forge> {
        match name.trim().to_ascii_lowercase().as_str() {
            "gitea" | "forgejo" | "codeberg" => Some(Forge::Gitea),
            "github" => Some(Forge::GitHub),
            "gitlab" => Some(Forge::GitLab),
            _ => None,
        }
    }
}

/// A repository whose releases can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    pub forge: Forge,
    /// The repository's web address, as `https://github.com/owner/OpenIPTV`.
    pub page: String,
    /// Its API, as `https://api.github.com/repos/owner/OpenIPTV`.
    pub api: String,
}

impl Repository {
    /// The project's own repository.
    pub fn project() -> Repository {
        Repository::parse(PROJECT_REPOSITORY, None).expect("PROJECT_REPOSITORY is a repository's address")
    }

    /// A repository from its web address, as `https://github.com/owner/OpenIPTV` or
    /// `https://gitea.example.com/owner/OpenIPTV`. A Gitea API address
    /// (`.../api/v1/repos/owner/repo`), as hubs before 0.1.45 took, and a GitHub one
    /// (`https://api.github.com/repos/owner/repo`) are understood too. The kind of site is
    /// github.com for GitHub, a host with "gitlab" in it for GitLab, and Gitea otherwise, unless
    /// `forge` names it, as a company's own GitHub or GitLab needs.
    pub fn parse(address: &str, forge: Option<Forge>) -> Result<Repository> {
        let unclear = || Error::Sync(format!("\"{address}\" is not a repository's address, such as https://github.com/owner/OpenIPTV."));
        let parsed = url::Url::parse(address.trim()).map_err(|_| unclear())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(unclear());
        }
        let host = parsed.host_str().ok_or_else(unclear)?.to_ascii_lowercase();
        let origin = match parsed.port() {
            Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
            None => format!("{}://{host}", parsed.scheme()),
        };
        let mut path = parsed.path().trim_matches('/').trim_end_matches(".git").to_string();
        let mut forge = forge;
        if let Some((_, rest)) = path.split_once("api/v1/repos/") {
            path = rest.to_string();
            forge = forge.or(Some(Forge::Gitea));
        }
        let mut origin = origin;
        if host == "api.github.com" {
            path = path.trim_start_matches("repos/").to_string();
            origin = "https://github.com".into();
            forge = Some(Forge::GitHub);
        }
        for tail in ["/releases", "/-/releases"] {
            if let Some(rest) = path.strip_suffix(tail) {
                path = rest.to_string();
            }
        }
        let forge = forge.unwrap_or(if host == "github.com" || host == "api.github.com" {
            Forge::GitHub
        } else if host.contains("gitlab") {
            Forge::GitLab
        } else {
            Forge::Gitea
        });
        let segments = path.split('/').filter(|segment| !segment.is_empty()).count();
        // Owner and name, which GitLab may have under groups.
        if segments < 2 || (forge != Forge::GitLab && segments != 2) {
            return Err(unclear());
        }
        let api = match forge {
            Forge::Gitea => format!("{origin}/api/v1/repos/{path}"),
            Forge::GitHub if origin == "https://github.com" => format!("https://api.github.com/repos/{path}"),
            Forge::GitHub => format!("{origin}/api/v3/repos/{path}"),
            Forge::GitLab => format!("{origin}/api/v4/projects/{}", path.replace('/', "%2F")),
        };
        Ok(Repository { forge, page: format!("{origin}/{path}"), api })
    }

    /// The page listing every release.
    pub fn releases_page(&self) -> String {
        match self.forge {
            Forge::GitLab => format!("{}/-/releases", self.page),
            Forge::Gitea | Forge::GitHub => format!("{}/releases", self.page),
        }
    }

    fn get(&self, url: &str, token: &str) -> Result<reqwest::blocking::RequestBuilder> {
        let request = client()?.get(url).header("User-Agent", format!("OpenIPTV/{}", crate::about::VERSION));
        if token.is_empty() {
            return Ok(request);
        }
        Ok(match self.forge {
            Forge::Gitea => request.header("Authorization", format!("token {token}")),
            Forge::GitHub => request.header("Authorization", format!("Bearer {token}")),
            Forge::GitLab => request.header("PRIVATE-TOKEN", token),
        })
    }
}

/// "0.1.30" from a tag such as "v0.1.30-alpha". None for a tag that is not a version.
pub fn version_of_tag(tag: &str) -> Option<String> {
    let bare = tag.trim().trim_start_matches('v');
    let number = bare.split('-').next()?;
    parts(number).map(|_| number.to_string())
}

fn parts(version: &str) -> Option<Vec<u64>> {
    let parts: Option<Vec<u64>> = version.split('.').map(|part| part.parse().ok()).collect();
    parts.filter(|parts| !parts.is_empty())
}

/// True when `candidate` is a later version than `current`. Anything unreadable is not.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parts(candidate), parts(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// The newest release, and its Android build's address, if it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub update: AppUpdate,
    pub apk_url: Option<String>,
}

/// One release, whichever site listed it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Listed {
    tag: String,
    draft: bool,
    notes: String,
    page: String,
    files: Vec<ListedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ListedFile {
    name: String,
    size: u64,
    url: String,
}

/// Gitea's and GitHub's answer, which agree but for where a private file downloads from.
#[derive(Deserialize)]
struct HubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<HubAsset>,
}

#[derive(Deserialize)]
struct HubAsset {
    name: String,
    #[serde(default)]
    size: u64,
    /// GitHub's API address for the file, the one a private repository's file downloads from.
    #[serde(default)]
    url: String,
    #[serde(default)]
    browser_download_url: String,
}

#[derive(Deserialize)]
struct LabRelease {
    tag_name: String,
    #[serde(default)]
    upcoming_release: bool,
    #[serde(default)]
    description: Option<String>,
    #[serde(default, rename = "_links")]
    links: LabLinks,
    #[serde(default)]
    assets: LabAssets,
}

#[derive(Deserialize, Default)]
struct LabLinks {
    #[serde(default, rename = "self")]
    page: String,
}

#[derive(Deserialize, Default)]
struct LabAssets {
    #[serde(default)]
    links: Vec<LabLink>,
}

#[derive(Deserialize)]
struct LabLink {
    name: String,
    url: String,
    #[serde(default)]
    direct_asset_url: Option<String>,
}

fn client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(Error::Http)
}

/// Reads `repository`'s releases, with `token` unless it is empty, and picks the highest
/// version that is not a draft. With `android` it picks the highest that has an Android build.
/// Blocks on the network.
pub fn newest_release(repository: &Repository, token: &str, android: bool) -> Result<Option<Release>> {
    let listed = list_releases(repository, token)?;
    Ok(pick(listed, android))
}

fn list_releases(repository: &Repository, token: &str) -> Result<Vec<Listed>> {
    let url = match repository.forge {
        Forge::Gitea => format!("{}/releases?limit=20", repository.api),
        Forge::GitHub | Forge::GitLab => format!("{}/releases?per_page=20", repository.api),
    };
    let mut request = repository.get(&url, token)?;
    if repository.forge == Forge::GitHub {
        request = request.header("Accept", "application/vnd.github+json");
    }
    let reply = request.send().map_err(Error::Http)?;
    if !reply.status().is_success() {
        let hint = if token.is_empty() { "If the repository is private, it needs a token." } else { "Check the token." };
        return Err(Error::Sync(crate::tf!("The releases could not be read ({status}). {hint}", status = reply.status().as_u16(), hint = crate::i18n::tr(hint))));
    }
    Ok(match repository.forge {
        Forge::Gitea | Forge::GitHub => {
            let github = repository.forge == Forge::GitHub;
            let releases: Vec<HubRelease> = reply.json().map_err(Error::Http)?;
            releases
                .into_iter()
                .map(|release| Listed {
                    tag: release.tag_name,
                    draft: release.draft,
                    notes: release.body.unwrap_or_default(),
                    page: release.html_url,
                    files: release
                        .assets
                        .into_iter()
                        .map(|asset| ListedFile {
                            url: if github && !asset.url.is_empty() { asset.url } else { asset.browser_download_url },
                            name: asset.name,
                            size: asset.size,
                        })
                        .collect(),
                })
                .collect()
        }
        Forge::GitLab => {
            let releases: Vec<LabRelease> = reply.json().map_err(Error::Http)?;
            releases
                .into_iter()
                .map(|release| Listed {
                    tag: release.tag_name,
                    draft: release.upcoming_release,
                    notes: release.description.unwrap_or_default(),
                    page: release.links.page,
                    files: release.assets.links.into_iter().map(|link| ListedFile { name: link.name, size: 0, url: link.direct_asset_url.unwrap_or(link.url) }).collect(),
                })
                .collect()
        }
    })
}

fn pick(releases: Vec<Listed>, android: bool) -> Option<Release> {
    releases
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = version_of_tag(&release.tag)?;
            // The new name first, should a release carry both.
            let apk = release.files.iter().find(|file| file.name.ends_with(APK_SUFFIX)).or_else(|| release.files.iter().find(|file| is_android_build(&file.name)));
            if android && apk.is_none() {
                return None;
            }
            Some(Release {
                update: AppUpdate { version, notes: release.notes, size: apk.map_or(0, |apk| apk.size), page: release.page },
                apk_url: apk.map(|apk| apk.url.clone()),
            })
        })
        .max_by(|left, right| parts(&left.update.version).cmp(&parts(&right.update.version)))
}

/// Downloads a release's file to `to`, through a temporary file beside it, so a broken download
/// never replaces a whole one. Returns its size.
pub fn download(repository: &Repository, url: &str, token: &str, to: &Path) -> Result<u64> {
    let mut request = repository.get(url, token)?;
    if repository.forge == Forge::GitHub {
        // The API address answers with the file itself only when asked for it this way. Its
        // redirect to where the file is stored drops the token, as that is another host.
        request = request.header("Accept", "application/octet-stream");
    }
    let mut reply = request.send().map_err(Error::Http)?;
    if !reply.status().is_success() {
        return Err(Error::Sync(crate::tf!("The update could not be downloaded ({status}).", status = reply.status().as_u16())));
    }
    let partial = to.with_extension("part");
    let mut file = std::fs::File::create(&partial).map_err(|err| Error::Sync(err.to_string()))?;
    let size = std::io::copy(&mut reply, &mut file).map_err(|err| Error::Sync(err.to_string()))?;
    drop(file);
    std::fs::rename(&partial, to).map_err(|err| Error::Sync(err.to_string()))?;
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(version_of_tag("v0.1.30-alpha").as_deref(), Some("0.1.30"));
        assert_eq!(version_of_tag("0.2.0").as_deref(), Some("0.2.0"));
        assert_eq!(version_of_tag("nightly"), None);
        assert!(is_newer("0.1.30", "0.1.29"));
        assert!(is_newer("0.1.100", "0.1.99"));
        assert!(is_newer("0.2.0", "0.1.99"));
        assert!(!is_newer("0.1.29", "0.1.29"));
        assert!(!is_newer("0.1.28", "0.1.29"));
        assert!(!is_newer("garbage", "0.1.29"));
    }

    fn release(tag: &str, draft: bool, apk: Option<&str>) -> Listed {
        Listed {
            tag: tag.into(),
            draft,
            notes: format!("notes for {tag}"),
            page: format!("https://x/releases/{tag}"),
            files: match apk {
                Some(suffix) => vec![ListedFile { name: format!("OpenIPTV-{tag}{suffix}"), size: 7, url: format!("https://x/{tag}.apk") }],
                None => vec![ListedFile { name: "OpenIPTV-setup.exe".into(), size: 7, url: "https://x/setup.exe".into() }],
            },
        }
    }

    #[test]
    fn the_newest_release_with_an_android_build_is_picked() {
        let picked = pick(
            vec![
                release("v0.1.9-alpha", false, Some(OLD_APK_SUFFIX)),
                release("v0.1.31-alpha", true, Some(APK_SUFFIX)),
                release("v0.1.30-alpha", false, None),
                release("v0.1.29-alpha", false, Some(OLD_APK_SUFFIX)),
                release("v0.1.10-alpha", false, Some(APK_SUFFIX)),
            ],
            true,
        )
        .unwrap();
        assert_eq!(picked.update.version, "0.1.29", "not the draft, nor one without an Android build");
        assert_eq!(picked.apk_url.as_deref(), Some("https://x/v0.1.29-alpha.apk"));
        assert_eq!(picked.update.page, "https://x/releases/v0.1.29-alpha");
        assert_eq!(pick(vec![release("v0.1.30-alpha", false, None)], true), None);
        // The desktop takes any release.
        let any = pick(vec![release("v0.1.30-alpha", false, None), release("v0.1.29-alpha", false, Some(APK_SUFFIX))], false).unwrap();
        assert_eq!((any.update.version.as_str(), any.apk_url), ("0.1.30", None));
    }

    #[test]
    fn a_repository_is_known_by_its_address() {
        let github = Repository::parse("https://github.com/owner/OpenIPTV.git", None).unwrap();
        assert_eq!(github.forge, Forge::GitHub);
        assert_eq!(github.api, "https://api.github.com/repos/owner/OpenIPTV");
        assert_eq!(github.releases_page(), "https://github.com/owner/OpenIPTV/releases");
        let api = Repository::parse("https://api.github.com/repos/owner/OpenIPTV", None).unwrap();
        assert_eq!(api, github);

        let gitea = Repository::parse("https://gitea.example.com:3000/owner/OpenIPTV/releases", None).unwrap();
        assert_eq!(gitea.forge, Forge::Gitea);
        assert_eq!(gitea.api, "https://gitea.example.com:3000/api/v1/repos/owner/OpenIPTV");
        assert_eq!(gitea.page, "https://gitea.example.com:3000/owner/OpenIPTV");
        // How hubs before 0.1.45 were told.
        let old = Repository::parse("https://gitea.example.com:3000/api/v1/repos/owner/OpenIPTV", None).unwrap();
        assert_eq!(old, gitea);

        let gitlab = Repository::parse("https://gitlab.com/group/sub/OpenIPTV", None).unwrap();
        assert_eq!(gitlab.forge, Forge::GitLab);
        assert_eq!(gitlab.api, "https://gitlab.com/api/v4/projects/group%2Fsub%2FOpenIPTV");
        assert_eq!(gitlab.releases_page(), "https://gitlab.com/group/sub/OpenIPTV/-/releases");

        let enterprise = Repository::parse("https://git.example.com/team/OpenIPTV", Forge::named("GitHub")).unwrap();
        assert_eq!(enterprise.api, "https://git.example.com/api/v3/repos/team/OpenIPTV");

        assert!(Repository::parse("https://github.com/owner", None).is_err());
        assert!(Repository::parse("not an address", None).is_err());
        assert!(Repository::parse("https://codeberg.org/a/b/c", None).is_err());
        assert_eq!(Repository::project().page, PROJECT_REPOSITORY.trim_end_matches('/'));
    }
}
