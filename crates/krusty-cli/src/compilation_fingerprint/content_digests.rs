//! The content digest of a file, remembered under the file's identity so that a later fingerprint
//! does not read an unchanged file again.
//!
//! A record holds a [`Stamp`] (device, inode, size, and modification and status change times) and
//! the [`digest_file`](krusty_build::digest_file) of the contents the file had under it. A record
//! is used only while the file still has that stamp. Any write moves the status change time, which
//! no program can set back, and a file replaced by another has another inode or status change time.
//!
//! A filesystem records those times in steps, so a second write in the same step leaves the stamp
//! as it was. A digest is therefore recorded only for a file last changed more than
//! [`TIMESTAMP_STEP`] before it was read, and only when its stamp is the same after the read as
//! before it: any later write then stamps the file with a later time.
//!
//! Off Unix the standard library reports no inode or status change time, so nothing is recorded
//! and every file is read every time.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use krusty_build::{digest_contents, digest_files, Digest, Hasher};

/// The coarsest step a filesystem records its times in: FAT's two seconds.
const TIMESTAMP_STEP: Duration = Duration::from_secs(2);

/// Bumped whenever a record's layout or the digest it holds changes.
const RECORD_FORMAT: &str = "krusty file digest record 1";

/// The content digests of one fingerprint, with the directory that remembers them, if any.
pub(super) struct ContentDigests {
    records: Option<PathBuf>,
    clock: fn() -> SystemTime,
}

impl ContentDigests {
    /// Every file is read.
    pub(super) fn read_every_time() -> Self {
        Self {
            records: None,
            clock: SystemTime::now,
        }
    }

    /// A file read once is not read again while it keeps its stamp.
    pub(super) fn remembered_in(records: PathBuf) -> Self {
        Self {
            records: Some(records),
            clock: SystemTime::now,
        }
    }

    /// The digest remembered for the file at `path` as it is now.
    pub(super) fn remembered(&self, path: &Path) -> Option<Digest> {
        let records = self.records.as_ref()?;
        let stamp = Stamp::of(path)?;
        let record = std::fs::read_to_string(records.join(record_name(path))).ok()?;
        let (recorded, digest) = record.trim_end().rsplit_once(' ')?;
        (recorded == stamp.to_string())
            .then(|| Digest::parse_hex(digest))
            .flatten()
    }

    /// The contents of the file at `path`, read now, and their digest.
    pub(super) fn read(&self, path: &Path) -> std::io::Result<(Vec<u8>, Digest)> {
        let before = self.before_reading(path);
        let bytes = std::fs::read(path)?;
        let digest = digest_contents(&bytes);
        self.remember(path, before, digest)?;
        Ok((bytes, digest))
    }

    /// [`digest_files`] of `paths`, reading only the files with no remembered digest.
    pub(super) fn of_files(&self, paths: &[&Path], workers: usize) -> Vec<std::io::Result<Digest>> {
        let known = paths
            .iter()
            .map(|path| self.remembered(path))
            .collect::<Vec<_>>();
        let unknown = paths
            .iter()
            .zip(&known)
            .filter(|(_, known)| known.is_none())
            .map(|(path, _)| *path)
            .collect::<Vec<_>>();
        let before = unknown
            .iter()
            .map(|path| self.before_reading(path))
            .collect::<Vec<_>>();
        let mut read = unknown
            .iter()
            .zip(before)
            .zip(digest_files(&unknown, workers))
            .map(|((path, before), digest)| {
                let digest = digest?;
                self.remember(path, before, digest)?;
                Ok(digest)
            })
            .collect::<Vec<_>>()
            .into_iter();
        known
            .into_iter()
            .map(|known| match known {
                Some(digest) => Ok(digest),
                None => read.next().expect("one digest per unknown file"),
            })
            .collect()
    }

    /// The stamp of the file at `path` if what is read from now on can be recorded under it.
    fn before_reading(&self, path: &Path) -> Option<Stamp> {
        self.records.as_ref()?;
        let now = (self.clock)();
        Stamp::of(path).filter(|stamp| stamp.settled_at(now))
    }

    /// Records `digest` for the file read since `before` was taken, unless it changed meanwhile.
    fn remember(&self, path: &Path, before: Option<Stamp>, digest: Digest) -> std::io::Result<()> {
        let (Some(records), Some(before)) = (&self.records, before) else {
            return Ok(());
        };
        if Stamp::of(path) != Some(before) {
            return Ok(());
        }
        super::publish(records, &record_name(path), &format!("{before} {digest}\n")).map_err(
            |error| std::io::Error::new(error.kind(), format!("cannot record its digest: {error}")),
        )
    }
}

/// One record per path, so a rewritten file replaces its record.
fn record_name(path: &Path) -> String {
    Hasher::new()
        .text("format", RECORD_FORMAT)
        .field("path", path.as_os_str().as_encoded_bytes())
        .finish()
        .to_string()
}

