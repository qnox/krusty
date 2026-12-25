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
import org.jetbrains.kotlin.fir.FirModuleData
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.FirSourceModuleData
import org.jetbrains.kotlin.fir.caches.FirCachesFactory
import org.jetbrains.kotlin.fir.caches.FirThreadUnsafeCachesFactory
import org.jetbrains.kotlin.fir.declarations.FirCallableDeclaration
import org.jetbrains.kotlin.fir.declarations.FirDeclaration
import org.jetbrains.kotlin.fir.declarations.FirDeclarationStatus
import org.jetbrains.kotlin.fir.declarations.FirNamedFunction
import org.jetbrains.kotlin.fir.declarations.FirProperty
import org.jetbrains.kotlin.fir.declarations.FirDeclarationOrigin
import org.jetbrains.kotlin.fir.declarations.FirFile
import org.jetbrains.kotlin.fir.declarations.FirRegularClass
import org.jetbrains.kotlin.fir.declarations.FirResolvePhase
import org.jetbrains.kotlin.fir.declarations.builder.buildNamedFunction
import org.jetbrains.kotlin.fir.declarations.builder.buildProperty
import org.jetbrains.kotlin.fir.declarations.builder.buildRegularClass
import org.jetbrains.kotlin.fir.declarations.impl.FirDeclarationStatusImpl
import org.jetbrains.kotlin.fir.expressions.builder.buildAnnotation
import org.jetbrains.kotlin.fir.expressions.builder.buildAnnotationArgumentMapping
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
    val kind: ClassKind,
    val modality: Modality?,
    val annotations: List<ClassId>,
    val supertypes: List<ClassId>,
    val members: List<MemberHeader>,
)

internal enum class MemberKind { FUNCTION, PROPERTY }

internal class MemberHeader(
    val kind: MemberKind,
    val name: Name,
    val modality: Modality?,
    val isOverride: Boolean,
    val annotations: List<ClassId>,
)

