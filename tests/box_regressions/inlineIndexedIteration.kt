// WITH_STDLIB
class Indexed {
    fun list(items: List<String>): String {
        val out = StringBuilder()
        items.forEachIndexed { index, item -> out.append("$index:$item;") }
        return out.toString()
    }

    fun array(items: Array<String>): String {
        val out = StringBuilder()
        items.forEachIndexed { index, item -> out.append("$index:$item;") }
        return out.toString()
    }

    fun plainArray(items: Array<String>): String {
        val out = StringBuilder()
        items.forEach { item -> out.append("$item;") }
        return out.toString()
    }

    fun checkedIterable(items: Iterable<String>): String {
        val out = StringBuilder()
        items.forEachIndexed { index, item -> out.append("$index:$item;") }
        return out.toString()
    }
}

fun box(): String {
    val indexed = Indexed()
    val list = indexed.list(listOf("a", "b", "c"))
    if (list != "0:a;1:b;2:c;") return "list: $list"
    val array = indexed.array(arrayOf("x", "y"))
    if (array != "0:x;1:y;") return "array: $array"
    val plain = indexed.plainArray(arrayOf("p", "q"))
    if (plain != "p;q;") return "plain: $plain"
    val checked = indexed.checkedIterable(listOf("m", "n"))
    if (checked != "0:m;1:n;") return "checked: $checked"
    return "OK"
}
