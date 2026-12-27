package fixture.compiledproperty

import androidx.compose.runtime.Composable

class Slots {
    var content: @Composable () -> Unit = {}
    fun read(): @Composable () -> Unit = content
    fun write(value: @Composable () -> Unit) {
        content = value
    }
}
