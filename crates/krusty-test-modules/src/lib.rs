//! Declares an integration-test target's modules from the files in its package's `tests/` directory.
//!
//! A hand-kept `mod` list makes every pull request that adds a test edit the same file, so parallel
//! pull requests conflict on it, and a file whose declaration is lost compiles nowhere and never runs.
//! `declare_test_modules!("_e2e.rs")` instead declares one module per `tests/*_e2e.rs` file, named after
//! the file stem, in file-name order. `declare_test_modules!("kotlin_box_conformance/*.rs")` does the same
//! for every `.rs` file in a subdirectory of `tests/` that a root-level test file owns.
//!
//! Cargo records the files rustc read, not the directory listing, so adding or removing a file does not
//! by itself rebuild the target. The macro therefore also emits a test that lists the directory again at
//! run time and fails when the compiled module set is out of date. A discovered file that declares
//! another suffixed file as its child is a compile error, since that file would be declared twice.

use proc_macro::TokenStream;
use std::path::{Path, PathBuf};

/// Declares `#[path = "<tests>/<stem><suffix>"] mod <stem><suffix-stem>;` for every file in the calling
/// package's `tests/` directory (or the `tests/<dir>/` subdirectory a `"<dir>/*<suffix>"` argument
/// names) whose name ends with the given suffix, plus a currency test.
#[proc_macro]
pub fn declare_test_modules(input: TokenStream) -> TokenStream {
    let Some((subdir, suffix)) = string_literal(&input).as_deref().and_then(parse_spec) else {
        return compile_error(
            "expected a file-name suffix such as \"_e2e.rs\", or a subdirectory pattern such as \"dir/*.rs\"",
        );
    };
    let tests_dir = match std::env::var_os("CARGO_MANIFEST_DIR") {
        Some(manifest_dir) => PathBuf::from(manifest_dir).join("tests"),
        None => return compile_error("CARGO_MANIFEST_DIR is not set; run through cargo"),
    };
    let dir = if subdir.is_empty() {
        tests_dir.clone()
    } else {
        tests_dir.join(&subdir)
    };
    let files = match suffixed_files(&dir, &suffix) {
        Ok(files) => files,
        Err(error) => {
            return compile_error(&format!("cannot list {}: {error}", dir.display()));
        }
    };

    for file in &files {
        let source = match std::fs::read_to_string(dir.join(file)) {
            Ok(source) => source,
            Err(error) => {
                return compile_error(&format!(
                    "cannot read {}: {error}",
                    dir.join(file).display()
                ))
            }
        };
        let declares_a_discovered_file = |name: &str| {
            if subdir.is_empty() {
                name.ends_with(&suffix)
            } else {
                files.iter().any(|candidate| candidate == name)
            }
        };
        if let Some(child) = declared_child(&source, declares_a_discovered_file) {
            return compile_error(&format!(
                "{}/{file} declares {child} as a child module, so it would also be declared at the \
                 root; delete that declaration, or move the file to a directory without the `{suffix}` suffix",
                dir.display()
            ));
        }
    }

    if !subdir.is_empty() {
        // The root file `tests/<subdir>.rs` owns the directory: a module it declares by hand for a
        // discovered file would be declared twice, so name the line to delete instead of leaving
        // the compiler's duplicate-module error.
        let owner = tests_dir.join(format!("{subdir}.rs"));
        if let Some(path) = std::fs::read_to_string(&owner)
            .ok()
            .and_then(|source| hand_declared_file(&source, &subdir, &files))
        {
            return compile_error(&format!(
                "{} declares `{path}` by hand, but declare_test_modules! already finds every file of \
                 `tests/{subdir}/`; remove the hand-written `mod` line (and its `#[path]`), the macro \
                 declares that file",
                owner.display()
            ));
        }
    }

    let mut out = String::new();
    // Relative to tests/, the directory of the invoking target root, so diagnostics keep the
    // `tests/<file>` paths that clippy-baseline.tsv is keyed by.
    for file in &files {
        let path = if subdir.is_empty() {
            file.clone()
        } else {
            format!("{subdir}/{file}")
        };
        out.push_str(&format!(
            "#[path = {path:?}] mod {};\n",
            &file[..file.len() - ".rs".len()]
        ));
    }
    out.push_str(&currency_test(&subdir, &suffix, &files));
    out.parse()
        .expect("generated module declarations are valid Rust")
}

/// The subdirectory of `tests/` (empty for `tests/` itself) and the file-name suffix a macro
/// argument names: `"_e2e.rs"` or `"dir/*.rs"`.
fn parse_spec(spec: &str) -> Option<(String, String)> {
    let (subdir, suffix) = match spec.rsplit_once('/') {
        Some((subdir, pattern)) if !subdir.is_empty() => (subdir, pattern.strip_prefix('*')?),
        Some(_) => return None,
        None => ("", spec),
    };
    // A suffix at the top of `tests/` must name more than the extension, or it would claim every file.
    let shortest = if subdir.is_empty() { 4 } else { 3 };
    (suffix.ends_with(".rs") && suffix.len() >= shortest)
        .then(|| (subdir.to_owned(), suffix.to_owned()))
}

