//! Reads regular AMD64 COFF objects while lending initialized section data to the linker.

use std::collections::BTreeMap;

use object::pe;
use object::read::coff::{CoffFile, Symbol};
use object::{
    Architecture, ComdatKind, LittleEndian as LE, Object, ObjectComdat, ObjectSection,
    ObjectSymbol, SectionIndex, SymbolIndex,
};

pub(super) struct CoffInput<'data> {
    pub(super) sections: BTreeMap<usize, CoffSection<'data>>,
    pub(super) symbols: BTreeMap<usize, CoffSymbol<'data>>,
    pub(super) associations: BTreeMap<usize, Vec<usize>>,
}

pub(super) struct CoffSection<'data> {
    pub(super) name: &'data str,
    pub(super) data: &'data [u8],
    pub(super) size: u32,
    pub(super) alignment: u32,
    pub(super) flags: pe::SectionFlags,
    pub(super) relocations: Vec<CoffRelocation>,
}

pub(super) struct CoffRelocation {
    pub(super) offset: u32,
    pub(super) symbol: SymbolIndex,
    pub(super) kind: pe::RelocationType,
}

pub(super) struct CoffSymbol<'data> {
    pub(super) name: &'data str,
    pub(super) external: bool,
    pub(super) select_any: bool,
    pub(super) value: SymbolValue,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SymbolValue {
    Section(SectionIndex, u32),
    Undefined,
    WeakAlias(SymbolIndex),
    Unsupported,
}

#[derive(Debug)]
pub(super) enum CoffError {
    Read(object::Error),
    ForeignObject,
    InvalidSection,
}

impl std::fmt::Display for CoffError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(error) => error.fmt(out),
            Self::ForeignObject => out.write_str("expected an AMD64 COFF object"),
            Self::InvalidSection => {
                out.write_str("section data length disagrees with its COFF header")
            }
        }
    }
}

impl From<object::Error> for CoffError {
    fn from(error: object::Error) -> Self {
        Self::Read(error)
    }
}

fn read_file(bytes: &[u8]) -> Result<CoffFile<'_>, CoffError> {
    let file: CoffFile<'_> = CoffFile::parse(bytes)?;
    if file.architecture() != Architecture::X86_64
        || file.coff_header().size_of_optional_header.get(LE) != 0
    {
        return Err(CoffError::ForeignObject);
    }
    Ok(file)
}

fn weak_alias(file: &CoffFile<'_>, index: SymbolIndex) -> Result<Option<SymbolIndex>, CoffError> {
    let weak = file.coff_symbol_table().aux_weak_external(index)?;
    Ok(
        (weak.weak_search_type.get(LE) == pe::IMAGE_WEAK_EXTERN_SEARCH_ALIAS)
            .then(|| SymbolIndex(weak.weak_default_sym_index.get(LE) as usize)),
    )
}

pub(super) fn visit_runtime_symbols(
    bytes: &[u8],
    mut visit: impl FnMut(&str),
) -> Result<(), CoffError> {
    let file = read_file(bytes)?;
    for symbol in file.symbols() {
        let raw = symbol.coff_symbol();
        let exported =
            raw.storage_class() == pe::IMAGE_SYM_CLASS_EXTERNAL && raw.section().is_some();
        let alias = raw.has_aux_weak_external() && weak_alias(&file, symbol.index())?.is_some();
        if exported || alias {
            visit(symbol.name()?);
        }
    }
    Ok(())
}

/// Every global symbol the object defines weakly: the defaults a program overrides by defining the
/// symbol itself. COFF spells a weak definition as a weak external aliasing its default body.
pub(super) fn visit_runtime_weak_symbols(
    bytes: &[u8],
    mut visit: impl FnMut(&str),
) -> Result<(), CoffError> {
    let file = read_file(bytes)?;
    for symbol in file.symbols() {
        let raw = symbol.coff_symbol();
        if raw.has_aux_weak_external() && weak_alias(&file, symbol.index())?.is_some() {
            visit(symbol.name()?);
        }
    }
    Ok(())
}

