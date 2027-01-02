//! Top-level function bodies as krusty's KLIB writer records them, read and linked by kotlinc.
//!
//! Each library is a shared regression of `tests/box_regressions/multimodule/`. krusty compiles its
//! library module into a Native KLIB; the pinned Kotlin/Native distribution's `klib dump-ir`
//! deserializes that KLIB's IR, and `kotlinc-native` links the shared program's main module
//! against it and runs it. Both directions use the official consumer, so a nonstandard table, a
//! symbol of the wrong kind or a call by an unknown signature fails here rather than only in
//! krusty's own reader.

use std::path::{Path, PathBuf};

use krusty::diag::DiagSink;
use krusty::klib::write::KlibPlatform;
use krusty::klib_writer::backend::KlibBackend;

use crate::common;

const PROGRAM: &str = include_str!("box_regressions/multimodule/libraryTopLevelFunctionBodies.kt");
const CLASS_PROGRAM: &str = include_str!("box_regressions/multimodule/libraryClassBodies.kt");
const CLASS_FORMS_PROGRAM: &str = include_str!("box_regressions/multimodule/libraryClassForms.kt");
const TYPE_ALIASES: &str = include_str!("box_regressions/multimodule/libraryTypeAliases.kt");
const TOP_LEVEL_PROPERTIES: &str =
    include_str!("box_regressions/multimodule/libraryTopLevelProperties.kt");
const ANNOTATED_DECLARATIONS: &str =
    include_str!("box_regressions/multimodule/libraryAnnotatedDeclarations.kt");
const CONSTANT_MEMBER_PROPERTIES: &str =
    include_str!("box_regressions/multimodule/libraryConstantMemberProperties.kt");
const ANNOTATION_CLASSES: &str =
    include_str!("box_regressions/multimodule/libraryAnnotationClassDeclarations.kt");
const ANNOTATION_SCALAR_ARGUMENTS: &str =
    include_str!("box_regressions/multimodule/libraryAnnotationScalarArguments.kt");

const ACTUALIZED_ENUM_ANNOTATION_ENTRIES: &str =
    include_str!("box_regressions/multimodule/actualizedEnumAnnotationEntries.kt");
const PARAMETER_ANNOTATIONS: &str =
    include_str!("box_regressions/multimodule/libraryParameterAnnotations.kt");
const ENUM_ENTRY_READS: &str = include_str!("box_regressions/multimodule/libraryEnumEntryReads.kt");
const LOOPS: &str = include_str!("box_regressions/multimodule/libraryLoopBodies.kt");
const TRIES: &str = include_str!("box_regressions/multimodule/libraryTryBodies.kt");
const LAMBDAS: &str = include_str!("box_regressions/multimodule/libraryLambdaBodies.kt");
const CLASS_MEMBER_REFERENCES: &str =
    include_str!("box_regressions/multimodule/libraryClassMemberReferences.kt");
const LAMBDAS_WITH_RECEIVERS: &str =
    include_str!("box_regressions/multimodule/DependencyWritesLambdasWithReceivers.kt");
const DELEGATED_PROPERTIES: &str =
    include_str!("box_regressions/multimodule/DependencyWritesDelegatedProperties.kt");
const ANNOTATED_DELEGATED_PROPERTIES: &str =
    include_str!("box_regressions/multimodule/DependencyWritesAnnotatedDelegatedProperties.kt");
const VARARGS: &str = include_str!("box_regressions/multimodule/libraryVarargBodies.kt");
const INLINE_FUNCTIONS: &str =
    include_str!("box_regressions/multimodule/libraryInlineFunctionBodies.kt");
const INLINE_MEMBERS: &str =
    include_str!("box_regressions/multimodule/publicInlineMemberNonLocalReturnAcrossModules.kt");
const REIFIED_INLINE_FUNCTIONS: &str =
    include_str!("box_regressions/multimodule/multimoduleReifiedCallableOrigins.kt");
const SOURCE_FORMS: &str = include_str!("box_regressions/multimodule/librarySourceForms.kt");
const CONCATENATION_FORMS: &str =
    include_str!("box_regressions/multimodule/libraryConcatenationForms.kt");
const MULTIPLE_FILES: &str = include_str!("box_regressions/multimodule/libraryMultipleFiles.kt");
const FILE_PRIVATE_FUNCTIONS: &str =
    include_str!("box_regressions/multimodule/libraryFilePrivateFunctions.kt");
const DEFAULT_ARGUMENTS: &str =
    include_str!("box_regressions/multimodule/libraryDefaultArguments.kt");
const SUSPEND_FUNCTIONS: &str =
    include_str!("box_regressions/multimodule/librarySuspendFunctionBodies.kt");

/// The shared program's library files, by stem, and its main source.
fn program_sources(program: &str) -> (Vec<(String, String)>, String) {
    let modules = krusty::conformance::split_modules(program).expect("a two-module program");
    let [library, main] = modules.as_slice() else {
        panic!("the shared program has a library and a main module");
    };
    assert_eq!(main.deps, std::slice::from_ref(&library.name));
    let [(_, main_source)] = main.files.as_slice() else {
        panic!("the main module is one Kotlin file");
    };
    (library.files.clone(), main_source.clone())
}

/// Compile the library `files` with krusty into an unpacked linux_x64 KLIB under `work`.
fn write_library(work: &Path, files: &[(String, String)]) -> PathBuf {
    write_library_with_dependencies(work, files, &[])
}

fn write_library_with_dependencies(
    work: &Path,
    files: &[(String, String)],
    dependencies: &[&Path],
) -> PathBuf {
    write_source_set_library(work, files, 0, &files[0].1, dependencies)
}

