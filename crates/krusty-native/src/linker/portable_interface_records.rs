//! Normalize COFF and Mach-O sections into the shared interface record inventory.

use krusty::fx_hash::HashMap;
use object::{macho, pe, RelocationTarget, SymbolSection};

use super::coff_input::{CoffInput, SymbolValue};
use super::interface_records::{self, RecordSection, Records, Target};
use super::macho_input::MachInput;
use super::ProgramLinkError;
use crate::interface_calls::{is_implementations_section, macho_sections};

pub(super) fn read_coff(inputs: &[CoffInput<'_>]) -> Result<Records, ProgramLinkError> {
    interface_records::read_sections(inputs.iter().enumerate().flat_map(|(file, input)| {
        input.sections.values().filter_map(move |section| {
            if !is_implementations_section(section.name) {
                return None;
            }
            Some((|| {
                let mut fields = HashMap::default();
                for relocation in &section.relocations {
                    let offset = relocation.offset;
                    let index = relocation.symbol;
                    let symbol = input
                        .symbols
                        .get(&index.0)
                        .ok_or_else(|| invalid(file, offset))?;
                    if relocation.kind != pe::IMAGE_REL_AMD64_ADDR64 {
                        return Err(invalid(file, offset));
                    }
                    let target = match symbol.value {
                        SymbolValue::Section(..) if !symbol.external => Target::Local(file, index),
                        SymbolValue::Section(..)
                        | SymbolValue::Undefined
                        | SymbolValue::WeakAlias(_) => Target::Global(symbol.name.to_string()),
                        SymbolValue::Unsupported => return Err(invalid(file, offset)),
                    };
                    add_record_field(file, section.data, &mut fields, offset, target)?;
                }
                Ok(RecordSection {
                    input: file,
                    name: section.name.into(),
                    data: section.data,
                    fields,
                })
            })())
        })
    }))
}

pub(super) fn read_macho(inputs: &[MachInput<'_>]) -> Result<Records, ProgramLinkError> {
    let sections = inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            let marker = macho_sections::MODULE_SECTION
                .split_once(',')
                .expect("Mach-O custom section includes its segment")
                .1;
            let mut namespaces = input
                .sections
                .values()
                .filter(|section| section.name == marker);
            let namespace = namespaces
                .next()
                .map(|section| {
                    std::str::from_utf8(section.data)
                        .ok()
                        .filter(|namespace| {
                            !namespace.is_empty() && !namespace.as_bytes().contains(&0)
                        })
                        .ok_or_else(|| invalid(index, 0))
                })
                .transpose()?;
            if namespaces.next().is_some() {
                return Err(invalid(index, 0));
            }

            Ok(input.sections.values().filter_map(move |section| {
                let name = match macho_sections::logical_section(section.name, namespace) {
                    Some(name) => name,
                    None if macho_sections::logical_section(section.name, Some("_")).is_some() => {
                        return Some(Err(invalid(index, 0)));
                    }
                    None => return None,
                };
                Some((|| {
                    let mut fields = HashMap::default();
                    for relocation in &section.relocations {
                        let offset = relocation.offset;
                        let RelocationTarget::Symbol(symbol_index) = relocation.target else {
                            return Err(invalid(index, offset));
                        };
                        let symbol = input
                            .symbols
                            .get(&symbol_index.0)
                            .ok_or_else(|| invalid(index, offset))?;
                        if relocation.kind != macho::ARM64_RELOC_UNSIGNED || relocation.addend != 0
                        {
                            return Err(invalid(index, offset));
                        }
                        let target = match symbol.section {
                            SymbolSection::Section(..) if !symbol.global => {
                                Target::Local(index, symbol_index)
                            }
                            SymbolSection::Section(..) | SymbolSection::Undefined => {
                                Target::Global(
                                    symbol
                                        .name
                                        .strip_prefix('_')
                                        .ok_or_else(|| invalid(index, offset))?
                                        .to_string(),
                                )
                            }
                            _ => return Err(invalid(index, offset)),
                        };
                        add_record_field(index, section.data, &mut fields, offset, target)?;
                    }
                    Ok(RecordSection {
                        input: index,
                        name: name.into(),
                        data: section.data,
                        fields,
                    })
                })())
            }))
        })
        .collect::<Result<Vec<_>, _>>()?;
    interface_records::read_sections(sections.into_iter().flatten())
}

