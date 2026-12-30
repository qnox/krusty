//! A local class's member extension property that states no type takes its getter's, read with
//! the extension receiver in scope.

use super::common;

#[test]
fn a_local_member_extension_property_infers_its_type_like_kotlinc() {
    let source = include_str!("box_regressions/localClassExtensionPropertyInfersItsType.kt");
    common::expect_box_same_as_kotlinc(source, "local_class_extension_property_type");
}
