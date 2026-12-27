package accesses

val greeting = "hi"

var counter = 1

fun greet(): String = greeting

fun bump() {
    counter = counter + 1
}

class Holder {
    var count: Int = 2

    fun next(): Int {
        count = count + counter
        this.count = count + 1
        return this.count
    }
}
