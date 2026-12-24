//! A mutable local captured by a local function is boxed in a `kotlin.jvm.internal.Ref$ObjectRef`
//! cell, and the lifted function's generic `Signature` spells that cell. kotlinc builds the `Ref`
//! classes itself, so a runtime that ships none of them (the compiler's test runtime) compiles
//! such code; krusty must not need the class on the classpath either.
use super::common;
use std::path::PathBuf;

const SOURCE: &str = "package repro\n\
    fun foo(): Int {\n\
    \x20   var s: String? = \"\"\n\
    \x20   fun closure(): Int {\n\
    \x20       if (s == null) {\n\
    \x20           return -1\n\
    \x20       } else {\n\
    \x20           return 0\n\
    \x20       }\n\
    \x20   }\n\
    \x20   return closure()\n\
    }\n";

/// The stdlib's classes without any `kotlin/jvm/internal/Ref$*Ref` holder.
fn stdlib_without_ref_holders() -> PathBuf {
    let stdlib = common::stdlib_jar();
    let directory = common::scratch_dir().expect("scratch directory");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(stdlib).expect("open stdlib"))
        .expect("read stdlib");
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("stdlib entry");
        let name = entry.name().expect("stdlib entry name").into_owned();
        if name.ends_with('/') || name.starts_with("kotlin/jvm/internal/Ref$") {
            continue;
        }
        let target = directory.join(&name);
        std::fs::create_dir_all(target.parent().expect("entry directory"))
            .expect("create directory");
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).expect("read stdlib entry");
        std::fs::write(target, bytes).expect("write stdlib entry");
    }
    directory
}

#[test]
fn a_captured_mutable_local_compiles_without_ref_holder_classes() {
    let classpath = stdlib_without_ref_holders();
    let jdk = common::jdk_modules();
    let report = common::compile_in_process_report(SOURCE, "Main", &[classpath], Some(&jdk));
    assert_eq!(report.diagnostics, Vec::<String>::new());
    assert!(!report.has_errors);
}
