//! A library class that implements `CharSequence` answers a read through the interface.

use super::run_native_against_official_producer;

/// The class reads its own `length`: the runtime's text walk reads it, not an empty text.
#[test]
fn native_official_library_char_sequence_is_read_through_the_interface() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyCharSequenceClassReadThroughTheInterface.kt"
        ),
        "DependencyCharSequenceClassReadThroughTheInterface",
    );
}

/// Each class of a library is read through the interface it implements: its text, order, walk,
/// size, element and entries are the class's own.
#[test]
fn native_official_library_classes_are_read_through_their_interfaces() {
    run_native_against_official_producer(
        include_str!(
            "../box_regressions/multimodule/DependencyClassesReadThroughTheirInterfaces.kt"
        ),
        "DependencyClassesReadThroughTheirInterfaces",
    );
}
