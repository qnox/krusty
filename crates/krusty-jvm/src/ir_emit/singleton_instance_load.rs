//! Which JVM field a singleton value loads while one class is being emitted.
//!
//! The published field of an interface companion is the interface's `Companion` field. That field
//! is assigned only after the companion `<clinit>` returns. An initializer that runs there and
//! the classes it declares load `$$INSTANCE`, which that `<clinit>` stores first.

use crate::private_static_access::StaticOwner;
use krusty::ir::{ClassId, FunId, IrClass, IrEnclosure, IrFile};
use krusty::types::TypeName;

/// The field a resolved singleton publishes for callers outside its own class.
pub(super) struct PublishedSingleton {
    pub(super) owner: TypeName,
    pub(super) field: String,
}

pub(super) fn published_singleton(
    ir: &IrFile,
    classifier: TypeName,
    dependency: Option<(TypeName, String)>,
) -> Option<PublishedSingleton> {
    if let Some(declaration) = ir.referenced_module_classifiers.get(&classifier).copied() {
        if !declaration.singleton {
            return None;
        }
        return Some(if let Some(owner) = declaration.companion_owner {
            PublishedSingleton {
                owner,
                field: crate::companion_storage::field_name(owner, classifier).to_owned(),
            }
        } else {
            PublishedSingleton {
                owner: classifier,
                field: "INSTANCE".to_string(),
            }
        });
    }
    if let Some(class) = ir
        .classes
        .iter()
        .find(|class| class.fq_name == classifier && class.is_singleton())
    {
        return Some(if class.is_companion {
            let owner = crate::companion_storage::holder(ir, classifier)?;
            PublishedSingleton {
                owner,
                field: crate::companion_storage::field_name(owner, classifier).to_owned(),
            }
        } else {
            PublishedSingleton {
                owner: classifier,
                field: "INSTANCE".to_string(),
            }
        });
    }
    dependency.map(|(owner, field)| PublishedSingleton { owner, field })
}

/// The interface companion whose `$$INSTANCE` code of `owner` loads for a self-read.
///
/// Any class enclosed in an interface companion's own initialization or bodies (constructors,
/// companion-owned initializers, methods, nested classes, and nested objects/lambdas) can run
/// before the interface publishes its `Companion` field, so it loads `$$INSTANCE`. A class in a
/// fieldless companion initializer hoisted onto the interface runs after publication and reads the
/// published field instead.
pub(super) fn self_companion(ir: &IrFile, owner: Option<StaticOwner>) -> Option<TypeName> {
    let StaticOwner::Class(name) = owner? else {
        return None;
    };
    let mut current = ir.class_id_by_name(name)?;
    for _ in 0..=ir.classes.len() {
        let class = ir.classes.get(current as usize)?;
        if super::companion_of_interface(ir, class) {
            return Some(class.fq_name);
        }
        current = enclosing_class_id(ir, class)?;
    }
    None
}

fn enclosing_class_id(ir: &IrFile, class: &IrClass) -> Option<ClassId> {
    let Some(mut enclosure) = class.enclosure else {
        return class
            .fq_name
            .nested_owner()
            .and_then(|parent| ir.class_id_by_name(parent));
    };
    for _ in 0..=ir.functions.len() {
        match enclosure {
            IrEnclosure::Lambda(function) => {
                enclosure = ir.lambda_written_in(function)?;
            }
            IrEnclosure::ClassInitializer(enclosing) => {
                let companion = ir.classes.get(enclosing as usize)?;
                if companion.is_companion {
                    if let Some(outer_id) = crate::companion_storage::holder(ir, companion.fq_name)
                        .and_then(|outer| ir.class_id_by_name(outer))
                    {
                        let outer = ir.classes.get(outer_id as usize)?;
                        if super::is_jvm_interface(outer)
                            && crate::companion::outer_runs_companion_initializer(
                                ir,
                                outer,
                                enclosing,
                                |_| false,
                            )
                        {
                            return Some(outer_id);
                        }
                    }
                }
                return Some(enclosing);
            }
            IrEnclosure::Constructor {
                class: enclosing, ..
            }
            | IrEnclosure::DefaultConstructor {
                class: enclosing, ..
            }
            | IrEnclosure::Classifier(enclosing) => return Some(enclosing),
            IrEnclosure::Function(function)
            | IrEnclosure::DefaultFunction(function)
            | IrEnclosure::VersionWrapper { function, .. } => {
                if let Some(owner) = function_owner_class(ir, function) {
                    return Some(owner);
                }
                enclosure = ir.lambda_written_in(function)?;
            }
            IrEnclosure::PropertyAccessor { property, setter } => {
                let function = super::enclosure::realized_property_accessor(ir, property, setter)?;
                return function_owner_class(ir, function);
            }
            IrEnclosure::File => return None,
        }
    }
    None
}

fn function_owner_class(ir: &IrFile, function: FunId) -> Option<ClassId> {
    let owner = ir
        .functions
        .get(function as usize)?
        .dispatch_receiver
        .or_else(|| {
            ir.jvm_suspend_impl_bodies
                .get(&function)
                .map(|&(owner, _)| owner)
        })
        .or_else(|| {
            ir.classes
                .iter()
                .find(|class| class.methods.contains(&function))
                .map(|class| class.fq_name)
        })?;
    ir.class_id_by_name(owner)
}

