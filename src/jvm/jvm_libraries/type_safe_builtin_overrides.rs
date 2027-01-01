//! A Java method that overrides a type-safe Kotlin collection declaration.
//!
//! `java.util.Deque` redeclares `contains(Object)` and `remove(Object)`, and `java.util.HashMap`
//! declares `get(Object)`. Each is the JVM realization of a Kotlin collection declaration with a
//! special generic signature (`Collection.contains(element: E)`, `Map.get(key: K)`), whose
//! parameters Java erases to `Object`. kotlinc's Java scope reads such a method as an override of
//! that declaration and gives it the declaration's parameter and result types, substituted through
//! the Java class's own supertypes (`Deque<E>.contains(element: E)`, `HashMap<K, V>.get(key: K): V?`). The provider applies the same rule
//! while the method is still a classfile member, so core resolution sees one Kotlin declaration
//! shape whichever classifier, Java or Kotlin, declared it.
//!
//! An override takes the declaration's result nullability unless Java annotates the method's result.

use super::java_nullability::java_type_nullability;
use super::{parse_class_gsig, JvmLibraries};
use crate::jvm::classreader::ClassInfo;
use crate::jvm::mapped_builtin_declarations::{
    collection_bridge_policy_for_declaration, MappedBuiltinMemberKind,
};
use crate::jvm::JavaNullability;
use crate::libraries::{GenericSig, LibraryMember};
use crate::types::{ty_subst, Ty, TypeName};

/// One Java method's classfile identity, with the declared nullability of its parameters.
pub(super) struct JavaMethod<'a> {
    pub(super) name: &'a str,
    pub(super) descriptor: &'a str,
    pub(super) parameter_nullability: &'a [Option<JavaNullability>],
    pub(super) return_nullability: Option<JavaNullability>,
}

/// A Java method read as the override of a type-safe builtin declaration.
pub(super) struct TypeSafeOverride {
    /// The declaration's parameter types as the class applies them.
    pub(super) params: Vec<Ty>,
    /// The declaration's result type as the class applies it, when the declaration makes it
    /// nullable (`Map<K, V>.get` is `V?`). A non-null declared result (`getOrDefault` is `V`)
    /// leaves the Java result flexible, which is why kotlinc still checks it.
    pub(super) ret: Option<Ty>,
    /// The class also declares the method `params` spell out, which then stands for the override
    /// on its own: kotlinc hides the erased `contains(Object)` of `Collection<String>` beside an
    /// explicit `contains(String)`, so a call sees one candidate.
    pub(super) hidden: bool,
}

fn is_shadowed_by_explicit_declaration(
    class: &ClassInfo,
    method: &JavaMethod<'_>,
    params: &[Ty],
) -> bool {
    class.methods.iter().any(|other| {
        other.name == method.name
            && other.descriptor != method.descriptor
            && !other.is_static()
            && takes_erasure_of(&other.descriptor, params)
    })
}

/// Whether a method with `descriptor` takes exactly the erasures of `params`.
fn takes_erasure_of(descriptor: &str, params: &[Ty]) -> bool {
    let erased = params
        .iter()
        .map(|parameter| crate::jvm::bridge_erasure::bridge_erasure(*parameter))
        .collect::<Vec<_>>();
    let spelled = crate::jvm::names::method_descriptor(&erased, Ty::obj("kotlin/Any"));
    let parameters = |descriptor| {
        crate::jvm::names::parse_method_descriptor(descriptor).map(|(parameters, _)| parameters)
    };
    parameters(&spelled).is_some_and(|wanted| parameters(descriptor) == Some(wanted))
}

/// `descriptor` as a declaration over type parameters erases it: every reference position, and
/// every value parameter, is `Object`.
fn generic_erasure(descriptor: &str) -> Option<String> {
    let (parameters, result) = crate::jvm::names::parse_method_descriptor(descriptor)?;
    const OBJECT: &str = "Ljava/lang/Object;";
    let result = if result.starts_with(['L', '[']) {
        OBJECT
    } else {
        result
    };
    Some(format!("({}){result}", OBJECT.repeat(parameters.len())))
}

