interface Left {
    class Category
}

interface Right {
    class Category
}

open class Base {
    class Kind(val value: String = "inherited")
}

class Category(val value: String = "top")

class Kind(val value: String = "top kind")

class One(val category: Category = Category()) : Left {
    fun body(): Category = Category()
}

class Both(val category: Category = Category()) : Left, Right, Base() {
    fun body(): String = Category().value + "/" + Kind().value
}

fun box(): String {
    val text = One().category.value + "/" + One().body().value + "/" +
        Both().category.value + "/" + Both().body()
    return if (text == "top/top/top/top/inherited") "OK" else text
}
