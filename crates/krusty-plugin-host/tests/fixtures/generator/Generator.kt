@file:OptIn(
    org.jetbrains.kotlin.compiler.plugin.ExperimentalCompilerApi::class,
    org.jetbrains.kotlin.fir.symbols.SymbolInternals::class,
    org.jetbrains.kotlin.fir.extensions.ExperimentalTopLevelDeclarationsGenerationApi::class,
)

// A declaration generator for the host's tests: it generates into classes annotated `demo.Marker`,
// and reads a classpath class for a generated supertype.
package fixture

import org.jetbrains.kotlin.backend.common.extensions.IrGenerationExtension
import org.jetbrains.kotlin.backend.common.extensions.IrPluginContext
import org.jetbrains.kotlin.ir.declarations.IrClass
import org.jetbrains.kotlin.ir.declarations.IrDeclarationOrigin
import org.jetbrains.kotlin.ir.declarations.IrModuleFragment
import org.jetbrains.kotlin.ir.declarations.IrSimpleFunction
import org.jetbrains.kotlin.ir.expressions.impl.IrConstImpl
import org.jetbrains.kotlin.ir.expressions.impl.IrReturnImpl
import org.jetbrains.kotlin.GeneratedDeclarationKey
import org.jetbrains.kotlin.compiler.plugin.CompilerPluginRegistrar
import org.jetbrains.kotlin.config.CompilerConfiguration
import org.jetbrains.kotlin.descriptors.ClassKind
import org.jetbrains.kotlin.descriptors.Modality
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.extensions.FirDeclarationGenerationExtension
import org.jetbrains.kotlin.fir.extensions.FirDeclarationPredicateRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrar
import org.jetbrains.kotlin.fir.extensions.FirExtensionRegistrarAdapter
import org.jetbrains.kotlin.fir.extensions.MemberGenerationContext
import org.jetbrains.kotlin.fir.extensions.NestedClassGenerationContext
import org.jetbrains.kotlin.fir.extensions.predicate.LookupPredicate
import org.jetbrains.kotlin.fir.extensions.predicateBasedProvider
import org.jetbrains.kotlin.fir.plugin.createCompanionObject
import org.jetbrains.kotlin.fir.plugin.createDefaultPrivateConstructor
import org.jetbrains.kotlin.fir.plugin.createMemberFunction
import org.jetbrains.kotlin.fir.plugin.createTopLevelClass
import org.jetbrains.kotlin.fir.plugin.createTopLevelFunction
import org.jetbrains.kotlin.fir.resolve.defaultType
import org.jetbrains.kotlin.fir.resolve.providers.symbolProvider
import org.jetbrains.kotlin.fir.symbols.impl.FirClassLikeSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirClassSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirConstructorSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirNamedFunctionSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirRegularClassSymbol
import org.jetbrains.kotlin.fir.types.constructClassLikeType
import org.jetbrains.kotlin.name.CallableId
import org.jetbrains.kotlin.name.ClassId
import org.jetbrains.kotlin.name.FqName
import org.jetbrains.kotlin.name.Name
import org.jetbrains.kotlin.name.SpecialNames

object Key : GeneratedDeclarationKey()

private val MARKED = LookupPredicate.create { annotated(FqName("demo.Marker")) }
private val INLINING = LookupPredicate.create { annotated(FqName("demo.Inlining")) }
private val REGISTRY = ClassId(FqName("demo"), Name.identifier("Registry"))
private val COUNT = CallableId(FqName("demo"), Name.identifier("markedCount"))
private val COMPARABLE = ClassId(FqName("kotlin"), Name.identifier("Comparable"))

class Generator(session: FirSession) : FirDeclarationGenerationExtension(session) {
    override fun FirDeclarationPredicateRegistrar.registerPredicates() {
        register(MARKED)
        register(INLINING)
    }

    private val marked by lazy {
        session.predicateBasedProvider.getSymbolsByPredicate(MARKED).filterIsInstance<FirRegularClassSymbol>().toSet()
    }

    /** A class that gets a function krusty cannot take. */
    private val inlining by lazy {
        session.predicateBasedProvider.getSymbolsByPredicate(INLINING).filterIsInstance<FirRegularClassSymbol>().toSet()
    }

    override fun getTopLevelClassIds(): Set<ClassId> = setOf(REGISTRY)

