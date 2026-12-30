//! Which contents a file has, told from its metadata, and the SHA-256 digests a process has already
//! taken, so that an unchanged file is not hashed again.
//!
//! A [`FileStamp`] is a file's device, inode, size, and modification and status change times. Any
//! write moves the status change time, which no program can set back, and a file replaced by another
//! has another inode or status change time.
//!
//! A filesystem records those times in steps, so a second write in the same step leaves the stamp
//! as it was. A digest is therefore kept only for a file last changed more than [`TIMESTAMP_STEP`]
//! before it was read, and only when its stamp is the same after the read as before it: any later
//! write then stamps the file with a later time.
//!
//! Off Unix the standard library reports no inode or status change time, so there is no stamp and
//! every file is hashed every time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

/// The coarsest step a filesystem records its times in: FAT's two seconds.
const TIMESTAMP_STEP: Duration = Duration::from_secs(2);

/// What a file's metadata says about which contents it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    device: u64,
    inode: u64,
    size: u64,
    /// Seconds and nanoseconds since the epoch.
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    #[cfg(unix)]
    pub fn of(path: &Path) -> Option<Self> {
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
    pub fn of(_path: &Path) -> Option<Self> {
        None
    }

    /// Whether every write after `now` must move this stamp.
    pub fn settled_at(&self, now: SystemTime) -> bool {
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

impl std::fmt::Display for FileStamp {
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

/// Proof that bytes just read are the whole contents their file has under one stamp. A read that
/// cannot prove it has none, and its digest is not kept.
#[derive(Clone, Debug)]
pub struct ReadWitness(Option<(PathBuf, FileStamp)>);

/// The SHA-256 digests of the files a process has read, by path and stamp.
pub struct RememberedDigests {
    files: Mutex<HashMap<PathBuf, (FileStamp, [u8; 32])>>,
    clock: fn() -> SystemTime,
}

impl RememberedDigests {
    pub fn new(clock: fn() -> SystemTime) -> Self {
        Self {
            files: Mutex::default(),
            clock,
        }
    }

    /// The digests every compilation in this process shares.
    pub fn process() -> &'static Self {
        static PROCESS: OnceLock<RememberedDigests> = OnceLock::new();
        PROCESS.get_or_init(|| Self::new(SystemTime::now))
    }

    /// Run `read`, which reads the file at `path`, and witness what it read.
    pub fn witness<T, E>(
        &self,
        path: &Path,
        read: impl FnOnce() -> Result<T, E>,
    ) -> Result<(T, ReadWitness), E> {
        // The clock is asked only about a stamp: a target without one may have no clock either.
        let before = FileStamp::of(path).filter(|stamp| stamp.settled_at((self.clock)()));
        let value = read()?;
        let witness = before
            .filter(|stamp| FileStamp::of(path) == Some(*stamp))
            .map(|stamp| (path.to_path_buf(), stamp));
        Ok((value, ReadWitness(witness)))
    }

    /// The digest of the witnessed contents, if an earlier read of them kept one.
    pub fn digest(&self, witness: &ReadWitness) -> Option<[u8; 32]> {
        let (path, stamp) = witness.0.as_ref()?;
        let (recorded, digest) = *self.files().get(path)?;
        (recorded == *stamp).then_some(digest)
    }

    /// Keep `digest`, taken of the witnessed contents.
    pub fn remember(&self, witness: &ReadWitness, digest: [u8; 32]) {
        if let Some((path, stamp)) = &witness.0 {
            self.files().insert(path.clone(), (*stamp, digest));
        }
    }

    /// A panic while the lock is held cannot leave a half-written value: a write is one insertion.
    fn files(&self) -> MutexGuard<'_, HashMap<PathBuf, (FileStamp, [u8; 32])>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::RememberedDigests;
    use std::time::{Duration, SystemTime};

    fn later() -> SystemTime {
        SystemTime::now() + Duration::from_secs(60)
    }

    fn file(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("krusty-{name}-{}", std::process::id()));
        std::fs::write(&path, b"first").expect("write");
        path
    }

    fn read(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    #[test]
    fn a_settled_file_keeps_its_digest_until_it_is_written() {
        let path = file("settled-digest");
        let digests = RememberedDigests::new(later);
        let (_, first) = digests.witness(&path, || read(&path)).expect("read");
        digests.remember(&first, [1; 32]);
        let (_, again) = digests.witness(&path, || read(&path)).expect("read again");
        assert_eq!(digests.digest(&again), Some([1; 32]));

        std::fs::write(&path, b"other, longer").expect("rewrite");
        let (_, rewritten) = digests.witness(&path, || read(&path)).expect("read");
        assert_eq!(digests.digest(&rewritten), None);
        std::fs::remove_file(path).expect("remove");
    }

    #[test]
    fn a_file_changed_within_the_timestamp_step_keeps_no_digest() {
        let path = file("fresh-digest");
        let digests = RememberedDigests::new(SystemTime::now);
        let (_, witness) = digests.witness(&path, || read(&path)).expect("read");
        digests.remember(&witness, [1; 32]);
        assert_eq!(digests.digest(&witness), None);
        std::fs::remove_file(path).expect("remove");
    }

    #[test]
    fn a_file_written_while_it_is_read_keeps_no_digest() {
        let path = file("torn-digest");
        let digests = RememberedDigests::new(later);
        let (_, witness) = digests
            .witness(&path, || {
                let bytes = read(&path);
                std::fs::write(&path, b"written meanwhile")?;
                bytes
            })
            .expect("read");
        digests.remember(&witness, [1; 32]);
        assert_eq!(digests.digest(&witness), None);
        std::fs::remove_file(path).expect("remove");
    }
}
