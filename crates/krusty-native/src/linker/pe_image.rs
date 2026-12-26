//! Writes the executable container around the AMD64 COFF linker's resolved sections.

use super::pe_imports::ImportSection;
use object::pe;
use object::write::pe::{NtHeaders, Writer};

pub(super) const IMAGE_BASE: u64 = 0x140000000;
const PAGE_ALIGNMENT: u32 = 0x1000;
const FILE_ALIGNMENT: u32 = 0x200;

pub(super) struct ImageSections<'a> {
    pub(super) text: &'a [u8],
    pub(super) read_only: &'a [u8],
    pub(super) data: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ImageError {
    AddressOverflow,
    InvalidEntry,
    InvalidImportAddress,
    Header,
}

pub(super) fn write_image(
    sections: ImageSections<'_>,
    imports: &ImportSection<'_>,
    entry: u32,
    mut fixups: Vec<u32>,
) -> Result<Vec<u8>, ImageError> {
    let len =
        |section: &[u8]| u32::try_from(section.len()).map_err(|_| ImageError::AddressOverflow);
    let text_len = len(sections.text)?;
    let ro_len = len(sections.read_only)?;
    let data_len = len(sections.data)?;
    let import_len = len(&imports.bytes)?;
    fixups.sort_unstable();
    fixups.dedup();

    // Account for section padding and an upper bound of one relocation block per fixup.
    let fixup_bytes = u64::try_from(fixups.len()).map_err(|_| ImageError::AddressOverflow)? * 12;
    let size_bound = u64::from(text_len)
        + u64::from(ro_len)
        + u64::from(data_len)
        + u64::from(import_len)
        + fixup_bytes
        + 6 * u64::from(PAGE_ALIGNMENT);
    if size_bound > u64::from(u32::MAX) {
        return Err(ImageError::AddressOverflow);
    }

    let mut image = Vec::new();
    let mut writer = Writer::new(true, PAGE_ALIGNMENT, FILE_ALIGNMENT, &mut image);
    writer.reserve_dos_header_and_stub();
    writer.reserve_nt_headers(16);
    writer.reserve_section_headers(
        1 + u16::from(ro_len != 0)
            + u16::from(data_len != 0)
            + u16::from(import_len != 0)
            + u16::from(!fixups.is_empty()),
    );
    let text = writer.reserve_text_section(text_len);
    if entry < text.virtual_address || entry >= text.virtual_address + text_len {
        return Err(ImageError::InvalidEntry);
    }
    let read_only = (ro_len != 0).then(|| writer.reserve_rdata_section(ro_len));
    let data = (data_len != 0).then(|| writer.reserve_data_section(data_len, data_len));
    let import = if import_len == 0 {
        None
    } else {
        let import = writer.reserve_idata_section(import_len);
        let import_end = import.virtual_address + import_len;
        if imports.iat_rva < import.virtual_address
            || imports.iat_size > import_end.saturating_sub(imports.iat_rva)
        {
            return Err(ImageError::InvalidImportAddress);
        }
        writer.set_data_directory(
            pe::IMAGE_DIRECTORY_ENTRY_IMPORT,
            import.virtual_address,
            imports.descriptor_size,
        );
        writer.set_data_directory(
            pe::IMAGE_DIRECTORY_ENTRY_IAT,
            imports.iat_rva,
            imports.iat_size,
        );
        Some(import)
    };

    let has_fixups = !fixups.is_empty();
    for rva in fixups {
        writer.add_reloc(rva, pe::IMAGE_REL_BASED_DIR64);
    }
    if has_fixups {
        writer.reserve_reloc_section();
    }

    writer
        .write_dos_header_and_stub()
        .map_err(|_| ImageError::Header)?;
    let mut characteristics = pe::IMAGE_FILE_EXECUTABLE_IMAGE | pe::IMAGE_FILE_LARGE_ADDRESS_AWARE;
    let mut dll_characteristics = pe::IMAGE_DLLCHARACTERISTICS_NX_COMPAT;
    if has_fixups {
        dll_characteristics |= pe::IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE
            | pe::IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA;
    } else {
        characteristics |= pe::IMAGE_FILE_RELOCS_STRIPPED;
    }
    writer.write_nt_headers(NtHeaders {
        machine: pe::IMAGE_FILE_MACHINE_AMD64,
        characteristics,
        address_of_entry_point: entry,
        image_base: IMAGE_BASE,
        major_operating_system_version: 6,
        major_subsystem_version: 6,
        subsystem: pe::IMAGE_SUBSYSTEM_WINDOWS_CUI,
        dll_characteristics,
        size_of_stack_reserve: 0x800000,
        size_of_stack_commit: 0x1000,
        size_of_heap_reserve: 0x100000,
        size_of_heap_commit: 0x1000,
        time_date_stamp: 0,
        major_linker_version: 0,
        minor_linker_version: 0,
        minor_operating_system_version: 0,
        major_image_version: 0,
        minor_image_version: 0,
        minor_subsystem_version: 0,
    });
    writer.write_section_headers();
    writer.write_section(text.file_offset, sections.text);
    if let Some(range) = read_only {
        writer.write_section(range.file_offset, sections.read_only);
    }
    if let Some(range) = data {
        writer.write_section(range.file_offset, sections.data);
    }
    if let Some(range) = import {
        writer.write_section(range.file_offset, &imports.bytes);
    }
    writer.write_reloc_section();
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::read::pe::{ImageNtHeaders, ImageOptionalHeader, PeFile64};

    #[test]
    fn writes_a_relocatable_console_image() {
        let sections = ImageSections {
            text: &[0xc3],
            read_only: &[7; 8],
            data: &[9; 8],
        };
        let imports = super::super::pe_imports::write_imports(0x4000, &Default::default()).unwrap();
        let image = write_image(sections, &imports, 0x1000, vec![0x3000]).unwrap();
        let image = PeFile64::parse(image.as_slice()).unwrap();
        let optional = image.nt_headers().optional_header();
        assert_eq!(optional.address_of_entry_point(), 0x1000);
        assert_eq!(optional.image_base(), IMAGE_BASE);
        let directories = image.data_directories();
        assert!(directories.get(pe::IMAGE_DIRECTORY_ENTRY_IMPORT).is_none());
        let relocations = directories
            .get(pe::IMAGE_DIRECTORY_ENTRY_BASERELOC)
            .unwrap();
        assert_eq!(
            relocations.virtual_address.get(object::LittleEndian),
            0x4000
        );
        assert_eq!(relocations.size.get(object::LittleEndian), 12);
    }
}
