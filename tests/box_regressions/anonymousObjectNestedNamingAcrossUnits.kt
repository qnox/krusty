fun first(): String {
    val outer = object {
        val nested = object {
            val tag: String = "O"
        }
    }
    return outer.nested.tag
}

fun second(): String {
    val outer = object {
        val nested = object {
            val tag: String = "K"
        }
    }
    return outer.nested.tag
}

fun box(): String = first() + second()
