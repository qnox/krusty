//! Typealias abbreviations carried through type-argument inference.
//!
//! kotlinc keeps an abbreviation on the type it abbreviates, so a type parameter inferred from an
//! operand takes that operand's aliases with it to every place the result mentions the parameter.
//! Here abbreviations are facts beside the type, keyed by argument path, so the selected
//! declaration's generic relationship is replayed over them.

use super::super::SymbolTable;
use super::CompactSelectedResultPublication;
use crate::fir::{CallResultSite, ResolvedTypeAbbreviation};
use crate::types::{Ty, TyKind, TyParamName, TypeName};

impl Mention {
    /// Where in the inferred argument `inferred` this operand's type sits, if it is that argument:
    /// at its root, or at the result of the function type a lambda argument made of it.
    fn place_within(&self, inferred: Ty) -> Option<Vec<u32>> {
        if !self.lambda_result {
            return (self.actual.non_null() == inferred.non_null()).then(Vec::new);
        }
        let TyKind::Fun(function) = inferred.non_null().kind() else {
            return None;
        };
        let result = u32::try_from(function.params.len()).ok()?;
        (!function.suspend && self.actual.non_null() == function.ret.non_null())
            .then(|| vec![result])
    }
}

/// The classifier hierarchy the walk maps an operand through, read from the caller's tables.
struct Hierarchy<'a> {
    declaring_self: &'a dyn Fn(TypeName) -> Option<Ty>,
    applied_supertype: &'a dyn Fn(Ty, TypeName) -> Option<(Ty, Vec<Ty>)>,
}

/// One place a declared type mentions a type parameter, matched against an actual type.
struct Mention {
    formal: TyParamName,
    /// The mention is written `T?`.
    marked_nullable: bool,
    /// Argument indices from the actual type's root to the mentioned node.
    path: Vec<u32>,
    actual: Ty,
    /// `actual` is only what a lambda argument yields: the parameter binds the lambda's whole
    /// function type, whose result is `actual`.
    lambda_result: bool,
    /// The actual type's abbreviations at and below the mentioned node, paths from that node.
    abbreviations: Vec<ResolvedTypeAbbreviation>,
}

impl CompactSelectedResultPublication {
    /// Every abbreviation the result of this selection carries: the alias `own` the call itself
    /// names, those of its `written` type arguments, and those its operands bring. An alias the
    /// call names at a place outranks one an operand brought there.
    pub(in crate::resolve) fn call_abbreviations(
        &self,
        own: Option<ResolvedTypeAbbreviation>,
        written: &[Option<ResolvedTypeAbbreviation>],
        site: &CallResultSite,
        table: &SymbolTable,
    ) -> Vec<ResolvedTypeAbbreviation> {
        let mut abbreviations: Vec<_> = own.into_iter().collect();
        abbreviations.extend(self.written_type_argument_abbreviations(written));
        for abbreviation in self.inferred_operand_abbreviations(
            site,
            |owner| table.declaring_self(owner),
            |actual, owner| table.applied_supertype(actual, owner),
        ) {
            if abbreviations
                .iter()
                .all(|other| other.argument_path != abbreviation.argument_path)
            {
                abbreviations.push(abbreviation);
            }
        }
        abbreviations
    }

