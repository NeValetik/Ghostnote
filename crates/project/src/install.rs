//! Downloads a plugin from a [`Download`] description and puts it in `plugins/<format>/`.
//!
//! The download is hashed while it arrives and compared with the pinned SHA-256 **before**
//! anything is unpacked; a mismatch is an error and leaves nothing behind. Archives are unpacked
//! with every path checked, so an archive cannot write outside the plugin's own folder. Nothing
//! that was downloaded is ever run.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::{ProjectError, Result, io_at};
use crate::resolve::{Download, download_url_is_allowed, is_plain_file_name, safe_archive_path};

/// Largest download accepted (the biggest default plugin is about 100 MB).
pub const MAX_DOWNLOAD_BYTES: u64 = 1 << 30;
/// Largest total size of what an archive may unpack to; stops zip bombs.
pub const MAX_UNPACKED_BYTES: u64 = 3 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub downloaded: u64,
    /// Size announced by the server, when it announced one.
    pub total: Option<u64>,
}

fn fail(d: &Download, message: impl std::fmt::Display) -> ProjectError {
    ProjectError::Invalid(format!("{}: {message}", d.name))
}

/// Downloads and installs one plugin, returning the path it was installed at.
pub fn install(d: &Download, plugins_dir: &Path, mut progress: impl FnMut(Progress)) -> Result<PathBuf> {
    if !download_url_is_allowed(&d.url) {
        return Err(fail(d, "downloads must use https"));
    }
    if d.format != "vst3" && d.format != "vst2" {
        return Err(fail(d, format!("unknown plugin format {:?}", d.format)));
    }
    if !is_plain_file_name(&d.install_name) || d.extract.as_deref().is_some_and(|e| !safe_archive_path(e)) {
        return Err(fail(d, "the plugin's file name is not safe to use"));
    }
    let target_dir = plugins_dir.join(&d.format);
    fs::create_dir_all(&target_dir).map_err(io_at(&target_dir))?;
    let work = tempfile::Builder::new().prefix(".ghostnote-download-").tempdir_in(&target_dir).map_err(io_at(&target_dir))?;

    // 1. Download into a file, hashing as it arrives.
    let archive = work.path().join("download");
    download(d, &archive, &mut progress)?;

    // 2. Unpack (or take the file as it is) into a staging path next to the final one.
    let staged = work.path().join("staged");
    match &d.extract {
        Some(inner) => unpack(d, &archive, inner, &staged)?,
        None => fs::rename(&archive, &staged).map_err(io_at(&staged))?,
    }

    // 3. Swap it in. The old copy is removed only now, when the new one is complete.
    let target = target_dir.join(&d.install_name);
    if target.is_dir() {
        fs::remove_dir_all(&target).map_err(io_at(&target))?;
    } else if target.exists() {
        fs::remove_file(&target).map_err(io_at(&target))?;
    }
    fs::rename(&staged, &target).map_err(io_at(&target))?;
    Ok(target)
}

fn download(d: &Download, dest: &Path, progress: &mut impl FnMut(Progress)) -> Result<()> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .user_agent("Ghostnote plugin installer")
        .build();
    let response = agent.get(&d.url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => fail(d, format!("the download failed (HTTP {code})")),
        other => fail(d, format!("could not connect: {other}")),
    })?;
    let total = response.header("Content-Length").and_then(|v| v.parse::<u64>().ok());
    if total.is_some_and(|t| t > MAX_DOWNLOAD_BYTES) {
        return Err(fail(d, "the download is larger than Ghostnote accepts"));
    }
    let mut reader = response.into_reader().take(MAX_DOWNLOAD_BYTES + 1);
    let mut file = File::create(dest).map_err(io_at(dest))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_report = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(|e| fail(d, format!("the download was interrupted: {e}")))?;
        if n == 0 {
            break;
        }
        downloaded += n as u64;
        if downloaded > MAX_DOWNLOAD_BYTES {
            return Err(fail(d, "the download is larger than Ghostnote accepts"));
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(io_at(dest))?;
        if downloaded - last_report >= 512 * 1024 {
            last_report = downloaded;
            progress(Progress { downloaded, total });
        }
    }
    file.flush().map_err(io_at(dest))?;
    progress(Progress { downloaded, total: total.or(Some(downloaded)) });
    let got = hex(&hasher.finalize());
    if got != d.sha256 {
        return Err(fail(
            d,
            format!("the download does not match its checksum (expected {}…, got {}…); nothing was installed", &d.sha256[..12.min(d.sha256.len())], &got[..12]),
        ));
    }
    Ok(())
}

