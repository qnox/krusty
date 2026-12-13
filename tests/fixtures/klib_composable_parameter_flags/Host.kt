package fixture.composeflags

import androidx.compose.runtime.Composable

interface Host {
    fun install(content: @Composable () -> Unit)
    fun installPlain(content: () -> Unit)
}
