inline fun foo(arg: String = TODO()) = arg

fun box(): String = foo("OK")
