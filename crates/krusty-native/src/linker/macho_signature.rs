//! Deterministic ad hoc Mach-O code signing without a host signing tool.

use sha2::{Digest, Sha256};

const HASH_PAGE: usize = 4096;
const HASH_LEN: u32 = 32;
const SUPERBLOB_HEADER: u32 = 20;
const DIRECTORY_HEADER: u32 = 88;

pub(super) struct Signature<'a> {
    identifier: &'a str,
    code_limit: u32,
    executable_size: u64,
    hash_offset: u32,
    slots: u32,
    directory_size: u32,
}

impl<'a> Signature<'a> {
    /// Reserve the signature before writing the load commands, which are themselves signed.
    pub(super) fn new(
        code_limit: usize,
        identifier: &'a str,
        executable_size: u64,
    ) -> Option<Self> {
        if identifier.is_empty()
            || identifier.as_bytes().contains(&0)
            || executable_size > code_limit as u64
        {
            return None;
        }
        let slots = u32::try_from(code_limit.div_ceil(HASH_PAGE)).ok()?;
        let code_limit = u32::try_from(code_limit).ok()?;
        let hash_offset = DIRECTORY_HEADER
            .checked_add(u32::try_from(identifier.len()).ok()?)?
            .checked_add(1)?;
        let directory_size = hash_offset.checked_add(slots.checked_mul(HASH_LEN)?)?;
        directory_size.checked_add(SUPERBLOB_HEADER)?;
        Some(Self {
            identifier,
            code_limit,
            executable_size,
            hash_offset,
            slots,
            directory_size,
        })
    }

    pub(super) fn size(&self) -> u32 {
        SUPERBLOB_HEADER + self.directory_size
    }

    pub(super) fn append(self, image: &mut Vec<u8>) -> Option<()> {
        if image.len() != self.code_limit as usize {
            return None;
        }
        let start = image.len();
        image.reserve(self.size() as usize);
        // Embedded SuperBlob with one CodeDirectory at slot zero.
        for value in [0xfade0cc0, self.size(), 1, 0, SUPERBLOB_HEADER] {
            image.extend_from_slice(&value.to_be_bytes());
        }
        // CodeDirectory through version 0x20400 (executable segment metadata).
        for value in [
            0xfade0c02,
            self.directory_size,
            0x20400,
            0x20002,
            self.hash_offset,
            DIRECTORY_HEADER,
            0,
            self.slots,
            self.code_limit,
        ] {
            image.extend_from_slice(&value.to_be_bytes());
        }
        image.extend_from_slice(&[HASH_LEN as u8, 2, 0, 12]);
        image.extend_from_slice(&[0; 32]);
        image.extend_from_slice(&self.executable_size.to_be_bytes());
        image.extend_from_slice(&1_u64.to_be_bytes());
        debug_assert_eq!(
            image.len() - start,
            (SUPERBLOB_HEADER + DIRECTORY_HEADER) as usize
        );
        image.extend_from_slice(self.identifier.as_bytes());
        image.push(0);
        for offset in (0..start).step_by(HASH_PAGE) {
            let hash = Sha256::digest(&image[offset..(offset + HASH_PAGE).min(start)]);
            image.extend_from_slice(&hash);
        }
        debug_assert_eq!(image.len() - start, self.size() as usize);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_each_page_and_only_the_bytes_in_the_image() {
        let mut image = vec![0x33; 4096];
        image.extend_from_slice(b"tail");
        let signature = Signature::new(image.len(), "runtime", 4096).unwrap();
        let size = signature.size();
        signature.append(&mut image).unwrap();
        let blob = &image[4100..];
        assert_eq!(blob.len(), size as usize);
        assert_eq!(
            &blob[..20],
            &[0xfa, 0xde, 0x0c, 0xc0, 0, 0, 0, 180, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 20]
        );
        assert_eq!(&blob[108..116], b"runtime\0");
        assert_eq!(&blob[116..148], &Sha256::digest(&image[..4096])[..]);
        assert_eq!(&blob[148..180], &Sha256::digest(b"tail")[..]);
    }

    #[test]
    fn validates_reserved_signature_layout() {
        assert!(Signature::new(1, "bad\0identifier", 1).is_none());
        assert!(Signature::new(1, "program", 2).is_none());
        let signature = Signature::new(2, "program", 1).unwrap();
        let mut image = vec![0];
        assert!(signature.append(&mut image).is_none());
        assert_eq!(image, [0]);
    }
}
