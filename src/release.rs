// Acquisition helpers: detect platform, download + extract release assets from the
// native-build repos (gcc toolchain, SGDK native bundle, BlastEm). Replaces the old
// Wine-based flow with native binaries downloaded from GitHub Releases.

use std::path::Path;

// --- component sources (pinned) ---
// The toolchain is a separate download only on Unix; on Windows it's baked into the
// SGDK bundle, so these three are unused there (silence the Windows-only dead_code lint).
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub const TOOLCHAIN_REPO: &str = "ulalume/m68k-toolchain-builds";
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub const TOOLCHAIN_TAG: &str = "gcc13.2.0-1";
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub const TOOLCHAIN_GCC_VERSION: &str = "13.2.0";
// m68k-elf-gdb (debugger) — a standalone per-platform download on every OS (incl. Windows;
// it is NOT a build tool, so it is not baked into the SGDK bundle like the gcc toolchain).
pub const GDB_REPO: &str = "ulalume/m68k-toolchain-builds";
pub const GDB_TAG: &str = "gdb16.2-1";
pub const GDB_VERSION: &str = "16.2";
pub const SGDK_NATIVE_REPO: &str = "ulalume/sgdk-native-builds";
/// Patched, debug-capable BlastEm fork (GDB remote + scriptable control socket + embedded
/// font). The default BlastEm source; builds all platforms from its own build.yml.
pub const BLASTEM_DEBUG_REPO: &str = "ulalume/blastem";
/// Upstream BlastEm, auto-tracked nightly (unmodified). The "original" alternative.
pub const BLASTEM_NIGHTLY_REPO: &str = "ulalume/blastem-builds";
pub const JRE_REPO: &str = "ulalume/jre-builds";
pub const JRE_TAG: &str = "jdk21-1";

/// Platform slug used in release asset names.
/// linux-x86_64 / linux-arm64 / macos-arm64 / macos-x86_64 / windows-x86_64
pub fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-arm64",
        ("macos", "aarch64") => "macos-arm64",
        ("macos", "x86_64") => "macos-x86_64",
        ("windows", "x86_64") => "windows-x86_64",
        (os, arch) => {
            eprintln!("❌ Unsupported platform: {os}/{arch}");
            std::process::exit(1);
        }
    }
}

fn http_client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent("sgdkx")
        .build()
        .expect("failed to build HTTP client")
}

/// GET a URL and parse JSON (used for the GitHub REST API), with retries.
pub fn http_json(url: &str) -> Result<serde_json::Value, String> {
    const ATTEMPTS: u32 = 3;
    let mut last_err = String::new();
    for attempt in 1..=ATTEMPTS {
        match try_json(url) {
            Ok(v) => return Ok(v),
            Err(e) => {
                last_err = e;
                if attempt < ATTEMPTS {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            }
        }
    }
    Err(format!("{last_err} (after {ATTEMPTS} attempts)"))
}

fn try_json(url: &str) -> Result<serde_json::Value, String> {
    let resp = http_client()
        .get(url)
        .send()
        .map_err(|e| format!("request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} for {url}", resp.status()));
    }
    resp.json()
        .map_err(|e| format!("invalid JSON from {url}: {e}"))
}

/// Download `url` to the file `dest`, streaming to disk with retries (large release
/// assets over flaky links otherwise fail with "error decoding response body").
pub fn download_to(url: &str, dest: &Path) -> Result<(), String> {
    const ATTEMPTS: u32 = 4;
    let mut last_err = String::new();
    for attempt in 1..=ATTEMPTS {
        match try_download(url, dest) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = e;
                if attempt < ATTEMPTS {
                    eprintln!(
                        "  download attempt {attempt}/{ATTEMPTS} failed ({last_err}); retrying..."
                    );
                    std::thread::sleep(std::time::Duration::from_secs(2 * attempt as u64));
                }
            }
        }
    }
    let _ = std::fs::remove_file(dest);
    Err(format!("{last_err} (after {ATTEMPTS} attempts)"))
}

