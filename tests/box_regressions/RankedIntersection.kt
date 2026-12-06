// WITH_STDLIB
fun format(x: Int, suffix: Char = 'K'): String = x.toString() + suffix

class Sample {
    fun <T : CharSequence> pick(f: (T) -> String): String = "member"
}

fun Sample.pick(f: (Int) -> String): String = f(1)

val action: (Int) -> String = ::format

fun box(): String = if (Sample().pick(action) == "1K") "OK" else "wrong overload"
