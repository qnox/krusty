//! An inline function from a library compiled before `@Metadata` carried the public-ABI flag
//! (`xi=128` and nothing else, as in older Kotlin releases) allocates an anonymous object. The
//! caller regenerates that object as a `$$inlined$` class; a call site outside a public inline
//! function clears the flag, and kotlinc then writes the copy's `@Metadata` with no `xi` at all.
//! The regeneration must succeed instead of rejecting the call.
//!
//! PLATFORM-SPECIFIC: the fixture is a JVM class file whose `xi` is rewritten to the legacy value,
//! which no single portable Kotlin program can express.

use super::common;
use std::path::{Path, PathBuf};

const LIB: &str = "package lib\n\
    inline fun task(crossinline body: () -> String): Runnable = object : Runnable {\n\
        override fun run() { sink = body() }\n\
    }\n\
    var sink = \"\"\n";

const MAIN: &str = "import lib.*\n\
    fun box(): String {\n\
        task { \"OK\" }.run()\n\
        return sink\n\
    }\n";

/// A copy of `source` whose class files carry `xi=128` where they carried `xi=176`.
fn with_legacy_extra_flags(source: &Path) -> PathBuf {
    let dest = common::scratch_dir().expect("scratch directory");
    copy_patched(source, &dest);
    dest
}

fn copy_patched(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create directory");
    for entry in std::fs::read_dir(from).expect("read directory") {
        let entry = entry.expect("directory entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_patched(&entry.path(), &target);
            continue;
        }
        let mut bytes = std::fs::read(entry.path()).expect("read class file");
        // `CONSTANT_Integer 176`: the only place `xi` is stored.
        let wide = [3u8, 0, 0, 0, 176];
        let mut patched = 0;
        for at in 0..bytes.len().saturating_sub(wide.len()) {
            if bytes[at..at + wide.len()] == wide {
                bytes[at + 4] = 128;
                patched += 1;
            }
        }
        if entry.file_name().to_string_lossy().contains('$') {
            assert_eq!(patched, 1, "the anonymous object carries one xi constant");
        }
        std::fs::write(target, bytes).expect("write class file");
    }
}

/// The classes `kotlinc` writes for `MAIN` against `lib`, by internal name.
fn reference_classes(lib: &Path, stdlib: &Path) -> Vec<(String, Vec<u8>)> {
    let work = common::scratch_dir().expect("scratch directory");
    let source = work.join("Main.kt");
    let output = work.join("out");
    std::fs::create_dir_all(&output).expect("create output");
    std::fs::write(&source, MAIN).expect("write caller");
    let classpath = format!("{}:{}", lib.display(), stdlib.display());
    let args = vec![
        "-d".to_string(),
        output.to_string_lossy().into_owned(),
        "-nowarn".to_string(),
        "-no-reflect".to_string(),
        "-classpath".to_string(),
        classpath,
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

#[test]
fn a_legacy_metadata_object_regenerates_without_extra_flags() {
    let Some(lib) = common::compile_lib_ref("legacy_xi_object", LIB) else {
        return;
    };
    let lib = with_legacy_extra_flags(&lib);
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let classpath = [lib.clone(), stdlib.clone()];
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
    assert_eq!(names(&ours), names(&theirs), "the emitted class set");
    // The regenerated object's `@Metadata` has no `xi` once the call site clears the public-ABI
    // flag, byte for byte as kotlinc writes it.
    for ((name, ours), (_, theirs)) in ours.iter().zip(&theirs) {
        assert_eq!(ours, theirs, "{name} differs from kotlinc's");
    }
}
