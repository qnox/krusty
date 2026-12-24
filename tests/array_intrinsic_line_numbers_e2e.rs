//! `Array.clone()` and `Array.iterator()` are kotlinc's `Clone` and `ArrayIterator` intrinsics,
//! so they mark their line before evaluating their receiver and again at their invoke/store. Other
//! `Cloneable.clone()` calls and array `Any` methods remain ordinary calls.

use super::common;

const SOURCE: &str = "\
open class MyClone : Cloneable {
    public override fun clone(): Any = super.clone()
}

class SubClone : MyClone() {
    fun explicitlyReturned(): Any {
        return makeSub()
            .clone()
    }

    fun discarded() {
        makeSub()
            .clone()
    }
}

fun makeArr(): IntArray = intArrayOf()
fun makeObjArr(): Array<String> = arrayOf()
fun makeObj(): MyClone = MyClone()
fun makeSub(): SubClone = SubClone()

fun cloneAll() {
    arrayOf(\"\").clone()
    intArrayOf().clone()
    longArrayOf().clone()
    shortArrayOf().clone()
    byteArrayOf().clone()
    charArrayOf().clone()
    doubleArrayOf().clone()
    floatArrayOf().clone()
    booleanArrayOf().clone()
    arrayOf<String>().clone()
}

fun multilineArrayClone() {
    makeArr()
        .clone()
    makeObjArr()
        .clone()
}

fun returnedArrayClone(): Any {
    return makeArr()
        .clone()
}

fun callArgumentArrayClone() {
    println(
        intArrayOf()
            .clone()
    )
}

fun nonArrayCloneable() {
    makeObj()
        .clone()
}

fun arrayIterators() {
    intArrayOf().iterator()
    arrayOf<String>().iterator()
    makeArr()
        .iterator()
    makeObjArr()
        .iterator()
}

fun ordinaryArrayAnyMethods(other: Any?) {
    intArrayOf().hashCode()
    intArrayOf().toString()
    intArrayOf().equals(other)
}

fun lastIntArrayIterator() {
    makeArr()
        .iterator()
}

fun ifIntArrayIterator(c: Boolean) {
    if (c) makeArr()
        .iterator()
}

fun ifObjArrayClone(c: Boolean) {
    if (c) makeObjArr()
        .clone()
}

fun returnedObjArrayClone(): Array<String> {
    return makeObjArr()
        .clone()
}

fun storedObjArrayIntrinsics() {
    val a = arrayOf<String>().clone()
    val b = arrayOf<String>().iterator()
}
";

#[test]
fn array_intrinsic_line_numbers_are_byte_identical_to_kotlinc() {
    for class in ["ArrayIntrinsicLineNumbersKt", "MyClone", "SubClone"] {
        common::byte_diff_against_kotlinc_cp(
            "ArrayIntrinsicLineNumbers",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
