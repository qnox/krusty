package fixture.compose

import androidx.compose.runtime.Composable

@Composable
fun Greeting(name: String, count: Int = 1) {
}

@Composable
fun Plain(value: Int) {
}

@Composable
fun Host(content: @Composable () -> Unit) {
    content()
}

@Composable
fun Item(label: String, content: @Composable (Int) -> Unit = {}) {
}

fun ordinary(value: Int): Int = value

@Composable
@androidx.compose.runtime.ComposableTarget("x")
fun Targeted() {
}

context(label: String)
@Composable
fun Scoped(content: @Composable () -> Unit) {
}
