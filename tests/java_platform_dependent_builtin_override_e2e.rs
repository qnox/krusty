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
fn a_concurrent_map_remove_takes_the_builtin_declarations_parameter_types() {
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
