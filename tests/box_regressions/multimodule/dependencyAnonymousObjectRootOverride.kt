// MODULE: lib
package fixture

class Markers {
    companion object {
        val token: Any = object {
            override fun toString(): String = "OK"
        }
    }
}

fun readToken(): String = Markers.token.toString()

// MODULE: main(lib)
package fixture

fun box(): String = readToken()
