package fixture.smartcastsafe

fun smartCastLength(text: String?): Int? = if (text == null) null else text?.length

fun smartCastNot(flag: Boolean?): Boolean? = if (flag == null) null else flag?.not()

fun smartCastCall(callback: (() -> String)?): String? =
    if (callback == null) null else callback?.invoke()
