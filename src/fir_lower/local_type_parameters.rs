//! The type parameters of a lifted local function, as kotlinc's `LocalDeclarationsLowering` gives
//! them.
//!
//! A local function lifted to a static method no longer sees the type parameters of the
//! declarations around it, so the lifted method declares a copy of each one its closure mentions,
//! ahead of its own. kotlinc's `ClosureAnnotator` collects that closure: it sees the function's
//! receiver, parameter and return types, then its own type parameters' bounds, then every type its
//! body mentions. Then it includes the closure of each local function the body calls and of each
//! lambda it contains (a local function it declares is included with the body's own types).
//! Capturing a type parameter also sees its bound.
//!
//! A type parameter declared inside the function is not captured, even when the body mentions it
//! outside the declaration that owns it: inference can carry a local class's parameter into the
//! type of an enclosing expression.
//!
//! A lambda literal's method is signed without generics, so only a local function and an
//! anonymous function are given the copies.

use super::BodyLowering;
use crate::fir::{
    BodyLocalCallableDeclarationId, DeclarationId, FirBody, FirExprId, FirExprKind, FirStatementId,
    FirStatementKind, ResolvedModuleIndex,
};
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{IrGenericSig, IrTypeParameter};
use crate::types::{Ty, TyKind};

/// The type parameters `body` captures, each as the type that names it, in the order its closure
/// first sees them. `published` gives the closure of a local function declared outside `body`.
pub(super) fn captured_type_parameters(
    body: &FirBody,
    index: &ResolvedModuleIndex,
    published: &dyn Fn(BodyLocalCallableDeclarationId) -> Option<Box<[Ty]>>,
) -> Box<[Ty]> {
    collect_closure(body, index, published, &mut HashMap::default()).into_boxed_slice()
}

fn collect_closure(
    body: &FirBody,
    index: &ResolvedModuleIndex,
    published: &dyn Fn(BodyLocalCallableDeclarationId) -> Option<Box<[Ty]>>,
    declared: &mut HashMap<BodyLocalCallableDeclarationId, Vec<Ty>>,
) -> Vec<Ty> {
    let mut inside = DeclaredInside::default();
    inside.collect(body);
    let mut closure = Closure {
        index,
        inside,
        captured: Vec::new(),
    };
    for ty in body
        .receiver_type()
        .into_iter()
        .chain(body.parameters().iter().map(|parameter| parameter.ty))
        .chain(body.result_type())
        .chain(
            body.type_parameters()
                .iter()
                .flat_map(|parameter| parameter.bounds.iter().map(|bound| bound.ty)),
        )
    {
        closure.see(ty.get());
    }
    let statements = (0..body.statement_count())
        .filter_map(|raw| body.statement(FirStatementId::from_raw(raw as u32)))
        .collect::<Vec<_>>();
    // A local function is declared before the calls that include its closure.
    for statement in &statements {
        if let FirStatementKind::LocalFunction {
            declaration, body, ..
        } = &statement.kind
        {
            let nested = collect_closure(body, index, published, declared);
            declared.insert(*declaration, nested);
        }
    }
    // The closures of the local functions and lambdas the body uses come after everything the
    // body itself mentions, as kotlinc's `ClosureBuilder` adds its includes last.
    let mut included = Vec::new();
    for raw in 0..body.expression_count() {
        let Some(expression) = body.expr(FirExprId::from_raw(raw as u32)) else {
            continue;
        };
        closure.see(expression.ty.get());
        match &expression.kind {
            FirExprKind::LocalCall { target, .. }
            | FirExprKind::LocalCallableReference { target, .. } => {
                let callee = target.declaration.and_then(|callee| {
                    declared
                        .get(&callee)
                        .map(|captured| captured.clone().into_boxed_slice())
                        .or_else(|| published(callee))
                });
                included.extend(callee.iter().flat_map(|captured| captured.iter().copied()));
            }
            FirExprKind::Lambda { body, .. } => {
                included.extend(collect_closure(body, index, published, declared));
            }
            _ => {}
        }
    }
    for statement in &statements {
        match &statement.kind {
            FirStatementKind::Local { ty, .. } => closure.see(ty.get()),
            FirStatementKind::LocalFunction { declaration, .. } => {
                for &ty in &declared[declaration] {
                    closure.see(ty);
                }
            }
            _ => {}
        }
    }
    for ty in included {
        closure.see(ty);
    }
    closure.captured
}

