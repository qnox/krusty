@file:OptIn(
    org.jetbrains.kotlin.fir.symbols.SymbolInternals::class,
    org.jetbrains.kotlin.fir.declarations.DirectDeclarationsAccess::class,
    org.jetbrains.kotlin.fir.extensions.FirExtensionApiInternals::class,
)

package krusty.pluginhost

import org.jetbrains.kotlin.GeneratedDeclarationKey
import org.jetbrains.kotlin.descriptors.ClassKind
import org.jetbrains.kotlin.descriptors.Visibilities
import org.jetbrains.kotlin.descriptors.Visibility
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.builder.buildPackageDirective
import org.jetbrains.kotlin.fir.declarations.FirCallableDeclaration
import org.jetbrains.kotlin.fir.declarations.FirClass
import org.jetbrains.kotlin.fir.declarations.FirConstructor
import org.jetbrains.kotlin.fir.declarations.FirDeclaration
import org.jetbrains.kotlin.fir.declarations.FirDeclarationOrigin
import org.jetbrains.kotlin.fir.declarations.FirDeclarationStatus
import org.jetbrains.kotlin.fir.declarations.FirNamedFunction
import org.jetbrains.kotlin.fir.declarations.FirProperty
import org.jetbrains.kotlin.fir.declarations.FirRegularClass
import org.jetbrains.kotlin.fir.declarations.FirValueParameter
import org.jetbrains.kotlin.fir.declarations.FirOuterClassTypeParameterRef
import org.jetbrains.kotlin.fir.declarations.builder.buildFile
import org.jetbrains.kotlin.fir.extensions.declarationGenerators
import org.jetbrains.kotlin.fir.extensions.extensionService
import org.jetbrains.kotlin.fir.extensions.predicateBasedProvider
import org.jetbrains.kotlin.fir.moduleData
import org.jetbrains.kotlin.fir.scopes.processClassifiersByName
import org.jetbrains.kotlin.fir.resolve.fullyExpandedType
import org.jetbrains.kotlin.fir.resolve.toSymbol
import org.jetbrains.kotlin.fir.resolve.providers.firProvider
import org.jetbrains.kotlin.fir.resolve.providers.impl.FirProviderImpl
import org.jetbrains.kotlin.fir.resolve.providers.symbolProvider
import org.jetbrains.kotlin.fir.scopes.impl.declaredMemberScope
import org.jetbrains.kotlin.fir.scopes.impl.nestedClassifierScope
import org.jetbrains.kotlin.fir.symbols.impl.FirClassSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirFileSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirTypeParameterSymbol
import org.jetbrains.kotlin.fir.types.ConeClassLikeType
import org.jetbrains.kotlin.fir.types.ConeDefinitelyNotNullType
import org.jetbrains.kotlin.fir.types.ConeKotlinType
import org.jetbrains.kotlin.fir.types.ConeKotlinTypeProjectionIn
import org.jetbrains.kotlin.fir.types.ConeKotlinTypeProjectionOut
import org.jetbrains.kotlin.fir.types.ConeStarProjection
import org.jetbrains.kotlin.fir.types.ConeTypeParameterType
import org.jetbrains.kotlin.fir.types.ConeTypeProjection
import org.jetbrains.kotlin.fir.types.FirTypeRef
import org.jetbrains.kotlin.fir.types.FirResolvedTypeRef
import org.jetbrains.kotlin.fir.types.CompilerConeAttributes
import org.jetbrains.kotlin.fir.types.classId
import org.jetbrains.kotlin.fir.types.coneType
import org.jetbrains.kotlin.fir.types.isMarkedNullable
import org.jetbrains.kotlin.name.ClassId
import org.jetbrains.kotlin.name.FqName
import org.jetbrains.kotlin.types.Variance
import org.jetbrains.kotlin.kotlinx.collections.immutable.PersistentList
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream

/**
 * Runs the loaded plugins' FIR declaration generators the way kotlinc reaches them, over [session],
 * whose own sources are the declarations [module] describes, and writes every declaration they
 * generate. kotlinc's own providers and scopes drive the generators, so a generator sees the
 * classpath, the predicates and the other generators' declarations as it does in a compilation.
 */
internal fun generateDeclarations(module: ModuleHeaders, session: FirSession): ByteArray {
    val classes = Classes(module.classes, session.moduleData)
    addSources(module, classes, session)
    return Generation(module, classes, session).run()
}

