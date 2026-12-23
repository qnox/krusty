package fixture

fun guarded(f: (() -> Int)?): (() -> Int)? = if (f != null) { { f() + 1 } } else null

fun safe(f: (() -> Int)?): (() -> Int)? = f?.let { { f() + 2 } }

fun box(): String {
    if (guarded(null) != null) return "guarded absent"
    if (safe(null) != null) return "safe absent"
    if (guarded { 10 }!!() != 11) return "guarded present"
    if (safe { 10 }!!() != 12) return "safe present"
    return "OK"
}
