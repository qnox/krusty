//! Which `expect` headers this module's `actual` declarations answer for.
//!
//! The match decides which declarations survive into signature collection, so it consumes compact
//! Pass-1 syntax plus classifier identities bound beforehand by the ordinary resolver. It never
//! interprets a spelling itself: classifiers compare as qualified identities and type parameters by
//! position.

use super::*;

mod classifier_type_parameters;
mod declaration_pairs;
mod dependency_members;
mod expect_classifier_header;
mod type_shapes;

pub(crate) use type_shapes::PlainAlias;
use type_shapes::{type_shape_matches, ActualizedAlias, MatchScope, TypeParameterScope};

pub use dependency_members::{
    AnnotationConstructorDefaults, IncompatibilityReason, IncompatibleCandidate,
    InheritedDependencyMember,
};
pub use expect_classifier_header::RenderedClassifierHeader;

/// The value-parameter facts of an actual callable that decide whether its parameter count can
/// answer an `expect` one's.
#[derive(Clone, Copy, Debug)]
struct ActualParameterCount {
    count: usize,
    /// The callable is a constructor of an annotation class.
    annotation_constructor: bool,
    /// Every value parameter has a default value.
    every_parameter_defaulted: bool,
}

/// kotlinc's `valueParametersCountCompatible`: counts differ only between two annotation
/// constructors, when the `expect` one declares nothing and the actual defaults everything. One
/// rule for an actual declared in source and for a dependency's (a Java annotation's elements).
fn value_parameter_counts_compatible(
    expect_count: usize,
    expect_annotation_constructor: bool,
    actual: ActualParameterCount,
) -> bool {
    expect_count == actual.count
        || (expect_count == 0
            && expect_annotation_constructor
            && actual.annotation_constructor
            && actual.every_parameter_defaulted)
}

/// The parameter inventory and comparison are shared by source and dependency actuals. Each
/// side supplies bound type shapes already resolved in its original lexical/provider context.
fn constructor_parameters_match(
    expect: &[HeaderParameter],
    expect_annotation: bool,
    actual: ActualParameterCount,
    mut matches: impl FnMut(usize, &HeaderParameter) -> Option<bool>,
) -> Option<bool> {
    if !value_parameter_counts_compatible(expect.len(), expect_annotation, actual) {
        return Some(false);
    }
    let mut unprovable = false;
    for (index, parameter) in expect.iter().enumerate() {
        match matches(index, parameter) {
            Some(false) => return Some(false),
            None => unprovable = true,
            Some(true) => {}
        }
    }
    (!unprovable).then_some(true)
}

/// Whether `constructor` belongs to an annotation class.
fn annotation_constructor(headers: &StreamedHeaderModule, constructor: DeclarationId) -> bool {
    headers
        .declarations
        .anchor(constructor)
        .and_then(|anchor| anchor.owner)
        .and_then(|owner| headers.stub(owner))
        .is_some_and(|owner| owner.flags.has(DeclarationFlags::ANNOTATION_CLASS))
}

/// Match top-level multiplatform headers using compact Pass-1 facts and resolver-published
/// classifier identities. The returned stable ids identify expect declarations shadowed by a
/// same-package, same-shape non-expect declaration or type alias. No parser declaration id
/// participates in the match.
pub fn matched_expect_declarations(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
) -> crate::fx_hash::HashSet<DeclarationId> {
    actualized_declaration_pairs(headers, bindings)
        .into_iter()
        .filter_map(|pair| {
            headers
                .declarations
                .anchor(pair.expect)
                .is_some_and(|anchor| anchor.owner.is_none())
                .then_some(pair.expect)
        })
        .collect()
}

/// One stable expect declaration and the actual declaration that replaces it. Descendant pairs are
/// included: an `expect class A { class B { fun f(...) } }` actualizes `A`, `A.B`, and `f` as one
/// semantic subtree even though only `A` carries the source `expect` modifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActualizedDeclarationPair {
    pub expect: DeclarationId,
    pub actual: DeclarationId,
}

/// What one module's `expect` headers were matched with.
#[derive(Clone, Debug, Default)]
pub struct Actualization {
    pub(crate) lexical_classifiers: crate::fx_hash::HashSet<DeclarationId>,
    pub pairs: Vec<ActualizedDeclarationPair>,
    pub(crate) alias_callables:
        crate::fx_hash::HashMap<DeclarationId, crate::source::ActualizedAliasCallable>,
    /// What the matching found wrong, read by every diagnostic about an expect/actual pair.
    pub mismatches: ExpectActualMismatches,
    /// Classifier pairs that disagree only in their number of type parameters. They are not
    /// actualized, yet the reference compiler still treats the two as a pair — it names no
    /// redeclaration and reports the incompatibility on the implementation.
    pub incompatible_classifiers: Vec<ActualizedDeclarationPair>,
}

/// Every disagreement between an `expect` and the implementation written for it that matching
/// found, kept together so each diagnostic reads one result.
#[derive(Clone, Debug, Default)]
pub struct ExpectActualMismatches {
    /// Top-level implementations that did NOT write `actual`.
    ///
    /// A declaration sharing an `expect`'s package, kind, name, receiver and arity is the
    /// implementation that header was written for, and the reference compiler says so at the
    /// declaration's own name rather than reporting the `expect` as unfilled — the coincidence is
    /// an error about the IMPLEMENTATION. The modifier is otherwise unrecoverable: it is gone by
    /// the time headers are compacted, and a declaration's shape says nothing about whether it
    /// claimed to implement anything.
    pub unmarked: Vec<DeclarationId>,
    /// Top-level `expect` declarations an implementation was WRITTEN for and none matched.
    ///
    /// A candidate sharing the header's package, kind, name, receiver and arity is an attempt at
    /// implementing it; when its input shapes disagree the reference compiler reports the
    /// incompatibility on the implementation and says nothing about the header. Reporting the
    /// header as unactualized as well names the same mismatch twice, from the side that did not
    /// get it wrong.
    pub incompatible: crate::fx_hash::HashSet<DeclarationId>,
    /// For each matched classifier pair, the `expect` members that no `actual` member implements,
    /// under the ACTUAL classifier the reference compiler reports them on.
    ///
    /// A member pairs by its own identity, so a matched owner says nothing about them. The
    /// implementation is what got it wrong — it is the declaration that omitted them — and the
    /// reference compiler names it once and lists what it owes, rather than reporting each
    /// `expect` member as unfilled.
    pub unactualized_members: Vec<UnactualizedMembers>,
    /// `actual` members whose `expect` counterpart was found and rejected only because the two
    /// spell their type parameters differently.
    ///
    /// The reference compiler requires an `expect`/`actual` pair to name its type parameters
    /// identically and reports a rename as an incompatibility BETWEEN two declarations it
    /// considers counterparts — not as an implementation that answered for nothing.
    pub incompatible_members: crate::fx_hash::HashMap<DeclarationId, DeclarationId>,
    /// For each top-level implementation that paired with nothing, the same-keyed `expect`
    /// declarations it was compared with and why each was rejected. The reference compiler lists
    /// them beneath the implementation's own error.
    pub incompatible_actuals: Vec<IncompatibleActual>,
    /// The header of each `expect` in [`Actualization::incompatible_classifiers`], rendered from resolved
    /// identities. Absent when a written type could not be read back.
    pub expect_classifier_headers: crate::fx_hash::HashMap<DeclarationId, RenderedClassifierHeader>,
    /// `expect` members several `actual` members implement equally well.
    pub ambiguous_expects: Vec<AmbiguousExpect>,
    /// Each `actual` callable or property that differs from the `expect` it was paired with in a
    /// way the reference compiler checks only after pairing. The pair stands; the implementation
    /// is what is wrong.
    pub weak_incompatibilities: crate::fx_hash::HashMap<DeclarationId, WeakIncompatibilities>,
    /// Each non-`actual` `override` member of an `actual` classifier that differs from an
    /// inherited `expect` member from a supertype of its `expect` classifier.
    pub inherited_weak_incompatibilities:
        crate::fx_hash::HashMap<DeclarationId, WeakIncompatibilities>,
    /// Non-`actual` `override` members of an `actual` classifier that disagree with an inherited
    /// `expect` member only in the names of their type parameters.
    pub inherited_incompatible_members: crate::fx_hash::HashMap<DeclarationId, DeclarationId>,
}

/// What an `actual` writes differently from its `expect` once the two are paired.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WeakIncompatibility {
    /// The implementation is open, abstract or final where the `expect` allows another.
    Modality {
        expect: CallableModality,
        actual: CallableModality,
    },
    /// A value parameter is named otherwise.
    ParameterNames,
    /// One is a `val` and the other a `var`.
    PropertyKind,
    /// The written result type is another type.
    ReturnType,
    /// The implementation is visible otherwise than the `expect` allows.
    Visibility,
}

/// Whether a callable or property can be overridden, and whether it must be.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CallableModality {
    Final,
    Open,
    Abstract,
}

/// Every way one paired `actual` differs from its `expect`, in the order the reference compiler
/// checks and reports them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WeakIncompatibilities {
    pub expect: DeclarationId,
    pub reasons: Vec<WeakIncompatibility>,
}

/// An `expect` member that several compatible `actual` declarations implement, so none can be
/// chosen.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AmbiguousExpect {
    pub expect: DeclarationId,
    /// The `actual` classifier or alias whose scope holds the competing members.
    pub actual: DeclarationId,
}

/// One rejected comparison of a top-level implementation with an `expect` declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IncompatibleActual {
    pub actual: DeclarationId,
    pub expect: DeclarationId,
    pub mismatch: ShapeMismatch,
}

/// Why two same-keyed declarations are not an `expect`/`actual` pair, as far as the reference
/// compiler's listing names it. Only the disagreements measured against it are named; a
/// declaration that differs in several measured ways, or in any other, is `Unmeasured` and the
/// report refuses to render rather than guess which sentence kotlinc picks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShapeMismatch {
    /// A receiver, context or value parameter type differs.
    ParameterTypes,
    /// A type parameter's upper bounds differ.
    UpperBounds,
    /// Two constructors declare a different number of value parameters.
    ValueParameterCount,
    /// Two classifiers declare a different number of type parameters.
    TypeParameterCount,
    /// Two classifiers declare type parameters with different declaration-site variances.
    TypeParameterVariance,
    Unmeasured,
}

impl ShapeMismatch {
    fn of(bounds_match: bool, inputs_match: bool) -> Result<(), ShapeMismatch> {
        match (bounds_match, inputs_match) {
            (true, true) => Ok(()),
            (true, false) => Err(ShapeMismatch::ParameterTypes),
            (false, true) => Err(ShapeMismatch::UpperBounds),
            (false, false) => Err(ShapeMismatch::Unmeasured),
        }
    }
}

/// One `actual` classifier and the `expect` members it never implemented.
#[derive(Clone, Debug)]
pub struct UnactualizedMembers {
    /// The `expect` classifier whose members are owed.
    pub expect: DeclarationId,
    pub classifier: DeclarationId,
    pub expected: Vec<OwedMember>,
}

/// One `expect` member an `actual` classifier owes, and the same-named members of its scope that
/// the reference compiler lists beneath it as incompatible.
#[derive(Clone, Debug)]
pub struct OwedMember {
    pub declaration: DeclarationId,
    pub candidates: Vec<IncompatibleCandidate>,
}

/// Classifier identities already bound by the ordinary resolver for compact actualization syntax.
///
/// Actualization consumes these identities; it does not interpret packages, imports, default
/// imports, dependency providers, or unresolved spellings itself. An absent entry is unresolved or
/// ambiguous and therefore cannot participate in a declaration match.
#[derive(Default)]
pub struct ActualizationTypeBindings {
    plain_aliases: crate::fx_hash::HashMap<crate::types::TypeName, PlainAlias>,
    by_type: crate::fx_hash::HashMap<(SourceFileId, HeaderTypeId), crate::types::TypeName>,
    by_declaration: crate::fx_hash::HashMap<DeclarationId, crate::types::TypeName>,
    flexible_upper_classifiers:
        crate::fx_hash::HashMap<crate::types::TypeName, crate::types::TypeName>,
    /// Per source classifier, the members its dependency supertypes declare.
    inherited_dependency_members:
        crate::fx_hash::HashMap<DeclarationId, Vec<InheritedDependencyMember>>,
    /// The `actual typealias`es whose dependency target's member scope was published, even when it
    /// holds none of the names asked for. A target with type arguments, or one that did not
    /// resolve, publishes nothing, and an alias without a published scope proves no member
    /// missing.
    dependency_scopes: crate::fx_hash::HashSet<DeclarationId>,
    /// Per such alias, the members of its target the resolver found but could not project into a
    /// record (a Java accessor property, or a generic or `vararg` member), by
    /// kind and name. Their presence leaves a same-named `expect` member unproven.
    unprojected_members:
        crate::fx_hash::HashMap<DeclarationId, crate::fx_hash::HashSet<(DeclarationKind, String)>>,
    /// Per such alias, the classifiers of this module among its target's supertypes, whose
    /// headers belong to the alias's member scope.
    dependency_target_source_supertypes:
        crate::fx_hash::HashMap<DeclarationId, Vec<crate::types::TypeName>>,
    /// Per such alias, the declaration-site variance of each type parameter its dependency target
    /// class declares.
    dependency_target_variances:
        crate::fx_hash::HashMap<DeclarationId, Vec<crate::types::TypeVariance>>,
}