fn try_download(url: &str, dest: &Path) -> Result<(), String> {
    let mut resp = http_client()
        .get(url)
        .send()
        .map_err(|e| format!("request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {} for {url}", resp.status()));
    }
    let mut file = std::fs::File::create(dest).map_err(|e| format!("create failed: {e}"))?;
    // stream the body to disk (low memory, fails fast on a dropped connection)
    std::io::copy(&mut resp, &mut file).map_err(|e| format!("read failed: {e}"))?;
    Ok(())
}

/// Extract a `.tar.gz` archive into `dest_dir` in-process (tar + flate2 crates), so no
/// system `tar` is needed. Keeps the mode bits (exec bit on Unix), symlinks and hard links.
pub fn extract_tar_gz(archive: &Path, dest_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    tar.unpack(dest_dir)
        .map_err(|e| format!("tar extraction failed: {e}"))
}

/// Download a `.tar.gz` from `url` and extract it into `dest_dir`.
pub fn download_tar_gz(url: &str, dest_dir: &Path) -> Result<(), String> {
    let tmp = tempfile::Builder::new()
        .suffix(".tar.gz")
        .tempfile()
        .map_err(|e| e.to_string())?;
    download_to(url, tmp.path())?;
    extract_tar_gz(tmp.path(), dest_dir)
}

/// Extract a `.zip` into `dest_dir`, preserving the executable bit on Unix.
pub fn extract_zip(archive: &Path, dest_dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("invalid zip: {e}"))?;
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let out = dest_dir.join(entry.mangled_name().map_err(|e| e.to_string())?);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut outfile = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut outfile).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = entry.unix_mode() {
                let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode));
            }
        }
    }
    Ok(())
}

/// Download a `.zip` from `url` and extract it into `dest_dir`.
pub fn download_zip(url: &str, dest_dir: &Path) -> Result<(), String> {
    let tmp = tempfile::Builder::new()
        .suffix(".zip")
        .tempfile()
        .map_err(|e| e.to_string())?;
    download_to(url, tmp.path())?;
    extract_zip(tmp.path(), dest_dir)
}

/// `https://github.com` and its API, or a stand-in server at `$SGDKX_GITHUB_URL` (tests).
fn github() -> (String, String) {
    match std::env::var("SGDKX_GITHUB_URL") {
        Ok(base) if !base.is_empty() => (base.clone(), format!("{base}/api")),
        _ => (
            "https://github.com".to_string(),
            "https://api.github.com".to_string(),
        ),
    }
}

/// Direct download URL for a release asset whose name is known exactly.
pub fn asset_download_url(repo: &str, tag: &str, asset: &str) -> String {
    format!("{}/{repo}/releases/download/{tag}/{asset}", github().0)
}

/// Find a release asset's download URL by name prefix (for versioned asset names), plus the
/// concrete tag it came from. `tag` may be a concrete tag or "latest" (resolved here).
pub fn find_asset(repo: &str, tag: &str, name_prefix: &str) -> Result<(String, String), String> {
    let api = github().1;
    let api = if tag == "latest" {
        format!("{api}/repos/{repo}/releases/latest")
    } else {
        format!("{api}/repos/{repo}/releases/tags/{tag}")
    };
    let json = http_json(&api)?;
    let resolved = json["tag_name"].as_str().unwrap_or(tag).to_string();
    let assets = json["assets"]
        .as_array()
        .ok_or("release has no assets array")?;
    for a in assets {
        if let Some(name) = a["name"].as_str()
            && name.starts_with(name_prefix)
            && let Some(url) = a["browser_download_url"].as_str()
        {
            return Ok((url.to_string(), resolved));
        }
    }
    Err(format!(
        "no asset starting with '{name_prefix}' in {repo}@{resolved}"
    ))
}

/// A published release. GitHub's `/releases` order is by day, then tag name, so it is
/// re-sorted here by `created_at` (what GitHub's own "Latest" uses): newest first.
struct Release {
    tag: String,
    /// ISO 8601 UTC, e.g. `2026-09-05T15:17:53Z`.
    created: String,
    /// Upstream changeset date from the body (nightly builds), if any.
    body_date: Option<String>,
}

