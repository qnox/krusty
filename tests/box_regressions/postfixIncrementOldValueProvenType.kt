class MyClass { fun tag() = "mine" }

operator fun MyClass?.inc(): MyClass? = null

operator fun Int?.inc(): Int? = null

fun reference(): String {
    var i: MyClass?
    i = MyClass()
    val j = i++
    return j.tag() + (if (i == null) "/null" else "/set")
}

fun primitive(): Int {
    var n: Int? = 1
    val m = n++
    return (m ?: 0) + 1 + (if (n == null) 10 else 20)
}

fun box(): String {
    val result = reference()
    if (result != "mine/null") return "fail $result"
    val boxed = primitive()
    return if (boxed == 12) "OK" else "fail primitive $boxed"
}
