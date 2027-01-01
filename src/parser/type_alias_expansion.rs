//! Textual expansion of the typealiases visible to one declaration target.
//!
//! An alias that reaches itself again, directly, through other aliases or through a type argument,
//! has no expansion. The walk tracks the declarations it is inside, so it terminates on every
//! input and says whether the recursion comes back to the declaration being expanded.

use crate::ast::TypeRef;
use crate::diag::Span;
use crate::fx_hash::HashMap;
use crate::types::TypeName;

/// One typealias declaration under one spelling a source file can write it with.
#[derive(Clone)]
pub(crate) struct VisibleTypeAlias {
    pub(crate) spelling: String,
    pub(crate) declaration: TypeName,
    pub(crate) formals: Vec<String>,
    pub(crate) target: TypeRef,
}

impl VisibleTypeAlias {
    /// The alias `owner` (a package or a classifier) declares, written as `spelling`.
    pub(crate) fn declared(
        owner: TypeName,
        spelling: String,
        (name, formals, target): &(String, Vec<String>, TypeRef),
    ) -> Self {
        Self {
            spelling,
            declaration: crate::types::type_name_child(owner, name),
            formals: formals.clone(),
            target: target.clone(),
        }
    }
}

impl VisibleTypeAlias {
    /// A parsed alias `owner`'s body declares, visible there under its simple name.
    pub(crate) fn nested(owner: TypeName, alias: &crate::ast::TypeAliasDecl) -> Self {
        Self {
            spelling: alias.name.clone(),
            declaration: crate::types::type_name_child(owner, &alias.name),
            formals: alias.type_params.clone(),
            target: alias.target.clone(),
        }
    }
}

/// Why a target has no expansion.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum TypeAliasRecursion {
    /// The declaration being expanded is part of the recursion.
    OfDeclaration,
    /// The target names an alias that is recursive without involving this declaration.
    OfReferencedAlias,
}

/// The visible aliases by spelling. A later entry shadows an earlier one.
pub(crate) struct VisibleTypeAliases<'a> {
    by_spelling: HashMap<&'a str, &'a VisibleTypeAlias>,
}

impl<'a> VisibleTypeAliases<'a> {
    pub(crate) fn new(aliases: &'a [VisibleTypeAlias]) -> Self {
        Self {
            by_spelling: aliases
                .iter()
                .map(|alias| (alias.spelling.as_str(), alias))
                .collect(),
        }
    }

    /// Fully expand `target`, the right-hand side of `declaration`, whose type parameters are
    /// `formals`. Each alias's own type parameters shadow the aliases of the same name in its
    /// right-hand side. `expands` leaves the uses of an alias it rejects in place. `spellings` records each rewritten occurrence as written.
    pub(crate) fn expand(
        &self,
        declaration: TypeName,
        formals: &[String],
        target: &TypeRef,
        expands: &dyn Fn(&VisibleTypeAlias) -> bool,
        spellings: &mut HashMap<Span, TypeRef>,
    ) -> Result<TypeRef, TypeAliasRecursion> {
        let mut walk = Walk {
            aliases: self,
            expands,
            spellings,
            inside: vec![declaration],
            recursion: None,
        };
        let mut expanded = target.clone();
        walk.expand(&mut expanded, formals);
        match walk.recursion {
            Some(recursion) => Err(recursion),
            None => Ok(expanded),
        }
    }
}

struct Walk<'a, 'w> {
    aliases: &'w VisibleTypeAliases<'a>,
    expands: &'w dyn Fn(&VisibleTypeAlias) -> bool,
    spellings: &'w mut HashMap<Span, TypeRef>,
    /// The declaration being expanded, then every alias whose target the walk is inside.
    inside: Vec<TypeName>,
    recursion: Option<TypeAliasRecursion>,
}

