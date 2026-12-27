//! `compareTo` on a platform-typed scalar (a lambda parameter of a generic Java-style parameter)
//! is the builtin comparison kotlinc compiles: each operand is unboxed through its own wrapper
//! (`Number.longValue`, `Character.charValue`, ...) and compared by `Intrinsics.compare` or the
//! wrapper's static `compare`. The class is compared byte for byte.

use super::common;

#[test]
fn scalar_compare_to_in_a_generic_lambda_matches_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "BoxedScalarCompareTo",
        "fun cl(l: List<Long>) = l.sortedWith { a, b -> a.compareTo(b) }\n\
         fun ci(l: List<Int>) = l.sortedWith { a, b -> a.compareTo(b) }\n\
         fun cb(l: List<Byte>) = l.sortedWith { a, b -> a.compareTo(b) }\n\
         fun cs(l: List<Short>) = l.sortedWith { a, b -> a.compareTo(b) }\n\
         fun cd(l: List<Double>) = l.sortedWith { a, b -> a.compareTo(b) }\n\
         fun cf(l: List<Float>) = l.sortedWith { a, b -> a.compareTo(b) }\n\
         fun cc(l: List<Char>) = l.sortedWith { a, b -> a.compareTo(b) }\n\
         fun cz(l: List<Boolean>) = l.sortedWith { a, b -> a.compareTo(b) }\n\
         fun cst(l: List<String>) = l.sortedWith { a, b -> a.compareTo(b) }\n",
        &["BoxedScalarCompareToKt"],
    );
}
