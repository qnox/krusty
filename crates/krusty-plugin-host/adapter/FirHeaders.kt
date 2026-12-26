@file:OptIn(
    org.jetbrains.kotlin.fir.symbols.SymbolInternals::class,
    org.jetbrains.kotlin.fir.PrivateSessionConstructor::class,
    org.jetbrains.kotlin.fir.resolve.providers.FirSymbolProviderInternals::class,
    org.jetbrains.kotlin.fir.SessionConfiguration::class,
    org.jetbrains.kotlin.fir.declarations.DirectDeclarationsAccess::class,
)

package krusty.pluginhost

import org.jetbrains.kotlin.KtLightSourceElement
import org.jetbrains.kotlin.KtNodeTypes
import org.jetbrains.kotlin.KtRealSourceElementKind
import org.jetbrains.kotlin.com.intellij.lang.LighterASTNode
import org.jetbrains.kotlin.com.intellij.openapi.util.Ref
import org.jetbrains.kotlin.com.intellij.psi.tree.IElementType
import org.jetbrains.kotlin.com.intellij.util.diff.FlyweightCapableTreeStructure
import org.jetbrains.kotlin.descriptors.ClassKind
import org.jetbrains.kotlin.descriptors.Modality
import org.jetbrains.kotlin.descriptors.Visibilities
import org.jetbrains.kotlin.descriptors.Visibility
import org.jetbrains.kotlin.fir.FirModuleData
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.FirSourceModuleData
import org.jetbrains.kotlin.fir.caches.FirCachesFactory
import org.jetbrains.kotlin.fir.caches.FirThreadUnsafeCachesFactory
import org.jetbrains.kotlin.fir.declarations.builder.buildOuterClassTypeParameterRef
import org.jetbrains.kotlin.fir.declarations.FirCallableDeclaration
import org.jetbrains.kotlin.fir.declarations.FirClass
import org.jetbrains.kotlin.fir.declarations.builder.buildAnonymousObject
import org.jetbrains.kotlin.fir.symbols.impl.FirAnonymousObjectSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirClassSymbol
import org.jetbrains.kotlin.fir.types.ConeDefinitelyNotNullType
import org.jetbrains.kotlin.fir.types.ConeClassLikeType
import org.jetbrains.kotlin.fir.types.constructClassType
import org.jetbrains.kotlin.fir.declarations.FirConstructor
import org.jetbrains.kotlin.fir.declarations.FirMemberDeclaration
import org.jetbrains.kotlin.fir.declarations.FirDeclaration
import org.jetbrains.kotlin.fir.declarations.FirDeclarationStatus
import org.jetbrains.kotlin.fir.declarations.FirNamedFunction
import org.jetbrains.kotlin.fir.declarations.FirProperty
import org.jetbrains.kotlin.fir.declarations.FirDeclarationOrigin
import org.jetbrains.kotlin.fir.declarations.FirFile
import org.jetbrains.kotlin.fir.declarations.FirRegularClass
import org.jetbrains.kotlin.fir.declarations.FirResolvePhase
import org.jetbrains.kotlin.fir.declarations.builder.buildNamedFunction
import org.jetbrains.kotlin.fir.declarations.builder.buildPrimaryConstructor
import org.jetbrains.kotlin.fir.declarations.builder.buildConstructor
import org.jetbrains.kotlin.fir.declarations.builder.buildProperty
import org.jetbrains.kotlin.fir.declarations.builder.buildRegularClass
import org.jetbrains.kotlin.fir.declarations.impl.FirDeclarationStatusImpl
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter
import org.jetbrains.kotlin.fir.extensions.FirExtensionSessionComponent
import org.jetbrains.kotlin.fir.extensions.FirPredicateBasedProvider
import org.jetbrains.kotlin.fir.extensions.FirStatusTransformerExtension
import org.jetbrains.kotlin.fir.extensions.predicate.AbstractPredicate
import org.jetbrains.kotlin.fir.extensions.predicate.LookupPredicate
import org.jetbrains.kotlin.fir.resolve.providers.FirProvider
import org.jetbrains.kotlin.fir.resolve.providers.FirSymbolProvider
import org.jetbrains.kotlin.fir.resolve.providers.FirSymbolNamesProvider
import org.jetbrains.kotlin.fir.resolve.providers.FirNullSymbolNamesProvider
import org.jetbrains.kotlin.fir.resolve.providers.symbolProvider
import org.jetbrains.kotlin.fir.resolve.transformers.FirDummyCompilerLazyDeclarationResolver
import org.jetbrains.kotlin.fir.scopes.FirKotlinScopeProvider
import org.jetbrains.kotlin.fir.symbols.FirLazyDeclarationResolver
import org.jetbrains.kotlin.fir.symbols.FirBasedSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirCallableSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirClassLikeSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirConstructorSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirNamedFunctionSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirPropertySymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirRegularPropertySymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirRegularClassSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirReplSnippetSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirScriptSymbol
import org.jetbrains.kotlin.fir.types.ConeTypeProjection
import org.jetbrains.kotlin.fir.types.builder.buildResolvedTypeRef
import org.jetbrains.kotlin.fir.types.classId
import org.jetbrains.kotlin.fir.types.coneType
import org.jetbrains.kotlin.fir.types.constructClassLikeType
import org.jetbrains.kotlin.fir.declarations.FirTypeParameter
import org.jetbrains.kotlin.fir.declarations.FirValueParameterKind
import org.jetbrains.kotlin.fir.declarations.builder.buildValueParameter
import org.jetbrains.kotlin.fir.declarations.builder.buildReceiverParameter
import org.jetbrains.kotlin.fir.declarations.builder.buildTypeParameter
import org.jetbrains.kotlin.fir.expressions.builder.buildExpressionStub
import org.jetbrains.kotlin.fir.symbols.impl.FirTypeParameterSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirValueParameterSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirReceiverParameterSymbol
import org.jetbrains.kotlin.fir.types.ConeAttributes
import org.jetbrains.kotlin.fir.types.ConeKotlinType
import org.jetbrains.kotlin.fir.types.ConeKotlinTypeProjectionIn
import org.jetbrains.kotlin.fir.types.ConeKotlinTypeProjectionOut
import org.jetbrains.kotlin.fir.types.ConeStarProjection
import org.jetbrains.kotlin.fir.types.FirTypeRef
import org.jetbrains.kotlin.fir.types.constructType
import org.jetbrains.kotlin.fir.types.impl.FirImplicitTypeRefImplWithoutSource
import org.jetbrains.kotlin.types.Variance
import org.jetbrains.kotlin.name.CallableId
import org.jetbrains.kotlin.name.ClassId
import org.jetbrains.kotlin.name.FqName
import org.jetbrains.kotlin.name.Name
import org.jetbrains.kotlin.name.StandardClassIds
import org.jetbrains.kotlin.platform.jvm.JvmPlatforms
import java.io.DataInputStream
import java.io.DataOutputStream

