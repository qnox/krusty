//! An unsigned array read as a `Collection<UInt>`.
//!
//! The array is a runtime object, not an instance of the library's class, so each `Collection`
//! member a program calls through the interface must answer for it: the size, emptiness,
//! membership, a walk, and the copy a list makes of it. The program is the one every backend
//! accepts; kotlinc and the JVM answer it first.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

#[test]
fn an_unsigned_array_answers_the_collection_members() {
    let source = "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   val c: Collection<UInt> = uintArrayOf(4U, 5U)\n\
         \x20   val none: Collection<UInt> = uintArrayOf()\n\
         \x20   if (c.size != 2 || none.size != 0) return \"size\"\n\
         \x20   if (c.isEmpty() || !none.isEmpty()) return \"isEmpty\"\n\
         \x20   if (!c.contains(5U) || c.contains(6U)) return \"contains\"\n\
         \x20   if (!c.containsAll(listOf(4U, 5U)) || c.containsAll(listOf(4U, 6U))) return \"containsAll\"\n\
         \x20   var sum = 0U\n\
         \x20   for (x in c) sum += x\n\
         \x20   if (sum != 9U) return \"walk $sum\"\n\
         \x20   val copy = ArrayList<UInt>(c)\n\
         \x20   if (copy.size != 2 || copy[0] != 4U || copy[1] != 5U) return \"copy $copy\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "UnsignedArrayCollectionMembers");
    expect_native_box(source, "UnsignedArrayCollectionMembers", "OK");
}
