//! A numeric conversion of a platform-typed boxed receiver unboxes it through its own scalar
//! accessor and then converts (`Long!.toInt()` is `Number.longValue` then `l2i`), as kotlinc does.
//! The class is compared byte for byte.

use super::common;

#[test]
fn numeric_conversion_of_a_boxed_receiver_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "BoxedNumericConversion",
        "fun a(l: List<Long>) = l.sortedWith { a, b -> a.toInt().compareTo(b.toInt()) }\n\
         fun b(l: List<Int>) = l.sortedWith { a, b -> a.toLong().compareTo(b.toLong()) }\n\
         fun c(l: List<Double>) = l.sortedWith { a, b -> a.toInt().compareTo(b.toInt()) }\n\
         fun d(l: List<Long>) = l.sortedWith { a, b -> a.toShort().compareTo(b.toShort()) }\n\
         fun e(l: List<Long>) = l.sortedWith { a, b -> a.toDouble().compareTo(b.toDouble()) }\n",
        &["BoxedNumericConversionKt"],
    );
}