/**
 * What krusty resolved about a source class: identities and declared facts only, so the plugins'
 * FIR phases run over the same declarations krusty's frontend has, with no source text.
 */
internal class ClassHeader(
    val id: ClassId,
    /** A local class's names as the source writes them; [id] is then only how headers refer to it. */
    val localName: List<String>?,
    /** Null for an anonymous object. */
    val kind: ClassKind?,
    val visibility: Visibility,
    val modality: Modality?,
    val modifiers: Modifiers,
    val annotations: List<AnnotationHeader>,
    val typeParameters: List<TypeParameterHeader>,
    /** Those of enclosing declarations, listed after the class's own. */
    val capturedTypeParameters: List<CapturedTypeParameter>,
    val supertypes: List<TypeIdentity>,
    val members: List<MemberHeader>,
)

internal sealed interface CapturedTypeParameter {
    /** The [index]th of an enclosing class that was sent. */
    class OfClass(val owner: ClassId, val index: Int) : CapturedTypeParameter

    /** An enclosing function's or property's, which only the capturing class declares here. */
    class OfCallable(val header: TypeParameterHeader) : CapturedTypeParameter
}

private fun ClassHeader.capturedFromCallables() =
    capturedTypeParameters.filterIsInstance<CapturedTypeParameter.OfCallable>().map { it.header }

internal enum class MemberKind { FUNCTION, VAL, VAR, PRIMARY_CONSTRUCTOR, SECONDARY_CONSTRUCTOR }

internal class MemberHeader(
    val kind: MemberKind,
    val name: String,
    val visibility: Visibility,
    val modality: Modality?,
    val isOverride: Boolean,
    val modifiers: Modifiers,
    val annotations: List<AnnotationHeader>,
    val typeParameters: List<TypeParameterHeader>,
    val contextParameters: List<ParameterHeader>,
    val receiver: TypeIdentity?,
    val parameters: List<ParameterHeader>,
    /** Null where the declaration has no type before inference. */
    val type: TypeIdentity?,
)

/** `krusty_plugin_api::fir::Modifiers`. */
internal class Modifiers(private val bits: Int) {
    fun applyTo(status: FirDeclarationStatusImpl) {
        status.isCompanion = set(0)
        status.isInner = set(1)
        status.isData = set(2)
        status.isValue = set(3)
        status.isFun = set(4)
        status.isOperator = set(5)
        status.isInfix = set(6)
        status.isInline = set(7)
        status.isSuspend = set(8)
        status.isConst = set(9)
        status.isLateInit = set(10)
    }

    val companion: Boolean get() = set(0)

    val inner: Boolean get() = set(1)

    private fun set(bit: Int): Boolean = bits and (1 shl bit) != 0
}

private fun DataInputStream.readModifiers() = Modifiers(readUnsignedShort())

internal class TypeParameterHeader(
    val name: String,
    val variance: Variance,
    val reified: Boolean,
    val bounds: List<TypeIdentity>,
)

internal class ParameterHeader(
    val name: String,
    val type: TypeIdentity,
    val vararg: Boolean,
    val hasDefault: Boolean,
    val annotations: List<AnnotationHeader>,
)

internal class TopLevelHeader(val packageName: FqName, val callable: MemberHeader)

internal class ModuleHeaders(val classes: List<ClassHeader>, val callables: List<TopLevelHeader>)

