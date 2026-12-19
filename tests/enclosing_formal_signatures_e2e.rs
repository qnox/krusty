//! JVM signatures use the retained enclosing method's formal identity on anonymous class members.

use super::common;

const SOURCE: &str = include_str!("box_regressions/enclosingMethodFormalMembersRunLikeKotlinc.kt");

// PLATFORM: complete JVM class inventory, headers and every field/method signature and access flag.
#[test]
fn anonymous_members_keep_enclosing_method_formal_signatures_like_kotlinc() {
    let classes =
        common::classes_against_kotlinc_module(&[("EnclosingFormalSignatures.kt", SOURCE)]);
    let inventory = |classes: &std::collections::BTreeMap<String, Vec<u8>>| {
        classes
            .iter()
            .map(|(name, bytes)| {
                let info = krusty::jvm::classreader::parse_class(bytes).expect("readable class");
                (
                    name.clone(),
                    (
                        format!(
                            "{:?}",
                            (
                                info.access,
                                info.this_class,
                                info.super_class,
                                info.interfaces(),
                                info.signature,
                                info.inner_classes,
                            )
                        ),
                        common::member_table(bytes),
                    ),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    assert_eq!(inventory(&classes.krusty), inventory(&classes.reference));
}
