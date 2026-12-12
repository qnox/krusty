package fixture.compiledinline

import androidx.compose.runtime.Composable

@Composable
inline fun <T> convert(input: T, callback: @Composable (T) -> T): T = callback(input)

@Composable
inline fun labeled(callback: @Composable () -> Unit) {
    callback()
}

class Provider<T>(val input: T) {
    @Composable
    inline fun pass(callback: @Composable (T) -> Unit) = callback(input)
}
