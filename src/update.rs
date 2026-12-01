use anyhow::{ensure, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::NamedTempFile;

const REPO: &str = "virusdeflect21/ChatDesk";
const LIMIT: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    url: String,
    digest: String,
    size: u64,
}

fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut parsed = [0; 3];
    for part in &mut parsed {
        let raw = parts.next()?;
        *part = raw.parse().ok()?;
        if part.to_string() != raw {
            return None;
        }
    }
    parts.next().is_none().then_some(parsed)
}

fn platform() -> Option<(&'static str, &'static str)> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some(("windows-x64", "exe")),
        ("linux", "x86_64") => Some(("linux-x64", "tar.gz")),
        ("macos", "aarch64") => Some(("macos-arm64", "tar.gz")),
        _ => None,
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(45)))
        .user_agent(concat!("ChatDesk/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn select_release(data: &Value, current: &str, suffix: (&str, &str)) -> Result<Option<Release>> {
    ensure!(
        data["draft"] == false && data["prerelease"] == false,
        "GitHub did not return a stable release."
    );
    let tag = data["tag_name"]
        .as_str()
        .context("Release tag is missing.")?;
    let latest = tag
        .strip_prefix('v')
        .context("Expected a versioned release tag.")?;
    let latest_version = version(latest).context("Invalid GitHub release version.")?;
    if latest_version <= version(current).context("Invalid installed version.")? {
        return Ok(None);
    }
    let name = format!("ChatDesk-{tag}-{}.{}", suffix.0, suffix.1);
    let asset = data["assets"]
        .as_array()
        .and_then(|assets| {
            assets
                .iter()
                .find(|asset| asset["name"] == name && asset["state"] == "uploaded")
        })
        .with_context(|| format!("GitHub is still preparing {name}. Check again shortly."))?;
    let url = format!("https://github.com/{REPO}/releases/download/{tag}/{name}");
    ensure!(
        asset["browser_download_url"] == url,
        "Unexpected release download location."
    );
    let digest = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("GitHub has not provided a SHA-256 digest for this build.")?;
    let size = asset["size"]
        .as_u64()
        .filter(|s| (1..=LIMIT).contains(s))
        .context("Unexpected release download size.")?;
    Ok(Some(Release {
        version: latest.into(),
        url,
        digest: digest.to_ascii_lowercase(),
        size,
    }))
}

pub fn check() -> Result<Option<Release>> {
    let suffix = platform().context("Install updates manually on this platform.")?;
    let mut response = agent()
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("Could not check GitHub Releases.")?;
    let mut data = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(1024 * 1024)
        .read_to_end(&mut data)?;
    select_release(
        &serde_json::from_slice(&data)?,
        env!("CARGO_PKG_VERSION"),
        suffix,
    )
}

fn verify(bytes: &[u8], release: &Release) -> Result<()> {
    ensure!(
        bytes.len() as u64 == release.size,
        "The download size did not match GitHub."
    );
    ensure!(
        format!("{:x}", Sha256::digest(bytes)) == release.digest,
        "The download checksum did not match GitHub."
    );
    Ok(())
}

pub fn stage(release: &Release) -> Result<NamedTempFile> {
    let exe = std::env::current_exe()?;
    let folder = exe
        .parent()
        .context("Cannot find the ChatDesk installation directory.")?;
    let mut staged = NamedTempFile::new_in(folder)
        .context("The install folder must be writable. Move ChatDesk to a folder you own.")?;
    let mut response = agent()
        .get(&release.url)
        .call()
        .context("Could not download the ChatDesk update.")?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(release.size + 1)
        .read_to_end(&mut bytes)?;
    verify(&bytes, release)?;
    unpack(&bytes, staged.as_file_mut())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    staged.as_file().sync_all()?;
    Ok(staged)
}

#[cfg(windows)]
fn unpack(bytes: &[u8], file: &mut fs::File) -> Result<()> {
    ensure!(
        bytes.starts_with(b"MZ"),
        "The release asset is not a Windows executable."
    );
    file.write_all(bytes)?;
    Ok(())
}

#[cfg(unix)]
fn unpack(bytes: &[u8], file: &mut fs::File) -> Result<()> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut entries = archive.entries()?;
    let mut entry = entries.next().context("The update archive is empty.")??;
    ensure!(
        entry.header().entry_type().is_file()
            && entry.path()?.as_ref() == Path::new("chatdesk-web"),
        "Unexpected executable in the update archive."
    );
    let len = entry.size();
    ensure!((1..=LIMIT).contains(&len), "Unexpected unpacked size.");
    ensure!(
        io::copy(&mut entry, file)? == len,
        "The update archive was truncated."
    );
    drop(entry);
    ensure!(
        entries.next().is_none(),
        "Unexpected extra file in the update archive."
    );
    file.flush()?;
    Ok(())
}

