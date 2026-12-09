// LANGUAGE: +MultiPlatformProjects

// MODULE: dependency
class ItemImpl(val tag: String)

open class BaseImpl<T>(val item: T, val tags: List<ItemImpl>) {
    constructor(item: T) : this(item, emptyList())
}

// MODULE: lib-common(dependency)
expect class Item

open expect class Base<T> {
    constructor(item: T, tags: List<Item>)
    constructor(item: T)
}

class Child(item: String, tags: List<Item>) : Base<String>(item, tags)

// MODULE: lib(dependency)()(lib-common)
actual typealias Item = ItemImpl
actual typealias Base<T> = BaseImpl<T>

// MODULE: main(lib, dependency)
fun box(): String {
    val child = Child("O", listOf(ItemImpl("K")))
    return child.item + child.tags.single().tag
}