impl JvmLibraries {
    /// Gives `member` the parameters of the type-safe collection declaration `method` overrides,
    /// and answers whether the class hides `member` behind an explicit declaration of those
    /// parameters, in which case the provider publishes no member for it.
    pub(super) fn apply_type_safe_builtin_override(
        &self,
        class: &ClassInfo,
        class_bounds: &crate::fx_hash::HashMap<String, Ty>,
        method: JavaMethod<'_>,
        member: &mut LibraryMember,
    ) -> bool {
        let Some(declaration) = self.type_safe_builtin_override_params(class, class_bounds, method)
        else {
            return false;
        };
        if declaration.hidden {
            return true;
        }
        let generic_sig = member.generic_sig.get_or_insert_with(|| GenericSig {
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            receiver: None,
            params: Vec::new(),
            ret: member.ret,
            return_policy: Default::default(),
        });
        generic_sig.params = declaration.params;
        if let Some(ret) = declaration.ret {
            generic_sig.ret = ret;
            member.set_ret_nullable(true);
        }
        false
    }

    /// The type-safe collection declaration that the method `name` of `owner` with JVM `descriptor`
    /// inherits or overrides, with that declaration's own erased descriptor. A method spelling the
    /// declaration's erasure is its realization; a narrower one (`contains(String)` of a
    /// `Set<String>`) overrides it when `owner` applies the declaration to those types.
    pub(super) fn overridden_type_safe_declaration(
        &self,
        owner: TypeName,
        name: &str,
        descriptor: &str,
    ) -> Option<(TypeName, String)> {
        if let Some((declaration, ..)) = self.type_safe_builtin_declaration(owner, name, descriptor)
        {
            return Some((declaration, descriptor.to_owned()));
        }
        let erased = generic_erasure(descriptor).filter(|erased| erased != descriptor)?;
        let class = self.cp.find_name(owner)?;
        let (declaration, ..) = self.type_safe_builtin_declaration(owner, name, &erased)?;
        let applied = self.type_safe_builtin_override_params(
            &class,
            &self.member_class_formal_bounds(&class),
            JavaMethod {
                name,
                descriptor: &erased,
                parameter_nullability: &[],
                return_nullability: None,
            },
        )?;
        takes_erasure_of(descriptor, &applied.params).then_some((declaration, erased))
    }

    /// The type-safe collection declaration `method` overrides, with its parameter types as `class`
    /// applies them, or `None` when `method` overrides no such declaration.
    ///
    /// A raw supertype (`implements Deque`) applies no arguments; the method then keeps its erased
    /// Java parameters, which is what the raw supertype's substitution would give.
    fn type_safe_builtin_override_params(
        &self,
        class: &ClassInfo,
        class_bounds: &crate::fx_hash::HashMap<String, Ty>,
        method: JavaMethod<'_>,
    ) -> Option<TypeSafeOverride> {
        let (declaration_owner, parameters, result) =
            self.type_safe_builtin_declaration(class.this_class, method.name, method.descriptor)?;
        let formals = class
            .signature
            .as_deref()
            .and_then(parse_class_gsig)
            .map(|(formals, _, _)| formals)
            .unwrap_or_default();
        let own_arguments = formals
            .iter()
            .map(|formal| Some(Ty::ty_param(formal, *class_bounds.get(formal)?)))
            .collect::<Option<Vec<_>>>()?;
        // A class that purely implements the declaration's interface states its arguments
        // rigidly, so the override takes the declaration's types exactly. Any other Java class
        // reaches the declaration through its own edges, whose arguments stay flexible.
        let bounds = formals
            .iter()
            .map(|formal| class_bounds.get(formal).map(|bound| vec![*bound]))
            .collect::<Option<Vec<_>>>()?;
        let rigid = crate::jvm::pure_implementations::purely_implemented_supertypes(
            class.this_class,
            &class.annotations,
            &formals,
            &bounds,
            self.concurrent_map_purely_implemented,
        )
        .into_iter()
        .find_map(|supertype| self.receiver_type_application_name(supertype, declaration_owner));
        let is_rigid = rigid.is_some();
        let (_, arguments) = match rigid {
            Some(application) => application,
            None => self.receiver_type_application_name(
                Ty::obj_args_name(class.this_class, &own_arguments),
                declaration_owner,
            )?,
        };
        let declaration_formals = self
            .cp
            .builtin_class_signature_name(declaration_owner)?
            .formals;
        if arguments.len() != declaration_formals.len() {
            return None;
        }
        let bindings: crate::fx_hash::HashMap<String, Ty> =
            declaration_formals.into_iter().zip(arguments).collect();
        let params = parameters
            .into_iter()
            .enumerate()
            .map(|(index, parameter)| {
                let parameter = ty_subst(parameter, &bindings);
                // An unqualified Java parameter is flexible, except where the class purely
                // implements the declaration's interface (`ConcurrentHashMap.remove(key, value)`).
                match method.parameter_nullability.get(index).copied().flatten() {
                    None if is_rigid => parameter,
                    nullability => java_type_nullability(parameter, nullability),
                }
            })
            .collect::<Vec<_>>();
        let hidden = is_shadowed_by_explicit_declaration(class, &method, &params);
        // An annotation on the Java method's own result states its nullability instead.
        let ret = Some(ty_subst(result, &bindings))
            .filter(|ret| ret.is_nullable() && method.return_nullability.is_none());
        Some(TypeSafeOverride {
            params,
            ret,
            hidden,
        })
    }

