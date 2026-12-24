//! Reads Mach-O relocation records without losing the association of explicit addends.

use object::macho::{self, RelocationInfo, RelocationType};
use object::read::macho::{MachHeader, MachOFile64};
use object::{
    Architecture, Object, ObjectKind, ObjectSection, RelocationTarget, SectionIndex, SymbolIndex,
};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum MachError {
    Read(object::Error),
    ForeignObject,
    InvalidPair,
    InvalidField,
    UnsupportedRelocation(RelocationType),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct MachRelocation {
    pub(super) offset: u32,
    pub(super) target: RelocationTarget,
    pub(super) addend: i32,
    pub(super) kind: RelocationType,
    pub(super) width: u8,
    pub(super) pc_relative: bool,
}

pub(super) struct MachInput<'data> {
    pub(super) sections: std::collections::BTreeMap<usize, MachSection<'data>>,
    pub(super) symbols: std::collections::BTreeMap<usize, MachSymbol<'data>>,
}

pub(super) struct MachSection<'data> {
    pub(super) name: &'data str,
    pub(super) kind: object::SectionKind,
    pub(super) original_address: u64,
    pub(super) size: u64,
    pub(super) alignment: u64,
    pub(super) data: &'data [u8],
    pub(super) relocations: Vec<MachRelocation>,
}

pub(super) struct MachSymbol<'data> {
    pub(super) name: &'data str,
    pub(super) section: object::SymbolSection,
    pub(super) value: u64,
    pub(super) global: bool,
    pub(super) weak: bool,
}

fn read_file(bytes: &[u8]) -> Result<MachOFile64<'_>, MachError> {
    let file: MachOFile64<'_> = MachOFile64::parse(bytes).map_err(MachError::Read)?;
    if file.architecture() != Architecture::Aarch64
        || file.macho_header().cpusubtype(file.endian()).id() != macho::CPU_SUBTYPE_ARM64_ALL
        || !file.is_little_endian()
        || file.kind() != ObjectKind::Relocatable
    {
        return Err(MachError::ForeignObject);
    }
    Ok(file)
}

pub(super) fn visit_runtime_symbols(
    bytes: &[u8],
    mut visit: impl FnMut(&str),
) -> Result<(), MachError> {
    use object::{ObjectSymbol, SymbolSection};

    let file = read_file(bytes)?;
    for symbol in file.symbols() {
        if symbol.is_global() && matches!(symbol.section(), SymbolSection::Section(_)) {
            if let Some(name) = symbol.name().map_err(MachError::Read)?.strip_prefix('_') {
                visit(name);
            }
        }
    }
    Ok(())
}

/// Every global symbol the object defines weakly: the defaults a program overrides by defining the
/// symbol itself.
pub(super) fn visit_runtime_weak_symbols(
    bytes: &[u8],
    mut visit: impl FnMut(&str),
) -> Result<(), MachError> {
    use object::{ObjectSymbol, SymbolSection};

    let file = read_file(bytes)?;
    for symbol in file.symbols() {
        if symbol.is_global()
            && symbol.is_weak()
            && matches!(symbol.section(), SymbolSection::Section(_))
        {
            if let Some(name) = symbol.name().map_err(MachError::Read)?.strip_prefix('_') {
                visit(name);
            }
        }
    }
    Ok(())
}

