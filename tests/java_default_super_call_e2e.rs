use super::common;

const JAVA_INTERFACE: &str = "\
public interface JavaInterface {
    default String test() { return \"OK\"; }
    default String overridden() { return \"OK\"; }
}
";

const KOTLIN: &str = "\
// LANGUAGE: -AllowSuperCallToJavaInterface -JvmDefaultEnableByDefault
interface KotlinInterface : JavaInterface {
    fun direct() {
        super.test()
        object {
            fun nested() {
                super@KotlinInterface.test()
            }
        }
    }

    override fun overridden(): String = \"kotlin\"
    fun overriddenCall() = super.overridden()
}

open class KotlinClass : JavaInterface {
    fun direct() = super.test()
}

class IndirectClass : KotlinInterface {
    fun direct() = super.test()
}
";

/// kotlinc reports the call to a JVM default member of a Java interface at the called name, from
/// an interface and from an object nested in it, while the language feature and the `-jvm-default`
/// mode that would allow it are both off. A class takes the same call, and so does a call to a
/// Kotlin override. The comparison with kotlinc is the diagnostics lane's
/// `j+k/defaultMethods_before.kt`: a feature the reference compiler's own test infrastructure
/// disables cannot be disabled on its command line.
#[test]
fn a_kotlin_interface_cannot_call_a_java_default_member_through_super_without_the_feature() {
    let blocks = common::krusty_error_blocks_with_args(
        &[("JavaInterface.java", JAVA_INTERFACE), ("Use.kt", KOTLIN)],
        &[],
    );
    let message = "calling JVM-default members via super is supported only in Kotlin 2.1 and later, or with -jvm-default=enable/no-compatibility.";
    assert_eq!(
        blocks,
        [
            format!("Use.kt:4:15: {message}"),
            format!("Use.kt:7:39: {message}"),
            format!("Use.kt:13:34: {message}"),
        ]
    );
}

/// With the feature on (the default) the same program has no error.
#[test]
fn a_kotlin_interface_calls_a_java_default_member_through_super_by_default() {
    let kotlin = KOTLIN.replacen(
        "// LANGUAGE: -AllowSuperCallToJavaInterface -JvmDefaultEnableByDefault\n",
        "",
        1,
    );
    let blocks = common::krusty_error_blocks_with_args(
        &[("JavaInterface.java", JAVA_INTERFACE), ("Use.kt", &kotlin)],
        &[],
    );
    assert_eq!(blocks, Vec::<String>::new());
}
