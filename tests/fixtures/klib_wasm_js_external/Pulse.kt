package fixture.host

private external fun registerPulse(handler: () -> Unit, tag: Int): Int

private external fun recordPulse()

private external fun completePulse(): Int

fun sendPulse(): Int {
    val ticket = registerPulse({ recordPulse() }, 7)
    return ticket + completePulse()
}

private external fun registerWithArgument(handler: (Int) -> Unit)

fun sendPulseWithArgument() {
    registerWithArgument { _ -> }
}
