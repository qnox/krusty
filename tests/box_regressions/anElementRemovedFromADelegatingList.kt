// The element `removeAt` answers when it is called on a class that delegates the list, used as the
// class's element type: as a number, compared, and as a reference.

class Numbers(numbers: MutableList<Int>) : MutableList<Int> by numbers

class Longs(longs: MutableList<Long>) : MutableList<Long> by longs

class Names(names: MutableList<String>) : MutableList<String> by names

class Flags(flags: MutableList<Boolean?>) : MutableList<Boolean?> by flags

fun second(numbers: Numbers): Int = numbers.removeAt(1)

fun box(): String {
    val numbers = Numbers(mutableListOf(4, 5, 6))
    if (second(numbers) != 5) return "second"
    if (numbers.removeAt(1) + 1 != 7) return "sum"
    val last: Any = numbers.removeAt(0)
    if (last != 4 || numbers.size != 0) return "last"
    if (Longs(mutableListOf(1L, 2L)).removeAt(1) > 2L) return "long"
    if (Names(mutableListOf("a", "bc")).removeAt(1).length != 2) return "name"
    if (Flags(mutableListOf(null, true)).removeAt(0) != null) return "flag"
    return "OK"
}
