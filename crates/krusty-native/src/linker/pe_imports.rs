//! PE32+ import descriptors, lookup tables, and the loader-writable import address table.

use std::collections::{BTreeMap, BTreeSet};

type ImportNames<'a> = BTreeMap<&'a str, BTreeSet<&'a str>>;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ImportError {
    InvalidName,
    AddressOverflow,
}

#[derive(Debug, Default)]
pub(super) struct ImportSection<'a> {
    pub(super) bytes: Vec<u8>,
    pub(super) descriptor_size: u32,
    pub(super) iat_rva: u32,
    pub(super) iat_size: u32,
    pub(super) slots: BTreeMap<(&'a str, &'a str), u32>,
}

pub(super) fn write_imports<'a>(
    section_rva: u32,
    libraries: &ImportNames<'a>,
) -> Result<ImportSection<'a>, ImportError> {
    if libraries.is_empty() {
        return Ok(ImportSection::default());
    }

    const DESCRIPTOR_SIZE: usize = 20;
    const THUNK_SIZE: usize = 8;
    let descriptor_size = (libraries.len() + 1) * DESCRIPTOR_SIZE;
    let iat = descriptor_size.next_multiple_of(THUNK_SIZE);
    let iat_size = libraries
        .values()
        .map(|names| names.len() + 1)
        .sum::<usize>()
        * THUNK_SIZE;
    let lookup = iat + iat_size;
    let mut bytes = vec![0; lookup + iat_size];
    let mut slots = BTreeMap::new();
    let mut thunk = 0;
    for (index, (&dll, names)) in libraries.iter().enumerate() {
        let descriptor = index * DESCRIPTOR_SIZE;
        let dll_offset = append_name(&mut bytes, dll, false)?;
        let dll_rva = address(section_rva, dll_offset)?;
        let lookup_rva = address(section_rva, lookup + thunk)?;
        let address_table_rva = address(section_rva, iat + thunk)?;
        bytes[descriptor..descriptor + 4].copy_from_slice(&lookup_rva.to_le_bytes());
        bytes[descriptor + 12..descriptor + 16].copy_from_slice(&dll_rva.to_le_bytes());
        bytes[descriptor + 16..descriptor + 20].copy_from_slice(&address_table_rva.to_le_bytes());
        for &name in names {
            let hint_offset = append_name(&mut bytes, name, true)?;
            let hint = u64::from(address(section_rva, hint_offset)?).to_le_bytes();
            bytes[iat + thunk..iat + thunk + THUNK_SIZE].copy_from_slice(&hint);
            bytes[lookup + thunk..lookup + thunk + THUNK_SIZE].copy_from_slice(&hint);
            slots.insert((dll, name), address(section_rva, iat + thunk)?);
            thunk += THUNK_SIZE;
        }
        // Both tables already contain a zero terminator for this DLL.
        thunk += THUNK_SIZE;
    }
    address(section_rva, bytes.len() - 1)?;
    Ok(ImportSection {
        bytes,
        descriptor_size: address(0, descriptor_size)?,
        iat_rva: address(section_rva, iat)?,
        iat_size: address(0, iat_size)?,
        slots,
    })
}

fn append_name(bytes: &mut Vec<u8>, name: &str, with_hint: bool) -> Result<usize, ImportError> {
    if name.is_empty() || !name.is_ascii() || name.as_bytes().contains(&0) {
        return Err(ImportError::InvalidName);
    }
    if with_hint {
        bytes.resize(bytes.len().next_multiple_of(2), 0);
    }
    let offset = bytes.len();
    if with_hint {
        bytes.extend_from_slice(&0_u16.to_le_bytes());
    }
    bytes.extend_from_slice(name.as_bytes());
    bytes.push(0);
    Ok(offset)
}

fn address(base: u32, offset: usize) -> Result<u32, ImportError> {
    u32::try_from(offset)
        .ok()
        .and_then(|offset| base.checked_add(offset))
        .ok_or(ImportError::AddressOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..][..4].try_into().unwrap())
    }

    #[test]
    fn builds_two_import_descriptors_with_contiguous_address_tables() {
        let imports = BTreeMap::from([
            ("KERNEL32.dll", BTreeSet::from(["ExitProcess", "WriteFile"])),
            ("SHELL32.dll", BTreeSet::from(["CommandLineToArgvW"])),
        ]);
        let section = write_imports(0x2000, &imports).unwrap();
        assert_eq!(section.descriptor_size, 60);
        assert_eq!(section.iat_rva, 0x2040);
        assert_eq!(section.iat_size, 40);
        assert_eq!(section.slots[&("KERNEL32.dll", "ExitProcess")], 0x2040);
        assert_eq!(section.slots[&("KERNEL32.dll", "WriteFile")], 0x2048);
        assert_eq!(
            section.slots[&("SHELL32.dll", "CommandLineToArgvW")],
            0x2058
        );
        let bytes = section.bytes;
        assert_eq!(word(&bytes, 16), 0x2040);
        assert_eq!(word(&bytes, 36), 0x2058);
        assert_eq!(&bytes[40..60], &[0; 20]);
        assert_eq!(word(&bytes, 0x50), 0);
        assert_eq!(word(&bytes, 0x60), 0);
        let kernel = (word(&bytes, 12) - 0x2000) as usize;
        assert_eq!(&bytes[kernel..kernel + 13], b"KERNEL32.dll\0");
        let exit = (word(&bytes, 0x40) - 0x2000) as usize;
        assert_eq!(&bytes[exit..exit + 14], b"\0\0ExitProcess\0");
        let lookup = (word(&bytes, 0) - 0x2000) as usize;
        assert_eq!(&bytes[lookup..lookup + 24], &bytes[0x40..0x58]);
    }

    #[test]
    fn validates_empty_tables_and_import_names() {
        let empty = write_imports(0x2000, &BTreeMap::new()).unwrap();
        assert!(empty.bytes.is_empty());
        assert_eq!(
            (empty.descriptor_size, empty.iat_rva, empty.iat_size),
            (0, 0, 0)
        );
        let bad_name = BTreeMap::from([("KERNEL32.dll", BTreeSet::from(["Exit\0Process"]))]);
        assert_eq!(
            write_imports(0x2000, &bad_name).unwrap_err(),
            ImportError::InvalidName
        );
        let valid = BTreeMap::from([("KERNEL32.dll", BTreeSet::from(["ExitProcess"]))]);
        assert_eq!(
            write_imports(u32::MAX - 7, &valid).unwrap_err(),
            ImportError::AddressOverflow
        );
    }
}
