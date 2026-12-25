// FILE: Main.kt
package consumer
fun box(): String {
    val factory = Contract(value = 21)
    return if (factory.value == 31) "OK" else "fail"
}
// FILE: Contract.kt
package consumer
interface Contract {
    val value: Int
    companion object {
        operator fun invoke(offset: Int = 10, value: Int): Contract = Implementation(offset + value)
    }
}
private class Implementation(override val value: Int) : Contract