private fun DataInputStream.readVisibility(): Visibility = when (val tag = readByte().toInt()) {
    0 -> Visibilities.Public
    1 -> Visibilities.Internal
    2 -> Visibilities.Protected
    3 -> Visibilities.Private
    4 -> Visibilities.Local
    else -> throw Refused("unknown visibility $tag")
}

internal fun DataInputStream.readClassId(): ClassId {
    val packageName = readString()
    val classes = readList { readString() }
    return ClassId(FqName(packageName), FqName(classes.joinToString(".")), false)
}

private fun DataInputStream.readModality(): Modality? = when (val tag = readByte().toInt()) {
    0 -> null
    1 -> Modality.FINAL
    2 -> Modality.OPEN
    3 -> Modality.ABSTRACT
    4 -> Modality.SEALED
    else -> throw Refused("unknown modality $tag")
}

internal fun DataOutputStream.writeModality(modality: Modality?) {
    writeByte(
        when (modality) {
            null -> 0
            Modality.FINAL -> 1
            Modality.OPEN -> 2
            Modality.ABSTRACT -> 3
            Modality.SEALED -> 4
        },
    )
}

internal fun DataInputStream.readModuleHeaders() = ModuleHeaders(
    classes = readClassHeaders(),
    callables = readList { TopLevelHeader(FqName(readString()), readMemberHeader()) },
)

private fun DataInputStream.readClassHeaders(): List<ClassHeader> = readList {
    ClassHeader(
        id = readClassId(),
        localName = if (readBoolean()) readList { readString() } else null,
        kind = when (val tag = readByte().toInt()) {
            0 -> ClassKind.CLASS
            1 -> ClassKind.INTERFACE
            2 -> ClassKind.OBJECT
            3 -> ClassKind.ENUM_CLASS
            4 -> ClassKind.ANNOTATION_CLASS
            5 -> null
            else -> throw Refused("unknown class kind $tag")
        },
        visibility = readVisibility(),
        modality = readModality(),
        modifiers = readModifiers(),
        annotations = readList { readAnnotation() },
        typeParameters = readList { readTypeParameter() },
        capturedTypeParameters = readList { readCapturedTypeParameter() },
        supertypes = readList { readType() },
        members = readList { readMemberHeader() },
    )
}

private fun DataInputStream.readMemberHeader() = MemberHeader(
    kind = when (val tag = readByte().toInt()) {
        0 -> MemberKind.FUNCTION
        1 -> MemberKind.VAL
        2 -> MemberKind.VAR
        3 -> MemberKind.PRIMARY_CONSTRUCTOR
        4 -> MemberKind.SECONDARY_CONSTRUCTOR
        else -> throw Refused("unknown member kind $tag")
    },
    name = readString(),
    visibility = readVisibility(),
    modality = readModality(),
    isOverride = readBoolean(),
    modifiers = readModifiers(),
    annotations = readList { readAnnotation() },
    typeParameters = readList { readTypeParameter() },
    contextParameters = readList { readParameter() },
    receiver = if (readBoolean()) readType() else null,
    parameters = readList { readParameter() },
    type = if (readBoolean()) readType() else null,
)

private fun DataInputStream.readCapturedTypeParameter(): CapturedTypeParameter =
    when (val tag = readByte().toInt()) {
        0 -> CapturedTypeParameter.OfClass(readClassId(), readInt())
        1 -> CapturedTypeParameter.OfCallable(readTypeParameter())
        else -> throw Refused("unknown captured type parameter $tag")
    }

private fun DataInputStream.readTypeParameter() = TypeParameterHeader(
    name = readString(),
    variance = when (val tag = readByte().toInt()) {
        0 -> Variance.INVARIANT
        1 -> Variance.IN_VARIANCE
        2 -> Variance.OUT_VARIANCE
        else -> throw Refused("unknown variance $tag")
    },
    reified = readBoolean(),
    bounds = readList { readType() },
)

private fun DataInputStream.readParameter() = ParameterHeader(
    name = readString(),
    type = readType(),
    vararg = readBoolean(),
    hasDefault = readBoolean(),
    annotations = readList { readAnnotation() },
)

/** A krusty session: a FirSession whose services answer from the headers krusty sent. */
private class KrustyFirSession : FirSession(Kind.Source)

private class KrustySymbolProvider(
    session: FirSession,
    private val classes: Map<ClassId, FirRegularClassSymbol>,
) : FirSymbolProvider(session) {
    override val symbolNamesProvider: FirSymbolNamesProvider = FirNullSymbolNamesProvider

    override fun getClassLikeSymbolByClassId(classId: ClassId): FirClassLikeSymbol<*>? = classes[classId]
    override fun getTopLevelCallableSymbolsTo(
        destination: MutableList<FirCallableSymbol<*>>,
        packageFqName: FqName,
        name: Name,
    ) {}

    override fun getTopLevelFunctionSymbolsTo(
        destination: MutableList<FirNamedFunctionSymbol>,
        packageFqName: FqName,
        name: Name,
    ) {}

    override fun getTopLevelPropertySymbolsTo(
        destination: MutableList<FirPropertySymbol>,
        packageFqName: FqName,
        name: Name,
    ) {}

    override fun hasPackage(fqName: FqName): Boolean = classes.keys.any { it.packageFqName == fqName }
}

