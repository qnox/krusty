//! The copy kotlinc's inliner makes of a `$WhenMappings` table an inline function's body reads
//! (`WhenMappingTransformationInfo`).
//!
//! A table declared in another module is copied into the calling class as
//! `<caller>$<function>$$inlined$<callee>$<n>$wm$<original simple name>`, once for each read, so a
//! dependency that adds entries cannot change the keys the inlined code compares against. The copy
//! keeps the original's access, source file and `@Metadata`, and holds the one table that read
//! names: its `<clinit>` fills that table alone, from `values()` and each entry's ordinal, without
//! the original's `NoSuchFieldError` guards.

use crate::jvm::bytecode_passes::opcodes::{
    ALOAD, ASTORE, BIPUSH, IASTORE, ICONST_0, ICONST_5, ICONST_M1, SIPUSH,
};
use crate::jvm::class_node::ClassNode;
use crate::jvm::classfile::{ClassFileVersion, ClassWriter};
use crate::jvm::method_node::{Constant, Insn, MethodNode, Node};

use super::RegenerationError;

const ACC_STATIC: u16 = 0x0008;
const ARRAYLENGTH: u8 = 0xbe;
const NEWARRAY: u8 = 0xbc;
const T_INT: i32 = 10;
const GETSTATIC: u8 = 0xb2;
const PUTSTATIC: u8 = 0xb3;
const INVOKESTATIC: u8 = 0xb8;
const INVOKEVIRTUAL: u8 = 0xb6;
const RETURN: u8 = 0xb1;
const TABLE_DESCRIPTOR: &str = "[I";

/// One `$EnumSwitchMapping$N`: the enum it maps and its entries with the keys they were given.
struct Table {
    classifier: String,
    entries: Vec<(String, i32)>,
}

/// Copy the table `field` of the `$WhenMappings` class `original` as the class `new_class`, at the
/// caller's class-file major version when that is the newer one and under the caller's preview
/// marking, as a regenerated object is written.
pub fn copy_when_mapping(
    original: &ClassNode,
    field: &str,
    new_class: &str,
    caller: ClassFileVersion,
) -> Result<Vec<u8>, RegenerationError> {
    let unsupported = RegenerationError::Unsupported;
    let table_field = original
        .fields
        .iter()
        .find(|candidate| candidate.name == field && candidate.desc == TABLE_DESCRIPTOR)
        .ok_or(unsupported(
            "a `$WhenMappings` table the class does not declare",
        ))?;
    let initializer = original
        .methods
        .iter()
        .find(|method| method.name == "<clinit>")
        .ok_or(unsupported(
            "a `$WhenMappings` class without an initializer",
        ))?;
    let table = initializer
        .code
        .as_ref()
        .and_then(|code| read_table(code, &original.name, field))
        .ok_or(unsupported(
            "a `$WhenMappings` initializer of an unknown shape",
        ))?;
    let super_name = original
        .super_name
        .as_deref()
        .ok_or(unsupported("a class without a superclass"))?;
    let mut cw = ClassWriter::new(new_class, super_name);
    cw.set_access(original.access);
    cw.set_major(original.major.max(caller.major));
    cw.set_preview(caller.preview);
    if let Some(source) = &original.source_file {
        cw.seed_utf8(source);
    }
    for (annotations, visible) in [
        (&original.visible_annotations, true),
        (&original.invisible_annotations, false),
    ] {
        for annotation in annotations {
            cw.add_copied_class_annotation(annotation, visible);
        }
    }
    cw.add_copied_field(table_field)
        .map_err(RegenerationError::Copy)?;
    let mut method = initializer.clone();
    method.code = Some(fill_table(&table, new_class, field));
    cw.add_copied_method(&method)
        .map_err(RegenerationError::Copy)?;
    cw.set_source_file(original.source_file.clone());
    Ok(cw.finish())
}

