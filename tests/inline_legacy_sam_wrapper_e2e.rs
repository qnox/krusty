//! An inline function from a library compiled by an older Kotlin release constructs a SAM
//! wrapper (`$sam$i$…`) that is a plain public class: not `ACC_SYNTHETIC`, with no `InnerClasses`
//! or `EnclosingMethod` attribute (junit's `assertThrows` with a message is one). The caller
//! copies it as `<caller>$inlined$sam$i$…`, as it copies a modern wrapper, rather than
//! regenerating it as a numbered anonymous object.
//!
//! PLATFORM-SPECIFIC: the fixture is a JVM class file whose access flags are rewritten to the older
//! release's, which no single portable Kotlin program can express.

use super::common;
use std::path::{Path, PathBuf};

const LIB: &str = "package lib\n\
    inline fun supply(noinline f: () -> String): java.util.function.Supplier<String> =\n\
        java.util.function.Supplier(f)\n";

const MAIN: &str = "fun box(): String = lib.supply { \"OK\" }.get()\n";

const ACC_SYNTHETIC: u16 = 0x1000;

/// The offset of a class file's `access_flags`, which follows its constant pool.
fn access_flags_offset(class: &[u8]) -> usize {
    let count = u16::from_be_bytes([class[8], class[9]]) as usize;
    let mut at = 10;
    let mut index = 1;
    while index < count {
        let (size, slots) = match class[at] {
            1 => (
                3 + u16::from_be_bytes([class[at + 1], class[at + 2]]) as usize,
                1,
            ),
            3 | 4 | 9 | 10 | 11 | 12 | 17 | 18 => (5, 1),
            5 | 6 => (9, 2),
            7 | 8 | 16 | 19 | 20 => (3, 1),
            15 => (4, 1),
            tag => panic!("unknown constant pool tag {tag}"),
        };
        at += size;
        index += slots;
    }
    at
}

/// A copy of `source` whose `$sam$` classes are no longer synthetic.
fn with_plain_sam_wrappers(source: &Path) -> PathBuf {
    let dest = common::scratch_dir().expect("scratch directory");
    let package = dest.join("lib");
    std::fs::create_dir_all(&package).expect("create package directory");
    for entry in std::fs::read_dir(source).expect("read directory") {
        let entry = entry.expect("directory entry");
        if !entry.file_type().expect("file type").is_file() {
            continue;
        }
        let mut bytes = std::fs::read(entry.path()).expect("read class file");
        if entry.file_name().to_string_lossy().contains("$sam$") {
            let at = access_flags_offset(&bytes);
            let flags = u16::from_be_bytes([bytes[at], bytes[at + 1]]);
            assert_ne!(flags & ACC_SYNTHETIC, 0, "the fixture wrapper is synthetic");
            bytes[at..at + 2].copy_from_slice(&(flags & !ACC_SYNTHETIC).to_be_bytes());
        }
        std::fs::write(package.join(entry.file_name()), bytes).expect("write class file");
    }
    dest
}

#[test]
fn a_plain_public_sam_wrapper_is_copied_under_the_calling_class() {
    let work = common::scratch_dir().expect("scratch directory");
    let source = work.join("Lib.kt");
    let lib = work.join("lib");
    std::fs::create_dir_all(&lib).expect("create library directory");
    std::fs::write(&source, LIB).expect("write library");
    let stdlib = common::stdlib_jar();
    let compiled = std::process::Command::new(common::krusty_binary())
        .args(["-d", lib.to_str().expect("UTF-8 output"), "-no-reflect"])
        .arg("-Xsam-conversions=class")
        .args(["-classpath", stdlib.to_str().expect("UTF-8 stdlib")])
        .arg(&source)
        .output()
        .expect("run krusty CLI");
    assert!(
        compiled.status.success(),
        "krusty rejected the library: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let wrappers = lib.join("lib");
    let lib = with_plain_sam_wrappers(&wrappers);
    let classpath = [lib, stdlib];
    let jdk = common::jdk_modules();
    let classes = common::compile_in_process(MAIN, "Main", &classpath, Some(jdk.as_path()))
        .expect("the call compiles");
    let mut names: Vec<&str> = classes.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "MainKt",
            "MainKt$inlined$sam$i$java_util_function_Supplier$0"
        ]
    );
}
