//! Writes an arm64 Mach-O executable around resolved runtime and program sections.

use super::macho_fixups::Fixups;
use super::macho_signature::Signature;

pub(super) const IMAGE_BASE: u64 = 0x100000000;
pub(super) const DATA_SEGMENT: u8 = 2;
pub(super) const TEXT_OFFSET: usize = 0x1000;
const PAGE: usize = 0x4000;

#[derive(Clone, Copy)]
pub(super) struct Sections<'a> {
    pub(super) text: &'a [u8],
    pub(super) read_only: &'a [u8],
    pub(super) data: &'a [u8],
}

pub(super) struct Layout {
    pub(super) read_only_offset: usize,
    pub(super) data_offset: usize,
    linkedit_offset: usize,
}

impl Layout {
    pub(super) fn new(text: usize, read_only: usize, data: usize) -> Option<Self> {
        let read_only_offset = align(TEXT_OFFSET.checked_add(text)?, 16)?;
        let data_offset = align(read_only_offset.checked_add(read_only)?, PAGE)?;
        let linkedit_offset = align(data_offset.checked_add(data.max(1))?, PAGE)?;
        u32::try_from(linkedit_offset).ok()?;
        Some(Self {
            read_only_offset,
            data_offset,
            linkedit_offset,
        })
    }
}

fn align(value: usize, alignment: usize) -> Option<usize> {
    Some(value.checked_add(alignment - 1)? & !(alignment - 1))
}

pub(super) fn write_image(
    sections: Sections<'_>,
    fixups: &Fixups,
    entry_in_text: usize,
    identifier: &str,
) -> Option<Vec<u8>> {
    if entry_in_text >= sections.text.len() || entry_in_text & 3 != 0 {
        return None;
    }
    let layout = Layout::new(
        sections.text.len(),
        sections.read_only.len(),
        sections.data.len(),
    )?;
    let entry = TEXT_OFFSET + entry_in_text;
    let rebase = layout.linkedit_offset;
    let bind = rebase.checked_add(fixups.rebase.len())?;
    let symbol_offset = align(bind.checked_add(fixups.bind.len())?, 8)?;
    let strings = b"\0_kt_process_start\0";
    let strings_offset = symbol_offset.checked_add(16)?;
    let code_limit = align(strings_offset.checked_add(strings.len())?, 16)?;
    let signature = Signature::new(code_limit, identifier, layout.data_offset as u64)?;
    let limit = code_limit.checked_add(signature.size() as usize)?;
    u32::try_from(limit).ok()?;
    let linkedit_size = limit - layout.linkedit_offset;

    let mut image = vec![0; 32];
    let mut count = 0_u32;
    let mut command = |bytes: Vec<u8>| {
        count += 1;
        image.extend_from_slice(&bytes);
    };
    command(
        Segment {
            name: "__PAGEZERO",
            address: 0,
            size: IMAGE_BASE,
            offset: 0,
            file_size: 0,
            protection: 0,
        }
        .encode(&[]),
    );
    let text_sections = [
        Section {
            name: "__text",
            offset: TEXT_OFFSET,
            size: sections.text.len(),
            alignment: 2,
            flags: 0x80000400,
        },
        Section {
            name: "__const",
            offset: layout.read_only_offset,
            size: sections.read_only.len(),
            alignment: 4,
            flags: 0,
        },
    ];
    command(
        Segment {
            name: "__TEXT",
            address: IMAGE_BASE,
            size: layout.data_offset as u64,
            offset: 0,
            file_size: layout.data_offset,
            protection: 5,
        }
        .encode(&text_sections[..1 + usize::from(!sections.read_only.is_empty())]),
    );
    let data_size = layout.linkedit_offset - layout.data_offset;
    command(
        Segment {
            name: "__DATA",
            address: IMAGE_BASE + layout.data_offset as u64,
            size: data_size as u64,
            offset: layout.data_offset,
            file_size: data_size,
            protection: 3,
        }
        .encode(&[Section {
            name: "__data",
            offset: layout.data_offset,
            size: sections.data.len(),
            alignment: 4,
            flags: 0,
        }]),
    );
    command(
        Segment {
            name: "__LINKEDIT",
            address: IMAGE_BASE + layout.linkedit_offset as u64,
            size: align(linkedit_size, PAGE)? as u64,
            offset: layout.linkedit_offset,
            file_size: linkedit_size,
            protection: 1,
        }
        .encode(&[]),
    );

    command(words(&[
        0x80000022,
        48,
        if fixups.rebase.is_empty() {
            0
        } else {
            rebase as u32
        },
        fixups.rebase.len() as u32,
        if fixups.bind.is_empty() {
            0
        } else {
            bind as u32
        },
        fixups.bind.len() as u32,
        0,
        0,
        0,
        0,
        0,
        0,
    ]));
    command(words(&[
        2,
        24,
        symbol_offset as u32,
        1,
        strings_offset as u32,
        strings.len() as u32,
    ]));
    command(words(&[
        0xb, 80, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ]));
    command(path_command(0xe, &[], b"/usr/lib/dyld"));
    command(words(&[0x32, 24, 1, 0x000b0000, 0x000b0000, 0]));
    let mut entry_command = words(&[0x80000028, 24]);
    entry_command.extend_from_slice(&(entry as u64).to_le_bytes());
    entry_command.extend_from_slice(&0_u64.to_le_bytes());
    command(entry_command);
    command(path_command(0xc, &[0, 0, 0], b"/usr/lib/libSystem.B.dylib"));
    command(words(&[0x1d, 16, code_limit as u32, signature.size()]));

    let commands_size = image.len() - 32;
    if image.len() > TEXT_OFFSET {
        return None;
    }
    image[..32].copy_from_slice(&words(&[
        0xfeedfacf,
        0x0100000c,
        0,
        2,
        count,
        commands_size as u32,
        0x200085,
        0,
    ]));
    image.resize(TEXT_OFFSET, 0);
    image.extend_from_slice(sections.text);
    image.resize(layout.read_only_offset, 0);
    image.extend_from_slice(sections.read_only);
    image.resize(layout.data_offset, 0);
    image.extend_from_slice(sections.data);
    image.resize(layout.linkedit_offset, 0);
    image.extend_from_slice(&fixups.rebase);
    image.extend_from_slice(&fixups.bind);
    image.resize(symbol_offset, 0);
    image.extend_from_slice(&1_u32.to_le_bytes());
    image.extend_from_slice(&[0x0f, 1, 0, 0]);
    image.extend_from_slice(&(IMAGE_BASE + entry as u64).to_le_bytes());
    image.extend_from_slice(strings);
    image.resize(code_limit, 0);
    signature.append(&mut image)?;
    Some(image)
}

