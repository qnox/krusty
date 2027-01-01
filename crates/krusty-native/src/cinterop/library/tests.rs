//! Interop libraries built from the headers in `testdata`, compared with what Kotlin/Native 2.4.21's
//! `cinterop -Xccall-mode direct -no-default-libs` writes for the same `.def` file and headers.
//!
//! Each `<case>.expected` is the reference library rendered by [`render_library`]: its layout, its
//! manifest, its module header, and every package fragment as [`render_fragment`] prints it, so a
//! difference names the declaration and field that differ.

use std::path::{Path, PathBuf};

use super::super::def_file::DefFile;
use super::super::preprocessor::IncludeDir;
use super::{interop_library, DefCode, InteropRequest};
use crate::{Arch, NativeTarget, Os};
use krusty::klib::write::KlibStamp;
use krusty::kotlin_version::{KotlinVersion, QuirkFixes};
use krusty::language_version::LanguageVersion;
use krusty::metadata::decode::Pb;
use krusty::metadata::fragment_text::render_fragment;

const HEADERS: &[(&str, &str)] = &[
    ("base.h", include_str!("testdata/base.h")),
    ("dependent.h", include_str!("testdata/dependent.h")),
    ("basics.h", include_str!("testdata/basics.h")),
    ("defcode.h", include_str!("testdata/defcode.h")),
    ("enumconstants.h", include_str!("testdata/enumconstants.h")),
    ("floatmacros.h", include_str!("testdata/floatmacros.h")),
    ("exclusions.h", include_str!("testdata/exclusions.h")),
    (
        "globalcollision.h",
        include_str!("testdata/globalcollision.h"),
    ),
    (
        "externredeclared.h",
        include_str!("testdata/externredeclared.h"),
    ),
    ("layouts.h", include_str!("testdata/layouts.h")),
    ("types.h", include_str!("testdata/types.h")),
    ("unmarked.h", include_str!("testdata/unmarked.h")),
];

/// The library a `.def` file describes, built for x86-64 Linux and written below a fresh
/// directory named after it.
fn build(name: &str, def: &str) -> PathBuf {
    build_depending_on(name, def, &[])
}

/// [`build`] of a library whose `.def` file `depends` on the libraries at `libraries`.
fn build_depending_on(name: &str, def: &str, libraries: &[&Path]) -> PathBuf {
    build_fixing(name, def, libraries, QuirkFixes::NONE)
}

/// [`build_depending_on`] reproducing kotlinc-native's cinterop but for the quirks `fixes` names.
fn build_fixing(name: &str, def: &str, libraries: &[&Path], fixes: QuirkFixes) -> PathBuf {
    build_annotated(name, def, libraries, fixes, true)
}

/// [`build_fixing`] of a library that carries `@ExperimentalForeignApi` only when
/// `experimental_annotation` is set, as `-Xdisable-experimental-annotation` leaves it.
fn build_annotated(
    name: &str,
    def: &str,
    libraries: &[&Path],
    fixes: QuirkFixes,
    experimental_annotation: bool,
) -> PathBuf {
    try_build_with(
        name,
        def,
        libraries,
        fixes,
        DefCode::Skip,
        experimental_annotation,
    )
    .expect("builds the library")
}

/// [`build_fixing`] with the C code of the `.def` file treated as `def_code` says, and the
/// refusal of a build that cannot proceed.
fn try_build(
    name: &str,
    def: &str,
    libraries: &[&Path],
    fixes: QuirkFixes,
    def_code: DefCode,
) -> Result<PathBuf, super::CinteropError> {
    try_build_with(name, def, libraries, fixes, def_code, true)
}

