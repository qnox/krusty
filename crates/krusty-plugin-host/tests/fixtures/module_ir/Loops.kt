package loops

fun more(value: Int): Boolean = value > 0

fun plain(flag: Boolean) {
    while (flag) {
        more(1)
    }
    while (flag) more(2)
    while (flag);
    while (flag) {}
}

fun after(flag: Boolean) {
    do {
        more(1)
    } while (flag)
    do more(2) while (flag)
    do {} while (flag)
    do {
        val inside = flag
    } while (inside)
}

fun left(flag: Boolean) {
    var count = 0
    outer@ while (count < 10) {
        inner@ do {
            if (flag) break
            if (count > 1) continue
            if (count > 2) break@outer
            if (count > 3) continue@outer
            count = count + 1
        } while (flag)
    }
}

fun alone(flag: Boolean) {
    if (flag) {
        do {} while (flag)
    }
    try {
        do {} while (flag)
    } finally {
        do {} while (flag)
    }
    do {
        do {} while (flag)
    } while (flag)
    while (flag) {
        while (flag) {}
    }
}
