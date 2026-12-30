@file:OptIn(org.jetbrains.kotlin.fir.SessionConfiguration::class)

package krusty.pluginhost

import org.jetbrains.kotlin.fir.expressions.FirAnnotation
import org.jetbrains.kotlin.fir.expressions.FirCollectionLiteral
import org.jetbrains.kotlin.fir.expressions.FirEnumEntryDeserializedAccessExpression
import org.jetbrains.kotlin.fir.expressions.FirGetClassCall
import org.jetbrains.kotlin.fir.expressions.FirLiteralExpression
import org.jetbrains.kotlin.fir.expressions.FirPropertyAccessExpression
import org.jetbrains.kotlin.fir.expressions.FirVarargArgumentsExpression
import org.jetbrains.kotlin.fir.references.FirResolvedNamedReference
import org.jetbrains.kotlin.fir.symbols.impl.FirEnumEntrySymbol
import org.jetbrains.kotlin.fir.types.ConeKotlinTypeProjection
import org.jetbrains.kotlin.fir.types.type
import org.jetbrains.kotlin.fir.expressions.FirExpression
import org.jetbrains.kotlin.fir.expressions.builder.buildAnnotation
import org.jetbrains.kotlin.fir.expressions.builder.buildAnnotationArgumentMapping
import org.jetbrains.kotlin.fir.expressions.builder.buildArgumentList
import org.jetbrains.kotlin.fir.expressions.builder.buildClassReferenceExpression
import org.jetbrains.kotlin.fir.expressions.builder.buildCollectionLiteral
import org.jetbrains.kotlin.fir.expressions.builder.buildEnumEntryDeserializedAccessExpression
import org.jetbrains.kotlin.fir.expressions.builder.buildGetClassCall
import org.jetbrains.kotlin.fir.expressions.builder.buildLiteralExpression
import org.jetbrains.kotlin.fir.expressions.buildUnaryArgumentList
import org.jetbrains.kotlin.fir.types.ConeKotlinType
import org.jetbrains.kotlin.fir.types.ConeTypeProjection
import org.jetbrains.kotlin.fir.types.builder.buildResolvedTypeRef
import org.jetbrains.kotlin.fir.types.classId
import org.jetbrains.kotlin.fir.types.coneType
import org.jetbrains.kotlin.fir.types.resolvedType
import org.jetbrains.kotlin.fir.types.constructClassLikeType
import org.jetbrains.kotlin.name.ClassId
import org.jetbrains.kotlin.name.Name
import org.jetbrains.kotlin.name.StandardClassIds
import org.jetbrains.kotlin.types.ConstantValueKind
import java.io.DataInputStream
import java.io.DataOutputStream

/** An annotation on a sent declaration: its class, and the arguments it was written with. */
internal class AnnotationHeader(val classId: ClassId, val arguments: List<Pair<Name, FirExpression>>)

/** `krusty_plugin_api::fir::AnnotationValue`'s tags. */
private const val BOOLEAN = 0
private const val BYTE = 1
private const val SHORT = 2
private const val INT = 3
private const val LONG = 4
private const val UBYTE = 5
private const val USHORT = 6
private const val UINT = 7
private const val ULONG = 8
private const val FLOAT = 9
private const val DOUBLE = 10
private const val CHAR = 11
private const val STRING = 12
private const val ENUM = 13
private const val CLASS = 14
private const val ANNOTATION = 15
private const val ARRAY = 16

internal fun DataInputStream.readAnnotation(): AnnotationHeader = AnnotationHeader(
    readClassId(),
    readList { Name.identifier(readString()) to readArgumentValue() },
)

internal fun firAnnotation(annotation: AnnotationHeader): FirAnnotation = buildAnnotation {
    annotationTypeRef = buildResolvedTypeRef { coneType = classType(annotation.classId) }
    argumentMapping = buildAnnotationArgumentMapping {
        for ((name, value) in annotation.arguments) mapping[name] = value
    }
}

private fun classType(id: ClassId, vararg arguments: ConeTypeProjection): ConeKotlinType =
    id.constructClassLikeType(arrayOf(*arguments), false)

private fun literal(kind: ConstantValueKind, value: Any): FirExpression =
    buildLiteralExpression(source = null, kind = kind, value = value, setType = true)

/** An argument as the expression kotlinc reads it from a compiled annotation. */
private fun DataInputStream.readArgumentValue(): FirExpression = when (val tag = readByte().toInt()) {
    BOOLEAN -> literal(ConstantValueKind.Boolean, readBoolean())
    BYTE -> literal(ConstantValueKind.Byte, readByte())
    SHORT -> literal(ConstantValueKind.Short, readShort())
    INT -> literal(ConstantValueKind.Int, readInt())
    LONG -> literal(ConstantValueKind.Long, readLong())
    UBYTE -> literal(ConstantValueKind.UnsignedByte, readByte())
    USHORT -> literal(ConstantValueKind.UnsignedShort, readShort())
    UINT -> literal(ConstantValueKind.UnsignedInt, readInt())
    ULONG -> literal(ConstantValueKind.UnsignedLong, readLong())
    FLOAT -> literal(ConstantValueKind.Float, Float.fromBits(readInt()))
    DOUBLE -> literal(ConstantValueKind.Double, Double.fromBits(readLong()))
    CHAR -> literal(ConstantValueKind.Char, readChar())
    STRING -> literal(ConstantValueKind.String, String(CharArray(readInt()) { readChar() }))
    ENUM -> {
        val id = readClassId()
        val entry = Name.identifier(readString())
        buildEnumEntryDeserializedAccessExpression {
            enumClassId = id
            enumEntryName = entry
        }
    }
    CLASS -> {
        var literalClass = classType(readClassId())
        repeat(readInt()) { literalClass = classType(StandardClassIds.Array, literalClass) }
        val kClass = classType(StandardClassIds.KClass, literalClass)
        buildGetClassCall {
            coneTypeOrNull = kClass
            argumentList = buildUnaryArgumentList(
                buildClassReferenceExpression {
                    coneTypeOrNull = kClass
                    classTypeRef = buildResolvedTypeRef { coneType = literalClass }
                },
            )
        }
    }
    ANNOTATION -> firAnnotation(readAnnotation())
    ARRAY -> {
        val elements = readList { readArgumentValue() }
        buildCollectionLiteral {
            coneTypeOrNull = classType(
                StandardClassIds.Array,
                elements.firstOrNull()?.resolvedType ?: classType(StandardClassIds.Any),
            )
            argumentList = buildArgumentList { arguments += elements }
        }
    }
    else -> throw Refused("unknown annotation value $tag")
}

