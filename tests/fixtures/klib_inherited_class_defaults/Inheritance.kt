package fixture.inheriteddefaults

interface Protocol {
    fun value(): Int
}

interface Defaults : Protocol {
    override fun value(): Int = 42
}

class Concrete : Defaults

fun read(receiver: Protocol): Int = receiver.value()

fun construct(): Protocol = Concrete()

fun useDefault(): Int = read(construct())
