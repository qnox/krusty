class Host {
    typealias Handler = (Later) -> String
    typealias Later = (Missing) -> String

    fun use(handler: Handler) {}
}