struct Segment {
    name: &'static str,
    address: u64,
    size: u64,
    offset: usize,
    file_size: usize,
    protection: u32,
}

struct Section {
    name: &'static str,
    offset: usize,
    size: usize,
    alignment: u32,
    flags: u32,
}

impl Segment {
    fn encode(&self, sections: &[Section]) -> Vec<u8> {
        let mut bytes = words(&[0x19, 72 + 80 * sections.len() as u32]);
        name(&mut bytes, self.name);
        for value in [
            self.address,
            self.size,
            self.offset as u64,
            self.file_size as u64,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend(words(&[
            self.protection,
            self.protection,
            sections.len() as u32,
            0,
        ]));
        for section in sections {
            name(&mut bytes, section.name);
            name(&mut bytes, self.name);
            bytes.extend_from_slice(&(IMAGE_BASE + section.offset as u64).to_le_bytes());
            bytes.extend_from_slice(&(section.size as u64).to_le_bytes());
            bytes.extend(words(&[
                section.offset as u32,
                section.alignment,
                0,
                0,
                section.flags,
                0,
                0,
                0,
            ]));
        }
        bytes
    }
}

fn name(bytes: &mut Vec<u8>, name: &str) {
    let end = bytes.len() + 16;
    bytes.extend_from_slice(name.as_bytes());
    bytes.resize(end, 0);
}

fn words(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn path_command(kind: u32, extra: &[u32], path: &[u8]) -> Vec<u8> {
    let path_offset = 12 + extra.len() * 4;
    let size = (path_offset + path.len() + 1).next_multiple_of(8);
    let mut bytes = words(&[kind, size as u32, path_offset as u32]);
    bytes.extend(words(extra));
    bytes.extend_from_slice(path);
    bytes.resize(size, 0);
    bytes
}

#[cfg(test)]
mod tests {
    use object::read::macho::MachOFile64;
    use object::{Object, ObjectSection};

    use super::*;

    #[test]
    fn writes_a_signed_executable_with_separate_writable_data() {
        let sections = Sections {
            text: &[0xc0, 0x03, 0x5f, 0xd6],
            read_only: b"constants",
            data: &[0; 8],
        };
        let fixups = super::super::macho_fixups::build_fixups([], [(2, 0, "_write")]).unwrap();
        let image = write_image(sections, &fixups, 0, "test-program").unwrap();
        let mach: MachOFile64<'_> = MachOFile64::parse(image.as_slice()).unwrap();
        assert_eq!(mach.entry(), TEXT_OFFSET as u64);
        assert_eq!(
            mach.section_by_name("__const").unwrap().data().unwrap(),
            b"constants"
        );
        assert_eq!(
            mach.section_by_name("__data").unwrap().address(),
            IMAGE_BASE + 0x4000
        );
        assert_eq!(mach.kind(), object::ObjectKind::Executable);
    }
}