pub fn install(staged: NamedTempFile) -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    #[cfg(windows)]
    {
        install_windows(staged, exe)
    }
    #[cfg(unix)]
    {
        staged
            .persist(&exe)
            .context("Could not replace ChatDesk.")?;
        Ok(exe)
    }
}

#[cfg(windows)]
fn install_windows(staged: NamedTempFile, exe: PathBuf) -> Result<PathBuf> {
    let backup = backup_path(&exe);
    clear_previous(&exe).context("Could not clear the previous ChatDesk executable.")?;
    fs::rename(&exe, &backup).context("Could not move the running ChatDesk executable aside.")?;
    if let Err(err) = staged.persist(&exe) {
        if fs::rename(&backup, &exe).is_err() {
            anyhow::bail!(
                "Could not install or restore ChatDesk. The previous executable is at {}.",
                backup.display()
            );
        }
        return Err(err)
            .context("Could not replace ChatDesk. The previous executable was restored.");
    }
    Ok(exe)
}

#[cfg(windows)]
fn backup_path(exe: &Path) -> PathBuf {
    let mut path = exe.as_os_str().to_os_string();
    path.push(".chatdesk-previous.exe");
    path.into()
}

#[cfg(windows)]
fn clear_previous(exe: &Path) -> io::Result<()> {
    match fs::remove_file(backup_path(exe)) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn cleanup_previous() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let _ = clear_previous(&exe);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_selects_newer_stable_release_for_this_platform() {
        let digest = "a".repeat(64);
        let mut asset = json!({
            "tag_name": "v0.3.10", "prerelease": false, "draft": false,
            "assets": [{
                "name": "ChatDesk-v0.3.10-linux-x64.tar.gz", "state": "uploaded",
                "browser_download_url": "https://github.com/virusdeflect21/ChatDesk/releases/download/v0.3.10/ChatDesk-v0.3.10-linux-x64.tar.gz",
                "digest": format!("sha256:{digest}"), "size": 1
            }]
        });
        assert_eq!(
            select_release(&asset, "0.3.9", ("linux-x64", "tar.gz"))
                .unwrap()
                .unwrap()
                .version,
            "0.3.10"
        );
        assert!(select_release(&asset, "0.4.0", ("linux-x64", "tar.gz"))
            .unwrap()
            .is_none());
        assert!(select_release(&asset, "0.3.9", ("windows-x64", "exe")).is_err());
        asset["assets"][0]["browser_download_url"] = json!("https://example.com/chatdesk");
        assert!(select_release(&asset, "0.3.9", ("linux-x64", "tar.gz")).is_err());
        asset["prerelease"] = json!(true);
        assert!(select_release(&asset, "0.3.9", ("linux-x64", "tar.gz")).is_err());
    }

    #[test]
    fn rejects_corrupt_and_truncated_downloads() {
        let bytes = b"test executable";
        let release = Release {
            version: String::new(),
            url: String::new(),
            digest: format!("{:x}", Sha256::digest(bytes)),
            size: bytes.len() as u64,
        };
        assert!(verify(bytes, &release).is_ok());
        assert!(verify(b"TEST executable", &release).is_err());
        assert!(verify(b"test", &release).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn extracts_only_the_expected_regular_executable() {
        fn archive(name: &str) -> Vec<u8> {
            let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            let mut tar = tar::Builder::new(gz);
            let mut header = tar::Header::new_gnu();
            header.set_size(3);
            header.set_mode(0o755);
            tar.append_data(&mut header, name, &b"app"[..]).unwrap();
            tar.into_inner().unwrap().finish().unwrap()
        }
        let mut file = NamedTempFile::new().unwrap();
        assert!(unpack(&archive("wrong"), file.as_file_mut()).is_err());
        unpack(&archive("chatdesk-web"), file.as_file_mut()).unwrap();
        assert_eq!(fs::read(file.path()).unwrap(), b"app");
    }

    #[cfg(windows)]
    #[test]
    fn replaces_executable_and_keeps_previous_copy() {
        let directory = tempfile::tempdir().unwrap();
        let old = directory.path().join("chatdesk.exe");
        fs::write(&old, b"old").unwrap();
        let mut incoming = NamedTempFile::new_in(directory.path()).unwrap();
        incoming.write_all(b"new").unwrap();
        assert_eq!(install_windows(incoming, old.clone()).unwrap(), old);
        assert_eq!(fs::read(&old).unwrap(), b"new");
        assert_eq!(fs::read(backup_path(&old)).unwrap(), b"old");
    }
}
