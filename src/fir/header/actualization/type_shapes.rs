//! Whether two written header types denote one type.
//!
//! Classifiers compare as the qualified identities bound beforehand, and type parameters by
//! position. A `typealias` written in either declaration stands for its target, with the use's
//! arguments, nullability and projections.

use std::rc::Rc;

use super::*;

/// One `expect` classifier actualized by a `typealias`: the classifier's QUALIFIED identity, the
/// alias's target type, and the file the target is written in, which is the scope that target's own
/// spelling resolves in.
pub(super) type ActualizedAlias = (crate::types::TypeName, HeaderTypeId, SourceFileId);

/// A `typealias` that actualizes nothing: an abbreviation a compared header may be written with.
#[derive(Clone, Debug)]
pub(crate) struct PlainAlias {
    pub(crate) type_parameters: Vec<LookupNameId>,
    pub(crate) target: HeaderTypeId,
    pub(crate) source: SourceFileId,
}

/// Bounds an expansion of a recursive alias, which its own declaration check reports.
const MAX_EXPANSION_DEPTH: usize = 100;

/// The arguments one alias use bound, and where they are written.
struct AliasFrame {
    type_parameters: Vec<LookupNameId>,
    arguments: Vec<HeaderTypeId>,
    source: SourceFileId,
    outer: Option<Rc<AliasFrame>>,
    depth: usize,
}

/// A header type where it is written: its file, and the alias uses it was reached through.
#[derive(Clone)]
struct Written {
    id: HeaderTypeId,
    source: SourceFileId,
    frame: Option<Rc<AliasFrame>>,
}

impl Written {
    fn at(id: HeaderTypeId, source: SourceFileId) -> Self {
        Self {
            id,
            source,
            frame: None,
        }
    }

    /// Another type written beside this one.
    fn sibling(&self, id: HeaderTypeId) -> Self {
        Self { id, ..self.clone() }
    }

    /// Follow alias parameters and alias uses to the type they stand for. The flags accumulate:
    /// `Alias?` and `T?` are nullable whatever they expand to. A type parameter of the compared
    /// declaration (`declared`) shadows an alias of the same spelling where it is written.
    fn expanded(
        mut self,
        headers: &StreamedHeaderModule,
        bindings: &ActualizationTypeBindings,
        declared: impl Fn(LookupNameId) -> bool,
    ) -> Option<(Self, HeaderType)> {
        let mut ty = headers.syntax.ty(self.id)?;
        let mut flags = ty.flags;
        for _ in 0..MAX_EXPANSION_DEPTH {
            let HeaderTypeKind::Classifier { detail, .. } = ty.kind else {
                break;
            };
            let detail = headers.syntax.classifier_type(detail)?;
            if self.frame.is_none()
                && matches!(headers.syntax.type_path(detail.path), [name] if declared(*name))
            {
                break;
            }
            let argument = self.frame.as_ref().and_then(|frame| {
                let [name] = headers.syntax.type_path(detail.path) else {
                    return None;
                };
                let index = frame.type_parameters.iter().position(|it| it == name)?;
                Some(Self {
                    id: *frame.arguments.get(index)?,
                    source: frame.source,
                    frame: frame.outer.clone(),
                })
            });
            self = match argument {
                Some(argument) => argument,
                None => {
                    let Some(alias) = bindings
                        .type_classifier(self.source, self.id)
                        .and_then(|identity| bindings.plain_alias(identity))
                    else {
                        break;
                    };
                    let depth = self.frame.as_ref().map_or(0, |frame| frame.depth) + 1;
                    if depth > MAX_EXPANSION_DEPTH {
                        return None;
                    }
                    Self {
                        id: alias.target,
                        source: alias.source,
                        frame: Some(Rc::new(AliasFrame {
                            type_parameters: alias.type_parameters.clone(),
                            arguments: headers.syntax.type_operands(detail.arguments).to_vec(),
                            source: self.source,
                            outer: self.frame,
                            depth,
                        })),
                    }
                }
            };
            ty = headers.syntax.ty(self.id)?;
            flags = flags.union(ty.flags);
        }
        ty.flags = flags;
        Some((self, ty))
    }
}

