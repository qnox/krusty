//! Operations over constants fold to their value, as kotlinc's `ConstEvaluationLowering` folds a
//! call to an `@IntrinsicConstEvaluation` builtin (and `==`, `<`, `&&`, ...) whose arguments are
//! all constants, and merges the constant parts of a string template.
use super::common;
use krusty::compilation_target::CompilationTarget;

const STRING_LENGTH_PROGRAM: &str = include_str!("box_regressions/constantStringLength.kt");

fn assert_matches_kotlinc(name: &str, src: &str) {
    let class = format!("{name}Kt");
    common::byte_diff_against_kotlinc_cp(name, src, &class, &[common::stdlib_jar()])
        .expect("the reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc:\n{diff}"));
}

#[test]
fn out_of_bounds_constant_string_reads_follow_the_reference_release() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let source = r#"
const val text = "a🙂"
const val highSurrogate = text[1]
const val lowSurrogate = text.get(2)
const val pastEnd = text[3]
const val negative = text.get(-1)
object Holder {
    const val nested = "bad ${text[4]}"
}
fun runtime(index: Int) = text[index]
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("ConstantStringIndex.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_owned()],
    );
    let reference = common::compiler_errors(&result.reference_stderr);
    let actual = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    let expected_count = if environment_release() >= KotlinVersion::V2_5_0 {
        3
    } else {
        0
    };
    assert_eq!(
        reference.len(),
        expected_count,
        "{}",
        result.reference_stderr
    );
    assert_eq!(common::compiler_errors(&actual), reference);
}

#[test]
fn unsupported_constant_initializer_operations_follow_the_reference_release() {
    let source = r#"
const val plain = 1 + 2
const val selected = if (true) 1 else 2
const val declaredSubject = when (val c = true) { true -> 1; false -> 2 }
const val guarded = try { 1 } catch (e: Exception) { 2 }
val operation: () -> String = "Text"::trim
const val invoked = operation.invoke()
const val template = "${if (true) 1 else 2}"
const val stringLength = "abc".length
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("UnsupportedConstantInitializer.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".to_owned()],
    );
    let reference = common::compiler_errors(&result.reference_stderr);
    let actual = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
    assert_eq!(reference.len(), 5, "{}", result.reference_stderr);
    assert_eq!(common::compiler_errors(&actual), reference);
}

#[test]
fn reading_a_constant_through_a_value_receiver_requires_runtime_evaluation() {
    let source = r#"object Owner { const val value = "OK" }
val alias = Owner
fun receiver() = Owner

const val qualified = Owner.value
const val fromAlias = alias.value
const val fromCall = receiver().value
annotation class Mark(val text: String = Owner.value)
@Mark(Owner.value) fun accepted() {}
@Mark("text: ${alias.value}") fun rejected() {}
annotation class Default(val text: String = alias.value + "!")
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("ValueQualifiedConstant.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".into()],
    );
    assert_eq!(common::compiler_errors(&result.reference_stderr).len(), 4);
    common::expect_identical_rejection(&result, "value-qualified constant reads");
}

#[test]
fn const_initializers_require_a_value_from_java_final_fields() {
    let fields = r#"public interface Fields {
    long LITERAL = 42L;
    long COMPUTED = System.currentTimeMillis();
}"#;
    let cycle = r#"public class Cycle {
    public static final int VALUE = First.VALUE + 1;
}"#;
    let source = r#"const val accepted = Fields.LITERAL
const val rejected = Fields.COMPUTED

class First {
    companion object { const val VALUE = Second.VALUE + 1 }
}
class Second {
    companion object { const val VALUE = Cycle.VALUE + 1 }
}
annotation class Mark(val value: Int)
@Mark(First.VALUE) fun rejectedAnnotation() {}
annotation class Default(val value: Int = Second.VALUE)
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[
            ("Fields.java", fields),
            ("Cycle.java", cycle),
            ("Constants.kt", source),
        ],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".into()],
    );
    assert_eq!(common::compiler_errors(&result.reference_stderr).len(), 5);
    common::expect_identical_rejection(&result, "Java field constant initializers");
}

#[test]
fn a_suppressed_value_receiver_annotation_default_is_accepted() {
    let source = r#"object Owner { const val value = "OK" }
val alias = Owner
@Suppress("ANNOTATION_PARAMETER_DEFAULT_VALUE_MUST_BE_CONSTANT")
annotation class Suppressed(val text: String = alias.value + "!")
annotation class Reported(val text: String = alias.value + "!")
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("SuppressedValueReceiverDefault.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".into()],
    );
    assert_eq!(common::compiler_errors(&result.reference_stderr).len(), 1);
    common::expect_identical_rejection(&result, "suppressed value-receiver annotation default");
}

#[test]
fn a_character_code_constant_is_an_int_that_never_adapts_to_a_narrower_or_wider_type() {
    let source = r#"const val p1: Int = '\n'.code
const val p2: Long = '\n'.code.toLong()
const val e2: Long = '\n'.code
const val e3: Byte = '\n'.code
const val e4: Short = '\n'.code
const val e5: Byte = '\n'.code + 1
const val e6: Long = '\n'.code + 1
const val e7: Short = -'\n'.code
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("CharacterCodeConstantTypes.kt", source)],
        &[common::stdlib_jar()],
        &["-Xrender-internal-diagnostic-names".into()],
    );
    assert_eq!(common::compiler_errors(&result.reference_stderr).len(), 6);
    common::expect_identical_rejection(&result, "character code constant initializer types");
}