/// Published releases from a `/releases` response, newest first. Drafts are skipped.
fn parse_releases(json: &serde_json::Value) -> Result<Vec<Release>, String> {
    let arr = json.as_array().ok_or("unexpected releases response")?;
    let mut out: Vec<Release> = arr
        .iter()
        .filter(|r| r["draft"].as_bool() != Some(true))
        .filter_map(|r| {
            Some(Release {
                tag: r["tag_name"].as_str()?.to_string(),
                created: r["created_at"]
                    .as_str()
                    .or_else(|| r["published_at"].as_str())?
                    .to_string(),
                body_date: body_date(r["body"].as_str()),
            })
        })
        .collect();
    out.sort_by(|a, b| (&b.created, &b.tag).cmp(&(&a.created, &a.tag)));
    Ok(out)
}

fn list_releases(repo: &str) -> Result<Vec<Release>, String> {
    let json = http_json(&format!(
        "{}/repos/{repo}/releases?per_page=100",
        github().1
    ))?;
    let rels = parse_releases(&json)?;
    if rels.is_empty() {
        return Err(format!("no releases found in {repo}"));
    }
    Ok(rels)
}

/// List release tag names for a repo, newest first, for the version picker in `install`.
pub fn list_release_tags(repo: &str) -> Result<Vec<String>, String> {
    Ok(list_releases(repo)?.into_iter().map(|r| r.tag).collect())
}

/// List a repo's releases as `(tag, date)` pairs, newest first, for the version picker.
/// `date` is the upstream changeset date when the release body carries one (nightly builds
/// embed `Date: <date>`), otherwise the creation date. Entries whose date would repeat show
/// `YYYY-MM-DD HH:MM UTC` instead.
pub fn list_releases_with_dates(repo: &str) -> Result<Vec<(String, String)>, String> {
    Ok(release_dates(&list_releases(repo)?))
}

fn release_dates(rels: &[Release]) -> Vec<(String, String)> {
    let days: Vec<String> = rels
        .iter()
        .map(|r| {
            r.body_date
                .clone()
                .unwrap_or_else(|| short_date(&r.created))
        })
        .collect();
    rels.iter()
        .zip(&days)
        .map(|(r, day)| {
            let label = if days.iter().filter(|d| *d == day).count() > 1 {
                format!("{} {} UTC", short_date(&r.created), short_time(&r.created))
            } else {
                day.clone()
            };
            (r.tag.clone(), label)
        })
        .collect()
}

/// The first `YYYY-MM-DD` appearing after a `Date:` marker in a release body (nightly builds
/// embed the upstream changeset date there). `None` if absent. Scans raw bytes (the target is
/// pure ASCII) so a multi-byte char elsewhere in the body can't cause a slice panic.
fn body_date(body: Option<&str>) -> Option<String> {
    let s = body?;
    let b = s.as_bytes();
    let start = s.find("Date:")?;
    (start..b.len().saturating_sub(9))
        .find(|&i| is_ymd(&b[i..i + 10]))
        .map(|i| String::from_utf8_lossy(&b[i..i + 10]).into_owned())
}

fn is_ymd(b: &[u8]) -> bool {
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[8..].iter().all(u8::is_ascii_digit)
}

/// `2026-06-22T01:23:45Z` -> `2026-06-22`.
fn short_date(iso: &str) -> String {
    iso.get(0..10).unwrap_or(iso).to_string()
}

/// `2026-06-22T01:23:45Z` -> `01:23`.
fn short_time(iso: &str) -> String {
    iso.get(11..16).unwrap_or_default().to_string()
}

