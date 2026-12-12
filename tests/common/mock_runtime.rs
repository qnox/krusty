//! The runner's mock runtime, `libraries/stdlib/jvm-minimal-for-test`, rebuilt from a stdlib jar.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The classpath of the runner's `JDK_ONLY` configuration: `classpath` with the Kotlin library jars
/// replaced by the mock runtime the runner puts there, `libraries/stdlib/jvm-minimal-for-test`, which
/// compiles a fixed list of the stdlib's own source files (below) plus the stdlib's
/// `.kotlin_builtins`. The result is the stdlib jar's classes that come from those files, found by
/// their `SourceFile` attribute and package.
pub fn mock_runtime_classpath(classpath: Vec<PathBuf>) -> Vec<PathBuf> {
    let is_kotlin_library = |jar: &Path| {
        jar.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("kotlin-"))
    };
    let Some(stdlib) = classpath
        .iter()
        .find(|jar| {
            jar.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("kotlin-stdlib"))
        })
        .cloned()
    else {
        return classpath;
    };
    let runtime = mock_runtime_directory(&stdlib);
    let mut kept: Vec<PathBuf> = classpath
        .into_iter()
        .filter(|jar| !is_kotlin_library(jar))
        .collect();
    kept.push(runtime);
    kept
}

/// `(package directory, source files)` that `jvm-minimal-for-test/build.gradle.kts` compiles from the
/// stdlib, with the module's own `common-src` and `jvm-src` files.
const MOCK_RUNTIME_SOURCES: [(&str, &[&str]); 10] = [
    (
        "kotlin",
        &[
            "Annotation.kt",
            "Any.kt",
            "Array.kt",
            "ArrayIntrinsics.kt",
            "Arrays.kt",
            "Boolean.kt",
            "Char.kt",
            "CharSequence.kt",
            "Collections.kt",
            "Comparable.kt",
            "Enum.kt",
            "EqualityBound.kt",
            "Function.kt",
            "Iterator.kt",
            "Library.kt",
            "Nothing.kt",
            "Number.kt",
            "Primitives.kt",
            "String.kt",
            "Throwable.kt",
            "Unit.kt",
            "Standard.kt",
            "Multiplatform.kt",
            "WasExperimental.kt",
            "ReturnValue.kt",
            "Context.kt",
            "ContextOf.kt",
            "ExceptionsH.kt",
            "NoWhenBranchMatchedException.kt",
            "UninitializedPropertyAccessException.kt",
            "TypeAliases.kt",
            "minimalThrowables.kt",
        ],
    ),
    (
        "kotlin/internal",
        &["Annotations.kt", "AnnotationsBuiltin.kt"],
    ),
    (
        "kotlin/concurrent/atomics",
        &[
            "AtomicArrays.common.kt",
            "Atomics.common.kt",
            "minimalAtomics.kt",
        ],
    ),
    ("kotlin/contracts", &["ContractBuilder.kt", "Effect.kt"]),
    ("kotlin/text", &["TypeAliases.kt"]),
    (
        "kotlin/collections",
        &["TypeAliases.kt", "minimalCollections.kt"],
    ),
    ("kotlin/enums", &["EnumEntriesJVM.kt", "EnumEntries.kt"]),
    ("kotlin/io", &["Serializable.kt"]),
    ("kotlin/jvm", &[]),
    ("kotlin/annotation", &[]),
];

/// The mock runtime beside `stdlib`, extracted once into a content-keyed subdirectory via an
/// atomic directory rename so parallel worker processes never read partially written builtins or
/// class files.
fn mock_runtime_directory(stdlib: &Path) -> PathBuf {
    static DIRECTORIES: std::sync::Mutex<BTreeMap<PathBuf, PathBuf>> =
        std::sync::Mutex::new(BTreeMap::new());
    static NEXT_STAGING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut directories = DIRECTORIES.lock().unwrap_or_else(|e| e.into_inner());
    directories
        .entry(stdlib.to_path_buf())
        .or_insert_with(|| {
            let len = std::fs::metadata(stdlib)
                .unwrap_or_else(|error| panic!("stat {}: {error}", stdlib.display()))
                .len();
            let hash = mock_runtime_hash(len);
            let root = stdlib.with_extension("mock-runtime");
            let directory = root.join(format!("v-{hash:016x}"));
            if directory.is_dir() {
                return directory;
            }
            std::fs::create_dir_all(&root)
                .unwrap_or_else(|error| panic!("create {}: {error}", root.display()));
            let seq = NEXT_STAGING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let staging = root.join(format!("staging-{hash:016x}-{}-{seq}", std::process::id()));
            if staging.exists() {
                let _ = std::fs::remove_dir_all(&staging);
            }
            extract_mock_runtime(stdlib, &staging);
            match std::fs::rename(&staging, &directory) {
                Ok(()) => directory,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&staging);
                    if directory.is_dir() {
                        directory
                    } else {
                        panic!("publish {}: {error}", directory.display());
                    }
                }
            }
        })
        .clone()
}

