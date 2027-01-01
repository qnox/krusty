//! A signature pass that recovers from a diagnostic never reaches common lowering.

use crate::diag::DiagSink;
use crate::source::SourceInput;

fn assert_multi_family_overload_ambiguity(
    file_stem: &str,
    text: &str,
    expected_msg: &str,
    expected_rendered: &str,
) {
    let inputs = [SourceInput::kotlin(text).with_file_stem(file_stem)];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    let streamed = analysis.streamed.as_ref().expect("Pass 1 state");
    assert!(
        streamed.diagnostic_recovery,
        "ambiguous or undecided mapping family must stay undecided rather than picking another family"
    );
    struct RecoveryBackend;
    impl crate::backend::Backend for RecoveryBackend {
        type State = ();
        fn compilation_target(&self) -> crate::compilation_target::CompilationTarget {
            crate::compilation_target::CompilationTarget::Jvm
        }
        fn lower_ir_file(
            &self,
            _file: crate::backend::CheckedIrFile<'_>,
            _state: &mut Self::State,
            _diags: &mut DiagSink,
        ) -> Vec<crate::backend::Artifact> {
            panic!("diagnostic recovery must not reach common lowering")
        }
        fn finalize(
            &self,
            _state: Self::State,
            _module_name: &str,
        ) -> Vec<crate::backend::Artifact> {
            panic!("diagnostic recovery must not finalize backend output")
        }
    }
    assert!(crate::compiler::emit_analyzed(
        analysis,
        &[file_stem.to_string()],
        &RecoveryBackend,
        &mut diagnostics,
    )
    .is_empty());
    assert_eq!(diagnostics.diags.len(), 1, "{:?}", diagnostics.diags);
    assert_eq!(diagnostics.diags[0].file, 0);
    assert_eq!(diagnostics.diags[0].severity, crate::diag::Severity::Error);
    assert_eq!(diagnostics.diags[0].msg, expected_msg);
    let file_name = format!("{file_stem}.kt");
    assert_eq!(
        diagnostics.render_all(&[(&file_name, text)], crate::diag::DiagnosticNames::Hidden),
        expected_rendered
    );
}

#[test]
fn multi_family_top_level_call_keeps_ambiguous_family_undecided() {
    let text = "interface A\n\
        interface B\n\
        class C : A, B\n\
        class BoxA\n\
        class BoxB\n\
        fun pick(x: A, block: BoxA.() -> Unit): Int = 1\n\
        fun pick(x: B, block: BoxB.() -> Unit): Int = 2\n\
        fun pick(x: A, tag: String = \"\", block: BoxA.() -> Unit): String = tag\n\
        fun bad() = pick(C()) { }\n";
    let expected_msg = concat!(
        "Overload resolution ambiguity between candidates:\n",
        "fun pick(x: A, block: BoxA.() -> Unit): Int\n",
        "fun pick(x: B, block: BoxB.() -> Unit): Int\n",
        "fun pick(x: A, tag: String = ..., block: BoxA.() -> Unit): String",
    );
    let expected_rendered = concat!(
        "MultiFamilyAmbiguous.kt:9:13: error: overload resolution ambiguity between candidates:\n",
        "fun pick(x: A, block: BoxA.() -> Unit): Int\n",
        "fun pick(x: B, block: BoxB.() -> Unit): Int\n",
        "fun pick(x: A, tag: String = ..., block: BoxA.() -> Unit): String\n",
        "fun bad() = pick(C()) { }\n",
        "            ^^^^\n",
    );
    assert_multi_family_overload_ambiguity(
        "MultiFamilyAmbiguous",
        text,
        expected_msg,
        expected_rendered,
    );
}

