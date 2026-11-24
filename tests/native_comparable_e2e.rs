//! `x.compareTo(y)` where the static type says only `Comparable`.
//!
//! The receiver's DESCRIPTOR says what to compare, exactly as `equals` and `toString` on such a
//! receiver already read it: a boxed primitive at its own width, a string by UTF-16 unit, the
//! unsigned integers read unsigned. Kotlin's order on the floating types is TOTAL, where the
//! machine's `<` is not — `-0.0` sits below `0.0` and every NaN above everything — and that is the
//! order `Comparable<Double>` answers with, which is the whole point of the corpus's `ieee754`
//! cases: the same two values compared as primitives are equal.
//!
//! A file that declares a `Comparable` of its own keeps declining. An object of the program's could
//! stand behind that type too, and no static type tells it from one the runtime made, which is why
//! the answer is the runtime's at all. An ENUM counts as one with nothing written: `kotlin.Enum`
//! supplies the comparison, whose ordinal is a field this generator lays out and the runtime cannot
//! read.
//!
//! Every expectation is kotlinc's, taken by running the same program under it.

use super::common::{
    expect_box_ok_with_stdlib, expect_native_box, expect_native_box_as_kotlinc,
    expect_native_sources,
};

/// A boxed primitive and a string, compared through the type that says nothing more.
#[test]
fn a_comparable_receiver_is_ordered_by_what_its_descriptor_says_it_is() {
    let source = "fun box(): String {\n\
         \x20   val one: Any = 1\n\
         \x20   val more: Any = 42\n\
         \x20   if ((one as Comparable<Any>).compareTo(more) != -1) return \"fail ints\"\n\
         \x20   if ((more as Comparable<Any>).compareTo(one) != 1) return \"fail the other way\"\n\
         \x20   if ((one as Comparable<Any>).compareTo(one) != 0) return \"fail equal\"\n\
         \x20   val text: Comparable<String> = \"a\"\n\
         \x20   if (text >= \"b\") return \"fail text\"\n\
         \x20   if (text.compareTo(\"a\") != 0) return \"fail same text\"\n\
         \x20   val long: Comparable<Long> = 5L\n\
         \x20   if (long >= 6L) return \"fail long\"\n\
         \x20   val letter: Comparable<Char> = 'a'\n\
         \x20   if (letter >= 'b') return \"fail char\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "ComparableDescriptor");
    expect_native_box(source, "ComparableDescriptor", "OK");
}

/// The floating order is TOTAL through `Comparable` and IEEE as a primitive — the same two values
/// answer differently, which is what makes this worth its own test.
#[test]
fn the_floating_order_through_comparable_is_kotlins_total_one() {
    let source = "fun box(): String {\n\
         \x20   if ((-0.0 as Comparable<Double>) >= 0.0) return \"fail minus zero\"\n\
         \x20   if ((-0.0F as Comparable<Float>) >= 0.0F) return \"fail minus zero float\"\n\
         \x20   // As PRIMITIVES the two are equal, so neither is below the other.\n\
         \x20   if (-0.0 < 0.0) return \"fail primitive\"\n\
         \x20   // Every NaN is above everything, itself included.\n\
         \x20   val nan: Comparable<Double> = Double.NaN\n\
         \x20   if (nan <= 1.0) return \"fail nan above\"\n\
         \x20   if (nan.compareTo(Double.NaN) != 0) return \"fail nan equals itself\"\n\
         \x20   // `==` on such a receiver is a question about equality, not about order.\n\
         \x20   if ((-0.0 as Comparable<Double>) == 0.0) return \"fail equality\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "ComparableFloating");
    expect_native_box(source, "ComparableFloating", "OK");
}

/// A generic bound reaches the same answer: `T : Comparable<T>` erases to a reference, and the
/// descriptor behind it is what the walk reads.
#[test]
fn a_comparable_type_parameter_is_ordered_the_same_way() {
    let source = "fun <T : Comparable<T>> smaller(a: T, b: T): T =\n\
         \x20   if (a.compareTo(b) < 0) a else b\n\
         fun box(): String {\n\
         \x20   if (smaller(2, 1) != 1) return \"fail ints\"\n\
         \x20   if (smaller(\"b\", \"a\") != \"a\") return \"fail text\"\n\
         \x20   if (smaller(2.5, 1.5) != 1.5) return \"fail doubles\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "ComparableBound");
    expect_native_box(source, "ComparableBound", "OK");
}

/// A file declaring its own `Comparable` is ordered by its own `compareTo`.
#[test]
fn a_file_that_declares_its_own_comparable_orders_through_its_compare_to() {
    expect_native_box_as_kotlinc(
        "interface A : Comparable<A>\n\
         class B(val x: Int) : A {\n\
         \x20   override fun compareTo(other: A) = x.compareTo((other as B).x)\n\
         }\n\
         fun less(x: A, y: A) = x < y\n\
         fun box(): String = if (less(B(0), B(1))) \"OK\" else \"fail\"\n",
        "DeclaredComparable",
    );
}