#[test]
fn package_kotlin_source_character_factory_matches_kotlinc() {
    let source = r#"package kotlin

fun Char(code: Int): Char = 'b'

const val CH = Char(65)

fun runtimeChar(): Char = Char(65)
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("PackageKotlinCharFactory.kt", source)],
        &[common::stdlib_jar()],
        &[
            "-Xallow-kotlin-package".into(),
            "-XXLanguage:+IntrinsicConstEvaluation".into(),
        ],
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
}

#[test]
fn no_stdlib_character_code_matches_kotlinc() {
    let valid = r#"const val CODE = 'a'.code

annotation class A(val x: Int = 'a'.code)
"#;
    let valid_result =
        common::compiler_diagnostics_with_shared_args(&[("NoStdlibCharCode.kt", valid)], &[], &[]);
    assert_eq!(
        valid_result.reference_code, 0,
        "{}",
        valid_result.reference_stderr
    );
    assert_eq!(
        valid_result.krusty_code, 0,
        "{}",
        valid_result.krusty_stderr
    );

    let invalid = r#"val runtime = 'a'
annotation class B(val x: Int = runtime.code)

@B(runtime.code)
fun f() {}
"#;
    let invalid_result = common::compiler_diagnostics_with_shared_args(
        &[("NoStdlibCharCodeErrors.kt", invalid)],
        &[],
        &[],
    );
    assert_eq!(
        common::compiler_errors(&invalid_result.reference_stderr).len(),
        2
    );
    common::expect_identical_rejection(&invalid_result, "no-stdlib Char.code constant errors");
}

#[test]
fn bound_extension_names_fold_without_eliding_runtime_receiver_effects() {
    common::expect_box_same_as_kotlinc_with_args(
        include_str!("box_regressions/boundExtensionConstantNames.kt"),
        "BoundExtensionConstantNames",
        &["-XXLanguage:+IntrinsicConstEvaluation"],
    );
}

#[test]
fn a_bound_extension_name_folds_but_a_value_bound_member_name_does_not() {
    let source = r#"class Holder {
    fun member() = 1
    val property get() = 1
}
fun Int.extension() = this
val Int.extensionProperty get() = this
fun receiver(): Int = 1
fun holder() = Holder()

const val extensionName = receiver()::extension.name
const val extensionPropertyName = receiver()::extensionProperty.name
const val memberName = holder()::member.name
const val propertyName = holder()::property.name
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("BoundReferenceNames.kt", source)],
        &[common::stdlib_jar()],
        &[
            "-XXLanguage:+IntrinsicConstEvaluation".to_owned(),
            "-Xrender-internal-diagnostic-names".to_owned(),
        ],
    );
    assert_eq!(
        common::compiler_errors(&result.reference_stderr).len(),
        2,
        "{}",
        result.reference_stderr
    );
    common::expect_identical_rejection(&result, "bound reference names");
}

#[test]
fn nonconstant_property_reads_in_constant_initializers() {
    let source = r#"
val code = 65
val margin = "!"
val unsigned = 65u
val computed = 1 + 2
val getter get() = 1
var mutable = 1
val delegated by lazy { 1 }
const val legal = 5
object Holder { val code = 65; const val legal = 2 }
const val character = Char(code)
const val equal = code == code
const val trimmed = "".trimMargin(margin)
const val unsignedAnd = unsigned and unsigned
const val fromComputed = computed + computed
const val fromGetter = getter + code
const val fromMutable = mutable + code
const val fromDelegate = delegated
const val fromObject = Holder.code + Holder.code
const val legalSum = legal + Holder.legal
const val fromOrdinaryCall = ordinary(code)
fun ordinary(value: Int): Int = value
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("NonConstantPropertyReads.kt", source)],
        &[common::stdlib_jar()],
        &[
            "-XXLanguage:+IntrinsicConstEvaluation".to_owned(),
            "-Xrender-internal-diagnostic-names".to_owned(),
        ],
    );
    let reference = common::compiler_errors(&result.reference_stderr);
    assert_eq!(reference.len(), 10, "{}", result.reference_stderr);
    common::expect_identical_rejection(&result, "constant initializer property reads");
}