/** Containment queries answered from the headers krusty sent. */
private class KrustyProvider(
    override val symbolProvider: FirSymbolProvider,
    private val classes: Map<ClassId, FirRegularClass>,
) : FirProvider() {
    override fun getFirClassifierByFqName(classId: ClassId) = classes[classId]
    override fun getFirClassifierContainerFile(fqName: ClassId): FirFile =
        throw Refused("the plugin asked for the file of $fqName; the host models no files")

    override fun getFirClassifierContainerFileIfAny(fqName: ClassId): FirFile? = null
    override fun getFirCallableContainerFile(symbol: FirCallableSymbol<*>): FirFile? = null
    override fun getFirScriptContainerFile(symbol: FirScriptSymbol): FirFile? = null
    override fun getFirScriptByFilePath(path: String): FirScriptSymbol? = null
    override fun getFirReplSnippetContainerFile(symbol: FirReplSnippetSymbol): FirFile? = null
    override fun getFirFilesByPackage(fqName: FqName): List<FirFile> = emptyList()
    override fun getClassNamesInPackage(fqName: FqName): Set<Name> =
        classes.keys.filter { it.packageFqName == fqName }.map { it.shortClassName }.toSet()
}

/**
 * The declarative predicates plugins register, evaluated over the resolved annotation identities
 * krusty sent: a declaration's own annotations, and a meta-annotation on one of those annotation
 * classes.
 * A predicate kind this does not evaluate refuses the request by name.
 */
private class KrustyPredicateProvider(
    private val headers: Map<ClassId, ClassHeader>,
    private val sent: Map<FirBasedSymbol<*>, ClassHeader>,
) : FirPredicateBasedProvider() {
    override fun getSymbolsByPredicate(predicate: LookupPredicate): List<FirBasedSymbol<*>> =
        throw Refused("the plugin looked symbols up by a predicate; the host does not answer that yet")

    override fun getOwnersOfDeclaration(declaration: FirDeclaration): List<FirBasedSymbol<*>>? = null
    override fun fileHasPluginAnnotations(file: FirFile): Boolean = false

    override fun matches(predicate: AbstractPredicate<*>, declaration: FirDeclaration): Boolean {
        val own = when (declaration) {
            is FirRegularClass -> sent[declaration.symbol]?.annotations?.map { it.classId } ?: return false
            is FirNamedFunction, is FirProperty, is FirConstructor -> declaration.annotations.map {
                it.annotationTypeRef.coneType.classId ?: throw Refused("an annotation with no class")
            }
            else -> throw Refused("the plugin matched a predicate against ${declaration::class.simpleName}, which krusty does not send")
        }
        return evaluate(predicate, own)
    }

    /** Annotation classes are kept as the resolved [ClassId]s sent; only a predicate's names are fq names. */
    private fun evaluate(predicate: AbstractPredicate<*>, annotations: List<ClassId>): Boolean = when (predicate) {
        is AbstractPredicate.Or<*> -> evaluate(predicate.a, annotations) || evaluate(predicate.b, annotations)
        is AbstractPredicate.And<*> -> evaluate(predicate.a, annotations) && evaluate(predicate.b, annotations)
        is AbstractPredicate.AnnotatedWith<*> -> annotations.any { it.asSingleFqName() in predicate.annotations }
        is AbstractPredicate.MetaAnnotatedWith<*> -> annotations.any { annotation ->
            (predicate.includeItself && annotation.asSingleFqName() in predicate.metaAnnotations) ||
                headers[annotation]?.annotations?.any { it.classId.asSingleFqName() in predicate.metaAnnotations } == true
        }
        else -> throw Refused("the host does not evaluate the ${predicate::class.simpleName} predicate yet")
    }
}

/** A declaration's span as one leaf node: FIR requires a source element, and only offsets are real. */
private class SpanNode(private val start: Int, private val end: Int) : LighterASTNode {
    override fun getTokenType(): IElementType = KtNodeTypes.CLASS
    override fun getStartOffset(): Int = start
    override fun getEndOffset(): Int = end
}

private class SpanTree(private val root: LighterASTNode) : FlyweightCapableTreeStructure<LighterASTNode> {
    override fun getRoot(): LighterASTNode = root
    override fun getParent(node: LighterASTNode): LighterASTNode? = null
    override fun getChildren(parent: LighterASTNode, into: Ref<Array<LighterASTNode>>): Int = 0
    override fun disposeChildren(nodes: Array<LighterASTNode>?, count: Int) {}
    override fun toString(node: LighterASTNode): CharSequence = ""
    override fun getStartOffset(node: LighterASTNode): Int = node.startOffset
    override fun getEndOffset(node: LighterASTNode): Int = node.endOffset
}

internal fun krustySource(start: Int, end: Int): KtLightSourceElement {
    val node = SpanNode(start, end)
    return KtLightSourceElement(node, start, end, SpanTree(node), KtRealSourceElementKind)
}

private fun coneType(id: ClassId) = id.constructClassLikeType(ConeTypeProjection.EMPTY_ARRAY, false)

internal val EXTENSION_FUNCTION_TYPE = ClassId(FqName("kotlin"), Name.identifier("ExtensionFunctionType"))

