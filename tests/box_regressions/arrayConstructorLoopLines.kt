fun pick(flag: Boolean): Array<Int> {
    return if (flag)
        Array(3) { 100 }
    else
        Array(4) { 200 }
}

fun box(): String =
    if (pick(true).size == 3 && pick(false)[3] == 200) "OK" else "fail"