#[test]
fn intrinsic_and_checked_constant_property_reads_stay_valid() {
    let source = r#"
const val code = '1'.code
const val first = 1u.toUByte()
const val second = 2u.toUShort()
const val equal = first == first
const val render = second.toString()
"#;
    let result = common::compiler_diagnostics_with_shared_args(
        &[("IntrinsicConstPropertyReads.kt", source)],
        &[common::stdlib_jar()],
        &["-XXLanguage:+IntrinsicConstEvaluation".to_owned()],
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
}

#[test]
fn unsigned_bitwise_constants_compile_on_both_compilers() {
    let source = include_str!("box_regressions/constantUnsignedBitwise.kt");
    let result = common::compiler_diagnostics_with_shared_args(
        &[("constantUnsignedBitwise.kt", source)],
        &[common::stdlib_jar()],
        &["-XXLanguage:+IntrinsicConstEvaluation".to_owned()],
    );
    assert_eq!(result.reference_code, 0, "{}", result.reference_stderr);
    assert_eq!(result.krusty_code, 0, "{}", result.krusty_stderr);
}

#[test]
fn a_string_literal_length_and_a_const_initializer_follow_the_reference_release() {
    let class = "ConstantStringLengthKt";
    let source = STRING_LENGTH_PROGRAM;
    let pair = common::ModuleClassPair::compile(&[("ConstantStringLength.kt", source)], class);
    for name in ["literalStringLength", "constantStringLength"] {
        let (reference, actual) = pair.method_code(class, name);
        assert_eq!(actual, reference, "{name}");
    }
}

#[test]
fn javascript_string_lengths_use_the_reference_operation() {
    let reference = linked_string_length_reference(CompilationTarget::Js);
    let actual = common::compile_js_in_process(STRING_LENGTH_PROGRAM, "ConstantStringLength")
        .expect("krusty's JavaScript program");
    let returns = |program: &str, name: &str| {
        let (_, body) = program
            .split_once(&format!("function {name}() {{"))
            .unwrap_or_else(|| panic!("missing JavaScript function {name}"));
        let value = body
            .lines()
            .map(str::trim)
            .find_map(|line| line.strip_prefix("return ")?.strip_suffix(';'))
            .unwrap_or_else(|| panic!("missing return in {name}"));
        (value.parse::<i32>().ok(), value.ends_with(".length"))
    };
    let literal = returns(&reference, "literalStringLength");
    assert!(matches!(literal, (Some(3), false) | (None, true)));
    assert_eq!(returns(&actual, "literalStringLength"), literal);
    assert_eq!(
        returns(&reference, "constantStringLength"),
        (Some(3), false)
    );
    assert_eq!(returns(&actual, "constantStringLength"), (Some(3), false));
}

fn linked_string_length_reference(target: CompilationTarget) -> String {
    let work = common::scratch_dir().expect("a reference comparison directory");
    let input = work.join("ConstantStringLength.kt");
    std::fs::write(
        &input,
        format!("{STRING_LENGTH_PROGRAM}\nfun main() {{ println(box()) }}\n"),
    )
    .expect("write the reference program");
    let (library, klib) =
        crate::reference_invocation_support::run_reference(target, &work, &[input], &[], false)
            .expect("the reference compiler");
    assert_eq!(library.status, 0, "{}", library.stderr);
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(target).expect("the target's stdlib");
    let output = work.join("linked");
    let mut args = vec![
        "-Xir-produce-js".to_owned(),
        format!("-Xinclude={}", klib.display()),
        "-libraries".to_owned(),
        stdlib.display().to_string(),
        "-ir-output-dir".to_owned(),
        output.display().to_string(),
        "-ir-output-name".to_owned(),
        "reference".to_owned(),
    ];
    let artifact = match target {
        CompilationTarget::Js => "reference.js",
        CompilationTarget::WasmJs => {
            args.extend(["-Xwasm-target=wasm-js".into(), "-Xwasm-generate-wat".into()]);
            "reference.wat"
        }
        CompilationTarget::WasmWasi => {
            args.extend([
                "-Xwasm-target=wasm-wasi".into(),
                "-Xwasm-generate-wat".into(),
            ]);
            "reference.wat"
        }
        _ => unreachable!("only the JS and Wasm targets link these reference KLIBs"),
    };
    let (status, diagnostics) =
        common::kotlinc_server::kotlinc_compile_for_target(target, &args, None, None)
            .expect("the reference linker");
    assert_eq!(status, 0, "{diagnostics}");
    let linked = std::fs::read_to_string(output.join(artifact)).expect("linked reference artifact");
    std::fs::remove_dir_all(work).expect("remove the reference comparison directory");
    linked
}

#[test]
fn wasm_string_lengths_use_the_reference_operation() {
    use krusty::backend::Entry;
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
    use krusty_wasm::{WasmBackend, WasmTarget};

    let folded_literal = STRING_LENGTH_PROGRAM.replace(
        "fun literalStringLength(): Int = \"a🙂\".length",
        "fun literalStringLength(): Int = 3",
    );
    let folded_initializer = STRING_LENGTH_PROGRAM.replace(
        "const val UTF16_LENGTH = \"a🙂\".length",
        "const val UTF16_LENGTH = 3",
    );
    assert_ne!(folded_literal, STRING_LENGTH_PROGRAM);
    assert_ne!(folded_initializer, STRING_LENGTH_PROGRAM);

    for (target, reference_target) in [
        (WasmTarget::Js, CompilationTarget::WasmJs),
        (WasmTarget::Wasi, CompilationTarget::WasmWasi),
    ] {
        let reference = linked_string_length_reference(reference_target);
        assert!(wasm_returns_folded_length(
            &reference,
            "constantStringLength"
        ));
        let folds_literal = wasm_returns_folded_length(&reference, "literalStringLength");
        let backend = WasmBackend::new(target).with_entry(Entry::Box);
        let stdlib = krusty::toolchain::kotlin_stdlib_klib(reference_target)
            .expect("the exact target's stdlib");
        let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
            stdlib,
            KlibStdlibSemantics::Wasm,
        )])
        .expect("open the target stdlib");
        let emit = |source| {
            let report = common::emit_in_process(
                source,
                "ConstantStringLength",
                Box::new(libraries.for_compilation()),
                &backend,
            );
            assert!(!report.has_errors, "{:?}", report.diagnostics);
            report
                .artifacts
                .into_iter()
                .find_map(|(name, bytes)| name.ends_with(".wasm").then_some(bytes))
                .expect("generated Wasm program")
        };
        let actual = emit(STRING_LENGTH_PROGRAM);
        // A folded read yields the same Wasm program as spelling the constant directly.
        assert_eq!(
            actual == emit(&folded_literal),
            folds_literal,
            "{} body",
            target.name()
        );
        assert!(
            actual == emit(&folded_initializer),
            "{} const initializer",
            target.name()
        );
    }
}