/// [`write_library_with_dependencies`] whose first `common` files are common sources, with the
/// language features `directives` selects.
fn write_source_set_library(
    work: &Path,
    files: &[(String, String)],
    common: usize,
    directives: &str,
    dependencies: &[&Path],
) -> PathBuf {
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    )
    .expect("the Native KLIB producer test has a stdlib");
    let mut library_inputs = vec![krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
        stdlib,
        krusty::klib_libraries::KlibStdlibSemantics::Native,
    )];
    library_inputs.extend(dependencies.iter().map(|dependency| {
        krusty::klib_libraries::KlibLibraryInput::dependency(dependency.to_path_buf())
    }));
    let libraries = krusty::klib_libraries::KlibLibraries::open(&library_inputs)
        .expect("open the Native KLIB inputs");
    let dependency_names = dependencies
        .iter()
        .map(|path| {
            krusty::klib::KlibArchive::open(path)
                .expect("open the producer library")
                .manifest()
                .expect("read the producer manifest")
                .unique_name()
                .expect("the producer has a module name")
                .to_owned()
        })
        .collect();
    let stems = files
        .iter()
        .map(|(stem, _)| stem.clone())
        .collect::<Vec<_>>();
    let inputs = files
        .iter()
        .zip(&stems)
        .enumerate()
        .map(|(index, ((_, source), stem))| {
            let input = krusty::source::SourceInput::kotlin(source).with_file_stem(stem);
            if index < common {
                input.common()
            } else {
                input
            }
        })
        .collect::<Vec<_>>();
    let features = krusty::features::LangFeatures::from_source_in_environment(directives);
    let mut diags = DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Native,
            Box::new(libraries.for_compilation()),
        ),
        &krusty::features::Session::new(features.clone(), "lib"),
        &mut diags,
    );
    let backend = KlibBackend::new(
        KlibPlatform::Native,
        common::lane_klib_stamp(features.language_version()),
    )
    .with_native_target(krusty_native::NativeTarget::new(
        krusty_native::Arch::X86_64,
        krusty_native::Os::Linux,
    ))
    .expect("the official consumer fixture targets Kotlin/Native linux_x64")
    .with_dependencies(dependency_names);
    let entries = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );
    assert!(
        entries
            .iter()
            .any(|(path, _)| path == "default/ir/bodies.knb"),
        "every function of the library has a body the writer records"
    );
    let library = work.join("lib");
    for (entry, bytes) in entries {
        let path = library.join(entry);
        std::fs::create_dir_all(path.parent().expect("KLIB entry has a parent"))
            .expect("create KLIB entry directory");
        std::fs::write(path, bytes).expect("write KLIB entry");
    }
    library
}

fn scratch(name: &str) -> PathBuf {
    let work = common::scratch_dir()
        .expect("allocate the official KLIB consumer directory")
        .join(name);
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("create the consumer directory");
    work
}

/// kotlinc-native links the main module of `program` against the KLIB krusty writes for its
/// library module, and the program prints `OK`.
fn kotlinc_native_runs(program: &str, name: &str) {
    let (library_files, main_source) = program_sources(program);
    let work = scratch(&format!("krusty-{name}-official-consumer"));
    let library = write_library(&work, &library_files);
    expect_native_program(&library, &main_source);
    std::fs::remove_dir_all(work).expect("remove the consumer directory");
}