/// The positional type-parameter map for one pair: the owners' parameters, then the
/// declaration's own.
/// Which of two same-named type parameters a single-segment path resolves to.
///
/// Lookup names are interned by spelling, so a declaration's own `<S>` and its owner's `S` are
/// one key and only the map's order tells them apart. Kotlin's own scoping resolves the inner
/// one, but an `expect`/`actual` pair is NOT matched that way: the reference compiler requires
/// the two declarations to spell their type parameters identically and reports a rename as an
/// incompatibility rather than as a different declaration. Reading the map from the front
/// therefore answers "are these the same declaration", and reading it from the back answers
/// "would they be, if the names did not have to agree" — which is what tells a rename from a
/// declaration that simply does not match.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TypeParameterScope {
    /// The names must agree, as the reference compiler requires of a pair.
    Declared,
    /// Positional only: an own parameter answers for an enclosing one of the same spelling.
    Positional,
}

/// The two files one comparison reads its spellings in, and the module scope both resolve
/// against.
#[derive(Clone, Copy)]
pub(super) struct MatchScope<'a> {
    pub(super) bindings: &'a ActualizationTypeBindings,
    pub(super) expect: SourceFileId,
    pub(super) candidate: SourceFileId,
    /// How a single-segment path naming a type parameter is resolved against the positional
    /// map. See [`TypeParameterScope`].
    pub(super) type_parameters: TypeParameterScope,
}

fn type_flags_match(left: HeaderTypeFlags, right: HeaderTypeFlags) -> bool {
    left.nullable() == right.nullable()
        && left.definitely_non_null() == right.definitely_non_null()
        && left.function_receiver() == right.function_receiver()
        && left.suspend_function() == right.suspend_function()
        && left.in_projection() == right.in_projection()
        && left.out_projection() == right.out_projection()
        && left.star_projection() == right.star_projection()
}

pub(super) fn type_shape_matches(
    headers: &StreamedHeaderModule,
    expect: HeaderTypeId,
    candidate: HeaderTypeId,
    type_parameters: &[(LookupNameId, LookupNameId)],
    actualized_aliases: &[ActualizedAlias],
    scope: MatchScope<'_>,
) -> bool {
    written_shapes_match(
        headers,
        Written::at(expect, scope.expect),
        Written::at(candidate, scope.candidate),
        type_parameters,
        actualized_aliases,
        scope,
    )
}