fn try_build_with(
    name: &str,
    def: &str,
    libraries: &[&Path],
    fixes: QuirkFixes,
    def_code: DefCode,
    experimental_annotation: bool,
) -> Result<PathBuf, super::CinteropError> {
    let def = DefFile::parse(def);
    let depends = def
        .list("depends", "linux", "linux_x64")
        .expect("a depends list");
    let libraries: Vec<PathBuf> = libraries
        .iter()
        .map(|library| library.to_path_buf())
        .collect();
    let writer = interop_library(InteropRequest {
        def: &def,
        unique_name: name,
        default_package: name,
        target: NativeTarget::new(Arch::X86_64, Os::Linux),
        system_dirs: vec![IncludeDir::Builtin(HEADERS)],
        sysroot: None,
        stamp: KlibStamp::new(KotlinVersion::V2_4_21, LanguageVersion::V2_4),
        extra_headers: Vec::new(),
        extra_compiler_options: Vec::new(),
        fixes,
        dependencies: super::super::tool::dependencies(&depends, &libraries)
            .expect("reads the dependencies"),
        experimental_annotation,
        def_code,
    })?;
    let root = std::env::temp_dir().join(format!("cinterop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    writer.write_directory(&root).expect("writes the library");
    Ok(root)
}

/// Every directory and file of the library at `root`, in path order, with the manifest and
/// module header decoded and each fragment rendered.
fn render_library(root: &Path) -> String {
    let mut paths = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("a library directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path.clone());
            }
            paths.push(path);
        }
    }
    paths.sort();
    let mut out = String::new();
    for path in paths {
        let relative = path
            .strip_prefix(root)
            .expect("below the root")
            .to_string_lossy()
            .into_owned();
        if path.is_dir() {
            out.push_str(&format!("{relative}/\n"));
            continue;
        }
        let bytes = std::fs::read(&path).expect("a library file");
        out.push_str(&format!("=== {relative}\n"));
        if relative.ends_with("manifest") {
            out.push_str(&String::from_utf8(bytes).expect("a UTF-8 manifest"));
        } else if relative.ends_with("module") {
            out.push_str(&render_module(&bytes));
        } else {
            out.push_str(&render_fragment(&bytes));
        }
    }
    out
}

/// The module header's name and package lists.
fn render_module(bytes: &[u8]) -> String {
    let mut cursor = Pb::new(bytes);
    let mut out = String::new();
    while !cursor.at_end() {
        let tag = cursor.varint().expect("a field tag");
        assert_eq!(tag & 7, 2, "the module header holds only strings");
        let length = cursor.varint().expect("a length") as usize;
        let text = String::from_utf8_lossy(cursor.bytes(length).expect("the string")).into_owned();
        let field = match tag >> 3 {
            1 => "module_name",
            7 => "package",
            8 => "empty_package",
            other => panic!("module header field {other}"),
        };
        out.push_str(&format!("{field}: {text}\n"));
    }
    out
}

fn assert_matches_reference(name: &str, def: &str, expected: &str) {
    assert_rendering_matches(name, build(name, def), expected);
}

fn assert_rendering_matches(name: &str, root: PathBuf, expected: &str) {
    let actual = render_library(&root);
    std::fs::remove_dir_all(&root).expect("removes the library");
    if actual != expected {
        let dump = std::env::temp_dir().join(format!("cinterop-{name}.actual"));
        std::fs::write(&dump, &actual).expect("writes the rendering");
        panic!(
            "the `{name}` library differs from the reference; krusty's is in {}",
            dump.display()
        );
    }
}

/// A function a header defines `extern inline` has a symbol the C library defines, which
/// `cinterop -Xccall-mode direct` does not say: unless the build reproduces kotlinc-native, the
/// function is callable by that symbol, and a `static inline` one stays without one.
#[test]
fn an_extern_inline_function_is_callable_unless_kotlinc_native_is_reproduced() {
    let direct = |name: &str, fixes: QuirkFixes, function: &str| {
        let root = build_fixing(name, include_str!("testdata/layouts.def"), &[], fixes);
        let rendered = render_library(&root);
        std::fs::remove_dir_all(&root).expect("removes the library");
        let entry = rendered
            .split("  function {\n")
            .find(|entry| entry.starts_with(&format!("    name: {function}\n")))
            .unwrap_or_else(|| panic!("the library declares {function}"))
            .lines()
            .find(|line| line.contains("CCall.Direct"))
            .unwrap_or_else(|| panic!("{function} is bound by a direct call"))
            .trim()
            .to_owned();
        entry
    };
    let symbol = |name: &str| {
        format!("annotation: @kotlinx/cinterop/internal/CCall.Direct(name = string(\"{name}\"))")
    };
    let uncallable = |name: &str| {
        symbol(&format!(
            "{name} unsupported: function is defined in a header file"
        ))
    };
    let fixed = QuirkFixes::contract();
    assert_eq!(
        direct("externfixed", fixed, "extern_inline_helper"),
        symbol("extern_inline_helper")
    );
    assert_eq!(
        direct("externreproduced", QuirkFixes::NONE, "extern_inline_helper"),
        uncallable("extern_inline_helper")
    );
    // A declaration without a storage class before the `extern inline` definition is the same
    // externally linked function.
    let redeclared = |fixes: QuirkFixes| {
        let root = build_fixing(
            "redeclared",
            "headers = externredeclared.h\npackage = redeclared\n",
            &[],
            fixes,
        );
        let rendered = render_library(&root);
        std::fs::remove_dir_all(&root).expect("removes the library");
        rendered.contains("CCall.Direct(name = string(\"redeclared_helper\"))")
    };
    assert!(redeclared(fixed));
    assert!(!redeclared(QuirkFixes::NONE));
    assert_eq!(
        direct("staticfixed", fixed, "inline_helper"),
        uncallable("inline_helper")
    );
}

