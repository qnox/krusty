//! Under `+NoWhenBranchMatchedExceptionWithMessage` an exhaustive subject `when` without an `else`
//! fails by passing its subject to `kotlin.internal.throwNoWhenBranchMatchedException`; a release
//! without the feature keeps the plain `NoWhenBranchMatchedException()`.
use std::path::PathBuf;
use std::rc::Rc;

use krusty::compilation_target::CompilationTarget;
use krusty::diag::DiagSink;
use krusty::features::{LangFeatures, Session};
use krusty::jvm::classpath::Classpath;
use krusty::kotlin_version::KotlinVersion;
use krusty::language_version::LanguageVersion;
use krusty::source::SourceInput;

use super::common;

/// The stdlib API this feature relies on, declared the way the 2.5 stdlib does.
const FAILURE: &str = "package kotlin.internal\n\
                       fun throwNoWhenBranchMatchedException(subject: Any?): Nothing =\n\
                       \x20   throw NoWhenBranchMatchedException(\"No branch matched for subject: $subject\")\n";

const SOURCE: &str = "sealed interface S\n\
                      class K : S\n\
                      class L : S\n\
                      fun value(s: S): Int = when (s) {\n\
                      \x20   is K -> 1\n\
                      \x20   is L -> 2\n\
                      }\n\
                      fun statement(s: S, out: IntArray) {\n\
                      \x20   when (val subject = s) {\n\
                      \x20       is K -> out[0] = 1\n\
                      \x20       is L -> out[0] = 2\n\
                      \x20   }\n\
                      }\n\
                      fun flag(b: Boolean): Int = when (b) {\n\
                      \x20   true -> 1\n\
                      \x20   false -> 0\n\
                      }\n\
                      fun subjectless(x: Int): Int = when {\n\
                      \x20   x > 0 -> 1\n\
                      \x20   else -> 0\n\
                      }\n\
                      fun withElse(s: S): Int = when (s) {\n\
                      \x20   is K -> 1\n\
                      \x20   else -> 0\n\
                      }\n";

fn compile(release: KotlinVersion, language: LanguageVersion, lib: PathBuf) -> Vec<u8> {
    let mut diags = DiagSink::new();
    let jars = vec![lib, common::stdlib_jar(), common::jdk_modules()];
    let cp = Rc::new(Classpath::new(jars));
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(cp.clone())
            .expect("JVM provider initialization"),
    );
    let stems = ["Subject".to_string()];
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &[SourceInput::kotlin(SOURCE).with_file_stem("Subject")],
        common::with_native_plugins(CompilationTarget::Jvm, platform),
        &Session::new(
            LangFeatures::for_release(release, language, language),
            "main",
        ),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut diags,
    );
    let outputs = krusty::compiler::emit_analyzed(
        analysis,
        &stems,
        &krusty_jvm::JvmBackend::new(cp),
        &mut diags,
    );
    assert!(!diags.has_errors(), "{:?}", diags.diags);
    outputs
        .into_iter()
        .find(|(path, _)| path == "SubjectKt.class")
        .expect("the file facade is emitted")
        .1
}

fn count(haystack: &[u8], needle: &str) -> usize {
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle.as_bytes())
        .count()
}

#[test]
fn an_exhaustive_subject_when_passes_its_subject_to_the_failure_function_from_2_5() {
    let lib = common::compile_lib("when_subject_failure", FAILURE).expect("library compiles");
    let facade = compile(KotlinVersion::V2_5_0_RC2, LanguageVersion::V2_5, lib);
    // The constant pool records the callee once however many `when`s call it; the plain exception
    // is only constructed by a `when` that keeps it.
    assert_eq!(count(&facade, "throwNoWhenBranchMatchedException"), 1);
    assert_eq!(count(&facade, "kotlin/NoWhenBranchMatchedException"), 0);
}

#[test]
fn a_release_without_the_feature_keeps_the_plain_exception() {
    let lib = common::compile_lib("when_subject_failure", FAILURE).expect("library compiles");
    let facade = compile(KotlinVersion::V2_4_21, LanguageVersion::V2_4, lib);
    assert_eq!(count(&facade, "throwNoWhenBranchMatchedException"), 0);
    assert_eq!(count(&facade, "kotlin/NoWhenBranchMatchedException"), 1);
}
