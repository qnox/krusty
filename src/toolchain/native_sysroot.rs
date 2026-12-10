//! The C library sysroot a Kotlin/Native target's headers are read from, pinned by krusty.
//!
//! `src/native_sysroots.tsv` names, per target, the archive that holds the glibc the target is
//! built against, and its SHA-256. The archive is downloaded once into krusty's dependency cache,
//! verified, and unpacked there: only the sysroot is kept. Nothing reads a Kotlin/Native
//! distribution or `~/.konan`.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};

const MANIFEST: &str = include_str!("../native_sysroots.tsv");

/// One pinned sysroot archive.
#[derive(Debug, PartialEq, Eq)]
pub struct PinnedSysroot<'a> {
    pub konan_target: &'a str,
    pub url: &'a str,
    pub sha256: &'a str,
    /// The directory the archive unpacks to, which is also the Kotlin/Native toolchain
    /// dependency's name.
    pub dependency: &'a str,
    /// The sysroot below [`Self::dependency`].
    pub sysroot: &'a str,
}

/// The pin of `konan_target` in `manifest`.
pub fn pinned_in<'a>(manifest: &'a str, konan_target: &str) -> Result<PinnedSysroot<'a>, String> {
    for line in manifest
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let fields: Vec<&str> = line.split('\t').collect();
        let [target, url, sha256, dependency, sysroot] = fields[..] else {
            return Err(format!("a malformed native sysroot pin: {line:?}"));
        };
        if target == konan_target {
            return Ok(PinnedSysroot {
                konan_target: target,
                url,
                sha256,
                dependency,
                sysroot,
            });
        }
    }
    Err(format!(
        "krusty pins no sysroot for the Kotlin/Native target {konan_target}"
    ))
}

/// The pinned sysroot of `konan_target`.
pub fn pinned(konan_target: &str) -> Result<PinnedSysroot<'static>, String> {
    pinned_in(MANIFEST, konan_target)
}

/// The sysroot of `konan_target`, downloaded and unpacked on first use.
pub fn native_sysroot(konan_target: &str) -> Result<PathBuf, String> {
    // One thread downloads and unpacks; the others wait and find it complete. Another process may
    // still race: it unpacks into its own staging directory, and the first to publish wins.
    static INSTALL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _install = INSTALL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let pin = pinned(konan_target)?;
    let cache = super::deps_cache()?.join("native-sysroots");
    let root = cache.join(pin.sha256);
    let sysroot = root.join(pin.dependency).join(pin.sysroot);
    if root.join(".complete").is_file() {
        return Ok(sysroot);
    }
    std::fs::create_dir_all(&cache).map_err(|e| format!("create {}: {e}", cache.display()))?;
    let url = match std::env::var("KRUSTY_NATIVE_SYSROOT_MIRROR")
        .ok()
        .filter(|v| !v.is_empty())
    {
        Some(mirror) => {
            let name = pin.url.rsplit('/').next().unwrap_or(pin.url);
            format!("{}/{name}", mirror.trim_end_matches('/'))
        }
        None => pin.url.to_string(),
    };
    let archive = cache.join(format!("{}.download-{}", pin.sha256, std::process::id()));
    let policy = krusty_download::RetryPolicy {
        connect_timeout: Duration::from_secs(30),
        attempt_timeout: Duration::from_secs(900),
        retry_delay: Duration::from_secs(5),
        max_attempts: 4,
        request_gap: Duration::ZERO,
    };
    let (outcome, failure) = krusty_download::download(
        &url,
        &archive,
        policy,
        Instant::now() + Duration::from_secs(3000),
    );
    let result = (|| {
        if !outcome.completed {
            return Err(format!(
                "{url} was not downloaded after {} attempt(s): {}",
                outcome.attempts,
                failure.unwrap_or_else(|| "no failure was recorded".to_string())
            ));
        }
        verify_and_unpack(&archive, pin.sha256, pin.sysroot_prefix(), &root)
    })();
    let _ = std::fs::remove_file(&archive);
    result?;
    if !sysroot.is_dir() {
        return Err(format!("{url} holds no {} directory", pin.sysroot));
    }
    std::fs::write(root.join(".complete"), b"")
        .map_err(|e| format!("mark {}: {e}", root.display()))?;
    Ok(sysroot)
}

