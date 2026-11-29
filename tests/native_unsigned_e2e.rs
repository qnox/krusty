//! Kotlin's unsigned integers through krusty's own code generator and runtime.
//!
//! Each of the four is a value class over a signed primitive, and common lowering erases it to the
//! machine integer it wraps before the backend sees it. That erasure is right about the bits and
//! silent about how to read them: `4294967295u` and `-1` are the same 32 bits. Every program here
//! is one of the questions whose answer depends on reading them one way rather than the other, so
//! each would pass by accident if the value were simply carried as the signed number — and each was
//! why the whole family was declined until it could be answered.

use super::common::{
    expect_box_ok_with_stdlib, expect_native_box, expect_native_decline, kotlinc_box_result,
};

#[test]
fn an_unsigned_value_renders_as_the_value_and_not_as_its_bits() {
    expect_native_box(
        "fun box(): String {\n\
         \x20   val a: UInt = 4294967295u\n\
         \x20   if (a.toString() != \"4294967295\") return \"fail toString: \" + a.toString()\n\
         \x20   if (\"$a\" != \"4294967295\") return \"fail template: $a\"\n\
         \x20   if (\"\" + a != \"4294967295\") return \"fail plus: \" + (\"\" + a)\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedRendering",
        "OK",
    );
}

#[test]
fn every_unsigned_width_renders_its_own_maximum() {
    // `UByte` and `UShort` reach the generator already widened into an `Int`, with the checked type
    // saying how narrow they really are; read at the wrong width each renders `-1`.
    expect_native_box(
        "fun box(): String {\n\
         \x20   val joined = \"\" + UByte.MAX_VALUE + \"|\" + UShort.MAX_VALUE + \"|\" +\n\
         \x20       UInt.MAX_VALUE + \"|\" + ULong.MAX_VALUE\n\
         \x20   val expected = \"255|65535|4294967295|18446744073709551615\"\n\
         \x20   return if (joined == expected) \"OK\" else \"fail: $joined\"\n\
         }\n",
        "UnsignedMaxima",
        "OK",
    );
}

#[test]
fn an_unsigned_comparison_reads_the_top_bit_as_a_value() {
    // The whole difference in one program: as signed numbers `0 >= -1` is true, and as the unsigned
    // values they stand for `0u >= ULong.MAX_VALUE` is false.
    expect_native_box(
        "fun box(): String {\n\
         \x20   val max = 0xFFFF_FFFF_FFFF_FFFFuL\n\
         \x20   val zero = 0uL\n\
         \x20   if (zero >= max) return \"fail ge\"\n\
         \x20   if (max <= zero) return \"fail le\"\n\
         \x20   if (!(zero < max)) return \"fail lt\"\n\
         \x20   if (zero.compareTo(max) >= 0) return \"fail compareTo\"\n\
         \x20   val big: UInt = 3000000000u\n\
         \x20   if (big < 1u) return \"fail uint compare\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedComparison",
        "OK",
    );
}

#[test]
fn unsigned_division_and_remainder_are_unsigned() {
    expect_native_box(
        "fun box(): String {\n\
         \x20   val a: UInt = 4294967295u\n\
         \x20   if (a / 2u != 2147483647u) return \"fail div: \" + (a / 2u)\n\
         \x20   if (a % 10u != 5u) return \"fail rem: \" + (a % 10u)\n\
         \x20   val l: ULong = 18446744073709551615uL\n\
         \x20   if (l / 2uL != 9223372036854775807uL) return \"fail long div: \" + (l / 2uL)\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedDivision",
        "OK",
    );
}

#[test]
fn unsigned_arithmetic_wraps_the_way_the_machine_does() {
    // Two's complement makes these the same bits either way, which is exactly why they are worth
    // pinning: a wrong answer here would mean the operands were widened by sign.
    expect_native_box(
        "fun box(): String {\n\
         \x20   val a: UInt = 4294967295u\n\
         \x20   if (a + 1u != 0u) return \"fail wrap: \" + (a + 1u)\n\
         \x20   if (0u - 1u != a) return \"fail borrow\"\n\
         \x20   if (a * 2u != 4294967294u) return \"fail times: \" + (a * 2u)\n\
         \x20   val b: UByte = 255u\n\
         \x20   if ((b + b).toString() != \"510\") return \"fail ubyte plus: \" + (b + b)\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedArithmetic",
        "OK",
    );
}

