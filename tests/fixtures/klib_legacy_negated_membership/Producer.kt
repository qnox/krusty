package fixture.membership

fun outside(value: Long, first: Long, last: Long): Boolean =
    value !in first..last
