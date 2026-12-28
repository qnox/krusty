package compiled.dispatch

import androidx.compose.runtime.Composable


interface Renderer<T> {
    @Composable fun render(value: T)
}
class StringRenderer(val record: (String) -> Unit) : Renderer<String> {
    @Composable override fun render(value: String) {
        record(value)
    }
}

@Composable
fun renderThroughInterface(renderer: Renderer<String>, value: String) {
    renderer.render(value)
}