impl ActualizationTypeBindings {
    pub(crate) fn bind_type(
        &mut self,
        source: SourceFileId,
        syntax: HeaderTypeId,
        classifier: crate::types::TypeName,
    ) {
        self.by_type.insert((source, syntax), classifier);
    }

    pub(crate) fn bind_plain_alias(
        &mut self,
        alias: crate::types::TypeName,
        stands_for: PlainAlias,
    ) {
        self.plain_aliases.insert(alias, stands_for);
    }

    fn plain_alias(&self, alias: crate::types::TypeName) -> Option<&PlainAlias> {
        self.plain_aliases.get(&alias)
    }

    pub(crate) fn bind_declaration(
        &mut self,
        declaration: DeclarationId,
        classifier: crate::types::TypeName,
    ) {
        self.by_declaration.insert(declaration, classifier);
    }

    /// Publish the classifier pairs the provider permits for flexible dependency types.
    pub(crate) fn bind_flexible_upper_classifiers(
        &mut self,
        upper_bound: impl Fn(crate::types::Ty) -> crate::types::Ty,
    ) {
        use crate::types::{Ty, TyKind};
        let mut visited = crate::fx_hash::HashSet::default();
        let mut remaining = self
            .inherited_dependency_members
            .values()
            .flatten()
            .flat_map(|member| member.parameters.iter().copied().chain([member.result]))
            .collect::<Vec<_>>();
        while let Some(ty) = remaining.pop() {
            if !visited.insert(ty) {
                continue;
            }
            match ty.kind() {
                TyKind::PlatformNullable(lower) | TyKind::MutabilityFlexible(lower) => {
                    if let TyKind::Obj(classifier, _) = lower.kind() {
                        let upper = upper_bound(Ty::obj_name(classifier)).obj_internal();
                        if let Some(upper) = upper.filter(|upper| *upper != classifier) {
                            self.flexible_upper_classifiers.insert(classifier, upper);
                        }
                    }
                    remaining.push(lower);
                }
                TyKind::Obj(_, arguments) => remaining.extend(arguments.iter().copied()),
                TyKind::Fun(signature) => {
                    remaining.extend(signature.params.iter().copied());
                    remaining.push(signature.ret);
                }
                TyKind::Nullable(inner)
                | TyKind::DefinitelyNotNull(inner)
                | TyKind::InProjection(inner)
                | TyKind::OutProjection(inner) => remaining.push(inner),
                _ => {}
            }
        }
    }

    pub(crate) fn publish_dependency_scope(&mut self, alias: DeclarationId) {
        self.dependency_scopes.insert(alias);
    }

    pub(crate) fn bind_unprojected_member(
        &mut self,
        alias: DeclarationId,
        kind: DeclarationKind,
        name: String,
    ) {
        self.unprojected_members
            .entry(alias)
            .or_default()
            .insert((kind, name));
    }

    fn unprojected_member(&self, alias: DeclarationId, kind: DeclarationKind, name: &str) -> bool {
        self.unprojected_members
            .get(&alias)
            .is_some_and(|members| members.contains(&(kind, name.to_owned())))
    }

    pub(crate) fn bind_dependency_target_source_supertypes(
        &mut self,
        alias: DeclarationId,
        supertypes: Vec<crate::types::TypeName>,
    ) {
        if !supertypes.is_empty() {
            self.dependency_target_source_supertypes
                .insert(alias, supertypes);
        }
    }

    pub(crate) fn bind_inherited_dependency_members(
        &mut self,
        classifier: DeclarationId,
        members: Vec<InheritedDependencyMember>,
    ) {
        if !members.is_empty() {
            self.inherited_dependency_members
                .entry(classifier)
                .or_default()
                .extend(members);
        }
    }

    /// The classifier a header type of `source` was bound to.
    pub(crate) fn bound_type(
        &self,
        source: SourceFileId,
        syntax: HeaderTypeId,
    ) -> Option<crate::types::TypeName> {
        self.type_classifier(source, syntax)
    }

    fn type_classifier(
        &self,
        source: SourceFileId,
        syntax: HeaderTypeId,
    ) -> Option<crate::types::TypeName> {
        self.by_type.get(&(source, syntax)).copied()
    }

    pub(crate) fn bind_dependency_target_variances(
        &mut self,
        alias: DeclarationId,
        variances: Vec<crate::types::TypeVariance>,
    ) {
        self.dependency_target_variances.insert(alias, variances);
    }

    fn dependency_target_variances(
        &self,
        alias: DeclarationId,
    ) -> Option<Vec<crate::types::TypeVariance>> {
        self.dependency_target_variances.get(&alias).cloned()
    }

    fn declaration_classifier(&self, declaration: DeclarationId) -> Option<crate::types::TypeName> {
        self.by_declaration.get(&declaration).copied()
    }
}

/// The source classifiers whose members make up `expect`'s member scope: `expect` itself first,
/// then each supertype declared in this module, breadth first and each once.
fn expect_member_owners(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    expect: DeclarationId,
) -> Vec<DeclarationId> {
    let expect_classifier = |name: crate::types::TypeName| {
        let mut ordinary = None;
        for stub in headers.stubs.iter().filter(|stub| {
            stub.kind == DeclarationKind::Classifier
                && !stub.flags.has(DeclarationFlags::ACTUAL)
                && bindings.declaration_classifier(stub.id) == Some(name)
        }) {
            if stub.flags.has(DeclarationFlags::EXPECT) {
                return Some(stub.id);
            }
            ordinary.get_or_insert(stub.id);
        }
        ordinary
    };
    let mut owners = vec![expect];
    let mut next = 0;
    while next < owners.len() {
        let owner = owners[next];
        next += 1;
        let Some(HeaderDeclarationKind::Classifier {
            supertypes, base, ..
        }) = headers.syntax.declaration(owner).map(|value| value.kind)
        else {
            continue;
        };
        let Some(source) = headers
            .declarations
            .anchor(owner)
            .map(|anchor| anchor.source)
        else {
            continue;
        };
        for supertype in base
            .into_iter()
            .chain(headers.syntax.type_operands(supertypes).iter().copied())
        {
            let Some(declaration) = bindings
                .type_classifier(source, supertype)
                .and_then(expect_classifier)
            else {
                continue;
            };
            if !owners.contains(&declaration) {
                owners.push(declaration);
            }
        }
    }
    owners
}

/// The source classifiers whose members make up `actual`'s member scope: `actual` itself first,
/// then each supertype declared in this module, breadth first and each once. A supertype from a
/// library contributes nothing here; only source declarations have headers to pair.
fn actual_member_owners(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    actual: DeclarationId,
) -> Vec<DeclarationId> {
    // An expect and its implementation deliberately bind to the same qualified identity, so
    // reversing `by_declaration` through a map would choose one by randomized iteration order.
    // Member lookup needs the IMPLEMENTATION declaration. Prefer the explicit actual, while an
    // ordinary non-expect source class remains a valid supertype of an actual class.
    let implementation_classifier = |name: crate::types::TypeName| {
        let mut ordinary = None;
        for stub in headers.stubs.iter().filter(|stub| {
            stub.kind == DeclarationKind::Classifier
                && !stub.flags.has(DeclarationFlags::EXPECT)
                && bindings.declaration_classifier(stub.id) == Some(name)
        }) {
            if stub.flags.has(DeclarationFlags::ACTUAL) {
                return Some(stub.id);
            }
            ordinary.get_or_insert(stub.id);
        }
        ordinary
    };
    // An `actual typealias` has no members of its own: its member scope is its target's. A target
    // declared in this module contributes its headers; a dependency or Java target has none, so
    // the resolver publishes its selected members under the alias itself.
    if let Some(HeaderDeclarationKind::TypeAlias { target, .. }) =
        headers.syntax.declaration(actual).map(|value| value.kind)
    {
        let source = headers
            .declarations
            .anchor(actual)
            .map(|anchor| anchor.source);
        return match source
            .and_then(|source| bindings.type_classifier(source, target))
            .and_then(implementation_classifier)
        {
            Some(class) => actual_member_owners(headers, bindings, class),
            // A dependency or Java target can extend classifiers of this module, whose members
            // are part of its scope and have headers of their own.
            None => {
                let mut owners = vec![actual];
                for supertype in bindings
                    .dependency_target_source_supertypes
                    .get(&actual)
                    .into_iter()
                    .flatten()
                {
                    let Some(class) = implementation_classifier(*supertype) else {
                        continue;
                    };
                    for owner in actual_member_owners(headers, bindings, class) {
                        if !owners.contains(&owner) {
                            owners.push(owner);
                        }
                    }
                }
                owners
            }
        };
    }
    let mut owners = vec![actual];
    let mut next = 0;
    while next < owners.len() {
        let owner = owners[next];
        next += 1;
        let Some(HeaderDeclarationKind::Classifier {
            supertypes, base, ..
        }) = headers.syntax.declaration(owner).map(|value| value.kind)
        else {
            continue;
        };
        let Some(source) = headers
            .declarations
            .anchor(owner)
            .map(|anchor| anchor.source)
        else {
            continue;
        };
        for supertype in base
            .into_iter()
            .chain(headers.syntax.type_operands(supertypes).iter().copied())
        {
            let Some(declaration) = bindings
                .type_classifier(source, supertype)
                .and_then(implementation_classifier)
            else {
                continue;
            };
            if !owners.contains(&declaration) {
                owners.push(declaration);
            }
        }
    }
    owners
}

/// [`Actualization::pairs`] alone, for callers that need no more.
pub fn actualized_declaration_pairs(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
) -> Vec<ActualizedDeclarationPair> {
    actualization(headers, bindings).pairs
}

