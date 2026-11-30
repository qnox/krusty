//! An unsigned array read as a `Collection` of its element.
//!
//! The array is a runtime object, not an instance of the library's class, so each `Collection`
//! member a program calls through the interface must answer for it: the size, emptiness,
//! membership, `containsAll`, a walk, and the copy a list makes of it, for every width. The
//! program is the shared portable regression every backend runs; kotlinc and the JVM answer it
//! first.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

#[test]
fn an_unsigned_array_answers_the_collection_members() {
    let source = include_str!("box_regressions/unsignedArrayCollectionProgram.kt");
    expect_box_ok_with_stdlib(source, "UnsignedArrayCollectionMembers");
    expect_native_box(source, "UnsignedArrayCollectionMembers", "OK");
}