/** Writes [annotations] of a generated declaration with their arguments, each a constant. */
internal fun DataOutputStream.writeAnnotations(annotations: List<FirAnnotation>) {
    writeInt(annotations.size)
    for (annotation in annotations) writeAnnotation(annotation)
}

private fun DataOutputStream.writeAnnotation(annotation: FirAnnotation) {
    val id = annotation.annotationTypeRef.coneType.classId ?: throw Refused("a generated annotation has no class")
    writeClassId(id)
    val arguments = annotation.argumentMapping.mapping
    writeInt(arguments.size)
    for ((name, value) in arguments) {
        writeString(name.asString())
        writeArgumentValue(value) {
            "the plugin generated the annotation ${id.asFqNameString()} with an argument " +
                "`${name.asString()}` that krusty does not take yet"
        }
    }
}

/** Writes an argument from the shapes kotlinc's builders give a constant one, or refuses it. */
private fun DataOutputStream.writeArgumentValue(expression: FirExpression, refusal: () -> String) {
    when (expression) {
        is FirLiteralExpression -> writeLiteral(expression, refusal)
        is FirEnumEntryDeserializedAccessExpression ->
            writeEnumEntry(expression.enumClassId, expression.enumEntryName)
        is FirPropertyAccessExpression -> {
            val entry = (expression.calleeReference as? FirResolvedNamedReference)?.resolvedSymbol
                as? FirEnumEntrySymbol ?: throw Refused(refusal())
            writeEnumEntry(
                entry.callableId?.classId ?: throw Refused(refusal()),
                entry.callableId?.callableName ?: throw Refused(refusal()),
            )
        }
        is FirGetClassCall -> {
            // The expression is a `KClass<T>`, whatever it names the class by.
            var named = (expression.resolvedType.typeArguments.singleOrNull() as? ConeKotlinType)
                ?: throw Refused(refusal())
            var dimensions = 0
            while (named.classId == StandardClassIds.Array) {
                named = (named.typeArguments.single() as? ConeKotlinTypeProjection)?.type
                    ?: throw Refused(refusal())
                dimensions++
            }
            writeByte(CLASS)
            writeClassId(named.classId?.takeUnless { it.isLocal } ?: throw Refused(refusal()))
            writeInt(dimensions)
        }
        is FirAnnotation -> {
            writeByte(ANNOTATION)
            writeAnnotation(expression)
        }
        is FirCollectionLiteral -> writeElements(expression.argumentList.arguments, refusal)
        is FirVarargArgumentsExpression -> writeElements(expression.arguments, refusal)
        else -> throw Refused(refusal())
    }
}

private fun DataOutputStream.writeElements(elements: List<FirExpression>, refusal: () -> String) {
    writeByte(ARRAY)
    writeInt(elements.size)
    for (element in elements) writeArgumentValue(element, refusal)
}

private fun DataOutputStream.writeEnumEntry(enum: ClassId, entry: Name) {
    writeByte(ENUM)
    writeClassId(enum)
    writeString(entry.asString())
}

private fun DataOutputStream.writeLiteral(literal: FirLiteralExpression, refusal: () -> String) {
    fun number() = literal.value as? Number ?: throw Refused(refusal())
    when (literal.kind) {
        ConstantValueKind.Boolean -> {
            writeByte(BOOLEAN)
            writeBoolean(literal.value as Boolean)
        }
        ConstantValueKind.Byte -> {
            writeByte(BYTE)
            writeByte(number().toInt())
        }
        ConstantValueKind.Short -> {
            writeByte(SHORT)
            writeShort(number().toInt())
        }
        ConstantValueKind.Int -> {
            writeByte(INT)
            writeInt(number().toInt())
        }
        ConstantValueKind.Long -> {
            writeByte(LONG)
            writeLong(number().toLong())
        }
        ConstantValueKind.UnsignedByte -> {
            writeByte(UBYTE)
            writeByte(number().toInt())
        }
        ConstantValueKind.UnsignedShort -> {
            writeByte(USHORT)
            writeShort(number().toInt())
        }
        ConstantValueKind.UnsignedInt -> {
            writeByte(UINT)
            writeInt(number().toInt())
        }
        ConstantValueKind.UnsignedLong -> {
            writeByte(ULONG)
            writeLong(number().toLong())
        }
        ConstantValueKind.Float -> {
            writeByte(FLOAT)
            writeInt(number().toFloat().toRawBits())
        }
        ConstantValueKind.Double -> {
            writeByte(DOUBLE)
            writeLong(number().toDouble().toRawBits())
        }
        ConstantValueKind.Char -> {
            writeByte(CHAR)
            writeChar((literal.value as Char).code)
        }
        ConstantValueKind.String -> {
            val text = literal.value as String
            writeByte(STRING)
            writeInt(text.length)
            writeChars(text)
        }
        else -> throw Refused(refusal())
    }
}
