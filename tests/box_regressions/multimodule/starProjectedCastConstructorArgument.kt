// WITH_STDLIB
// A dependency passes `x as Sel<*>` to a generic constructor whose parameter is `Sel<Q>`: the KLIB
// passes the star-projected value where the constructor's parameter is typed `Sel<Any?>`, as
// kotlinx.coroutines' MutexImpl.onLockRegFunction does with
// `SelectInstanceWithOwner(select as SelectInstanceInternal<*>, owner)` (reached from `Mutex()`).
// MODULE: lib
// FILE: lib.kt
package lib

interface Sel<R> { fun answer(): String }

class SelImpl<R> : Sel<R> { override fun answer(): String = "OK" }

class WithOwner<Q>(val select: Sel<Q>, val owner: Any?)

fun register(select: Any, owner: Any?): String = WithOwner(select as Sel<*>, owner).select.answer()

fun make(): Any = SelImpl<Int>()

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String = register(make(), null)
