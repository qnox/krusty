package fixture.inlinesharedfield

private inline fun twice(step: () -> Unit) {
    step()
    step()
}

fun accumulate(seed: Int): Int {
    var total = seed
    val updater = object {
        fun update() {
            twice { total += 3 }
        }
    }
    updater.update()
    return total
}
