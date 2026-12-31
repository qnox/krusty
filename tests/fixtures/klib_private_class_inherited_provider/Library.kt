package fixture

import provider.Provider

// Private to its file and abstract, as the serialization JSON tree decoder is: it declares no
// `tags`, so a call of it through a subclass names a fake override with a file-local signature.
private sealed class Tree : Provider() {
    fun render(): String = tags() + current()
}

private class Leaf : Tree() {
    override fun current(): String = "leaf"
}

fun renderLeaf(): String = Leaf().render()