fn written_shapes_match(
    headers: &StreamedHeaderModule,
    expect_written: Written,
    candidate_written: Written,
    type_parameters: &[(LookupNameId, LookupNameId)],
    actualized_aliases: &[ActualizedAlias],
    scope: MatchScope<'_>,
) -> bool {
    let (Some((expect_written, expect)), Some((candidate_written, candidate))) = (
        expect_written.expanded(headers, scope.bindings, |name| {
            type_parameters
                .iter()
                .any(|&(declared, _)| declared == name)
        }),
        candidate_written.expanded(headers, scope.bindings, |name| {
            type_parameters
                .iter()
                .any(|&(_, declared)| declared == name)
        }),
    ) else {
        return false;
    };
    let matches = |expect: HeaderTypeId, candidate: HeaderTypeId| {
        written_shapes_match(
            headers,
            expect_written.sibling(expect),
            candidate_written.sibling(candidate),
            type_parameters,
            actualized_aliases,
            scope,
        )
    };
    let direct = type_flags_match(expect.flags, candidate.flags)
        && match (expect.kind, candidate.kind) {
            (
                HeaderTypeKind::Classifier {
                    detail: expect_detail,
                    abbreviated_argument: expect_abbreviated,
                },
                HeaderTypeKind::Classifier {
                    detail: candidate_detail,
                    abbreviated_argument: candidate_abbreviated,
                },
            ) => {
                let (Some(expect_detail), Some(candidate_detail)) = (
                    headers.syntax.classifier_type(expect_detail),
                    headers.syntax.classifier_type(candidate_detail),
                ) else {
                    return false;
                };
                let expect_path = headers.syntax.type_path(expect_detail.path);
                let candidate_path = headers.syntax.type_path(candidate_detail.path);
                // A TYPE PARAMETER is matched positionally — the two declarations may name
                // theirs differently — and everything else by the classifier it identifies,
                // which is what each file's package and imports say and not what it spelled.
                let path_matches = match (expect_path, candidate_path) {
                    ([expect], [candidate])
                        if expect_written.frame.is_none()
                            && candidate_written.frame.is_none()
                            && type_parameters
                                .iter()
                                .any(|(parameter, _)| parameter == expect) =>
                    {
                        let mut entries = type_parameters.iter();
                        let found = match scope.type_parameters {
                            TypeParameterScope::Declared => {
                                entries.find(|(parameter, _)| parameter == expect)
                            }
                            TypeParameterScope::Positional => {
                                entries.rfind(|(parameter, _)| parameter == expect)
                            }
                        };
                        found.is_some_and(|(_, parameter)| parameter == candidate)
                    }
                    _ => {
                        // Resolution bound each syntax node once through the ordinary scope
                        // tower. An unresolved or ambiguous node has no identity and cannot
                        // match, even when the other side has the same spelling.
                        match (
                            scope
                                .bindings
                                .type_classifier(expect_written.source, expect_written.id),
                            scope
                                .bindings
                                .type_classifier(candidate_written.source, candidate_written.id),
                        ) {
                            (Some(expect), Some(candidate)) => expect == candidate,
                            _ => false,
                        }
                    }
                };
                path_matches
                    && headers
                        .syntax
                        .type_operands(expect_detail.arguments)
                        .iter()
                        .zip(headers.syntax.type_operands(candidate_detail.arguments))
                        .all(|(&expect, &candidate)| matches(expect, candidate))
                    && headers.syntax.type_operands(expect_detail.arguments).len()
                        == headers
                            .syntax
                            .type_operands(candidate_detail.arguments)
                            .len()
                    && match (expect_abbreviated, candidate_abbreviated) {
                        (Some(expect), Some(candidate)) => matches(expect, candidate),
                        (None, None) => true,
                        (Some(_), None) | (None, Some(_)) => false,
                    }
            }
            (
                HeaderTypeKind::Function {
                    parameters: expect_parameters,
                    result: expect_result,
                    context_count: expect_context_count,
                },
                HeaderTypeKind::Function {
                    parameters: candidate_parameters,
                    result: candidate_result,
                    context_count: candidate_context_count,
                },
            ) => {
                let expect_parameters = headers.syntax.type_operands(expect_parameters);
                let candidate_parameters = headers.syntax.type_operands(candidate_parameters);
                expect_context_count == candidate_context_count
                    && expect_parameters.len() == candidate_parameters.len()
                    && expect_parameters
                        .iter()
                        .zip(candidate_parameters)
                        .all(|(&expect, &candidate)| matches(expect, candidate))
                    && match (expect_result, candidate_result) {
                        (Some(expect), Some(candidate)) => matches(expect, candidate),
                        (None, None) => true,
                        (Some(_), None) | (None, Some(_)) => false,
                    }
            }
            (HeaderTypeKind::Classifier { .. }, HeaderTypeKind::Function { .. })
            | (HeaderTypeKind::Function { .. }, HeaderTypeKind::Classifier { .. }) => false,
        };
    if direct {
        return true;
    }
    // An `expect class` actualized by a `typealias` is the alias's TARGET on the platform
    // side. Which classifier the expect side named is its resolved identity, not its simple
    // name: two `Carried`s in different packages are two classifiers, and only one of them
    // may have been actualized.
    if matches!(expect.kind, HeaderTypeKind::Classifier { .. }) {
        if let Some(identity) = scope
            .bindings
            .type_classifier(expect_written.source, expect_written.id)
        {
            let mut aliases = actualized_aliases
                .iter()
                .filter(|(name, _, _)| *name == identity);
            if let (Some((_, target, source)), None) = (aliases.next(), aliases.next()) {
                return written_shapes_match(
                    headers,
                    Written::at(*target, *source),
                    candidate_written,
                    type_parameters,
                    actualized_aliases,
                    scope,
                );
            }
        }
    }
    false
}
