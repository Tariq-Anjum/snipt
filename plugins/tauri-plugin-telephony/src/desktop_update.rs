//! Linux: Snipt updates itself from its GitHub releases, with the same rules as the Android updater
//! (`android/.../AppUpdate.kt`). The network part runs `curl` (https only, also on redirects, GitHub
//! addresses only); the bundle is checked against the release's SHA256SUMS, unpacked with `tar` and
//! installed by its own `scripts/install-linux.sh` into ~/.local (no sudo, user data untouched).
//! Only a copy installed at ~/.local/bin/snipt updates itself; the user restarts Snipt afterwards.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::models::UpdateCheck;
use crate::{Error, Result};

const LATEST: &str = "https://api.github.com/repos/Tariq-Anjum/snipt/releases/latest";
const BUNDLE: &str = "Snipt-linux-x86_64.tar.gz";
const MOST_TEXT: u64 = 200_000;
const MOST_BUNDLE: u64 = 100_000_000;
const TERMINAL: &str = "Update it from the terminal: curl -fsSL https://raw.githubusercontent.com/Tariq-Anjum/snipt/main/install.sh | bash";

struct Offer {
    bundle_url: String,
    sums_url: String,
}

/// The release last offered to the user; install() uses only this one.
static OFFERED: Mutex<Option<Offer>> = Mutex::new(None);

fn fail(message: &str) -> Error {
    Error::Update(message.to_string())
}

