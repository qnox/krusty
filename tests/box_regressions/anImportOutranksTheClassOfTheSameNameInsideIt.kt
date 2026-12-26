// An explicit import outranks the package's own classifier, also inside that classifier: here the
// inferred type of `delegate` is the imported `Q`.
// FILE: lib.kt
package lib

class Q {
    fun answer(): String = "OK"
}

// FILE: main.kt
package app

import lib.Q

class Q {
    val delegate = Q()

    fun run(): String = delegate.answer()
}

fun box(): String = run {
    val own = makeOwn()
    own.run()
}

// FILE: own.kt
package app

fun makeOwn() = Q()
