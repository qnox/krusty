// MODULE: lib
// FILE: Views.kt
package fixture.narrowedresult

private interface Maker {
    fun make(): CharSequence
}

private class Impl : Maker {
    override fun make(): String = "OK"
}

fun result(): String {
    val maker: Maker = Impl()
    return maker.make().toString()
}

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.narrowedresult

fun box(): String = result()
