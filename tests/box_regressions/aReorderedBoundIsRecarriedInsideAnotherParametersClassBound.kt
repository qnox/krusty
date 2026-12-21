// FIX_KOTLINC_DEFECTS: PrimitiveBoundAfterInterfaceBoundCrashes, WasmPrimitiveBoundAfterInterfaceBoundIsInvalid
interface Marker
open class Box<T>(val value: T)
class IntBox : Box<Int>(41), Marker

fun <X, T> take(box: T): X
    where X : Comparable<Int>, X : Int, T : Marker, T : Box<X> = box.value

fun box(): String = if (take<Int, IntBox>(IntBox()) == 41) "OK" else "nested bound"
