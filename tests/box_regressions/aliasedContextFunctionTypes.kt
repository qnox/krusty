// LANGUAGE: +ContextParameters

class Page(var text: String = "")

typealias Plain = context(Page) () -> Unit
typealias Receiving = context(Page) Int.(String) -> Unit
typealias Suspending<T> = suspend context(Page) T.(T) -> Unit

fun plain(): Plain = {}

fun receiving(): Receiving = {}

fun <T> suspending(): Suspending<T> = {}

fun inferred() = plain()

fun take(first: Plain, second: Receiving) {
    val page = Page()
    first(page)
    second(page, 1, "a")
}

fun box(): String {
    suspending<String>()
    take(inferred(), receiving())
    return "OK"
}
