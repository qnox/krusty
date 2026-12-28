//! Kotlin/Wasm's `getContinuation` and `suspendOrReturn` are recognized by their exact
//! declaration, and no other declaration is taken for them.

use super::super::continuation_intrinsics::{
    authenticate, is_coroutine_context, ContinuationIntrinsic,
};
use super::demo_package::operator;
use crate::fir::ResolvedParameterIdentity;
use crate::libraries::{
    CompilerIntrinsic, ExternalCallableKind, GenericSig, KlibBodyCallable, KlibBodyCallableShape,
    KlibBodyDeclarationModifiers, KlibDeclarationSignature, KlibDependencyCallable,
};
use crate::metadata::semantic::KotlinModality;
use crate::types::{SemanticCallableOwner, Ty, TyParamName};

const FORMAL: &str = "T";

fn any() -> Ty {
    Ty::nullable(Ty::obj("kotlin/Any"))
}

fn formal() -> Ty {
    Ty::ty_param(FORMAL, any())
}

fn continuation(argument: Ty) -> Ty {
    Ty::obj_args("kotlin/coroutines/Continuation", &[argument])
}

/// One declaration of `package` the test varies a single fact of.
struct Declaration {
    package: &'static str,
    name: &'static str,
    kind: ExternalCallableKind,
    suspend: bool,
    inline: bool,
    params: Vec<Ty>,
    ret: Ty,
    formals: usize,
    intrinsic: Option<CompilerIntrinsic>,
}

impl Declaration {
    fn current() -> Self {
        Self {
            package: "kotlin/wasm/internal",
            name: "getContinuation",
            kind: ExternalCallableKind::TopLevel,
            suspend: false,
            inline: false,
            params: Vec::new(),
            ret: continuation(formal()),
            formals: 1,
            intrinsic: None,
        }
    }

    fn coroutine_context() -> Self {
        Self {
            package: "kotlin/coroutines",
            name: "coroutineContext",
            ret: Ty::obj("kotlin/coroutines/CoroutineContext"),
            formals: 0,
            intrinsic: Some(CompilerIntrinsic::CoroutineContext),
            ..Self::current()
        }
    }

    fn suspend_or_return() -> Self {
        Self {
            name: "suspendOrReturn",
            suspend: true,
            params: vec![any()],
            ret: formal(),
            ..Self::current()
        }
    }

    fn with_callable<R>(&self, check: impl FnOnce(KlibBodyCallable<'_>) -> R) -> R {
        let package = self.package.split('/').collect::<Vec<_>>();
        let identity = KlibDependencyCallable {
            module: "kotlin".to_owned(),
            declaration: KlibDeclarationSignature::Public(
                operator(&package, None, self.name, &[]).0,
            ),
        };
        let identities = (0..self.params.len())
            .map(|ordinal| ResolvedParameterIdentity::Source(format!("p{ordinal}").into()))
            .collect::<Vec<_>>();
        let formals = vec![TyParamName::new(FORMAL); self.formals];
        let generic = GenericSig {
            formal_bounds: vec![Vec::new(); self.formals],
            formals,
            receiver: None,
            params: self.params.clone(),
            ret: self.ret,
            return_policy: Default::default(),
        };
        let callable = KlibBodyCallable::new(
            KlibBodyCallableShape {
                class_contract: None,
                accessor: None,
                contract: None,
                name: self.name,
                compiled_parameters: None,
                kind: self.kind,
                visibility: crate::types::Visibility::Public,
                semantic_role: None,
                params: &self.params,
                ret: self.ret,
                parameter_identities: &identities,
                context_count: 0,
                vararg_index: None,
                parameter_defaults: None,
                generic_signature: Some(&generic),
                type_parameters: &[],
                reified_type_parameter_ordinals: &[],
                inline_modifiers: &[],
                compiler_intrinsic: self.intrinsic,
                range_construction: None,
                declaration_modifiers: Some(KlibBodyDeclarationModifiers {
                    is_inline: self.inline,
                    has_reified_type_parameters: false,
                    is_suspend: self.suspend,
                    is_external: false,
                    property_is_external: false,
                    modality: KotlinModality::Final,
                }),
            },
            None,
            None,
            Some(SemanticCallableOwner::Package(crate::types::type_name(
                self.package,
            ))),
            Some(&identity),
        )
        .expect("a signed declaration");
        check(callable)
    }

    fn authenticated(&self) -> Option<ContinuationIntrinsic> {
        self.with_callable(|callable| {
            authenticate(callable)
                .expect("a recognized declaration has a valid contract")
                .map(|call| call.operation)
        })
    }
}

#[test]
fn wasms_continuation_pair_is_recognized_by_its_exact_declaration() {
    assert_eq!(
        Declaration::current().authenticated(),
        Some(ContinuationIntrinsic::Current)
    );
    assert_eq!(
        Declaration::suspend_or_return().authenticated(),
        Some(ContinuationIntrinsic::ReturnIfSuspended)
    );
}

#[test]
fn another_declaration_is_not_taken_for_a_continuation_intrinsic() {
    type DeclarationChange = (&'static str, fn(&mut Declaration));
    let changes: [DeclarationChange; 8] = [
        ("another package", |d| d.package = "kotlin/coroutines"),
        ("another name", |d| d.name = "currentContinuation"),
        ("a member", |d| d.kind = ExternalCallableKind::Member),
        ("an inline function", |d| d.inline = true),
        ("a suspend getContinuation", |d| d.suspend = true),
        ("another result", |d| d.ret = formal()),
        ("a parameter", |d| d.params = vec![any()]),
        ("no type parameter", |d| d.formals = 0),
    ];
    for (what, change) in changes {
        let mut declaration = Declaration::current();
        change(&mut declaration);
        assert_eq!(declaration.authenticated(), None, "{what}");
    }
    let mut not_suspend = Declaration::suspend_or_return();
    not_suspend.suspend = false;
    assert_eq!(
        not_suspend.authenticated(),
        None,
        "a non-suspend suspendOrReturn"
    );
    let mut concrete = Declaration::suspend_or_return();
    concrete.ret = Ty::obj("kotlin/Int");
    assert_eq!(
        concrete.authenticated(),
        None,
        "a concrete suspendOrReturn result"
    );
}

#[test]
fn the_coroutine_context_getter_is_recognized_by_its_authenticated_intrinsic() {
    assert_eq!(
        Declaration::coroutine_context().with_callable(is_coroutine_context),
        Ok(true)
    );
    assert_eq!(
        Declaration {
            intrinsic: None,
            ..Declaration::coroutine_context()
        }
        .with_callable(is_coroutine_context),
        Ok(false),
        "a getter that is not the intrinsic"
    );
}

#[test]
fn the_coroutine_context_intrinsic_declines_another_call_shape() {
    for (what, change) in [
        (
            "a member",
            (|d| d.kind = ExternalCallableKind::Member) as fn(&mut Declaration),
        ),
        ("a parameter", |d| d.params = vec![any()]),
        ("another result", |d| d.ret = any()),
    ] {
        let mut declaration = Declaration::coroutine_context();
        change(&mut declaration);
        assert!(
            declaration.with_callable(is_coroutine_context).is_err(),
            "{what}"
        );
    }
}
