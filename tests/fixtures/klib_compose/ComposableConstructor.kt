package fixture.compose

import androidx.compose.runtime.Composable

class Holder(private val content: @Composable () -> Unit, val label: String) {
    @Composable
    fun show() {
        content()
    }
}

fun makeHolder(content: @Composable () -> Unit): Any = Holder(content, "x")
