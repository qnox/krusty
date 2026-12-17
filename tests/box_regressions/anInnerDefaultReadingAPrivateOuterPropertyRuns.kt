class Holder {
    private val config = "cfg"
    inner class Fake(val item: String = config)
    fun run(): String = Fake().item
}
fun box(): String = if (Holder().run() == "cfg") "OK" else Holder().run()
