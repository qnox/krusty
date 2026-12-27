// WITH_STDLIB
// A constructor taking a value class is named in metadata by its marker accessor, except a private
// one and a sealed class's, which record the erased constructor.
@JvmInline
value class Tag(val text: String)

sealed class Primary(val tag: Tag)

sealed class Secondary {
    var text = ""

    constructor(tag: Tag) {
        text = tag.text
    }
}

class Hidden(var text: String) {
    private constructor(tag: Tag) : this(tag.text)

    companion object {
        fun of(text: String): Hidden = Hidden(Tag(text))
    }
}

class FromPrimary : Primary(Tag("O"))

class FromSecondary : Secondary(Tag(""))

fun box(): String = FromPrimary().tag.text + FromSecondary().text + Hidden.of("K").text