/// The enum and keyed entries `<clinit>` stores into `owner.field`: each table is `values()` sized,
/// then one `table[Entry.ordinal()] = key` for every entry its `when`s claimed.
fn read_table(code: &MethodNode, owner: &str, field: &str) -> Option<Table> {
    let mut table: Option<Table> = None;
    let mut entry: Option<String> = None;
    let mut key: Option<i32> = None;
    for node in &code.nodes {
        let Node::Insn(insn) = node else { continue };
        match insn {
            Insn::Method {
                op: INVOKESTATIC,
                owner: classifier,
                name,
                ..
            } if name == "values" => {
                table = Some(Table {
                    classifier: classifier.to_string(),
                    entries: Vec::new(),
                });
                entry = None;
                key = None;
            }
            Insn::Field {
                op: GETSTATIC,
                owner: classifier,
                name,
                ..
            } if table.as_ref().is_some_and(|t| &t.classifier == classifier) => {
                entry = Some(name.to_string());
                key = None;
            }
            Insn::Op(op) if (ICONST_M1..=ICONST_5).contains(op) => {
                key = Some(i32::from(*op) - i32::from(ICONST_0));
            }
            Insn::Int {
                op: BIPUSH | SIPUSH,
                operand,
            } => key = Some(*operand),
            Insn::Ldc(Constant::Int(value)) => key = Some(*value),
            Insn::Op(IASTORE) => {
                if let (Some(table), Some(entry), Some(key)) =
                    (&mut table, entry.take(), key.take())
                {
                    table.entries.push((entry, key));
                }
            }
            Insn::Field {
                op: PUTSTATIC,
                owner: stored,
                name,
                ..
            } if stored == owner => {
                if name == field {
                    return table;
                }
                table = None;
            }
            _ => {}
        }
    }
    None
}

/// The straight-line `<clinit>` filling `field` of `new_class` from `table`.
fn fill_table(table: &Table, new_class: &str, field: &str) -> MethodNode {
    let mut code = MethodNode::new(ACC_STATIC, "<clinit>", "()V");
    let mut insns = vec![
        Insn::Method {
            op: INVOKESTATIC,
            owner: table.classifier.clone().into(),
            name: "values".to_string().into(),
            desc: format!("()[L{};", table.classifier).into(),
            interface: false,
        },
        Insn::Op(ARRAYLENGTH),
        Insn::Int {
            op: NEWARRAY,
            operand: T_INT,
        },
        Insn::Var {
            op: ASTORE,
            slot: 0,
        },
    ];
    for (entry, key) in &table.entries {
        insns.push(Insn::Var { op: ALOAD, slot: 0 });
        insns.push(Insn::Field {
            op: GETSTATIC,
            owner: table.classifier.clone().into(),
            name: entry.clone().into(),
            desc: format!("L{};", table.classifier).into(),
        });
        insns.push(Insn::Method {
            op: INVOKEVIRTUAL,
            owner: table.classifier.clone().into(),
            name: "ordinal".to_string().into(),
            desc: "()I".to_string().into(),
            interface: false,
        });
        insns.push(push_int(*key));
        insns.push(Insn::Op(IASTORE));
    }
    insns.push(Insn::Var { op: ALOAD, slot: 0 });
    insns.push(Insn::Field {
        op: PUTSTATIC,
        owner: new_class.to_string().into(),
        name: field.to_string().into(),
        desc: TABLE_DESCRIPTOR.to_string().into(),
    });
    insns.push(Insn::Op(RETURN));
    code.nodes = insns.into_iter().map(Node::Insn).collect();
    code.max_stack = 3;
    code.max_locals = 1;
    code
}

/// The shortest instruction that pushes `value`.
fn push_int(value: i32) -> Insn {
    match value {
        -1..=5 => Insn::Op((i32::from(ICONST_0) + value) as u8),
        -128..=127 => Insn::Int {
            op: BIPUSH,
            operand: value,
        },
        -32768..=32767 => Insn::Int {
            op: SIPUSH,
            operand: value,
        },
        _ => Insn::Ldc(Constant::Int(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filled_table_reads_back_with_every_key_width() {
        let table = Table {
            classifier: "p/Choice".to_string(),
            entries: vec![
                ("A".to_string(), 1),
                ("B".to_string(), 6),
                ("C".to_string(), 200),
                ("D".to_string(), 40_000),
            ],
        };
        let code = fill_table(&table, "p/Copy", "$EnumSwitchMapping$3");
        let read = read_table(&code, "p/Copy", "$EnumSwitchMapping$3").expect("the table");
        assert_eq!(read.classifier, table.classifier);
        assert_eq!(read.entries, table.entries);
        assert!(read_table(&code, "p/Copy", "$EnumSwitchMapping$0").is_none());
        assert!(read_table(&code, "p/Other", "$EnumSwitchMapping$3").is_none());
    }

    #[test]
    fn the_smallest_instruction_pushes_each_key() {
        assert_eq!(push_int(-1), Insn::Op(ICONST_M1));
        assert_eq!(push_int(5), Insn::Op(ICONST_5));
        assert_eq!(
            push_int(6),
            Insn::Int {
                op: BIPUSH,
                operand: 6
            }
        );
        assert_eq!(
            push_int(200),
            Insn::Int {
                op: SIPUSH,
                operand: 200
            }
        );
        assert_eq!(push_int(40_000), Insn::Ldc(Constant::Int(40_000)));
    }
}