/**
 * Builds the types of one request's headers. A type parameter is found by the declaration that owns
 * it: a class by its header's id, the callable being built by the symbols passed to [of].
 */
internal class Types(
    private val classType: (ClassId, Array<ConeTypeProjection>, Boolean, ConeAttributes) -> ConeKotlinType,
    private val classParameters: Map<ClassId, List<FirTypeParameterSymbol>>,
) {
    fun of(type: TypeIdentity, callable: List<FirTypeParameterSymbol> = emptyList()): ConeKotlinType {
        val attributes = when {
            type.annotations.isEmpty() -> ConeAttributes.Empty
            type.annotations.map { it.classId } == listOf(EXTENSION_FUNCTION_TYPE) -> ConeAttributes.WithExtensionFunctionType
            else -> throw Refused("the plugin host cannot build annotated types yet: ${type.annotations.joinToString()}")
        }
        return when (type) {
            is ClassType -> classType(
                type.classifier.classId,
                type.arguments.map { argument(it, callable) }.toTypedArray(),
                type.nullable,
                attributes,
            )
            is TypeParameterType -> {
                val declared = type.owner?.let { classParameters[it.classId] } ?: callable.takeIf { type.owner == null }
                val symbol = declared?.getOrNull(type.index)
                    ?: throw Refused("a type names a type parameter that was not sent")
                val parameter = symbol.toLookupTag().constructType(ConeTypeProjection.EMPTY_ARRAY, type.nullable, attributes)
                if (type.definitelyNonNull) ConeDefinitelyNotNullType(parameter) else parameter
            }
        }
    }

    private fun argument(argument: ArgumentIdentity, callable: List<FirTypeParameterSymbol>): ConeTypeProjection = when (argument) {
        Star -> ConeStarProjection
        is Projection -> of(argument.type, callable).let {
            when (argument.variance) {
                Variance.INVARIANT -> it
                Variance.IN_VARIANCE -> ConeKotlinTypeProjectionIn(it)
                Variance.OUT_VARIANCE -> ConeKotlinTypeProjectionOut(it)
            }
        }
    }

    fun ref(type: TypeIdentity, callable: List<FirTypeParameterSymbol> = emptyList()) =
        buildResolvedTypeRef { coneType = of(type, callable) }
}

/** Builds [headers] as the type parameters of [owner], whose symbols [symbols] already are. */
private fun typeParameters(
    headers: List<TypeParameterHeader>,
    symbols: List<FirTypeParameterSymbol>,
    owner: FirBasedSymbol<*>,
    module: FirModuleData,
    types: Types,
    callable: List<FirTypeParameterSymbol>,
): List<FirTypeParameter> = headers.zip(symbols).map { (header, parameter) ->
    buildTypeParameter {
        moduleData = module
        origin = FirDeclarationOrigin.Source
        resolvePhase = FirResolvePhase.BODY_RESOLVE
        source = krustySource(0, 0)
        name = Name.identifier(header.name)
        symbol = parameter
        containingDeclarationSymbol = owner
        variance = header.variance
        isReified = header.reified
        for (bound in header.bounds) bounds += types.ref(bound, callable)
        if (header.bounds.isEmpty()) {
            bounds += buildResolvedTypeRef { coneType = types.of(NULLABLE_ANY, callable) }
        }
    }
}

private val NULLABLE_ANY = ClassType(ClassName("kotlin", listOf("Any")), emptyList(), true, emptyList())

/** The classes of one request: the symbol each header stands for, and the declaration built on it. */
internal class Classes(headers: List<ClassHeader>, private val module: FirModuleData) {
    val symbols: Map<ClassId, FirClassSymbol<*>> = headers.associate { header ->
        header.id to when {
            header.kind == null -> FirAnonymousObjectSymbol(header.id.packageFqName)
            header.localName == null -> FirRegularClassSymbol(header.id)
            else -> FirRegularClassSymbol(
                ClassId(CallableId.PACKAGE_FQ_NAME_FOR_LOCAL, FqName(header.localName.joinToString(".")), true),
            )
        }
    }

    private val typeParameterSymbols: Map<ClassId, List<FirTypeParameterSymbol>> =
        headers.associate { header ->
            header.id to (header.typeParameters + header.capturedFromCallables()).map { FirTypeParameterSymbol() }
        }

    /** A type names a class krusty sent by its symbol, so a local one is found too. */
    val types = Types(
        { id, arguments, nullable, attributes ->
            symbols[id]?.toLookupTag()?.constructClassType(arguments, nullable, attributes)
                ?: id.constructClassLikeType(arguments, nullable, attributes)
        },
        typeParameterSymbols,
    )

    private val byId = headers.associateBy { it.id }
    private val nested = headers.filter { it.localName == null }.groupBy { it.id.outerClassId }
    private val built = LinkedHashMap<ClassId, FirClass>()
    val declarations: Map<ClassId, FirClass> = headers.associate { it.id to declaration(it) }

    private val sentIds: Map<ClassId, ClassId> = symbols.entries.associate { (id, symbol) -> symbol.classId to id }

    /** The id krusty sent the class with the id [classId] under, when it sent it. */
    fun headerId(classId: ClassId): ClassId? = sentIds[classId]

