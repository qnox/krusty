typealias BadAlias = NotLoaded
typealias Mixed = (BadAlias) -> Missing

fun use(mixed: Mixed) {}