impl<'data> MachInput<'data> {
    pub(super) fn parse(bytes: &'data [u8]) -> Result<Self, MachError> {
        use object::ObjectSymbol;

        let file = read_file(bytes)?;
        let sections: std::collections::BTreeMap<_, _> = file
            .sections()
            .map(|section| {
                let raw = section.macho_relocations().map_err(MachError::Read)?;
                let mut relocations =
                    read_arm64_relocations(raw.iter().map(|record| record.info(file.endian())))?;
                relocations.sort_unstable_by_key(|record| record.offset);
                let mut end = 0;
                for record in &relocations {
                    let offset = u64::from(record.offset);
                    if offset < end || (record.width == 4 && (section.address() | offset) & 3 != 0)
                    {
                        return Err(MachError::InvalidField);
                    }
                    end = offset + u64::from(record.width);
                    if end > section.size() {
                        return Err(MachError::InvalidField);
                    }
                }
                Ok((
                    section.index().0,
                    MachSection {
                        name: section.name().map_err(MachError::Read)?,
                        kind: section.kind(),
                        original_address: section.address(),
                        size: section.size(),
                        alignment: section.align(),
                        data: section.data().map_err(MachError::Read)?,
                        relocations,
                    },
                ))
            })
            .collect::<Result<_, _>>()?;
        let symbols = file
            .symbols()
            .map(|symbol| {
                let section = symbol.section();
                let value = if let object::SymbolSection::Section(index) = section {
                    let owner = sections.get(&index.0).ok_or(MachError::InvalidField)?;
                    symbol
                        .address()
                        .checked_sub(owner.original_address)
                        .filter(|offset| *offset <= owner.size)
                        .ok_or(MachError::InvalidField)?
                } else {
                    symbol.address()
                };
                Ok((
                    symbol.index().0,
                    MachSymbol {
                        name: symbol.name().map_err(MachError::Read)?,
                        section,
                        value,
                        global: symbol.is_global(),
                        weak: symbol.is_weak(),
                    },
                ))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { sections, symbols })
    }
}

fn read_arm64_relocations(
    records: impl IntoIterator<Item = RelocationInfo>,
) -> Result<Vec<MachRelocation>, MachError> {
    let mut records = records.into_iter();
    let mut relocations = Vec::new();
    while let Some(mut raw) = records.next() {
        let mut addend = 0;
        if raw.r_type == macho::ARM64_RELOC_ADDEND {
            let next = records.next().ok_or(MachError::InvalidPair)?;
            if raw.r_address != next.r_address
                || raw.r_extern
                || raw.r_pcrel
                || raw.r_length != 2
                || !matches!(
                    next.r_type,
                    macho::ARM64_RELOC_PAGE21
                        | macho::ARM64_RELOC_PAGEOFF12
                        | macho::ARM64_RELOC_BRANCH26
                )
            {
                return Err(MachError::InvalidPair);
            }
            addend = ((raw.r_symbolnum as i32) << 8) >> 8;
            raw = next;
        }
        let (log_width, pc_relative) = match raw.r_type {
            macho::ARM64_RELOC_UNSIGNED => (3, false),
            macho::ARM64_RELOC_BRANCH26
            | macho::ARM64_RELOC_PAGE21
            | macho::ARM64_RELOC_GOT_LOAD_PAGE21 => (2, true),
            macho::ARM64_RELOC_PAGEOFF12 | macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12 => (2, false),
            other => return Err(MachError::UnsupportedRelocation(other)),
        };
        if raw.r_length != log_width
            || raw.r_pcrel != pc_relative
            || (log_width == 2 && !raw.r_extern)
        {
            return Err(MachError::InvalidField);
        }
        let target = if raw.r_extern {
            RelocationTarget::Symbol(SymbolIndex(raw.r_symbolnum as usize))
        } else if raw.r_symbolnum == macho::R_ABS {
            RelocationTarget::Absolute
        } else {
            RelocationTarget::Section(SectionIndex(raw.r_symbolnum as usize))
        };
        relocations.push(MachRelocation {
            offset: raw.r_address,
            target,
            addend,
            kind: raw.r_type,
            width: 1 << log_width,
            pc_relative,
        });
    }
    Ok(relocations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::macho::RelocationInfo;

    #[test]
    fn reads_symbol_offsets_relative_to_the_defining_section() {
        use object::write;
        use object::{BinaryFormat, Endianness, SectionKind, SymbolFlags, SymbolKind, SymbolScope};

        let mut object = write::Object::new(
            BinaryFormat::MachO,
            Architecture::Aarch64,
            Endianness::Little,
        );
        let text = object.add_section(b"__TEXT".to_vec(), b"__text".to_vec(), SectionKind::Text);
        object.append_section_data(text, &[0; 16], 4);
        let data = object.add_section(b"__DATA".to_vec(), b"__data".to_vec(), SectionKind::Data);
        object.append_section_data(data, &[0; 16], 8);
        object.add_symbol(write::Symbol {
            name: b"array".to_vec(),
            value: 8,
            size: 8,
            kind: SymbolKind::Data,
            scope: SymbolScope::Dynamic,
            weak: false,
            section: write::SymbolSection::Section(data),
            flags: SymbolFlags::None,
        });
        let bytes = object.write().unwrap();
        let input = MachInput::parse(&bytes).unwrap();
        let symbol = input
            .symbols
            .values()
            .find(|symbol| symbol.name == "_array")
            .unwrap();
        let object::SymbolSection::Section(index) = symbol.section else {
            panic!("expected section symbol");
        };
        let section = &input.sections[&index.0];
        assert_eq!(section.name, "__data");
        assert_eq!(section.kind, SectionKind::Data);
        assert!(section.original_address > 0);
        assert_eq!(section.alignment, 8);
        assert_eq!(symbol.value, 8);
        assert!(symbol.global && !symbol.weak);
    }

    #[test]
    fn associates_signed_addend_with_the_matching_page_relocation() {
        let addend = RelocationInfo {
            r_address: 8,
            r_symbolnum: 0xfffff8,
            r_pcrel: false,
            r_length: 2,
            r_extern: false,
            r_type: macho::ARM64_RELOC_ADDEND,
        };
        let page = RelocationInfo {
            r_address: 8,
            r_symbolnum: 1,
            r_pcrel: true,
            r_length: 2,
            r_extern: true,
            r_type: macho::ARM64_RELOC_PAGE21,
        };
        let relocations = read_arm64_relocations([addend, page]).unwrap();
        assert_eq!(
            relocations,
            [MachRelocation {
                offset: 8,
                target: RelocationTarget::Symbol(SymbolIndex(1)),
                addend: -8,
                kind: macho::ARM64_RELOC_PAGE21,
                width: 4,
                pc_relative: true
            }],
        );
        assert_eq!(
            read_arm64_relocations([addend]).unwrap_err(),
            MachError::InvalidPair
        );
        let wrong_offset = RelocationInfo {
            r_address: 4,
            ..page
        };
        assert_eq!(
            read_arm64_relocations([addend, wrong_offset]).unwrap_err(),
            MachError::InvalidPair
        );
    }
}