    /** A sent class's type parameters as its header indexes them. */
    fun parameterSymbols(owner: FirClassSymbol<*>): List<FirTypeParameterSymbol>? =
        headerId(owner.classId)?.takeIf { symbols[it] === owner }?.let { typeParameterSymbols.getValue(it) }

    /** Built once, after the classes nested in it, which it declares. */
    private fun declaration(header: ClassHeader): FirClass =
        built[header.id] ?: build(header).also { built[header.id] = it }

    private fun nestedIn(header: ClassHeader): List<FirDeclaration> =
        if (header.localName != null) emptyList()
        else nested[header.id].orEmpty().map { declaration(byId.getValue(it.id)) }

    /** The class's type parameters as kotlinc lists them: its own, then those it captures. */
    private fun parametersOf(header: ClassHeader): List<FirTypeParameterSymbol> {
        val declared = typeParameterSymbols.getValue(header.id)
        val ofCallables = declared.drop(header.typeParameters.size).iterator()
        return declared.take(header.typeParameters.size) + header.capturedTypeParameters.map { capture ->
            when (capture) {
                is CapturedTypeParameter.OfCallable -> ofCallables.next()
                is CapturedTypeParameter.OfClass -> typeParameterSymbols[capture.owner]?.getOrNull(capture.index)
                    ?: throw Refused("a class captures a type parameter that was not sent")
            }
        }
    }

    /** The type of the class [header] applied to its parameters: a member's receiver. */
    private fun type(header: ClassHeader): ConeClassLikeType =
        symbols.getValue(header.id).toLookupTag().constructClassType(
            parametersOf(header)
                .map { it.toLookupTag().constructType(ConeTypeProjection.EMPTY_ARRAY, false) as ConeTypeProjection }
                .toTypedArray(),
            false,
        )

    private fun members(header: ClassHeader): List<FirCallableDeclaration> {
        val owner = symbols.getValue(header.id)
        return header.members.map {
            firCallable(header.id.packageFqName, Owner(owner.classId, type(header), header.modifiers.inner), it, module, types)
        }
    }

    private fun statusOf(header: ClassHeader) =
        FirDeclarationStatusImpl(header.visibility, header.modality).also { header.modifiers.applyTo(it) }

    private fun build(header: ClassHeader): FirClass {
        val supertypes = header.supertypes.map { types.ref(it) }
        val symbol = symbols.getValue(header.id)
        val all = typeParameterSymbols.getValue(header.id)
        // Building a declaration binds its symbol.
        typeParameters(
            header.capturedFromCallables(),
            all.drop(header.typeParameters.size),
            symbol,
            module,
            types,
            emptyList(),
        )
        val captured = parametersOf(header).drop(header.typeParameters.size).map { parameter ->
            buildOuterClassTypeParameterRef { this.symbol = parameter }
        }
        if (symbol is FirAnonymousObjectSymbol) {
            return buildAnonymousObject {
                moduleData = module
                origin = FirDeclarationOrigin.Source
                source = krustySource(0, 0)
                resolvePhase = FirResolvePhase.BODY_RESOLVE
                status = statusOf(header)
                classKind = ClassKind.CLASS
                this.symbol = symbol
                scopeProvider = FirKotlinScopeProvider()
                superTypeRefs += supertypes
                declarations += members(header)
                typeParameters += captured
            }
        }
        return buildRegularClass {
            moduleData = module
            origin = FirDeclarationOrigin.Source
            source = krustySource(0, 0)
            resolvePhase = FirResolvePhase.BODY_RESOLVE
            status = statusOf(header)
            companionObjectSymbol = nested[header.id].orEmpty()
                .singleOrNull { it.modifiers.companion }
                ?.let { symbols.getValue(it.id) as FirRegularClassSymbol }
            classKind = header.kind ?: throw Refused("the class ${header.id} has no kind")
            name = symbol.classId.shortClassName
            this.symbol = symbol as FirRegularClassSymbol
            scopeProvider = FirKotlinScopeProvider()
            superTypeRefs += supertypes
            declarations += members(header)
            declarations += nestedIn(header)
            typeParameters += typeParameters(
                header.typeParameters,
                all.take(header.typeParameters.size),
                symbol,
                module,
                types,
                emptyList(),
            )
            typeParameters += captured
            annotations += header.annotations.map(::firAnnotation)
        }
    }
}

/** The class a member is declared in, as its callable id and receiver type name it. */
internal class Owner(
    val id: ClassId,
    val type: ConeClassLikeType,
    /** Whether the class is an `inner` one, which its constructors say too. */
    val inner: Boolean,
)

/**
 * A callable as its header declares it: a member of [owner], or else top-level in [packageName].
 * A function or property the source gives no type has an implicit one, as in kotlinc.
 */