impl Walk<'_, '_> {
    /// `parameters` are the type parameters in scope where `ty` is written.
    fn expand(&mut self, ty: &mut TypeRef, parameters: &[String]) {
        // Nothing more to learn once the declaration itself is known to be recursive.
        if self.recursion == Some(TypeAliasRecursion::OfDeclaration) {
            return;
        }
        if ty.fun_params.is_empty() && ty.name != "<fun>" {
            let is_parameter = ty.targs.is_empty() && parameters.contains(&ty.name);
            let alias = (!is_parameter)
                .then(|| self.aliases.by_spelling.get(ty.name.as_str()).copied())
                .flatten();
            if let Some(alias) =
                alias.filter(|alias| ty.targs.len() == alias.formals.len() && (self.expands)(alias))
            {
                for argument in &mut ty.targs {
                    self.expand(argument, parameters);
                }
                if self.inside.contains(&alias.declaration) {
                    if self.inside[0] == alias.declaration {
                        self.recursion = Some(TypeAliasRecursion::OfDeclaration);
                    } else {
                        self.recursion
                            .get_or_insert(TypeAliasRecursion::OfReferencedAlias);
                    }
                    return;
                }
                let nullable = ty.nullable();
                // A USE-SITE PROJECTION belongs to the reference, not to the alias's target:
                // `List<out Cargo>` must stay `out` after `Cargo` expands to `Payload`. The
                // wholesale `*ty = expanded` below replaces the flags word, so carry these across
                // exactly as nullability is carried.
                let in_projection = ty.in_projection();
                let out_projection = ty.out_projection();
                let span = ty.span;
                // The spelling this rewrite is about to destroy — its name and AS-SPELLED type
                // arguments — kept for `@Metadata`'s `Type.abbreviated_type` (`File::alias_spellings`).
                let spelled = ty.clone();
                // The right-hand side is expanded where it is written, under the alias's own type
                // parameters, and only then receives the use's arguments.
                let mut expanded = alias.target.clone();
                self.inside.push(alias.declaration);
                self.expand(&mut expanded, &alias.formals);
                self.inside.pop();
                if !alias.formals.is_empty() {
                    substitute_type_alias_parameters(&mut expanded, &alias.formals, &ty.targs);
                }
                *ty = expanded;
                ty.set_nullable(ty.nullable() || nullable);
                ty.set_projection(
                    ty.in_projection() || in_projection,
                    ty.out_projection() || out_projection,
                );
                ty.span = span;
                // AFTER the recursive expansion, so an alias chain records the OUTERMOST spelling:
                // `typealias Chain = Cargo` used as `Chain` writes `Chain`, as kotlinc does.
                self.spellings.insert(span, spelled);
                return;
            }
        }
        if let Some(argument) = &mut ty.arg {
            self.expand(argument, parameters);
        }
        for argument in &mut ty.targs {
            self.expand(argument, parameters);
        }
        for parameter in &mut ty.fun_params {
            self.expand(parameter, parameters);
        }
    }
}

/// Replace every leaf reference to one of `params` in `ty` with the corresponding use-site type
/// argument. The occurrence's nullability, variance, and source span stay on the substituted node:
/// `MutableMap<in Y, X?>` keeps `in` and `?` after `Y` and `X` are replaced.
fn substitute_type_alias_parameters(ty: &mut TypeRef, params: &[String], args: &[TypeRef]) {
    if ty.fun_params.is_empty() && ty.name != "<fun>" && ty.targs.is_empty() {
        if let Some(index) = params.iter().position(|param| *param == ty.name) {
            let nullable = ty.nullable();
            let span = ty.span;
            *ty = args[index].clone();
            ty.set_nullable(ty.nullable() || nullable);
            ty.span = span;
            return;
        }
    }
    if let Some(argument) = &mut ty.arg {
        substitute_type_alias_parameters(argument, params, args);
    }
    for argument in &mut ty.targs {
        substitute_type_alias_parameters(argument, params, args);
    }
    for parameter in &mut ty.fun_params {
        substitute_type_alias_parameters(parameter, params, args);
    }
}
