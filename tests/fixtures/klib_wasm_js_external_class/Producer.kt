@file:OptIn(kotlin.js.ExperimentalWasmJsInterop::class)

package fixture.host

import kotlin.js.JsAny

private external class Counter {
    constructor(start: Int)

    fun add(amount: Int): Int

    fun peek(): JsAny?
}

class Holder {
    private val counter: Counter = Counter(7)
    private var kept: Counter? = Counter(1)

    fun total(amount: Int): Int = counter.add(amount) + (kept?.add(amount) ?: 0)

    fun held(): Boolean = kept?.peek() != null
}

fun hold(): Int = Holder().total(5)
