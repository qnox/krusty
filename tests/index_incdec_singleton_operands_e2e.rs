//! Expanded index `++`/`--` treats both the indexed receiver and each index argument as runtime
//! values, so an `object`, `companion object`, or nested object singleton is bound once into a
//! temporary shared across `get` and `set`, whereas property `++`/`--` keeps qualifier receivers
//! unspilled.

use super::common;

const SOURCE: &str = "\
var log = 0

fun logged(v: Int): Int {
    log += v
    return v
}

object Key

object A {
    var x = 0

    operator fun get(i: Int): Int = x
    operator fun set(i: Int, v: Int) {
        x = v
    }

    operator fun get(i1: Int, i2: Int, i3: Int): Int = x
    operator fun set(i1: Int, i2: Int, i3: Int, v: Int) {
        x = v
    }
}

object VarargObj {
    var x = 0

    operator fun get(vararg xs: Int): Int = x
    operator fun set(vararg xs: Int, v: Int) {
        x = v
    }
}

class Host {
    companion object {
        var y = 0

        operator fun get(i: Int): Int = y
        operator fun set(i: Int, v: Int) {
            y = v
        }
    }
}

object Nested {
    object Inner {
        var v = 0

        operator fun get(i: Int): Int = v
        operator fun set(i: Int, x: Int) {
            v = x
        }
    }
}

class MapLike {
    var z = 0

    operator fun get(k: Key): Int = z
    operator fun set(k: Key, v: Int) {
        z = v
    }
}

var extStorage = 0
var A.ext: Int
    get() = extStorage
    set(v) {
        extStorage = v
    }

var Host.Companion.cExt: Int
    get() = extStorage
    set(v) {
        extStorage = v
    }

fun objIdx1Postfix(): Int = A[1]++
fun objIdx1Prefix(): Int = ++A[1]
fun objIdxNaryPostfix(): Int = A[1, 2, 3]++
fun objIdxNaryDecPostfix(): Int = A[1, 2, 3]--
fun objIdxNaryPrefix(): Int = --A[1, 2, 3]
fun varargIdxPostfix(): Int = VarargObj[logged(1), logged(2)]++
fun compIdxPostfix(): Int = Host[1]++
fun compIdxPrefix(): Int = ++Host[1]
fun nestedObjIdx(): Int = Nested.Inner[1]++
fun singletonIndexArg(m: MapLike): Int = m[Key]++

fun objPropPostfixControl(): Int = A.x++
fun objPropPrefixControl(): Int = ++A.x
fun compPropPostfixControl(): Int = Host.y++
fun objExtPropControl(): Int = A.ext++
fun compExtPropControl(): Int = Host.cExt++
";

#[test]
fn index_incdec_spills_singleton_operands_unlike_property_qualifiers() {
    let classes =
        common::classes_against_kotlinc_module(&[("IndexIncDecSingletonOperands.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