    /// The abbreviations the result of this selection takes from the operands that bound its type
    /// parameters. A written type argument binds its parameter itself, so a call with written
    /// arguments takes none. The first operand whose type at a mention of the parameter is the
    /// inferred argument decides, as kotlinc keeps the first of equal types.
    fn inferred_operand_abbreviations(
        &self,
        site: &CallResultSite,
        declaring_self: impl Fn(TypeName) -> Option<Ty>,
        applied_supertype: impl Fn(Ty, TypeName) -> Option<(Ty, Vec<Ty>)>,
    ) -> Vec<ResolvedTypeAbbreviation> {
        let (Some(signature), Some(result)) = (&self.signature, site.result) else {
            return Vec::new();
        };
        if !self.explicit_type_arguments.is_empty() {
            return Vec::new();
        }
        let hierarchy = Hierarchy {
            declaring_self: &declaring_self,
            applied_supertype: &applied_supertype,
        };
        let mut sources = Vec::new();
        if let Some(receiver) = &site.receiver {
            let operand = (receiver.ty.get(), abbreviations_of(&receiver.abbreviations));
            // A member's declaring classifier and an extension's receiver both bind from it.
            let declared = self
                .declaring_owner
                .and_then(|owner| hierarchy.declaring_self(owner))
                .into_iter()
                .chain(self.receiver);
            for declared in declared {
                hierarchy.mentions(
                    declared,
                    operand.0,
                    &operand.1,
                    &mut Vec::new(),
                    &mut sources,
                );
            }
        }
        for (argument, binding) in site.arguments.iter().zip(&self.arguments) {
            let (Some(argument), Some(binding)) = (argument, binding) else {
                continue;
            };
            let Some(&parameter) = signature.params.get(binding.parameter as usize) else {
                continue;
            };
            let parameter = if binding.vararg_element {
                parameter.array_read_elem().unwrap_or(parameter)
            } else {
                parameter
            };
            // A lambda against a function-typed parameter binds through its result.
            let (parameter, lambda_result) = match parameter.non_null().kind() {
                TyKind::Fun(function) if argument.lambda_result => (function.ret, false),
                _ => (parameter, argument.lambda_result),
            };
            let first = sources.len();
            hierarchy.mentions(
                parameter,
                argument.ty.get(),
                &abbreviations_of(&argument.abbreviations),
                &mut Vec::new(),
                &mut sources,
            );
            for source in &mut sources[first..] {
                source.lambda_result = lambda_result;
            }
        }
        if sources.iter().all(|source| source.abbreviations.is_empty()) {
            return Vec::new();
        }
        let mut places = Vec::new();
        hierarchy.mentions(
            self.declared,
            result.get(),
            &[],
            &mut Vec::new(),
            &mut places,
        );
        let mut abbreviations = Vec::new();
        for place in places {
            let Some((source, within)) = sources
                .iter()
                .filter(|source| source.formal == place.formal)
                .find_map(|source| Some((source, source.place_within(place.actual)?)))
            else {
                continue;
            };
            abbreviations.extend(source.abbreviations.iter().map(|abbreviation| {
                let mut path = place.path.clone();
                path.extend_from_slice(&within);
                path.extend_from_slice(&abbreviation.argument_path);
                ResolvedTypeAbbreviation {
                    marked_nullable: abbreviation.marked_nullable
                        || (place.marked_nullable
                            && within.is_empty()
                            && abbreviation.argument_path.is_empty()),
                    argument_path: path.into_boxed_slice(),
                    ..abbreviation.clone()
                }
            }));
        }
        abbreviations
    }
}

fn abbreviations_of(
    abbreviations: &Option<crate::fir::ResolvedTypeAbbreviations>,
) -> Vec<ResolvedTypeAbbreviation> {
    abbreviations
        .iter()
        .flat_map(|abbreviations| abbreviations.iter().cloned())
        .collect()
}

/// The abbreviations at and below argument `index`, their paths from that argument.
fn below(abbreviations: &[ResolvedTypeAbbreviation], index: u32) -> Vec<ResolvedTypeAbbreviation> {
    abbreviations
        .iter()
        .filter(|abbreviation| abbreviation.argument_path.first() == Some(&index))
        .map(|abbreviation| ResolvedTypeAbbreviation {
            argument_path: abbreviation.argument_path[1..].into(),
            ..abbreviation.clone()
        })
        .collect()
}

