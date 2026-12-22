// MODULE: lib
// FILE: Producer.kt
package fixture.smartcastsafe

// Each safe call follows a smart cast of its receiver. Kotlin/Wasm 2.3.20 still wrote a null check
// around the compiler temporary of such a call, though the temporary is typed non-null. The
// selectors exercise a reference, a primitive and a function value.
fun smartCastLength(text: String?): Int? = if (text == null) null else text?.length

fun smartCastNot(flag: Boolean?): Boolean? = if (flag == null) null else flag?.not()

fun smartCastCall(callback: (() -> String)?): String? =
    if (callback == null) null else callback?.invoke()

// MODULE: main(lib)
// FILE: Consumer.kt
import fixture.smartcastsafe.smartCastCall
import fixture.smartcastsafe.smartCastLength
import fixture.smartcastsafe.smartCastNot

fun box(): String {
    if (smartCastLength(null) != null) return "length of null"
    if (smartCastLength("text") != 4) return "length"
    if (smartCastNot(null) != null) return "not of null"
    if (smartCastNot(false) != true) return "not false"
    if (smartCastNot(true) != false) return "not true"
    var calls = 0
    if (smartCastCall(null) != null) return "call of null"
    if (smartCastCall { calls++; "once" } != "once") return "call"
    if (calls != 1) return "the callback ran $calls times"
    return "OK"
}