fn wasm_returns_folded_length(program: &str, name: &str) -> bool {
    let (_, body) = program
        .split_once(&format!("(func ${name}___"))
        .unwrap_or_else(|| panic!("missing Wasm function {name}"));
    let (body, _) = body
        .split_once("return)")
        .expect("the length function returns");
    let code = body
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    if code == ["i32.const 3"] {
        return true;
    }
    assert!(
        code.iter().any(
            |line| line.starts_with("call $kotlin.String.<get-length>___")
                || (line.starts_with("struct.get ")
                    && line.contains("name: length, type: kotlin.Int"))
        ),
        "{name} contains neither a constant nor a string length read: {code:?}"
    );
    false
}

#[test]
fn builtin_operations_over_constants_fold() {
    assert_matches_kotlinc(
        "FoldedOperations",
        "fun sink(value: Any?) {}\n\
         fun arithmetic() {\n\
         \x20   sink(1 + 2)\n\
         \x20   sink(2147483647 - 2)\n\
         \x20   sink(2147483647 + 1)\n\
         \x20   sink(3L * 4)\n\
         \x20   sink(7 % 2)\n\
         \x20   sink(1.0 + 2)\n\
         \x20   sink(0.1 + 0.2)\n\
         \x20   sink(7.0 / 0)\n\
         \x20   sink(-(3))\n\
         \x20   sink(1 shl 33)\n\
         \x20   sink(-8 ushr 1)\n\
         \x20   sink(-8L shr 65)\n\
         \x20   sink(0x7f.inv())\n\
         \x20   sink(6 and 3 or 8 xor 1)\n\
         }\n\
         fun conversions() {\n\
         \x20   sink(300.toByte())\n\
         \x20   sink(70000.toShort())\n\
         \x20   sink(10.toLong())\n\
         \x20   sink(2.5.toInt())\n\
         \x20   sink(1e20.toLong())\n\
         \x20   sink(65.toChar())\n\
         \x20   sink('a' + 1)\n\
         \x20   sink('b' - 'a')\n\
         }\n\
         fun comparisons() {\n\
         \x20   sink(1 < 2)\n\
         \x20   sink('a' >= 'b')\n\
         \x20   sink(5 == 5)\n\
         \x20   sink(1.0 == 1.0)\n\
         \x20   sink(true && false)\n\
         \x20   sink(true || false)\n\
         \x20   sink(!true)\n\
         \x20   sink(true xor false)\n\
         \x20   sink(3.compareTo(4))\n\
         \x20   sink(true.compareTo(false))\n\
         }\n\
         fun strings() {\n\
         \x20   sink(\"abc\".length)\n\
         \x20   sink(\"x\".plus(null))\n\
         \x20   sink(\"x\".plus(1 + 2))\n\
         \x20   sink(\"abc\"[1])\n\
         \x20   sink(\"abc\".get(0))\n\
         \x20   sink(\"\\uD83D\\uDE00\"[1])\n\
         }\n\
         fun equalities() {\n\
         \x20   sink(null == null)\n\
         \x20   sink(\"a\" == null)\n\
         \x20   sink(null != \"a\")\n\
         \x20   sink(\"a\" == \"a\")\n\
         \x20   sink(\"a\" != \"b\")\n\
         \x20   sink('a' == 'a')\n\
         \x20   sink(0.0 == -0.0)\n\
         }\n",
    );
}

#[test]
fn numeric_step_folding_follows_the_reference_release() {
    assert_matches_kotlinc(
        "ConstantNumericStepParity",
        r#"fun narrow() = Byte.MAX_VALUE.inc()
fun intStep() = Int.MAX_VALUE.inc()
fun character() = Char.MAX_VALUE.inc()
fun doubleStep() = 0.5.inc()
fun unsigned() = 0u.dec().toLong()
fun unsignedLong() = ULong.MAX_VALUE.inc()
fun unsignedByte() = UByte.MAX_VALUE.inc()
fun unsignedShort() = 0u.toUShort().dec()
"#,
    );
}

