package caller

import owner.newCounter

class Holder {
    val result = { newCounter().count(2) }()
}

fun observed(): Int = Holder().result
