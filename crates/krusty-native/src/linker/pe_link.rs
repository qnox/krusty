//! Resolves and materializes the reachable sections of a Windows runtime and program.

use std::collections::{BTreeMap, BTreeSet};

use object::pe;

use super::interface_records;
use super::interface_stubs::InterfaceStubs;
use super::{portable_interface_records, ProgramLinkError};
use crate::interface_calls::stub_number;
use crate::{Arch, NativeTarget, Os};

use super::coff_input::{CoffError, CoffInput, CoffSection, SymbolValue};
use super::pe_image::{self, ImageError, ImageSections, IMAGE_BASE};
use super::pe_imports::{write_imports, ImportError};
use super::pe_relocation::{self, RelocationError};

type SectionKey = (usize, usize);
type ImportName<'a> = (&'a str, &'a str);

#[derive(Debug)]
pub(super) enum LinkError<'a> {
    Parse(CoffError),
    Import(ImportError),
    Image(ImageError),
    Relocation(RelocationError),
    DuplicateSymbol(&'a str),
    UndefinedSymbol(&'a str),
    UnsupportedSymbol(&'a str),
    InvalidReference,
    InvalidSection,
    OverlappingRelocation,
    ConflictingWeakAlias(&'a str),
    DiscardedSection,
    AddressOverflow,
    Interface(ProgramLinkError),
}

impl std::fmt::Display for LinkError<'_> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(error) => error.fmt(out),
            Self::Import(error) => write!(out, "invalid PE import table ({error:?})"),
            Self::Image(error) => write!(out, "invalid PE image ({error:?})"),
            Self::Relocation(error) => write!(out, "invalid COFF relocation ({error:?})"),
            Self::DuplicateSymbol(name) => write!(out, "duplicate COFF symbol `{name}`"),
            Self::UndefinedSymbol(name) => write!(out, "undefined COFF symbol `{name}`"),
            Self::UnsupportedSymbol(name) => write!(out, "unsupported COFF symbol `{name}`"),
            Self::ConflictingWeakAlias(name) => {
                write!(out, "conflicting COFF weak aliases for `{name}`")
            }
            Self::InvalidReference => out.write_str("invalid COFF section or symbol reference"),
            Self::InvalidSection => out.write_str("unsupported COFF section"),
            Self::OverlappingRelocation => out.write_str("overlapping COFF relocation fields"),
            Self::DiscardedSection => out.write_str("reference to a discarded COMDAT section"),
            Self::Interface(error) => error.fmt(out),
            Self::AddressOverflow => {
                out.write_str("PE section does not fit the image address space")
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Section(SectionKey, u32),
    Import(ImportName<'a>),
    Interface(&'a str),
}

struct Symbols<'input, 'data> {
    inputs: &'input [CoffInput<'data>],
    definitions: BTreeMap<&'data str, Target<'data>>,
    aliases: BTreeMap<&'data str, Vec<(usize, usize)>>,
    discarded: BTreeSet<SectionKey>,
}

impl<'input, 'data> Symbols<'input, 'data> {
    fn build(inputs: &'input [CoffInput<'data>]) -> Result<Self, LinkError<'data>> {
        let mut leaders = BTreeMap::new();
        let mut discarded = BTreeSet::new();
        for (index, input) in inputs.iter().enumerate() {
            for symbol in input.symbols.values().filter(|symbol| symbol.select_any) {
                let SymbolValue::Section(section, _) = symbol.value else {
                    return Err(LinkError::InvalidReference);
                };
                if let std::collections::btree_map::Entry::Vacant(slot) = leaders.entry(symbol.name)
                {
                    slot.insert((index, section.0));
                } else {
                    let mut losing = vec![section.0];
                    while let Some(section) = losing.pop() {
                        if discarded.insert((index, section)) {
                            losing.extend(
                                input
                                    .associations
                                    .get(&section)
                                    .into_iter()
                                    .flatten()
                                    .copied(),
                            );
                        }
                    }
                }
            }
        }
        let mut definitions = BTreeMap::new();
        let mut aliases = BTreeMap::<_, Vec<_>>::new();
        for (index, input) in inputs.iter().enumerate() {
            for symbol in input.symbols.values() {
                match symbol.value {
                    SymbolValue::Section(section, offset) if symbol.external => {
                        if stub_number(symbol.name).is_some() {
                            return Err(LinkError::Interface(ProgramLinkError::DuplicateSymbol(
                                format!(
                                    "{} (an interface stub, which only the link defines)",
                                    symbol.name
                                ),
                            )));
                        }
                        let key = (index, section.0);
                        if !discarded.contains(&key)
                            && definitions
                                .insert(symbol.name, Target::Section(key, offset))
                                .is_some()
                        {
                            return Err(LinkError::DuplicateSymbol(symbol.name));
                        }
                    }
                    SymbolValue::WeakAlias(target) => {
                        aliases
                            .entry(symbol.name)
                            .or_default()
                            .push((index, target.0));
                    }
                    _ => {}
                }
            }
        }
        Ok(Self {
            inputs,
            definitions,
            aliases,
            discarded,
        })
    }

    fn resolve(&self, input: usize, symbol: usize) -> Result<Target<'data>, LinkError<'data>> {
        let mut key = (input, symbol);
        let mut followed = BTreeSet::new();
        loop {
            let symbol = self.inputs[key.0]
                .symbols
                .get(&key.1)
                .ok_or(LinkError::InvalidReference)?;
            match symbol.value {
                SymbolValue::Section(section, offset) => {
                    let section_key = (key.0, section.0);
                    if !self.discarded.contains(&section_key) {
                        return Ok(Target::Section(section_key, offset));
                    }
                    if symbol.external {
                        return self
                            .definitions
                            .get(symbol.name)
                            .copied()
                            .ok_or(LinkError::UndefinedSymbol(symbol.name));
                    }
                    return Err(LinkError::DiscardedSection);
                }
                SymbolValue::Unsupported => return Err(LinkError::UnsupportedSymbol(symbol.name)),
                SymbolValue::WeakAlias(_) | SymbolValue::Undefined => {}
            }
            if let Some(&target) = self.definitions.get(symbol.name) {
                return Ok(target);
            }
            if let Some(aliases) = self.aliases.get(symbol.name) {
                let [alias] = aliases.as_slice() else {
                    return Err(LinkError::ConflictingWeakAlias(symbol.name));
                };
                if !followed.insert(key) {
                    return Err(LinkError::InvalidReference);
                }
                key = *alias;
            } else {
                if stub_number(symbol.name).is_some() {
                    return Ok(Target::Interface(symbol.name));
                }
                return runtime_import(symbol.name)
                    .map(Target::Import)
                    .ok_or(LinkError::UndefinedSymbol(symbol.name));
            }
        }
    }

    fn recorded(
        &self,
        target: &interface_records::Target,
    ) -> Result<(SectionKey, u32), ProgramLinkError> {
        let missing = || {
            ProgramLinkError::Unsupported(format!(
                "invalid COFF interface record target {target:?}"
            ))
        };
        let target = match target {
            interface_records::Target::Global(name) => self
                .definitions
                .get(name.as_str())
                .copied()
                .ok_or_else(missing)?,
            interface_records::Target::Local(file, index) => self
                .resolve(*file, index.0)
                .map_err(|error| ProgramLinkError::Unsupported(error.to_string()))?,
        };
        if let Target::Section(key, offset) = target {
            Ok((key, offset))
        } else {
            Err(missing())
        }
    }

    fn section(&self, key: SectionKey) -> Result<&CoffSection<'data>, LinkError<'data>> {
        self.inputs[key.0]
            .sections
            .get(&key.1)
            .ok_or(LinkError::InvalidReference)
    }
}

fn runtime_import(symbol: &str) -> Option<ImportName<'_>> {
    let name = symbol.strip_prefix("__imp_")?;
    let dll = match name {
        "CommandLineToArgvW" => "SHELL32.dll",
        "WaitOnAddress" | "WakeByAddressAll" | "WakeByAddressSingle" => {
            "API-MS-WIN-CORE-SYNCH-L1-2-0.dll"
        }
        "AcquireSRWLockExclusive"
        | "CloseHandle"
        | "CreateThread"
        | "ExitProcess"
        | "FreeEnvironmentStringsW"
        | "GetCommandLineW"
        | "GetConsoleMode"
        | "GetCurrentThreadId"
        | "GetEnvironmentStringsW"
        | "GetLastError"
        | "GetStdHandle"
        | "LocalFree"
        | "MultiByteToWideChar"
        | "QueryPerformanceCounter"
        | "QueryPerformanceFrequency"
        | "ReadConsoleW"
        | "ReadFile"
        | "ReleaseSRWLockExclusive"
        | "VirtualAlloc"
        | "VirtualFree"
        | "VirtualProtect"
        | "WaitForSingleObject"
        | "WideCharToMultiByte"
        | "WriteConsoleW"
        | "WriteFile" => "KERNEL32.dll",
        _ => return None,
    };
    Some((dll, name))
}

struct PendingRelocation<'a> {
    offset: u32,
    kind: pe::RelocationType,
    target: Target<'a>,
}

