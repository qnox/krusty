//! The declarations of a `.kotlin_builtins` classifier as the fragment states them: its
//! constructors as classless library members, and its own members for a consumer that shows
//! declarations.

use super::{Classpath, Ty, TypeName};
use crate::libraries::{
    DeclaredConstructor, DeclaredFunction, DeclaredMembers, DeclaredParameter, DeclaredProperty,
};

pub(super) struct BuiltinConstructor {
    pub(super) params: Vec<Ty>,
    pub(super) param_names: Vec<String>,
    pub(super) param_defaults: Vec<bool>,
    pub(super) vararg: Option<usize>,
    pub(super) visibility: crate::types::Visibility,
}

pub(super) fn constructors_from_metadata(
    constructors: Vec<super::super::metadata::BuiltinConstructor>,
    resolve: impl Fn(&super::super::metadata::BuiltinTy) -> Ty,
) -> Vec<BuiltinConstructor> {
    constructors
        .into_iter()
        .map(|constructor| BuiltinConstructor {
            params: constructor.params.iter().map(&resolve).collect(),
            param_names: constructor.param_names,
            param_defaults: constructor.param_defaults,
            vararg: constructor.vararg,
            visibility: constructor.visibility,
        })
        .collect()
}

/// What a classless builtin declares beyond its members: its own annotations, and the entries of
/// an enum in declaration order.
pub(super) struct BuiltinDeclaredFacts {
    pub(super) annotations: Vec<crate::metadata::semantic::AnnotationApplication>,
    pub(super) enum_entries: Vec<String>,
}

impl
    From<(
        Vec<crate::metadata::semantic::AnnotationApplication>,
        Vec<String>,
    )> for BuiltinDeclaredFacts
{
    fn from(
        (annotations, enum_entries): (
            Vec<crate::metadata::semantic::AnnotationApplication>,
            Vec<String>,
        ),
    ) -> Self {
        Self {
            annotations,
            enum_entries,
        }
    }
}

impl Classpath {
    /// The annotations a Kotlin builtin classifier declares on itself.
    pub fn builtin_class_annotations(
        &self,
        internal: TypeName,
    ) -> Vec<crate::metadata::semantic::AnnotationApplication> {
        let file = self.builtins_file_for_package(Self::builtins_package_for(internal));
        file.canonical_name(internal)
            .and_then(|canonical| file.get_name(canonical))
            .map(|class| class.declared.annotations.clone())
            .unwrap_or_default()
    }

    /// Constructors declared by a classless Kotlin builtin. Their descriptor is deliberately empty:
    /// the declaration is semantic metadata, while a backend intrinsic owns the platform realization
    /// (`Array(size, init)` has no JVM `<init>` method).
    pub fn builtin_constructors_name(
        &self,
        internal: TypeName,
    ) -> Vec<crate::libraries::LibraryMember> {
        let file = self.builtins_file_for_package(Self::builtins_package_for(internal));
        let Some(class) = file.get_name(internal) else {
            return Vec::new();
        };
        // The class's own type parameters are the constructor's: `AtomicReference("x")` infers
        // `AtomicReference<String>`.
        let formals = class
            .formals
            .iter()
            .map(crate::types::TyParamName::from)
            .collect::<Vec<_>>();
        let result = Ty::obj_args_name(
            internal,
            &class
                .formals
                .iter()
                .zip(&class.formal_bounds)
                .map(|(formal, bounds)| {
                    Ty::ty_param(
                        formal,
                        bounds
                            .first()
                            .copied()
                            .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any"))),
                    )
                })
                .collect::<Vec<_>>(),
        );
        class
            .constructors
            .iter()
            .map(|constructor| {
                let mut member = crate::libraries::LibraryMember::new(
                    "<init>".to_string(),
                    constructor.params.clone(),
                    Ty::Unit,
                    String::new(),
                );
                member.visibility = constructor.visibility;
                member.generic_sig = Some(crate::libraries::GenericSig {
                    formals: formals.clone(),
                    formal_bounds: class.formal_bounds.clone(),
                    receiver: None,
                    params: constructor.params.clone(),
                    ret: result,
                    return_policy: Default::default(),
                });
                member.call_sig = crate::libraries::CallSig::metadata_member(
                    constructor.params.len(),
                    constructor.param_names.clone(),
                    constructor.param_defaults.clone(),
                    constructor.vararg,
                );
                member
            })
            .collect()
    }

