package fixture.genericreference

class Segment<E>(val id: Long, val value: E)

private fun <E> nextSegment(id: Long, previous: Segment<E>): Segment<E> =
    Segment(id, previous.value)

fun <E> segmentFactory(): (Long, Segment<E>) -> Segment<E> = ::nextSegment