internal fun firCallable(
    packageName: FqName,
    owner: Owner?,
    member: MemberHeader,
    module: FirModuleData,
    types: Types,
): FirCallableDeclaration {
    val declared = FirDeclarationStatusImpl(member.visibility, member.modality).apply {
        isOverride = member.isOverride
        member.modifiers.applyTo(this)
        val constructs = member.kind == MemberKind.PRIMARY_CONSTRUCTOR || member.kind == MemberKind.SECONDARY_CONSTRUCTOR
        if (constructs && owner?.inner == true) isInner = true
    }
    fun id(): CallableId {
        val name = Name.identifier(member.name)
        return if (owner == null) CallableId(packageName, name) else CallableId(owner.id, name)
    }
    fun constructed() = owner ?: throw Refused("a constructor outside a class")
    val symbols = member.typeParameters.map { FirTypeParameterSymbol() }
    val symbol: FirCallableSymbol<*> = when (member.kind) {
        MemberKind.FUNCTION -> FirNamedFunctionSymbol(id())
        MemberKind.VAL, MemberKind.VAR -> FirRegularPropertySymbol(id())
        MemberKind.PRIMARY_CONSTRUCTOR, MemberKind.SECONDARY_CONSTRUCTOR -> FirConstructorSymbol(constructed().id)
    }
    val typed = typeParameters(member.typeParameters, symbols, symbol, module, types, symbols)
    val returned: FirTypeRef = when {
        member.kind == MemberKind.PRIMARY_CONSTRUCTOR || member.kind == MemberKind.SECONDARY_CONSTRUCTOR ->
            buildResolvedTypeRef { coneType = constructed().type }
        else -> member.type?.let { types.ref(it, symbols) } ?: FirImplicitTypeRefImplWithoutSource
    }
    fun value(parameter: ParameterHeader, kind: FirValueParameterKind) = buildValueParameter {
        moduleData = module
        origin = FirDeclarationOrigin.Source
        source = krustySource(0, 0)
        resolvePhase = FirResolvePhase.BODY_RESOLVE
        returnTypeRef = types.ref(parameter.type, symbols)
        name = Name.identifier(parameter.name)
        this.symbol = FirValueParameterSymbol()
        containingDeclarationSymbol = symbol
        isVararg = parameter.vararg
        isCrossinline = false
        isNoinline = false
        valueParameterKind = kind
        if (parameter.hasDefault) defaultValue = buildExpressionStub()
    }.also { it.replaceAnnotations(parameter.annotations.map(::firAnnotation)) }
    val contexts = member.contextParameters.map { value(it, FirValueParameterKind.ContextParameter) }
    val values = member.parameters.map { value(it, FirValueParameterKind.Regular) }
    val receiver = member.receiver?.let {
        buildReceiverParameter {
            typeRef = types.ref(it, symbols)
            moduleData = module
            origin = FirDeclarationOrigin.Source
            source = krustySource(0, 0)
            this.symbol = FirReceiverParameterSymbol()
            containingDeclarationSymbol = symbol
        }
    }
    val declaration = when (member.kind) {
        MemberKind.FUNCTION -> buildNamedFunction {
            moduleData = module
            origin = FirDeclarationOrigin.Source
            source = krustySource(0, 0)
            resolvePhase = FirResolvePhase.BODY_RESOLVE
            status = declared
            name = Name.identifier(member.name)
            isLocal = false
            dispatchReceiverType = owner?.type
            this.symbol = symbol as FirNamedFunctionSymbol
            returnTypeRef = returned
            receiverParameter = receiver
            typeParameters += typed
            contextParameters += contexts
            valueParameters += values
        }
        MemberKind.VAL, MemberKind.VAR -> buildProperty {
            moduleData = module
            origin = FirDeclarationOrigin.Source
            source = krustySource(0, 0)
            resolvePhase = FirResolvePhase.BODY_RESOLVE
            status = declared
            name = Name.identifier(member.name)
            isVar = member.kind == MemberKind.VAR
            isLocal = false
            dispatchReceiverType = owner?.type
            this.symbol = symbol as FirRegularPropertySymbol
            returnTypeRef = returned
            receiverParameter = receiver
            typeParameters += typed
            contextParameters += contexts
        }
        MemberKind.PRIMARY_CONSTRUCTOR -> buildPrimaryConstructor {
            moduleData = module
            origin = FirDeclarationOrigin.Source
            source = krustySource(0, 0)
            resolvePhase = FirResolvePhase.BODY_RESOLVE
            status = declared
            isLocal = false
            this.symbol = symbol as FirConstructorSymbol
            returnTypeRef = returned
            contextParameters += contexts
            valueParameters += values
        }
        MemberKind.SECONDARY_CONSTRUCTOR -> buildConstructor {
            moduleData = module
            origin = FirDeclarationOrigin.Source
            source = krustySource(0, 0)
            resolvePhase = FirResolvePhase.BODY_RESOLVE
            status = declared
            isLocal = false
            this.symbol = symbol as FirConstructorSymbol
            returnTypeRef = returned
            contextParameters += contexts
            valueParameters += values
        }
    }
    declaration.replaceAnnotations(member.annotations.map(::firAnnotation))
    return declaration
}

/**
 * Asks the loaded plugins' FIR status transformers what kotlinc's status phase asks of each
 * declaration in [headers], and writes what each ends with, in the order sent: each class's
 * modality and then each of its members' modality and `override`, then each top-level callable's.
 * A declaration no transformer wants keeps what it was sent with. krusty applies no other change,
 * so one is refused. The session is built per request from [headers] alone.
 */
