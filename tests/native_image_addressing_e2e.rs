//! How Native code names what the linked image holds. The link puts every function and variable a
//! program names into the one executable, a shared library's function by way of its stub there, so
//! the code reaches each of them relative to the instruction: a call is one direct branch and a
//! global is read in place, with no 64-bit address loaded into a register first.

use object::{Object, ObjectSection, ObjectSymbol, RelocationKind, RelocationTarget, SectionKind};

use super::native_frame_objects_e2e::native_object;

/// The symbols the code of `object` names by their absolute address.
fn absolute_code_references(object: &[u8]) -> Vec<String> {
    let file = object::File::parse(object).expect("the native object parses");
    let mut names = Vec::new();
    for section in file.sections() {
        if section.kind() != SectionKind::Text {
            continue;
        }
        for (_, relocation) in section.relocations() {
            if relocation.kind() != RelocationKind::Absolute {
                continue;
            }
            let RelocationTarget::Symbol(index) = relocation.target() else {
                continue;
            };
            let symbol = file.symbol_by_index(index).expect("a relocated symbol");
            names.push(symbol.name().expect("a symbol name").to_string());
        }
    }
    names
}

#[test]
fn code_reaches_every_symbol_relative_to_the_instruction() {
    // Runtime calls, a runtime type record, a string literal, a top-level property, and the
    // program's entry.
    let Some(object) = native_object(
        "var total = 0\n\
         fun add(name: String) { total += name.length; println(name) }\n\
         fun box(): String {\n\
         \x20   add(\"first\")\n\
         \x20   val boxed: Any = total\n\
         \x20   return if (boxed is Int && total == 5) \"OK\" else \"fail: $total\"\n\
         }\n",
        "ImageAddressing",
    ) else {
        return;
    };
    assert_eq!(absolute_code_references(&object), Vec::<String>::new());
}
