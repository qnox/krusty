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

/// A copy of the library directory `source` whose `$sam$` classes are no longer synthetic.
fn with_plain_sam_wrappers(source: &Path) -> PathBuf {
    let dest = common::scratch_dir().expect("scratch directory");
    copy_with_plain_sam_wrappers(source, &dest);
    dest
}

fn copy_with_plain_sam_wrappers(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create directory");
    for entry in std::fs::read_dir(from).expect("read directory") {
        let entry = entry.expect("directory entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_with_plain_sam_wrappers(&entry.path(), &target);
            continue;
        }
        let mut bytes = std::fs::read(entry.path()).expect("read file");
        if entry.file_name().to_string_lossy().contains("$sam$") {
            let at = access_flags_offset(&bytes);
            let flags = u16::from_be_bytes([bytes[at], bytes[at + 1]]);
            assert_ne!(flags & ACC_SYNTHETIC, 0, "the fixture wrapper is synthetic");
            bytes[at..at + 2].copy_from_slice(&(flags & !ACC_SYNTHETIC).to_be_bytes());
        }
        std::fs::write(target, bytes).expect("write file");
    }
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
    let lib = with_plain_sam_wrappers(&lib);
    let jdk = common::jdk_modules();
    let classpath = [lib.clone(), stdlib.clone()];
    let output = common::compile_and_run_box(MAIN, "Main", &classpath, Some(jdk.as_path()))
        .expect("the call compiles and runs");
    assert_eq!(output, "OK");
    let mut ours = common::compile_in_process(MAIN, "Main", &classpath, Some(jdk.as_path()))
        .expect("the call compiles");
    let mut theirs = reference_classes(&lib, &stdlib);
    ours.sort_by(|a, b| a.0.cmp(&b.0));
    theirs.sort_by(|a, b| a.0.cmp(&b.0));
    let names = |classes: &[(String, Vec<u8>)]| {
        classes
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&theirs),
        [
            "MainKt",
            "MainKt$inlined$sam$i$java_util_function_Supplier$0"
        ],
        "kotlinc copies the wrapper under the calling class"
    );
    assert_eq!(names(&ours), names(&theirs), "the emitted class set");
    // The copied wrapper and the caller that constructs it are kotlinc's, byte for byte.
    for ((name, ours), (_, theirs)) in ours.iter().zip(&theirs) {
        assert_eq!(ours, theirs, "{name} differs from kotlinc's");
    }
}

/// The classes `kotlinc` writes for `MAIN` against `lib`.
fn reference_classes(lib: &Path, stdlib: &Path) -> Vec<(String, Vec<u8>)> {
    let work = common::scratch_dir().expect("scratch directory");
    let source = work.join("Main.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create output");
    std::fs::write(&source, MAIN).expect("write caller");
    let args = vec![
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-no-reflect".to_string(),
        "-classpath".to_string(),
        format!("{}:{}", lib.display(), stdlib.display()),
        source.to_string_lossy().into_owned(),
    ];
    let (code, stderr) = common::kotlinc_compile(&args).expect("reference compiler unavailable");
    assert_eq!(code, 0, "kotlinc rejected the caller: {stderr}");
    let mut classes = Vec::new();
    collect_classes(&output, &output, &mut classes);
    classes
}

fn collect_classes(root: &Path, dir: &Path, classes: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(dir).expect("read output") {
        let path = entry.expect("output entry").path();
        if path.is_dir() {
            collect_classes(root, &path, classes);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("class") {
            let name = path
                .strip_prefix(root)
                .expect("class below output root")
                .with_extension("")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            classes.push((name, std::fs::read(&path).expect("read class")));
        }
    }
}
