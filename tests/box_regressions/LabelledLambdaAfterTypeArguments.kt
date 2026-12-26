class Maker {
    fun <T> make(block: () -> T): T = block()
}

fun <T> call(block: () -> T): T = block()

fun box(): String {
    val bare = call<String> bare@{
        if (true) return@bare "O"
        "fail: bare"
    }
    val member = Maker().make<String> member@{
        if (true) return@member "K"
        "fail: member"
    }
    return bare + member
}
