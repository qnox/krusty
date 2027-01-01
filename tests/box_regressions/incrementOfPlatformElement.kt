class Holder(val items: ArrayList<Int>)

fun statementPost(l: ArrayList<Int>) { l[0]++ }
fun valuePost(l: ArrayList<Int>): Int = l[0]++
fun statementPre(l: ArrayList<Int>) { ++l[0] }
fun longDec(l: ArrayList<Long>): Long = l[0]--
fun memberPost(h: Holder): Int = h.items[0]++

fun box(): String {
    val l = arrayListOf(1)
    statementPost(l)
    if (valuePost(l) != 2) return "valuePost"
    statementPre(l)
    if (memberPost(Holder(l)) != 4) return "memberPost"
    if (longDec(arrayListOf(7L)) != 7L) return "longDec"
    return if (l[0] == 5) "OK" else "element ${l[0]}"
}
