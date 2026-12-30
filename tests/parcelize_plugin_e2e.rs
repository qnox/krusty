//! kotlinc's Parcelize compiler plugin, as krusty's native pass.
//!
//! `-Xplugin=parcelize-compiler.jar` makes every `@Parcelize` class that implements
//! `android.os.Parcelable` parcelable: the frontend declares `describeContents()` and
//! `writeToParcel(Parcel, Int)`, and the transform gives them bodies and adds the static `CREATOR`
//! with its local `Creator` class. The fixtures build against small `android.os` stubs whose
//! `Parcel` really stores values, so `box()` writes each class to a parcel and reads it back
//! through its `CREATOR`. Every class krusty emits must equal kotlinc's byte for byte.

use std::path::PathBuf;

use super::common;
use super::compiler_plugin_fixture::{
    assert_same_classes_and_box, kotlinc_plugin_jar, PluginFixture,
};

const PARCELABLE: &str = r#"package android.os;

public interface Parcelable {
    int CONTENTS_FILE_DESCRIPTOR = 1;
    int PARCELABLE_WRITE_RETURN_VALUE = 1;
    int describeContents();
    void writeToParcel(Parcel dest, int flags);
    interface Creator<T> {
        T createFromParcel(Parcel source);
        T[] newArray(int size);
    }
}
"#;

const PARCEL: &str = r#"package android.os;

import android.annotation.Nullable;
import java.util.ArrayList;

public final class Parcel {
    private final ArrayList<Object> values = new ArrayList<>();
    private int position;

    public static Parcel obtain() { return new Parcel(); }
    public void setDataPosition(int position) { this.position = position; }
    public int dataSize() { return values.size(); }

    private Object next() { return values.get(position++); }

    public void writeString(@Nullable String value) { values.add(value); }
    public @Nullable String readString() { return (String) next(); }
    public void writeByte(byte value) { values.add(value); }
    public byte readByte() { return (Byte) next(); }
    public void writeInt(int value) { values.add(value); }
    public int readInt() { return (Integer) next(); }
    public void writeLong(long value) { values.add(value); }
    public long readLong() { return (Long) next(); }
    public void writeFloat(float value) { values.add(value); }
    public float readFloat() { return (Float) next(); }
    public void writeDouble(double value) { values.add(value); }
    public double readDouble() { return (Double) next(); }
    public void writeIntArray(@Nullable int[] value) { values.add(value == null ? null : value.clone()); }
    public @Nullable int[] createIntArray() { return (int[]) next(); }
    public void writeByteArray(@Nullable byte[] value) { values.add(value == null ? null : value.clone()); }
    public @Nullable byte[] createByteArray() { return (byte[]) next(); }
    public void writeLongArray(@Nullable long[] value) { values.add(value == null ? null : value.clone()); }
    public @Nullable long[] createLongArray() { return (long[]) next(); }
    public void writeFloatArray(@Nullable float[] value) { values.add(value == null ? null : value.clone()); }
    public @Nullable float[] createFloatArray() { return (float[]) next(); }
    public void writeDoubleArray(@Nullable double[] value) { values.add(value == null ? null : value.clone()); }
    public @Nullable double[] createDoubleArray() { return (double[]) next(); }
    public void writeBooleanArray(@Nullable boolean[] value) { values.add(value == null ? null : value.clone()); }
    public @Nullable boolean[] createBooleanArray() { return (boolean[]) next(); }
    public void writeCharArray(@Nullable char[] value) { values.add(value == null ? null : value.clone()); }
    public @Nullable char[] createCharArray() { return (char[]) next(); }
    public void writeParcelable(@Nullable Parcelable value, int flags) { values.add(value); }
    public @Nullable <T extends Parcelable> T readParcelable(@Nullable ClassLoader loader) { return (T) next(); }
    public void writeSerializable(@Nullable java.io.Serializable value) { values.add(value); }
    public @Nullable java.io.Serializable readSerializable() { return (java.io.Serializable) next(); }
}
"#;

/// `android.jar`'s nullability annotation, which its `Parcel` states on every member that accepts
/// or returns `null`.
const ANDROID_NULLABLE: &str = r#"package android.annotation;
public @interface Nullable {}
"#;

/// The `android.os` stubs, compiled once per test, and the Parcelize runtime's annotations.
fn android_classpath() -> Vec<PathBuf> {
    android_classpath_with(&[])
}

/// The Android stubs plus `extra` Java sources.
fn android_classpath_with(extra: &[(&str, &str)]) -> Vec<PathBuf> {
    let mut sources = vec![
        ("Parcelable.java".to_string(), PARCELABLE.to_string()),
        ("Parcel.java".to_string(), PARCEL.to_string()),
        ("Nullable.java".to_string(), ANDROID_NULLABLE.to_string()),
    ];
    sources.extend(
        extra
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string())),
    );
    let (stubs, _) =
        common::javac_compile(&sources, &[]).expect("javac compiles the android stubs");
    vec![stubs, kotlinc_plugin_jar("parcelize-runtime.jar")]
}

fn parcelize_switches() -> Vec<String> {
    vec![format!(
        "-Xplugin={}",
        kotlinc_plugin_jar("parcelize-compiler.jar").display()
    )]
}