/// The type parameters `types` name, each as the type that names it, in first-use order and
/// followed by the ones their bounds name.
pub(super) fn named_type_parameters(
    index: &ResolvedModuleIndex,
    types: impl IntoIterator<Item = Ty>,
) -> Vec<Ty> {
    let mut closure = Closure {
        index,
        inside: DeclaredInside::default(),
        captured: Vec::new(),
    };
    for ty in types {
        closure.see(ty);
    }
    closure.captured
}

/// What a body declares, at any depth, that can own a type parameter.
#[derive(Default)]
struct DeclaredInside<'a> {
    /// The type parameters of the body and of the local functions and lambdas in it.
    own: HashSet<&'a str>,
    /// The local classes and anonymous objects in it, whose members and nested classes declare
    /// theirs under them.
    classifiers: HashSet<DeclarationId>,
}

impl<'a> DeclaredInside<'a> {
    fn collect(&mut self, body: &'a FirBody) {
        self.own.extend(
            body.type_parameters()
                .iter()
                .map(|parameter| &*parameter.semantic_name),
        );
        for raw in 0..body.statement_count() {
            match body
                .statement(FirStatementId::from_raw(raw as u32))
                .map(|statement| &statement.kind)
            {
                Some(FirStatementKind::LocalDeclaration { declaration, .. }) => {
                    self.classifiers.insert(*declaration);
                }
                Some(FirStatementKind::LocalFunction { body, .. }) => self.collect(body),
                _ => {}
            }
        }
        for raw in 0..body.expression_count() {
            match body
                .expr(FirExprId::from_raw(raw as u32))
                .map(|expression| &expression.kind)
            {
                Some(FirExprKind::AnonymousObject(object)) => {
                    self.classifiers.insert(object.declaration);
                }
                Some(FirExprKind::Lambda { body, .. }) => self.collect(body),
                _ => {}
            }
        }
    }

    fn declares(&self, index: &ResolvedModuleIndex, semantic_name: &str) -> bool {
        if self.own.contains(semantic_name) {
            return true;
        }
        if self.classifiers.is_empty() {
            return false;
        }
        let owner = index
            .type_parameter_by_semantic_name(semantic_name)
            .and_then(|parameter| index.type_parameter_owner(parameter));
        std::iter::successors(owner, |&declaration| index.declaration_owner(declaration))
            .any(|declaration| self.classifiers.contains(&declaration))
    }
}

struct Closure<'a> {
    index: &'a ResolvedModuleIndex,
    inside: DeclaredInside<'a>,
    captured: Vec<Ty>,
}

impl Closure<'_> {
    fn see(&mut self, ty: Ty) {
        match ty.kind() {
            TyKind::TyParam(name, bound) => {
                if self.inside.declares(self.index, name.as_str())
                    || self
                        .captured
                        .iter()
                        .any(|captured| matches!(captured.kind(), TyKind::TyParam(seen, _) if *seen == name))
                {
                    return;
                }
                self.captured.push(ty);
                self.see(bound);
            }
            TyKind::Obj(_, arguments) => arguments.iter().for_each(|&argument| self.see(argument)),
            TyKind::Fun(signature) => {
                signature
                    .params
                    .iter()
                    .for_each(|&parameter| self.see(parameter));
                self.see(signature.ret);
            }
            TyKind::DefinitelyNotNull(inner)
            | TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::RawProjection(inner) => self.see(inner),
            TyKind::Intersection(parts) => parts.iter().for_each(|&part| self.see(part)),
            TyKind::Captured(_, bounds) => self.see(bounds.upper),
            TyKind::StarProjection(_)
            | TyKind::Unit
            | TyKind::Null
            | TyKind::Nothing
            | TyKind::Error
            | TyKind::Pending
            | TyKind::Var(..) => {}
        }
    }
}