/// Resolve the newest `master-<sha>` release tag from the SGDK native-builds repo.
pub fn latest_master_tag(repo: &str) -> Result<String, String> {
    list_releases(repo)?
        .into_iter()
        .find(|r| r.tag.starts_with("master-"))
        .map(|r| r.tag)
        .ok_or_else(|| format!("no master-* release found in {repo}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn rel(tag: &str, created: &str) -> Value {
        json!({ "tag_name": tag, "created_at": created, "published_at": created, "draft": false })
    }

    /// ulalume/sgdk-native-builds on 2026-12-14, in the order GitHub returns it
    /// (day, then tag name descending), with a draft and a late-published release.
    fn sgdk_fixture() -> Value {
        let mut late = rel("master-d63c5bd2", "2026-11-21T10:20:31Z");
        late["published_at"] = json!("2026-12-07T17:57:33Z");
        json!([
            { "tag_name": "master-11f11bd4", "created_at": "2026-11-21T09:11:49Z",
              "published_at": null, "draft": true },
            rel("master-d88d2db0", "2026-11-21T09:09:56Z"),
            late,
            rel("master-bdc34d89", "2026-11-21T09:06:58Z"),
            rel("master-3dcc521b", "2026-11-21T08:54:38Z"),
            rel("untagged-ae9d4e5a9609", "2026-11-12T16:24:15Z"),
            rel("master-2a8ddf55", "2026-11-10T09:05:49Z"),
        ])
    }

    fn tags(rels: &[Release]) -> Vec<&str> {
        rels.iter().map(|r| r.tag.as_str()).collect()
    }

    #[test]
    fn same_day_releases_sort_by_creation_time() {
        let rels = parse_releases(&sgdk_fixture()).unwrap();
        assert_eq!(
            tags(&rels),
            [
                "master-d63c5bd2",
                "master-d88d2db0",
                "master-bdc34d89",
                "master-3dcc521b",
                "untagged-ae9d4e5a9609",
                "master-2a8ddf55",
            ]
        );
    }

    #[test]
    fn latest_master_is_newest_master_not_first_listed() {
        let rels = parse_releases(&sgdk_fixture()).unwrap();
        let first_listed = rels.iter().find(|r| r.tag.starts_with("master-"));
        assert_eq!(first_listed.unwrap().tag, "master-d63c5bd2");
    }

    #[test]
    fn falls_back_to_published_at() {
        let json = json!([
            { "tag_name": "a", "published_at": "2026-01-01T00:00:00Z" },
            { "tag_name": "b", "published_at": "2026-01-02T00:00:00Z" },
            { "tag_name": "no-date" },
        ]);
        assert_eq!(tags(&parse_releases(&json).unwrap()), ["b", "a"]);
    }

    #[test]
    fn same_day_pickers_show_the_time() {
        // ulalume/blastem as GitHub lists it (tag name descending within a day).
        let json = json!([
            rel("build-6e5677969b59", "2026-09-12T11:05:55Z"),
            rel("build-c1e32f491847", "2026-09-05T01:18:00Z"),
            rel("build-59207bed6304", "2026-09-05T15:17:53Z"),
            rel("build-28fc3062fb67", "2026-09-05T04:19:58Z"),
        ]);
        let dates = release_dates(&parse_releases(&json).unwrap());
        let got: Vec<(&str, &str)> = dates
            .iter()
            .map(|(t, d)| (t.as_str(), d.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("build-6e5677969b59", "2026-09-12"),
                ("build-59207bed6304", "2026-09-05 15:17 UTC"),
                ("build-28fc3062fb67", "2026-09-05 04:19 UTC"),
                ("build-c1e32f491847", "2026-09-05 01:18 UTC"),
            ]
        );
    }

    #[test]
    fn body_date_collisions_also_show_the_time() {
        let mut a = rel("nightly-a", "2026-12-12T03:04:53Z");
        let mut b = rel("nightly-b", "2026-12-12T05:21:48Z");
        a["body"] = json!("- **Date:** 2026-12-11 19:04:53 -0800");
        b["body"] = json!("- **Date:** 2026-12-11 21:21:48 -0800");
        let dates = release_dates(&parse_releases(&json!([a, b])).unwrap());
        assert_eq!(
            dates[0],
            ("nightly-b".to_string(), "2026-12-12 05:21 UTC".to_string())
        );
        assert_eq!(dates[1].1, "2026-12-12 03:04 UTC");
    }
}