/// A builtin's `toString`, `equals` and `compareTo` are `@IntrinsicConstEvaluation` too, so a call
/// on constant operands folds: `(1 == 2).toString()` is `"false"`, not `String.valueOf(false)`.
/// `equals` is the boxed value's (`1.equals(1L)` and `1.0.equals(-0.0)` are false, NaN equals
/// itself), `String.compareTo` is Java's unit difference, an unsigned `compareTo` orders unsigned
/// values, and `<` over a selected `compareTo` folds with it. `hashCode` is not intrinsic-const,
/// and a non-constant operand keeps the call.
#[test]
fn builtin_member_calls_over_constants_fold() {
    assert_matches_kotlinc(
        "FoldedMemberCalls",
        "fun sink(value: Any?) {}\n\
         fun strings(x: Int, s: String) {\n\
         \x20   sink((1 == 2).toString())\n\
         \x20   sink((1 + 2).toString())\n\
         \x20   sink((1 < 2).toString())\n\
         \x20   sink(2.5.toString())\n\
         \x20   sink((-0.0).toString())\n\
         \x20   sink((1.0 / 0.0).toString())\n\
         \x20   sink(1.5f.toString())\n\
         \x20   sink('c'.toString())\n\
         \x20   sink(1L.toString())\n\
         \x20   sink(3.toShort().toString())\n\
         \x20   sink(\"ab\".toString())\n\
         \x20   sink(\"abc\"[1].toString())\n\
         \x20   sink(null.toString())\n\
         \x20   sink(1u.toString())\n\
         \x20   sink(2147483647.toString())\n\
         \x20   sink(\"x\" + true.toString())\n\
         \x20   sink(x.toString())\n\
         \x20   sink(s.toString())\n\
         }\n\
         fun equalities(x: Int) {\n\
         \x20   sink(1.equals(2))\n\
         \x20   sink(1.equals(1L))\n\
         \x20   sink(1.equals(\"1\"))\n\
         \x20   sink(1.toByte().equals(1))\n\
         \x20   sink(1.0.equals(-0.0))\n\
         \x20   sink((0.0 / 0.0).equals(0.0 / 0.0))\n\
         \x20   sink(1.0f.equals(1.0f))\n\
         \x20   sink('a'.equals('a'))\n\
         \x20   sink(true.equals(false))\n\
         \x20   sink(\"a\".equals(\"a\"))\n\
         \x20   sink(\"a\".equals(null))\n\
         \x20   sink(1u.equals(1u))\n\
         \x20   sink(1.hashCode())\n\
         \x20   sink(x.equals(1))\n\
         }\n\
         fun comparisons(s: String) {\n\
         \x20   sink(\"abc\".compareTo(\"abd\"))\n\
         \x20   sink(\"b\".compareTo(\"abc\"))\n\
         \x20   sink(\"ab\".compareTo(\"abc\"))\n\
         \x20   sink(\"a\" < \"b\")\n\
         \x20   sink(1u.compareTo(2u))\n\
         \x20   sink(10L.compareTo(3))\n\
         \x20   sink('a'.compareTo('b'))\n\
         \x20   sink(s.compareTo(\"a\"))\n\
         }\n",
    );
}

/// The unsigned value classes' operations and conversions, the signed-to-unsigned conversions,
/// and `floorDiv`/`mod` are `@IntrinsicConstEvaluation` stdlib declarations, so they fold over
/// constants like the builtins: `1u + 2u` is `iconst_3`, `3.toUInt()` is `iconst_3`, and
/// `(7u / 2u).toString()` is `ldc "3"`. Mixed widths compute at the wider operand type and wrap
/// at the declared result width (`ULong.MAX_VALUE * ULong.MAX_VALUE` is `1uL`), a
/// floating value converts to an unsigned type saturating, and a division by zero or a
/// non-constant operand keeps the call.
#[test]
fn unsigned_and_floor_operations_over_constants_fold() {
    assert_matches_kotlinc(
        "FoldedNumericCalls",
        "fun sink(value: Any?) {}\n\
         fun unsigned() {\n\
         \x20   sink(1u + 2u)\n\
         \x20   sink((5u - 7u).toString())\n\
         \x20   sink((7u / 2u).toString())\n\
         \x20   sink(5u.rem(3u))\n\
         \x20   sink(2u * 3u - 1u)\n\
         \x20   sink(1uL + 2uL)\n\
         \x20   sink(18446744073709551615uL * 18446744073709551615uL)\n\
         \x20   sink((0uL - 18446744073709551615uL).toString())\n\
         \x20   sink(18446744073709551615uL * 4294967295u)\n\
         \x20   sink(3.toUByte() + 4.toUByte())\n\
         \x20   sink(300u.mod(7.toUByte()))\n\
         \x20   sink(7u.floorDiv(2u))\n\
         \x20   sink(1u.compareTo(2.toUByte()))\n\
         \x20   sink(1u.inv())\n\
         \x20   sink((0xF0u and 0x3Cu).toString())\n\
         \x20   sink((1u shl 3).toString())\n\
         \x20   sink((1u shr 1).toString())\n\
         }\n\
         fun conversions() {\n\
         \x20   sink(3.toUInt())\n\
         \x20   sink(200.toUByte().toString())\n\
         \x20   sink(7.toUShort().toString())\n\
         \x20   sink((-1).toByte().toUInt())\n\
         \x20   sink(4294967295u.toInt())\n\
         \x20   sink(5u.toLong())\n\
         \x20   sink(1u.toULong().toString())\n\
         \x20   sink((-3.5).toUInt())\n\
         \x20   sink(1e30.toULong())\n\
         \x20   sink(18446744073709551615uL.toDouble())\n\
         \x20   sink(3u.toFloat())\n\
         }\n\
         fun floors(x: Int) {\n\
         \x20   sink(7L.floorDiv(2))\n\
         \x20   sink((-7).floorDiv(2))\n\
         \x20   sink((-7).mod(3))\n\
         \x20   sink(7.mod(-3L))\n\
         \x20   sink((-7L).mod(3))\n\
         \x20   sink((-9223372036854775807L - 1L).floorDiv(-1L))\n\
         \x20   sink((-9223372036854775807L - 1L).mod(-1L))\n\
         \x20   sink(1.toByte().floorDiv(2.toShort()))\n\
         \x20   sink(7.5.mod(2.0))\n\
         \x20   sink((-7.5).mod(2.0))\n\
         \x20   sink(7.5f.mod(2f))\n\
         \x20   sink(7.floorDiv(0))\n\
         \x20   sink(x.floorDiv(2))\n\
         }\n",
    );
}