#[test]
fn multi_family_top_level_call_keeps_lambda_undecided_family_undecided() {
    let text = "class BoxA\n\
        class BoxB\n\
        fun over(x: Any, block: BoxA.() -> Int): String = \"any\"\n\
        fun over(x: Int, pad: Int = 0, block: BoxB.() -> Int): Int = 1\n\
        fun over(x: Int, pad: String = \"\", block: BoxB.() -> String): String = \"s\"\n\
        fun testLambdaUndecided() = over(1) { 42 }\n";
    let expected_msg = concat!(
        "Overload resolution ambiguity between candidates:\n",
        "fun over(x: Any, block: BoxA.() -> Int): String\n",
        "fun over(x: Int, pad: Int = ..., block: BoxB.() -> Int): Int\n",
        "fun over(x: Int, pad: String = ..., block: BoxB.() -> String): String",
    );
    let expected_rendered = concat!(
        "MultiFamilyLambdaUndecided.kt:6:29: error: overload resolution ambiguity between candidates:\n",
        "fun over(x: Any, block: BoxA.() -> Int): String\n",
        "fun over(x: Int, pad: Int = ..., block: BoxB.() -> Int): Int\n",
        "fun over(x: Int, pad: String = ..., block: BoxB.() -> String): String\n",
        "fun testLambdaUndecided() = over(1) { 42 }\n",
        "                            ^^^^\n",
    );
    assert_multi_family_overload_ambiguity(
        "MultiFamilyLambdaUndecided",
        text,
        expected_msg,
        expected_rendered,
    );
}

#[test]
fn constructor_call_with_incompatible_open_nested_generic_argument_reports_source_diagnostic() {
    let source = "class Box(val x: String)\n\
         class Other<T>\n\
         fun <T> mkOther(): Other<T> = null!!\n\
         val bad = Box(mkOther())\n";
    let inputs = [SourceInput::kotlin(source).with_file_stem("CtorNestedGenericMismatch")];
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(crate::libraries::EmptySymbolSource)),
        &crate::features::Session::default(),
        |_, _| {},
        &mut diagnostics,
    );
    struct RecoveryMustNotLowerBackend;
    impl crate::backend::Backend for RecoveryMustNotLowerBackend {
        type State = ();
        fn compilation_target(&self) -> crate::compilation_target::CompilationTarget {
            crate::compilation_target::CompilationTarget::Jvm
        }
        fn lower_ir_file(
            &self,
            _file: crate::backend::CheckedIrFile<'_>,
            _state: &mut Self::State,
            _diags: &mut DiagSink,
        ) -> Vec<crate::backend::Artifact> {
            panic!("diagnostic recovery must not reach common lowering")
        }
        fn finalize(
            &self,
            _state: Self::State,
            _module_name: &str,
        ) -> Vec<crate::backend::Artifact> {
            panic!("diagnostic recovery must not finalize backend output")
        }
    }
    assert!(
        crate::compiler::emit_analyzed(
            analysis,
            &["CtorNestedGenericMismatch".to_string()],
            &RecoveryMustNotLowerBackend,
            &mut diagnostics,
        )
        .is_empty(),
        "incompatible signature argument must recover diagnostics rather than emit artifacts"
    );
    assert_eq!(diagnostics.diags.len(), 2, "{:?}", diagnostics.diags);
    assert_eq!(diagnostics.diags[0].file, 0);
    assert_eq!(diagnostics.diags[0].severity, crate::diag::Severity::Error);
    assert_eq!(
        &source[diagnostics.diags[0].span.lo as usize..diagnostics.diags[0].span.hi as usize],
        "mkOther"
    );
    assert_eq!(
        diagnostics.diags[0].msg,
        "Cannot infer type for type parameter 'T'. Specify it explicitly."
    );
    assert_eq!(diagnostics.diags[1].file, 0);
    assert_eq!(diagnostics.diags[1].severity, crate::diag::Severity::Error);
    assert_eq!(
        &source[diagnostics.diags[1].span.lo as usize..diagnostics.diags[1].span.hi as usize],
        "mkOther()"
    );
    assert_eq!(
        diagnostics.diags[1].msg,
        "Argument type mismatch: actual type is 'Other<uninferred T (of fun <T> mkOther)>', but 'String' was expected."
    );
    assert_eq!(
        diagnostics.render_all(
            &[("CtorNestedGenericMismatch.kt", source)],
            crate::diag::DiagnosticNames::Hidden,
        ),
        concat!(
            "CtorNestedGenericMismatch.kt:4:15: error: cannot infer type for type parameter 'T'. Specify it explicitly.\n",
            "val bad = Box(mkOther())\n",
            "              ^^^^^^^\n",
            "CtorNestedGenericMismatch.kt:4:15: error: argument type mismatch: actual type is 'Other<uninferred T (of fun <T> mkOther)>', but 'String' was expected.\n",
            "val bad = Box(mkOther())\n",
            "              ^^^^^^^^^\n",
        )
    );
}