fn parts(v: &str) -> Option<Vec<u32>> {
    let p: Vec<&str> = v.split('.').collect();
    if p.len() > 5 || p.iter().any(|x| x.is_empty() || x.len() > 6 || !x.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    p.iter().map(|x| x.parse().ok()).collect()
}

/// "v1.5.0" is newer than "1.4.1"; anything unreadable is not.
pub(crate) fn newer(latest: &str, mine: &str) -> bool {
    let (Some(a), Some(b)) = (parts(latest.trim_start_matches(['v', 'V'])), parts(mine)) else { return false };
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

/// The release notes' first lines, without Markdown signs, short enough for a dialog.
pub(crate) fn notes(body: &str) -> String {
    let mut out = String::new();
    for line in body.lines() {
        let plain: String = line.chars().filter(|c| !"#*_`>".contains(*c)).collect();
        let plain = plain.trim();
        let plain = plain.strip_prefix("- ").or_else(|| plain.strip_prefix("+ ")).unwrap_or(plain).trim();
        if plain.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(plain);
        if out.chars().count() > 400 {
            return out.chars().take(397).collect::<String>() + "\u{2026}";
        }
    }
    out
}

/// The hash listed for a file in a SHA256SUMS text, or None.
pub(crate) fn hash_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut it = line.split_whitespace();
        let (hash, file) = (it.next()?, it.next()?.trim_start_matches('*'));
        (it.next().is_none() && file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

/// Only GitHub over https: the download links lead on to GitHub's file server, which curl follows (https only).
pub(crate) fn trusted(url: &str) -> bool {
    url.starts_with("https://github.com/") || url.starts_with("https://api.github.com/")
}

fn curl(url: &str, most: u64, to: Option<&Path>) -> Result<Vec<u8>> {
    if !trusted(url) {
        return Err(fail("Not a GitHub address"));
    }
    let mut c = Command::new("curl");
    c.args(["-fsSL", "--proto", "=https", "--proto-redir", "=https", "--tlsv1.2", "--max-redirs", "5"])
        .args(["--connect-timeout", "10", "--max-time", "600", "--max-filesize", &most.to_string()])
        .args(["-H", "User-Agent: Snipt", "-H", "Accept: application/vnd.github+json, */*"]);
    if let Some(path) = to {
        c.arg("-o").arg(path);
    }
    let out = c.arg("--").arg(url).stdin(Stdio::null()).output().map_err(|_| fail("Snipt needs the curl program to update itself"))?;
    if !out.status.success() {
        return Err(fail("GitHub could not be reached. Check the internet connection."));
    }
    if out.stdout.len() as u64 > most {
        return Err(fail("The answer from GitHub is too large"));
    }
    Ok(out.stdout)
}

/// Slow. `version` is set only when GitHub has a newer release with a Linux bundle.
pub(crate) fn check(current: &str) -> Result<UpdateCheck> {
    let release: serde_json::Value =
        serde_json::from_slice(&curl(LATEST, MOST_TEXT, None)?).map_err(|_| fail("Unexpected answer from GitHub"))?;
    let mut result = UpdateCheck { current: current.to_string(), ..UpdateCheck::default() };
    let tag = release["tag_name"].as_str().unwrap_or("");
    let flag = |k: &str| release[k].as_bool().unwrap_or(false);
    if flag("draft") || flag("prerelease") || !newer(tag, current) {
        *OFFERED.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return Ok(result);
    }
    let assets = release["assets"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let find = |name: &str| assets.iter().find(|a| a["name"] == name);
    let bundle = find(BUNDLE).ok_or_else(|| fail("The new version has no Linux app yet"))?;
    let sums = find("SHA256SUMS").ok_or_else(|| fail("The new version has no checksum list"))?;
    let url = |a: &serde_json::Value| a["browser_download_url"].as_str().unwrap_or("").to_string();
    *OFFERED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Offer { bundle_url: url(bundle), sums_url: url(sums) });
    result.version = Some(tag.trim_start_matches(['v', 'V']).to_string());
    result.notes = notes(release["body"].as_str().unwrap_or(""));
    result.size = bundle["size"].as_u64().unwrap_or(0);
    Ok(result)
}

fn installed_binary(home: &Path) -> PathBuf {
    home.join(".local/bin/snipt")
}

/// Slow. Downloads, checks and installs the offered release for this user.
pub(crate) fn install(home: &Path) -> Result<()> {
    let exe = std::env::current_exe().map_err(|_| fail(TERMINAL))?;
    let exe = exe.to_string_lossy();
    // After an earlier self-update the running file is replaced: Linux then reports "<path> (deleted)".
    if exe.trim_end_matches(" (deleted)") != installed_binary(home).to_string_lossy() {
        return Err(fail(&format!("This copy of Snipt was not installed by its installer. {TERMINAL}")));
    }
    install_into(home)
}

pub(crate) fn install_into(home: &Path) -> Result<()> {
    let (bundle_url, sums_url) = match &*OFFERED.lock().unwrap_or_else(|e| e.into_inner()) {
        Some(o) => (o.bundle_url.clone(), o.sums_url.clone()),
        None => return Err(fail("Check for updates first")),
    };
    let dir = std::env::temp_dir().join(format!("snipt-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|_| fail("No room for the download"))?;
    let result = (|| {
        let sums = String::from_utf8(curl(&sums_url, MOST_TEXT, None)?).map_err(|_| fail("The checksum list is damaged"))?;
        let want = hash_for(&sums, BUNDLE).ok_or_else(|| fail("The release lists no checksum for the Linux app"))?;
        let bundle = dir.join(BUNDLE);
        curl(&bundle_url, MOST_BUNDLE, Some(&bundle))?;
        if sha256_file(&bundle)? != want {
            return Err(fail("The download is damaged. Try again."));
        }
        run(Command::new("tar").arg("-xzf").arg(&bundle).arg("-C").arg(&dir), "The download could not be unpacked")?;
        let script = dir.join("snipt-linux/scripts/install-linux.sh");
        if !script.is_file() {
            return Err(fail("The download is incomplete"));
        }
        run(Command::new("bash").arg(&script).env("HOME", home), "The new version could not be installed")
    })();
    let _ = fs::remove_dir_all(&dir);
    result
}

fn run(c: &mut Command, message: &str) -> Result<()> {
    let ok = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success());
    if matches!(ok, Ok(true)) { Ok(()) } else { Err(fail(message)) }
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path).map_err(|_| fail("The download is missing"))?;
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|_| fail("The download could not be read"))?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    Ok(sha.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Starts the newly installed Snipt a moment after this one has quit.
pub(crate) fn relaunch(home: &Path) -> Result<()> {
    Command::new("sh")
        .args(["-c", "sleep 1; exec \"$0\""])
        .arg(installed_binary(home))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|_| fail("Snipt could not restart. Open it again from the apps menu."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("v1.5.0", "1.4.1"));
        assert!(newer("v1.4.10", "1.4.9"));
        assert!(newer("1.4.1.1", "1.4.1"));
        assert!(!newer("v1.4.1", "1.4.1"));
        assert!(!newer("v1.4", "1.4.1"));
        assert!(!newer("v2.0-beta", "1.4.1"));
        assert!(!newer("v1..2", "1.0"));
    }

    #[test]
    fn checksum_lines() {
        let h = "058f3c7b904fdfeaa60b72dfcee597b149dcf02d2f1cc33333b80f04b3b8d318";
        let sums = format!("{h}  Snipt-arm64.apk\n{h}  {BUNDLE}\n");
        assert_eq!(hash_for(&sums, BUNDLE).as_deref(), Some(h));
        assert_eq!(hash_for(&sums, "other"), None);
        assert_eq!(hash_for(&format!("nothex  {BUNDLE}"), BUNDLE), None);
    }

    #[test]
    fn only_github_over_https() {
        assert!(trusted("https://github.com/Tariq-Anjum/snipt/releases/download/v1.5.0/x"));
        assert!(trusted(LATEST));
        assert!(!trusted("http://github.com/x"));
        assert!(!trusted("https://github.com.evil.example/x"));
    }

    #[test]
    fn plain_notes() {
        assert_eq!(notes("## New: **updates**\r\n\r\n- Faster Home\n"), "New: updates\nFaster Home");
        assert_eq!(notes(&"x".repeat(500)).chars().count(), 398);
    }

    /// Live: `cargo test -p tauri-plugin-telephony -- --ignored live_update` (network; installs into a temp HOME).
    #[test]
    #[ignore]
    fn live_update_into_temp_home() {
        let found = check("1.0.0").expect("check");
        assert!(found.version.is_some(), "GitHub should offer a newer Snipt than 1.0.0");
        let home = std::env::temp_dir().join(format!("snipt-update-test-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        install_into(&home).expect("install");
        assert!(installed_binary(&home).is_file());
        assert!(home.join(".local/share/applications/snipt.desktop").is_file());
        fs::remove_dir_all(&home).unwrap();
    }
}
