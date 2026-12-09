class BarImpl<E> : fixture.Bar<E>() {
    override fun (E & Any).foo() {}
}