#[test]
fn an_unsigned_conversion_widens_by_zero_extension() {
    expect_native_box(
        "fun box(): String {\n\
         \x20   val a: UInt = 4294967295u\n\
         \x20   if (a.toLong() != 4294967295L) return \"fail toLong: \" + a.toLong()\n\
         \x20   if (a.toInt() != -1) return \"fail toInt: \" + a.toInt()\n\
         \x20   if (a.toULong().toString() != \"4294967295\") return \"fail toULong\"\n\
         \x20   val b: UByte = 255u\n\
         \x20   if (b.toInt() != 255) return \"fail ubyte toInt: \" + b.toInt()\n\
         \x20   val s: UShort = 65535u\n\
         \x20   if (s.toInt() != 65535) return \"fail ushort toInt: \" + s.toInt()\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedConversion",
        "OK",
    );
}

#[test]
fn unsigned_bitwise_operators_and_shifts() {
    expect_native_box(
        "fun box(): String {\n\
         \x20   val u: UInt = 3000000000u\n\
         \x20   if ((u and 0xFFu) != 0u) return \"fail and: \" + (u and 0xFFu)\n\
         \x20   if ((u or 1u) != 3000000001u) return \"fail or: \" + (u or 1u)\n\
         \x20   if ((u xor u) != 0u) return \"fail xor\"\n\
         \x20   if (u.inv() != 1294967295u) return \"fail inv: \" + u.inv()\n\
         \x20   // A right shift of an unsigned value is a LOGICAL one: the top bit is a value.\n\
         \x20   if ((u shr 1) != 1500000000u) return \"fail shr: \" + (u shr 1)\n\
         \x20   if ((1u shl 31) != 2147483648u) return \"fail shl: \" + (1u shl 31)\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedBitwise",
        "OK",
    );
}

#[test]
fn a_boxed_unsigned_value_is_not_the_signed_one_sharing_its_bits() {
    // The descriptor is what separates them: a `UInt` boxed as an `Int` would answer `is Int` true
    // and would print the signed number.
    expect_native_box(
        "fun box(): String {\n\
         \x20   val any: Any = 7u\n\
         \x20   if (any !is UInt) return \"fail: not a UInt\"\n\
         \x20   if (\"$any\" != \"7\") return \"fail render: $any\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "BoxedUnsignedIdentity",
        "OK",
    );
}

#[test]
fn an_unsigned_value_does_not_answer_a_signed_cast() {
    expect_native_box(
        "fun same(x: UInt) = x as? Int\n\
         fun box(): String = if (same(1u) == null) \"OK\" else \"fail\"\n",
        "UnsignedSignedCast",
        "OK",
    );
}

#[test]
fn a_nullable_unsigned_value_boxes_and_unboxes_through_its_own_type() {
    expect_native_box(
        "fun box(): String {\n\
         \x20   val a: UInt? = 4294967295u\n\
         \x20   val absent: UInt? = null\n\
         \x20   if (absent != null) return \"fail null\"\n\
         \x20   val value = a ?: 0u\n\
         \x20   if (value.toString() != \"4294967295\") return \"fail value: $value\"\n\
         \x20   if (\"$a\" != \"4294967295\") return \"fail template: $a\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "NullableUnsigned",
        "OK",
    );
}

#[test]
fn two_boxed_unsigned_values_compare_by_the_value_they_stand_for() {
    // `==` between two boxed values is the runtime's structural equality, which reads the
    // descriptor to decide what the bits mean. A `UInt` whose descriptor it did not know would
    // answer `false` to itself.
    expect_native_box(
        "fun box(): String {\n\
         \x20   val a: UInt? = 4294967295u\n\
         \x20   val b: UInt? = 4294967295u\n\
         \x20   val other: UInt? = 1u\n\
         \x20   if (a != b) return \"fail equal\"\n\
         \x20   if (a == other) return \"fail unequal\"\n\
         \x20   val one: Any = 1u\n\
         \x20   val signed: Any = 1\n\
         \x20   if (one == signed) return \"fail cross-type\"\n\
         \x20   // Kotlin defines each unsigned `hashCode` as the wrapped value's.\n\
         \x20   if (4294967295u.hashCode() != (-1).hashCode()) return \"fail hash\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "BoxedUnsignedEquality",
        "OK",
    );
}

