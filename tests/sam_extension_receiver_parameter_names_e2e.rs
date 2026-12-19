//! Extension receivers of SAM-converted callable references keep the SAM method's
//! `$this$<method>` local-variable spelling (escaped when value-class mangled) and `MethodParameters`
//! spelling, while non-mangled null assertions keep positional `pN` names and value-class mangled
//! ones quote the declared `$this$<method>`.

use super::common;

#[test]
fn sam_extension_receiver_parameter_names_match_kotlinc() {
    let source = include_str!("box_regressions/samExtensionReceiverParameterNames.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let classes = common::classes_against_kotlinc_module(&[(
        "SamExtensionReceiverParameterNames.kt",
        source.as_str(),
    )]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(&source, "SamExtensionReceiverParameterNames");
}
