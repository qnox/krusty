//! A Java method that overrides a `@PlatformDependent` builtin declaration takes that declaration's
//! parameter types. `ConcurrentHashMap.remove(Object, Object)` realizes `MutableMap.remove(key: K,
//! value: V)`, which Kotlin declares only where the JDK does, so kotlinc reads the Java method as
//! `remove(key: String, value: Int)` and rejects a `null` value instead of passing a platform type.
//!
//! The classpath is the builtins metadata alone, the part of kotlinc's test mock runtime that
//! declares those members: the stdlib's JDK 8 `MutableMap.remove` extension would otherwise be
//! selected in place of the member.

use super::common;
use std::path::PathBuf;

/// A directory holding only the stdlib's `.kotlin_builtins` files.
fn builtins_only_runtime() -> PathBuf {
    let stdlib = common::stdlib_jar();
    let directory = stdlib.with_extension("builtins-only");
    let file = std::fs::File::open(&stdlib).expect("open stdlib");
    let mut archive = zip::ZipArchive::new(file).expect("read stdlib");
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("stdlib entry");
        let name = entry.name().expect("entry name").into_owned();
        if !name.ends_with(".kotlin_builtins") {
            continue;
        }
        let target = directory.join(&name);
        std::fs::create_dir_all(target.parent().expect("parent")).expect("create directory");
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).expect("read entry");
        std::fs::write(&target, bytes).expect("write builtins");
    }
    directory
}

#[test]
fn a_concurrent_hash_map_remove_takes_the_builtin_declarations_parameter_types() {
    let jdk = common::jdk_modules();
    let diagnostics = common::front_end_diagnostics(
        r#"import java.util.concurrent.ConcurrentHashMap

fun test(map: ConcurrentHashMap<String, Int>) {
    map.remove("", null)
    map.remove("", "")
}
"#,
        &[builtins_only_runtime()],
        Some(jdk.as_path()),
    );
    assert_eq!(
        diagnostics,
        vec![
            "null cannot be a value of a non-null type 'Int'.".to_string(),
            "argument type mismatch: actual type is 'String', but 'Int' was expected.".to_string(),
        ]
    );
}

/// The `ConcurrentMap` interface is not a pure implementation: its `remove(Object, Object)` keeps
/// the flexible types of its Java edge.
#[test]
fn a_concurrent_map_interface_remove_stays_flexible_like_kotlinc() {
    let jdk = common::jdk_modules();
    let diagnostics = common::front_end_diagnostics(
        r#"import java.util.concurrent.ConcurrentMap

fun test(map: ConcurrentMap<String, Int>) {
    map.remove("", 1)
    map.remove(null, null)
}
"#,
        &[builtins_only_runtime()],
        Some(jdk.as_path()),
    );
    assert_eq!(diagnostics, Vec::<String>::new());
}

/// `contains(Object)` realizes `Collection.contains(element: String)`; beside an explicit
/// `contains(String)` it is hidden, so the mismatch is an argument type mismatch, not NONE_APPLICABLE.
#[test]
fn a_contains_overload_beside_the_builtin_override_reports_the_argument_mismatch() {
    let java = vec![(
        "A.java".to_string(),
        r#"abstract public class A implements java.util.Collection<String> {
    public boolean contains(Object x) {return false;}
    public boolean contains(String x) {return false;}
}
"#
        .to_string(),
    )];
    let (classes, _) = common::javac_compile(&java, &[]).expect("javac compiles A");
    let jdk = common::jdk_modules();
    let diagnostics = common::front_end_diagnostics(
        r#"abstract class KA : A()

fun foo(a: A, ka: KA) {
    ka.contains("")
    ka.contains(1)
    "" in ka
    1 in ka
}
"#,
        &[classes, builtins_only_runtime()],
        Some(jdk.as_path()),
    );
    assert_eq!(
        diagnostics,
        vec![
            "argument type mismatch: actual type is 'Int', but 'String!' was expected.".to_string(),
            "argument type mismatch: actual type is 'Int', but 'String!' was expected.".to_string(),
        ]
    );
}
