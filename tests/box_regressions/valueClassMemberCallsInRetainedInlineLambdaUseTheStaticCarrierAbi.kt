
// LANGUAGE: +JvmInlineMultiFieldValueClasses
OPTIONAL_JVM_INLINE_ANNOTATION
value class Item(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Items(val storage: IntArray) {
    fun contains(element: Item): Boolean = storage.contains(element.value)
    fun containsAll(elements: Collection<Item>): Boolean =
        elements.all { contains(it) }
}

fun box(): String =
    if (Items(intArrayOf(1, 2)).containsAll(listOf(Item(1), Item(2)))) "OK" else "Fail"