fn advance(value: u32, alignment: u32) -> Option<u32> {
    Some(value.checked_add(alignment - 1)? & !(alignment - 1))
}

fn reserve<'data>(contents: &mut Vec<u8>, size: u64, align: u32) -> Result<u32, LinkError<'data>> {
    let len = u32::try_from(contents.len()).map_err(|_| LinkError::AddressOverflow)?;
    let offset = advance(len, align).ok_or(LinkError::AddressOverflow)?;
    let size = u32::try_from(size).map_err(|_| LinkError::AddressOverflow)?;
    let end = offset.checked_add(size).ok_or(LinkError::AddressOverflow)?;
    contents.resize(end as usize, 0);
    Ok(offset)
}

pub(super) fn link<'data>(
    objects: &[&'data [u8]],
    entry: &'data str,
) -> Result<Vec<u8>, LinkError<'data>> {
    let inputs = objects
        .iter()
        .map(|bytes| CoffInput::parse(bytes))
        .collect::<Result<Vec<_>, _>>()
        .map_err(LinkError::Parse)?;
    let symbols = Symbols::build(&inputs)?;
    let Some(&Target::Section(entry_section, entry_offset)) = symbols.definitions.get(entry) else {
        return Err(LinkError::UndefinedSymbol(entry));
    };
    let entry_code = symbols.section(entry_section)?;
    if !entry_code.flags.contains(pe::IMAGE_SCN_CNT_CODE) || entry_offset >= entry_code.size {
        return Err(LinkError::InvalidReference);
    }
    let called = inputs
        .iter()
        .flat_map(|input| input.symbols.values())
        .filter_map(|symbol| {
            if symbol.value == SymbolValue::Undefined
                && stub_number(symbol.name).is_some()
                && !symbols.definitions.contains_key(symbol.name)
            {
                Some(symbol.name.to_string())
            } else {
                None
            }
        })
        .collect::<BTreeSet<_>>();
    let records = portable_interface_records::read_coff(&inputs).map_err(LinkError::Interface)?;
    let mut interface_stubs = InterfaceStubs::from_records(called, records, Arch::X86_64)
        .map_err(LinkError::Interface)?;
    let mut pending = vec![entry_section];
    for target in interface_stubs.referenced_definitions() {
        pending.push(symbols.recorded(target).map_err(LinkError::Interface)?.0);
    }
    let mut retained = BTreeMap::new();
    let mut libraries = BTreeMap::<_, BTreeSet<_>>::new();
    while let Some(key) = pending.pop() {
        if retained.contains_key(&key) {
            continue;
        }
        let section = symbols.section(key)?;
        pending.extend(
            inputs[key.0]
                .associations
                .get(&key.1)
                .into_iter()
                .flatten()
                .map(|section| (key.0, *section)),
        );
        let mut relocations = BTreeMap::new();
        for relocation in &section.relocations {
            let target = symbols.resolve(key.0, relocation.symbol.0)?;
            match target {
                Target::Section(key, _) => pending.push(key),
                Target::Import((dll, name)) => {
                    libraries.entry(dll).or_default().insert(name);
                }
                Target::Interface(_) => {}
            }
            let record = PendingRelocation {
                offset: relocation.offset,
                kind: relocation.kind,
                target,
            };
            if relocations.insert(relocation.offset, record).is_some() {
                return Err(LinkError::OverlappingRelocation);
            }
        }
        let mut end = 0;
        for relocation in relocations.values() {
            if relocation.offset < end {
                return Err(LinkError::OverlappingRelocation);
            }
            let width =
                pe_relocation::field_size(relocation.kind.0).map_err(LinkError::Relocation)?;
            end = relocation
                .offset
                .checked_add(width)
                .ok_or(LinkError::AddressOverflow)?;
            if end > section.size {
                return Err(LinkError::InvalidReference);
            }
        }
        retained.insert(key, relocations);
    }

    let mut contents = [Vec::new(), Vec::new(), Vec::new()];
    let mut positions = BTreeMap::new();
    for &key in retained.keys() {
        let section = symbols.section(key)?;
        let flags = section.flags;
        let group = if flags.contains(pe::IMAGE_SCN_CNT_CODE) {
            0
        } else if flags.contains(pe::IMAGE_SCN_MEM_WRITE) {
            2
        } else if flags.contains(pe::IMAGE_SCN_CNT_INITIALIZED_DATA) {
            1
        } else {
            return Err(LinkError::InvalidSection);
        };
        if !section.alignment.is_power_of_two() || section.alignment > 0x1000 {
            return Err(LinkError::InvalidSection);
        }
        let chunk = &mut contents[group];
        let length = u32::try_from(chunk.len()).map_err(|_| LinkError::AddressOverflow)?;
        let offset = advance(length, section.alignment).ok_or(LinkError::AddressOverflow)?;
        let end = offset
            .checked_add(section.size)
            .ok_or(LinkError::AddressOverflow)?;
        chunk.resize(offset as usize, 0);
        chunk.extend_from_slice(section.data);
        chunk.resize(end as usize, 0);
        positions.insert(key, (group, offset));
    }

    let stub_offset = reserve(&mut contents[0], interface_stubs.size(), 16)?;
    let table_offset = reserve(&mut contents[2], interface_stubs.tables().size(), 8)?;
    let mut bases = [0; 3];
    let mut next_rva = 0x1000_u32;
    for (group, chunk) in contents.iter().enumerate() {
        bases[group] = next_rva;
        let length = u32::try_from(chunk.len()).map_err(|_| LinkError::AddressOverflow)?;
        let end = next_rva
            .checked_add(length)
            .ok_or(LinkError::AddressOverflow)?;
        next_rva = advance(end, 0x1000).ok_or(LinkError::AddressOverflow)?;
    }
    let imports = write_imports(next_rva, &libraries).map_err(LinkError::Import)?;
    let section_rva = |key, offset| {
        let (group, position) = positions[&key];
        if offset > symbols.section(key)?.size {
            return Err(LinkError::InvalidReference);
        }
        bases[group]
            .checked_add(position)
            .and_then(|base| base.checked_add(offset))
            .ok_or(LinkError::AddressOverflow)
    };
    let recorded_address = |target: &interface_records::Target| {
        let (key, offset) = symbols.recorded(target)?;
        section_rva(key, offset)
            .map(u64::from)
            .map_err(|error| ProgramLinkError::Unsupported(error.to_string()))
    };
    let stub_address = u64::from(bases[0]) + u64::from(stub_offset);
    let interface_symbols: BTreeMap<_, _> = interface_stubs
        .decide(stub_address, recorded_address)
        .map_err(LinkError::Interface)?
        .into_iter()
        .collect();
    interface_stubs
        .write(
            &mut contents[0],
            u64::from(stub_offset),
            stub_address,
            NativeTarget::new(Arch::X86_64, Os::Windows),
        )
        .map_err(LinkError::Interface)?;
    let mut fixups = Vec::new();
    for (key, relocations) in retained {
        let (group, position) = positions[&key];
        let size = symbols.section(key)?.size;
        let section = &mut contents[group][position as usize..(position + size) as usize];
        for relocation in relocations.into_values() {
            let field = section
                .get_mut(relocation.offset as usize..)
                .ok_or(LinkError::InvalidReference)?;
            let address = match relocation.target {
                Target::Section(target, offset) => section_rva(target, offset)?,
                Target::Import(import) => imports.slots[&import],
                Target::Interface(name) => u32::try_from(
                    *interface_symbols
                        .get(name)
                        .ok_or(LinkError::UndefinedSymbol(name))?,
                )
                .map_err(|_| LinkError::AddressOverflow)?,
            };
            let field_rva = section_rva(key, relocation.offset)?;
            if pe_relocation::apply(field, relocation.kind.0, address, field_rva, IMAGE_BASE)
                .map_err(LinkError::Relocation)?
            {
                fixups.push(field_rva);
            }
        }
    }

    let table_address = u64::from(bases[2]) + u64::from(table_offset);
    interface_stubs
        .tables()
        .write_pointers(
            table_address,
            recorded_address,
            |address, value, descriptor| {
                let invalid =
                    || ProgramLinkError::Unsupported("interface pointer outside PE data".into());
                let mut field = None;
                for group in [1, 2] {
                    if let Some(offset) = address.checked_sub(u64::from(bases[group])) {
                        if offset + 8 <= contents[group].len() as u64 {
                            field = Some((group, offset as usize));
                            break;
                        }
                    }
                }
                let (group, offset) = field.ok_or_else(invalid)?;
                let field = &mut contents[group][offset..offset + 8];
                if descriptor && field != [0; 8] {
                    return Err(ProgramLinkError::Unsupported(
                        "a type's interface table field is already filled".into(),
                    ));
                }
                if value != 0 {
                    field.copy_from_slice(&(IMAGE_BASE + value).to_le_bytes());
                    fixups.push(u32::try_from(address).map_err(|_| invalid())?);
                }
                Ok(())
            },
        )
        .map_err(LinkError::Interface)?;
    let sections = ImageSections {
        text: &contents[0],
        read_only: &contents[1],
        data: &contents[2],
    };
    pe_image::write_image(
        sections,
        &imports,
        section_rva(entry_section, entry_offset)?,
        fixups,
    )
    .map_err(LinkError::Image)
}