/// The four unsigned ARRAYS, each at the top value of its width.
///
/// An unsigned array is a value class over the signed array of the same width, so the elements are
/// the signed array's bits and only the reading of them is unsigned — the same erasure the scalars
/// above go through, one level out. Every element here is the one a SIGNED read of the same bits
/// answers as `-1`, so a wrong stride or a signed load cannot be right by accident.
#[test]
fn every_unsigned_array_width_reads_back_what_it_stored() {
    expect_native_box(
        "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   val b = UByteArray(2); b[0] = 255u; b[1] = 7u\n\
         \x20   val s = UShortArray(2); s[0] = 65535u; s[1] = 7u\n\
         \x20   val i = UIntArray(2); i[0] = 4294967295u; i[1] = 7u\n\
         \x20   val l = ULongArray(2); l[0] = 18446744073709551615uL; l[1] = 7u\n\
         \x20   if (b[0].toString() != \"255\") return \"fail ubyte \" + b[0].toString()\n\
         \x20   if (s[0].toString() != \"65535\") return \"fail ushort \" + s[0].toString()\n\
         \x20   if (i[0].toString() != \"4294967295\") return \"fail uint \" + i[0].toString()\n\
         \x20   if (l[0].toString() != \"18446744073709551615\") return \"fail ulong \" + l[0].toString()\n\
         \x20   if (b[1].toString() != \"7\" || s[1].toString() != \"7\") return \"fail second\"\n\
         \x20   if (i[1].toString() != \"7\" || l[1].toString() != \"7\") return \"fail second\"\n\
         \x20   if (b.size != 2 || s.size != 2 || i.size != 2 || l.size != 2) return \"fail size\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedArrays",
        "OK",
    );
}

/// An unsigned array is allocated through the constructor its class declares.
///
/// `UIntArray(n)` is the class's `constructor(size: Int)`, not a compiler-provided array, and
/// this target allocates it as the unsigned array's own type over the signed carrier's layout.
/// Each element is then the top of its width, which a signed read of the same bits answers as
/// `-1`.
#[test]
fn an_unsigned_array_is_allocated_through_its_declared_constructor() {
    let source = "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   val sized = UIntArray(3)\n\
         \x20   if (sized.size != 3 || sized[2] != 0u) return \"fail sized\"\n\
         \x20   val any: Any = ULongArray(1)\n\
         \x20   if (any is LongArray || any !is ULongArray) return \"fail identity\"\n\
         \x20   val b = UByteArray(1); b[0] = 255u\n\
         \x20   val s = UShortArray(1); s[0] = 65535u\n\
         \x20   val text = \"${b[0]} ${s[0]} ${UIntArray(4).size} ${ULongArray(2).size}\"\n\
         \x20   return if (text == \"255 65535 4 2\") \"OK\" else text\n\
         }\n";
    expect_box_ok_with_stdlib(source, "UnsignedArrayAllocation");
    expect_native_box(source, "UnsignedArrayAllocation", "OK");
}

/// `UIntArray(n) { init }` is the library's inline function, not a compiler-provided array. This
/// target has no splice of that body yet, so it declines the call by its declaration rather than
/// allocating an array the library never asked for.
#[test]
fn an_unsigned_array_initializer_is_declined_by_its_library_declaration() {
    let source = "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   val i = UIntArray(2) { (it + 4294967294L).toUInt() }\n\
         \x20   return if (\"${i[0]} ${i[1]}\" == \"4294967294 4294967295\") \"OK\" else \"fail\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "UnsignedArrayInitializer");
    expect_native_decline(
        source,
        "UnsignedArrayInitializer",
        "the declaration `kotlin.UIntArrayKt.UIntArray`",
    );
}

