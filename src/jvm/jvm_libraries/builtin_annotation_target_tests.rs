//! A classless Kotlin builtin annotation states its own `@Target` and `@Retention` in the
//! `.kotlin_builtins` fragment, exactly as a class read from a class file does.

use super::*;
use crate::types::{AnnotationTargets, KotlinTarget};

fn field(number: u32, wire: u32, out: &mut Vec<u8>) {
    varint(u64::from((number << 3) | wire), out);
}

fn varint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn message(number: u32, body: &[u8], out: &mut Vec<u8>) {
    field(number, 2, out);
    varint(body.len() as u64, out);
    out.extend_from_slice(body);
}

fn enum_value(entry: u64) -> Vec<u8> {
    let mut value = Vec::new();
    field(1, 0, &mut value);
    varint(10, &mut value);
    field(6, 0, &mut value);
    varint(5, &mut value); // kotlin/annotation/AnnotationTarget
    field(7, 0, &mut value);
    varint(entry, &mut value);
    value
}

/// `package p { @Target(TYPE) annotation class Ann }`, with `kotlin.annotation.Target` and
/// `AnnotationTarget` named only through the fragment's qualified-name table.
fn write_annotation_builtins(root: &std::path::Path) {
    let strings = [
        "p",
        "Ann",
        "kotlin",
        "annotation",
        "Target",
        "AnnotationTarget",
        "allowedTargets",
        "TYPE",
    ];
    // (short name, parent, is package)
    let qnames = [
        (0, None, true),
        (1, Some(0), false),
        (2, None, true),
        (3, Some(2), true),
        (4, Some(3), false),
        (5, Some(3), false),
    ];
    let mut string_table = Vec::new();
    for string in strings {
        message(1, string.as_bytes(), &mut string_table);
    }
    let mut name_table = Vec::new();
    for (short, parent, package) in qnames {
        let mut name = Vec::new();
        if let Some(parent) = parent {
            field(1, 0, &mut name);
            varint(parent, &mut name);
        }
        field(2, 0, &mut name);
        varint(short, &mut name);
        field(3, 0, &mut name);
        varint(u64::from(package), &mut name);
        message(1, &name, &mut name_table);
    }
    let mut array = Vec::new();
    field(1, 0, &mut array);
    varint(12, &mut array);
    message(9, &enum_value(7), &mut array);
    let mut argument = Vec::new();
    field(1, 0, &mut argument);
    varint(6, &mut argument);
    message(2, &array, &mut argument);
    let mut target = Vec::new();
    field(1, 0, &mut target);
    varint(4, &mut target);
    message(2, &argument, &mut target);
    let mut class = Vec::new();
    field(1, 0, &mut class);
    varint(4 << 6 | 6, &mut class); // public final annotation class
    field(3, 0, &mut class);
    varint(1, &mut class);
    message(150, &target, &mut class);
    let mut fragment = Vec::new();
    message(1, &string_table, &mut fragment);
    message(2, &name_table, &mut fragment);
    message(4, &class, &mut fragment);
    let mut bytes = Vec::new();
    for word in [3u32, 1, 0, 7] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes.extend_from_slice(&fragment);
    let directory = root.join("p");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("p.kotlin_builtins"), bytes).unwrap();
}