/// The sorted names of the files in `dir` that end with `suffix`.
fn suffixed_files(dir: &Path, suffix: &str) -> std::io::Result<Vec<String>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.ends_with(suffix) {
            files.push(name);
        }
    }
    files.sort();
    Ok(files)
}

/// The first `#[path = "…"]` module in `source` whose file name `declares_discovered_file` accepts.
fn declared_child<'a>(source: &'a str, is_discovered: impl Fn(&str) -> bool) -> Option<&'a str> {
    source.lines().find_map(|line| {
        let path = line
            .trim_start()
            .strip_prefix("#[path")?
            .trim_start()
            .strip_prefix('=')?
            .trim_start()
            .strip_prefix('"')?;
        let path = &path[..path.find('"')?];
        is_discovered(path.rsplit('/').next()?).then_some(path)
    })
}

/// The first `#[path = "<subdir>/<file>"]` line of the owning root file `source` for one of `files`.
fn hand_declared_file(source: &str, subdir: &str, files: &[String]) -> Option<String> {
    declared_child(source, |name| files.iter().any(|file| file == name))
        .filter(|path| {
            path.strip_prefix(subdir)
                .is_some_and(|rest| rest.starts_with('/'))
        })
        .map(str::to_owned)
}

/// A test that lists `dir` again when it runs and compares it with the modules compiled in.
/// The test that the declared modules are the files the directory holds now. The directory is found
/// when the test runs, from the working directory and then the executable: a binary built on one
/// machine and run on another would otherwise look for the build machine's path.
fn currency_test(subdir: &str, suffix: &str, files: &[String]) -> String {
    let marker = files.first().map_or("", String::as_str);
    format!(
        r#"
#[test]
fn declared_test_modules_match_the_tests_directory() {{
    const COMPILED: &[&str] = &{files:?};
    let holds_tests = |root: &::std::path::Path| {{
        root.join("tests").join({subdir:?}).join({marker:?}).exists()
    }};
    let from_directory = ::std::env::current_dir().ok().and_then(|here| {{
        here.ancestors().find(|root| holds_tests(root)).map(|root| root.to_path_buf())
    }});
    let root = from_directory
        .or_else(|| {{
            let exe = ::std::env::current_exe().ok()?;
            exe.ancestors().find(|root| holds_tests(root)).map(|root| root.to_path_buf())
        }})
        .expect("a checkout holding the tests directory");
    let dir = root.join("tests").join({subdir:?});
    let dir = dir.as_path();
    let mut present: ::std::vec::Vec<::std::string::String> = ::std::fs::read_dir(dir)
        .expect("list the tests directory")
        .map(|entry| entry.expect("read a tests directory entry"))
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with({suffix:?}))
        .collect();
    present.sort();
    assert_eq!(
        present, COMPILED,
        "{{}} gained or lost a `*{{}}` file since this target was compiled; Cargo does not track the \
         directory listing, so touch the target's root file and rebuild",
        dir.display(),
        {suffix:?},
    );
}}
"#,
    )
}

fn string_literal(input: &TokenStream) -> Option<String> {
    let mut tokens = input.clone().into_iter();
    let literal = tokens.next()?.to_string();
    if tokens.next().is_some() {
        return None;
    }
    literal
        .strip_prefix('"')?
        .strip_suffix('"')
        .filter(|body| !body.contains(['\\', '"']))
        .map(str::to_owned)
}

fn compile_error(message: &str) -> TokenStream {
    format!("::core::compile_error!({message:?});")
        .parse()
        .expect("compile_error! invocation is valid Rust")
}

#[cfg(test)]
mod tests {
    use super::{declared_child, hand_declared_file, parse_spec};

    #[test]
    fn a_hand_written_module_for_a_discovered_file_is_named() {
        let files = ["a.rs".to_owned()];
        let source = "#[path = \"dir/a.rs\"]\nmod a;\n#[path = \"other/a.rs\"]\nmod b;\n";
        assert_eq!(
            hand_declared_file(source, "dir", &files),
            Some("dir/a.rs".to_owned())
        );
        assert_eq!(hand_declared_file(source, "other", &files), None);
        assert_eq!(hand_declared_file("mod a;\n", "dir", &files), None);
    }

    #[test]
    fn a_bare_suffix_names_the_tests_directory() {
        assert_eq!(
            parse_spec("_e2e.rs"),
            Some((String::new(), "_e2e.rs".to_owned()))
        );
    }

    #[test]
    fn a_directory_pattern_names_a_subdirectory_of_tests() {
        assert_eq!(
            parse_spec("kotlin_box_native_conformance/*.rs"),
            Some(("kotlin_box_native_conformance".to_owned(), ".rs".to_owned()))
        );
    }

    #[test]
    fn a_malformed_argument_is_refused() {
        for spec in ["", ".rs", "e2e", "dir/.rs", "dir/*", "/*.rs", "dir/x*.rs"] {
            assert_eq!(parse_spec(spec), None, "{spec:?}");
        }
    }

    #[test]
    fn a_declared_discovered_file_is_named() {
        let source = "mod x;\n    #[path = \"dir/a.rs\"]\nmod a;\n";
        assert_eq!(
            declared_child(source, |name| name == "a.rs"),
            Some("dir/a.rs")
        );
        assert_eq!(declared_child(source, |name| name == "b.rs"), None);
    }
}