internal fun firStatuses(module: ModuleHeaders, registrars: List<FirExtensionRegistrar>): ByteArray {
    val headers = module.classes
    val byId = headers.associateBy { it.id }
    val session = KrustyFirSession()
    val moduleData = FirSourceModuleData(Name.special("<krusty>"), emptyList(), emptyList(), emptyList(), JvmPlatforms.defaultJvmPlatform, false)
    moduleData.bindSession(session)
    session.register(FirCachesFactory::class, FirThreadUnsafeCachesFactory)
    session.register(FirLazyDeclarationResolver::class, FirDummyCompilerLazyDeclarationResolver)
    val built = Classes(headers, moduleData)
    // Only a class with a name is found by it.
    val classes = headers.filter { it.localName == null }
        .mapNotNull { header -> (built.declarations.getValue(header.id) as? FirRegularClass)?.let { header.id to it } }
        .toMap()
    session.register(FirSymbolProvider::class, KrustySymbolProvider(session, classes.mapValues { it.value.symbol }))
    session.register(FirProvider::class, KrustyProvider(session.symbolProvider, classes))
    session.register(FirPredicateBasedProvider::class, KrustyPredicateProvider(byId, headers.associateBy { built.symbols.getValue(it.id) }))
    val extensions = registrars.flatMap { it.configure().extensions.entries }
        .groupBy({ it.key }, { it.value }).mapValues { (_, factories) -> factories.flatten().map { it.create(session) } }
    for (extension in extensions.values.flatten()) {
        if (extension is FirExtensionSessionComponent) session.register(extension.componentClass, extension)
    }
    val transformers = extensions[FirStatusTransformerExtension::class].orEmpty().map { it as FirStatusTransformerExtension }
    val statuses = StatusPhase(transformers)
    val out = java.io.ByteArrayOutputStream()
    DataOutputStream(out).apply {
        writeInt(headers.size)
        for (header in headers) {
            val declaration = built.declarations.getValue(header.id)
            // kotlinc passes the enclosing class's symbol, and null for a top-level class.
            val outer = header.id.outerClassId?.let {
                built.symbols[it] ?: throw Refused("the class ${header.id} is nested in $it, which krusty did not send")
            }
            writeModality(
                if (declaration is FirRegularClass) {
                    statuses.of(declaration, outer, header.id.asFqNameString()).modality
                } else {
                    header.modality
                },
            )
            val members = declaration.declarations.filterIsInstance<FirCallableDeclaration>()
            writeInt(members.size)
            for ((member, sent) in members.zip(header.members)) {
                writeMember(statuses.of(member, declaration.symbol, "${header.id.asFqNameString()}.${sent.name}"))
            }
        }
        writeInt(module.callables.size)
        for (header in module.callables) {
            val callable = firCallable(header.packageName, null, header.callable, moduleData, built.types)
            val name = Name.identifier(header.callable.name)
            writeMember(statuses.of(callable, null, CallableId(header.packageName, name).asSingleFqName().asString()))
        }
    }
    return out.toByteArray()
}

private fun DataOutputStream.writeMember(status: FirDeclarationStatus) {
    writeModality(status.modality)
    writeBoolean(status.isOverride)
}

/** What krusty cannot apply when a transformer changes it, read before a transformer can. */
private fun unappliedFacts(status: FirDeclarationStatus): List<Pair<String, Any>> = listOf(
    "visibility" to status.visibility,
    "expect" to status.isExpect,
    "actual" to status.isActual,
    "operator" to status.isOperator,
    "infix" to status.isInfix,
    "inline" to status.isInline,
    "value" to status.isValue,
    "tailrec" to status.isTailRec,
    "external" to status.isExternal,
    "const" to status.isConst,
    "lateinit" to status.isLateInit,
    "inner" to status.isInner,
    "companion" to status.isCompanion,
    "data" to status.isData,
    "suspend" to status.isSuspend,
    "static" to status.isStatic,
    "fun" to status.isFun,
)

private class StatusPhase(private val transformers: List<FirStatusTransformerExtension>) {
    /** The status [declaration], which messages call [name], ends the status phase with. */
    fun of(declaration: FirMemberDeclaration, owner: FirClassLikeSymbol<*>?, name: String): FirDeclarationStatus {
        // Read first: a transformer may change the declaration's status object in place.
        val declared = unappliedFacts(declaration.status)
        val status = transformers.filter { it.needTransformStatus(declaration) }
            .fold(declaration.status) { status, transformer ->
                when (declaration) {
                    is FirRegularClass -> transformer.transformStatus(status, declaration, owner, false)
                    is FirNamedFunction -> transformer.transformStatus(status, declaration, owner, false)
                    is FirProperty -> transformer.transformStatus(status, declaration, owner, false)
                    is FirConstructor -> transformer.transformStatus(status, declaration, owner, false)
                    else -> throw Refused("krusty sends no ${declaration::class.simpleName}")
                }
            }
        val changed = declared.zip(unappliedFacts(status)).firstOrNull { (before, after) -> before != after }
        if (changed != null) {
            throw Refused("the plugin changed `${changed.first.first}` of $name, which krusty does not apply yet")
        }
        return status
    }
}