const ROUND_TRIP: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class User(
    val name: String,
    val nick: String?,
    val age: Int,
    val id: Long,
    val flag: Byte,
    val ratio: Float,
    val score: Double?,
    val level: Int?,
) : Parcelable

@Parcelize
class Scalars(
    val flag: Boolean,
    val maybeFlag: Boolean?,
    val small: Short,
    val maybeSmall: Short?,
    val letter: Char,
    val maybeLetter: Char?,
) : Parcelable

@Parcelize
class Unsigned(
    val byte: UByte,
    val short: UShort,
    val int: UInt,
    val long: ULong,
    val maybeInt: UInt?,
    val maybeLong: ULong?,
    val maybeByte: UByte?,
    val maybeShort: UShort?,
) : Parcelable

@Parcelize
class Arrays(
    val ints: IntArray,
    val bytes: ByteArray,
    val longs: LongArray?,
    val floats: FloatArray,
    val doubles: DoubleArray,
    val flags: BooleanArray?,
    val chars: CharArray,
) : Parcelable

enum class Color { RED, GREEN, BLUE }

@Parcelize
class Palette(val main: Color, val accent: Color?, val tag: String) : Parcelable

@Parcelize
class Inner(val x: Int) : Parcelable

@Parcelize
class Holder(val inner: Inner, val maybe: Inner?, val any: Parcelable, val maybeAny: Parcelable?) : Parcelable

class Outer {
    @Parcelize
    class Point(val x: Int, val y: Long?) : Parcelable
}

@Suppress("UNCHECKED_CAST")
fun <T> creator(type: Class<T>): Parcelable.Creator<T> =
    type.getField("CREATOR").get(null) as Parcelable.Creator<T>

fun <T : Parcelable> roundTrip(value: T, type: Class<T>): T {
    val parcel = Parcel.obtain()
    value.writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    return creator(type).createFromParcel(parcel)
}

fun ub(value: Int): UByte = value.toUByte()

fun us(value: Int): UShort = value.toUShort()

fun box(): String {
    val user = User("ann", null, 30, 7L, 1, 1.5f, 2.5, null)
    if (user.describeContents() != 0) return "describeContents"
    val back = roundTrip(user, User::class.java)
    if (back.name != "ann" || back.nick != null || back.age != 30 || back.id != 7L) return "user"
    if (back.flag != 1.toByte() || back.ratio != 1.5f) return "user primitives"
    if (back.score != 2.5 || back.level != null) return "user nullable"
    val other = roundTrip(User("bo", "b", 1, 2L, 3, 4f, null, 5), User::class.java)
    if (other.nick != "b" || other.score != null || other.level != 5) return "other"
    val point = roundTrip(Outer.Point(3, 4L), Outer.Point::class.java)
    if (point.x != 3 || point.y != 4L) return "point"
    if (roundTrip(Outer.Point(1, null), Outer.Point::class.java).y != null) return "point null"
    val scalars = roundTrip(Scalars(true, null, -7, 9, 'k', null), Scalars::class.java)
    if (!scalars.flag || scalars.maybeFlag != null) return "booleans"
    if (scalars.small != (-7).toShort() || scalars.maybeSmall != 9.toShort()) return "shorts"
    if (scalars.letter != 'k' || scalars.maybeLetter != null) return "chars"
    val others = roundTrip(Scalars(false, true, 0, null, '\u00e9', 'z'), Scalars::class.java)
    if (others.flag || others.maybeFlag != true || others.maybeSmall != null) return "other scalars"
    if (others.letter != '\u00e9' || others.maybeLetter != 'z') return "other chars"
    val unsigned = roundTrip(
        Unsigned(ub(200), us(60000), 4000000000u, 18000000000000000000uL, null, 5uL, ub(7), null),
        Unsigned::class.java,
    )
    if (unsigned.byte != 200.toUByte() || unsigned.short != 60000.toUShort()) return "small unsigned"
    if (unsigned.int != 4000000000u || unsigned.long != 18000000000000000000uL) return "unsigned"
    if (unsigned.maybeInt != null || unsigned.maybeLong != 5uL) return "nullable unsigned"
    if (unsigned.maybeByte != 7.toUByte() || unsigned.maybeShort != null) return "nullable small"
    val arrays = roundTrip(
        Arrays(
            intArrayOf(1, -2),
            byteArrayOf(3),
            null,
            floatArrayOf(1.5f),
            doubleArrayOf(2.5, 3.5),
            booleanArrayOf(true, false),
            charArrayOf('a', 'b'),
        ),
        Arrays::class.java,
    )
    if (!arrays.ints.contentEquals(intArrayOf(1, -2)) || !arrays.bytes.contentEquals(byteArrayOf(3))) {
        return "int and byte arrays"
    }
    if (arrays.longs != null || !arrays.floats.contentEquals(floatArrayOf(1.5f))) return "arrays"
    if (!arrays.doubles.contentEquals(doubleArrayOf(2.5, 3.5))) return "double array"
    if (!arrays.flags!!.contentEquals(booleanArrayOf(true, false))) return "boolean array"
    if (!arrays.chars.contentEquals(charArrayOf('a', 'b'))) return "char array"
    val palette = roundTrip(Palette(Color.GREEN, null, "p"), Palette::class.java)
    if (palette.main != Color.GREEN || palette.accent != null || palette.tag != "p") return "enum"
    if (roundTrip(Palette(Color.BLUE, Color.RED, ""), Palette::class.java).accent != Color.RED) {
        return "nullable enum"
    }
    val holder = roundTrip(Holder(Inner(1), null, Inner(2), Inner(3)), Holder::class.java)
    if (holder.inner.x != 1 || holder.maybe != null) return "parcelable"
    if ((holder.any as Inner).x != 2 || (holder.maybeAny as Inner).x != 3) return "parcelable interface"
    val users = creator(User::class.java).newArray(2)
    if (users.size != 2 || users[0] != null) return "newArray"
    return "OK"
}
"#;

