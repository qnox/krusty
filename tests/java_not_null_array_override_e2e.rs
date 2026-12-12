//! `Array<out String>` overrides a Java `@NotNull String[]`. The annotation qualifies the array
//! component, so the array stays the flexible Java array `Array<(out) String>!`. `Array<Int>` does
//! not override it. kotlinc reports that one return-type mismatch and no abstract-member error.

use super::common;

const NOT_NULL: &str = "\
package org.jetbrains.annotations;\n\
import java.lang.annotation.*;\n\
@Retention(RetentionPolicy.CLASS)\n\
@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.LOCAL_VARIABLE, ElementType.TYPE_USE})\n\
public @interface NotNull {}\n";

const NAMES: &str = "\
import org.jetbrains.annotations.NotNull;\n\
public abstract class Names {\n\
    public abstract @NotNull String[] getNames();\n\
}\n";

const USE: &str = "\
class Good : Names() {\n\
    override fun getNames(): Array<out String> = arrayOf(\"ok\")\n\
}\n\
class Bad : Names() {\n\
    override fun getNames(): Array<Int> = arrayOf(1)\n\
}\n";

#[test]
fn array_out_string_overrides_a_not_null_java_array_like_kotlinc() {
    let (library, _) = common::javac_compile(
        &[
            ("NotNull.java".to_string(), NOT_NULL.to_string()),
            ("Names.java".to_string(), NAMES.to_string()),
        ],
        &[],
    )
    .expect("javac must compile the annotated array fixture");
    let sources = [("test.kt", USE)];
    let reference_args = vec!["-cp".to_string(), library.to_string_lossy().into_owned()];
    let expected = common::reference_error_blocks(&sources, &reference_args);
    assert_eq!(
        expected,
        [
            "test.kt:5:26: return type of 'fun getNames(): Array<Int>' is not a subtype of the \
          return type of the overridden member 'fun getNames(): Array<(out) String>!' defined \
          in 'Names'."
        ]
    );
    assert_eq!(expected.len(), 1, "kotlinc diagnostic count");
    common::assert_error_blocks_match_kotlinc_against(&sources, &library);
}

const NULLABLE: &str = "\
package org.jetbrains.annotations;\n\
import java.lang.annotation.*;\n\
@Retention(RetentionPolicy.CLASS)\n\
@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.LOCAL_VARIABLE, ElementType.TYPE_USE})\n\
public @interface Nullable {}\n";

const NULLABLE_NAMES: &str = "\
import org.jetbrains.annotations.Nullable;\n\
public abstract class Names {\n\
    public abstract @Nullable String[] getNames();\n\
    public abstract void take(@Nullable String[] names);\n\
}\n";

/// `@Nullable` on the component, for the return and for a parameter. The array stays flexible and
/// the component is `String?`: `Array<(out) String?>!`.
const NULLABLE_USE: &str = "\
class Good : Names() {\n\
    override fun getNames(): Array<out String?> = arrayOf<String?>(null)\n\
    override fun take(names: Array<out String?>) {}\n\
}\n\
class Bad : Names() {\n\
    override fun getNames(): Array<Int> = arrayOf(1)\n\
    override fun take(names: Array<Int>) {}\n\
}\n";

#[test]
fn nullable_array_component_matches_kotlinc_for_return_and_parameter() {
    let (library, _) = common::javac_compile(
        &[
            ("Nullable.java".to_string(), NULLABLE.to_string()),
            ("Names.java".to_string(), NULLABLE_NAMES.to_string()),
        ],
        &[],
    )
    .expect("javac must compile the nullable array fixture");
    let sources = [("test.kt", NULLABLE_USE)];
    let reference_args = vec!["-cp".to_string(), library.to_string_lossy().into_owned()];
    let expected = common::reference_error_blocks(&sources, &reference_args);
    assert_eq!(
        expected,
        [
            "test.kt:5:1: class 'Bad' is not abstract and does not implement abstract base class \
             member:",
            "| fun take(p0: Array<(out) String?>!): Unit",
            "test.kt:6:26: return type of 'fun getNames(): Array<Int>' is not a subtype of the \
             return type of the overridden member 'fun getNames(): Array<(out) String?>!' defined \
             in 'Names'.",
            "test.kt:7:1: 'take' overrides nothing. Potential signatures for overriding:",
            "| fun take(p0: Array<(out) String?>!): Unit",
        ]
    );
    assert_eq!(expected.len(), 5, "kotlinc diagnostic count");
    common::assert_error_blocks_match_kotlinc_against(&sources, &library);
}