#[test]
fn building_a_library_whose_def_code_defines_functions_without_a_compiler_says_what_to_install() {
    let error = try_build(
        "nocompiler",
        include_str!("testdata/defcode.def"),
        &[],
        QuirkFixes::NONE,
        DefCode::Compile(None),
    )
    .expect_err("a library with C code needs a compiler to build");
    let message = error.to_string();
    let (functions, rest) = message
        .strip_prefix("the .def file defines functions in C (")
        .and_then(|text| text.split_once("), and building the library needs a C compiler: "))
        .expect("names the functions and the need");
    assert!(!functions.is_empty());
    assert_eq!(
        rest,
        "install clang (or gcc, for the host's own target) or set KRUSTY_CINTEROP_CC. A program \
         that uses the built library needs none"
    );
}

#[test]
fn skipping_the_def_code_builds_the_library_without_a_compiler() {
    let root = try_build(
        "skipcode",
        include_str!("testdata/defcode.def"),
        &[],
        QuirkFixes::NONE,
        DefCode::Skip,
    )
    .expect("a library built without its C code needs no compiler");
    std::fs::remove_dir_all(root).expect("removes the library");
}

#[test]
fn structs_enums_typedefs_functions_globals_and_macros() {
    assert_matches_reference(
        "basics",
        include_str!("testdata/basics.def"),
        include_str!("testdata/basics.expected"),
    );
}

#[test]
fn type_mapping_struct_spelling_and_constant_expressions() {
    assert_matches_reference(
        "types",
        include_str!("testdata/types.def"),
        include_str!("testdata/types.expected"),
    );
}

#[test]
fn def_file_code_asm_labels_bitfield_enums_and_name_clashes() {
    assert_matches_reference(
        "defcode",
        include_str!("testdata/defcode.def"),
        include_str!("testdata/defcode.expected"),
    );
}

#[test]
fn layouts_anonymous_members_enum_styles_and_wrapped_macros() {
    assert_matches_reference(
        "layouts",
        include_str!("testdata/layouts.def"),
        include_str!("testdata/layouts.expected"),
    );
}

#[test]
fn builtin_floating_macros_are_expression_properties() {
    assert_matches_reference(
        "floatmacros",
        include_str!("testdata/floatmacros.def"),
        include_str!("testdata/floatmacros.expected"),
    );
}

#[test]
fn an_enumerator_a_macro_also_names_is_the_macros_property() {
    assert_matches_reference(
        "enumconstants",
        include_str!("testdata/enumconstants.def"),
        include_str!("testdata/enumconstants.expected"),
    );
}

#[test]
fn exclusions_and_properties_that_share_a_class_name() {
    assert_matches_reference(
        "exclusions",
        include_str!("testdata/exclusions.def"),
        include_str!("testdata/exclusions.expected"),
    );
}

#[test]
fn a_global_beside_a_struct_and_a_global_spelled_like_its_renamed_name() {
    assert_matches_reference(
        "globalcollision",
        include_str!("testdata/globalcollision.def"),
        include_str!("testdata/globalcollision.expected"),
    );
}

#[test]
fn a_type_of_a_dependencys_header_is_that_librarys_declaration() {
    let base = build("base", include_str!("testdata/base.def"));
    let root = build_depending_on(
        "dependent",
        include_str!("testdata/dependent.def"),
        &[&base],
    );
    std::fs::remove_dir_all(&base).expect("removes the dependency");
    assert_rendering_matches(
        "dependent",
        root,
        include_str!("testdata/dependent.expected"),
    );
}

#[test]
fn a_library_made_without_the_experimental_annotation_keeps_it_on_pointer_overloads_only() {
    let root = build_annotated(
        "unmarked",
        include_str!("testdata/unmarked.def"),
        &[],
        QuirkFixes::NONE,
        false,
    );
    assert_rendering_matches("unmarked", root, include_str!("testdata/unmarked.expected"));
}
