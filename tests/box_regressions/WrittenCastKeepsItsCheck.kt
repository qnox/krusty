open class Animal
class Dog(val legs: Int) : Animal()

fun legs(animal: Animal): Int = (animal as Dog).legs

fun box(): String {
    var caught = false
    try {
        legs(Animal())
    } catch (e: ClassCastException) {
        caught = true
    }
    return if (caught && legs(Dog(4)) == 4) "OK" else "fail"
}
