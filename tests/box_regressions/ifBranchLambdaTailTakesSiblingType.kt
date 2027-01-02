// WITH_STDLIB
// The first branch's value is `run { produce() }`: `produce`'s result variable has no constraint
// of its own, so kotlinc fixes it to the sibling branch's `String`.
@Suppress("UNCHECKED_CAST")
fun <K> produce(): K = "OK" as K

fun choose(first: Boolean): String {
    val x = if (first) {
        run { produce() }
    } else {
        "other"
    }
    return x
}

fun box(): String {
    val chosen = choose(true)
    return if (choose(false) == "other") chosen else "fail"
}