fn mock_runtime_hash(stdlib_len: u64) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    let mut mix = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    };
    mix(&stdlib_len.to_le_bytes());
    for (package, sources) in MOCK_RUNTIME_SOURCES {
        mix(package.as_bytes());
        for source in sources {
            mix(source.as_bytes());
        }
    }
    hash
}

fn extract_mock_runtime(stdlib: &Path, directory: &Path) {
    let file = std::fs::File::open(stdlib)
        .unwrap_or_else(|error| panic!("open {}: {error}", stdlib.display()));
    let mut archive = zip::ZipArchive::new(file)
        .unwrap_or_else(|error| panic!("read {}: {error}", stdlib.display()));
    let mut classes: Vec<(String, Vec<u8>, Option<String>)> = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("stdlib entry");
        let name = entry.name().expect("stdlib entry name").into_owned();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).expect("read stdlib entry");
        if name.ends_with(".kotlin_builtins") {
            write_runtime_file(directory, &name, &bytes);
        } else if name.ends_with(".class") {
            let source = class_source_file(&bytes);
            classes.push((name, bytes, source));
        }
    }
    let from_mock_sources = |name: &str, source: &Option<String>| {
        let package = name.rsplit_once('/').map_or("", |(package, _)| package);
        source.as_deref().is_some_and(|source| {
            MOCK_RUNTIME_SOURCES
                .iter()
                .any(|(directory, files)| *directory == package && files.contains(&source))
        })
    };
    // A multifile facade (`StandardKt`) inherits its parts (`StandardKt__StandardKt`), so a
    // facade with any part compiled from the mock runtime's sources is kept with all of them.
    let facades: BTreeSet<String> = classes
        .iter()
        .filter(|(name, _, source)| from_mock_sources(name, source))
        .filter_map(|(name, _, _)| {
            name.trim_end_matches(".class")
                .split_once("__")
                .map(|(facade, _)| facade.to_string())
        })
        .collect();
    for (name, bytes, source) in &classes {
        let stem = name.trim_end_matches(".class");
        let in_kept_facade = facades.contains(stem)
            || stem
                .split_once("__")
                .is_some_and(|(facade, _)| facades.contains(facade));
        if from_mock_sources(name, source) || in_kept_facade {
            write_runtime_file(directory, name, bytes);
        }
    }
}

/// The class file's `SourceFile` attribute, read straight from its constant pool and attributes.
fn class_source_file(bytes: &[u8]) -> Option<String> {
    let u2 = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]) as usize);
    let u4 = |at: usize| {
        Some(u32::from_be_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]) as usize)
    };
    let count = u2(8)?;
    let mut utf8: Vec<Option<(usize, usize)>> = vec![None; count];
    let mut at = 10;
    let mut index = 1;
    while index < count {
        let tag = *bytes.get(at)?;
        at += 1;
        match tag {
            1 => {
                let length = u2(at)?;
                utf8[index] = Some((at + 2, length));
                at += 2 + length;
            }
            3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => at += 4,
            5 | 6 => {
                at += 8;
                index += 1;
            }
            7 | 8 | 16 | 19 | 20 => at += 2,
            15 => at += 3,
            _ => return None,
        }
        index += 1;
    }
    let text = |index: usize| {
        let (start, length) = utf8.get(index).copied().flatten()?;
        std::str::from_utf8(bytes.get(start..start + length)?)
            .ok()
            .map(str::to_string)
    };
    at += 6;
    at += 2 + 2 * u2(at)?;
    for _ in 0..2 {
        // fields, then methods
        let members = u2(at)?;
        at += 2;
        for _ in 0..members {
            at += 6;
            let attributes = u2(at)?;
            at += 2;
            for _ in 0..attributes {
                at += 6 + u4(at + 2)?;
            }
        }
    }
    let attributes = u2(at)?;
    at += 2;
    for _ in 0..attributes {
        let name = text(u2(at)?)?;
        let length = u4(at + 2)?;
        if name == "SourceFile" {
            return text(u2(at + 6)?);
        }
        at += 6 + length;
    }
    None
}

fn write_runtime_file(directory: &Path, name: &str, bytes: &[u8]) {
    let target = directory.join(name);
    std::fs::create_dir_all(target.parent().expect("runtime directory"))
        .expect("create runtime directory");
    std::fs::write(&target, bytes).expect("write runtime file");
}
