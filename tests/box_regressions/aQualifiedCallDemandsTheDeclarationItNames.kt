// A QUALIFIED call to a declaration whose return is not determined yet.
// 
// The receiver names the owner and the callee spells the declaration — the same pair a bare-name
// demand needs. Without the seam the call's type stayed the marker and the function that owned it
// settled to `Unit`, so every use of it reported a mismatch against the wrong type.

fun String.head2() = if (length >= 2) subSequence(0, 2) else null
fun width(s: String) = s.head2()?.length
fun box(): String = if (width("123") == 2) "OK" else "FAIL"