#[cfg(test)]
mod tests {
    use object::write;
    use object::{
        Architecture, BinaryFormat, Endianness, SectionKind, SymbolFlags, SymbolKind, SymbolScope,
    };

    use super::*;

    fn text(name: &str, bytes: &[u8]) -> (write::Object<'static>, write::SectionId) {
        let mut object =
            write::Object::new(BinaryFormat::Coff, Architecture::X86_64, Endianness::Little);
        let section = object.add_section(Vec::new(), b".text".to_vec(), SectionKind::Text);
        object.append_section_data(section, bytes, 1);
        symbol(&mut object, name, write::SymbolSection::Section(section));
        (object, section)
    }

    fn symbol(
        object: &mut write::Object<'_>,
        name: &str,
        section: write::SymbolSection,
    ) -> write::SymbolId {
        object.add_symbol(write::Symbol {
            name: name.as_bytes().to_vec(),
            value: 0,
            size: 0,
            kind: SymbolKind::Text,
            scope: SymbolScope::Linkage,
            weak: false,
            section,
            flags: SymbolFlags::None,
        })
    }

    fn relocate(
        object: &mut write::Object<'_>,
        section: write::SectionId,
        target: write::SymbolId,
        offset: u64,
        kind: pe::RelocationType,
    ) {
        object
            .add_relocation(
                section,
                write::Relocation {
                    offset,
                    symbol: target,
                    addend: if kind == pe::IMAGE_REL_AMD64_REL32 {
                        -4
                    } else {
                        0
                    },
                    flags: object::RelocationFlags::Coff { typ: kind },
                },
            )
            .unwrap();
    }