#[test]
fn a_builtin_annotation_publishes_the_targets_its_fragment_declares() {
    let root = std::env::temp_dir().join(format!(
        "krusty-builtin-annotation-targets-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    write_annotation_builtins(&root);
    let libraries =
        JvmLibraries::new(std::sync::Arc::new(Classpath::new(vec![root.clone()]))).unwrap();
    let annotation = libraries
        .builtin_library_type(type_name("p/Ann"))
        .expect("decoded builtin annotation");
    assert_eq!(
        annotation.annotation_targets,
        Some(AnnotationTargets::kotlin([KotlinTarget::Type]))
    );
    assert_eq!(annotation.retention.as_deref(), Some("RUNTIME"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_builtin_publishes_the_annotations_its_fragment_declares_on_the_classifier() {
    let root = std::env::temp_dir().join(format!(
        "krusty-builtin-class-annotations-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    write_annotation_builtins(&root);
    let libraries =
        JvmLibraries::new(std::sync::Arc::new(Classpath::new(vec![root.clone()]))).unwrap();
    let annotation = libraries
        .builtin_library_type(type_name("p/Ann"))
        .expect("decoded builtin annotation");
    assert_eq!(
        annotation
            .annotations
            .iter()
            .map(|applied| applied.annotation)
            .collect::<Vec<_>>(),
        vec![type_name("kotlin/annotation/Target")]
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// `package p { enum class E { A, B }; annotation class Ann(val x: kotlin.String) }`.
fn write_enum_and_annotation_constructor_builtins(root: &std::path::Path) {
    let strings = ["p", "E", "A", "B", "Ann", "x", "kotlin", "String"];
    // (short name, parent, is package)
    let qnames = [
        (0, None, true),
        (1, Some(0), false),
        (4, Some(0), false),
        (6, None, true),
        (7, Some(3), false),
    ];
    let mut string_table = Vec::new();
    for string in strings {
        message(1, string.as_bytes(), &mut string_table);
    }
    let mut name_table = Vec::new();
    for (short, parent, package) in qnames {
        let mut name = Vec::new();
        if let Some(parent) = parent {
            field(1, 0, &mut name);
            varint(parent, &mut name);
        }
        field(2, 0, &mut name);
        varint(short, &mut name);
        field(3, 0, &mut name);
        varint(u64::from(package), &mut name);
        message(1, &name, &mut name_table);
    }
    let mut enum_class = Vec::new();
    field(1, 0, &mut enum_class);
    varint(2 << 6 | 6, &mut enum_class); // public final enum class
    field(3, 0, &mut enum_class);
    varint(1, &mut enum_class);
    for entry_name in [2, 3] {
        let mut entry = Vec::new();
        field(1, 0, &mut entry);
        varint(entry_name, &mut entry);
        message(13, &entry, &mut enum_class);
    }
    let mut parameter_type = Vec::new();
    field(6, 0, &mut parameter_type);
    varint(4, &mut parameter_type); // kotlin/String
    let mut parameter = Vec::new();
    field(2, 0, &mut parameter);
    varint(5, &mut parameter); // x
    message(3, &parameter_type, &mut parameter);
    let mut constructor = Vec::new();
    field(1, 0, &mut constructor);
    varint(6, &mut constructor);
    message(2, &parameter, &mut constructor);
    let mut annotation = Vec::new();
    field(1, 0, &mut annotation);
    varint(4 << 6 | 6, &mut annotation); // public final annotation class
    field(3, 0, &mut annotation);
    varint(2, &mut annotation);
    message(8, &constructor, &mut annotation);
    let mut fragment = Vec::new();
    message(1, &string_table, &mut fragment);
    message(2, &name_table, &mut fragment);
    message(4, &enum_class, &mut fragment);
    message(4, &annotation, &mut fragment);
    let mut bytes = Vec::new();
    for word in [3u32, 1, 0, 7] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes.extend_from_slice(&fragment);
    let directory = root.join("p");
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("p.kotlin_builtins"), bytes).unwrap();
}

#[test]
fn a_builtin_publishes_its_enum_entries_and_its_annotation_constructor() {
    let root = std::env::temp_dir().join(format!(
        "krusty-builtin-enum-and-constructor-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    write_enum_and_annotation_constructor_builtins(&root);
    let libraries =
        JvmLibraries::new(std::sync::Arc::new(Classpath::new(vec![root.clone()]))).unwrap();
    let enumeration = libraries
        .builtin_library_type(type_name("p/E"))
        .expect("decoded builtin enum");
    assert_eq!(enumeration.enum_entries, vec!["A", "B"]);
    let annotation = libraries
        .builtin_library_type(type_name("p/Ann"))
        .expect("decoded builtin annotation");
    assert_eq!(annotation.named_parameter_lists.len(), 1);
    assert_eq!(annotation.named_parameter_lists[0].names, vec!["x"]);
    assert_eq!(
        annotation.named_parameter_lists[0].types,
        vec![crate::types::Ty::obj_name(type_name("kotlin/String"))]
    );
    std::fs::remove_dir_all(root).unwrap();
}
