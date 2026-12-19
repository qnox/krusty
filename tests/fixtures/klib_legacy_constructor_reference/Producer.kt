package fixture.constructorref

class Product(val value: Int) {
    constructor(text: String) : this(text.length + 100)
}

fun mapped(input: Int?): Product? = input?.let(::Product)