/// Unpacks `inner` (a file, or a folder and everything under it) from the zip at `archive` to `staged`.
fn unpack(d: &Download, archive: &Path, inner: &str, staged: &Path) -> Result<()> {
    let file = File::open(archive).map_err(io_at(archive))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| fail(d, format!("the download is not a zip archive: {e}")))?;
    let inner = inner.replace('\\', "/");
    let inner = inner.trim_end_matches('/');
    let prefix = format!("{inner}/");
    let mut found = false;
    let mut unpacked = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| fail(d, format!("the archive is damaged: {e}")))?;
        let raw = entry.name().replace('\\', "/");
        let relative = if raw == inner {
            String::new()
        } else if let Some(rest) = raw.strip_prefix(&prefix) {
            rest.to_owned()
        } else {
            continue;
        };
        // The name must stay inside the archive's own tree, whatever the archive claims.
        if entry.enclosed_name().is_none() {
            return Err(fail(d, format!("the archive contains an unsafe path ({raw:?}); nothing was installed")));
        }
        if !relative.is_empty() && !safe_archive_path(relative.trim_end_matches('/')) {
            return Err(fail(d, format!("the archive contains an unsafe path ({raw:?}); nothing was installed")));
        }
        found = true;
        let out = if relative.is_empty() { staged.to_path_buf() } else { staged.join(relative.trim_end_matches('/')) };
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(io_at(&out))?;
            continue;
        }
        if entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            continue; // symbolic links are never created
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(io_at(parent))?;
        }
        let mut w = File::create(&out).map_err(io_at(&out))?;
        let room = MAX_UNPACKED_BYTES.saturating_sub(unpacked);
        let copied = io::copy(&mut (&mut entry).take(room + 1), &mut w).map_err(io_at(&out))?;
        unpacked += copied;
        if unpacked > MAX_UNPACKED_BYTES {
            return Err(fail(d, "the archive unpacks to more than Ghostnote accepts"));
        }
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&out, fs::Permissions::from_mode(mode & 0o777));
        }
    }
    if !found || !staged.exists() {
        return Err(fail(d, format!("{inner} is not in the downloaded archive")));
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    /// Serves `body` once per request with the given status on a free local port.
    fn serve(status: &'static str, body: Vec<u8>, requests: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for _ in 0..requests {
                let Ok((mut stream, _)) = listener.accept() else { return };
                let mut req = [0u8; 2048];
                let _ = stream.read(&mut req);
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}/plugin.zip")
    }

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            for (name, data) in files {
                if name.ends_with('/') {
                    w.add_directory(*name, opts).unwrap();
                } else {
                    w.start_file(*name, opts).unwrap();
                    w.write_all(data).unwrap();
                }
            }
            w.finish().unwrap();
        }
        buf
    }

    fn sha(bytes: &[u8]) -> String {
        hex(&Sha256::digest(bytes))
    }

    fn download_of(url: String, body: &[u8], extract: Option<&str>, install_name: &str) -> Download {
        Download {
            id: "ext.vst3.test".into(),
            name: "Test Plugin".into(),
            format: "vst3".into(),
            version: Some("1.0".into()),
            url,
            sha256: sha(body),
            extract: extract.map(str::to_owned),
            install_name: install_name.into(),
        }
    }

    fn leftovers(plugins: &Path) -> Vec<String> {
        let dir = plugins.join("vst3");
        if !dir.exists() {
            return vec![];
        }
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn a_single_file_inside_a_zip_is_installed_with_its_folder_dropped() {
        let body = zip_of(&[("pack/readme.txt", b"hi"), ("pack/VST3/Bell.vst3", b"binary")]);
        let url = serve("200 OK", body.clone(), 1);
        let plugins = tempfile::tempdir().unwrap();
        let d = download_of(url, &body, Some("pack/VST3/Bell.vst3"), "Bell.vst3");
        let mut seen = Vec::new();
        let at = install(&d, plugins.path(), |p| seen.push(p)).unwrap();
        assert_eq!(at, plugins.path().join("vst3/Bell.vst3"));
        assert_eq!(fs::read(&at).unwrap(), b"binary");
        assert_eq!(leftovers(plugins.path()), ["Bell.vst3"], "no temporary files stay behind");
        let last = seen.last().unwrap();
        assert_eq!((last.downloaded, last.total), (body.len() as u64, Some(body.len() as u64)));
    }

    #[test]
    fn a_vst3_bundle_folder_is_installed_whole() {
        let body = zip_of(&[
            ("Dexed.vst3/", b""),
            ("Dexed.vst3/Contents/", b""),
            ("Dexed.vst3/Contents/x86_64-win/Dexed.vst3", b"dll"),
            ("Dexed.vst3/Contents/Resources/moduleinfo.json", b"{}"),
            ("Other.vst3/Contents/x.bin", b"not me"),
        ]);
        let url = serve("200 OK", body.clone(), 1);
        let plugins = tempfile::tempdir().unwrap();
        let d = download_of(url, &body, Some("Dexed.vst3"), "Dexed.vst3");
        let at = install(&d, plugins.path(), |_| {}).unwrap();
        assert_eq!(fs::read(at.join("Contents/x86_64-win/Dexed.vst3")).unwrap(), b"dll");
        assert!(at.join("Contents/Resources/moduleinfo.json").is_file());
        assert!(!plugins.path().join("vst3/Other.vst3").exists(), "only the named plugin is unpacked");
    }

    #[test]
    fn a_download_that_is_the_plugin_itself_needs_no_archive() {
        let body = b"raw plugin bytes".to_vec();
        let url = serve("200 OK", body.clone(), 1);
        let plugins = tempfile::tempdir().unwrap();
        let d = download_of(url, &body, None, "Raw.vst3");
        let at = install(&d, plugins.path(), |_| {}).unwrap();
        assert_eq!(fs::read(at).unwrap(), body);
    }

    #[test]
    fn a_wrong_checksum_installs_nothing_and_keeps_the_old_copy() {
        let body = zip_of(&[("Bell.vst3", b"new")]);
        let url = serve("200 OK", body.clone(), 1);
        let plugins = tempfile::tempdir().unwrap();
        fs::create_dir_all(plugins.path().join("vst3")).unwrap();
        fs::write(plugins.path().join("vst3/Bell.vst3"), b"old").unwrap();
        let mut d = download_of(url, &body, Some("Bell.vst3"), "Bell.vst3");
        d.sha256 = sha(b"something else");
        let err = install(&d, plugins.path(), |_| {}).unwrap_err().to_string();
        assert!(err.contains("checksum") && err.contains("nothing was installed"), "{err}");
        assert_eq!(fs::read(plugins.path().join("vst3/Bell.vst3")).unwrap(), b"old");
        assert_eq!(leftovers(plugins.path()), ["Bell.vst3"]);
    }

    #[test]
    fn an_existing_copy_is_replaced_by_a_good_download() {
        let body = zip_of(&[("Bell.vst3", b"new")]);
        let url = serve("200 OK", body.clone(), 1);
        let plugins = tempfile::tempdir().unwrap();
        fs::create_dir_all(plugins.path().join("vst3/Bell.vst3/old")).unwrap();
        let d = download_of(url, &body, Some("Bell.vst3"), "Bell.vst3");
        let at = install(&d, plugins.path(), |_| {}).unwrap();
        assert_eq!(fs::read(at).unwrap(), b"new", "the old folder was replaced by the new file");
    }

    #[test]
    fn a_missing_file_in_the_archive_is_reported() {
        let body = zip_of(&[("Other.vst3", b"x")]);
        let url = serve("200 OK", body.clone(), 1);
        let plugins = tempfile::tempdir().unwrap();
        let d = download_of(url, &body, Some("Bell.vst3"), "Bell.vst3");
        let err = install(&d, plugins.path(), |_| {}).unwrap_err().to_string();
        assert!(err.contains("Bell.vst3 is not in the downloaded archive"), "{err}");
        assert!(leftovers(plugins.path()).is_empty());
    }

    #[test]
    fn an_archive_path_that_climbs_out_is_refused() {
        let body = zip_of(&[("Bell.vst3/ok.bin", b"fine"), ("Bell.vst3/../../escape.txt", b"gotcha")]);
        let url = serve("200 OK", body.clone(), 1);
        let plugins = tempfile::tempdir().unwrap();
        let d = download_of(url, &body, Some("Bell.vst3"), "Bell.vst3");
        let err = install(&d, plugins.path(), |_| {}).unwrap_err().to_string();
        assert!(err.contains("unsafe path"), "{err}");
        assert!(!plugins.path().join("escape.txt").exists() && !plugins.path().parent().unwrap().join("escape.txt").exists());
        assert!(leftovers(plugins.path()).is_empty());
    }

    #[test]
    fn a_failed_request_is_an_error() {
        let url = serve("404 Not Found", b"nope".to_vec(), 1);
        let plugins = tempfile::tempdir().unwrap();
        let d = download_of(url, b"nope", Some("Bell.vst3"), "Bell.vst3");
        let err = install(&d, plugins.path(), |_| {}).unwrap_err().to_string();
        assert!(err.contains("HTTP 404"), "{err}");
    }

    #[test]
    fn unsafe_requests_are_refused_before_any_network_use() {
        let plugins = tempfile::tempdir().unwrap();
        let mut d = download_of("http://example.com/x.zip".into(), b"", None, "X.vst3");
        assert!(install(&d, plugins.path(), |_| {}).unwrap_err().to_string().contains("https"));
        d.url = "https://example.com/x.zip".into();
        d.install_name = "../X.vst3".into();
        assert!(install(&d, plugins.path(), |_| {}).unwrap_err().to_string().contains("not safe"));
        d.install_name = "X.vst3".into();
        d.format = "exe".into();
        assert!(install(&d, plugins.path(), |_| {}).unwrap_err().to_string().contains("format"));
    }
}
