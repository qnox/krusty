//! Object-format ownership of program-wide static data definitions.

use cranelift_object::object::{
    write::{Comdat, Object, Symbol, SymbolId, SymbolSection},
    BinaryFormat, ComdatKind, SymbolFlags, SymbolScope,
};

use super::Unsupported;

/// Make this definition the leader of the group that coalesces equal program-wide data.
pub(super) fn add_shared_data_comdat(
    object: &mut Object<'_>,
    symbol: SymbolId,
) -> Result<(), Unsupported> {
    let SymbolSection::Section(section) = object.symbol(symbol).section else {
        return Err("a program-wide static object without its own section".into());
    };
    let leader = if object.format() == BinaryFormat::Coff {
        // COFF readers find the external leader after the section-definition symbol. Cranelift
        // declared its symbol before creating the section, so keep that symbol as an external
        // reference for existing relocations and append the definition in COFF order.
        object.section_symbol(section);
        let definition = object.symbol_mut(symbol);
        let reference = Symbol {
            name: definition.name.clone(),
            kind: definition.kind,
            value: 0,
            size: 0,
            scope: SymbolScope::Unknown,
            weak: false,
            section: SymbolSection::Undefined,
            flags: SymbolFlags::None,
        };
        let definition = std::mem::replace(definition, reference);
        object.add_symbol(definition)
    } else {
        symbol
    };
    object.add_comdat(Comdat {
        kind: ComdatKind::Any,
        symbol: leader,
        sections: vec![section],
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cranelift_object::object::{
        write::Relocation, Architecture, Endianness, RelocationEncoding, RelocationFlags,
        RelocationKind, SectionKind, SymbolKind,
    };
    use object::{Object as _, ObjectComdat, ObjectSection, ObjectSymbol, RelocationTarget};

    #[test]
    fn coff_shared_data_has_a_defined_leader_after_its_section_symbol() {
        let mut object = Object::new(BinaryFormat::Coff, Architecture::X86_64, Endianness::Little);
        let descriptor = object.add_section(
            Vec::new(),
            b".rdata$descriptor".to_vec(),
            SectionKind::ReadOnlyData,
        );
        let references = object.add_section(Vec::new(), b".data".to_vec(), SectionKind::Data);
        let symbol = object.add_symbol(Symbol {
            name: b"shared_descriptor".to_vec(),
            kind: SymbolKind::Data,
            value: 0,
            size: 8,
            scope: SymbolScope::Dynamic,
            weak: false,
            section: SymbolSection::Section(descriptor),
            flags: SymbolFlags::None,
        });
        object.append_section_data(descriptor, &[0; 8], 8);
        object.append_section_data(references, &[0; 8], 8);
        object
            .add_relocation(
                references,
                Relocation {
                    offset: 0,
                    symbol,
                    addend: 0,
                    flags: RelocationFlags::Generic {
                        kind: RelocationKind::Absolute,
                        encoding: RelocationEncoding::Generic,
                        size: 64,
                    },
                },
            )
            .expect("add a pointer to the descriptor");

        add_shared_data_comdat(&mut object, symbol).expect("register the shared descriptor group");
        let bytes = object.write().expect("write COFF");
        let file = object::File::parse(&*bytes).expect("read COFF");
        let mut groups = file.comdats();
        let group = groups.next().expect("read the descriptor COMDAT");
        assert_eq!(
            group.name_bytes().expect("group name"),
            b"shared_descriptor"
        );
        assert_eq!(group.kind(), object::ComdatKind::Any);
        assert!(groups.next().is_none());
        let definition = file
            .symbol_by_index(group.symbol())
            .expect("read the group leader");
        assert!(definition.is_definition());
        assert!(!definition.is_weak());
        assert_eq!(definition.section_index(), group.sections().next());

        let references = file
            .section_by_name(".data")
            .expect("read the pointer section");
        let (_, relocation) = references.relocations().next().expect("read the pointer");
        let RelocationTarget::Symbol(reference) = relocation.target() else {
            panic!("the pointer does not name its descriptor")
        };
        let reference = file
            .symbol_by_index(reference)
            .expect("read the pointer's target");
        assert!(reference.is_undefined());
        assert_eq!(
            reference.name_bytes().expect("reference name"),
            b"shared_descriptor"
        );
    }
}