/// A stride is not a name: an unsigned array carries its OWN type, not the signed array's.
///
/// `UIntArray` and `IntArray` hold the same bits four at a time, so sharing one runtime descriptor
/// would make every program above pass — and would answer `is IntArray` with `true`, where the
/// reference compiler answers `false` because the two are distinct classes. Each unsigned width
/// therefore gets its own descriptor with the signed one's stride.
///
/// NOTE: krusty's JVM backend answers `true` here, which is a separate known defect — it does not
/// box a value class at the `Any` boundary (`docs/BUILD_AND_NATIVE_PLAN.md`). The native answer is
/// the reference compiler's.
#[test]
fn an_unsigned_array_is_not_the_signed_array_it_is_laid_out_as() {
    expect_native_box(
        "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   val u: Any = UIntArray(1)\n\
         \x20   if (u is IntArray) return \"fail: a UIntArray answered as an IntArray\"\n\
         \x20   if (u !is UIntArray) return \"fail: a UIntArray did not answer as itself\"\n\
         \x20   val i: Any = IntArray(1)\n\
         \x20   if (i is UIntArray) return \"fail: an IntArray answered as a UIntArray\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedArrayIdentity",
        "OK",
    );
}

/// Walking an unsigned array through the ITERATOR protocol, paired with a count.
///
/// This DECLINED until the declaration contract published an extension's Kotlin name. The
/// extension is realized as `UArraysKt.withIndex-GBYM_sE` — value-class-mangled, because the JVM
/// needs two signatures that erase alike to stay distinct — and while only that spelling reached
/// the call, no table could be written in it. Reading the Kotlin name back out of the spelling is
/// what this backend used to do, and it was unsound: nothing in a name says the `-` is kotlinc's
/// rather than part of a Java method's, so a spelling pattern cannot establish declaration origin.
///
/// The contract publishes the name now, so this is the walk again, at every width: the count comes
/// from `IndexedValue` and the element renders through its own `toString`, which is what makes a
/// `UByte` of 255 render as 255 rather than as the signed number of those bits.
///
/// Every expectation is kotlinc's, taken by compiling and running this same `box()` under it.
#[test]
fn a_counted_walk_of_an_unsigned_array_pairs_every_width_with_its_index() {
    expect_native_box(
        "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   var b = \"\"\n\
         \x20   for ((i, u) in ubyteArrayOf(1u, 2u, 255u).withIndex()) b += \"$i:$u;\"\n\
         \x20   if (b != \"0:1;1:2;2:255;\") return \"fail ubyte: $b\"\n\
         \x20   var s = \"\"\n\
         \x20   for ((i, u) in ushortArrayOf(1u, 2u, 65535u).withIndex()) s += \"$i:$u;\"\n\
         \x20   if (s != \"0:1;1:2;2:65535;\") return \"fail ushort: $s\"\n\
         \x20   var n = \"\"\n\
         \x20   for ((i, u) in uintArrayOf(1u, 4294967295u).withIndex()) n += \"$i:$u;\"\n\
         \x20   if (n != \"0:1;1:4294967295;\") return \"fail uint: $n\"\n\
         \x20   var l = \"\"\n\
         \x20   for ((i, u) in ulongArrayOf(1uL, 18446744073709551615uL).withIndex()) l += \"$i:$u;\"\n\
         \x20   if (l != \"0:1;1:18446744073709551615;\") return \"fail ulong: $l\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedArrayCountedWalk",
        "OK",
    );
}

/// The same walk with nothing counting it: `joinToString` asks the array itself for an iterator.
///
/// This is the shorter route to the same reader — no `IndexedValue` in between — and it is the one
/// that renders each element through its own `toString`, so an element read at the right width but
/// as the SIGNED number of those bits renders as `-1` rather than as the maximum.
#[test]
fn an_unsigned_array_renders_each_element_unsigned_when_it_is_walked() {
    expect_native_box(
        "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   val b = ubyteArrayOf(255u).joinToString()\n\
         \x20   if (b != \"255\") return \"fail ubyte: $b\"\n\
         \x20   val s = ushortArrayOf(65535u).joinToString()\n\
         \x20   if (s != \"65535\") return \"fail ushort: $s\"\n\
         \x20   val i = uintArrayOf(4294967295u).joinToString()\n\
         \x20   if (i != \"4294967295\") return \"fail uint: $i\"\n\
         \x20   val l = ulongArrayOf(18446744073709551615uL).joinToString()\n\
         \x20   if (l != \"18446744073709551615\") return \"fail ulong: $l\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "UnsignedArrayJoin",
        "OK",
    );
}

