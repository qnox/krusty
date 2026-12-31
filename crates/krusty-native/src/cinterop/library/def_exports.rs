//! The C code of a `.def` file as machine code.
//!
//! Kotlin/Native keeps a function the `.def` file's C code defines as LLVM bitcode in the library's
//! `native/cstubs.bc` and binds the Kotlin declaration to a generated wrapper. krusty compiles that
//! code with a C compiler instead, when building the library (never when compiling or linking a
//! program that uses it), into an object whose functions are
//! exported under [`exported_name`], and ships it as a static library in the
//! library's `included/` directory. The Kotlin declarations bind to those exported symbols
//! directly, so a program links them like the functions of any header-declared C library, and the
//! library does not depend on what any bitcode translator supports.

use super::CinteropError;
use crate::NativeTarget;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The name a function the `.def` file defines is exported under: the library's identity, so that
/// two libraries that each define a helper of one name can be linked into one program.
pub(super) fn exported_name(library: &str, function: &str) -> String {
    let library: String = library
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() {
                letter
            } else {
                '_'
            }
        })
        .collect();
    format!("krusty_def_{library}_{function}")
}

/// The C compiler the build uses for `.def` code: `KRUSTY_CINTEROP_CC`, else the first of `clang`,
/// `cc` and `gcc` on the path.
pub(crate) fn c_compiler() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("KRUSTY_CINTEROP_CC") {
        return Some(PathBuf::from(path));
    }
    let path = std::env::var_os("PATH")?;
    ["clang", "cc", "gcc"].iter().find_map(|name| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())
    })
}

/// What compiling the code of one `.def` file takes.
pub(super) struct Section<'a> {
    pub(super) compiler: &'a Path,
    pub(super) target: NativeTarget,
    /// `-I` directories, then the sysroot's headers.
    pub(super) include_dirs: Vec<PathBuf>,
    pub(super) system_dirs: Vec<PathBuf>,
    /// `#define` (`Some(value)`) and `#undef` lines of the `.def` file's `compilerOpts`.
    pub(super) macros: Vec<(String, Option<String>)>,
    /// The library's `unique_name`.
    pub(super) library: &'a str,
    pub(super) headers: &'a [String],
    pub(super) code: &'a str,
}

