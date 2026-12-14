//! The ZIP directory records and entry validation shared by on-disk and memory KLIBs.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::{reject_duplicate_entries, validate_entry_path, KlibError};

#[derive(Clone, Copy)]
pub(super) struct ZipDirectoryLayout {
    start: u64,
    end: u64,
    entry_count: u16,
}

pub(super) fn invalid_zip(path: &Path, detail: impl Into<String>) -> KlibError {
    KlibError::InvalidZip {
        path: path.to_path_buf(),
        detail: detail.into(),
    }
}

pub(super) fn zip_entries(
    path: &Path,
    archive: &mut zip::ZipArchive<impl Read + Seek>,
    directory: ZipDirectoryLayout,
) -> Result<Vec<String>, KlibError> {
    if archive.central_directory_start() != directory.start
        || archive.len() != usize::from(directory.entry_count)
    {
        return Err(KlibError::InvalidZip {
            path: path.to_path_buf(),
            detail: "central-directory layout disagrees with EOCD".to_string(),
        });
    }
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|error| KlibError::InvalidZip {
                path: path.to_path_buf(),
                detail: error.to_string(),
            })?;
        let name = std::str::from_utf8(file.name_raw()).map_err(|_| KlibError::NonUtf8Entry {
            archive: path.to_path_buf(),
            path: PathBuf::from(format!("zip entry #{index}")),
        })?;
        let entry_path = name.strip_suffix('/').unwrap_or(name);
        validate_entry_path(path, entry_path)?;
        if file
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(KlibError::SymlinkEntry {
                archive: path.to_path_buf(),
                path: PathBuf::from(name),
            });
        }
        if name.ends_with('/') {
            continue;
        }
        entries.push(name.to_string());
    }
    entries.sort();
    reject_duplicate_entries(path, &entries)?;
    if !entries.iter().any(|entry| entry.starts_with("default/")) {
        return Err(KlibError::MissingDefaultTree {
            path: path.to_path_buf(),
        });
    }
    Ok(entries)
}

pub(super) fn read_zip_entry(
    root: &Path,
    archive: &Mutex<zip::ZipArchive<impl Read + Seek>>,
    entry: &str,
) -> Result<Vec<u8>, KlibError> {
    let mut archive = archive.lock().map_err(|_| KlibError::PoisonedArchive {
        path: root.to_path_buf(),
    })?;
    let mut file = archive
        .by_name(entry)
        .map_err(|error| KlibError::InvalidZip {
            path: root.to_path_buf(),
            detail: error.to_string(),
        })?;
    let mut bytes = Vec::with_capacity(file.size() as usize);
    file.read_to_end(&mut bytes)
        .map_err(|source| KlibError::Io {
            operation: "read",
            path: root.join(entry),
            source,
        })?;
    Ok(bytes)
}

pub(super) fn census(
    path: &Path,
    reader: &mut (impl Read + Seek),
    length: u64,
) -> Result<ZipDirectoryLayout, KlibError> {
    let directory = zip_directory_layout(path, reader, length)?;
    reject_duplicate_zip_entries(path, directory, reader)?;
    Ok(directory)
}

/// Read the non-ZIP64 end record and turn its relative directory offset into an absolute file
/// range. The range and count are the authority for the later census; neither an early signature
/// nor EOF may silently shorten it.
fn zip_directory_layout(
    path: &Path,
    file: &mut (impl Read + Seek),
    length: u64,
) -> Result<ZipDirectoryLayout, KlibError> {
    const EOCD_SIGNATURE: [u8; 4] = 0x0605_4b50u32.to_le_bytes();
    const ZIP64_LOCATOR_SIGNATURE: [u8; 4] = 0x0706_4b50u32.to_le_bytes();
    const EOCD_FIXED: usize = 22;
    const MAX_COMMENT: usize = u16::MAX as usize;

    let tail_length = length.min((EOCD_FIXED + MAX_COMMENT) as u64) as usize;
    file.seek(SeekFrom::Start(length - tail_length as u64))
        .map_err(|source| KlibError::Io {
            operation: "seek",
            path: path.to_path_buf(),
            source,
        })?;
    let mut tail = vec![0; tail_length];
    file.read_exact(&mut tail).map_err(|source| KlibError::Io {
        operation: "read ZIP end record",
        path: path.to_path_buf(),
        source,
    })?;
    let Some(relative_eocd) = (0..=tail.len().saturating_sub(EOCD_FIXED))
        .rev()
        .find(|&offset| {
            tail.get(offset..offset + 4) == Some(&EOCD_SIGNATURE)
                && tail
                    .get(offset + 20..offset + 22)
                    .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]) as usize)
                    .is_some_and(|comment| offset + EOCD_FIXED + comment == tail.len())
        })
    else {
        return Err(invalid_zip(
            path,
            "invalid Zip archive: Could not find EOCD",
        ));
    };
    let eocd = &tail[relative_eocd..relative_eocd + EOCD_FIXED];
    let absolute_eocd = length - tail_length as u64 + relative_eocd as u64;
    let has_zip64_locator = if relative_eocd >= 20 {
        tail.get(relative_eocd - 20..relative_eocd - 16) == Some(&ZIP64_LOCATOR_SIGNATURE)
    } else if absolute_eocd >= 20 {
        file.seek(SeekFrom::Start(absolute_eocd - 20))
            .map_err(|source| KlibError::Io {
                operation: "seek",
                path: path.to_path_buf(),
                source,
            })?;
        let mut signature = [0; 4];
        file.read_exact(&mut signature)
            .map_err(|source| KlibError::Io {
                operation: "read ZIP64 locator",
                path: path.to_path_buf(),
                source,
            })?;
        signature == ZIP64_LOCATOR_SIGNATURE
    } else {
        false
    };
    if has_zip64_locator {
        return Err(invalid_zip(path, "ZIP64 KLIB archives are unsupported"));
    }
    let disk = u16::from_le_bytes([eocd[4], eocd[5]]);
    let directory_disk = u16::from_le_bytes([eocd[6], eocd[7]]);
    let disk_entries = u16::from_le_bytes([eocd[8], eocd[9]]);
    let entry_count = u16::from_le_bytes([eocd[10], eocd[11]]);
    let directory_size = u32::from_le_bytes([eocd[12], eocd[13], eocd[14], eocd[15]]);
    let directory_offset = u32::from_le_bytes([eocd[16], eocd[17], eocd[18], eocd[19]]);
    if disk == u16::MAX
        || directory_disk == u16::MAX
        || disk_entries == u16::MAX
        || entry_count == u16::MAX
        || directory_size == u32::MAX
        || directory_offset == u32::MAX
    {
        return Err(invalid_zip(path, "ZIP64 KLIB archives are unsupported"));
    }
    if disk != 0 || directory_disk != 0 || disk_entries != entry_count {
        return Err(invalid_zip(
            path,
            "multi-disk KLIB ZIP archives are unsupported",
        ));
    }
    let relative_end = u64::from(directory_offset)
        .checked_add(u64::from(directory_size))
        .ok_or_else(|| invalid_zip(path, "central-directory range overflows"))?;
    let archive_prefix = absolute_eocd
        .checked_sub(relative_end)
        .ok_or_else(|| invalid_zip(path, "central-directory range exceeds the archive"))?;
    let start = archive_prefix + u64::from(directory_offset);
    let end = start + u64::from(directory_size);
    if end != absolute_eocd {
        return Err(invalid_zip(
            path,
            "central-directory range does not end at EOCD",
        ));
    }
    Ok(ZipDirectoryLayout {
        start,
        end,
        entry_count,
    })
}