/// A SIGNED value converted to an unsigned type — `42.toUInt()`, `(-1).toUByte()`.
///
/// These are not members of an unsigned type: the receiver is signed, so they live on the facade
/// beside the value class and the unsigned member table never saw them. Every one declined, which
/// on this corpus was 21 cases across `toUInt` and `toUByte` alone.
///
/// Kotlin defines each as the ordinary signed conversion to the target's width with those bits
/// reinterpreted, and the cases below are the ones where that rule is least obvious — so a
/// backend that guessed the conversion's signedness from the TARGET instead of the source would
/// fail them rather than pass by accident:
///
/// * `(-1).toULong()` WIDENS a negative: the source's sign extends, so every bit is set and the
///   answer is `ULong`'s maximum. Zero-extending would answer 4294967295.
/// * `(200.toByte()).toUInt()` widens a `Byte` whose unsigned reading (200) and signed reading
///   (-56) differ; the signed one is what extends.
/// * `300.toUByte()` and `(-1L).toUByte()` NARROW, where the target's width truncates.
///
/// Every expectation is kotlinc's, taken by running the same expressions under it.
#[test]
fn a_signed_value_converts_to_an_unsigned_one_by_its_own_signedness() {
    expect_native_box(
        "fun box(): String {\n\
         \x20   if (42.toUInt() != 42u) return \"fail 42\"\n\
         \x20   if ((-1).toUInt().toString() != \"4294967295\") return \"fail m1 toUInt\"\n\
         \x20   if ((-1).toUByte().toString() != \"255\") return \"fail m1 toUByte\"\n\
         \x20   if ((-1).toUShort().toString() != \"65535\") return \"fail m1 toUShort\"\n\
         \x20   if ((-1).toULong().toString() != \"18446744073709551615\") return \"fail m1 toULong\"\n\
         \x20   if (300.toUByte().toString() != \"44\") return \"fail 300 toUByte\"\n\
         \x20   if ((-1L).toUInt().toString() != \"4294967295\") return \"fail m1L toUInt\"\n\
         \x20   if ((-1L).toUByte().toString() != \"255\") return \"fail m1L toUByte\"\n\
         \x20   if ((200.toByte()).toUByte().toString() != \"200\") return \"fail byte toUByte\"\n\
         \x20   if ((200.toByte()).toUInt().toString() != \"4294967240\") return \"fail byte toUInt\"\n\
         \x20   if (((-2).toShort()).toUShort().toString() != \"65534\") return \"fail short toUShort\"\n\
         \x20   if (((-2).toShort()).toUInt().toString() != \"4294967294\") return \"fail short toUInt\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "SignedToUnsigned",
        "OK",
    );
}

/// A FLOAT converted to an unsigned type still declines on this path: the e2e Native inputs here
/// do not realize `toUInt` for a `Double`. That is a gap of this path, not a rule. The conversion's
/// result, saturating at zero for a negative, is pinned where the library body does run:
/// `box_regressions/floatToUnsignedSaturates.kt` passes on the JVM and every KLIB lane.
#[test]
fn a_float_converted_to_an_unsigned_type_is_declined() {
    expect_native_decline(
        "fun box(): String {\n\
         \x20   val d: Double = -1.5\n\
         \x20   return if (d.toUInt() == 0u) \"OK\" else \"fail\"\n\
         }\n",
        "FloatToUnsigned",
        "toUInt",
    );
}

/// The library bodies of the unsigned types lower on Native: an unsigned array's own members read
/// its retained signed storage, the unsigned range operators and the float conversions read
/// unsigned constants, and each answers as kotlinc does, a float saturating at both ends.
///
/// The program is the shared box fixture, which kotlinc answers first and krusty's JVM second.
#[test]
fn the_unsigned_library_bodies_answer_as_kotlinc_does() {
    let source = include_str!("box_regressions/unsignedLibraryBodies.kt");
    assert_eq!(
        kotlinc_box_result(source),
        "OK",
        "UnsignedLibraryBodies: kotlinc"
    );
    expect_box_ok_with_stdlib(source, "UnsignedLibraryBodies");
    expect_native_box(source, "UnsignedLibraryBodies", "OK");
}