private fun DataInputStream.readClassId(): ClassId {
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

private fun DataOutputStream.writeModality(modality: Modality?) {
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

internal fun DataInputStream.readClassHeaders(): List<ClassHeader> = readList {
    ClassHeader(
        id = readClassId(),
        kind = when (val tag = readByte().toInt()) {
            0 -> ClassKind.CLASS
            1 -> ClassKind.INTERFACE
            2 -> ClassKind.OBJECT
            3 -> ClassKind.ENUM_CLASS
            4 -> ClassKind.ANNOTATION_CLASS
            else -> throw Refused("unknown class kind $tag")
        },
        modality = readModality(),
        annotations = readList { readClassId() },
        supertypes = readList { readClassId() },
        members = readList { readMemberHeader() },
    )
}

private fun DataInputStream.readMemberHeader() = MemberHeader(
    kind = when (val tag = readByte().toInt()) {
        0 -> MemberKind.FUNCTION
        1 -> MemberKind.PROPERTY
        else -> throw Refused("unknown member kind $tag")
    },
    name = Name.identifier(readString()),
    modality = readModality(),
    isOverride = readBoolean(),
    annotations = readList { readClassId() },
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
private class KrustyPredicateProvider(private val headers: Map<ClassId, ClassHeader>) : FirPredicateBasedProvider() {
    override fun getSymbolsByPredicate(predicate: LookupPredicate): List<FirBasedSymbol<*>> =
        throw Refused("the plugin looked symbols up by a predicate; the host does not answer that yet")

    override fun getOwnersOfDeclaration(declaration: FirDeclaration): List<FirBasedSymbol<*>>? = null
    override fun fileHasPluginAnnotations(file: FirFile): Boolean = false

    override fun matches(predicate: AbstractPredicate<*>, declaration: FirDeclaration): Boolean {
        val own = when (declaration) {
            is FirRegularClass -> headers[declaration.symbol.classId]?.annotations ?: return false
            is FirNamedFunction, is FirProperty -> declaration.annotations.map {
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
                headers[annotation]?.annotations?.any { it.asSingleFqName() in predicate.metaAnnotations } == true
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

private fun krustySource(start: Int, end: Int): KtLightSourceElement {
    val node = SpanNode(start, end)
    return KtLightSourceElement(node, start, end, SpanTree(node), KtRealSourceElementKind)
}

private fun coneType(id: ClassId) = id.constructClassLikeType(ConeTypeProjection.EMPTY_ARRAY, false)

private fun firClass(header: ClassHeader, module: FirModuleData): FirRegularClass = buildRegularClass {
    moduleData = module
    origin = FirDeclarationOrigin.Source
    source = krustySource(0, 0)
    resolvePhase = FirResolvePhase.BODY_RESOLVE
    status = FirDeclarationStatusImpl(Visibilities.Public, header.modality)
    classKind = header.kind
    name = header.id.shortClassName
    symbol = FirRegularClassSymbol(header.id)
    scopeProvider = FirKotlinScopeProvider()
    for (supertype in header.supertypes) {
        superTypeRefs += buildResolvedTypeRef { coneType = coneType(supertype) }
    }
    for (member in header.members) {
        declarations += firMember(header.id, member, module)
    }
    annotations += header.annotations.map(::firAnnotation)
}

private fun firAnnotation(annotation: ClassId) = buildAnnotation {
    annotationTypeRef = buildResolvedTypeRef { coneType = coneType(annotation) }
    argumentMapping = buildAnnotationArgumentMapping()
}

/** A member of [owner] as its header declares it. Its types are not sent, so each reads as `Unit`. */
private fun firMember(owner: ClassId, member: MemberHeader, module: FirModuleData): FirCallableDeclaration {
    val id = CallableId(owner, member.name)
    val declared = FirDeclarationStatusImpl(Visibilities.Public, member.modality).apply { isOverride = member.isOverride }
    val unit = buildResolvedTypeRef { coneType = coneType(StandardClassIds.Unit) }
    val declaration = when (member.kind) {
        MemberKind.FUNCTION -> buildNamedFunction {
            moduleData = module
            origin = FirDeclarationOrigin.Source
            source = krustySource(0, 0)
            resolvePhase = FirResolvePhase.BODY_RESOLVE
            status = declared
            name = member.name
            isLocal = false
            dispatchReceiverType = coneType(owner)
            symbol = FirNamedFunctionSymbol(id)
            returnTypeRef = unit
        }
        MemberKind.PROPERTY -> buildProperty {
            moduleData = module
            origin = FirDeclarationOrigin.Source
            source = krustySource(0, 0)
            resolvePhase = FirResolvePhase.BODY_RESOLVE
            status = declared
            name = member.name
            isVar = false
            isLocal = false
            dispatchReceiverType = coneType(owner)
            symbol = FirRegularPropertySymbol(id)
            returnTypeRef = unit
        }
    }
    declaration.replaceAnnotations(member.annotations.map(::firAnnotation))
    return declaration
}

/**
 * Asks the loaded plugins' FIR status transformers what kotlinc's status phase asks of each class
 * and member in [headers], and writes what each ends with: the class's modality, then each of its
 * members' modality and `override`, in the order sent. A declaration no transformer wants keeps what
 * it was sent with. The session is built per request from [headers] alone.
 */
internal fun firStatuses(headers: List<ClassHeader>, registrars: List<FirExtensionRegistrar>): ByteArray {
    val byId = headers.associateBy { it.id }
    val session = KrustyFirSession()
    val module = FirSourceModuleData(Name.special("<krusty>"), emptyList(), emptyList(), emptyList(), JvmPlatforms.defaultJvmPlatform, false)
    module.bindSession(session)
    val classes = headers.associate { it.id to firClass(it, module) }
    session.register(FirCachesFactory::class, FirThreadUnsafeCachesFactory)
    session.register(FirLazyDeclarationResolver::class, FirDummyCompilerLazyDeclarationResolver)
    session.register(FirSymbolProvider::class, KrustySymbolProvider(session, classes.mapValues { it.value.symbol }))
    session.register(FirProvider::class, KrustyProvider(session.symbolProvider, classes))
    session.register(FirPredicateBasedProvider::class, KrustyPredicateProvider(byId))
    val extensions = registrars.flatMap { it.configure().extensions.entries }
        .groupBy({ it.key }, { it.value }).mapValues { (_, factories) -> factories.flatten().map { it.create(session) } }
    for (extension in extensions.values.flatten()) {
        if (extension is FirExtensionSessionComponent) session.register(extension.componentClass, extension)
    }
    val transformers = extensions[FirStatusTransformerExtension::class].orEmpty().map { it as FirStatusTransformerExtension }
    val out = java.io.ByteArrayOutputStream()
    DataOutputStream(out).apply {
        writeInt(headers.size)
        for (header in headers) {
            val declaration = classes.getValue(header.id)
            // kotlinc passes the enclosing class's symbol, and null for a top-level class.
            val outer = header.id.outerClassId?.let {
                classes[it]?.symbol ?: throw Refused("the class ${header.id} is nested in $it, which krusty did not send")
            }
            val status = transformers.filter { it.needTransformStatus(declaration) }
                .fold(declaration.status) { status, transformer ->
                    transformer.transformStatus(status, declaration, outer, false)
                }
            writeModality(status.modality)
            val members = declaration.declarations.filterIsInstance<FirCallableDeclaration>()
            writeInt(members.size)
            for (member in members) {
                val memberStatus = transformers.filter { it.needTransformStatus(member) }
                    .fold(member.status) { status, transformer ->
                        transformMember(transformer, status, member, declaration.symbol)
                    }
                writeModality(memberStatus.modality)
                writeBoolean(memberStatus.isOverride)
            }
        }
    }
    return out.toByteArray()
}

private fun transformMember(
    transformer: FirStatusTransformerExtension,
    status: FirDeclarationStatus,
    member: FirCallableDeclaration,
    owner: FirClassLikeSymbol<*>,
): FirDeclarationStatus = when (member) {
    is FirNamedFunction -> transformer.transformStatus(status, member, owner, false)
    is FirProperty -> transformer.transformStatus(status, member, owner, false)
    else -> throw Refused("krusty sends no ${member::class.simpleName} members")
}
