//! A class type argument bound to a Java platform type keeps its mark through a non-null bound:
//! `C<String!>.v` is `String!` for `class C<T : Any>(val v: T)`, so a read that reaches a non-null
//! receiver is checked and named `<get-v>(...)`, as kotlinc does.
use super::common;

const SOURCE: &str = r#"class C<T : Any>(val v: T)

class D<T>(val v: T)

fun <T : Any> make(t: T) = C(t)

fun inferred(): Boolean {
    val c = C(System.lineSeparator())
    return c.v.isEmpty()
}

fun direct(): Boolean = C(System.lineSeparator()).v.isEmpty()

fun viaCall(): Boolean = make(System.lineSeparator()).v.isEmpty()

fun unbounded(): Boolean = D(System.lineSeparator()).v.isEmpty()

fun result(): String = C(System.lineSeparator()).v

fun box(): String {
    if (inferred()) return "fail inferred"
    if (direct()) return "fail direct"
    if (viaCall()) return "fail viaCall"
    if (unbounded()) return "fail unbounded"
    return if (result().length > 0) "OK" else "fail result"
}
"#;

#[test]
fn a_class_type_argument_keeps_its_platform_mark_through_a_non_null_bound() {
    common::assert_class_code_matches_kotlinc(
        "PlatformClassTypeArgumentMember",
        SOURCE,
        "PlatformClassTypeArgumentMemberKt",
    );
}

/// A Java `@NotNull T` is `T & Any`: bound to `String!` it reads `String`, unlike the flexible read
/// of a Kotlin `T : Any` above. An override taking `String?` therefore overrides nothing.
#[test]
fn a_java_not_null_type_variable_bound_to_a_platform_type_stays_non_null() {
    let annotations = krusty::toolchain::dist_jar("annotations-13.0.jar")
        .expect("the reference distribution carries the JetBrains annotations");
    let (library, _) = common::javac_compile(
        &[
            (
                "A.java".to_owned(),
                "import org.jetbrains.annotations.*;\n\
                 public interface A<T> { void foo(@NotNull T x, @Nullable T y); }\n"
                    .to_owned(),
            ),
            (
                "B1.java".to_owned(),
                "public interface B1 extends A<String> {}\n".to_owned(),
            ),
        ],
        std::slice::from_ref(&annotations),
    )
    .expect("javac builds the Java fixture");
    let result = common::compiler_diagnostics(
        &[(
            "Main.kt",
            "interface C3 : B1 {\n    override fun foo(x: String?, y: String?)\n}\n",
        )],
        &[library, common::stdlib_jar(), annotations],
    );
    common::expect_identical_rejection(&result, "JavaNotNullTypeVariableOverride");
}
