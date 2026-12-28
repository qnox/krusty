//! A `@delegate:` annotation is written on the field that holds a delegated property's delegate,
//! as kotlinc does. Every emitted class is compared with kotlinc's, and the program reads the
//! annotations back reflectively.

use super::common;

const DELEGATE_ANNOTATIONS: &str = include_str!("box_regressions/DelegateUseSiteAnnotation.kt");

#[test]
fn a_delegate_annotation_lands_on_the_delegate_field() {
    let classes = common::classes_against_kotlinc_module(&[("Main.kt", DELEGATE_ANNOTATIONS)]);
    assert_eq!(classes.differences(), Vec::<String>::new(), "class files");
    common::expect_box_ok_files_with_stdlib(
        &[("Main.kt", DELEGATE_ANNOTATIONS)],
        "delegate_use_site_annotation",
    );
}
