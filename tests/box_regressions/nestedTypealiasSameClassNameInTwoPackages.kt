// WITH_STDLIB
// Two packages declare a class with the same simple name and a private nested alias each. Every
// alias belongs to its own file's class, not to the last class of that name the module declares.
// FILE: first.kt
package first

class Host {
    private typealias Text = String
    fun read(value: Text): Int = value.length
}

// FILE: second.kt
package second

class Host {
    private typealias Count = Int
    fun twice(value: Count): Int = value * 2
}

// FILE: main.kt
fun box(): String {
    if (first.Host().read("abc") != 3) return "first"
    if (second.Host().twice(4) != 8) return "second"
    return "OK"
}
