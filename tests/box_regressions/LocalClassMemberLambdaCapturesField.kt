// A lambda in a member of a local class that reads or writes a value the class captured takes the
// value (a `Ref` for a mutable local) as its own capture. It does not take the instance to read
// the capture field from.

inline fun twice(step: () -> Unit) {
    step()
    step()
}

fun later(step: () -> Unit): () -> Unit = step

fun box(): String {
    val text = StringBuilder()
    var count = 1
    val counter = object {
        val label = "x"
        fun update() {
            twice { twice { text.append(label); count += 1 } }
            later { text.append('d'); count += 10 }()
        }
        val total: Int
            get() {
                var sum = 0
                twice { sum += text.length + count }
                return sum
            }
    }
    counter.update()
    if (text.toString() != "xxxxd") return "text=$text"
    if (count != 15) return "count=$count"
    if (counter.total != 40) return "total=${counter.total}"
    return "OK"
}
