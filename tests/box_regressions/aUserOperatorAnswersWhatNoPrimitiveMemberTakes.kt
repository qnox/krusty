operator fun Int.compareTo(c: Char): Int = if (c == 'O') 1 else -1
fun above(x: Int, c: Char): Boolean = x > c
fun box(): String = if (above(42, 'O') && !above(42, 'K')) "OK" else "fail"