/**
 * Records the sent declarations as the session's source files, one per package, and returns the
 * top-level callables among them in the order sent.
 */
internal fun addSources(
    module: ModuleHeaders,
    classes: Classes,
    session: FirSession,
): List<FirCallableDeclaration> {
    val data = session.moduleData
    val byPackage = LinkedHashMap<FqName, MutableList<FirDeclaration>>()
    for (header in module.classes) {
        // A local class is inside a body, and a nested one inside its outer class.
        if (header.localName != null || header.id.outerClassId != null) continue
        byPackage.getOrPut(header.id.packageFqName) { mutableListOf() } += classes.declarations.getValue(header.id)
    }
    val callables = module.callables.map { header ->
        firCallable(header.packageName, null, header.callable, data, classes.types)
            .also { byPackage.getOrPut(header.packageName) { mutableListOf() } += it }
    }
    val provider = session.firProvider as? FirProviderImpl
        ?: throw Refused("kotlinc's source session has no file provider")
    for ((packageName, declared) in byPackage) {
        val file = buildFile {
            moduleData = data
            origin = FirDeclarationOrigin.Source
            name = "krusty.kt"
            source = krustySource(0, 0)
            packageDirective = buildPackageDirective { packageFqName = packageName }
            symbol = FirFileSymbol()
            declarations += declared
        }
        provider.recordFile(file)
        for (declaration in declared) register(declaration, persistentList().adding(file), session)
    }
    // A local class is in no file, and kotlinc indexes none: a predicate reads its annotations.
    return callables
}

/**
 * kotlinc's empty persistent list. The embeddable compiler relocates its collections library, and
 * not the metadata a Kotlin caller would find the library's factory functions through.
 */
@Suppress("UNCHECKED_CAST")
private fun persistentList(): PersistentList<FirDeclaration> =
    Class.forName("org.jetbrains.kotlin.kotlinx.collections.immutable.ExtensionsKt")
        .getMethod("persistentListOf")
        .invoke(null) as PersistentList<FirDeclaration>

/** Indexes [declaration] and those it declares for the predicates, as kotlinc's first phase does. */
private fun register(declaration: FirDeclaration, owners: PersistentList<FirDeclaration>, session: FirSession) {
    session.predicateBasedProvider.registerAnnotatedDeclaration(declaration, owners)
    if (declaration is FirRegularClass) {
        val inside = owners.adding(declaration)
        for (member in declaration.declarations) register(member, inside, session)
    }
}

