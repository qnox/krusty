// FILE: main.kt
inline operator fun <reified T : Number> T.plus(other: Any): Boolean = other is T

inline fun <reified T : Number> viaOperator(x: T, y: Any): Boolean = x + y

fun box(): String = if (viaOperator(2, 3) && !viaOperator(2, 3L)) "OK" else "fail"
