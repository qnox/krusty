//! Native lowering of library bodies whose local class is declared in a member of another local
//! class.

use super::expect_native_klib_box;

/// `chunked` and `windowed` of a list run the library's `windowedIterator`, whose iterator is a
/// local class declared in a member function of another local class.
#[test]
fn native_stdlib_chunked_and_windowed_of_a_list_run() {
    let source =
        include_str!("../box_regressions/ChunkedAndWindowedOfAListUseTheIteratorBuilder.kt");
    expect_native_klib_box(source, "nativeChunkedAndWindowedOfAList");
}
