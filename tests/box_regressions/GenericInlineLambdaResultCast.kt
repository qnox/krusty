inline fun <R> apply1(f: (Int) -> R): R = f(1)

fun upper(c: Char): CharSequence = apply1 { c.uppercase() }

fun text(c: Char): CharSequence = apply1 { c.toString() }

fun same(c: String): CharSequence = apply1 { c }

fun trimmed(c: String): CharSequence = apply1 { c.trim() }

fun exact(c: Char): String = apply1 { c.uppercase() }

fun narrowed(c: Any): CharSequence = apply1 { c as String }

fun box(): String {
    val got = upper('a').toString() + text('b') + same("c") + trimmed(" d ") + exact('e') + narrowed("f")
    return if (got == "AbcdEf") "OK" else "fail: $got"
}
