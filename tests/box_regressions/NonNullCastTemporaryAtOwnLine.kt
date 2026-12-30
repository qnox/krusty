interface Provider

class Reg(val service: Any)

class Impl : Provider

fun sameLine(items: List<Reg>): Provider {
    val provider = items.first().service as Provider
    return provider
}

fun nextLine(items: List<Reg>): Provider {
    val provider = items.first()
        .service as Provider
    return provider
}

fun ownLine(items: List<Reg>): Provider {
    val provider =
        items
            .first()
            .service as Provider
    return provider
}

fun box(): String {
    val items = listOf(Reg(Impl()))
    if (sameLine(items) !is Impl) return "Fail same line"
    if (nextLine(items) !is Impl) return "Fail next line"
    if (ownLine(items) !is Impl) return "Fail own line"
    return "OK"
}
