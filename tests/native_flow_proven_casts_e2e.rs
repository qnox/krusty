//! A smart cast is the type flow's own proof: the `is` or null test that dominates it already
//! asked the object. Native emits no run-time cast for it, and keeps the cast a program writes.
//! Each program is checked against the JVM first, so the answer is Kotlin's.

use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};

use super::common::{expect_box_ok_with_stdlib, expect_native_box};
use super::native_frame_objects_e2e::native_object;

fn expect_ok_everywhere(source: &str, stem: &str) {
    expect_box_ok_with_stdlib(source, stem);
    expect_native_box(source, stem, "OK");
}

/// The calls of the emitted object to the runtime's two cast entries.
fn cast_relocations(object: &[u8]) -> usize {
    let file = object::File::parse(object).expect("the native object parses");
    let mut count = 0;
    for section in file.sections() {
        for (_, relocation) in section.relocations() {
            let RelocationTarget::Symbol(index) = relocation.target() else {
                continue;
            };
            if file
                .symbol_by_index(index)
                .and_then(|symbol| symbol.name())
                .is_ok_and(|name| name == "kt_cast" || name == "kt_cast_non_null")
            {
                count += 1;
            }
        }
    }
    count
}

const SMART_CASTS: &str = "open class Animal\n\
     class Dog(val legs: Int) : Animal()\n\
     fun legs(animal: Animal): Int = if (animal is Dog) animal.legs else 0\n\
     fun later(animal: Any?): Int {\n\
     \x20   if (animal == null) return -1\n\
     \x20   if (animal !is Dog) return 0\n\
     \x20   return animal.legs\n\
     }\n\
     fun box(): String {\n\
     \x20   val total = legs(Dog(4)) + legs(Animal()) + later(Dog(2)) + later(null) + later(\"x\")\n\
     \x20   return if (total == 5) \"OK\" else \"fail: $total\"\n\
     }\n";

const WRITTEN_CAST: &str = "open class Animal\n\
     class Dog(val legs: Int) : Animal()\n\
     fun legs(animal: Animal): Int = (animal as Dog).legs\n\
     fun box(): String {\n\
     \x20   var caught = false\n\
     \x20   try { legs(Animal()) } catch (e: ClassCastException) { caught = true }\n\
     \x20   return if (caught && legs(Dog(4)) == 4) \"OK\" else \"fail\"\n\
     }\n";

#[test]
fn a_smart_cast_emits_no_run_time_cast() {
    expect_ok_everywhere(SMART_CASTS, "ProvenSmartCasts");
    let Some(object) = native_object(SMART_CASTS, "ProvenSmartCasts") else {
        return;
    };
    assert_eq!(cast_relocations(&object), 0);
}

#[test]
fn a_written_cast_keeps_its_run_time_check() {
    expect_ok_everywhere(WRITTEN_CAST, "WrittenCastKept");
    let Some(object) = native_object(WRITTEN_CAST, "WrittenCastKept") else {
        return;
    };
    assert_eq!(cast_relocations(&object), 1);
}
