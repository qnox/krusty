@file:OptIn(
    org.jetbrains.kotlin.fir.extensions.FirExtensionApiInternals::class,
)

package krusty.pluginhost

import org.jetbrains.kotlin.descriptors.Modality
import org.jetbrains.kotlin.descriptors.Visibilities
import org.jetbrains.kotlin.fir.declarations.FirDeclarationOrigin
import org.jetbrains.kotlin.fir.declarations.FirResolvePhase
import org.jetbrains.kotlin.fir.declarations.builder.buildProperty
import org.jetbrains.kotlin.fir.declarations.impl.FirDeclarationStatusImpl
import org.jetbrains.kotlin.fir.expressions.FirFunctionCall
import org.jetbrains.kotlin.fir.expressions.FirPropertyAccessExpression
import org.jetbrains.kotlin.fir.expressions.arguments
import org.jetbrains.kotlin.fir.expressions.builder.buildExpressionStub
import org.jetbrains.kotlin.fir.expressions.builder.buildPropertyAccessExpression
import org.jetbrains.kotlin.fir.expressions.builder.buildVariableAssignment
import org.jetbrains.kotlin.fir.extensions.assignAltererExtensions
import org.jetbrains.kotlin.fir.extensions.extensionService
import org.jetbrains.kotlin.fir.moduleData
import org.jetbrains.kotlin.fir.references.FirResolvedNamedReference
import org.jetbrains.kotlin.fir.references.builder.buildResolvedNamedReference
import org.jetbrains.kotlin.fir.symbols.impl.FirRegularPropertySymbol
import org.jetbrains.kotlin.fir.types.builder.buildResolvedTypeRef
import org.jetbrains.kotlin.name.CallableId
import org.jetbrains.kotlin.name.FqName
import org.jetbrains.kotlin.name.Name

/** The one call kotlinc's assignment plugin makes of an assignment, which krusty applies. */
private val ASSIGN = Name.identifier("assign")

/**
 * Whether the plugins' FIR assignment alterers turn `target = value`, where `target` is a variable
 * of the class [type] (a `var` when [writable]), into the call `target.assign(value)`. The alterers
 * are asked about such an assignment as kotlinc builds it, in the source session [queries] holds.
 * krusty applies that call to a `val` and no other statement, so anything else is refused.
 *
 * The property they see is a public final member of no class: an alterer that decides by the
 * property's own name, annotations or visibility is not answered faithfully.
 */
internal fun altersAssignment(queries: QuerySession, type: ClassName, writable: Boolean): Boolean {
    val session = queries.session
    val coneType = queries.classes.types.of(ClassType(type, emptyList(), false, emptyList()))
    val name = Name.identifier("target")
    val target = FirRegularPropertySymbol(CallableId(FqName.ROOT, name))
    buildProperty {
        moduleData = session.moduleData
        origin = FirDeclarationOrigin.Source
        source = krustySource(0, 0)
        resolvePhase = FirResolvePhase.BODY_RESOLVE
        status = FirDeclarationStatusImpl(Visibilities.Public, Modality.FINAL)
        this.name = name
        isVar = writable
        isLocal = false
        symbol = target
        returnTypeRef = buildResolvedTypeRef { this.coneType = coneType }
    }
    val read = buildPropertyAccessExpression {
        source = krustySource(0, 0)
        calleeReference = buildResolvedNamedReference {
            this.name = name
            resolvedSymbol = target
        }
        coneTypeOrNull = coneType
    }
    val value = buildExpressionStub { source = krustySource(0, 0) }
    val assignment = buildVariableAssignment {
        source = krustySource(0, 0)
        lValue = read
        rValue = value
    }
    val altered = session.extensionService.assignAltererExtensions
        .mapNotNull { it.transformVariableAssignment(assignment) }
    if (altered.isEmpty()) return false
    val call = altered.singleOrNull() as? FirFunctionCall
    // The receiver is the assignment's left side, or a copy of it that reads the same property.
    val receiver = (call?.explicitReceiver as? FirPropertyAccessExpression)?.calleeReference
    if (writable || call == null || call.calleeReference.name() != ASSIGN ||
        (receiver as? FirResolvedNamedReference)?.resolvedSymbol !== target ||
        call.arguments.singleOrNull() !== value
    ) {
        val kind = if (writable) "var" else "val"
        throw Refused("the plugin altered an assignment to a $kind of $type into what krusty does not apply yet")
    }
    return true
}

private fun org.jetbrains.kotlin.fir.references.FirReference.name(): Name? =
    (this as? org.jetbrains.kotlin.fir.references.FirNamedReference)?.name
