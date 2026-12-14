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
fun Pick(content: @Composable () -> Unit) {
}

@Composable
fun Pick(content: @Composable (Int) -> Unit) {
}

@Composable
fun Item(label: String, content: @Composable (Int) -> Unit = {}) {
}

@Composable
fun Many(vararg values: Int) {
}

fun ordinary(value: Int): Int = value

@Composable
fun Later(work: suspend () -> Unit) {
}

@Composable
fun Later(work: suspend (Int) -> Unit) {
}

fun Run(content: @Composable () -> Unit) {
}

@Composable
@androidx.compose.runtime.ComposableTarget("x")
fun Targeted() {
}

context(label: String)
@Composable
fun Scoped(content: @Composable () -> Unit) {
}