/** The declarations of one request's generators. */
private class Generation(
    private val module: ModuleHeaders,
    private val sent: Classes,
    private val session: FirSession,
) {
    private val classes = mutableListOf<ByteArray>()
    private val members = mutableListOf<ByteArray>()
    private val callables = mutableListOf<ByteArray>()
    private val seen = HashSet<FirClassSymbol<*>>()
    private val pending = ArrayDeque<FirClassSymbol<*>>()

    fun run(): ByteArray {
        for (header in module.classes) queue(sent.symbols.getValue(header.id))
        topLevel()
        while (pending.isNotEmpty()) visit(pending.removeFirst())
        val out = ByteArrayOutputStream()
        DataOutputStream(out).apply {
            for (section in listOf(classes, members, callables)) {
                writeInt(section.size)
                for (entry in section) write(entry)
            }
        }
        return out.toByteArray()
    }

    private fun queue(symbol: FirClassSymbol<*>) {
        if (seen.add(symbol)) pending.add(symbol)
    }

    private fun topLevel() {
        val generators = session.extensionService.declarationGenerators
        val classIds = generators.flatMap { it.topLevelClassIdsCache.getValue() }.distinct()
        for (id in classIds.sortedBy { it.asString() }) {
            val symbol = session.symbolProvider.getClassLikeSymbolByClassId(id) ?: continue
            if (symbol.origin !is FirDeclarationOrigin.Plugin) continue
            queue(symbol as? FirClassSymbol<*> ?: throw Refused("the plugin generated the type alias $id"))
        }
        val callableIds = generators.flatMap { it.topLevelCallableIdsCache.getValue() }.distinct()
        for (id in callableIds.sortedBy { it.toString() }) {
            for (symbol in session.symbolProvider.getTopLevelCallableSymbols(id.packageName, id.callableName)) {
                val declaration = symbol.fir
                if (declaration.origin !is FirDeclarationOrigin.Plugin) continue
                callables += bytes {
                    writeString(id.packageName.asString())
                    writeCallable(declaration)
                }
            }
        }
    }

    /**
     * Writes what a generator added to [symbol], a class generated or sent, and queues the classes
     * nested in it. A generated class is written here, with its members.
     */
    private fun visit(symbol: FirClassSymbol<*>) {
        val klass = symbol.fir
        val nested = session.nestedClassifierScope(klass)
        for (name in nested?.getClassifierNames().orEmpty().sortedBy { it.asString() }) {
            nested?.processClassifiersByName(name) { classifier ->
                if (classifier is FirClassSymbol<*> && classifier.origin is FirDeclarationOrigin.Plugin) queue(classifier)
            }
        }
        val generated = generatedMembers(klass)
        if (symbol.origin is FirDeclarationOrigin.Plugin) {
            classes += bytes { writeClass(klass, generated) }
        } else {
            val owner = sent.headerId(symbol.classId) ?: throw Refused("the class ${symbol.classId} was not sent")
            for (member in generated) {
                members += bytes {
                    writeClassId(owner)
                    writeCallable(member)
                }
            }
        }
    }

    private fun generatedMembers(klass: FirClass): List<FirCallableDeclaration> {
        val scope = session.declaredMemberScope(klass, memberRequiredPhase = null)
        val found = LinkedHashSet<FirCallableDeclaration>()
        scope.processDeclaredConstructors { found += it.fir }
        for (name in scope.getCallableNames().sortedBy { it.asString() }) {
            scope.processFunctionsByName(name) { found += it.fir }
            scope.processPropertiesByName(name) { found += it.fir as FirCallableDeclaration }
        }
        return found.filter { it.origin is FirDeclarationOrigin.Plugin }
    }

    private fun DataOutputStream.writeClass(klass: FirClass, generated: List<FirCallableDeclaration>) {
        if (klass !is FirRegularClass) throw Refused("the plugin generated an anonymous object")
        val id = klass.symbol.classId
        if (id.isLocal) throw Refused("the plugin generated the local class $id")
        writeClassId(id)
        writeByte(
            when (klass.classKind) {
                ClassKind.CLASS -> 0
                ClassKind.INTERFACE -> 1
                ClassKind.OBJECT -> 2
                ClassKind.ENUM_CLASS -> 3
                ClassKind.ANNOTATION_CLASS -> 4
                ClassKind.ENUM_ENTRY -> throw Refused("the plugin generated the enum entry $id")
            },
        )
        writeStatus(klass.status, id.asFqNameString())
        writeAnnotations(klass.annotations)
        val own = klass.typeParameters.filterNot { it is FirOuterClassTypeParameterRef }
        writeInt(own.size)
        for (parameter in own) writeTypeParameter(parameter.symbol, emptyList())
        val captured = klass.typeParameters.filterIsInstance<FirOuterClassTypeParameterRef>()
        writeInt(captured.size)
        for (parameter in captured) {
            val (owner, index) = classParameter(parameter.symbol)
            writeByte(0)
            writeClassId(owner)
            writeInt(index)
        }
        writeInt(klass.superTypeRefs.size)
        for (supertype in klass.superTypeRefs) writeType(resolved(supertype, id.asFqNameString()), emptyList())
        writeInt(generated.size)
        for (member in generated) writeCallable(member)
        writeString(generator(klass))
    }

    private fun DataOutputStream.writeCallable(declaration: FirCallableDeclaration) {
        val name = declaration.symbol.callableId.toString()
        val own = declaration.typeParameters.filterNot { it is FirOuterClassTypeParameterRef }.map { it.symbol }
        // A constructor lists its class's type parameters; it declares none.
        val declared = if (declaration is FirConstructor) emptyList() else own
        writeByte(
            when (declaration) {
                is FirNamedFunction -> 0
                is FirProperty -> if (declaration.isVar) 2 else 1
                is FirConstructor -> if (declaration.isPrimary) 3 else 4
                else -> throw Refused("the plugin generated ${declaration::class.simpleName} $name")
            },
        )
        writeString(
            when (declaration) {
                is FirConstructor -> "<init>"
                else -> declaration.symbol.callableId?.callableName?.asString()
                    ?: throw Refused("a generated declaration has no name")
            },
        )
        val status = declaration.status
        writeVisibility(status.visibility, name)
        writeModality(status.modality)
        writeBoolean(status.isOverride)
        writeModifiers(status, name)
        writeAnnotations(declaration.annotations)
        writeInt(declared.size)
        for (parameter in declared) writeTypeParameter(parameter, declared)
        writeInt(declaration.contextParameters.size)
        for (parameter in declaration.contextParameters) writeParameter(parameter, declared)
        val receiver = declaration.receiverParameter
        writeBoolean(receiver != null)
        if (receiver != null) writeType(resolved(receiver.typeRef, name), declared)
        val values = when (declaration) {
            is FirNamedFunction -> declaration.valueParameters
            is FirConstructor -> declaration.valueParameters
            else -> emptyList()
        }
        writeInt(values.size)
        for (parameter in values) writeParameter(parameter, declared)
        writeBoolean(true)
        writeType(resolved(declaration.returnTypeRef, name), declared)
        if (declaration is FirProperty) {
            val setter = declaration.setter?.status?.visibility
            if (setter != null && setter != Visibilities.Unknown && setter != status.visibility) {
                throw Refused("the plugin gave the setter of $name its own visibility, which krusty does not apply yet")
            }
        }
        writeString(generator(declaration))
    }

    private fun DataOutputStream.writeParameter(parameter: FirValueParameter, callable: List<FirTypeParameterSymbol>) {
        val name = parameter.name.asString()
        if (parameter.isCrossinline || parameter.isNoinline) {
            val modifier = if (parameter.isCrossinline) "crossinline" else "noinline"
            throw Refused("the plugin generated the `$modifier` parameter $name, which krusty does not take yet")
        }
        writeString(name)
        writeType(resolved(parameter.returnTypeRef, name), callable)
        writeBoolean(parameter.isVararg)
        writeBoolean(parameter.defaultValue != null)
        writeAnnotations(parameter.annotations)
    }

    private fun DataOutputStream.writeTypeParameter(
        symbol: FirTypeParameterSymbol,
        callable: List<FirTypeParameterSymbol>,
    ) {
        val parameter = symbol.fir
        writeString(parameter.name.asString())
        writeByte(
            when (parameter.variance) {
                Variance.INVARIANT -> 0
                Variance.IN_VARIANCE -> 1
                Variance.OUT_VARIANCE -> 2
            },
        )
        writeBoolean(parameter.isReified)
        writeInt(parameter.bounds.size)
        for (bound in parameter.bounds) writeType(resolved(bound, parameter.name.asString()), callable)
    }

    private fun DataOutputStream.writeType(type: ConeKotlinType, callable: List<FirTypeParameterSymbol>) {
        val expanded = type.fullyExpandedType(session)
        val definitelyNonNull = expanded is ConeDefinitelyNotNullType
        val spelled = if (expanded is ConeDefinitelyNotNullType) expanded.original else expanded
        when (spelled) {
            is ConeClassLikeType -> {
                val id = spelled.lookupTag.classId
                writeByte(0)
                writeClassId(sent.headerId(id) ?: id.also {
                    if (it.isLocal) throw Refused("a generated declaration names the local class $it")
                })
                writeInt(spelled.typeArguments.size)
                for (argument in spelled.typeArguments) writeArgument(argument, callable)
            }
            is ConeTypeParameterType -> {
                val symbol = spelled.lookupTag.toSymbol(session) as? FirTypeParameterSymbol
                    ?: throw Refused("a generated declaration names a type parameter kotlinc cannot find")
                writeByte(1)
                val index = callable.indexOf(symbol)
                if (index >= 0) {
                    writeByte(0)
                    writeInt(index)
                } else {
                    val (owner, position) = classParameter(symbol)
                    writeByte(1)
                    writeClassId(owner)
                    writeInt(position)
                }
                writeBoolean(definitelyNonNull)
            }
            else -> throw Refused("a generated declaration has the type $type, which krusty does not take yet")
        }
        writeBoolean(spelled.isMarkedNullable)
        val annotations = spelled.attributes.map { attribute ->
            if (attribute !== CompilerConeAttributes.ExtensionFunctionType) {
                throw Refused("a generated declaration has the type $type, whose attribute $attribute krusty does not take yet")
            }
            EXTENSION_FUNCTION_TYPE
        }
        writeInt(annotations.size)
        for (annotation in annotations) writeClassId(annotation)
    }

    private fun DataOutputStream.writeArgument(argument: ConeTypeProjection, callable: List<FirTypeParameterSymbol>) {
        when (argument) {
            ConeStarProjection -> writeByte(0)
            is ConeKotlinTypeProjectionIn -> {
                writeByte(2)
                writeType(argument.type, callable)
            }
            is ConeKotlinTypeProjectionOut -> {
                writeByte(3)
                writeType(argument.type, callable)
            }
            is ConeKotlinType -> {
                writeByte(1)
                writeType(argument, callable)
            }
            else -> throw Refused("a generated declaration has the type argument $argument")
        }
    }

    /** The class that declares [symbol], named as krusty knows it, and the parameter's place in it. */
    private fun classParameter(symbol: FirTypeParameterSymbol): Pair<ClassId, Int> {
        val owner = symbol.containingDeclarationSymbol as? FirClassSymbol<*>
            ?: throw Refused("a generated declaration names a type parameter of another declaration")
        val index = sent.parameterSymbols(owner)?.indexOf(symbol) ?: owner.typeParameterSymbols.indexOf(symbol)
        if (index < 0) throw Refused("a generated declaration names a type parameter ${owner.classId} does not have")
        return (sent.headerId(owner.classId) ?: owner.classId) to index
    }

    private fun resolved(ref: FirTypeRef, of: String): ConeKotlinType =
        (ref as? FirResolvedTypeRef)?.coneType ?: throw Refused("the plugin left a type of $of unresolved")

    private fun DataOutputStream.writeStatus(status: FirDeclarationStatus, name: String) {
        writeVisibility(status.visibility, name)
        writeModality(status.modality)
        writeModifiers(status, name)
    }

    private fun DataOutputStream.writeVisibility(visibility: Visibility, name: String) {
        writeByte(
            when (visibility) {
                Visibilities.Public -> 0
                Visibilities.Internal -> 1
                Visibilities.Protected -> 2
                Visibilities.Private -> 3
                Visibilities.Local -> 4
                else -> throw Refused("the plugin generated $name with the visibility ${visibility.name}")
            },
        )
    }

    /** `krusty_plugin_api::fir::Modifiers`, as bits. */
    private fun DataOutputStream.writeModifiers(status: FirDeclarationStatus, name: String) {
        val unapplied = listOf(
            "expect" to status.isExpect,
            "actual" to status.isActual,
            "tailrec" to status.isTailRec,
            "external" to status.isExternal,
            "static" to status.isStatic,
        ).firstOrNull { it.second }
        if (unapplied != null) {
            throw Refused("the plugin generated $name as `${unapplied.first}`, which krusty does not apply yet")
        }
        val bits = listOf(
            status.isCompanion,
            status.isInner,
            status.isData,
            status.isValue,
            status.isFun,
            status.isOperator,
            status.isInfix,
            status.isInline,
            status.isSuspend,
            status.isConst,
            status.isLateInit,
        )
        writeShort(bits.foldIndexed(0) { bit, all, set -> if (set) all or (1 shl bit) else all })
    }

    private fun generator(declaration: FirDeclaration): String {
        val origin = declaration.origin as? FirDeclarationOrigin.Plugin
            ?: throw Refused("a generated declaration has no plugin")
        return DeclarationKeys.token(origin.key)
    }

    private fun bytes(write: DataOutputStream.() -> Unit): ByteArray {
        val out = ByteArrayOutputStream()
        DataOutputStream(out).apply(write).flush()
        return out.toByteArray()
    }
}

internal fun DataOutputStream.writeClassId(id: ClassId) {
    writeString(id.packageFqName.asString())
    val names = id.relativeClassName.pathSegments()
    writeInt(names.size)
    for (name in names) writeString(name.asString())
}

/**
 * The declaration keys of the loaded plugins' generated declarations. krusty names a key by its
 * token, so an IR extension sees the key instance its FIR generator used. Equal keys share a token.
 */
internal object DeclarationKeys {
    private val keys = mutableListOf<GeneratedDeclarationKey>()

    fun token(key: GeneratedDeclarationKey): String {
        val index = keys.indexOf(key).takeIf { it >= 0 } ?: keys.size.also { keys.add(key) }
        return "${key.javaClass.name}#$index"
    }

    fun key(token: String): GeneratedDeclarationKey =
        keys.getOrNull(token.substringAfterLast('#').toInt()) ?: throw Refused("no declaration key $token")

    fun clear() = keys.clear()
}
