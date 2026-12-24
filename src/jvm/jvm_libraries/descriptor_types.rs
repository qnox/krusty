//! JVM descriptor readings: the stack reading, the declared reading, and the narrowing measure.

use super::*;

/// Count the `Byte`/`Short` primitive parameters in a JVM method descriptor — the "narrowing" measure
/// used to prefer the widest among overloads krusty's `Byte`/`Short`/`Int` → `Int` collapse made
/// indistinguishable. Object (`L…;`) and array (`[`) params are skipped (a `B`/`S` inside a class name
/// must not count).
pub(crate) fn descriptor_narrowing(desc: &str) -> usize {
    let end = desc.find(')').unwrap_or(desc.len());
    let params = desc.get(1..end).unwrap_or("");
    let b = params.as_bytes();
    let mut i = 0;
    let mut n = 0;
    while i < b.len() {
        match b[i] {
            b'L' => {
                while i < b.len() && b[i] != b';' {
                    i += 1;
                }
                i += 1;
            }
            b'[' => i += 1,
            b'B' | b'S' => {
                n += 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    n
}

/// Parse a JVM field/return descriptor to a `Ty`, normalizing a JVM built-in name to its Kotlin
/// identity (`java/lang/Object` → `kotlin/Any`) so the front end compares types in Kotlin terms.
///
/// This is the STACK reading: `B` and `S` answer `Int`, because that is the slot the JVM holds one
/// in. It is the right answer to a physical question and the wrong one for a declaration's type,
/// which is what [`declared_desc_to_ty`] is for — see the note there.
pub fn desc_to_ty(d: &str) -> Ty {
    match d {
        "I" | "B" | "S" => Ty::Int,
        "J" => Ty::Long,
        "F" => Ty::Float,
        "D" => Ty::Double,
        "Z" => Ty::Boolean,
        "C" => Ty::Char,
        "V" => Ty::Unit,
        s if s.starts_with('[') => Ty::array(declared_desc_to_ty(&s[1..])),
        s if s.starts_with('L') && s.ends_with(';') => {
            let raw_internal = &s[1..s.len() - 1];
            if let Some(name) = crate::types::existing_type_name(raw_internal) {
                Ty::obj_name(crate::jvm::jvm_class_map::to_kotlin_type_name(name))
            } else {
                Ty::obj(to_kotlin_internal(raw_internal))
            }
        }
        _ => Ty::Error,
    }
}

/// The SEMANTIC reading of the same descriptor: `B` is `Byte` and `S` is `Short`, because that is
/// what the declaration says, whatever slot the JVM carries one in.
///
/// Method parameters and results are read this way too. `java.lang.Number.byteValue()B` declares
/// `Byte`, and reading it the stack’s way made Kotlin’s `Number.toByte()` a `kotlin.Int` — invisible
/// on the JVM backend, where a byte and an int share a slot, and wrong everywhere the result is asked
/// as a TYPE. The same carrier reading made a Java `accept(byte)` declaration look like
/// `accept(Int)` to overload selection. Stack-slot normalization belongs in the backend, after the
/// source declaration has been selected.
pub(in crate::jvm) fn declared_desc_to_ty(d: &str) -> Ty {
    match d {
        "B" => Ty::Byte,
        "S" => Ty::Short,
        s if s.starts_with('[') => Ty::array(declared_desc_to_ty(&s[1..])),
        _ => desc_to_ty(d),
    }
}
