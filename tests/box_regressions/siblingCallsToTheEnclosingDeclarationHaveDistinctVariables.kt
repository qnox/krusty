// Two calls to the same enclosing declaration in one contextual expression own independent
// inference variables. The expected `Pair` slots may therefore complete them differently even
// though both variables originate from the same declaration-owned `Box<T>` formal.

class Box<T>(val value: T? = null) {
fun split(): Pair<Box<String>, Box<Int>> = Pair(Box(), Box())
}
fun box(): String {
val pair = Box<Unit>().split()
return if (pair.first.value == null && pair.second.value == null) "OK" else "FAIL"
}