/// An enum is a `Comparable` with nothing written: the comparison is by ordinal, which the
/// runtime-owned `kotlin.Enum` base stores, through a generic bound as through the enum's type.
#[test]
fn an_enum_is_ordered_by_ordinal_through_comparable() {
    expect_native_box(
        "enum class E { A, B { override fun toString() = \"b\" }, C }\n\
         fun <T : Comparable<T>> smaller(a: T, b: T): T = if (a.compareTo(b) < 0) a else b\n\
         fun order(a: Comparable<E>, b: E): Int = a.compareTo(b)\n\
         fun box(): String {\n\
         \x20   if (smaller(E.A, E.B) != E.A) return \"fail smaller\"\n\
         \x20   if (smaller(E.C, E.B) != E.B) return \"fail body\"\n\
         \x20   if (order(E.C, E.A) != 2) return \"fail difference\"\n\
         \x20   if (E.B.compareTo(E.B) != 0) return \"fail equal\"\n\
         \x20   if (E.A.compareTo(E.C) != -2) return \"fail direct\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "DeclaredEnumComparable",
        "OK",
    );
}

/// The enum and the comparison live in different files: the file declaring the enum selects no
/// `Comparable` member itself, so the interface record of its constants cannot come from a call it
/// makes.
#[test]
fn an_enum_declared_in_another_file_is_ordered_by_ordinal_through_comparable() {
    expect_native_sources(
        &[
            ("Declared", "enum class E { A, B, C }\n"),
            (
                "Compared",
                "fun <T : Comparable<T>> smaller(a: T, b: T): T = if (a.compareTo(b) < 0) a else b\n\
                 fun box(): String =\n\
                 \x20   if (smaller(E.C, E.B) == E.B && smaller(E.A, E.B) == E.A) \"OK\" else \"fail\"\n",
            ),
        ],
        "OK",
    );
}

/// The comparing file declares a `Comparable` of its own, so the call cannot be answered from the
/// descriptor alone and reaches the interface record of the constant, which the declaring file
/// recorded without selecting a `Comparable` member itself.
#[test]
fn an_enum_of_another_file_is_ordered_through_its_record_beside_a_declared_comparable() {
    expect_native_sources(
        &[
            ("Declared", "enum class E { A, B { override fun toString() = \"b\" }, C }\n"),
            (
                "Compared",
                "class Box(val value: Int) : Comparable<Box> {\n\
                 \x20   override fun compareTo(other: Box): Int = value - other.value\n\
                 }\n\
                 fun <T : Comparable<T>> smaller(a: T, b: T): T = if (a.compareTo(b) < 0) a else b\n\
                 fun box(): String {\n\
                 \x20   if (smaller(E.C, E.B) != E.B) return \"fail enum\"\n\
                 \x20   if (smaller(Box(2), Box(1)).value != 1) return \"fail box\"\n\
                 \x20   return \"OK\"\n\
                 }\n",
            ),
        ],
        "OK",
    );
}

/// A library body orders the enum constants: the stdlib's `sorted` calls `Comparable.compareTo`
/// through the interface link stub, so the constants' records must hold it although neither file
/// selects the member.
#[test]
fn a_library_body_orders_the_constants_of_an_enum_of_another_file() {
    expect_native_sources(
        &[
            ("Declared", "enum class E { A, B, C }\n"),
            (
                "Sorted",
                "fun box(): String {\n\
                 \x20   if (maxOf(E.A, E.C) != E.C) return \"fail maxOf\"\n\
                 \x20   if (E.A.coerceAtLeast(E.B) != E.B) return \"fail coerce\"\n\
                 \x20   return \"OK\"\n\
                 }\n",
            ),
        ],
        "OK",
    );
}

/// A class of this file's standing behind a `Comparable` receiver is ordered by its OWN
/// `compareTo`, and a boxed primitive at the same call site by the descriptor's.
///
/// The order the runtime reads is a descriptor's, and a program's object has no entry in those
/// tables — which is why a `Comparable` receiver declines wherever the answer could only be the
/// runtime's. Where the file OVERRIDES `Comparable.compareTo` it knows the classes that could be
/// there, so the call site tests the receiver and dispatches on the implementor's own slot,
/// falling through to the descriptor otherwise.
#[test]
fn a_declared_comparable_is_ordered_by_its_own_compare_to() {
    let source = "class Box(val value: Int) : Comparable<Box> {\n\
         \x20   override fun compareTo(other: Box): Int = value - other.value\n\
         }\n\
         fun <T> order(a: Comparable<T>, b: T): Int = a.compareTo(b)\n\
         fun box(): String {\n\
         \x20   if (order(Box(1), Box(2)) >= 0) return \"fail mine less\"\n\
         \x20   if (order(Box(2), Box(1)) <= 0) return \"fail mine greater\"\n\
         \x20   if (order(Box(3), Box(3)) != 0) return \"fail mine equal\"\n\
         \x20   // The same call site, reached with values the runtime orders from the descriptor.\n\
         \x20   if (order(1, 2) >= 0) return \"fail int\"\n\
         \x20   if (order(\"b\", \"a\") <= 0) return \"fail string\"\n\
         \x20   return \"OK\"\n\
         }\n";
    expect_box_ok_with_stdlib(source, "DeclaredComparableDispatch");
    expect_native_box(source, "DeclaredComparableDispatch", "OK");
}