/// Strings, primitives (booleans, shorts, chars, unsigned integers, primitive arrays and enums included) and their nullable forms, top-level and nested classes: `describeContents`,
/// `writeToParcel`, `CREATOR` and its local `Creator` class with their bridges, generic signature
/// and debug tables match kotlinc's, and each class reads back what it wrote.
#[test]
fn parcelized_classes_match_kotlinc_and_round_trip() {
    let fixture = PluginFixture::new("parcelize-round-trip");
    let sources = [("User.kt", ROUND_TRIP)];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const DATA_CLASS: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
data class Counter(val label: String, val count: Int) : Parcelable {
    fun bumped(): Counter = copy(count = count + 1)
}

fun box(): String {
    val parcel = Parcel.obtain()
    Counter("clicks", 2).bumped().writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val back = Counter::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Counter>
    val counter = back.createFromParcel(parcel)
    if (counter != Counter("clicks", 3)) return "round trip"
    if (counter.component1() != "clicks" || counter.component2() != 3) return "components"
    return "OK"
}
"#;

/// A `data class` is parcelable too: the members the plugin declares (`describeContents`,
/// `writeToParcel`) precede the `componentN`, `copy`, `toString`, `hashCode` and `equals` the
/// compiler generates for it, as in kotlinc, and the class reads back what it wrote.
#[test]
fn a_parcelized_data_class_matches_kotlinc_and_round_trips() {
    let fixture = PluginFixture::new("parcelize-data-class");
    let sources = [("Counter.kt", DATA_CLASS)];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const PARCELABLE_THROUGH_SUPERTYPE: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

sealed interface Target : Parcelable

interface Inputs

@Parcelize
data class Messages(val focused: String?) : Target

@Parcelize
data class Call(val room: String, val audio: Boolean) : Inputs, Target

fun box(): String {
    val parcel = Parcel.obtain()
    Messages("e").writeToParcel(parcel, 0)
    Call("r", true).writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val messages = Messages::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Messages>
    @Suppress("UNCHECKED_CAST")
    val call = Call::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Call>
    if (messages.createFromParcel(parcel) != Messages("e")) return "messages"
    if (call.createFromParcel(parcel) != Call("r", true)) return "call"
    return "OK"
}
"#;

/// A class is parcelable through any supertype that is `Parcelable`, not only when it lists
/// `Parcelable` itself: the generated members, `CREATOR` and `Creator` match kotlinc's.
#[test]
fn a_class_parcelable_through_a_supertype_matches_kotlinc_and_round_trips() {
    let fixture = PluginFixture::new("parcelize-supertype");
    let sources = [("Target.kt", PARCELABLE_THROUGH_SUPERTYPE)];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const PARCELABLE_SUBTYPE_PROPERTIES: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

sealed interface Target : Parcelable

@Parcelize
data class Room(val id: String) : Target

@Parcelize
data class Call(val room: Room) : Target

@Parcelize
data class Screen(val target: Target, val maybe: Target?, val raw: Parcelable?) : Parcelable

fun box(): String {
    val parcel = Parcel.obtain()
    val screen = Screen(Call(Room("r")), null, Room("raw"))
    screen.writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val creator = Screen::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Screen>
    if (creator.createFromParcel(parcel) != screen) return "screen"
    return "OK"
}
"#;

/// A property typed as a `Parcelable` subtype is written with `writeParcelable` and read back
/// through `readParcelable` cast to its type, like kotlinc.
#[test]
fn parcelable_subtype_properties_match_kotlinc_and_round_trip() {
    let fixture = PluginFixture::new("parcelize-parcelable-properties");
    let sources = [("Screen.kt", PARCELABLE_SUBTYPE_PROPERTIES)];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const SERIALIZABLE_PROPERTIES: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import java.io.Serializable
import kotlinx.parcelize.Parcelize

class Point(val x: Int) : Serializable {
    override fun equals(other: Any?) = other is Point && other.x == x
    override fun hashCode() = x
}

open class Shape(val sides: Int) : Serializable {
    override fun equals(other: Any?) = other is Shape && other.sides == sides
    override fun hashCode() = sides
}

interface Marker : Serializable

class Tag(val name: String) : Marker {
    override fun equals(other: Any?) = other is Tag && other.name == name
    override fun hashCode() = name.hashCode()
}

@JvmInline
value class RoomId(val value: String) : Serializable

@JvmInline
value class Count(val value: Int) : Serializable

@Parcelize
class Place(
    val point: Point,
    val maybePoint: Point?,
    val shape: Shape,
    val marker: Marker,
    val tag: Tag?,
    val raw: Serializable,
    val room: RoomId,
    val maybeRoom: RoomId?,
    val count: Count,
    val date: java.util.Date,
    val failure: Throwable?,
    val names: java.util.LinkedList<String>,
) : Parcelable {
    override fun equals(other: Any?) = other is Place && point == other.point &&
        maybePoint == other.maybePoint && shape == other.shape && marker == other.marker &&
        tag == other.tag && raw == other.raw && room == other.room &&
        maybeRoom == other.maybeRoom && count == other.count && date == other.date &&
        failure === other.failure && names == other.names

    override fun hashCode() = point.hashCode()
}

fun box(): String {
    val parcel = Parcel.obtain()
    val failure = IllegalStateException("boom")
    val place = Place(
        Point(1), null, Shape(4), Tag("a"), Tag("b"), Point(2), RoomId("r"), null, Count(3),
        java.util.Date(5L), failure, java.util.LinkedList(listOf("n")),
    )
    place.writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val creator = Place::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Place>
    if (creator.createFromParcel(parcel) != place) return "place"
    return "OK"
}
"#;

/// A property whose type inherits `java.io.Serializable` and has no serializer of its own, a
/// `Serializable` value class included, is written with `writeSerializable` and read back through
/// `readSerializable` cast to its type, like kotlinc.
#[test]
fn serializable_properties_match_kotlinc_and_round_trip() {
    let fixture = PluginFixture::new("parcelize-serializable-properties");
    let sources = [("Place.kt", SERIALIZABLE_PROPERTIES)];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const DECLARED_PARCELABLES: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

class Pin(val x: Int) : Parcelable {
    override fun describeContents(): Int = 0

    override fun writeToParcel(parcel: Parcel, flags: Int) {
        parcel.writeInt(x)
    }

    companion object {
        @JvmField
        val CREATOR: Parcelable.Creator<Pin> = object : Parcelable.Creator<Pin> {
            override fun createFromParcel(source: Parcel): Pin = Pin(source.readInt() + 100)

            override fun newArray(size: Int): Array<Pin?> = arrayOfNulls(size)
        }
    }
}

@Parcelize
class Holder(
    val pin: Pin,
    val maybePin: Pin?,
    val far: Far,
    val maybeFar: Far?,
    val elsewhere: Elsewhere,
    val maybeElsewhere: Elsewhere?,
) : Parcelable

fun box(): String {
    val parcel = Parcel.obtain()
    val holder = Holder(
        Pin(1), null, Far(2), Far(3), Elsewhere(4), null,
    )
    holder.writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val creator = Holder::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Holder>
    val back = creator.createFromParcel(parcel)
    if (back.pin.x != 101 || back.maybePin != null) return "pin"
    if (back.far.x != 102 || back.maybeFar?.x != 103) return "far"
    if (back.elsewhere.x != 4 || back.maybeElsewhere != null) return "elsewhere"
    return "OK"
}
"#;

const DECLARED_PARCELABLES_OTHER_FILE: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

class Far(val x: Int) : Parcelable {
    override fun describeContents(): Int = 0

    override fun writeToParcel(parcel: Parcel, flags: Int) {
        parcel.writeInt(x)
    }

    companion object {
        @JvmField
        val CREATOR: Parcelable.Creator<Far> = object : Parcelable.Creator<Far> {
            override fun createFromParcel(source: Parcel): Far = Far(source.readInt() + 100)

            override fun newArray(size: Int): Array<Far?> = arrayOfNulls(size)
        }
    }
}

@Parcelize
class Elsewhere(val x: Int) : Parcelable
"#;

/// A final class of the module with a `@JvmField` companion `CREATOR`, declared by this file or
/// another, and a `@Parcelize` class of another file are written through their own
/// `writeToParcel` and read through `CREATOR`. Every class matches kotlinc's.
#[test]
fn declared_parcelables_match_kotlinc_and_round_trip() {
    let fixture = PluginFixture::new("parcelize-declared-parcelables");
    let sources = [
        ("Holder.kt", DECLARED_PARCELABLES),
        ("Far.kt", DECLARED_PARCELABLES_OTHER_FILE),
    ];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const CUSTOM_CREATOR_TYPE: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

class Odd(val x: Int) : Parcelable {
    override fun describeContents(): Int = 0

    override fun writeToParcel(parcel: Parcel, flags: Int) {
        parcel.writeInt(x)
    }

    companion object {
        @JvmField
        val CREATOR = OddCreator()
    }
}

class OddCreator : Parcelable.Creator<Odd> {
    override fun createFromParcel(source: Parcel): Odd = Odd(source.readInt())

    override fun newArray(size: Int): Array<Odd?> = arrayOfNulls(size)
}

@Parcelize
class Odds(val odd: Odd) : Parcelable
"#;

/// A `CREATOR` declared as a class other than `Parcelable.Creator` is called through that class's
/// own `createFromParcel`, which the port does not select yet, so the property is refused.
#[test]
fn a_creator_declared_as_another_class_is_refused() {
    let fixture = PluginFixture::new("parcelize-custom-creator-type");
    let sources = [("Odd.kt", CUSTOM_CREATOR_TYPE)];
    assert_eq!(
        fixture.krusty_refuses(
            "main",
            &sources,
            &android_classpath(),
            &parcelize_switches()
        ),
        "<fixture>/main/src/Odd.kt:27:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Odds(val odd: Odd) : Parcelable\n\
         ^\n"
    );
}

const OBJECTS: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

sealed interface Target : Parcelable

@Parcelize
object Single : Parcelable

@Parcelize
data object Root : Target

@Parcelize
data object Settings : Target

class Host {
    @Parcelize
    companion object : Parcelable
}

fun box(): String {
    val parcel = Parcel.obtain()
    Single.writeToParcel(parcel, 0)
    Root.writeToParcel(parcel, 0)
    Host.Companion.writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val single = Single::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Single>
    @Suppress("UNCHECKED_CAST")
    val root = Root::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Root>
    if (single.createFromParcel(parcel) !== Single) return "single"
    if (root.createFromParcel(parcel) !== Root) return "root"
    @Suppress("UNCHECKED_CAST")
    val companion = Host.Companion::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Host.Companion>
    if (companion.createFromParcel(parcel) !== Host.Companion) return "companion"
    return "OK"
}
"#;

/// A parcelized `object` or `data object` writes the marker `1` and reads back its one instance;
/// the members, `CREATOR` and `Creator` match kotlinc's.
#[test]
fn parcelized_objects_match_kotlinc_and_round_trip() {
    let fixture = PluginFixture::new("parcelize-objects");
    let sources = [("Objects.kt", OBJECTS)];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const ENUMS: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
enum class Level : Parcelable { Low, High }

@Parcelize
class Holder(val level: Level, val maybe: Level?) : Parcelable

@Parcelize
enum class Mode(val code: Int) : Parcelable {
    Fast(1),
    Slow(2) {
        override fun label() = "slow"
    };

    open fun label() = "mode"
}

fun box(): String {
    val parcel = Parcel.obtain()
    Level.High.writeToParcel(parcel, 0)
    Mode.Slow.writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val level = Level::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Level>
    @Suppress("UNCHECKED_CAST")
    val mode = Mode::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Mode>
    if (level.createFromParcel(parcel) !== Level.High) return "level"
    val holderParcel = Parcel.obtain()
    Holder(Level.Low, null).writeToParcel(holderParcel, 0)
    Holder(Level.High, Level.Low).writeToParcel(holderParcel, 0)
    holderParcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val holder = Holder::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Holder>
    val first = holder.createFromParcel(holderParcel)
    val second = holder.createFromParcel(holderParcel)
    if (first.level !== Level.Low || first.maybe != null) return "holder1"
    if (second.level !== Level.High || second.maybe !== Level.Low) return "holder2"
    if (mode.createFromParcel(parcel) !== Mode.Slow) return "mode"
    return "OK"
}
"#;

/// A parcelized `enum class` writes its constant's name and reads it back through `valueOf`, with
/// the same members, `CREATOR` and `Creator` as kotlinc; constructor parameters and entries with
/// bodies do not change that.
#[test]
fn parcelized_enums_match_kotlinc_and_round_trip() {
    let fixture = PluginFixture::new("parcelize-enums");
    let sources = [("Enums.kt", ENUMS)];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const UNSUPPORTED: &str = r#"package demo

import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class Tags(val tags: List<String>) : Parcelable

@Parcelize
interface Marker : Parcelable

@Parcelize
class Bundled(val extras: android.os.Bundle) : Parcelable

@Parcelize
class Persistable(val extras: android.os.PersistableBundle) : Parcelable

@Parcelize
class Flags(val flags: android.util.SparseBooleanArray) : Parcelable

@JvmInline
value class Token(val value: String) : Parcelable {
    override fun describeContents(): Int = 0
    override fun writeToParcel(parcel: android.os.Parcel, flags: Int) = parcel.writeString(value)
}

@Parcelize
class Tokens(val token: Token) : Parcelable

object Singleton : java.io.Serializable

@Parcelize
class Singletons(val single: Singleton) : Parcelable

@Parcelize
class Boxed(val number: java.lang.Integer) : Parcelable

@Parcelize
class Linked(val ids: java.util.ArrayList<Int>) : Parcelable

@Parcelize
class Named(val names: Array<String>) : Parcelable

@Parcelize
class Shorts(val shorts: ShortArray) : Parcelable
"#;

const BUNDLE: &str = r#"package android.os;

public class Bundle implements Parcelable {
    public int describeContents() { return 0; }
    public void writeToParcel(Parcel dest, int flags) {}
}
"#;

const PERSISTABLE_BUNDLE: &str = r#"package android.os;

public class PersistableBundle implements Parcelable {
    public int describeContents() { return 0; }
    public void writeToParcel(Parcel dest, int flags) {}
}
"#;

const SPARSE_BOOLEAN_ARRAY: &str = r#"package android.util;

public class SparseBooleanArray implements android.os.Parcelable {
    public int describeContents() { return 0; }
    public void writeToParcel(android.os.Parcel dest, int flags) {}
}
"#;

/// A class the port does not cover yet is refused with a diagnostic naming it, never compiled
/// without its parcelable members.
#[test]
fn unsupported_parcelized_classes_are_refused() {
    let fixture = PluginFixture::new("parcelize-unsupported");
    let sources = [("Tags.kt", UNSUPPORTED)];
    assert_eq!(
        fixture.krusty_refuses(
            "main",
            &sources,
            &android_classpath_with(&[
                ("Bundle.java", BUNDLE),
                ("PersistableBundle.java", PERSISTABLE_BUNDLE),
                ("SparseBooleanArray.java", SPARSE_BOOLEAN_ARRAY),
            ]),
            &parcelize_switches()
        ),
        "<fixture>/main/src/Tags.kt:7:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Tags(val tags: List<String>) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:10:1: error: krusty's Parcelize compiler plugin does not \
         support a parcelized interface, annotation or value class yet; compile this module \
         with kotlinc\n\
         interface Marker : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:13:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Bundled(val extras: android.os.Bundle) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:16:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Persistable(val extras: android.os.PersistableBundle) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:19:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Flags(val flags: android.util.SparseBooleanArray) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:28:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Tokens(val token: Token) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:33:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Singletons(val single: Singleton) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:36:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Boxed(val number: java.lang.Integer) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:39:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Linked(val ids: java.util.ArrayList<Int>) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:42:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Named(val names: Array<String>) : Parcelable\n\
         ^\n\
         <fixture>/main/src/Tags.kt:45:1: error: krusty's Parcelize compiler plugin does not \
         support a property of this type yet; compile this module with kotlinc\n\
         class Shorts(val shorts: ShortArray) : Parcelable\n\
         ^\n"
    );
}

const CLASS_TYPE_PARCELER: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parceler
import kotlinx.parcelize.Parcelize
import kotlinx.parcelize.TypeParceler

object PairParceler : Parceler<Pair<Int, Int>> {
    override fun create(parcel: Parcel): Pair<Int, Int> = parcel.readInt() to parcel.readInt()
    override fun Pair<Int, Int>.write(parcel: Parcel, flags: Int) {
        parcel.writeInt(first)
        parcel.writeInt(second)
    }
}

@Parcelize
@TypeParceler<Pair<Int, Int>, PairParceler>
class Holder(val pair: Pair<Int, Int>) : Parcelable
"#;

/// A class-level `@TypeParceler` replaces the serializer of a property type, which the port does
/// not implement, so the class is refused instead of written as the `Serializable` pair.
#[test]
fn a_class_level_type_parceler_is_refused() {
    let fixture = PluginFixture::new("parcelize-type-parceler");
    let sources = [("Holder.kt", CLASS_TYPE_PARCELER)];
    assert_eq!(
        fixture.krusty_refuses(
            "main",
            &sources,
            &android_classpath(),
            &parcelize_switches()
        ),
        "<fixture>/main/src/Holder.kt:19:7: error: krusty's Parcelize compiler plugin does not \
         support a parcelized class with a Parcelize annotation other than @Parcelize yet; \
         compile this module with kotlinc\n\
         class Holder(val pair: Pair<Int, Int>) : Parcelable\n\
         \x20     ^^^^^^\n"
    );
}

const CUSTOM_PARCELER: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parceler
import kotlinx.parcelize.Parcelize

@Parcelize
class Tagged(val id: Int) : Parcelable {
    companion object : Parceler<Tagged> {
        override fun create(parcel: Parcel): Tagged = Tagged(parcel.readInt() + 1)
        override fun Tagged.write(parcel: Parcel, flags: Int) = parcel.writeInt(id - 1)
    }
}
"#;

/// A companion that is a custom `Parceler` replaces the generated serialization, which the port does
/// not delegate to yet, so the class is refused instead of compiled with the wrong parcel format.
#[test]
fn a_class_with_a_custom_parceler_companion_is_refused() {
    let fixture = PluginFixture::new("parcelize-custom-parceler");
    let sources = [("Tagged.kt", CUSTOM_PARCELER)];
    assert_eq!(
        fixture.krusty_refuses(
            "main",
            &sources,
            &android_classpath(),
            &parcelize_switches()
        ),
        "<fixture>/main/src/Tagged.kt:9:1: error: krusty's Parcelize compiler plugin does not \
         support a parcelized class whose companion object is a custom Parceler yet; compile \
         this module with kotlinc\n\
         class Tagged(val id: Int) : Parcelable {\n\
         ^\n"
    );
}

const PARCELER_BY_SUB_INTERFACE: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parceler
import kotlinx.parcelize.Parcelize

interface Counting<T> : Parceler<T>

@Parcelize
class Counted(val id: Int) : Parcelable {
    companion object : Counting<Counted> {
        override fun create(parcel: Parcel): Counted = Counted(parcel.readInt() + 1)
        override fun Counted.write(parcel: Parcel, flags: Int) = parcel.writeInt(id - 1)
    }
}
"#;

/// A companion reaches `Parceler` through a sub-interface of it just the same.
#[test]
fn a_companion_that_is_a_parceler_through_a_sub_interface_is_refused() {
    let fixture = PluginFixture::new("parcelize-sub-interface-parceler");
    let sources = [("Counted.kt", PARCELER_BY_SUB_INTERFACE)];
    assert_eq!(
        fixture.krusty_refuses(
            "main",
            &sources,
            &android_classpath(),
            &parcelize_switches()
        ),
        "<fixture>/main/src/Counted.kt:11:1: error: krusty's Parcelize compiler plugin does not \
         support a parcelized class whose companion object is a custom Parceler yet; compile \
         this module with kotlinc\n\
         class Counted(val id: Int) : Parcelable {\n\
         ^\n"
    );
}

const RAW_VALUE: &str = r#"package demo

import android.os.Parcelable
import kotlinx.parcelize.Parcelize
import kotlinx.parcelize.RawValue

@Parcelize
class Raw(
    val name: String,
    val tag: @RawValue String,
) : Parcelable
"#;

/// A runtime type-use annotation chooses another serializer; the frontend refuses the property
/// that carries it, since only its declared type shows it.
#[test]
fn a_runtime_type_annotation_is_refused_at_its_property() {
    let fixture = PluginFixture::new("parcelize-raw-value");
    let sources = [("Raw.kt", RAW_VALUE)];
    assert_eq!(
        fixture.krusty_refuses(
            "main",
            &sources,
            &android_classpath(),
            &parcelize_switches()
        ),
        "<fixture>/main/src/Raw.kt:10:5: error: krusty's Parcelize compiler plugin does not \
         support a property type with a Parcelize annotation yet; compile this module with \
         kotlinc\n\
         \x20   val tag: @RawValue String,\n\
         \x20   ^^^^^^^^^^^^^^^^^^^^^^^^^\n"
    );
}

const WITH_COMPANION: &str = r#"package demo

import android.os.Parcel
import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class Counter(val label: String, val count: Int) : Parcelable {
    companion object {
        val start = 5
        fun of(label: String) = Counter(label, start)
    }
}

fun box(): String {
    val parcel = Parcel.obtain()
    Counter.of("clicks").writeToParcel(parcel, 0)
    parcel.setDataPosition(0)
    @Suppress("UNCHECKED_CAST")
    val back = Counter::class.java.getField("CREATOR").get(null) as Parcelable.Creator<Counter>
    val counter = back.createFromParcel(parcel)
    if (counter.label != "clicks" || counter.count != 5) return "round trip"
    return "OK"
}
"#;

/// A parcelized class with a companion object matches kotlinc byte for byte and reads back what it
/// wrote: `CREATOR` and the companion's `Companion` field and statics coexist in the class.
#[test]
fn a_parcelized_class_with_a_companion_matches_kotlinc_and_round_trips() {
    let fixture = PluginFixture::new("parcelize-companion");
    let sources = [("Counter.kt", WITH_COMPANION)];
    let switches = parcelize_switches();
    let classpath = android_classpath();
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    let mut runtime = classpath;
    runtime.push(common::stdlib_jar());
    assert_same_classes_and_box(&reference, &krusty, &runtime);
}

const TAGGED: &str = r#"package demo

import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class Tagged(val label: String, val count: Int) : Parcelable
"#;

/// The names of a class file's fields, in declaration order.
fn field_names(class: &[u8]) -> Vec<String> {
    krusty::jvm::classreader::parse_class(class)
        .expect("a readable class")
        .fields
        .iter()
        .map(|field| field.name.to_string())
        .collect()
}

/// Every class krusty writes for `TAGGED` with the Parcelize plugin of `release`'s distribution,
/// under that release's language settings.
fn krusty_classes(
    source: &str,
    release: krusty::kotlin_version::KotlinVersion,
    lib: &std::path::Path,
    classpath: &[PathBuf],
) -> Vec<(String, Vec<u8>)> {
    use krusty::plugins::cli::PluginConfig;
    use krusty::plugins::registry::{Activation, PluginRegistry};
    let mut config = PluginConfig::none();
    config
        .plugin_jars
        .push(lib.join("parcelize-compiler.jar").display().to_string());
    let releases = [release.to_string()];
    let reproduced_releases = releases.iter().map(String::as_str).collect::<Vec<_>>();
    let resolved = PluginRegistry::with_builtins().resolve(&Activation {
        config: &config,
        classpath: &[],
        module_name: "main",
        codegen_host: false,
        module_ir_host: krusty::plugins::registry::ModuleIrHost::Absent,
        reproduced_releases: &reproduced_releases,
    });
    assert!(
        !resolved.has_errors(),
        "the Parcelize plugin of {release} is reproduced: {:?}",
        resolved
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message())
            .collect::<Vec<_>>()
    );
    let settings = krusty::language_settings::LanguageSettings::for_release(
        release,
        krusty::language_version::LanguageVersion::default_for(release),
        None,
        &[],
    )
    .expect("release settings");
    let mut jars = classpath.to_vec();
    jars.push(common::stdlib_jar());
    let inputs = [krusty::source::SourceInput::kotlin(source).with_file_stem("Tagged")];
    let stems = ["Tagged".to_string()];
    let mut diags = krusty::diag::DiagSink::new();
    let outputs = common::on_compiler_thread(|| {
        let cp = common::fresh_classpath(&jars, Some(common::jdk_modules().as_path()));
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp.clone()).expect("JVM provider"),
        );
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            &inputs,
            krusty::frontend::PlatformProvider::new(
                krusty::compilation_target::CompilationTarget::Jvm,
                platform,
            )
            .with_native_plugins(resolved.native),
            &krusty::features::Session::from(settings.features.clone()),
            |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
            &mut diags,
        );
        let backend = krusty_jvm::JvmBackend::new(cp)
            .with_pre_release_metadata(settings.features.is_pre_release())
            .with_metadata_version(None)
            .with_class_major(None);
        krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags)
    });
    assert!(
        !diags.has_errors(),
        "krusty compiles the source: {:?}",
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic
                .message(krusty::diag::DiagnosticNames::Rendered)
                .into_owned())
            .collect::<Vec<_>>()
    );
    outputs
        .into_iter()
        .map(|(path, bytes)| (path.trim_end_matches(".class").to_string(), bytes))
        .collect()
}

/// `Tagged`'s field table as kotlinc `release` writes it and as krusty writes it under that
/// release's language settings.
fn creator_field_tables(
    source: &str,
    release: krusty::kotlin_version::KotlinVersion,
) -> (Vec<String>, Vec<String>) {
    let name = release.to_string();
    let lib = common::kotlinc_server::kotlinc_lib_for_release(&name)
        .unwrap_or_else(|| panic!("kotlinc {name} is provisioned"));
    let scratch = common::scratch_dir().expect("a scratch directory");
    let main = scratch.join("Tagged.kt");
    std::fs::write(&main, source).expect("write the source");
    let out = scratch.join("kotlinc");
    let classpath = android_classpath();
    let joined = classpath
        .iter()
        .map(|entry| entry.display().to_string())
        .collect::<Vec<_>>()
        .join(":");
    let arguments = vec![
        format!("-Xplugin={}", lib.join("parcelize-compiler.jar").display()),
        "-cp".to_string(),
        joined,
        "-d".to_string(),
        out.display().to_string(),
        main.display().to_string(),
    ];
    let (code, diagnostics) =
        common::kotlinc_server::kotlinc_compile_for_release(&name, &arguments)
            .unwrap_or_else(|| panic!("kotlinc {name} runs"));
    assert_eq!(code, 0, "kotlinc {name} rejected the source: {diagnostics}");
    let reference =
        field_names(&std::fs::read(out.join("demo/Tagged.class")).expect("Tagged.class"));

    let files = krusty_classes(source, release, &lib, &classpath);
    let (_, class) = files
        .iter()
        .find(|(name, _)| name == "demo/Tagged")
        .expect("krusty writes Tagged");
    (reference, field_names(class))
}

/// The 2.5 plugin inserts `CREATOR` before every declaration of the parcelized class, so its field
/// leads the field table, ahead of the `Companion` field; the 2.4 plugin appends it.
#[test]
fn creator_leads_the_field_table_from_2_5_and_trails_it_before() {
    let (reference, krusty) =
        creator_field_tables(TAGGED, krusty::kotlin_version::KotlinVersion::V2_5_0);
    assert_eq!(krusty, reference);
    assert_eq!(reference.first().map(String::as_str), Some("CREATOR"));
    let (reference, krusty) =
        creator_field_tables(TAGGED, krusty::kotlin_version::KotlinVersion::V2_4_21);
    assert_eq!(krusty, reference);
    assert_eq!(reference.last().map(String::as_str), Some("CREATOR"));
}

const TAGGED_WITH_COMPANION: &str = r#"package demo

import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
class Tagged(val label: String, val count: Int) : Parcelable {
    companion object {
        val shared = 1
    }
}
"#;

/// A parcelized class with a companion object keeps `CREATOR` first on the 2.5 program-order field
/// table, ahead of the `Companion` field that stands where the `companion object` is written, and
/// keeps the earlier layout before 2.5.
#[test]
fn creator_stays_first_beside_the_companion_field_from_2_5() {
    for release in [
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        krusty::kotlin_version::KotlinVersion::V2_4_21,
    ] {
        let (reference, krusty) = creator_field_tables(TAGGED_WITH_COMPANION, release);
        assert_eq!(krusty, reference, "{release}");
    }
    let (reference, _) = creator_field_tables(
        TAGGED_WITH_COMPANION,
        krusty::kotlin_version::KotlinVersion::V2_5_0,
    );
    assert_eq!(
        reference,
        ["CREATOR", "label", "count", "Companion", "shared"]
    );
}

/// The object's synthesized singleton field leads the JVM field table even on a release
/// where the plugin prepends its creator to the source declarations.
#[test]
fn a_parcelized_singleton_places_instance_before_its_creator() {
    let source = r#"package demo

import android.os.Parcelable
import kotlinx.parcelize.Parcelize

@Parcelize
object Tagged : Parcelable
"#;
    for release in [
        krusty::kotlin_version::KotlinVersion::V2_5_0,
        krusty::kotlin_version::KotlinVersion::V2_4_21,
    ] {
        let (reference, krusty) = creator_field_tables(source, release);
        assert_eq!(reference, ["INSTANCE", "CREATOR"], "{release}");
        assert_eq!(krusty, reference, "{release}");
    }
}
