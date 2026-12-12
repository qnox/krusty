package fixture.compiledinline

import androidx.compose.runtime.Composable

@Composable
inline fun <T> convert(input: T, callback: @Composable (T) -> T): T = callback(input)

@Composable
inline fun labeled(callback: @Composable () -> Unit) {
    callback()
}

@Composable
inline fun defaulted(callback: @Composable () -> Unit = {}) {
    callback()
}

@Suppress("NOTHING_TO_INLINE")
@Composable
inline fun empty() {}

class Provider<T>(val input: T) {
    @Composable
    inline fun pass(callback: @Composable (T) -> Unit) = callback(input)
}
