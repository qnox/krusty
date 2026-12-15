package fixture.copydefaults

data class Record(val key: Int, val label: String?, val offset: Int?)

fun copyKey(input: Record, key: Int): Record = input.copy(key = key)

fun copyOffset(input: Record, offset: Int?): Record = input.copy(offset = offset)

fun copyFully(input: Record, key: Int, label: String?, offset: Int?): Record =
    input.copy(key, label, offset)