/// `zip` indexes central-directory records by raw name, so a later duplicate replaces the earlier
/// record before `ZipArchive::len`/`by_index` can expose it. Census the exact EOCD-owned range first.
fn reject_duplicate_zip_entries(
    archive: &Path,
    directory: ZipDirectoryLayout,
    file: &mut (impl Read + Seek),
) -> Result<(), KlibError> {
    const CENTRAL_DIRECTORY_HEADER: u32 = 0x0201_4b50;
    const FIXED_AFTER_SIGNATURE: usize = 42;

    file.seek(SeekFrom::Start(directory.start))
        .map_err(|source| KlibError::Io {
            operation: "seek",
            path: archive.to_path_buf(),
            source,
        })?;
    let mut names = crate::fx_hash::HashSet::<Vec<u8>>::default();
    for index in 0..directory.entry_count {
        let mut signature = [0u8; 4];
        file.read_exact(&mut signature).map_err(|_| {
            invalid_zip(
                archive,
                format!("truncated central-directory entry {index}"),
            )
        })?;
        if u32::from_le_bytes(signature) != CENTRAL_DIRECTORY_HEADER {
            return Err(invalid_zip(
                archive,
                format!("invalid central-directory entry {index} signature"),
            ));
        }
        let mut fixed = [0u8; FIXED_AFTER_SIGNATURE];
        file.read_exact(&mut fixed).map_err(|_| {
            invalid_zip(
                archive,
                format!("truncated central-directory entry {index}"),
            )
        })?;
        let name_length = u16::from_le_bytes([fixed[24], fixed[25]]) as usize;
        let extra_length = u16::from_le_bytes([fixed[26], fixed[27]]) as usize;
        let comment_length = u16::from_le_bytes([fixed[28], fixed[29]]) as usize;
        let variable_length = name_length + extra_length + comment_length;
        let variable_start = file.stream_position().map_err(|source| KlibError::Io {
            operation: "inspect central directory",
            path: archive.to_path_buf(),
            source,
        })?;
        if variable_start
            .checked_add(variable_length as u64)
            .is_none_or(|end| end > directory.end)
        {
            return Err(invalid_zip(
                archive,
                format!("central-directory entry {index} exceeds EOCD bounds"),
            ));
        }
        let mut name = vec![0u8; name_length];
        file.read_exact(&mut name).map_err(|_| {
            invalid_zip(
                archive,
                format!("truncated central-directory entry {index} name"),
            )
        })?;
        if !names.insert(name.clone()) {
            let entry = String::from_utf8(name).map_err(|_| KlibError::NonUtf8Entry {
                archive: archive.to_path_buf(),
                path: PathBuf::from("duplicate zip entry"),
            })?;
            return Err(KlibError::DuplicateEntry {
                archive: archive.to_path_buf(),
                entry,
            });
        }
        let trailing = i64::from(extra_length as u32 + comment_length as u32);
        file.seek(SeekFrom::Current(trailing)).map_err(|_| {
            invalid_zip(
                archive,
                format!("truncated central-directory entry {index} trailer"),
            )
        })?;
    }
    let position = file.stream_position().map_err(|source| KlibError::Io {
        operation: "inspect central directory",
        path: archive.to_path_buf(),
        source,
    })?;
    if position != directory.end {
        return Err(invalid_zip(
            archive,
            format!(
                "central-directory count ends at byte {position}, expected {}",
                directory.end
            ),
        ));
    }
    Ok(())
}