#[test]
fn operations_kotlinc_cannot_evaluate_stay_operations() {
    assert_matches_kotlinc(
        "UnfoldedOperations",
        "fun sink(value: Any?) {}\n\
         fun f(x: Int) {\n\
         \x20   sink(7 / 0)\n\
         \x20   sink(7L % 0L)\n\
         \x20   sink(\"abc\"[5])\n\
         \x20   sink(\"abc\"[-1])\n\
         \x20   sink(\"abc\"[x])\n\
         \x20   sink(\"abc\" === \"abc\")\n\
         \x20   sink(x + 1 + 2)\n\
         \x20   sink(1 + 2 + x)\n\
         }\n",
    );
}

/// A safe call's selector reads the receiver's temporary, not the receiver expression, so a
/// constant receiver does not make `String.get`/`String.length` intrinsic-const: kotlinc keeps the
/// `charAt`/`length` calls (`primitiveTypes/kt4098.kt`), while the receiver itself, and the same
/// operations without the safe call, still fold. The temporary also hides the receiver's shape:
/// `Direction.LEFT?.name` calls `name()` although `Direction.LEFT.name` folds to `"LEFT"`.
/// `ordinal` never folds, through a safe call or not.
#[test]
fn a_safe_call_over_a_constant_receiver_stays_a_call() {
    const SOURCE: &str = "package store\n\
         enum class Direction { LEFT, RIGHT }\n\
         fun sink(value: Any?) {}\n\
         fun discarded() {\n\
         \x20   \"123456\"?.get(0)!!.toInt()\n\
         \x20   \"123456\"?.get(0)\n\
         \x20   \"123456\"?.length\n\
         \x20   (\"12\" + \"34\")?.length\n\
         \x20   Direction.LEFT?.name\n\
         \x20   Direction.LEFT?.ordinal\n\
         }\n\
         fun used() {\n\
         \x20   sink(\"123456\"?.get(0))\n\
         \x20   sink(\"123456\"?.length)\n\
         \x20   sink(5?.plus(1))\n\
         \x20   sink(\"123456\".length)\n\
         \x20   sink(\"123456\"[0])\n\
         \x20   sink((\"12\" + \"34\")?.length)\n\
         \x20   sink(Direction.LEFT?.name)\n\
         \x20   sink(Direction.LEFT.name)\n\
         \x20   sink(Direction.LEFT?.ordinal)\n\
         \x20   sink(Direction.LEFT.ordinal)\n\
         }\n";
    common::byte_diff_against_kotlinc_cp(
        "SafeCallConstantReceiver",
        SOURCE,
        "store/SafeCallConstantReceiverKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| {
        panic!("store/SafeCallConstantReceiverKt differs from kotlinc:\n{diff}")
    });
}

#[test]
fn constant_template_parts_merge() {
    assert_matches_kotlinc(
        "FoldedTemplates",
        "fun sink(value: Any?) {}\n\
         fun f(x: Int, s: String) {\n\
         \x20   sink(\"a${1}b${x}c${2 + 3}d$s\")\n\
         \x20   sink(\"$x${'q'}${true}${1.5}${null}\")\n\
         \x20   sink(\"${1L}${1.0f}${-0.0}\")\n\
         \x20   sink(\"pre${\"\"}$x\")\n\
         }\n",
    );
}

/// A condition folded to a constant still marks its source line, on a `nop`, before the branch is
/// decided statically, as kotlinc's `visitWhen` does.
#[test]
fn a_folded_condition_keeps_its_line_on_a_nop() {
    assert_matches_kotlinc(
        "FoldedConditions",
        "fun sink(value: Any?) {}\n\
         fun f(x: Int) {\n\
         \x20   if (1 != 0) {\n\
         \x20   }\n\
         \x20   if (2 < 1) sink(x) else sink(1)\n\
         \x20   if (x > 3) {\n\
         \x20       sink(0)\n\
         \x20   } else if ('a' == 'b') {\n\
         \x20       sink(1)\n\
         \x20   } else {\n\
         \x20       sink(x)\n\
         \x20   }\n\
         \x20   sink(if (true && x > 0) 1 else 2)\n\
         }\n",
    );
}

