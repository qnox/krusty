class MyClass { fun tag() = "mine" }

operator fun MyClass?.inc(): MyClass? = null

fun old(): String {
    var i: MyClass?
    i = MyClass()
    val j = i++
    return j.tag() + (if (i == null) "/null" else "/set")
}

fun box(): String {
    val result = old()
    return if (result == "mine/null") "OK" else "fail $result"
}