fn add_record_field(
    input: usize,
    contents: &[u8],
    fields: &mut HashMap<u64, Target>,
    offset: u32,
    target: Target,
) -> Result<(), ProgramLinkError> {
    if !offset.is_multiple_of(8)
        || !contents
            .get(offset as usize..)
            .is_some_and(|field| field.starts_with(&[0; 8]))
        || fields.insert(u64::from(offset), target).is_some()
    {
        return Err(invalid(input, offset));
    }
    Ok(())
}

fn invalid(input: usize, offset: u32) -> ProgramLinkError {
    ProgramLinkError::Parse(format!(
        "input {input}: invalid native interface record at byte {offset}"
    ))
}

#[cfg(test)]
mod tests {
    use object::write;
    use object::{
        Architecture, BinaryFormat, Endianness, RelocationFlags, SectionKind, SymbolFlags,
        SymbolKind, SymbolScope,
    };

    use super::*;
    use crate::interface_calls::{implementations_section, stub_symbol};

    #[test]
    fn both_object_formats_read_one_shared_stub_record() {
        for format in [BinaryFormat::Coff, BinaryFormat::MachO] {
            let arch = if format == BinaryFormat::Coff {
                Architecture::X86_64
            } else {
                Architecture::Aarch64
            };
            let mut object = write::Object::new(format, arch, Endianness::Little);
            let section = if format == BinaryFormat::Coff {
                object.add_section(
                    Vec::new(),
                    implementations_section("test").into_bytes(),
                    SectionKind::ReadOnlyData,
                )
            } else {
                let namespace = object.add_section(
                    b"__DATA".to_vec(),
                    b"__kt_modid".to_vec(),
                    SectionKind::ReadOnlyData,
                );
                object.append_section_data(namespace, b"test", 1);
                object.add_section(
                    b"__DATA".to_vec(),
                    b"__kt_ifimpl".to_vec(),
                    SectionKind::ReadOnlyData,
                )
            };
            let mut record = [0; 24];
            record[0] = 3;
            object.append_section_data(section, &record, 8);
            for (offset, name) in [(8, "type_descriptor"), (16, "type_method")] {
                let target = object.add_symbol(write::Symbol {
                    name: name.as_bytes().to_vec(),
                    value: 0,
                    size: 0,
                    kind: if offset == 8 {
                        SymbolKind::Data
                    } else {
                        SymbolKind::Text
                    },
                    scope: SymbolScope::Linkage,
                    weak: false,
                    section: write::SymbolSection::Undefined,
                    flags: SymbolFlags::None,
                });
                let flags = if format == BinaryFormat::Coff {
                    RelocationFlags::Coff {
                        typ: pe::IMAGE_REL_AMD64_ADDR64,
                    }
                } else {
                    RelocationFlags::MachO {
                        r_type: macho::ARM64_RELOC_UNSIGNED,
                        r_pcrel: false,
                        r_length: 3,
                    }
                };
                object
                    .add_relocation(
                        section,
                        write::Relocation {
                            symbol: target,
                            offset,
                            addend: 0,
                            flags,
                        },
                    )
                    .unwrap();
            }
            let bytes = object.write().unwrap();
            let records = if format == BinaryFormat::Coff {
                read_coff(&[CoffInput::parse(&bytes).unwrap()]).unwrap()
            } else {
                read_macho(&[MachInput::parse(&bytes).unwrap()]).unwrap()
            };
            assert_eq!(records.implementations.len(), 1);
            assert_eq!(
                records.implementations[&stub_symbol("test", 3)],
                [(
                    Target::Global("type_descriptor".into()),
                    Target::Global("type_method".into())
                )],
            );
        }
    }
}