#[test]
fn folded_values_are_kotlin_values() {
    let src = "var failed = \"\"\n\
               fun check(case: Int, ok: Boolean) { if (!ok) failed += \" $case\" }\n\
               fun box(): String {\n\
               \x20   val nan = 0.0 / 0.0\n\
               \x20   check(1, (-2147483647 - 1) / -1 == -2147483647 - 1)\n\
               \x20   check(2, (-2147483647 - 1) % -1 == 0)\n\
               \x20   check(3, !(0.0 / 0.0 < 1.0))\n\
               \x20   check(4, !(0.0 / 0.0 == 0.0 / 0.0))\n\
               \x20   check(5, 0.0 == -0.0)\n\
               \x20   check(6, (0.0 / 0.0).compareTo(1.0) == 1)\n\
               \x20   check(7, (-0.0).compareTo(0.0) == -1)\n\
               \x20   check(8, 1 shl 33 == 2)\n\
               \x20   check(9, -1 ushr 28 == 15)\n\
               \x20   check(10, -1L ushr 60 == 15L)\n\
               \x20   check(11, 'a' + 2 == 'c')\n\
               \x20   check(12, 'c' - 'a' == 2)\n\
               \x20   check(13, 300.toByte() == 44.toByte())\n\
               \x20   check(14, (-1.5).toInt() == -1)\n\
               \x20   check(15, 1e20.toInt() == 2147483647)\n\
               \x20   check(16, nan.toLong() == 0L)\n\
               \x20   check(17, \"\\uD83D\\uDE00\".length == 2)\n\
               \x20   check(18, (1 == 2).toString() == \"false\")\n\
               \x20   check(19, !1.equals(1L) && (0.0 / 0.0).equals(0.0 / 0.0) && !0.0.equals(-0.0))\n\
               \x20   check(20, \"b\".compareTo(\"abc\") == 1 && \"ab\".compareTo(\"abcd\") == -2)\n\
               \x20   check(21, 4294967295u.compareTo(1u) == 1 && 4294967295u.toString() == \"4294967295\")\n\
               \x20   check(22, null.toString() == \"null\" && (-0.0).toString() == \"-0.0\")\n\
               \x20   check(23, 5u - 7u == 4294967294u && 300u.mod(7.toUByte()) == 6.toUByte())\n\
               \x20   check(24, (-7).floorDiv(2) == -4 && (-7).mod(3) == 2 && 7.mod(-3L) == -2L)\n\
               \x20   check(25, (-1).toByte().toUInt() == 4294967295u && (-3.5).toUInt() == 0u)\n\
               \x20   check(26, (-7.5).mod(2.0) == 0.5 && 18446744073709551615uL.toDouble() == 1.8446744073709552E19)\n\
               \x20   check(27, 18446744073709551615uL * 18446744073709551615uL == 1uL && 0uL - 18446744073709551615uL == 1uL)\n\
               \x20   check(28, (-9223372036854775807L - 1L).floorDiv(-1L) == -9223372036854775807L - 1L && (-9223372036854775807L - 1L).mod(-1L) == 0L)\n\
               \x20   if (failed.length > 0) return \"failed$failed\"\n\
               \x20   return \"${1.0f / 3}|${1e7}|${1e-4}|${100.0}|${'x'}${true}${null}|${7L * 3}\"\n\
               }\n";
    let actual = common::compile_and_run_box(
        src,
        "constant_evaluation",
        &[common::stdlib_jar()],
        Some(&common::jdk_modules()),
    )
    .expect("the source compiles and the JVM runner is provisioned");
    assert_eq!(actual, "0.33333334|1.0E7|1.0E-4|100.0|xtruenull|21");
}

/// kotlinc's exit code and complete stderr for `src` compiled on its own with the stdlib.
fn kotlinc_diagnostics(tag: &str, src: &str) -> (i32, String) {
    let root = common::scratch_dir()
        .expect("a scratch directory is available")
        .join(format!("constant_evaluation_{tag}"));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("classes")).expect("create the kotlinc output directory");
    let source = root.join("Probe.kt");
    std::fs::write(&source, src).expect("write the probe source");
    common::kotlinc_compile(&[
        "-d".to_string(),
        root.join("classes").to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        source.to_string_lossy().into_owned(),
    ])
    .expect("the reference kotlinc is provisioned")
}

#[test]
fn overflowing_constant_arithmetic_folds_without_a_diagnostic() {
    let src = "const val WRAPPED = 2147483647 + 1\n\
               const val LONG_WRAPPED: Long = 9223372036854775807L * 2\n\
               val shifted = 1 shl 40\n\
               fun negated(): Int = -(-2147483647 - 1)\n";
    assert_eq!(kotlinc_diagnostics("overflow", src), (0, String::new()));
    let krusty = common::compile_in_process_diagnostics(
        src,
        "Overflow",
        &[common::stdlib_jar()],
        Some(&common::jdk_modules()),
    );
    assert_eq!(krusty, Vec::<String>::new());
    assert_matches_kotlinc("FoldedOverflow", src);
}

/// The program both cases compile: the raw bits of NaN constants of each sign.
const NAN_CONSTANTS: &str = "const val positiveFloat = 0.0f / 0.0f
const val negativeFloat = -(0.0f / 0.0f)
const val positiveDouble = 0.0 / 0.0
const val negativeDouble = -(0.0 / 0.0)
fun box(): String = listOf(
    positiveFloat.toRawBits().toLong(),
    negativeFloat.toRawBits().toLong(),
    positiveDouble.toRawBits(),
    negativeDouble.toRawBits(),
).joinToString()
";

/// Under `+NormalizeNaNValuesInConstContext` every NaN a constant evaluates to is the canonical
/// NaN of its type, whatever sign the arithmetic produced.
#[test]
fn a_nan_constant_is_canonical_when_the_feature_is_enabled() {
    let source = format!("// LANGUAGE: +NormalizeNaNValuesInConstContext\n{NAN_CONSTANTS}");
    assert_eq!(
        common::expect_box_run_with_stdlib(&source, "NanConstantsOn"),
        "2143289344, 2143289344, 9221120237041090560, 9221120237041090560"
    );
}

/// Without the feature a NaN constant keeps the sign bit its arithmetic gave it, so negating a
/// NaN constant changes its bits.
#[test]
fn a_nan_constant_keeps_the_bits_of_its_arithmetic_when_the_feature_is_disabled() {
    let source = format!("// LANGUAGE: -NormalizeNaNValuesInConstContext\n{NAN_CONSTANTS}");
    let answer = common::expect_box_run_with_stdlib(&source, "NanConstantsOff");
    let bits: Vec<i64> = answer
        .split(", ")
        .map(|bits| bits.parse().expect("raw bits"))
        .collect();
    assert_eq!(bits.len(), 4, "{answer}");
    assert_ne!(bits[0], bits[1], "float NaN constants: {answer}");
    assert_ne!(bits[2], bits[3], "double NaN constants: {answer}");
}

