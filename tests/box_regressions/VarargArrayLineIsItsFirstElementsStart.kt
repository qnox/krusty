// WITH_STDLIB

class Port(val port: Int) {
    fun me() = this
}

class Image(val ports: List<Port>)

fun chained(p: Port): List<Port> {
    val ports =
        listOf(
            p
                .me(),
            p,
        )
    return ports
}

fun qualified(): Image =
    Image(
        ports =
            listOf(
                kotlin
                    .collections
                    .listOf(Port(1))
                    .first(),
                Port(2),
            ),
    )

fun box(): String = if (chained(Port(1)).size == 2 && qualified().ports.size == 2) "OK" else "fail"