pub(super) fn loaded_instance(
    self_companion: Option<TypeName>,
    singleton: TypeName,
    published: PublishedSingleton,
) -> (TypeName, String) {
    if self_companion.is_some_and(|companion| companion == singleton) {
        (singleton, "$$INSTANCE".to_string())
    } else {
        (published.owner, published.field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::types::type_name;

    fn published_interface_field() -> PublishedSingleton {
        PublishedSingleton {
            owner: type_name("Test"),
            field: "Companion".to_string(),
        }
    }

    #[test]
    fn an_interface_companion_loads_its_own_instance_field() {
        let companion = type_name("Test$Companion");
        let (owner, field) =
            loaded_instance(Some(companion), companion, published_interface_field());
        assert_eq!(owner, companion);
        assert_eq!(field, "$$INSTANCE");
    }

    #[test]
    fn an_external_caller_loads_the_published_companion_field() {
        let companion = type_name("Test$Companion");
        let interface = type_name("Test");
        let (owner, field) = loaded_instance(None, companion, published_interface_field());
        assert_eq!(owner, interface);
        assert_eq!(field, "Companion");
    }

    #[test]
    fn a_fieldless_initializer_object_uses_the_published_interface_companion() {
        use krusty::ir::IrClass;
        let mut ir = IrFile::default();
        let interface_name = type_name("Test");
        let companion_name = type_name("Test$Companion");
        let mut interface = IrClass::synthetic(interface_name);
        interface.is_interface = true;
        interface.companion_class = Some(companion_name);
        ir.add_class(interface);
        let mut companion = IrClass::synthetic(companion_name);
        companion.is_companion = true;
        let companion_id = ir.add_class(companion);
        let anonymous_name = type_name("Test$Companion$anonObject$1");
        let mut anonymous = IrClass::synthetic(anonymous_name);
        anonymous.enclosure = Some(IrEnclosure::ClassInitializer(companion_id));
        ir.add_class(anonymous);
        let mut holder = IrClass::synthetic(type_name("Holder"));
        holder.companion_class = Some(type_name("Holder$Companion"));
        ir.add_class(holder);
        let class_companion = type_name("Holder$Companion");
        let mut class_companion_class = IrClass::synthetic(class_companion);
        class_companion_class.is_companion = true;
        ir.add_class(class_companion_class);

        assert_eq!(
            self_companion(&ir, Some(StaticOwner::Class(companion_name))),
            Some(companion_name)
        );
        assert_eq!(
            self_companion(&ir, Some(StaticOwner::Class(anonymous_name))),
            None
        );
        assert_eq!(self_companion(&ir, Some(StaticOwner::Facade)), None);
        assert_eq!(
            self_companion(&ir, Some(StaticOwner::Class(interface_name))),
            None
        );
        assert_eq!(
            self_companion(&ir, Some(StaticOwner::Class(class_companion))),
            None
        );
    }

    #[test]
    fn another_singleton_inside_the_companion_keeps_its_published_field() {
        let other = type_name("Other");
        let (owner, field) = loaded_instance(
            Some(type_name("Test$Companion")),
            other,
            PublishedSingleton {
                owner: other,
                field: "INSTANCE".to_string(),
            },
        );
        assert_eq!(owner, other);
        assert_eq!(field, "INSTANCE");
    }

    #[test]
    fn interface_companion_enclosed_classes_load_the_companion_instance() {
        use krusty::ir::{IrClass, IrFunction};
        use krusty::types::Ty;

        let mut ir = IrFile::default();
        let interface_name = type_name("Test");
        let companion_name = type_name("Test$Companion");
        let mut interface = IrClass::synthetic(interface_name);
        interface.is_interface = true;
        interface.companion_class = Some(companion_name);
        ir.add_class(interface);

        let mut companion = IrClass::synthetic(companion_name);
        companion.is_companion = true;
        let companion_method = ir.add_fun(IrFunction {
            name: "make".to_string(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: None,
            is_static: false,
            dispatch_receiver: Some(companion_name),
            param_checks: Vec::new(),
        });
        companion.methods.push(companion_method);
        let companion_id = ir.add_class(companion);

        let ctor_anon_name = type_name("Test$Companion$1");
        let mut ctor_anon = IrClass::synthetic(ctor_anon_name);
        ctor_anon.enclosure = Some(IrEnclosure::Constructor {
            class: companion_id,
            ordinal: 0,
        });
        let invoke_fn = ir.add_fun(IrFunction {
            name: "invoke".to_string(),
            params: Vec::new(),
            ret: Ty::String,
            body: None,
            is_static: false,
            dispatch_receiver: Some(ctor_anon_name),
            param_checks: Vec::new(),
        });
        ctor_anon.methods.push(invoke_fn);
        ir.add_class(ctor_anon);

        let nested_ctor_anon_name = type_name("Test$Companion$1$invoke$1");
        let mut nested_ctor_anon = IrClass::synthetic(nested_ctor_anon_name);
        nested_ctor_anon.enclosure = Some(IrEnclosure::Function(invoke_fn));
        ir.add_class(nested_ctor_anon);

        let method_anon_name = type_name("Test$Companion$make$1");
        let mut method_anon = IrClass::synthetic(method_anon_name);
        method_anon.enclosure = Some(IrEnclosure::Function(companion_method));
        ir.add_class(method_anon);

        let nested_class_name = type_name("Test$Companion$Nested");
        let nested_class = IrClass::synthetic(nested_class_name);
        ir.add_class(nested_class);

        for enclosed in [
            ctor_anon_name,
            nested_ctor_anon_name,
            method_anon_name,
            nested_class_name,
        ] {
            assert_eq!(
                self_companion(&ir, Some(StaticOwner::Class(enclosed))),
                Some(companion_name),
                "expected {enclosed} to load {companion_name}.$$INSTANCE"
            );
        }
    }
}