/// Match actualized declaration subtrees from compact Pass-1 headers and already-bound classifier
/// identities. Callers publish an expect parameter's default on `actual` and retain `expect` as
/// the Pass-2 provider when the actual left that parameter bare. An actual that writes the default
/// itself keeps its own expression.
pub fn actualization(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
) -> Actualization {
    type Key = (String, u8, String, bool, usize);
    /// Records, for each same-keyed implementation that `expect` was compared with and rejected, the
    /// measured reason. The reference compiler lists these beneath the implementation's own error.
    fn record_incompatible_actuals(
        headers: &StreamedHeaderModule,
        expect: &DeclarationStub,
        candidates: &[DeclarationId],
        aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
        out: &mut Vec<IncompatibleActual>,
    ) {
        for &candidate in candidates {
            let mismatch = match expect.kind {
                DeclarationKind::Function => callable_shape_mismatch(
                    headers,
                    expect.id,
                    candidate,
                    aliases,
                    bindings,
                    TypeParameterScope::Declared,
                ),
                DeclarationKind::Property => property_shape_mismatch(
                    headers,
                    expect.id,
                    candidate,
                    aliases,
                    bindings,
                    TypeParameterScope::Declared,
                ),
                DeclarationKind::Constructor => {
                    constructor_shape_mismatch(headers, expect.id, candidate, aliases, bindings)
                }
                DeclarationKind::Classifier => classifier_type_parameters::type_parameter_mismatch(
                    headers, bindings, expect.id, candidate,
                ),
                _ => Err(ShapeMismatch::Unmeasured),
            };
            if let Err(mismatch) = mismatch {
                out.push(IncompatibleActual {
                    actual: candidate,
                    expect: expect.id,
                    mismatch,
                });
            }
        }
    }

    fn callable_shape_mismatch(
        headers: &StreamedHeaderModule,
        expect: DeclarationId,
        candidate: DeclarationId,
        actualized_aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
        type_parameters: TypeParameterScope,
    ) -> Result<(), ShapeMismatch> {
        let (Some(expect_source), Some(candidate_source)) = (
            headers
                .declarations
                .anchor(expect)
                .map(|anchor| anchor.source),
            headers
                .declarations
                .anchor(candidate)
                .map(|anchor| anchor.source),
        ) else {
            return Err(ShapeMismatch::Unmeasured);
        };
        let scope = MatchScope {
            bindings,
            expect: expect_source,
            candidate: candidate_source,
            type_parameters,
        };
        let (
            Some(HeaderDeclaration {
                kind:
                    HeaderDeclarationKind::Callable {
                        receiver: expect_receiver,
                        parameters: expect_parameters,
                        type_parameters: expect_type_parameters,
                        context_count: expect_context_count,
                        bounds: expect_bounds,
                        ..
                    },
                ..
            }),
            Some(HeaderDeclaration {
                kind:
                    HeaderDeclarationKind::Callable {
                        receiver: candidate_receiver,
                        parameters: candidate_parameters,
                        type_parameters: candidate_type_parameters,
                        context_count: candidate_context_count,
                        bounds: candidate_bounds,
                        ..
                    },
                ..
            }),
        ) = (
            headers.syntax.declaration(expect),
            headers.syntax.declaration(candidate),
        )
        else {
            // `equals`/`hashCode`/`toString` of a data or value class are compiler-generated and
            // have no compact header. Restrict this exception to that declaration-owned trio:
            // plugin-generated callables are headerless too, but their parameter types still
            // participate in expect/actual matching.
            let generated_structural_member = |declaration| {
                let Some(stub) = headers.stub(declaration) else {
                    return false;
                };
                stub.flags
                    .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
                    && stub
                        .flags
                        .has(crate::fir::DeclarationFlags::GENERATED_STRUCTURAL_MEMBER)
            };
            return if generated_structural_member(expect) && generated_structural_member(candidate)
            {
                Ok(())
            } else {
                Err(ShapeMismatch::Unmeasured)
            };
        };
        let expect_type_parameters = headers.syntax.type_parameters(expect_type_parameters);
        let candidate_type_parameters = headers.syntax.type_parameters(candidate_type_parameters);
        if expect_type_parameters.len() != candidate_type_parameters.len()
            || expect_context_count != candidate_context_count
        {
            return Err(ShapeMismatch::Unmeasured);
        }
        let own = expect_type_parameters
            .iter()
            .zip(candidate_type_parameters)
            .map(|(expect, candidate)| (expect.name, candidate.name))
            .collect::<Vec<_>>();
        let Some(type_parameters) = positional_type_parameters(headers, expect, candidate, &own)
        else {
            return Err(ShapeMismatch::Unmeasured);
        };
        let bounds_match = type_parameter_bounds_match(
            headers,
            expect_bounds,
            candidate_bounds,
            &own,
            &type_parameters,
            actualized_aliases,
            scope,
        );
        let receiver_matches = match (expect_receiver, candidate_receiver) {
            (Some(expect), Some(candidate)) => type_shape_matches(
                headers,
                expect,
                candidate,
                &type_parameters,
                actualized_aliases,
                scope,
            ),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        };
        let expect_parameters = headers.syntax.parameters(expect_parameters);
        let candidate_parameters = headers.syntax.parameters(candidate_parameters);
        let inputs_match = receiver_matches
            && expect_parameters.len() == candidate_parameters.len()
            && expect_parameters
                .iter()
                .zip(candidate_parameters)
                .all(|(expect, candidate)| {
                    expect.flags.is_vararg() == candidate.flags.is_vararg()
                        && type_shape_matches(
                            headers,
                            expect.ty,
                            candidate.ty,
                            &type_parameters,
                            actualized_aliases,
                            scope,
                        )
                });
        ShapeMismatch::of(bounds_match, inputs_match)
    }

    /// `Some(true)` when both sides are properties and one is a `var` where the other is a `val`.
    fn property_kinds_differ(
        headers: &StreamedHeaderModule,
        pair: ActualizedDeclarationPair,
    ) -> Option<bool> {
        let (
            HeaderDeclarationKind::Property {
                mutable: expect, ..
            },
            HeaderDeclarationKind::Property {
                mutable: actual, ..
            },
        ) = (
            headers.syntax.declaration(pair.expect)?.kind,
            headers.syntax.declaration(pair.actual)?.kind,
        )
        else {
            return None;
        };
        Some(expect != actual)
    }

    /// `Some(true)` when both sides are callables with as many value parameters and one of them is
    /// named otherwise. Context parameters are not value parameters and are not compared.
    fn parameter_names_differ(
        headers: &StreamedHeaderModule,
        pair: ActualizedDeclarationPair,
    ) -> Option<bool> {
        let (
            HeaderDeclarationKind::Callable {
                parameters: expect_parameters,
                ..
            },
            HeaderDeclarationKind::Callable {
                parameters: actual_parameters,
                ..
            },
        ) = (
            headers.syntax.declaration(pair.expect)?.kind,
            headers.syntax.declaration(pair.actual)?.kind,
        )
        else {
            return None;
        };
        let value_names = |parameters| {
            headers
                .syntax
                .parameters(parameters)
                .iter()
                .filter(|parameter| {
                    parameter.context_kind == crate::types::ContextParameterKind::default()
                })
                .map(|parameter| parameter.name)
                .collect::<Vec<_>>()
        };
        let (expect, actual) = (
            value_names(expect_parameters),
            value_names(actual_parameters),
        );
        (expect.len() == actual.len()).then(|| expect != actual)
    }

    fn classifier_is_final(owner: &DeclarationStub) -> bool {
        !(owner.flags.has(DeclarationFlags::OPEN)
            || owner.flags.has(DeclarationFlags::ABSTRACT)
            || owner.flags.has(DeclarationFlags::SEALED)
            || owner.flags.has(DeclarationFlags::INTERFACE))
    }

    /// Whether the class a callable or property is declared in cannot be subclassed. A
    /// declaration outside any class counts as final.
    fn owner_is_final(headers: &StreamedHeaderModule, declaration: DeclarationId) -> Option<bool> {
        Some(
            headers
                .declarations
                .anchor(declaration)?
                .owner
                .and_then(|owner| headers.stub(owner))
                .is_none_or(classifier_is_final),
        )
    }

    /// `Some(true)` when the `actual` callable or property is visible otherwise than its `expect`
    /// allows. Beside an `expect` class that is not final the two must be the same; elsewhere the
    /// `actual` may be more visible, never less and never sideways (`protected` and `internal` are
    /// not comparable).
    fn visibility_differs(
        headers: &StreamedHeaderModule,
        pair: ActualizedDeclarationPair,
        expect_owner_is_final: Option<bool>,
    ) -> Option<bool> {
        use crate::types::Visibility::{Internal, PackagePrivate, Private, Protected, Public};
        let expect = headers.stub(pair.expect)?;
        let actual = headers.stub(pair.actual)?;
        if !matches!(
            expect.kind,
            DeclarationKind::Function | DeclarationKind::Property
        ) {
            return None;
        }
        // An `override` that writes no visibility has the visibility of what it overrides, which
        // the header does not know yet; only a written one is compared.
        let inherits = |stub: &DeclarationStub| {
            stub.flags.has(DeclarationFlags::OVERRIDE)
                && !stub.flags.has(DeclarationFlags::HAS_VISIBILITY_MODIFIER)
        };
        if inherits(expect) || inherits(actual) {
            return None;
        }
        let owner_is_final = match expect_owner_is_final {
            Some(is_final) => is_final,
            None => owner_is_final(headers, pair.expect)?,
        };
        let compatible = match (expect.visibility, actual.visibility) {
            (PackagePrivate, _) | (_, PackagePrivate) => return None,
            (expect, actual) if expect == actual => true,
            (_, Public) | (Private, _) => owner_is_final,
            (Internal | Protected | Public, _) => false,
        };
        Some(!compatible)
    }

    /// The two modalities of a paired `expect` and `actual` callable or property when its `expect`
    /// does not allow the `actual`'s: it allows the same one, or an open `actual` of a final
    /// `expect`. An `override` is open unless it is written `final` or its class cannot be
    /// subclassed.
    fn modality_differs(
        headers: &StreamedHeaderModule,
        pair: ActualizedDeclarationPair,
        expect_owner_is_final: Option<bool>,
    ) -> Option<(CallableModality, CallableModality)> {
        let modality = |declaration: DeclarationId, override_owner_final: Option<bool>| {
            let stub = headers.stub(declaration)?;
            if !matches!(
                stub.kind,
                DeclarationKind::Function | DeclarationKind::Property
            ) {
                return None;
            }
            let flags = stub.flags;
            let written_final =
                flags.has(DeclarationFlags::FINAL_MODIFIER) || flags.has(DeclarationFlags::FINAL);
            // A member of a class that cannot be subclassed is final, whatever it writes.
            Some(if flags.has(DeclarationFlags::ABSTRACT) {
                CallableModality::Abstract
            } else if written_final
                || match override_owner_final {
                    Some(is_final) => is_final,
                    None => owner_is_final(headers, declaration)?,
                }
            {
                CallableModality::Final
            } else if flags.has(DeclarationFlags::OVERRIDE) || flags.has(DeclarationFlags::OPEN) {
                CallableModality::Open
            } else {
                CallableModality::Final
            })
        };
        let (expect, actual) = (
            modality(pair.expect, expect_owner_is_final)?,
            modality(pair.actual, None)?,
        );
        (expect != actual
            && !(expect == CallableModality::Final && actual == CallableModality::Open))
            .then_some((expect, actual))
    }

    fn weak_incompatibility_reasons(
        headers: &StreamedHeaderModule,
        bindings: &ActualizationTypeBindings,
        aliases: &[ActualizedAlias],
        pair: ActualizedDeclarationPair,
        expect_owner_is_final: Option<bool>,
    ) -> Vec<WeakIncompatibility> {
        let mut reasons = Vec::new();
        if let Some((expect, actual)) = modality_differs(headers, pair, expect_owner_is_final) {
            reasons.push(WeakIncompatibility::Modality { expect, actual });
        }
        if parameter_names_differ(headers, pair) == Some(true) {
            reasons.push(WeakIncompatibility::ParameterNames);
        }
        if property_kinds_differ(headers, pair) == Some(true) {
            reasons.push(WeakIncompatibility::PropertyKind);
        }
        if results_differ(headers, bindings, aliases, pair) == Some(true) {
            reasons.push(WeakIncompatibility::ReturnType);
        }
        if visibility_differs(headers, pair, expect_owner_is_final) == Some(true) {
            reasons.push(WeakIncompatibility::Visibility);
        }
        reasons
    }

    /// Whether an `actual` callable or property declares the result type its `expect` does.
    ///
    /// The reference compiler pairs two declarations by their inputs and only then checks the rest
    /// of them, so a pair whose result types differ is still a pair: the disagreement is reported
    /// on the implementation and the `expect` stays actualized. Only a result both declarations
    /// wrote is compared; one that is inferred or implicitly `Unit` says nothing the header can
    /// prove.
    /// `Some(true)` when both sides wrote a result type and the two are not the same type.
    fn results_differ(
        headers: &StreamedHeaderModule,
        bindings: &ActualizationTypeBindings,
        aliases: &[ActualizedAlias],
        pair: ActualizedDeclarationPair,
    ) -> Option<bool> {
        let expect = headers.syntax.declaration(pair.expect)?;
        let actual = headers.syntax.declaration(pair.actual)?;
        let (expect_result, expect_type_parameters, actual_result, actual_type_parameters) =
            match (expect.kind, actual.kind) {
                (
                    HeaderDeclarationKind::Callable {
                        result: HeaderResultType::Explicit(expect_result),
                        type_parameters: expect_type_parameters,
                        ..
                    },
                    HeaderDeclarationKind::Callable {
                        result: HeaderResultType::Explicit(actual_result),
                        type_parameters: actual_type_parameters,
                        ..
                    },
                ) => (
                    expect_result,
                    expect_type_parameters,
                    actual_result,
                    actual_type_parameters,
                ),
                (
                    HeaderDeclarationKind::Property {
                        declared_type: Some(expect_result),
                        type_parameters: expect_type_parameters,
                        ..
                    },
                    HeaderDeclarationKind::Property {
                        declared_type: Some(actual_result),
                        type_parameters: actual_type_parameters,
                        ..
                    },
                ) => (
                    expect_result,
                    expect_type_parameters,
                    actual_result,
                    actual_type_parameters,
                ),
                _ => return None,
            };
        let own = headers
            .syntax
            .type_parameters(expect_type_parameters)
            .iter()
            .zip(headers.syntax.type_parameters(actual_type_parameters))
            .map(|(expect, actual)| (expect.name, actual.name))
            .collect::<Vec<_>>();
        let type_parameters = positional_type_parameters(headers, pair.expect, pair.actual, &own)?;
        let scope = MatchScope {
            bindings,
            expect: headers.declarations.anchor(pair.expect)?.source,
            candidate: headers.declarations.anchor(pair.actual)?.source,
            type_parameters: TypeParameterScope::Declared,
        };
        Some(!type_shape_matches(
            headers,
            expect_result,
            actual_result,
            &type_parameters,
            aliases,
            scope,
        ))
    }

    fn callable_parameter_shapes_match(
        headers: &StreamedHeaderModule,
        expect: DeclarationId,
        candidate: DeclarationId,
        actualized_aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
        type_parameters: TypeParameterScope,
    ) -> bool {
        callable_shape_mismatch(
            headers,
            expect,
            candidate,
            actualized_aliases,
            bindings,
            type_parameters,
        )
        .is_ok()
    }

    fn property_shape_mismatch(
        headers: &StreamedHeaderModule,
        expect: DeclarationId,
        candidate: DeclarationId,
        actualized_aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
        type_parameters: TypeParameterScope,
    ) -> Result<(), ShapeMismatch> {
        let (Some(expect_source), Some(candidate_source)) = (
            headers
                .declarations
                .anchor(expect)
                .map(|anchor| anchor.source),
            headers
                .declarations
                .anchor(candidate)
                .map(|anchor| anchor.source),
        ) else {
            return Err(ShapeMismatch::Unmeasured);
        };
        let scope = MatchScope {
            bindings,
            expect: expect_source,
            candidate: candidate_source,
            type_parameters,
        };
        let (
            Some(HeaderDeclaration {
                kind:
                    HeaderDeclarationKind::Property {
                        receiver: expect_receiver,
                        context_parameters: expect_context,
                        type_parameters: expect_type_parameters,
                        mutable: expect_mutable,
                        bounds: expect_bounds,
                        ..
                    },
                ..
            }),
            Some(HeaderDeclaration {
                kind:
                    HeaderDeclarationKind::Property {
                        receiver: candidate_receiver,
                        context_parameters: candidate_context,
                        type_parameters: candidate_type_parameters,
                        mutable: candidate_mutable,
                        bounds: candidate_bounds,
                        ..
                    },
                ..
            }),
        ) = (
            headers.syntax.declaration(expect),
            headers.syntax.declaration(candidate),
        )
        else {
            return Err(ShapeMismatch::Unmeasured);
        };
        // A property the actual class declares itself that is a `val` or `var` otherwise is still
        // paired and reported on itself. An inherited `val` cannot answer an `expect` `var`; its
        // wording on the actual class is not measured yet.
        let owner_identity = |declaration: DeclarationId| {
            let owner = headers.declarations.anchor(declaration)?.owner;
            Some(owner.and_then(|owner| bindings.declaration_classifier(owner)))
        };
        let declared_by_actual_class = owner_identity(candidate)
            .zip(owner_identity(expect))
            .is_some_and(|(candidate, expect)| candidate == expect);
        if expect_mutable && !candidate_mutable && !declared_by_actual_class {
            return Err(ShapeMismatch::Unmeasured);
        }
        let expect_type_parameters = headers.syntax.type_parameters(expect_type_parameters);
        let candidate_type_parameters = headers.syntax.type_parameters(candidate_type_parameters);
        if expect_type_parameters.len() != candidate_type_parameters.len() {
            return Err(ShapeMismatch::Unmeasured);
        }
        let own = expect_type_parameters
            .iter()
            .zip(candidate_type_parameters)
            .map(|(expect, candidate)| (expect.name, candidate.name))
            .collect::<Vec<_>>();
        let Some(type_parameters) = positional_type_parameters(headers, expect, candidate, &own)
        else {
            return Err(ShapeMismatch::Unmeasured);
        };
        let bounds_match = type_parameter_bounds_match(
            headers,
            expect_bounds,
            candidate_bounds,
            &own,
            &type_parameters,
            actualized_aliases,
            scope,
        );
        let receiver_matches = match (expect_receiver, candidate_receiver) {
            (Some(expect), Some(candidate)) => type_shape_matches(
                headers,
                expect,
                candidate,
                &type_parameters,
                actualized_aliases,
                scope,
            ),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        };
        let expect_context = headers.syntax.parameters(expect_context);
        let candidate_context = headers.syntax.parameters(candidate_context);
        let inputs_match = receiver_matches
            && expect_context.len() == candidate_context.len()
            && expect_context
                .iter()
                .zip(candidate_context)
                .all(|(expect, candidate)| {
                    type_shape_matches(
                        headers,
                        expect.ty,
                        candidate.ty,
                        &type_parameters,
                        actualized_aliases,
                        scope,
                    )
                });
        ShapeMismatch::of(bounds_match, inputs_match)
    }

    fn property_input_shapes_match(
        headers: &StreamedHeaderModule,
        expect: DeclarationId,
        candidate: DeclarationId,
        actualized_aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
        type_parameters: TypeParameterScope,
    ) -> bool {
        property_shape_mismatch(
            headers,
            expect,
            candidate,
            actualized_aliases,
            bindings,
            type_parameters,
        )
        .is_ok()
    }

    /// The type parameters in scope from a declaration's OWNERS, outermost first.
    ///
    /// A member states its owner's type parameters by name, and the two sides of a pair may name
    /// theirs differently — `expect class A<B, C> { fun o(b: B): C }` against
    /// `actual class A<C, B> { actual fun o(b: C): B }` is one legal pair. They are matched by
    /// POSITION, exactly as a callable's own are, so the owner chain is collected here rather than
    /// each member's comparison starting from an empty scope.
    fn enclosing_type_parameters(
        headers: &StreamedHeaderModule,
        declaration: DeclarationId,
    ) -> Vec<LookupNameId> {
        let mut owners = Vec::new();
        let mut current = headers
            .declarations
            .anchor(declaration)
            .and_then(|anchor| anchor.owner);
        while let Some(owner) = current {
            owners.push(owner);
            current = headers
                .declarations
                .anchor(owner)
                .and_then(|anchor| anchor.owner);
        }
        owners
            .into_iter()
            .rev()
            .flat_map(|owner| {
                let parameters = match headers.syntax.declaration(owner).map(|value| value.kind) {
                    Some(HeaderDeclarationKind::Classifier {
                        type_parameters, ..
                    })
                    | Some(HeaderDeclarationKind::Callable {
                        type_parameters, ..
                    }) => type_parameters,
                    _ => return Vec::new(),
                };
                headers
                    .syntax
                    .type_parameters(parameters)
                    .iter()
                    .map(|parameter| parameter.name)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn positional_type_parameters(
        headers: &StreamedHeaderModule,
        expect: DeclarationId,
        candidate: DeclarationId,
        own: &[(LookupNameId, LookupNameId)],
    ) -> Option<Vec<(LookupNameId, LookupNameId)>> {
        let expect_owners = enclosing_type_parameters(headers, expect);
        let candidate_owners = enclosing_type_parameters(headers, candidate);
        if expect_owners.len() != candidate_owners.len() {
            return None;
        }
        Some(
            expect_owners
                .into_iter()
                .zip(candidate_owners)
                .chain(own.iter().copied())
                .collect(),
        )
    }

    /// Two positionally paired type parameters agree when their declared upper bounds do.
    ///
    /// A type parameter's spelling carries no meaning — the two declarations may name theirs
    /// differently — so its bounds are the whole of what it says about the values it admits. A
    /// receiver or parameter written as a type parameter is therefore only as compared as its
    /// bounds are, and without this two members that differ solely in an upper bound pair with
    /// each other while kotlinc rejects the implementation.
    ///
    /// Bounds are held per declaration and keyed by the parameter's own spelling, so an enclosing
    /// parameter of the same name cannot be confused for one of these. Each bound is compared as
    /// an ordinary type shape, which is what lets a bound naming another type parameter
    /// (`<A, B : A>`) match positionally too.
    fn type_parameter_bounds_match(
        headers: &StreamedHeaderModule,
        expect_bounds: HeaderTypeBoundRange,
        candidate_bounds: HeaderTypeBoundRange,
        own: &[(LookupNameId, LookupNameId)],
        type_parameters: &[(LookupNameId, LookupNameId)],
        actualized_aliases: &[ActualizedAlias],
        scope: MatchScope<'_>,
    ) -> bool {
        let expect_bounds = headers.syntax.bounds(expect_bounds);
        let candidate_bounds = headers.syntax.bounds(candidate_bounds);
        own.iter().all(|(expect_parameter, candidate_parameter)| {
            let expect: Vec<_> = expect_bounds
                .iter()
                .filter(|bound| bound.parameter == *expect_parameter)
                .map(|bound| bound.ty)
                .collect();
            let candidate: Vec<_> = candidate_bounds
                .iter()
                .filter(|bound| bound.parameter == *candidate_parameter)
                .map(|bound| bound.ty)
                .collect();
            expect.len() == candidate.len()
                && expect
                    .into_iter()
                    .zip(candidate)
                    .all(|(expect, candidate)| {
                        type_shape_matches(
                            headers,
                            expect,
                            candidate,
                            type_parameters,
                            actualized_aliases,
                            scope,
                        )
                    })
        })
    }

    /// A constructor pair, compared by the parameter types both declare.
    ///
    /// A constructor is its own header kind: it carries no receiver and no type parameters of its
    /// own — the classifier's are in scope — so its parameters are the whole of its input shape.
    fn constructor_shape_mismatch(
        headers: &StreamedHeaderModule,
        expect: DeclarationId,
        candidate: DeclarationId,
        actualized_aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
    ) -> Result<(), ShapeMismatch> {
        let (
            Some(HeaderDeclaration {
                kind:
                    HeaderDeclarationKind::Constructor {
                        parameters: expect_parameters,
                        ..
                    },
                ..
            }),
            Some(HeaderDeclaration {
                kind:
                    HeaderDeclarationKind::Constructor {
                        parameters: candidate_parameters,
                        ..
                    },
                ..
            }),
        ) = (
            headers.syntax.declaration(expect),
            headers.syntax.declaration(candidate),
        )
        else {
            return Err(ShapeMismatch::Unmeasured);
        };
        let (Some(expect_source), Some(candidate_source)) = (
            headers
                .declarations
                .anchor(expect)
                .map(|anchor| anchor.source),
            headers
                .declarations
                .anchor(candidate)
                .map(|anchor| anchor.source),
        ) else {
            return Err(ShapeMismatch::Unmeasured);
        };
        let scope = MatchScope {
            bindings,
            expect: expect_source,
            candidate: candidate_source,
            // A constructor declares no type parameters of its own — the classifier's are in
            // scope — so an own parameter can never shadow an enclosing one here.
            type_parameters: TypeParameterScope::Declared,
        };
        let Some(type_parameters) = positional_type_parameters(headers, expect, candidate, &[])
        else {
            return Err(ShapeMismatch::Unmeasured);
        };
        let expect_parameters = headers.syntax.parameters(expect_parameters);
        let candidate_parameters = headers.syntax.parameters(candidate_parameters);
        let actual = ActualParameterCount {
            count: candidate_parameters.len(),
            annotation_constructor: annotation_constructor(headers, candidate),
            every_parameter_defaulted: candidate_parameters
                .iter()
                .all(|parameter| parameter.flags.has_default()),
        };
        let expect_annotation = annotation_constructor(headers, expect);
        if !value_parameter_counts_compatible(expect_parameters.len(), expect_annotation, actual) {
            return Err(ShapeMismatch::ValueParameterCount);
        }
        let types_match = constructor_parameters_match(
            expect_parameters,
            expect_annotation,
            actual,
            |index, expect| {
                let candidate = &candidate_parameters[index];
                Some(
                    expect.flags.is_vararg() == candidate.flags.is_vararg()
                        && type_shape_matches(
                            headers,
                            expect.ty,
                            candidate.ty,
                            &type_parameters,
                            actualized_aliases,
                            scope,
                        ),
                )
            },
        )
        .expect("two compact source constructors have comparable parameter shapes");
        if types_match {
            Ok(())
        } else {
            Err(ShapeMismatch::ParameterTypes)
        }
    }

    fn constructor_parameter_shapes_match(
        headers: &StreamedHeaderModule,
        expect: DeclarationId,
        candidate: DeclarationId,
        actualized_aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
    ) -> bool {
        constructor_shape_mismatch(headers, expect, candidate, actualized_aliases, bindings).is_ok()
    }

    /// The one candidate that answers for `expect`, or none.
    ///
    /// Every kind answers here. A callable and a property are decided by their INPUT shapes, read
    /// as classifier identities; the kinds that declare no inputs — a classifier, a type alias, an
    /// accessor, an enum entry — are decided by the coarse key that bucketed them, which is their
    /// whole identity under one owner. There is no lone-candidate fallback: accepting a single
    /// coarse candidate paired declarations whose shapes had already been compared and rejected.
    fn select_actual(
        headers: &StreamedHeaderModule,
        expect: &DeclarationStub,
        candidates: &[DeclarationId],
        actualized_aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
        type_parameters: TypeParameterScope,
    ) -> Option<DeclarationId> {
        let matching = candidates
            .iter()
            .copied()
            .filter(|candidate| match expect.kind {
                DeclarationKind::Function => callable_parameter_shapes_match(
                    headers,
                    expect.id,
                    *candidate,
                    actualized_aliases,
                    bindings,
                    type_parameters,
                ),
                DeclarationKind::Constructor => constructor_parameter_shapes_match(
                    headers,
                    expect.id,
                    *candidate,
                    actualized_aliases,
                    bindings,
                ),
                DeclarationKind::Property => property_input_shapes_match(
                    headers,
                    expect.id,
                    *candidate,
                    actualized_aliases,
                    bindings,
                    type_parameters,
                ),
                DeclarationKind::Classifier => classifier_type_parameters::type_parameter_mismatch(
                    headers, bindings, expect.id, *candidate,
                )
                .is_ok(),
                DeclarationKind::TypeAlias
                | DeclarationKind::Accessor
                | DeclarationKind::Initializer
                | DeclarationKind::EnumEntry => true,
            })
            .collect::<Vec<_>>();
        (matching.len() == 1).then(|| matching[0])
    }

    /// Whether `nearer`, a member of a classifier or of a nearer supertype, overrides `inherited`:
    /// the same kind with the same complete input signature. Type parameters pair positionally,
    /// because an override may name its own differently.
    fn overrides(
        headers: &StreamedHeaderModule,
        nearer: DeclarationId,
        inherited: DeclarationId,
        actualized_aliases: &[ActualizedAlias],
        bindings: &ActualizationTypeBindings,
    ) -> bool {
        let kind = |id: DeclarationId| {
            headers
                .stubs
                .iter()
                .find(|stub| stub.id == id)
                .map(|stub| stub.kind)
        };
        match (kind(nearer), kind(inherited)) {
            (Some(DeclarationKind::Function), Some(DeclarationKind::Function)) => {
                callable_parameter_shapes_match(
                    headers,
                    nearer,
                    inherited,
                    actualized_aliases,
                    bindings,
                    TypeParameterScope::Positional,
                )
            }
            (Some(DeclarationKind::Property), Some(DeclarationKind::Property)) => {
                property_input_shapes_match(
                    headers,
                    nearer,
                    inherited,
                    actualized_aliases,
                    bindings,
                    TypeParameterScope::Positional,
                )
            }
            _ => false,
        }
    }

    fn path(headers: &StreamedHeaderModule, range: LookupNameRange, separator: &str) -> String {
        headers
            .scopes
            .path(range)
            .iter()
            .filter_map(|name| headers.lookup_names.get(*name))
            .collect::<Vec<_>>()
            .join(separator)
    }

    fn key(headers: &StreamedHeaderModule, stub: &DeclarationStub) -> Option<Key> {
        let anchor = headers.declarations.anchor(stub.id)?;
        if anchor.owner.is_some() {
            return None;
        }
        let scope = headers.scopes.file(stub.source)?;
        let package = path(headers, scope.package, ".");
        let name = headers.lookup_names.get(stub.lookup_name?)?.to_string();
        let declaration = headers.syntax.declaration(stub.id);
        let (kind, has_receiver, arity) = match (stub.kind, declaration.map(|value| value.kind)) {
            (
                DeclarationKind::Function,
                Some(HeaderDeclarationKind::Callable {
                    receiver,
                    parameters,
                    ..
                }),
            ) => (
                0,
                receiver.is_some(),
                headers.syntax.parameters(parameters).len(),
            ),
            (DeclarationKind::Classifier, Some(HeaderDeclarationKind::Classifier { .. }))
            | (DeclarationKind::TypeAlias, Some(HeaderDeclarationKind::TypeAlias { .. })) => {
                (1, false, 0)
            }
            (DeclarationKind::Property, Some(HeaderDeclarationKind::Property { receiver, .. })) => {
                (2, receiver.is_some(), 0)
            }
            (DeclarationKind::Constructor, _)
            | (DeclarationKind::Accessor, _)
            | (DeclarationKind::Initializer, _)
            | (DeclarationKind::EnumEntry, _)
            | (DeclarationKind::Function, _)
            | (DeclarationKind::Property, _)
            | (DeclarationKind::Classifier, _)
            | (DeclarationKind::TypeAlias, _) => return None,
        };
        Some((package, kind, name, has_receiver, arity))
    }

    let mut actuals = crate::fx_hash::HashMap::<Key, Vec<DeclarationId>>::default();
    for stub in headers
        .stubs
        .iter()
        .filter(|stub| !stub.flags.has(DeclarationFlags::EXPECT))
    {
        if let Some(key) = key(headers, stub) {
            actuals.entry(key).or_default().push(stub.id);
        }
    }
    let mut incompatible = crate::fx_hash::HashSet::default();
    let mut unactualized_members: Vec<UnactualizedMembers> = Vec::new();
    let mut alias_callables = crate::fx_hash::HashMap::default();
    let mut incompatible_members = crate::fx_hash::HashMap::default();
    let mut incompatible_actuals = Vec::new();
    let mut ambiguous_expects: Vec<AmbiguousExpect> = Vec::new();
    // Classifier pairs that disagree only in their type-parameter count. They are never
    // actualized, but the reference compiler still compares their nested classifiers.
    let mut incompatible_classifier_pairs = Vec::new();
    let mut select_top_level = |stub: &DeclarationStub, aliases: &[ActualizedAlias]| {
        let candidates = actuals.get(&key(headers, stub)?)?;
        let actual = select_actual(
            headers,
            stub,
            candidates,
            aliases,
            bindings,
            TypeParameterScope::Declared,
        );
        if actual.is_none() {
            incompatible.insert(stub.id);
            record_incompatible_actuals(
                headers,
                stub,
                candidates,
                aliases,
                bindings,
                &mut incompatible_actuals,
            );
            if let Some(counterpart) = classifier_type_parameters::incompatible_counterpart(
                headers, bindings, stub.id, candidates,
            ) {
                incompatible_classifier_pairs.push(ActualizedDeclarationPair {
                    expect: stub.id,
                    actual: counterpart,
                });
            }
        }
        actual.map(|actual| ActualizedDeclarationPair {
            expect: stub.id,
            actual,
        })
    };
    let mut pairs = headers
        .stubs
        .iter()
        .filter(|stub| {
            stub.flags.has(DeclarationFlags::EXPECT) && stub.kind == DeclarationKind::Classifier
        })
        .filter_map(|stub| select_top_level(stub, &[]))
        .collect::<Vec<_>>();
    let actualized_aliases = pairs
        .iter()
        .filter_map(|pair| {
            // The classifier the alias answers for, by identity: `Carried` in `plib` and `Carried`
            // in another package are two classifiers, and only one of them has been actualized.
            let name = bindings.declaration_classifier(pair.expect)?;
            let HeaderDeclarationKind::TypeAlias { target, .. } =
                headers.syntax.declaration(pair.actual)?.kind
            else {
                return None;
            };
            let source = headers.declarations.anchor(pair.actual)?.source;
            Some((name, target, source))
        })
        .collect::<Vec<_>>();
    pairs.extend(
        headers
            .stubs
            .iter()
            .filter(|stub| {
                stub.flags.has(DeclarationFlags::EXPECT) && stub.kind != DeclarationKind::Classifier
            })
            .filter_map(|stub| select_top_level(stub, &actualized_aliases)),
    );
    let mut incompatible_pairs = incompatible_classifier_pairs;
    pairs.extend(incompatible_pairs.iter().copied());

    /// What a member extension's RECEIVER contributes to the coarse child key.
    #[derive(Clone, Debug, Eq, Hash, PartialEq)]
    enum ReceiverKey {
        /// The member declares no receiver.
        Absent,
        /// The classifier the receiver names, after following an actualized alias to whatever it
        /// now stands for.
        Classifier(crate::types::TypeName),
        /// A receiver that names no classifier — a function type. The coarse key records only the
        /// semantic category; `select_actual` compares its complete type shape.
        Structural,
        /// A receiver written as a classifier path that the scope binds to NO classifier.
        ///
        /// The predicate is exactly that and no more. A type PARAMETER is the case this exists
        /// for — `actual val <S> S.p: S` declares its own `S`, shadowing its owner's, and no scope
        /// has a classifier for it — but an unresolved or ambiguous spelling reaches the same
        /// arm. Those are told apart by the comparison, not by the key: a shape match demands a
        /// binding on BOTH sides, so two unresolved receivers never pair, while two type
        /// parameters match positionally and by their declared bounds.
        ///
        /// Refusing to key such a member at all left `expect val <S> S.p: S` and the `actual`
        /// written exactly like it pairing with nothing, and the implementation reported as
        /// actualizing nothing. The coarse key records the category; `select_actual` compares the
        /// complete type shape, which is what tells two of them apart.
        Unbound,
    }

    fn child_key(
        headers: &StreamedHeaderModule,
        stub: &DeclarationStub,
        bindings: &ActualizationTypeBindings,
        actualized_aliases: &[ActualizedAlias],
    ) -> Option<(DeclarationKind, String, ReceiverKey, usize)> {
        // A nested classifier's lookup path runs through its owner (`Outer.Nested`), and an owner
        // an `actual typealias` stands for is spelled differently on the two sides (`Outer`,
        // `OuterImpl`). Within one owner's children a classifier is identified by its own
        // declared name.
        let name = if stub.kind == DeclarationKind::Classifier {
            headers.classifier_source_spelling(stub.id)?
        } else {
            stub.lookup_name
                .and_then(|name| headers.lookup_names.get(name))
                .unwrap_or_default()
        }
        .to_string();
        // The receiver a member extension declares, as the CLASSIFIER it identifies. The two sides
        // of a pair may write it differently — one imports it, the other qualifies it, and an
        // `expect class` actualized by a `typealias` is written as the alias's target on the
        // platform side — so the key is the identity, after following an actualized alias to the
        // classifier it now stands for.
        // `None` means the receiver has no header type at all, so the member cannot be keyed and
        // pairs with nothing. A receiver the scope binds to no classifier is NOT that case: it
        // keys as `Unbound` and is told apart by its complete type shape.
        let receiver_identity = |receiver: Option<HeaderTypeId>| -> Option<ReceiverKey> {
            let Some(receiver) = receiver else {
                return Some(ReceiverKey::Absent);
            };
            let ty = headers.syntax.ty(receiver)?;
            if !matches!(ty.kind, HeaderTypeKind::Classifier { .. }) {
                return Some(ReceiverKey::Structural);
            };
            let Some(identity) = bindings.type_classifier(stub.source, receiver) else {
                return Some(ReceiverKey::Unbound);
            };
            for (name, target, source) in actualized_aliases {
                if *name != identity {
                    continue;
                }
                return bindings
                    .type_classifier(*source, *target)
                    .map(ReceiverKey::Classifier);
            }
            Some(ReceiverKey::Classifier(identity))
        };
        let declaration = headers.syntax.declaration(stub.id);
        let (receiver, arity) = match declaration.map(|value| value.kind) {
            Some(HeaderDeclarationKind::Callable {
                receiver,
                parameters,
                ..
            }) => (
                receiver_identity(receiver)?,
                headers.syntax.parameters(parameters).len(),
            ),
            // Constructors share one bucket: an annotation constructor's parameter count need not
            // equal its `expect` one's, and `select_actual` compares the complete parameter list.
            Some(HeaderDeclarationKind::Constructor { .. }) => (ReceiverKey::Absent, 0),
            Some(HeaderDeclarationKind::Property { receiver, .. }) => {
                (receiver_identity(receiver)?, 0)
            }
            Some(HeaderDeclarationKind::Classifier { .. })
            | Some(HeaderDeclarationKind::TypeAlias { .. })
            | None => (ReceiverKey::Absent, 0),
        };
        Some((stub.kind, name, receiver, arity))
    }

    let mut next = 0;
    while next < pairs.len() {
        let pair = pairs[next];
        next += 1;
        // The members of a classifier that is not its `expect`'s counterpart are not compared with
        // it; its nested classifiers still are.
        let incompatible_owner = incompatible_pairs.contains(&pair);
        let expect_children = headers.stubs.iter().filter(|stub| {
            (!incompatible_owner || stub.kind == DeclarationKind::Classifier)
                && headers
                    .declarations
                    .anchor(stub.id)
                    .is_some_and(|anchor| anchor.owner == Some(pair.expect))
        });
        let mut actual_children = crate::fx_hash::HashMap::<
            (DeclarationKind, String, ReceiverKey, usize),
            Vec<DeclarationId>,
        >::default();
        // The actual classifier's member scope: what it declares, then what it inherits. kotlinc
        // matches an `expect` member against that whole scope, so a member the actual class
        // inherits from a (non-expect) supertype actualizes it as a fake override. A nearer
        // member hides an inherited one only when it overrides it, with the same complete
        // signature; a different overload under the same coarse key stays in the scope.
        for (depth, owner) in actual_member_owners(headers, bindings, pair.actual)
            .into_iter()
            .enumerate()
        {
            let mut owner_children = crate::fx_hash::HashMap::<_, Vec<DeclarationId>>::default();
            for child in headers.stubs.iter().filter(|stub| {
                headers
                    .declarations
                    .anchor(stub.id)
                    .is_some_and(|anchor| anchor.owner == Some(owner))
                    && (depth == 0
                        || (matches!(
                            stub.kind,
                            DeclarationKind::Function | DeclarationKind::Property
                        ) && stub.visibility != crate::types::Visibility::Private))
            }) {
                if let Some(key) = child_key(headers, child, bindings, &actualized_aliases) {
                    owner_children.entry(key).or_default().push(child.id);
                }
            }
            for (key, children) in owner_children {
                let visible = actual_children.entry(key).or_default();
                let inherited = children
                    .into_iter()
                    .filter(|child| {
                        !visible.iter().any(|nearer| {
                            overrides(headers, *nearer, *child, &actualized_aliases, bindings)
                        })
                    })
                    .collect::<Vec<_>>();
                visible.extend(inherited);
            }
        }
        // An `actual typealias` answers from its target's member scope. For a dependency class
        // that is what the provider publishes, which is not everything the class declares: a
        // dependency's `internal` members are not published, and the members the compiler
        // generates for a class of its kind (`equals`/`hashCode`/`toString` of a data or value
        // class) are members every such class has. Neither is evidence that the class lacks the
        // member, so neither is owed, and an alias whose scope was not published owes nothing.
        let alias_owners = actual_member_owners(headers, bindings, pair.actual)
            .into_iter()
            .filter(|owner| {
                headers
                    .stub(*owner)
                    .is_some_and(|stub| stub.kind == DeclarationKind::TypeAlias)
            })
            .collect::<Vec<_>>();
        let dependency_alias_target = !alias_owners.is_empty();
        let unpublished_scope = alias_owners
            .iter()
            .any(|alias| !bindings.dependency_scopes.contains(alias));
        // The record states functions, properties and constructors; an enum entry or a nested
        // classifier of a dependency target is not in it, so its absence proves nothing.
        // An enum class's and an object's constructors are private to it, so kotlinc does not
        // match them: an implementation owes neither.
        let constructs_itself = headers.stub(pair.expect).is_some_and(|stub| {
            stub.flags.has(DeclarationFlags::ENUM) || stub.flags.has(DeclarationFlags::SINGLETON)
        });
        let owes = |child: &DeclarationStub| {
            !(unpublished_scope
                || child.kind == DeclarationKind::Constructor && constructs_itself
                || dependency_alias_target
                    && (child
                        .flags
                        .has(crate::fir::DeclarationFlags::GENERATED_STRUCTURAL_MEMBER)
                        || child
                            .flags
                            .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
                        || child.visibility == crate::types::Visibility::Internal
                        || !matches!(
                            child.kind,
                            DeclarationKind::Function
                                | DeclarationKind::Property
                                | DeclarationKind::Constructor
                        )))
        };
        let mut owed = Vec::new();
        for child in expect_children {
            let Some(key) = child_key(headers, child, bindings, &actualized_aliases) else {
                continue;
            };
            // A source member nearer than a dependency supertype hides an inherited one only when
            // it implements the `expect` member itself, so the dependency candidates are
            // consulted whenever no source member does, not only when no source bucket exists.
            // An alias's dependency target proves a member missing only from evidence the record
            // states in full: a candidate it cannot compare, or one the resolver could not
            // project, leaves the member unproven rather than owed.
            let dependency_scope = || {
                actual_member_owners(headers, bindings, pair.actual)
                    .into_iter()
                    .filter_map(|owner| bindings.inherited_dependency_members.get(&owner))
                    .flatten()
            };
            let mut discharged_by_dependency = || match dependency_members::implementations(
                headers,
                bindings,
                &actualized_aliases,
                child,
                &key.1,
                dependency_scope(),
            ) {
                dependency_members::Discharge::Implemented(member) => {
                    if dependency_alias_target {
                        if let Some(target) = member.actual_target {
                            alias_callables.insert(child.id, target);
                        }
                    }
                    true
                }
                dependency_members::Discharge::Ambiguous => {
                    ambiguous_expects.push(AmbiguousExpect {
                        expect: child.id,
                        actual: pair.actual,
                    });
                    true
                }
                dependency_members::Discharge::Unprovable => dependency_alias_target,
                dependency_members::Discharge::Owed => {
                    dependency_alias_target
                        && alias_owners
                            .iter()
                            .any(|alias| bindings.unprojected_member(*alias, child.kind, &key.1))
                }
            };
            let owed_member = || OwedMember {
                declaration: child.id,
                candidates: dependency_members::incompatible_candidates(
                    headers,
                    bindings,
                    &actualized_aliases,
                    child,
                    &key.1,
                    dependency_scope(),
                    alias_owners
                        .iter()
                        .any(|alias| bindings.unprojected_member(*alias, child.kind, &key.1)),
                ),
            };
            // A member of an alias's dependency target that overrides a source member inherited
            // through its supertypes hides it: the target's own declaration is the one in scope.
            let visible_candidates = actual_children.get(&key).map(|candidates| {
                candidates
                    .iter()
                    .copied()
                    .filter(|candidate| {
                        !(dependency_alias_target
                            && headers.stub(*candidate).is_some_and(|stub| {
                                dependency_members::hides(
                                    headers,
                                    bindings,
                                    &actualized_aliases,
                                    stub,
                                    &key.1,
                                    dependency_scope(),
                                )
                            }))
                    })
                    .collect::<Vec<_>>()
            });
            let Some(candidates) = visible_candidates.as_ref().filter(|c| !c.is_empty()) else {
                if !discharged_by_dependency() && owes(child) {
                    owed.push(owed_member());
                }
                continue;
            };
            // The child key is deliberately coarse — kind, name, receiver and arity — so members
            // that differ only in a parameter's TYPE tie on it. `select_actual` is the same
            // comparison the top-level matcher already makes, and it is what tells
            // `actual fun foo(a: String)` from `actual fun foo(a: Any)` beside it. Giving up on a
            // tie leaves BOTH members unpaired, which reads downstream as two members that
            // actualized nothing.
            let Some(actual) = select_actual(
                headers,
                child,
                candidates,
                &actualized_aliases,
                bindings,
                TypeParameterScope::Declared,
            ) else {
                if child.kind == DeclarationKind::Classifier {
                    // A nested classifier is its own declaration: it is reported on its own
                    // implementation, and its owner owes nothing for it.
                    record_incompatible_actuals(
                        headers,
                        child,
                        candidates,
                        &actualized_aliases,
                        bindings,
                        &mut incompatible_actuals,
                    );
                    if let Some(counterpart) = classifier_type_parameters::incompatible_counterpart(
                        headers, bindings, child.id, candidates,
                    ) {
                        let nested = ActualizedDeclarationPair {
                            expect: child.id,
                            actual: counterpart,
                        };
                        if !pairs.contains(&nested) {
                            incompatible_pairs.push(nested);
                            pairs.push(nested);
                        }
                    }
                    continue;
                }
                // A candidate carried the member's key and lost on its shape. Ask the same
                // comparison again without requiring the two to SPELL their type parameters
                // alike: if one answers now, the declarations are each other's counterparts and
                // the rename is the whole of the disagreement, which is what the reference
                // compiler reports on the implementation. Anything else is a member the owner
                // still owes, reported on the owner below.
                if let Some(renamed) = select_actual(
                    headers,
                    child,
                    candidates,
                    &actualized_aliases,
                    bindings,
                    TypeParameterScope::Positional,
                ) {
                    incompatible_members.insert(renamed, child.id);
                } else if !discharged_by_dependency() && owes(child) {
                    record_incompatible_actuals(
                        headers,
                        child,
                        candidates,
                        &actualized_aliases,
                        bindings,
                        &mut incompatible_actuals,
                    );
                    owed.push(owed_member());
                }
                continue;
            };
            let pair = ActualizedDeclarationPair {
                expect: child.id,
                actual,
            };
            if !pairs.contains(&pair) {
                pairs.push(pair);
            }
        }
        if !owed.is_empty() {
            unactualized_members.push(UnactualizedMembers {
                expect: pair.expect,
                classifier: pair.actual,
                expected: owed,
            });
        }
    }
    // An implementation that did not write `actual` is named for that, whatever its type
    // parameters: the reference compiler does not compare it with the `expect` it was written for.
    let unmarked = declaration_pairs::unmarked_actuals(headers, &pairs);
    pairs.retain(|pair| !incompatible_pairs.contains(pair));
    let incompatible_classifiers = incompatible_pairs;
    let expect_classifier_headers = incompatible_classifiers
        .iter()
        .filter_map(|pair| {
            Some((
                pair.expect,
                expect_classifier_header::render(headers, bindings, pair.expect)?,
            ))
        })
        .collect();
    // A common reference needs the expect classifier's declared supertypes if the actual
    // declaration reaches them through a different graph. Use the same checked type-shape
    // comparison as member pairing, since an equal qualified name alone loses type arguments.
    let distinct_supertype_views = pairs.iter().filter_map(|pair| {
        let expect_anchor = headers.declarations.anchor(pair.expect)?;
        let actual_anchor = headers.declarations.anchor(pair.actual)?;
        let HeaderDeclarationKind::Classifier {
            type_parameters: expected_parameters,
            supertypes: expected,
            base: expected_base,
            ..
        } = headers.syntax.declaration(pair.expect)?.kind
        else {
            return None;
        };
        let expected = || {
            expected_base
                .into_iter()
                .chain(headers.syntax.type_operands(expected).iter().copied())
        };
        expected().next()?;
        let HeaderDeclarationKind::Classifier {
            type_parameters: actual_parameters,
            supertypes: actual,
            base: actual_base,
            ..
        } = headers.syntax.declaration(pair.actual)?.kind
        else {
            return None;
        };
        let own = headers
            .syntax
            .type_parameters(expected_parameters)
            .iter()
            .zip(headers.syntax.type_parameters(actual_parameters))
            .map(|(expected, actual)| (expected.name, actual.name))
            .collect::<Vec<_>>();
        let parameters = positional_type_parameters(headers, pair.expect, pair.actual, &own)?;
        let scope = MatchScope {
            bindings,
            expect: expect_anchor.source,
            candidate: actual_anchor.source,
            type_parameters: TypeParameterScope::Positional,
        };
        let difference = expected().any(|expected| {
            !actual_base
                .into_iter()
                .chain(headers.syntax.type_operands(actual).iter().copied())
                .any(|actual| {
                    type_shape_matches(headers, expected, actual, &parameters, &[], scope)
                })
        });
        difference.then(|| {
            std::iter::successors(Some(pair.expect), |&declaration| {
                headers.declarations.anchor(declaration)?.owner
            })
            .last()
            .expect("a classifier pair has an expect root")
        })
    });
    let weak_incompatibilities = pairs
        .iter()
        .filter_map(|&pair| {
            let reasons =
                weak_incompatibility_reasons(headers, bindings, &actualized_aliases, pair, None);
            (!reasons.is_empty()).then_some((
                pair.actual,
                WeakIncompatibilities {
                    expect: pair.expect,
                    reasons,
                },
            ))
        })
        .collect();
    let mut inherited_weak_incompatibilities = crate::fx_hash::HashMap::default();
    let mut inherited_incompatible_members = crate::fx_hash::HashMap::default();
    for &pair in &pairs {
        let Some(expect_class_stub) = headers.stub(pair.expect) else {
            continue;
        };
        let Some(actual_class_stub) = headers.stub(pair.actual) else {
            continue;
        };
        if expect_class_stub.kind != DeclarationKind::Classifier
            || actual_class_stub.kind != DeclarationKind::Classifier
            || !actual_class_stub.flags.has(DeclarationFlags::ACTUAL)
        {
            continue;
        }
        let mut direct_actual_members = crate::fx_hash::HashMap::<_, Vec<DeclarationId>>::default();
        for child in headers.stubs.iter().filter(|stub| {
            headers
                .declarations
                .anchor(stub.id)
                .is_some_and(|anchor| anchor.owner == Some(pair.actual))
                && matches!(
                    stub.kind,
                    DeclarationKind::Function | DeclarationKind::Property
                )
                && !stub.flags.has(DeclarationFlags::ACTUAL)
        }) {
            if let Some(key) = child_key(headers, child, bindings, &actualized_aliases) {
                direct_actual_members.entry(key).or_default().push(child.id);
            }
        }
        if direct_actual_members.is_empty() {
            continue;
        }
        let expect_owners = expect_member_owners(headers, bindings, pair.expect);
        if expect_owners.len() <= 1 {
            continue;
        }
        let mut visible_expect = crate::fx_hash::HashMap::<_, Vec<DeclarationId>>::default();
        let mut inherited_expect = Vec::new();
        for (depth, owner) in expect_owners.into_iter().enumerate() {
            let mut owner_children = crate::fx_hash::HashMap::<_, Vec<&DeclarationStub>>::default();
            for child in headers.stubs.iter().filter(|stub| {
                headers
                    .declarations
                    .anchor(stub.id)
                    .is_some_and(|anchor| anchor.owner == Some(owner))
                    && matches!(
                        stub.kind,
                        DeclarationKind::Function | DeclarationKind::Property
                    )
                    && (depth == 0 || stub.visibility != crate::types::Visibility::Private)
            }) {
                if let Some(key) = child_key(headers, child, bindings, &actualized_aliases) {
                    owner_children.entry(key).or_default().push(child);
                }
            }
            for (key, children) in owner_children {
                let visible = visible_expect.entry(key).or_default();
                let non_overridden = children
                    .into_iter()
                    .filter(|child| {
                        !visible.iter().any(|nearer| {
                            overrides(headers, *nearer, child.id, &actualized_aliases, bindings)
                        })
                    })
                    .collect::<Vec<_>>();
                for child in non_overridden {
                    visible.push(child.id);
                    if depth > 0 {
                        inherited_expect.push(child);
                    }
                }
            }
        }
        let expect_owner_is_final = Some(classifier_is_final(expect_class_stub));
        for child in inherited_expect {
            let Some(key) = child_key(headers, child, bindings, &actualized_aliases) else {
                continue;
            };
            let Some(candidates) = direct_actual_members.get(&key) else {
                continue;
            };
            if let Some(actual) = select_actual(
                headers,
                child,
                candidates,
                &actualized_aliases,
                bindings,
                TypeParameterScope::Declared,
            ) {
                let member_pair = ActualizedDeclarationPair {
                    expect: child.id,
                    actual,
                };
                let reasons = weak_incompatibility_reasons(
                    headers,
                    bindings,
                    &actualized_aliases,
                    member_pair,
                    expect_owner_is_final,
                );
                if !reasons.is_empty() {
                    inherited_weak_incompatibilities.insert(
                        actual,
                        WeakIncompatibilities {
                            expect: child.id,
                            reasons,
                        },
                    );
                }
            } else if let Some(renamed) = select_actual(
                headers,
                child,
                candidates,
                &actualized_aliases,
                bindings,
                TypeParameterScope::Positional,
            ) {
                inherited_incompatible_members.insert(renamed, child.id);
            }
        }
    }
    let mut lexical_classifiers = declaration_pairs::with_nominal_aliases(
        headers,
        bindings,
        &pairs,
        actualized_aliases.iter().map(|(name, ..)| *name),
    );
    lexical_classifiers.extend(declaration_pairs::with_inherited_actual_members(
        headers, &pairs,
    ));
    lexical_classifiers.extend(distinct_supertype_views);
    Actualization {
        lexical_classifiers,
        pairs,
        alias_callables,
        incompatible_classifiers,
        mismatches: ExpectActualMismatches {
            unmarked,
            incompatible,
            unactualized_members,
            incompatible_members,
            incompatible_actuals,
            expect_classifier_headers,
            ambiguous_expects,
            weak_incompatibilities,
            inherited_weak_incompatibilities,
            inherited_incompatible_members,
        },
    }
}

impl super::StreamedHeaderModule {
    /// Remove declaration subtrees selected out of the module before signature extraction. Stable
    /// anchors remain interned, but no excluded header can contribute lookup candidates,
    /// constraints, or ordinary body-unit work. This is used by expect/actual actualization after compact
    /// matching has selected an actual declaration and before ordinary signature resolution runs.
    pub fn exclude_declaration_subtrees(&mut self, roots: &crate::fx_hash::HashSet<DeclarationId>) {
        fn is_excluded(
            declarations: &DeclarationIds,
            roots: &crate::fx_hash::HashSet<DeclarationId>,
            declaration: DeclarationId,
        ) -> bool {
            let mut current = Some(declaration);
            let mut remaining = declarations.len().saturating_add(1);
            while let Some(candidate) = current {
                if roots.contains(&candidate) {
                    return true;
                }
                if remaining == 0 {
                    panic!("stable declaration ownership graph contains a cycle");
                }
                remaining -= 1;
                current = declarations
                    .anchor(candidate)
                    .and_then(|anchor| anchor.owner);
            }
            false
        }

        let excluded = self
            .stubs
            .iter()
            .filter(|stub| is_excluded(&self.declarations, roots, stub.id))
            .map(|stub| stub.id)
            .collect::<Vec<_>>();
        self.excluded.extend(excluded);
        self.stubs.retain(|stub| !self.excluded.contains(&stub.id));
        self.reindex_stubs();
        // `source_declarations` is positional with the transient parser's `File::decls` array.
        // Keep excluded identities in that positional map; consumers cross-check `stubs`, where
        // exclusion is authoritative. Removing an element here would shift every later source
        // declaration onto the preceding parser sibling during compact signature publication.
    }

    pub(crate) fn declaration_was_excluded(&self, declaration: DeclarationId) -> bool {
        self.excluded.contains(&declaration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::DiagSink;
    use crate::source::SourceInput;

    /// Build the compact inventory for a set of `(stem, text)` sources.
    fn headers(sources: &[(&str, &str)]) -> StreamedHeaderModule {
        let inputs = sources
            .iter()
            .map(|(stem, text)| SourceInput::kotlin(text).with_file_stem(stem))
            .collect::<Vec<_>>();
        let mut diagnostics = DiagSink::new();
        let files = sources
            .iter()
            .map(|(_, text)| {
                crate::frontend::parse_source_with_detected_features(text, &mut diagnostics)
            })
            .collect::<Vec<_>>();
        assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
        super::super::inventory_parsed_source_headers(&inputs, &files)
    }

    fn resolve(
        headers: &StreamedHeaderModule,
        source: SourceFileId,
        segments: &[&str],
    ) -> Option<crate::types::TypeName> {
        crate::resolve::resolve_actualization_classifier_for_test(
            headers,
            source,
            &segments.join("."),
        )
    }

    /// The scope a file writes a classifier in decides which classifier it is, and every form the
    /// parser records is read: an explicit import, an import ALIAS, the file's own package, a
    /// fully-qualified spelling, and a wildcard import.
    #[test]
    fn every_import_form_names_the_classifier_it_brings_into_scope() {
        let headers = headers(&[
            ("Model", "package plib.model\n\nclass Tally\n"),
            ("Own", "package plib\n\nclass Ledger\n"),
            (
                "Uses",
                "package plib\n\
                 \n\
                 import plib.model.Tally\n\
                 import plib.model.Tally as Renamed\n\
                 \n\
                 fun explicit(value: Tally) {}\n",
            ),
            (
                "Wildcard",
                "package plib\n\
                 \n\
                 import plib.model.*\n\
                 \n\
                 fun starred(value: Tally) {}\n",
            ),
        ]);
        let uses = SourceFileId::from_raw(2);
        let wildcard = SourceFileId::from_raw(3);
        let tally = crate::types::type_name("plib/model/Tally");
        assert_eq!(
            resolve(&headers, uses, &["Tally"]),
            Some(tally),
            "an explicit import names the classifier its path ends at"
        );
        assert_eq!(
            resolve(&headers, uses, &["Renamed"]),
            Some(tally),
            "an alias renames the classifier, not its identity"
        );
        assert_eq!(
            resolve(&headers, uses, &["plib", "model", "Tally"]),
            Some(tally),
            "a fully-qualified spelling names the same classifier"
        );
        assert_eq!(
            resolve(&headers, uses, &["Ledger"]),
            Some(crate::types::type_name("plib/Ledger")),
            "the file's own package supplies what it declares"
        );
        assert_eq!(
            resolve(&headers, wildcard, &["Tally"]),
            Some(tally),
            "a wildcard import supplies the classifier it brings into scope"
        );
    }

    /// TWO wildcard imports that could each supply one simple name say nothing about which
    /// classifier is meant, so the path names none and pairs with nothing. Answering with the
    /// first match would pair declarations that name DIFFERENT classifiers.
    #[test]
    fn a_simple_name_two_wildcards_could_supply_names_no_classifier() {
        let headers = headers(&[
            ("Left", "package plib.left\n\nclass Tally\n"),
            ("Right", "package plib.right\n\nclass Tally\n"),
            (
                "Both",
                "package plib\n\
                 \n\
                 import plib.left.*\n\
                 import plib.right.*\n\
                 \n\
                 fun takes(value: Tally) {}\n",
            ),
            (
                "One",
                "package plib\n\
                 \n\
                 import plib.left.*\n\
                 \n\
                 fun takes(value: Tally) {}\n",
            ),
        ]);
        assert_eq!(
            resolve(&headers, SourceFileId::from_raw(2), &["Tally"]),
            None,
            "two wildcards could each supply it, so the file has named no classifier"
        );
        assert_eq!(
            resolve(&headers, SourceFileId::from_raw(3), &["Tally"]),
            Some(crate::types::type_name("plib/left/Tally")),
            "one wildcard says exactly which, so it resolves"
        );
    }

    /// Two EXPLICIT imports claiming one simple name say nothing about which classifier is meant
    /// either — the same rule two wildcards take. Importing one classifier twice is a repetition
    /// rather than a choice, and so is wildcard-importing one package twice.
    #[test]
    fn a_name_two_imports_claim_names_no_classifier_and_a_repeat_is_not_a_choice() {
        let headers = headers(&[
            ("Left", "package plib.left\n\nclass Tally\n"),
            ("Right", "package plib.right\n\nclass Tally\n"),
            (
                "Conflicting",
                "package plib\n\
                 \n\
                 import plib.left.Tally\n\
                 import plib.right.Tally\n\
                 \n\
                 fun takes(value: Tally) {}\n",
            ),
            (
                "Repeated",
                "package plib\n\
                 \n\
                 import plib.left.Tally\n\
                 import plib.left.Tally\n\
                 \n\
                 fun takes(value: Tally) {}\n",
            ),
            (
                "RepeatedWildcard",
                "package plib\n\
                 \n\
                 import plib.left.*\n\
                 import plib.left.*\n\
                 \n\
                 fun takes(value: Tally) {}\n",
            ),
        ]);
        let left = crate::types::type_name("plib/left/Tally");
        assert_eq!(
            resolve(&headers, SourceFileId::from_raw(2), &["Tally"]),
            None,
            "two imports claim the name, so the file has named no classifier"
        );
        assert_eq!(
            resolve(&headers, SourceFileId::from_raw(3), &["Tally"]),
            Some(left),
            "the same import written twice still names one classifier"
        );
        assert_eq!(
            resolve(&headers, SourceFileId::from_raw(4), &["Tally"]),
            Some(left),
            "and so does the same wildcard written twice"
        );
    }

    /// Default imports bind through the ordinary provider-backed scope rather than by preserving
    /// an unresolved spelling.
    #[test]
    fn a_default_import_binds_to_its_qualified_identity() {
        let headers = headers(&[("Plain", "package plib\n\nfun takes(value: Int) {}\n")]);
        assert_eq!(
            resolve(&headers, SourceFileId::from_raw(0), &["Int"]),
            Some(crate::types::type_name("kotlin/Int")),
            "the common default import binds Int to its qualified builtin identity",
        );
    }

    /// Both sides of an expect/actual classifier pair have the same qualified identity. Walking
    /// an actual class's supertype scope must therefore select the ACTUAL declaration for that
    /// identity, never whichever side a hash-map iteration happens to retain.
    #[test]
    fn inherited_member_pairs_with_the_actual_supertype_declaration() {
        let headers = headers(&[
            (
                "Common",
                "// LANGUAGE: +MultiPlatformProjects\n\
                 package fixture\n\
                 \n\
                 expect open class Base() { fun inherited() }\n\
                 expect class Child() { fun inherited() }\n",
            ),
            (
                "Platform",
                "// LANGUAGE: +MultiPlatformProjects\n\
                 package fixture\n\
                 \n\
                 actual open class Base { actual fun inherited() {} }\n\
                 actual class Child : Base()\n",
            ),
        ]);
        let named_classifier = |source: u32, expected_name: &str| {
            headers
                .stubs
                .iter()
                .find(|stub| {
                    stub.source == SourceFileId::from_raw(source)
                        && stub.kind == DeclarationKind::Classifier
                        && headers.declarations.anchor(stub.id).is_some_and(|anchor| {
                            anchor.owner.is_none()
                                && stub
                                    .lookup_name
                                    .and_then(|lookup| headers.lookup_names.get(lookup))
                                    == Some(expected_name)
                        })
                })
                .expect("named classifier")
                .id
        };
        let named_member = |source: u32, owner: DeclarationId, expected_name: &str| {
            headers
                .stubs
                .iter()
                .find(|stub| {
                    stub.source == SourceFileId::from_raw(source)
                        && stub.kind == DeclarationKind::Function
                        && headers
                            .declarations
                            .anchor(stub.id)
                            .is_some_and(|anchor| anchor.owner == Some(owner))
                        && stub
                            .lookup_name
                            .and_then(|lookup| headers.lookup_names.get(lookup))
                            == Some(expected_name)
                })
                .expect("named member")
                .id
        };
        let expect_child = named_classifier(0, "Child");
        let actual_base = named_classifier(1, "Base");
        let expected = named_member(0, expect_child, "inherited");
        let implementation = named_member(1, actual_base, "inherited");
        let bindings = crate::resolve::actualization_type_bindings(
            &headers,
            &crate::libraries::EmptySymbolSource,
        );

        let inherited_pair = actualization(&headers, &bindings)
            .pairs
            .into_iter()
            .find(|pair| pair.expect == expected);
        assert_eq!(
            inherited_pair,
            Some(ActualizedDeclarationPair {
                expect: expected,
                actual: implementation,
            })
        );
    }

    /// Generated `equals`/`hashCode`/`toString` on a `value class` have no compact header. An
    /// `expect`/`actual` pair still owes nothing: both sides generate the same member.
    #[test]
    fn value_class_generated_members_actualize() {
        let headers = headers(&[
            (
                "common",
                "// LANGUAGE: +MultiPlatformProjects, +FullValueClasses\n\
                 expect value class Value1(val x: Char)\n",
            ),
            (
                "platform",
                "// LANGUAGE: +MultiPlatformProjects, +FullValueClasses\n\
                 actual value class Value1 actual constructor(val x: Char)\n",
            ),
        ]);
        let generated = |source: u32, name: &str| {
            headers.stubs.iter().find(|stub| {
                stub.source == SourceFileId::from_raw(source)
                    && stub.kind == DeclarationKind::Function
                    && stub
                        .flags
                        .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
                    && stub
                        .lookup_name
                        .and_then(|lookup| headers.lookup_names.get(lookup))
                        == Some(name)
            })
        };
        let expect_to_string = generated(0, "toString").expect("expect toString");
        let actual_to_string = generated(1, "toString").expect("actual toString");
        assert!(expect_to_string
            .flags
            .has(DeclarationFlags::GENERATED_STRUCTURAL_MEMBER));
        assert!(actual_to_string
            .flags
            .has(DeclarationFlags::GENERATED_STRUCTURAL_MEMBER));
        assert!(
            headers.syntax.declaration(expect_to_string.id).is_none(),
            "a generated value-class member has no compact header"
        );
        let bindings = crate::resolve::actualization_type_bindings(
            &headers,
            &crate::libraries::EmptySymbolSource,
        );
        let matched = actualization(&headers, &bindings);
        assert!(
            matched.mismatches.unactualized_members.is_empty(),
            "generated members are not missing expect members: {:?}",
            matched.mismatches.unactualized_members
        );
        assert!(matched.pairs.iter().any(|pair| {
            pair.expect == expect_to_string.id && pair.actual == actual_to_string.id
        }));
    }
    #[test]
    fn dependency_constructor_pair_records_alias_arguments_and_vararg_shape() {
        use crate::types::{type_name, Ty};

        let headers = headers(&[
            ("Common", "// LANGUAGE: +MultiPlatformProjects\npackage fixture\nexpect class Item\nclass Bag<X>\nexpect class Speaker<T>(item: T, vararg tags: Bag<Item>)\n"),
            ("Platform", "// LANGUAGE: +MultiPlatformProjects\npackage fixture\nactual typealias Item = ExternalItem\nactual typealias Speaker<X> = ExternalSpeaker<X>\n"),
        ]);
        let mut bindings = crate::resolve::actualization_type_bindings(
            &headers,
            &crate::libraries::EmptySymbolSource,
        );
        let item = type_name("dependency/ExternalItem");
        let speaker = type_name("dependency/ExternalSpeaker");
        let alias = |name| {
            headers
                .stubs
                .iter()
                .find(|stub| {
                    stub.kind == DeclarationKind::TypeAlias
                        && stub.lookup_name.and_then(|id| headers.lookup_names.get(id))
                            == Some(name)
                })
                .expect("actual alias")
        };
        for (name, classifier) in [("Item", item), ("Speaker", speaker)] {
            let alias = alias(name);
            let HeaderDeclarationKind::TypeAlias { target, .. } = headers
                .syntax
                .declaration(alias.id)
                .expect("alias header")
                .kind
            else {
                panic!("expected a type alias");
            };
            bindings.bind_type(alias.source, target, classifier);
        }
        let formal = Ty::ty_param("X", Ty::nullable(Ty::obj("kotlin/Any")));
        let items = Ty::obj_args_name(type_name("fixture/Bag"), &[Ty::obj_name(item)]);
        let selected = crate::source::ActualizedAliasCallable {
            external: ExternalCallableId::from_raw(1),
            receiver: Ty::obj_name(speaker),
        };
        let constructor = InheritedDependencyMember {
            kind: DeclarationKind::Constructor,
            name: String::new(),
            actual_target: Some(selected),
            constructor_vararg: Some(1),
            constructor_context_count: 0,
            constructor_class_formals: vec!["X".to_string()].into_boxed_slice(),
            ..inherited_function("", &[formal, Ty::array(items)], Ty::obj_name(speaker))
        };
        let wrong = InheritedDependencyMember {
            actual_target: Some(crate::source::ActualizedAliasCallable {
                external: ExternalCallableId::from_raw(2),
                ..selected
            }),
            constructor_vararg: None,
            constructor_context_count: 0,
            ..constructor.clone()
        };
        bindings.bind_inherited_dependency_members(alias("Speaker").id, vec![wrong, constructor]);
        assert_eq!(
            actualization(&headers, &bindings)
                .alias_callables
                .values()
                .copied()
                .collect::<Vec<_>>(),
            [selected],
        );
    }

    /// What an `expect` class owes when its actual class inherits `inherited` from a dependency
    /// supertype: the names of the members left unactualized.
    fn owed_with_inherited(
        expect_members: &str,
        inherited: impl Fn(crate::types::Ty, crate::types::Ty) -> Vec<InheritedDependencyMember>,
    ) -> usize {
        owed_with_actual_members(expect_members, "", inherited)
    }

    /// As [`owed_with_inherited`], for an actual class that also declares `actual_members`.
    fn owed_with_actual_members(
        expect_members: &str,
        actual_members: &str,
        inherited: impl Fn(crate::types::Ty, crate::types::Ty) -> Vec<InheritedDependencyMember>,
    ) -> usize {
        mismatches_with_actual_members(expect_members, actual_members, inherited)
            .unactualized_members
            .iter()
            .map(|owed| owed.expected.len())
            .sum()
    }

    /// The matching result for an actual class that declares `actual_members` and inherits the
    /// dependency members `inherited` builds.
    fn mismatches_with_actual_members(
        expect_members: &str,
        actual_members: &str,
        inherited: impl Fn(crate::types::Ty, crate::types::Ty) -> Vec<InheritedDependencyMember>,
    ) -> ExpectActualMismatches {
        let headers = headers(&[
            (
                "Common",
                &format!(
                    "// LANGUAGE: +MultiPlatformProjects\n\
                     package fixture\n\
                     \n\
                     class Token\n\
                     class Other\n\
                     expect class Speaker {{ {expect_members} }}\n"
                ),
            ),
            (
                "Platform",
                &format!(
                    "// LANGUAGE: +MultiPlatformProjects\n\
                     package fixture\n\
                     \n\
                     actual class Speaker {{ {actual_members} }}\n"
                ),
            ),
        ]);
        let bindings = crate::resolve::actualization_type_bindings(
            &headers,
            &crate::libraries::EmptySymbolSource,
        );
        let token = resolve(&headers, SourceFileId::from_raw(0), &["fixture", "Token"])
            .expect("source classifier");
        let other = resolve(&headers, SourceFileId::from_raw(0), &["fixture", "Other"])
            .expect("source classifier");
        let speaker = headers
            .stubs
            .iter()
            .find(|stub| {
                stub.source == SourceFileId::from_raw(1) && stub.kind == DeclarationKind::Classifier
            })
            .expect("actual classifier")
            .id;
        let mut bindings = bindings;
        bindings.bind_inherited_dependency_members(
            speaker,
            inherited(
                crate::types::Ty::obj_name(token),
                crate::types::Ty::obj_name(other),
            ),
        );
        actualization(&headers, &bindings).mismatches
    }

    fn inherited_function(
        name: &str,
        parameters: &[crate::types::Ty],
        result: crate::types::Ty,
    ) -> InheritedDependencyMember {
        InheritedDependencyMember {
            kind: DeclarationKind::Function,
            name: name.to_owned(),
            parameters: parameters.into(),
            parameter_names: Box::default(),
            result,
            mutable: false,
            operator: false,
            infix: false,
            inline: false,
            java_field: false,
            annotation_constructor: None,
            actual_target: None,
            constructor_class_formals: Box::default(),
            constructor_vararg: None,
            constructor_context_count: 0,
        }
    }

    fn inherited_property(
        name: &str,
        result: crate::types::Ty,
        mutable: bool,
    ) -> InheritedDependencyMember {
        InheritedDependencyMember {
            kind: DeclarationKind::Property,
            name: name.to_owned(),
            parameters: Box::default(),
            parameter_names: Box::default(),
            result,
            mutable,
            operator: false,
            infix: false,
            inline: false,
            java_field: false,
            annotation_constructor: None,
            actual_target: None,
            constructor_class_formals: Box::default(),
            constructor_vararg: None,
            constructor_context_count: 0,
        }
    }

    /// An inherited dependency member implements an `expect` member only when its kind, name,
    /// inputs, result and mutability all agree.
    #[test]
    fn an_inherited_dependency_member_with_the_same_signature_implements_the_expect_member() {
        let owed = owed_with_inherited(
            "fun pick(from: Token?): Token\n val label: Token\n var current: Token?",
            |token, _| {
                vec![
                    inherited_function("pick", &[crate::types::Ty::nullable(token)], token),
                    inherited_property("label", token, false),
                    inherited_property("current", crate::types::Ty::nullable(token), true),
                ]
            },
        );
        assert_eq!(owed, 0);
    }

    #[test]
    fn an_inherited_function_with_another_result_implements_nothing() {
        let owed = owed_with_inherited("fun pick(from: Token): Token", |token, other| {
            vec![inherited_function("pick", &[token], other)]
        });
        assert_eq!(owed, 1);
    }

    #[test]
    fn an_inherited_property_with_another_type_implements_nothing() {
        let owed = owed_with_inherited("val label: Token", |_, other| {
            vec![inherited_property("label", other, false)]
        });
        assert_eq!(owed, 1);
    }

    #[test]
    fn an_inherited_val_does_not_implement_an_expect_var_nor_the_reverse() {
        let var_owed = owed_with_inherited("var label: Token", |token, _| {
            vec![inherited_property("label", token, false)]
        });
        let val_owed = owed_with_inherited("val label: Token", |token, _| {
            vec![inherited_property("label", token, true)]
        });
        assert_eq!((var_owed, val_owed), (1, 1));
    }

    #[test]
    fn an_inherited_property_does_not_implement_an_expect_function_of_its_name() {
        let owed = owed_with_inherited("fun label(): Token", |token, _| {
            vec![inherited_property("label", token, false)]
        });
        assert_eq!(owed, 1);
    }

    /// Two inherited members the hierarchy kept apart are a conflict, not a choice: neither
    /// implements the member, and it is reported as ambiguous rather than as missing.
    #[test]
    fn two_inherited_members_that_both_qualify_are_ambiguous() {
        let mismatches =
            mismatches_with_actual_members("fun pick(from: Token): Token", "", |token, _| {
                vec![
                    inherited_function("pick", &[token], token),
                    inherited_function("pick", &[token], token),
                ]
            });
        assert_eq!(mismatches.unactualized_members.len(), 0);
        assert_eq!(mismatches.ambiguous_expects.len(), 1);
    }

    /// A source overload of the same name and arity that does not implement the `expect` member
    /// neither hides nor replaces the inherited one that does.
    #[test]
    fn a_source_overload_does_not_hide_the_inherited_member_that_implements() {
        let owed = owed_with_actual_members(
            "fun pick(from: Token): Token",
            "fun pick(from: Other): Other = from",
            |token, _| vec![inherited_function("pick", &[token], token)],
        );
        assert_eq!(owed, 0);
    }

    /// The `expect` member's modifiers are part of its contract; the inherited record carries none,
    /// so an inherited member never discharges an `expect` member that states one.
    #[test]
    fn an_expect_member_stating_a_modifier_is_not_discharged_by_an_inherited_member() {
        let owed = owed_with_inherited("suspend fun ping()", |_, _| {
            vec![inherited_function("ping", &[], crate::types::Ty::Unit)]
        });
        assert_eq!(owed, 1);
    }

    /// kotlinc requires an implementation to state the `operator`, `infix` and `inline` its `expect`
    /// member states, and lets it state more: the rule is a subset, not an agreement.
    #[test]
    fn an_inherited_member_states_at_least_the_expect_members_function_modifiers() {
        let stating = |token: crate::types::Ty| InheritedDependencyMember {
            operator: true,
            infix: true,
            inline: true,
            annotation_constructor: None,
            actual_target: None,
            constructor_class_formals: Box::default(),
            constructor_vararg: None,
            constructor_context_count: 0,
            ..inherited_function("plus", &[token], token)
        };
        let plain = |token: crate::types::Ty| inherited_function("plus", &[token], token);
        for modifier in ["operator", "infix", "inline"] {
            let expect = format!("{modifier} fun plus(other: Token): Token");
            let matched = owed_with_inherited(&expect, |token, _| vec![stating(token)]);
            let actual_lacks = owed_with_inherited(&expect, |token, _| vec![plain(token)]);
            assert_eq!((matched, actual_lacks), (0, 1), "{modifier}");
        }
        let expect_lacks = owed_with_inherited("fun plus(other: Token): Token", |token, _| {
            vec![stating(token)]
        });
        assert_eq!(expect_lacks, 0);
    }
}