fn expect_native_program(library: &Path, main_source: &str) {
    let stdout = common::kotlinc_native_program_against(
        &[library],
        &format!("{main_source}\nfun main() {{ print(box()) }}\n"),
    );
    assert_eq!(stdout, "OK");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_function_bodies() {
    kotlinc_native_runs(PROGRAM, "function-bodies");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_class_bodies() {
    kotlinc_native_runs(CLASS_PROGRAM, "class-bodies");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_class_forms() {
    kotlinc_native_runs(CLASS_FORMS_PROGRAM, "class-forms");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_loops() {
    kotlinc_native_runs(LOOPS, "loop-bodies");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_try_and_throw() {
    kotlinc_native_runs(TRIES, "try-bodies");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_lambdas() {
    kotlinc_native_runs(LAMBDAS, "lambda-bodies");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_class_member_references() {
    kotlinc_native_runs(CLASS_MEMBER_REFERENCES, "class-member-references");
}

/// A class member's lambda and its references, to a member of the class and to one of the
/// star-projected generic class, are written as kotlinc writes them, `@ParameterName` included.
#[test]
fn kotlinc_reads_krusty_written_class_member_lambdas_as_it_writes_them() {
    kotlinc_reads_as_it_writes(
        CLASS_MEMBER_REFERENCES,
        "class-member-lambdas",
        &["adder", "bumper", "scaler", "totaler"],
    );
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_lambdas_with_receivers() {
    kotlinc_native_runs(LAMBDAS_WITH_RECEIVERS, "lambdas-with-receivers");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_delegated_properties() {
    kotlinc_native_runs(DELEGATED_PROPERTIES, "delegated-properties");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_varargs() {
    kotlinc_native_runs(VARARGS, "vararg-bodies");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_enum_constant_reads() {
    kotlinc_native_runs(ENUM_ENTRY_READS, "enum-entry-reads");
}

/// kotlinc's own dump of a library's IR, with the source path it records left out. A signature is
/// printed by its mangled description when the library's debug table carries one and by its hash
/// otherwise; the dump keeps only the declaration name before it, as the kotlinc consumer test
/// proves each signature links.
fn dump_ir(library: &Path) -> String {
    dump(library, "dump-ir")
}

/// [`dump_ir`] of the prepared inline copies a library carries, by `klib dump-ir-inlinable-functions`.
fn dump_inlinable(library: &Path) -> String {
    dump(library, "dump-ir-inlinable-functions")
}

fn dump(library: &Path, command: &str) -> String {
    common::klib_tool_output(command, library)
        .lines()
        .filter(|line| !krusty_test_support::jvm_launcher_banner::is_launcher_banner(line))
        .map(|line| {
            if let Some(file) = line.trim_start().strip_prefix("FILE fqName:") {
                return format!(
                    "  FILE fqName:{}",
                    file.split(' ')
                        .next()
                        .expect("a FILE line names its package")
                );
            }
            // `dump-ir-inlinable-functions` heads its dump with the library's path.
            match line.split_once(" inlinable functions in ") {
                Some((count, _)) if line.starts_with("// ") => count.to_owned(),
                _ => without_signature_descriptions(line),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `line` with each `|<description or hash>[` of a signature written `|[`.
fn without_signature_descriptions(line: &str) -> String {
    let mut rendered = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(bar) = rest.find('|') {
        rendered.push_str(&rest[..=bar]);
        rest = &rest[bar + 1..];
        // A description nests braces and brackets; the signature's own `[mask]` follows `}` or a
        // hash's last digit.
        let mut depth = 0usize;
        let end = rest.char_indices().find_map(|(index, char)| match char {
            '(' | '{' => {
                depth += 1;
                None
            }
            ')' | '}' => {
                depth = depth.saturating_sub(1);
                None
            }
            '[' if depth == 0 => Some(index),
            _ => None,
        });
        match end {
            Some(end) => rest = &rest[end..],
            None => break,
        }
    }
    rendered.push_str(rest);
    rendered
}

/// The dump of every function `names` lists, in dump order.
fn functions(dump: &str, names: &[&str]) -> String {
    let mut selected = String::new();
    // The indentation of the function being kept: its block is the deeper lines that follow.
    let mut kept: Option<usize> = None;
    for line in dump.lines() {
        let indent = line.len() - line.trim_start().len();
        if kept.is_some_and(|kept| indent <= kept) {
            kept = None;
        }
        if let Some(rest) = line.trim_start().strip_prefix("FUN name:") {
            if names
                .iter()
                .any(|name| rest.split(' ').next() == Some(*name))
            {
                kept = Some(indent);
            }
        }
        if kept.is_some() {
            selected.push_str(line);
            selected.push('\n');
        }
    }
    assert!(
        names.is_empty() || !selected.is_empty(),
        "the dump holds none of {names:?}"
    );
    selected
}

/// The functions whose bodies common IR records in the very form kotlinc's serializer writes:
/// their whole dump is kotlinc's. The others differ in how common IR spells a lowered `when`, an
/// elvis or a skipped `else`: its temporaries, blocks and implicit branches.
const KOTLINC_SHAPED: [&str; 8] = [
    "answer",
    "sum",
    "greet",
    "larger",
    "forced",
    "isNegative",
    "differs",
    "twice",
];

/// kotlinc's `klib dump-ir` prints each function `shaped` names identically for the KLIB krusty
/// writes from `program`'s library module and the one kotlinc-native writes from it.
fn kotlinc_reads_as_it_writes(program: &str, name: &str, shaped: &[&str]) {
    let (library_files, _) = program_sources(program);
    let work = scratch(&format!("krusty-{name}-dump"));
    let krusty_library = write_library(&work, &library_files);
    let kotlinc_library = kotlinc_library(&work, &library_files);
    let krusty = dump_ir(&krusty_library);
    let kotlinc = dump_ir(&kotlinc_library);
    assert_eq!(
        functions(&krusty, shaped),
        functions(&kotlinc, shaped),
        "the whole krusty dump:\n{krusty}"
    );
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

/// kotlinc-native rejects a `$` in a class name, so no reference library exists to compare with:
/// a class named with a literal dollar is written under that complete name wherever its identity
/// appears, a member's `<this>` type included.
#[test]
fn a_class_named_with_a_literal_dollar_keeps_its_name_in_a_members_receiver_type() {
    let source = "package lib\n\nclass `Owner$Literal` {\n    fun size(): Int = 1\n}\n";
    let work = scratch("krusty-literal-dollar-receiver");
    let library = write_library(&work, &[("Lib.kt".to_owned(), source.to_owned())]);
    let dump = dump_ir(&library);
    let declarations = dump
        .lines()
        .map(str::trim_start)
        .filter(|line| {
            [
                "CLASS ",
                "FUN name:size",
                "VALUE_PARAMETER kind:DispatchReceiver",
            ]
            .iter()
            .any(|kind| line.starts_with(kind))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        declarations,
        [
            "CLASS CLASS name:Owner$Literal signature:lib/Owner$Literal|[0] modality:FINAL visibility:public superTypes:[kotlin.Any]",
            "FUN name:size signature:lib/Owner$Literal.size|[0] visibility:public modality:FINAL returnType:kotlin.Int",
            "VALUE_PARAMETER kind:DispatchReceiver name:<this> index:0 type:lib.Owner$Literal",
        ],
        "the whole krusty dump:\n{dump}"
    );
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn kotlinc_reads_krusty_written_function_bodies_as_it_writes_them() {
    kotlinc_reads_as_it_writes(PROGRAM, "function-bodies", &KOTLINC_SHAPED);
}

#[test]
fn kotlinc_reads_krusty_written_varargs_as_it_writes_them() {
    kotlinc_reads_as_it_writes(
        VARARGS,
        "vararg-bodies",
        &["count", "listed", "spread", "spelled", "built"],
    );
}

#[test]
fn kotlinc_reads_krusty_written_class_bodies_as_it_writes_them() {
    assert_kotlinc_dump(CLASS_PROGRAM, "krusty-class-bodies-dump");
}

#[test]
fn kotlinc_reads_krusty_written_source_forms_as_it_writes_them() {
    assert_kotlinc_dump(SOURCE_FORMS, "krusty-source-forms-dump");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_source_forms() {
    kotlinc_native_runs(SOURCE_FORMS, "source-forms");
}

#[test]
fn kotlinc_reads_krusty_written_concatenations_as_it_writes_them() {
    assert_kotlinc_dump(CONCATENATION_FORMS, "krusty-concatenation-forms-dump");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_concatenations() {
    kotlinc_native_runs(CONCATENATION_FORMS, "concatenation-forms");
}

#[test]
fn kotlinc_reads_krusty_written_class_forms_as_it_writes_them() {
    assert_kotlinc_dump(CLASS_FORMS_PROGRAM, "krusty-class-forms-dump");
}

#[test]
fn kotlinc_reads_krusty_written_type_alias_uses_as_it_writes_them() {
    assert_kotlinc_dump(TYPE_ALIASES, "krusty-type-aliases-dump");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_type_alias_uses() {
    kotlinc_native_runs(TYPE_ALIASES, "type-aliases");
}

#[test]
fn kotlinc_reads_krusty_written_top_level_properties_as_it_writes_them() {
    assert_kotlinc_dump(TOP_LEVEL_PROPERTIES, "krusty-top-level-properties-dump");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_top_level_properties() {
    kotlinc_native_runs(TOP_LEVEL_PROPERTIES, "top-level-properties");
}

#[test]
fn kotlinc_reads_a_krusty_written_library_of_several_files_as_it_writes_it() {
    assert_kotlinc_dump(MULTIPLE_FILES, "krusty-multiple-files-dump");
}

#[test]
fn kotlinc_native_runs_a_program_against_a_krusty_written_library_of_several_files() {
    kotlinc_native_runs(MULTIPLE_FILES, "multiple-files");
}

#[test]
fn kotlinc_native_keeps_krusty_written_functions_private_to_their_file() {
    kotlinc_native_runs(FILE_PRIVATE_FUNCTIONS, "file-private-functions");
}

const INLINE_EXTENSION_RECEIVERS: &str =
    include_str!("box_regressions/multimodule/libraryInlineExtensionReceivers.kt");

#[test]
fn first_stage_inlining_copies_extension_receivers_and_value_arguments_in_order() {
    let (files, _) = program_sources(INLINE_EXTENSION_RECEIVERS);
    let work = scratch("first-stage-extension-inlining");
    let product = write_library(&work, &files);
    let reference = kotlinc_library(&work, &files);
    let names = ["direct", "extension"];
    let expected = inlined_caller_bodies(&reference, &names);
    assert_eq!(expected.matches("origin=INLINE_ARGS_CONTAINER").count(), 2);
    assert_eq!(inlined_caller_bodies(&product, &names), expected);
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

fn inlined_caller_bodies(library: &Path, names: &[&str]) -> String {
    functions(&dump_ir(library), names)
        .lines()
        .map(
            |line| match line.split_once("inlinedFunctionFileEntry: FILE_ENTRY path:") {
                Some((indent, source)) => {
                    let file = std::path::Path::new(source).file_name().unwrap();
                    format!(
                        "{indent}inlinedFunctionFileEntry: FILE_ENTRY path:{}",
                        file.to_string_lossy()
                    )
                }
                None => line.to_owned(),
            },
        )
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn first_stage_inlining_copies_the_checked_extension_receiver_from_a_dependency() {
    let work = scratch("first-stage-dependency-extension");
    let (library, caller) = program_sources(INLINE_EXTENSION_RECEIVERS);
    let [(stem, dependency_code)] = library.as_slice() else {
        panic!("the shared extension library has one source file");
    };
    let source = work.join(format!("{stem}.kt"));
    std::fs::write(&source, dependency_code).expect("write the dependency source");
    let dependency = common::kotlinc_native_library(&[&source], &[], &work.join("dependency"));

    let files = [("InlineCaller".to_owned(), caller.clone())];
    let product = write_library_with_dependencies(&work, &files, &[&dependency]);
    let source = work.join("InlineCaller.kt");
    std::fs::write(&source, caller).expect("write the caller source");
    let reference = common::kotlinc_native_library(
        &[&source],
        &[
            "-library",
            dependency.to_str().expect("UTF-8 dependency path"),
            "-module-name",
            "lib",
        ],
        &work.join("oracle"),
    );
    let names = ["extension"];
    let expected = inlined_caller_bodies(&reference, &names);
    let release = krusty::kotlin_version::environment_release();
    let cross_module_inlining = krusty::features::LangFeatures::for_release_default(release)
        .has("IrCrossModuleInlinerBeforeKlibSerialization");
    assert_eq!(
        expected.matches("origin=INLINE_ARGS_CONTAINER").count(),
        usize::from(cross_module_inlining),
    );
    assert_eq!(inlined_caller_bodies(&product, &names), expected);
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn a_postfix_update_in_an_inline_body_is_serialized_with_the_function() {
    let program = include_str!("box_regressions/multimodule/libraryInlinePostfixIncrement.kt");
    let (files, main_source) = program_sources(program);
    let work = scratch("klib-inline-postfix-update");
    let library = write_library(&work, &files);
    let serialized = functions(&dump_ir(&library), &["forever", "countedDown"]);
    for name in ["forever", "countedDown"] {
        assert!(
            serialized.contains(&format!("FUN name:{name} ")),
            "{name} is serialized: {serialized}"
        );
    }
    assert_eq!(
        serialized
            .matches("VAR IR_TEMPORARY_VARIABLE name:")
            .count(),
        2,
        "{serialized}"
    );
    expect_native_program(&library, &main_source);
    std::fs::remove_dir_all(work).expect("remove the consumer directory");
}

#[test]
fn klib_inline_copies_keep_separate_temporary_sequences() {
    let (files, _) = program_sources(include_str!(
        "box_regressions/multimodule/libraryInlineTemporaryScopes.kt"
    ));
    let work = scratch("klib-inline-temporary-scopes");
    let product = write_library(&work, &files);
    let reference = kotlinc_library(&work, &files);
    let temporaries = |library: &Path| {
        functions(&dump_ir(library), &["combines", "surrounding"])
            .lines()
            .filter_map(|line| {
                line.trim_start()
                    .strip_prefix("VAR IR_TEMPORARY_VARIABLE name:")?
                    .split_whitespace()
                    .next()
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>()
    };
    let expected = temporaries(&reference);
    assert_eq!(
        expected
            .iter()
            .filter(|name| *name == "tmp0_elvis_lhs")
            .count(),
        4
    );
    assert_eq!(temporaries(&product), expected);
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn kotlinc_native_reads_and_runs_nested_inlining_in_a_krusty_written_file() {
    let (library_files, main_source) = program_sources(include_str!(
        "box_regressions/multimodule/librarySameFileNestedInlining.kt"
    ));
    let work = scratch("first-stage-inlining");
    let library = write_library(&work, &library_files);
    let serialized = functions(&dump_ir(&library), &["calculate"]);
    assert_eq!(
        serialized.matches("origin=INLINE_ARGS_CONTAINER").count(),
        2,
        "{serialized}"
    );
    assert_eq!(
        serialized.matches("RETURNABLE_BLOCK").count(),
        2,
        "{serialized}"
    );
    assert_eq!(
        serialized.matches("inlinedFunctionSymbol:").count(),
        2,
        "{serialized}"
    );
    expect_native_program(&library, &main_source);
    std::fs::remove_dir_all(work).expect("remove the consumer directory");
}

#[test]
fn kotlinc_native_reads_and_runs_a_prepared_inline_copy_from_a_dependency() {
    let modules = krusty::conformance::split_modules(include_str!(
        "box_regressions/multimodule/libraryDependencyPreparedInline.kt"
    ))
    .expect("a three-module program");
    let [dependency, caller, main] = modules.as_slice() else {
        panic!("the shared program has a dependency, a caller library, and a main module");
    };
    let (
        [(dependency_stem, dependency_source)],
        [(caller_stem, caller_source)],
        [(_, main_source)],
    ) = (
        dependency.files.as_slice(),
        caller.files.as_slice(),
        main.files.as_slice(),
    )
    else {
        panic!("each module has one source file");
    };
    let work = scratch("first-stage-dependency-inlining");
    let source = work.join(format!("{dependency_stem}.kt"));
    std::fs::write(&source, dependency_source).expect("write the dependency source");
    let dependency = common::kotlinc_native_library(&[&source], &[], &work.join("dependency"));
    let caller_source = format!(
        "// LANGUAGE: +IrIntraModuleInlinerBeforeKlibSerialization +IrCrossModuleInlinerBeforeKlibSerialization\n{caller_source}"
    );
    let library = write_library_with_dependencies(
        &work,
        &[(caller_stem.clone(), caller_source)],
        &[&dependency],
    );
    let serialized = functions(&dump_ir(&library), &["calculate"]);
    assert!(
        serialized.contains("inlinedFunctionSymbol: dependency/bump"),
        "{serialized}"
    );
    assert!(
        serialized.lines().any(|line| {
            line.contains("inlinedFunctionFileEntry: FILE_ENTRY path:")
                && line.ends_with("InlineDependency.kt")
        }),
        "{serialized}"
    );
    assert!(serialized.contains("VAR name:bumped"), "{serialized}");
    let stdout = common::kotlinc_native_program_against(
        &[&library, &dependency],
        &format!("{main_source}\nfun main() {{ print(box()) }}\n"),
    );
    assert_eq!(stdout, "OK");
    std::fs::remove_dir_all(work).expect("remove the consumer directory");
}

#[test]
fn dependency_inline_copies_preserve_arguments_that_need_no_serialized_cast() {
    let modules = krusty::conformance::split_modules(include_str!(
        "box_regressions/multimodule/libraryDependencyOperandWidening.kt"
    ))
    .expect("a three-module program");
    let [dependency, caller, _] = modules.as_slice() else {
        panic!("the fixture has a dependency, a caller library, and a main module");
    };
    let ([(dependency_stem, dependency_source)], [(caller_stem, caller_source)]) =
        (dependency.files.as_slice(), caller.files.as_slice())
    else {
        panic!("the dependency and caller library each have one Kotlin file");
    };
    let work = scratch("klib-dependency-operand-upcasts");
    let source = work.join(format!("{dependency_stem}.kt"));
    std::fs::write(&source, dependency_source).expect("write the dependency source");
    let dependency = common::kotlinc_native_library(&[&source], &[], &work.join("dependency"));

    let product = write_library_with_dependencies(&work, &caller.files, &[&dependency]);
    let source = work.join(format!("{caller_stem}.kt"));
    std::fs::write(&source, caller_source).expect("write the caller source");
    let reference = common::kotlinc_native_library(
        &[&source],
        &[
            "-library",
            dependency.to_str().expect("UTF-8 dependency path"),
            "-module-name",
            "lib",
        ],
        &work.join("oracle"),
    );
    let expected = dump_ir(&reference);
    let version = krusty::kotlin_version::environment_release();
    let expands = krusty::features::LangFeatures::for_release_default(version)
        .has("IrCrossModuleInlinerBeforeKlibSerialization");
    assert_eq!(expected.contains("origin=INLINE_ARGS_CONTAINER"), expands);
    assert_eq!(dump_ir(&product), expected);
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn klib_serializes_guarded_receivers_and_elvis_temporary_roles() {
    let (files, _) = program_sources(include_str!(
        "box_regressions/multimodule/libraryGuardedReceivers.kt"
    ));
    let work = scratch("klib-guarded-receivers");
    let product = write_library(&work, &files);
    let reference = kotlinc_library(&work, &files);
    assert_eq!(dump_ir(&product), dump_ir(&reference));
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn kotlinc_reads_krusty_written_default_arguments_as_it_writes_them() {
    assert_kotlinc_dump(DEFAULT_ARGUMENTS, "krusty-default-arguments-dump");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_default_arguments() {
    kotlinc_native_runs(DEFAULT_ARGUMENTS, "default-arguments");
}

/// `klib dump-ir` prints the same tree for the library module of `program` whether krusty or
/// kotlinc-native wrote it. Common IR does not record which receivers the source left implicit,
/// so kotlinc's `IMPLICIT_ARGUMENT` origin reads as no origin.
fn assert_kotlinc_dump(program: &str, name: &str) {
    let (library_files, _) = program_sources(program);
    let work = scratch(name);
    let krusty_library = write_library(&work, &library_files);
    let kotlinc_library = kotlinc_library(&work, &library_files);
    let krusty = dump_ir(&krusty_library);
    let kotlinc = dump_ir(&kotlinc_library).replace("origin=IMPLICIT_ARGUMENT", "origin=null");
    assert_eq!(krusty, kotlinc);
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

/// kotlinc-native's own unpacked KLIB of the library `files`, under `work`.
fn kotlinc_library(work: &Path, files: &[(String, String)]) -> PathBuf {
    let sources = work.join("kotlinc-sources");
    std::fs::create_dir_all(&sources).expect("create the library source directory");
    let paths = files
        .iter()
        .map(|(stem, source)| {
            let path = sources.join(format!("{stem}.kt"));
            std::fs::write(&path, source).expect("write a library source");
            path
        })
        .collect::<Vec<_>>();
    let paths = paths.iter().map(PathBuf::as_path).collect::<Vec<_>>();
    common::kotlinc_native_library(&paths, &["-module-name", "lib"], &work.join("kotlinc-lib"))
}

#[test]
fn kotlinc_native_inlines_krusty_written_inline_functions() {
    kotlinc_native_runs(INLINE_FUNCTIONS, "inline-functions");
}

#[test]
fn prepared_inline_declarations_follow_the_releases_source_file_layout() {
    use krusty::klib::KlibArchive;
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    // Two files in the same package and one in another distinguish source-file ownership from
    // package grouping. Put the sources in an order different from their names.
    let files = [
        ("Gamma", "example", "last"),
        ("Alpha", "example", "first"),
        ("Beta", "other", "middle"),
    ]
    .map(|(stem, package, name)| {
        (
            stem.to_string(),
            format!("package {package}\ninline fun <reified T> {name}(value: Any?): Boolean = value is T\n"),
        )
    });
    let work = scratch("prepared-inline-source-files");
    let product = write_library(&work, &files);
    let reference = kotlinc_library(&work, &files);
    let count = if environment_release() >= KotlinVersion::V2_5_0 {
        3
    } else {
        1
    };
    for library in [&product, &reference] {
        let archive = KlibArchive::open(library).expect("open the library with prepared IR");
        let files = archive
            .read("default/ir_inlinable_functions/files.knf")
            .expect("read the prepared file table");
        assert_eq!(
            u32::from_be_bytes(files[..4].try_into().expect("prepared file count")),
            count,
            "{}",
            library.display(),
        );
    }
    assert_eq!(dump_inlinable(&product), dump_inlinable(&reference));
}

/// The prepared inline copies krusty writes are the ones kotlinc-native writes, as its own
/// `klib dump-ir-inlinable-functions` prints them, and the library's declarations match too.
#[test]
fn kotlinc_reads_krusty_written_inline_functions_as_it_writes_them() {
    let (library_files, _) = program_sources(INLINE_FUNCTIONS);
    let work = scratch("krusty-inline-functions-dump");
    let krusty_library = write_library(&work, &library_files);
    let kotlinc_library = kotlinc_library(&work, &library_files);
    let shaped = |dump: String| dump.replace("origin=IMPLICIT_ARGUMENT", "origin=null");
    assert_eq!(
        shaped(dump_inlinable(&krusty_library)),
        shaped(dump_inlinable(&kotlinc_library)),
    );
    assert_eq!(
        shaped(dump_ir(&krusty_library)),
        shaped(dump_ir(&kotlinc_library)),
    );
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

/// A prepared copy declares every parameter a regular one: a dispatch receiver, context
/// parameters and an extension receiver, in that order, as kotlinc-native writes them.
#[test]
fn kotlinc_reads_krusty_written_inline_copies_of_every_parameter_kind() {
    let (library_files, _) = program_sources(REIFIED_INLINE_FUNCTIONS);
    let work = scratch("krusty-inline-parameter-kinds-dump");
    let krusty_library = write_library(&work, &library_files);
    let kotlinc_library = kotlinc_library(&work, &library_files);
    assert_eq!(
        dump_inlinable(&krusty_library),
        dump_inlinable(&kotlinc_library),
    );
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn kotlinc_native_inlines_krusty_written_public_inline_members() {
    kotlinc_native_runs(INLINE_MEMBERS, "inline-members");
}

/// A class's public inline members are written with the prepared copies kotlinc-native writes,
/// including a receiver lambda that returns non-locally with a value and with Unit.
#[test]
fn kotlinc_reads_krusty_written_inline_members_as_it_writes_them() {
    let (library_files, _) = program_sources(INLINE_MEMBERS);
    let work = scratch("krusty-inline-members-dump");
    let krusty_library = write_library(&work, &library_files);
    let kotlinc_library = kotlinc_library(&work, &library_files);
    let implicit = |dump: String| dump.replace("origin=IMPLICIT_ARGUMENT", "origin=null");
    assert_eq!(
        dump_inlinable(&krusty_library),
        implicit(dump_inlinable(&kotlinc_library)),
    );
    assert_eq!(
        dump_ir(&krusty_library),
        implicit(dump_ir(&kotlinc_library)),
    );
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn kotlinc_reads_krusty_written_declaration_annotations_as_it_writes_them() {
    assert_kotlinc_dump(
        ANNOTATED_DECLARATIONS,
        "krusty-declaration-annotations-dump",
    );
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_declaration_annotations() {
    kotlinc_native_runs(ANNOTATED_DECLARATIONS, "declaration-annotations");
}

#[test]
fn kotlinc_reads_krusty_written_constant_member_properties_as_it_writes_them() {
    assert_kotlinc_dump(
        CONSTANT_MEMBER_PROPERTIES,
        "krusty-constant-member-properties-dump",
    );
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_constant_member_properties() {
    kotlinc_native_runs(CONSTANT_MEMBER_PROPERTIES, "constant-member-properties");
}

#[test]
fn kotlinc_reads_krusty_written_annotation_classes_as_it_writes_them() {
    assert_kotlinc_dump(ANNOTATION_CLASSES, "krusty-annotation-classes-dump");
}

#[test]
fn kotlinc_reads_krusty_written_parameter_annotations_as_it_writes_them() {
    assert_kotlinc_dump(PARAMETER_ANNOTATIONS, "krusty-parameter-annotations-dump");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_parameter_annotations() {
    kotlinc_native_runs(PARAMETER_ANNOTATIONS, "parameter-annotations");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_annotation_classes() {
    kotlinc_native_runs(ANNOTATION_CLASSES, "annotation-classes");
}

#[test]
fn kotlinc_reads_krusty_written_scalar_annotation_arguments_as_it_writes_them() {
    assert_kotlinc_dump(
        ANNOTATION_SCALAR_ARGUMENTS,
        "krusty-annotation-scalar-arguments-dump",
    );
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_scalar_annotation_arguments() {
    kotlinc_native_runs(ANNOTATION_SCALAR_ARGUMENTS, "annotation-scalar-arguments");
}

/// The common and platform modules of `program` as the one multiplatform library kotlinc builds from
/// them: krusty writes its KLIB with the common files as common sources, kotlinc compiles them as two
/// fragments, and the dump of either is what the other reads.
fn assert_kotlinc_actualized_dump(program: &str, name: &str) {
    let modules =
        krusty::conformance::split_modules(program).expect("a common and a platform module");
    let [common_module, platform_module] = modules.as_slice() else {
        panic!("the program has a common module and a platform module");
    };
    assert_eq!(
        [common_module.name.as_str(), platform_module.name.as_str()],
        ["common", "platform"]
    );
    let files = common_module
        .files
        .iter()
        .chain(&platform_module.files)
        .cloned()
        .collect::<Vec<_>>();
    let work = scratch(name);
    let krusty_library =
        write_source_set_library(&work, &files, common_module.files.len(), program, &[]);
    let sources = work.join("kotlinc-sources");
    std::fs::create_dir_all(&sources).expect("create the library source directory");
    let paths = files
        .iter()
        .map(|(stem, source)| {
            let path = sources.join(format!("{stem}.kt"));
            std::fs::write(&path, source).expect("write a library source");
            path
        })
        .collect::<Vec<_>>();
    let file_names = files
        .iter()
        .map(|(stem, _)| format!("{stem}.kt"))
        .collect::<Vec<_>>();
    let (common_names, platform_names) = file_names.split_at(common_module.files.len());
    let common_names = common_names.iter().map(String::as_str).collect::<Vec<_>>();
    let platform_names = platform_names
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
    let path_refs = paths.iter().map(PathBuf::as_path).collect::<Vec<_>>();
    let kotlinc_library = common::kotlinc_native_fragment_library(
        &path_refs,
        &[
            common::LibraryFragment {
                name: "common",
                sources: &common_names,
                refines: &[],
            },
            common::LibraryFragment {
                name: "platform",
                sources: &platform_names,
                refines: &["common"],
            },
        ],
        &["-module-name", "lib"],
        &work.join("kotlinc-lib"),
    );
    let krusty = dump_ir(&krusty_library);
    let kotlinc = dump_ir(&kotlinc_library).replace("origin=IMPLICIT_ARGUMENT", "origin=null");
    assert_eq!(krusty, kotlinc);
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

/// A function whose expression body only throws, inline or not: kotlinc writes the `THROW` as the
/// body's statement, not wrapped in a block of type `Nothing`.
const THROWING_EXPRESSION_BODIES: &str = r#"// MODULE: lib
// FILE: Failing.kt
package fixture

fun fail(): Nothing = throw IllegalStateException("failed")

inline fun failInline(): Nothing = throw IllegalArgumentException("failed inline")

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String = try {
    fail()
} catch (e: IllegalStateException) {
    try {
        failInline()
    } catch (e: IllegalArgumentException) {
        "OK"
    }
}
"#;

#[test]
fn kotlinc_reads_krusty_written_throwing_expression_bodies_as_it_writes_them() {
    assert_kotlinc_dump(
        THROWING_EXPRESSION_BODIES,
        "krusty-throwing-expression-bodies-dump",
    );
}

#[test]
fn kotlinc_reads_krusty_written_actualized_annotation_arguments_as_it_writes_them() {
    assert_kotlinc_actualized_dump(ACTUALIZED_ENUM_ANNOTATION_ENTRIES, "krusty-actualized-dump");
}

/// PLATFORM-SPECIFIC: `@ObjCName` and its opt-in marker are Kotlin/Native-only, and kotlinc rejects
/// `@Throws` on wasm (an optional expectation outside common sources), so this program is
/// not part of the portable inventory. It states a nullable string, a boolean and an opt-in class
/// literal as annotation arguments.
const NATIVE_ANNOTATION_ARGUMENTS: &str = r#"// MODULE: lib
// FILE: Exposed.kt
package fixture

import kotlin.experimental.ExperimentalObjCName
import kotlin.native.ObjCName

@OptIn(ExperimentalObjCName::class)
@ObjCName("named", exact = false)
fun exposed(): String = "exposed"

@Throws(IllegalStateException::class, IllegalArgumentException::class)
fun risky(): String = "risky"

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String = if (exposed() == "exposed" && risky() == "risky") "OK" else "exposed"
"#;

#[test]
fn kotlinc_reads_krusty_written_native_annotation_arguments_as_it_writes_them() {
    assert_kotlinc_dump(
        NATIVE_ANNOTATION_ARGUMENTS,
        "krusty-native-annotation-arguments-dump",
    );
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_native_annotation_arguments() {
    kotlinc_native_runs(NATIVE_ANNOTATION_ARGUMENTS, "native-annotation-arguments");
}

#[test]
fn kotlinc_reads_krusty_written_suspend_function_bodies_as_it_writes_them() {
    let (library_files, _) = program_sources(SUSPEND_FUNCTIONS);
    let work = scratch("krusty-suspend-functions-dump");
    let krusty_library = write_library(&work, &library_files);
    let kotlinc_library = kotlinc_library(&work, &library_files);
    let shaped = |dump: String| dump.replace("origin=IMPLICIT_ARGUMENT", "origin=null");
    assert_eq!(
        shaped(dump_inlinable(&krusty_library)),
        shaped(dump_inlinable(&kotlinc_library)),
    );
    assert_eq!(
        shaped(dump_ir(&krusty_library)),
        shaped(dump_ir(&kotlinc_library)),
    );
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_suspend_functions() {
    kotlinc_native_runs(SUSPEND_FUNCTIONS, "suspend-functions");
}

#[test]
fn kotlinc_reads_krusty_written_local_generic_calls_as_it_writes_them() {
    let program = include_str!("box_regressions/multimodule/libraryLocalGenericCalls.kt");
    let (library_files, _) = program_sources(program);
    let work = scratch("krusty-local-generic-calls-dump");
    let krusty_library = write_library(&work, &library_files);
    let kotlinc_library = kotlinc_library(&work, &library_files);
    let normalize = |dump: String| {
        let mut normalized = dump
            .replace("origin=IMPLICIT_ARGUMENT", "origin=null")
            .lines()
            .map(
                |line| match line.split_once("inlinedFunctionFileEntry: FILE_ENTRY path:") {
                    Some((prefix, path)) => {
                        let file = path.rsplit('/').next().unwrap_or(path);
                        format!("{prefix}inlinedFunctionFileEntry: FILE_ENTRY path:{file}")
                    }
                    None => line.to_owned(),
                },
            )
            .collect::<Vec<_>>()
            .join("\n");
        if dump.ends_with('\n') {
            normalized.push('\n');
        }
        normalized
    };
    assert_eq!(
        dump_inlinable(&krusty_library),
        normalize(dump_inlinable(&kotlinc_library)),
    );
    assert_eq!(
        dump_ir(&krusty_library),
        normalize(dump_ir(&kotlinc_library)),
    );
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_local_generic_calls() {
    kotlinc_native_runs(
        include_str!("box_regressions/multimodule/libraryLocalGenericCalls.kt"),
        "local-generic-calls",
    );
}

/// The lines of a dump that declare something: a declaration's bodies are dropped, because kotlinc
/// first-stage-inlines the calls a delegated accessor's body makes and krusty writes them as calls.
fn declarations_of(dump: &str) -> String {
    let mut kept = Vec::new();
    let mut skipping: Option<usize> = None;
    for line in dump.lines() {
        let indent = line.len() - line.trim_start().len();
        if let Some(depth) = skipping {
            if indent > depth {
                continue;
            }
            skipping = None;
        }
        let text = line.trim_start();
        if text.starts_with("BLOCK_BODY") || text.starts_with("EXPRESSION_BODY") {
            skipping = Some(indent);
            continue;
        }
        kept.push(line);
    }
    kept.join("\n")
}

#[test]
fn kotlinc_reads_krusty_written_delegated_property_annotations_as_it_writes_them() {
    let (library_files, _) = program_sources(ANNOTATED_DELEGATED_PROPERTIES);
    let work = scratch("krusty-delegated-property-annotations-dump");
    let krusty = declarations_of(&dump_ir(&write_library(&work, &library_files)));
    let kotlinc = declarations_of(&dump_ir(&kotlinc_library(&work, &library_files)));
    assert_eq!(krusty, kotlinc);
    std::fs::remove_dir_all(work).expect("remove the dump directory");
}

#[test]
fn kotlinc_native_runs_a_program_against_krusty_written_delegated_property_annotations() {
    kotlinc_native_runs(
        ANNOTATED_DELEGATED_PROPERTIES,
        "delegated-property-annotations",
    );
}
