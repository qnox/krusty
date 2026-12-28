//! A delegated property whose `getValue` result is a platform value (`T!`) read into a property
//! that rejects null: kotlinc's getter checks the result with `getValue(...)` before casting it to
//! the property's type, whichever delegate produced the platform type argument.

use super::common;

const INFERRED: &str = "\
class Reader {\n\
    private val home: String by lazy { System.getProperty(\"user.home\") }\n\
\n\
    fun read(): Any = home\n\
}\n\
";

const NULLABLE: &str = "\
class Reader {\n\
    private val home: String? by lazy { System.getProperty(\"user.home\") }\n\
\n\
    fun read(): Any? = home\n\
}\n\
";

#[test]
fn a_platform_delegate_result_is_checked_in_the_getter() {
    common::assert_class_code_matches_kotlinc("DelegatedPlatformResult", INFERRED, "Reader");
}

#[test]
fn a_nullable_property_reads_a_platform_delegate_result_unchecked() {
    common::assert_class_code_matches_kotlinc(
        "DelegatedPlatformResultNullable",
        NULLABLE,
        "Reader",
    );
}