impl BodyLowering<'_> {
    /// The closure of a local function or lambda `body` this body declares.
    pub(super) fn local_captured_type_parameters(&self, body: &FirBody) -> Box<[Ty]> {
        captured_type_parameters(body, self.index, &|callee| {
            self.published_local_callables
                .get(&callee)
                .map(|realization| realization.captured_type_parameters.clone())
        })
    }

    /// The declarations of every type parameter the closure of the lambda `body` mentions, in the
    /// order that closure first sees them, leaving out one no declaration in scope names. The lambda's method stays signed without generics; a
    /// target that gives the lambda a generic frame declares these.
    pub(super) fn lambda_closure_type_parameters(&self, body: &FirBody) -> Vec<IrTypeParameter> {
        self.local_captured_type_parameters(body)
            .iter()
            .filter_map(|&ty| self.declared_type_parameter(ty))
            .collect()
    }

    /// The declarations of the type parameters `types` name, leaving out one no declaration in
    /// scope names.
    pub(super) fn declared_type_parameters_named_by(
        &self,
        types: impl IntoIterator<Item = Ty>,
    ) -> Vec<IrTypeParameter> {
        named_type_parameters(self.index, types)
            .into_iter()
            .filter_map(|ty| self.declared_type_parameter(ty))
            .collect()
    }

    /// Sign the lifted `function` with the type parameters it captures, then its own.
    pub(super) fn attach_local_type_parameters(
        &mut self,
        function: crate::ir::FunId,
        body: &FirBody,
        captured: &[Ty],
    ) {
        let mut type_params = captured
            .iter()
            .map(|&ty| IrTypeParameter {
                captured_from_enclosing: true,
                ..self.captured_type_parameter(ty)
            })
            .collect::<Vec<_>>();
        type_params.extend(body.type_parameters().iter().map(|parameter| {
            let bounds: Vec<(Ty, bool)> = parameter
                .bounds
                .iter()
                .map(|bound| (bound.ty.get(), bound.is_interface))
                .collect();
            IrTypeParameter {
                name: parameter.name.to_string(),
                semantic_name: parameter.semantic_name.to_string(),
                erased_upper_bound: crate::ir::erased_upper_bound(&bounds),
                bounds,
                variance: crate::types::TypeVariance::Invariant,
                reified: parameter.reified,
                captured_from_enclosing: false,
            }
        }));
        if type_params.is_empty() {
            return;
        }
        let signature = &self.ir.functions[function as usize];
        let generic = IrGenericSig {
            type_params,
            params: signature.params.clone(),
            ret: Some(signature.ret),
            supers: Vec::new(),
        };
        self.ir.signatures.insert(function, generic);
    }

    /// The declaration of a captured type parameter: a module declaration's, or the one an
    /// enclosing local function signs.
    fn captured_type_parameter(&self, ty: Ty) -> IrTypeParameter {
        let TyKind::TyParam(semantic_name, _) = ty.kind() else {
            unreachable!("a closure captures type parameters only");
        };
        self.declared_type_parameter(ty).unwrap_or_else(|| {
            panic!("captured type parameter {semantic_name} has a declaration in scope")
        })
    }

    /// The declaration of the type parameter `ty` names, when this lowering can see one.
    fn declared_type_parameter(&self, ty: Ty) -> Option<IrTypeParameter> {
        let TyKind::TyParam(semantic_name, _) = ty.kind() else {
            return None;
        };
        super::generics::module_type_parameter(self.index, semantic_name.as_str()).or_else(|| {
            self.published_local_callables
                .values()
                .filter_map(|realization| self.ir.signatures.get(&realization.function))
                .flat_map(|signature| &signature.type_params)
                .find(|parameter| parameter.semantic_name == semantic_name)
                .cloned()
        })
    }
}
