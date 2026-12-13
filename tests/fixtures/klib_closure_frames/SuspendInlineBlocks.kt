package lib

import kotlin.coroutines.intrinsics.suspendCoroutineUninterceptedOrReturn

suspend inline fun <T> suspendWith(crossinline block: () -> T): T =
    suspendCoroutineUninterceptedOrReturn { _ -> block() }

suspend fun first(): Int = suspendWith { 1 }

suspend fun second(): Int = suspendWith { 2 }
