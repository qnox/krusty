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

#[test]
fn a_legacy_metadata_object_regenerates_without_extra_flags() {
    let Some(lib) = common::compile_lib_ref("legacy_xi_object", LIB) else {
        return;
    };
    let lib = with_legacy_extra_flags(&lib);
    let classpath = [lib, common::stdlib_jar()];
    let jdk = common::jdk_modules();
    let output = common::compile_and_run_box(MAIN, "Main", &classpath, Some(jdk.as_path()))
        .expect("the call compiles and runs");
    assert_eq!(output, "OK");
}
