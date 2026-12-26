open class Animal
class Dog(val legs: Int) : Animal()

fun legs(animal: Animal): Int = if (animal is Dog) animal.legs else 0

fun later(animal: Any?): Int {
    if (animal == null) return -1
    if (animal !is Dog) return 0
    return animal.legs
}

fun box(): String {
    val total = legs(Dog(4)) + legs(Animal()) + later(Dog(2)) + later(null) + later("x")
    return if (total == 5) "OK" else "fail: $total"
}