/// The object of `section` exporting every function of `names`, as an `ar` archive member list.
pub(super) fn compile(section: &Section<'_>, names: &[&str]) -> Result<Vec<u8>, CinteropError> {
    let mut source = String::new();
    for header in section.headers {
        source.push_str(&format!("#include <{header}>\n"));
    }
    source.push_str(section.code);
    source.push('\n');
    for name in names {
        source.push_str(&format!(
            "extern __typeof__({name}) {} __attribute__((alias(\"{name}\")));\n",
            exported_name(section.library, name)
        ));
    }
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let scratch = std::env::temp_dir().join(format!(
        "krusty-def-code-{}-{}",
        std::process::id(),
        RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|error| failed(&scratch, error))?;
    let result = run(section, &source, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

fn run(section: &Section<'_>, source: &str, scratch: &Path) -> Result<Vec<u8>, CinteropError> {
    let input = scratch.join("def.c");
    let output = scratch.join("def.o");
    std::fs::write(&input, source).map_err(|error| failed(&input, error))?;
    let mut command = Command::new(section.compiler);
    // Position-independent code that needs only the relocations krusty's linker applies: a
    // variable the code defines is reached pc-relative, not through the GOT. One section per
    // function lets the linker leave out what a program never reaches.
    command
        .args([
            "-c",
            "-O1",
            "-fPIE",
            "-ffunction-sections",
            "-fdata-sections",
            "-w",
            "-o",
        ])
        .arg(&output);
    // Only clang can be told its target, so only clang builds for a target other than the host's;
    // another compiler would ship an object of the host's architecture without a word.
    if section
        .compiler
        .file_name()
        .is_some_and(|name| name.to_string_lossy().contains("clang"))
    {
        // Data the program defines elsewhere is reached pc-relative too: a GOT load needs a
        // relocation krusty's static linker does not apply.
        command
            .arg(format!("--target={}", section.target.triple()))
            .arg("-fdirect-access-external-data");
    } else if NativeTarget::host() != Some(section.target) {
        return Err(CinteropError(format!(
            "the C compiler {} cannot build for {}: building a library for a target other than \
             this host's needs clang",
            section.compiler.display(),
            section.target.triple()
        )));
    }
    for dir in &section.include_dirs {
        command.arg("-I").arg(dir);
    }
    // Only the compiler's own headers and the target's sysroot are searched, never the host's: a
    // host `/usr/include` reached through the compiler's `include_next` would mix two C libraries.
    if !section.system_dirs.is_empty() {
        command.arg("-nostdinc");
        if let Some(builtin) = compiler_headers(section.compiler) {
            command.arg("-isystem").arg(builtin);
        }
    }
    for dir in &section.system_dirs {
        command.arg("-isystem").arg(dir);
    }
    for (name, value) in &section.macros {
        match value {
            Some(value) => command.arg(format!("-D{name}={value}")),
            None => command.arg(format!("-U{name}")),
        };
    }
    command.arg(&input);
    let made = command.output().map_err(|error| {
        CinteropError(format!(
            "cannot run the C compiler {}: {error}",
            section.compiler.display()
        ))
    })?;
    if !made.status.success() {
        return Err(CinteropError(format!(
            "the C compiler {} rejects the code of the .def file:\n{}",
            section.compiler.display(),
            String::from_utf8_lossy(&made.stderr)
        )));
    }
    let object = std::fs::read(&output).map_err(|error| failed(&output, error))?;
    Ok(archive("def.o", &object))
}

/// The directory of the compiler's own headers (`stddef.h`, `limits.h`, ...): clang's resource
/// directory, or what gcc names `include`.
fn compiler_headers(compiler: &Path) -> Option<PathBuf> {
    let ask = |flag: &str| {
        let output = Command::new(compiler).arg(flag).output().ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        let line = text.lines().next()?.trim();
        (!line.is_empty()).then(|| PathBuf::from(line))
    };
    ask("-print-resource-dir")
        .map(|dir| dir.join("include"))
        .filter(|dir| dir.is_dir())
        .or_else(|| ask("-print-file-name=include").filter(|dir| dir.is_dir()))
}

fn failed(path: &Path, error: std::io::Error) -> CinteropError {
    CinteropError(format!("{}: {error}", path.display()))
}

/// A GNU `ar` archive holding `object` as its one member, which is what Kotlin/Native links from a
/// library's `included/` directory.
fn archive(member: &str, object: &[u8]) -> Vec<u8> {
    let mut bytes = b"!<arch>\n".to_vec();
    let name = format!("{member}/");
    bytes.extend(
        format!(
            "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
            0,
            0,
            0,
            "100644",
            object.len()
        )
        .bytes(),
    );
    bytes.extend_from_slice(object);
    if object.len() % 2 == 1 {
        bytes.push(b'\n');
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arch, Os};

    #[test]
    fn a_compiler_that_cannot_be_told_its_target_builds_only_for_the_hosts_own() {
        let host = NativeTarget::host().expect("a host target");
        let other = if host.arch == Arch::Aarch64 {
            NativeTarget::new(Arch::X86_64, Os::Linux)
        } else {
            NativeTarget::new(Arch::Aarch64, Os::Linux)
        };
        let error = compile(
            &Section {
                compiler: Path::new("/usr/bin/cc"),
                target: other,
                include_dirs: Vec::new(),
                system_dirs: Vec::new(),
                macros: Vec::new(),
                library: "lib",
                headers: &[],
                code: "int f(void) { return 1; }",
            },
            &["f"],
        )
        .expect_err("cc cannot build for another target");
        assert_eq!(
            error.to_string(),
            format!(
                "the C compiler /usr/bin/cc cannot build for {}: building a library for a target \
                 other than this host's needs clang",
                other.triple()
            )
        );
    }

    #[test]
    fn two_libraries_export_a_helper_of_one_name_under_different_symbols() {
        assert_eq!(
            exported_name("first.lib", "helper"),
            "krusty_def_first_lib_helper"
        );
        assert_eq!(
            exported_name("second", "helper"),
            "krusty_def_second_helper"
        );
    }
}