    override fun generateTopLevelClassLikeDeclaration(classId: ClassId): FirClassLikeSymbol<*>? {
        if (classId != REGISTRY) return null
        val comparable = session.symbolProvider.getClassLikeSymbolByClassId(COMPARABLE)
            ?: error("the classpath has no kotlin.Comparable")
        return createTopLevelClass(classId, Key, ClassKind.INTERFACE) {
            modality = Modality.ABSTRACT
            typeParameter(Name.identifier("T"))
            superType { parameters ->
                comparable.classId.constructClassLikeType(arrayOf(parameters.single().symbol.defaultType), false)
            }
        }.symbol
    }

    override fun getTopLevelCallableIds(): Set<CallableId> = setOf(COUNT)

    override fun getNestedClassifiersNames(
        classSymbol: FirClassSymbol<*>,
        context: NestedClassGenerationContext,
    ): Set<Name> = if (classSymbol in marked) setOf(SpecialNames.DEFAULT_NAME_FOR_COMPANION_OBJECT) else emptySet()

    override fun generateNestedClassLikeDeclaration(
        owner: FirClassSymbol<*>,
        name: Name,
        context: NestedClassGenerationContext,
    ): FirClassLikeSymbol<*> = createCompanionObject(owner, Key).symbol

    override fun getCallableNamesForClass(
        classSymbol: FirClassSymbol<*>,
        context: MemberGenerationContext,
    ): Set<Name> = when {
        classSymbol in marked -> setOf(Name.identifier("describe"))
        classSymbol in inlining -> setOf(Name.identifier("run"))
        classSymbol is FirRegularClassSymbol && classSymbol.rawStatus.isCompanion -> setOf(SpecialNames.INIT)
        else -> emptySet()
    }

    override fun generateConstructors(context: MemberGenerationContext): List<FirConstructorSymbol> =
        listOf(createDefaultPrivateConstructor(context.owner, Key).symbol)

    override fun generateFunctions(
        callableId: CallableId,
        context: MemberGenerationContext?,
    ): List<FirNamedFunctionSymbol> {
        val builtins = session.builtinTypes
        if (context == null) {
            if (callableId != COUNT) return emptyList()
            return listOf(createTopLevelFunction(Key, callableId, builtins.intType.coneType).symbol)
        }
        if (callableId.callableName.asString() == "run") {
            return listOf(
                createMemberFunction(context.owner, Key, callableId.callableName, builtins.unitType.coneType) {
                    valueParameter(Name.identifier("block"), builtins.anyType.coneType, isNoinline = true)
                }.symbol,
            )
        }
        return listOf(
            createMemberFunction(context.owner, Key, callableId.callableName, builtins.stringType.coneType) {
                valueParameter(Name.identifier("prefix"), builtins.stringType.coneType)
            }.apply {
                // The owner's annotations again, so their arguments make the whole round trip.
                replaceAnnotations(context.owner.fir.annotations)
            }.symbol,
        )
    }
}

class GeneratorFir : FirExtensionRegistrar() {
    override fun ExtensionRegistrarContext.configurePlugin() {
        +::Generator
    }
}

/** Fills each function the generator declared, as a plugin finds it: by its declaration key. */
private class GeneratorBodies : IrGenerationExtension {
    override fun generate(moduleFragment: IrModuleFragment, pluginContext: IrPluginContext) {
        for (file in moduleFragment.files) {
            for (klass in file.declarations.filterIsInstance<IrClass>()) {
                for (function in klass.declarations.filterIsInstance<IrSimpleFunction>()) {
                    val origin = function.origin as? IrDeclarationOrigin.GeneratedByPlugin ?: continue
                    if (origin.pluginKey != Key) continue
                    val text = IrConstImpl.string(
                        function.startOffset, function.endOffset, pluginContext.irBuiltIns.stringType, "described",
                    )
                    function.body = pluginContext.irFactory.createBlockBody(function.startOffset, function.endOffset).apply {
                        statements += IrReturnImpl(
                            function.startOffset, function.endOffset, pluginContext.irBuiltIns.nothingType,
                            function.symbol, text,
                        )
                    }
                }
            }
        }
    }
}

class GeneratorRegistrar : CompilerPluginRegistrar() {
    override val pluginId: String = "fixture.generator"
    override val supportsK2: Boolean = true
    override fun ExtensionStorage.registerExtensions(configuration: CompilerConfiguration) {
        FirExtensionRegistrarAdapter.registerExtension(GeneratorFir())
        IrGenerationExtension.registerExtension(GeneratorBodies())
    }
}
