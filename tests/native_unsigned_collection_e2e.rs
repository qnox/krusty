//! An unsigned array read as a `Collection<UInt>`.
//!
//! The array is a runtime object, not an instance of the library's class, so each `Collection`
//! member a program calls through the interface must answer for it: the size, emptiness,
//! membership, a walk, and the copy a list makes of it. The program is the one every backend
//! accepts; kotlinc and the JVM answer it first.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

#[test]
fn an_unsigned_array_answers_the_collection_members() {
    let source = include_str!("box_regressions/unsignedArrayCollectionProtocol.kt");
    expect_box_ok_with_stdlib(source, "UnsignedArrayCollectionMembers");
    expect_native_box(source, "UnsignedArrayCollectionMembers", "OK");
}
