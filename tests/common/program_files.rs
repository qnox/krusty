//! Sections of shared multi-file programs, for the e2e guards that retain one of their files.

/// The text of the `// FILE: <file>` section of a shared multi-file `program`, expanded for the
/// JVM. Anything before the first marker (the program's explanatory header) belongs to no file.
pub fn program_file(program: &str, file: &str) -> String {
    let expanded = crate::common_core::portable_sources::for_jvm(program);
    let mut section = String::new();
    let mut inside = false;
    for line in expanded.split_inclusive('\n') {
        if let Some(name) = line.strip_prefix("// FILE: ") {
            inside = name.trim_end() == file;
            continue;
        }
        if inside {
            section.push_str(line);
        }
    }
    assert!(
        !section.is_empty(),
        "no `// FILE: {file}` section in the program"
    );
    section
}