impl<'data> CoffInput<'data> {
    pub(super) fn parse(bytes: &'data [u8]) -> Result<Self, CoffError> {
        let file = read_file(bytes)?;
        let mut sections = BTreeMap::new();
        for section in file.sections() {
            let header = section.coff_section();
            let data = section.data()?;
            let size = header.size_of_raw_data.get(LE);
            let flags = header.characteristics.get(LE);
            if data.len() != size as usize && !flags.contains(pe::IMAGE_SCN_CNT_UNINITIALIZED_DATA)
            {
                return Err(CoffError::InvalidSection);
            }
            let relocations = section
                .coff_relocations()?
                .iter()
                .map(|relocation| CoffRelocation {
                    offset: relocation.virtual_address.get(LE),
                    symbol: SymbolIndex(relocation.symbol_table_index.get(LE) as usize),
                    kind: relocation.typ.get(LE),
                })
                .collect();
            sections.insert(
                section.index().0,
                CoffSection {
                    name: section.name()?,
                    data,
                    size,
                    alignment: section.align() as u32,
                    flags,
                    relocations,
                },
            );
        }
        let select_any: std::collections::BTreeSet<_> = file
            .comdats()
            .filter(|comdat| comdat.kind() == ComdatKind::Any)
            .map(|comdat| comdat.symbol().0)
            .collect();
        let mut symbols = BTreeMap::new();
        let mut associations = BTreeMap::<_, Vec<_>>::new();
        for symbol in file.symbols() {
            let raw = symbol.coff_symbol();
            let external = raw.storage_class() == pe::IMAGE_SYM_CLASS_EXTERNAL;
            let name = symbol.name()?;
            let value = if let Some(section) = raw.section() {
                if raw.has_aux_section() {
                    let aux = file.coff_symbol_table().aux_section(symbol.index())?;
                    if aux.selection == pe::IMAGE_COMDAT_SELECT_ASSOCIATIVE {
                        associations
                            .entry(usize::from(aux.number.get(LE)))
                            .or_default()
                            .push(section.0);
                    }
                }
                SymbolValue::Section(section, raw.value())
            } else if raw.has_aux_weak_external() {
                weak_alias(&file, symbol.index())?
                    .map(SymbolValue::WeakAlias)
                    .unwrap_or(SymbolValue::Unsupported)
            } else if external
                && raw.section_number() == pe::IMAGE_SYM_UNDEFINED
                && raw.value() == 0
            {
                SymbolValue::Undefined
            } else {
                SymbolValue::Unsupported
            };
            symbols.insert(
                symbol.index().0,
                CoffSymbol {
                    name,
                    external,
                    select_any: select_any.contains(&symbol.index().0),
                    value,
                },
            );
        }
        Ok(Self {
            sections,
            symbols,
            associations,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::write;
    use object::{BinaryFormat, Endianness, SectionKind, SymbolFlags, SymbolKind, SymbolScope};

    #[test]
    fn reads_symbol_section_and_implicit_relocation() {
        let mut object =
            write::Object::new(BinaryFormat::Coff, Architecture::X86_64, Endianness::Little);
        let text = object.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
        object.append_section_data(text, &[0; 8], 16);
        let entry = object.add_symbol(write::Symbol {
            name: b"entry".to_vec(),
            value: 4,
            size: 4,
            kind: SymbolKind::Text,
            scope: SymbolScope::Linkage,
            weak: false,
            section: write::SymbolSection::Section(text),
            flags: SymbolFlags::None,
        });
        object
            .add_relocation(
                text,
                write::Relocation {
                    offset: 0,
                    symbol: entry,
                    addend: 0,
                    flags: object::RelocationFlags::Coff {
                        typ: pe::IMAGE_REL_AMD64_REL32,
                    },
                },
            )
            .unwrap();
        let bytes = object.write().unwrap();
        let input = CoffInput::parse(&bytes).unwrap();
        let section = &input.sections[&1];
        assert_eq!(
            (section.size, section.alignment, section.data),
            (8, 16, &[4, 0, 0, 0, 0, 0, 0, 0][..])
        );
        let relocation = &section.relocations[0];
        let symbol = &input.symbols[&relocation.symbol.0];
        assert_eq!(relocation.kind, pe::IMAGE_REL_AMD64_REL32);
        assert_eq!(relocation.offset, 0);
        assert!(symbol.external);
        assert_eq!(symbol.name, "entry");
        assert_eq!(symbol.value, SymbolValue::Section(SectionIndex(1), 4));
    }
}