/// A builtin's `toString` and `String.length` are intrinsic-const in an annotation argument too,
/// with no language feature: the argument is the evaluated text.
#[test]
fn builtin_to_string_and_length_are_annotation_constants() {
    const SRC: &str = r#"
@Retention(AnnotationRetention.RUNTIME)
annotation class Texts(vararg val values: String)
@Retention(AnnotationRetention.RUNTIME)
annotation class Size(val value: Int)
@Texts("abc".length.toString(), 1.toString(), 1.5.toString(), true.toString(), 'c'.toString(),
    (1 + 2L).toString(), "s".toString(), 2.5f.toString())
@Size("abcd".length)
class Annotated
fun box(): String {
    val texts = Annotated::class.java.getAnnotation(Texts::class.java).values.joinToString()
    if (texts != "3, 1, 1.5, true, c, 3, s, 2.5") return texts
    val size = Annotated::class.java.getAnnotation(Size::class.java).value
    return if (size == 4) "OK" else "size $size"
}
"#;
    common::expect_box_same_as_kotlinc(SRC, "BuiltinToStringAnnotationConstant");
}

#[test]
fn numeric_step_constant_contexts_follow_the_intrinsic_evaluation_feature() {
    use krusty::kotlin_version::{environment_release, KotlinVersion};

    let source = r#"
const val narrow: Byte = Byte.MAX_VALUE.inc()
const val char = Char.MIN_VALUE.dec()
const val big = Long.MAX_VALUE.inc()
const val floats = Float.NaN.inc()
const val unsigned = UInt.MAX_VALUE.inc()
const val smallUnsigned = UByte.MIN_VALUE.dec()
const val narrowUnsigned = 255u.toUByte().inc()
const val narrowShortUnsigned = 1u.toUShort().dec().dec()
const val unsignedToLong = UInt.MAX_VALUE.toLong()
const val unsignedToULong = UInt.MAX_VALUE.toULong()
const val unsignedToDouble = ULong.MAX_VALUE.toDouble()
const val floatingToUnsigned = Double.POSITIVE_INFINITY.toUInt()
annotation class StepAnn(val value: Int)
@StepAnn(2.dec()) class Annotated
"#;
    let enabled_by_default = environment_release() >= KotlinVersion::V2_5_0;
    for (feature, enabled) in [
        (None, enabled_by_default),
        (Some("+"), true),
        (Some("-"), false),
    ] {
        let mut flags = vec!["-Xrender-internal-diagnostic-names".to_owned()];
        if let Some(feature) = feature {
            flags.push(format!("-XXLanguage:{feature}IntrinsicConstEvaluation"));
        }
        let result = common::compiler_diagnostics_with_shared_args(
            &[("ConstantNumericStepContexts.kt", source)],
            &[common::stdlib_jar()],
            &flags,
        );
        let reference = common::compiler_errors(&result.reference_stderr);
        let actual = format!("{}{}", result.krusty_stderr, result.krusty_stdout);
        assert_eq!(
            reference.len(),
            if enabled { 0 } else { 13 },
            "{}",
            result.reference_stderr,
        );
        assert_eq!(common::compiler_errors(&actual), reference);
    }
    if enabled_by_default {
        assert_matches_kotlinc("ConstantNumericStepContexts", source);
    }
}

#[test]
fn numeric_step_annotation_defaults_use_the_checked_constant_context() {
    let source = r#"
annotation class StepAnn(val value: Int = 1.inc().dec())
@StepAnn class UsesDefault
@StepAnn(2.dec()) class UsesExplicit

fun box(): String {
    val constructed = StepAnn()
    return if (constructed.value == 1) "OK" else "unexpected default"
}
"#;
    common::expect_box_same_as_kotlinc_with_args(
        source,
        "NumericStepAnnotationDefaults",
        &["-XXLanguage:+IntrinsicConstEvaluation"],
    );
}

#[test]
fn numeric_steps_preserve_non_constant_annotation_receiver_diagnostics() {
    let source = r#"
val runtime = 3
annotation class StepAnn(val value: Int)
@StepAnn(runtime.inc()) class Direct
@StepAnn(runtime.inc().dec()) class Nested
"#;
    let flags = [
        "-Xrender-internal-diagnostic-names",
        "-XXLanguage:+IntrinsicConstEvaluation",
    ]
    .map(str::to_owned);
    let diagnostics = common::compiler_diagnostics_with_shared_args(
        &[("NumericStepAnnotationReceivers.kt", source)],
        &[common::stdlib_jar()],
        &flags,
    );
    let expected = [4, 5].map(|line| common::CompilerError {
        file: "NumericStepAnnotationReceivers.kt".to_owned(),
        line,
        column: 10,
        message: "[NON_CONST_VAL_USED_IN_CONSTANT_EXPRESSION] Only 'const val' can be used in constant expressions.".to_owned(),
    });
    let actual = format!("{}{}", diagnostics.krusty_stderr, diagnostics.krusty_stdout);
    assert_eq!(
        common::compiler_errors(&diagnostics.reference_stderr),
        expected
    );
    assert_eq!(common::compiler_errors(&actual), expected);
}