/// An unsigned array's `reversed` and `toList` run the library bodies over its retained signed
/// storage and answer as kotlinc does. The program is checked by kotlinc and krusty's JVM first.
#[test]
fn the_unsigned_array_library_bodies_over_its_storage_answer_as_kotlinc_does() {
    let source = "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   val u = uintArrayOf(4294967295u, 1u)\n\
         \x20   if (u.reversed().toString() != \"[1, 4294967295]\") return \"fail reversed: ${u.reversed()}\"\n\
         \x20   val l = ulongArrayOf(18446744073709551615uL).toList().toString()\n\
         \x20   if (l != \"[18446744073709551615]\") return \"fail toList: $l\"\n\
         \x20   val indexed = u.withIndex().toList().toString()\n\
         \x20   return if (indexed == \"[IndexedValue(index=0, value=4294967295), IndexedValue(index=1, value=1)]\") \"OK\" else \"fail withIndex: $indexed\"\n\
         }\n";
    assert_eq!(
        kotlinc_box_result(source),
        "OK",
        "UnsignedArrayLibraryBodies: kotlinc"
    );
    expect_box_ok_with_stdlib(source, "UnsignedArrayLibraryBodies");
    expect_native_box(source, "UnsignedArrayLibraryBodies", "OK");
}

/// An unsigned array renders as the value class it is, `UIntArray(storage=[…])`: the storage is
/// the signed array it wraps, so an element past the signed maximum renders as its negative bits.
/// `equals` is that storage's identity, so an array equals itself and a second array with the same
/// elements does not.
///
/// `hashCode` is checked only for stability. kotlinc hashes the signed storage by contents
/// (`java.util.Arrays.hashCode`). A hash that equals itself cannot show a different number, so
/// this check does not claim that parity.
///
/// The program is the shared box fixture, which every conformance lane also runs. kotlinc answers
/// it, then krusty's JVM, and the Native driver reads that same source.
#[test]
fn an_unsigned_array_renders_as_a_value_class_over_its_signed_storage() {
    let source = include_str!("box_regressions/unsignedArraySignedStorage.kt");
    assert_eq!(
        kotlinc_box_result(source),
        "OK",
        "UnsignedArraySignedStorage: kotlinc"
    );
    expect_box_ok_with_stdlib(source, "UnsignedArraySignedStorage");
    expect_native_box(source, "UnsignedArraySignedStorage", "OK");
}

/// An unsigned array is a `Collection<UInt>`: a program holding it as one asks its size, emptiness
/// and membership, iterates it as an `Iterable`, and tests it with `is Collection`. The program is
/// checked by kotlinc and krusty's JVM first.
#[test]
fn an_unsigned_array_answers_collection_members_through_its_interface() {
    let source = "@file:OptIn(ExperimentalUnsignedTypes::class)\n\
         fun box(): String {\n\
         \x20   val c: Collection<UInt> = uintArrayOf(4000000000u, 2u, 1u)\n\
         \x20   if (c.size != 3) return \"fail size: ${c.size}\"\n\
         \x20   if (c.isEmpty()) return \"fail isEmpty\"\n\
         \x20   if (!c.contains(2u) || c.contains(5u)) return \"fail contains\"\n\
         \x20   val any: Any = c\n\
         \x20   if (any !is Collection<*> || any !is Iterable<*>) return \"fail is\"\n\
         \x20   var sum = 0uL\n\
         \x20   for (x in c as Iterable<UInt>) sum += x\n\
         \x20   return if (sum == 4000000003uL) \"OK\" else \"fail sum: $sum\"\n\
         }\n";
    assert_eq!(
        kotlinc_box_result(source),
        "OK",
        "UnsignedArrayCollectionMembers: kotlinc"
    );
    expect_box_ok_with_stdlib(source, "UnsignedArrayCollectionMembers");
    expect_native_box(source, "UnsignedArrayCollectionMembers", "OK");
}