impl PinnedSysroot<'_> {
    /// The archive path that starts the sysroot.
    fn sysroot_prefix(&self) -> String {
        format!("{}/{}/", self.dependency, self.sysroot)
    }
}

/// Check `archive` against `sha256`, then unpack the entries below `prefix` into `root`, with
/// `prefix`'s leading directories dropped from nowhere: they are kept, so the sysroot sits at
/// `root/<sysroot>`.
fn verify_and_unpack(
    archive: &Path,
    sha256: &str,
    prefix: String,
    root: &Path,
) -> Result<(), String> {
    let mut file =
        std::fs::File::open(archive).map_err(|e| format!("open {}: {e}", archive.display()))?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| format!("read {}: {e}", archive.display()))?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    let actual: String = digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual != sha256 {
        return Err(format!(
            "the sysroot archive's SHA-256 is {actual}, not the pinned {sha256}"
        ));
    }
    let staging = root.with_extension(format!("unpack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let file =
        std::fs::File::open(archive).map_err(|e| format!("open {}: {e}", archive.display()))?;
    let unpacked = unpack_tar(flate2::read::GzDecoder::new(file), &prefix, &staging);
    if let Err(error) = unpacked {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }
    match std::fs::rename(&staging, root) {
        Ok(()) => Ok(()),
        // Another process published the same pinned archive first.
        Err(_) if root.is_dir() => {
            let _ = std::fs::remove_dir_all(&staging);
            Ok(())
        }
        Err(e) => Err(format!("publish {}: {e}", root.display())),
    }
}

/// Unpack the entries of a tar stream whose path starts with `prefix` below `into`. Regular files,
/// directories, symbolic links and hard links are kept; GNU long names and pax paths are read.
fn unpack_tar(mut tar: impl std::io::Read, prefix: &str, into: &Path) -> Result<(), String> {
    let mut long_name: Option<String> = None;
    let mut long_link: Option<String> = None;
    loop {
        let mut header = [0u8; 512];
        if tar.read_exact(&mut header).is_err() || header.iter().all(|b| *b == 0) {
            return Ok(());
        }
        let text = |range: std::ops::Range<usize>| {
            let field = &header[range];
            let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
            String::from_utf8_lossy(&field[..end]).into_owned()
        };
        let size = usize::from_str_radix(text(124..136).trim(), 8)
            .map_err(|_| "a tar entry has no size".to_string())?;
        let kind = header[156];
        let padded = size.div_ceil(512) * 512;
        let mut body = vec![0u8; padded];
        tar.read_exact(&mut body)
            .map_err(|e| format!("a tar entry is cut off: {e}"))?;
        body.truncate(size);
        match kind {
            b'L' => {
                long_name = Some(
                    String::from_utf8_lossy(&body)
                        .trim_end_matches('\0')
                        .to_string(),
                );
                continue;
            }
            b'K' => {
                long_link = Some(
                    String::from_utf8_lossy(&body)
                        .trim_end_matches('\0')
                        .to_string(),
                );
                continue;
            }
            b'x' => {
                let records = String::from_utf8_lossy(&body).into_owned();
                let record = |key: &str| {
                    records.lines().find_map(|line| {
                        line.split_once(' ')?
                            .1
                            .strip_prefix(key)
                            .map(str::to_string)
                    })
                };
                long_name = record("path=").or(long_name);
                long_link = record("linkpath=").or(long_link);
                continue;
            }
            b'g' => continue,
            _ => {}
        }
        let mut name = match long_name.take() {
            Some(name) => name,
            None => {
                let prefix_field = text(345..500);
                let base = text(0..100);
                if prefix_field.is_empty() {
                    base
                } else {
                    format!("{prefix_field}/{base}")
                }
            }
        };
        name = name.trim_start_matches("./").to_string();
        let dir_name = format!("{}/", name.trim_end_matches('/'));
        if !dir_name.starts_with(prefix) && !prefix.starts_with(&dir_name) {
            continue;
        }
        if name.split('/').any(|part| part == "..") {
            return Err(format!("a tar entry escapes the archive: {name}"));
        }
        let path = into.join(&name);
        let parent = path.parent().unwrap_or(into);
        match kind {
            b'5' => std::fs::create_dir_all(&path)
                .map_err(|e| format!("create {}: {e}", path.display()))?,
            b'0' | 0 => {
                if !name.starts_with(prefix) {
                    continue;
                }
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create {}: {e}", parent.display()))?;
                std::fs::write(&path, &body)
                    .map_err(|e| format!("write {}: {e}", path.display()))?;
            }
            b'2' | b'1' if name.starts_with(prefix) => {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create {}: {e}", parent.display()))?;
                let target = long_link.take().unwrap_or_else(|| text(157..257));
                if kind == b'2' {
                    #[cfg(unix)]
                    std::os::unix::fs::symlink(&target, &path)
                        .map_err(|e| format!("link {}: {e}", path.display()))?;
                } else {
                    std::fs::hard_link(into.join(&target), &path)
                        .map_err(|e| format!("link {}: {e}", path.display()))?;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_pins_each_cinterop_target_exactly() {
        let x64 = pinned("linux_x64").expect("linux_x64 is pinned");
        assert_eq!(
            x64.dependency,
            "x86_64-unknown-linux-gnu-gcc-8.3.0-glibc-2.19-kernel-4.9-2"
        );
        assert_eq!(x64.sysroot, "x86_64-unknown-linux-gnu/sysroot");
        assert_eq!(x64.sha256.len(), 64);
        assert_eq!(
            pinned("linux_riscv").unwrap_err(),
            "krusty pins no sysroot for the Kotlin/Native target linux_riscv"
        );
        assert_eq!(
            pinned_in("linux_x64\tonly-two", "linux_x64").unwrap_err(),
            "a malformed native sysroot pin: \"linux_x64\\tonly-two\""
        );
    }

    /// A one-file tar stream, built by hand: header, body padded to 512 bytes, end blocks.
    fn tar_entry(name: &str, kind: u8, body: &[u8], link: &str) -> Vec<u8> {
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
        header[156] = kind;
        header[157..157 + link.len()].copy_from_slice(link.as_bytes());
        let mut entry = header.to_vec();
        entry.extend_from_slice(body);
        entry.resize(512 + body.len().div_ceil(512) * 512, 0);
        entry
    }

    #[test]
    fn only_the_sysroot_is_unpacked() {
        let prefix = "dep/t/sysroot/";
        let mut tar = Vec::new();
        tar.extend(tar_entry(
            "dep/t/sysroot/usr/include/a.h",
            b'0',
            b"int a;\n",
            "",
        ));
        tar.extend(tar_entry(
            "dep/t/sysroot/usr/lib/libm.so",
            b'2',
            b"",
            "libm.so.6",
        ));
        tar.extend(tar_entry("dep/t/bin/gcc", b'0', b"elf", ""));
        tar.extend(vec![0u8; 1024]);
        let into = std::env::temp_dir().join(format!("sysroot-unpack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&into);
        unpack_tar(&tar[..], prefix, &into).expect("unpacks");
        assert_eq!(
            std::fs::read_to_string(into.join("dep/t/sysroot/usr/include/a.h")).unwrap(),
            "int a;\n"
        );
        assert_eq!(
            std::fs::read_link(into.join("dep/t/sysroot/usr/lib/libm.so")).unwrap(),
            Path::new("libm.so.6")
        );
        assert!(!into.join("dep/t/bin").exists());
    }

    #[test]
    fn an_entry_that_escapes_the_archive_is_refused() {
        let mut tar = tar_entry("dep/../../x", b'0', b"x", "");
        tar.extend(vec![0u8; 1024]);
        let into = std::env::temp_dir().join(format!("sysroot-escape-{}", std::process::id()));
        assert_eq!(
            unpack_tar(&tar[..], "dep/", &into).unwrap_err(),
            "a tar entry escapes the archive: dep/../../x"
        );
    }
}