    /// The entries a classless Kotlin builtin enum (`kotlin.annotation.AnnotationTarget`) declares,
    /// in declaration order.
    pub fn builtin_enum_entries(&self, internal: TypeName) -> Vec<String> {
        let file = self.builtins_file_for_package(Self::builtins_package_for(internal));
        file.get_name(internal)
            .map(|class| class.declared.enum_entries.clone())
            .unwrap_or_default()
    }

    /// The source parameter lists of the constructors a classless Kotlin builtin declares, as the
    /// metadata path publishes them for a class read from a class file. An annotation builtin
    /// (`kotlin.annotation.Target`) is applied through them.
    pub fn builtin_constructor_parameter_lists(
        &self,
        internal: TypeName,
    ) -> Vec<crate::libraries::ParamList> {
        let file = self.builtins_file_for_package(Self::builtins_package_for(internal));
        let Some(class) = file.get_name(internal) else {
            return Vec::new();
        };
        class
            .constructors
            .iter()
            .map(|constructor| crate::libraries::ParamList {
                visibility: constructor.visibility,
                names: constructor.param_names.clone(),
                defaults: constructor.param_defaults.as_slice().into(),
                types: constructor.params.clone(),
                recv_fun: Vec::new().into(),
                vararg: constructor.vararg,
                annotation: None,
            })
            .collect()
    }

    /// The members the Kotlin builtin `internal` declares, in fragment order. `None` when the
    /// fragment declares no such classifier, or when the classifier declares a nested one: the
    /// fragment keeps nested classifiers in no order.
    pub(in crate::jvm) fn builtin_declared_members(
        &self,
        internal: TypeName,
    ) -> Option<DeclaredMembers> {
        let file = self.builtins_file_for_package(Self::builtins_package_for(internal));
        let class = file.get_name(internal)?;
        if file
            .classes
            .keys()
            .any(|name| name.nested_owner() == Some(internal))
        {
            return None;
        }
        let parameters =
            |types: &[Ty], names: &[String], defaults: &[bool], vararg: Option<usize>| {
                types
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| {
                        DeclaredParameter::new(
                            names.get(index)?.clone(),
                            *ty,
                            vararg == Some(index),
                            *defaults.get(index)?,
                        )
                    })
                    .collect::<Option<Vec<_>>>()
            };
        let mut members = DeclaredMembers {
            functions: Vec::new(),
            properties: Vec::new(),
            static_properties: Vec::new(),
            constructors: class
                .constructors
                .iter()
                .map(|constructor| {
                    Some(DeclaredConstructor {
                        parameters: parameters(
                            &constructor.params,
                            &constructor.param_names,
                            &constructor.param_defaults,
                            constructor.vararg,
                        )?,
                        visibility: constructor.visibility,
                    })
                })
                .collect::<Option<_>>()?,
            nested: Vec::new(),
        };
        for member in &class.members {
            let signature = &member.generic_sig;
            let ret = match member.ret_nullable {
                true => Ty::nullable(signature.ret),
                false => signature.ret,
            };
            if member.is_property {
                members.properties.push(DeclaredProperty {
                    name: member.name.clone(),
                    ty: ret,
                    is_var: member.is_var,
                    visibility: member.visibility,
                    modality: member.modality,
                    from_java_method: false,
                    getter_annotations: Vec::new(),
                    annotated: !member.annotations.is_empty(),
                });
            } else {
                members.functions.push(DeclaredFunction {
                    name: member.name.clone(),
                    parameters: parameters(
                        &signature.params,
                        &member.param_names,
                        &member.param_defaults,
                        member.vararg,
                    )?,
                    ret,
                    visibility: member.visibility,
                    modality: member.modality,
                    is_operator: member.is_operator,
                    is_infix: member.is_infix,
                    is_generic: !signature.formals.is_empty(),
                    is_extension: signature.receiver.is_some(),
                    annotated: !member.annotations.is_empty(),
                });
            }
        }
        Some(members)
    }
}
