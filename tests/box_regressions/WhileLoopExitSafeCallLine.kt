// A smart-cast `while` loop on one line, followed by code on another line, ends at an exit label
// whose null-check pop kotlinc's line table does not claim: the line of the code after the loop
// starts after the pop, since the loop's closing marker stands between the exit label and that line.
class Link(val value: Int) {
    var next: Link? = null
}

fun sum(first: Link, visit: (Link) -> Unit): Int {
    var total = 0
    var current = first.next
    while (current != null) { visit(current); total += current.value; current = current.next }
    return total
}

fun box(): String {
    val head = Link(0)
    val second = Link(2)
    second.next = Link(3)
    val first = Link(1)
    first.next = second
    head.next = first
    var visited = 0
    val total = sum(head) { visited++ }
    return if (total == 6 && visited == 3) "OK" else "total=$total visited=$visited"
}