    #[test]
    fn resolves_a_cross_object_call_into_a_console_image() {
        use object::{Object, ObjectSection};
        let (mut caller, code) = text("entry", &[0xe8, 0, 0, 0, 0, 0xc3]);
        let callee = symbol(&mut caller, "callee", write::SymbolSection::Undefined);
        relocate(&mut caller, code, callee, 1, pe::IMAGE_REL_AMD64_REL32);
        let caller = caller.write().unwrap();
        let (callee, _) = text("callee", &[0x31, 0xc0, 0xc3]);
        let callee = callee.write().unwrap();
        let image = link(&[&caller, &callee], "entry").unwrap();
        let image = object::read::pe::PeFile64::parse(image.as_slice()).unwrap();
        let text = image.section_by_name(".text").unwrap().data().unwrap();
        assert_eq!(&text[..9], &[0xe8, 1, 0, 0, 0, 0xc3, 0x31, 0xc0, 0xc3]);
    }

    #[test]
    fn rejects_an_object_that_defines_a_reserved_interface_stub() {
        let (object, _) = text("kt_itf_probe_0", &[0xc3]);
        let input = object.write().unwrap();
        let error = link(&[&input], "entry").unwrap_err();
        let LinkError::Interface(ProgramLinkError::DuplicateSymbol(name)) = error else {
            panic!("expected duplicate interface stub, got {error:?}");
        };
        assert_eq!(
            name,
            "kt_itf_probe_0 (an interface stub, which only the link defines)"
        );
    }

    #[test]
    fn rejects_overlapping_implicit_addends() {
        let (mut object, code) = text("entry", &[0; 8]);
        let entry = object.symbol_id(b"entry").unwrap();
        relocate(&mut object, code, entry, 0, pe::IMAGE_REL_AMD64_ADDR64);
        relocate(&mut object, code, entry, 4, pe::IMAGE_REL_AMD64_REL32);
        let input = object.write().unwrap();
        assert!(matches!(
            link(&[&input], "entry"),
            Err(LinkError::OverlappingRelocation)
        ));
    }
}
