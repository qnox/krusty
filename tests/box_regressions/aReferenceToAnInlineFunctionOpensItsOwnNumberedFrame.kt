// WITH_STDLIB
// kotlinc 2.5 names the frame of a reference to an inline function after the local function it
// makes of the reference, numbered like one when the name is already taken, whether the inline
// function taking the reference is declared in the program or in the standard library.
inline fun yes(value: String): Boolean = value.length > 0

inline fun keep(value: String, test: (String) -> Boolean): Boolean = test(value)

fun declared(value: String): Boolean = keep(value, ::yes) && keep(value, ::yes)

fun scoped(value: String): Boolean = value.let(String::isEmpty) || value.let(String::isEmpty)

fun box(): String = if (declared("a") && !scoped("a")) "OK" else "FAIL"