    /// The Kotlin collection declaration with a special generic signature that a method named
    /// `name` with JVM `descriptor` realizes in `class`'s hierarchy, and its declared parameters.
    /// The Java hierarchy only names the mapped collection interfaces; the declarations and their
    /// Kotlin inheritance come from `.kotlin_builtins`.
    fn type_safe_builtin_declaration(
        &self,
        class: TypeName,
        name: &str,
        descriptor: &str,
    ) -> Option<(TypeName, Vec<Ty>, Ty)> {
        let mut seen = crate::fx_hash::HashSet::default();
        let mut pending = std::collections::VecDeque::from([class]);
        while let Some(owner) = pending.pop_front() {
            if !seen.insert(owner) {
                continue;
            }
            if let Some(face) =
                crate::jvm::jvm_class_map::jvm_collection_to_kotlin_mutable_type_name(owner)
            {
                if let Some(declaration) =
                    self.builtin_type_safe_declaration(face, name, descriptor)
                {
                    return Some(declaration);
                }
            }
            if let Some(class) = self.cp.find_name(owner) {
                pending.extend(class.interfaces.iter_ids().chain(class.super_class));
            }
        }
        None
    }

    /// The nearest declaration in `face`'s builtins hierarchy that is type-safe: it carries a bridge
    /// policy row, or it is `@PlatformDependent` (`MutableMap.remove(key, value)`, which only the
    /// JDK's own `remove(Object, Object)` realizes and which has no bridge).
    fn builtin_type_safe_declaration(
        &self,
        face: TypeName,
        name: &str,
        descriptor: &str,
    ) -> Option<(TypeName, Vec<Ty>, Ty)> {
        let mut seen = crate::fx_hash::HashSet::default();
        let mut pending = std::collections::VecDeque::from([face]);
        while let Some(current) = pending.pop_front() {
            if !seen.insert(current) {
                continue;
            }
            let declaration = self
                .cp
                .decoded_builtin_members_name(current)
                .into_iter()
                .find(|member| {
                    member.kind == MappedBuiltinMemberKind::Function
                        && member.source_name == name
                        && member.physical_name == name
                        && member.descriptor == descriptor
                });
            if let Some(declaration) = declaration.filter(|declaration| {
                declaration.platform_dependent
                    || collection_bridge_policy_for_declaration(
                        current,
                        name,
                        descriptor,
                        MappedBuiltinMemberKind::Function,
                    )
                    .is_some()
            }) {
                return Some((
                    current,
                    declaration.generic_sig.params,
                    declaration.generic_sig.ret,
                ));
            }
            pending.extend(self.cp.builtin_supertypes_name(current).iter_ids());
        }
        None
    }
}
