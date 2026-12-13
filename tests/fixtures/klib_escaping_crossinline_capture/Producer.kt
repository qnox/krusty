package fixture.crossinlinecapture

private inline fun defer(crossinline action: () -> Int): () -> Int = { action() }

fun plusOne(start: Int): () -> Int = defer { start + 1 }
