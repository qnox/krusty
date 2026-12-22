//! A non-final backing field signs its type the way kotlinc maps a value parameter, with
//! declaration-site variance as wildcards; a final field signs it like a return type.

use crate::common;

const SOURCE: &str = include_str!("box_regressions/mutableFieldsKeepTheirSemantics.kt");

#[test]
fn mutable_fields_sign_declaration_site_variance_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "MutableFieldSignature",
        SOURCE,
        &[
            "MutableFieldSignatureKt",
            "Slot",
            "Members",
            "Members$Companion",
            "Registry",
            "Mode",
        ],
    );
}