impl Hierarchy<'_> {
    fn declaring_self(&self, owner: TypeName) -> Option<Ty> {
        (self.declaring_self)(owner)
    }

    /// Every mention of a type parameter in `declared`, matched against `actual` node for node.
    fn mentions(
        &self,
        declared: Ty,
        actual: Ty,
        abbreviations: &[ResolvedTypeAbbreviation],
        path: &mut Vec<u32>,
        out: &mut Vec<Mention>,
    ) {
        let actual = match actual.kind() {
            TyKind::InProjection(inner) | TyKind::OutProjection(inner) => inner,
            _ => actual,
        };
        let mention = |formal, marked_nullable, path: &[u32]| Mention {
            formal,
            marked_nullable,
            path: path.to_vec(),
            actual,
            lambda_result: false,
            abbreviations: abbreviations.to_vec(),
        };
        match declared.kind() {
            TyKind::TyParam(formal, _) | TyKind::Var(formal, _) => {
                out.push(mention(formal, false, path));
            }
            TyKind::Nullable(inner) => match inner.kind() {
                TyKind::TyParam(formal, _) | TyKind::Var(formal, _) => {
                    out.push(mention(formal, true, path));
                }
                _ => self.mentions(inner, actual.non_null(), abbreviations, path, out),
            },
            TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner) => {
                self.mentions(inner, actual, abbreviations, path, out)
            }
            TyKind::Obj(classifier, arguments) => {
                let Some((arguments_of_actual, abbreviations)) =
                    self.seen_as(actual, abbreviations, classifier)
                else {
                    return;
                };
                for (index, (declared, actual)) in
                    arguments.iter().zip(arguments_of_actual).enumerate()
                {
                    let index = index as u32;
                    path.push(index);
                    self.mentions(*declared, actual, &below(&abbreviations, index), path, out);
                    path.pop();
                }
            }
            TyKind::Fun(declared) => {
                let TyKind::Fun(actual) = actual.non_null().kind() else {
                    return;
                };
                if declared.suspend || actual.suspend {
                    return;
                }
                let declared = declared.params.iter().chain([&declared.ret]);
                let actual = actual.params.iter().chain([&actual.ret]);
                for (index, (declared, actual)) in declared.zip(actual).enumerate() {
                    let index = index as u32;
                    path.push(index);
                    self.mentions(*declared, *actual, &below(abbreviations, index), path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }

    /// `actual`'s type arguments as `classifier`, with `abbreviations` moved to the places those
    /// arguments take in that view. A subtype passes each of its own arguments on to wherever its
    /// hierarchy mentions that parameter.
    fn seen_as(
        &self,
        actual: Ty,
        abbreviations: &[ResolvedTypeAbbreviation],
        classifier: TypeName,
    ) -> Option<(Vec<Ty>, Vec<ResolvedTypeAbbreviation>)> {
        let actual = actual.non_null();
        let TyKind::Obj(own, arguments) = actual.kind() else {
            return None;
        };
        if own == classifier {
            return Some((arguments.to_vec(), abbreviations.to_vec()));
        }
        let (_, viewed) = (self.applied_supertype)(actual, classifier)?;
        let declaring_self = self.declaring_self(own)?;
        let (_, declared_view) = (self.applied_supertype)(declaring_self, classifier)?;
        let mut moved = Vec::new();
        for (index, declared) in declared_view.iter().enumerate() {
            let mut mentions = Vec::new();
            self.mentions(
                *declared,
                viewed[index],
                &[],
                &mut vec![index as u32],
                &mut mentions,
            );
            for mention in mentions {
                let Some(source) = declaring_self.type_args().iter().position(|parameter| {
                    matches!(parameter.kind(), TyKind::TyParam(name, _) if name == mention.formal)
                }) else {
                    continue;
                };
                moved.extend(below(abbreviations, source as u32).into_iter().map(
                    |mut abbreviation| {
                        let mut path = mention.path.clone();
                        path.extend_from_slice(&abbreviation.argument_path);
                        abbreviation.argument_path = path.into_boxed_slice();
                        abbreviation
                    },
                ));
            }
        }
        Some((viewed, moved))
    }
}