/// What a file's metadata says about which contents it has.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    /// Seconds and nanoseconds since the epoch.
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    #[cfg(unix)]
    fn of(path: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(path).ok()?;
        Some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    #[cfg(not(unix))]
    fn of(_path: &Path) -> Option<Self> {
        None
    }

    /// Whether every write after `now` must move this stamp.
    fn settled_at(&self, now: SystemTime) -> bool {
        let (seconds, nanos) = self.modified.max(self.changed);
        u64::try_from(seconds)
            .ok()
            .zip(u32::try_from(nanos).ok())
            .and_then(|(seconds, nanos)| {
                SystemTime::UNIX_EPOCH.checked_add(Duration::new(seconds, nanos) + TIMESTAMP_STEP)
            })
            .is_some_and(|step_over| step_over < now)
    }
}

impl std::fmt::Display for Stamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            device,
            inode,
            size,
            modified,
            changed,
        } = self;
        write!(
            formatter,
            "{device} {inode} {size} {} {} {} {}",
            modified.0, modified.1, changed.0, changed.1
        )
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{record_name, ContentDigests};
    use krusty_build::{digest_contents, Digest};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime};

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "krusty-content-digests-{tag}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create the scratch directory");
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Digests that see every file just written as long settled.
    fn later(records: &Path) -> ContentDigests {
        ContentDigests {
            records: Some(records.to_path_buf()),
            clock: || SystemTime::now() + Duration::from_secs(60),
        }
    }

    fn digest(digests: &ContentDigests, path: &Path) -> Digest {
        digests
            .of_files(&[path], 1)
            .remove(0)
            .expect("digest the file")
    }

    /// Replaces the digest a record holds, so a lookup shows whether the record answered it.
    fn mark(records: &Path, path: &Path) -> Digest {
        let record = records.join(record_name(path));
        let text = std::fs::read_to_string(&record).expect("a record");
        let marker = digest_contents(b"marker");
        let (stamp, _) = text.trim_end().rsplit_once(' ').expect("a stamp");
        std::fs::write(record, format!("{stamp} {marker}\n")).expect("mark the record");
        marker
    }

    #[test]
    fn an_unchanged_file_is_not_read_again() {
        let scratch = Scratch::new("unchanged");
        let file = scratch.0.join("lib.jar");
        let records = scratch.0.join("records");
        std::fs::write(&file, b"one").expect("write");
        let digests = later(&records);
        assert_eq!(digest(&digests, &file), digest_contents(b"one"));
        let marker = mark(&records, &file);
        assert_eq!(digest(&digests, &file), marker);
        assert_eq!(digests.remembered(&file), Some(marker));
    }

    /// A rewrite in place and a replacement by another file are both read, even with the size and
    /// the modification time kept.
    #[test]
    fn a_changed_file_is_read_again() {
        let scratch = Scratch::new("changed");
        let file = scratch.0.join("lib.jar");
        let records = scratch.0.join("records");
        std::fs::write(&file, b"one").expect("write");
        let digests = later(&records);
        digest(&digests, &file);
        mark(&records, &file);
        let modified = std::fs::metadata(&file)
            .and_then(|metadata| metadata.modified())
            .expect("the modification time");
        let restore_time = |path: &Path| {
            std::fs::File::options()
                .write(true)
                .open(path)
                .and_then(|file| file.set_modified(modified))
                .expect("restore the modification time");
        };

        // Past the step the filesystem stamps writes in.
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(&file, b"two").expect("rewrite");
        restore_time(&file);
        assert_eq!(digest(&digests, &file), digest_contents(b"two"), "in place");

        mark(&records, &file);
        let other = scratch.0.join("other.jar");
        std::fs::write(&other, b"six").expect("write");
        restore_time(&other);
        std::fs::rename(&other, &file).expect("replace");
        assert_eq!(digest(&digests, &file), digest_contents(b"six"), "replaced");
    }

    /// A file changed within a timestamp step of its read could be rewritten without moving its
    /// stamp, so nothing is recorded for it and it is read every time.
    #[test]
    fn a_file_just_written_is_not_remembered() {
        let scratch = Scratch::new("racy");
        let file = scratch.0.join("lib.jar");
        let records = scratch.0.join("records");
        std::fs::write(&file, b"one").expect("write");
        let digests = ContentDigests::remembered_in(records.clone());
        assert_eq!(digest(&digests, &file), digest_contents(b"one"));
        assert_eq!(
            digests.read(&file).expect("read").1,
            digest_contents(b"one")
        );
        assert!(!records.exists(), "no record");
        std::fs::write(&file, b"two").expect("rewrite at once");
        assert_eq!(digest(&digests, &file), digest_contents(b"two"));
    }

    #[test]
    fn a_torn_record_is_read_afresh_and_replaced() {
        let scratch = Scratch::new("torn");
        let file = scratch.0.join("lib.jar");
        let records = scratch.0.join("records");
        std::fs::write(&file, b"one").expect("write");
        let digests = later(&records);
        digest(&digests, &file);
        std::fs::write(records.join(record_name(&file)), b"torn").expect("tear the record");
        assert_eq!(digest(&digests, &file), digest_contents(b"one"));
        assert_eq!(digests.remembered(&file), Some(digest_contents(b"one")));
    }
}
