@file:OptIn(
    org.jetbrains.kotlin.fir.symbols.SymbolInternals::class,
    org.jetbrains.kotlin.fir.extensions.FirExtensionApiInternals::class,
)

package krusty.pluginhost

import org.jetbrains.kotlin.descriptors.Modality
import org.jetbrains.kotlin.fir.FirSession
import org.jetbrains.kotlin.fir.declarations.FirNamedFunction
import org.jetbrains.kotlin.fir.extensions.extensionService
import org.jetbrains.kotlin.fir.resolve.providers.symbolProvider
import org.jetbrains.kotlin.fir.resolve.samConversionTransformers
import org.jetbrains.kotlin.fir.resolve.ScopeSession
import org.jetbrains.kotlin.fir.scopes.unsubstitutedScope
import org.jetbrains.kotlin.fir.symbols.impl.FirNamedFunctionSymbol
import org.jetbrains.kotlin.fir.symbols.impl.FirRegularClassSymbol
import org.jetbrains.kotlin.fir.types.ConeKotlinType
import org.jetbrains.kotlin.fir.types.ConeKotlinTypeProjection
import org.jetbrains.kotlin.fir.types.classId
import org.jetbrains.kotlin.fir.types.coneType
import org.jetbrains.kotlin.fir.types.isExtensionFunctionType
import org.jetbrains.kotlin.name.ClassId
import org.jetbrains.kotlin.name.Name

/**
 * Whether the plugins' FIR SAM conversion transformers make the first parameter of the abstract
 * function [method], which the interface [declaring] declares, the converted lambda's receiver.
 * [session] is a source session of the compilation, so [declaring] is a sent or a classpath
 * interface. kotlinc takes the first transformer's function type; krusty applies only the
 * method's own signature with or without that receiver, so any other type is refused.
 */
internal fun samTakesReceiver(session: FirSession, declaring: ClassId, method: String): Boolean {
    val owner = session.symbolProvider.getClassLikeSymbolByClassId(declaring) as? FirRegularClassSymbol
        ?: throw Refused("kotlinc's source session has no interface $declaring")
    // The member scope, unlike the declared one, gives a Java method its enhanced Kotlin types.
    val abstract = mutableListOf<FirNamedFunctionSymbol>()
    owner.unsubstitutedScope(session, ScopeSession(), withForcedTypeCalculator = false, memberRequiredPhase = null)
        .processFunctionsByName(Name.identifier(method)) {
            if (it.fir.status.modality == Modality.ABSTRACT && it.callableId?.classId == declaring) abstract += it
        }
    val function: FirNamedFunction = abstract.singleOrNull()?.fir
        ?: throw Refused("$declaring declares ${abstract.size} abstract functions named $method")
    val type: ConeKotlinType = session.extensionService.samConversionTransformers
        .firstNotNullOfOrNull { it.getCustomFunctionTypeForSamConversion(function) }
        ?: return false
    val applied = type.typeArguments.map { (it as? ConeKotlinTypeProjection)?.type }
    val declared = function.valueParameters.map { it.returnTypeRef.coneType } + function.returnTypeRef.coneType
    val kind = if (function.status.isSuspend) "kotlin.coroutines.SuspendFunction" else "kotlin.Function"
    val name = type.classId?.asFqNameString()
    if (function.receiverParameter != null || function.contextParameters.isNotEmpty() ||
        name != "$kind${function.valueParameters.size}" || applied != declared
    ) {
        throw Refused("the plugin gave $declaring.$method the function type $type, which krusty does not apply yet")
    }
    return type.isExtensionFunctionType
}
