//! Which classifiers a KLIB-backend program carries as value classes, and how it carries them.
//!
//! What a value class IS comes from the checked declarations the frontend hands a backend — the
//! classifier facts of the module being compiled and of its dependencies — never from a class's
//! shape or from how its name is spelled. So there is one inventory per file: every classifier the
//! IR references, every one their declared underlying types reach in turn, and the underlying type
//! each declares. The traversal over that inventory is the one every backend shares
//! (`crate::value_classes`); what this module adds is the REPRESENTATION POLICY the KLIB backends
//! (Native and Wasm) share, which says when an occurrence travels as its underlying value and when
//! as a box. The policy names no machine fact: it asks only whether the underlying value has a
//! `null` to spare.
//!
//! A single-field `V` always travels as its underlying value when non-null — that is what the
//! shared traversal means by projecting it. A multi-field value class has no singular underlying
//! value, so it is carried as its complete ordinary object layout instead. A `V?` does
//! too when the underlying value is a reference that cannot
//! itself be `null`: the reference's own `null` is then free to mean the outer one. Otherwise —
//! an underlying scalar, which has no `null` to spare, or an underlying that is already nullable —
//! `V?` is a BOX, one object of `V`'s own type holding the value. So is `V` wherever a position
//! does not know it holds a `V` at all: `Any`, a type parameter, an interface.

use crate::fx_hash::HashSet;

use crate::ir::IrFile;
use crate::types::{ClassifierFactSource, Ty, TypeName};
use crate::value_classes::{
    declarations_are_acyclic, project_underlying, underlying_chain_accepts_null,
    RepresentationPolicy, UnderlyingTypes,
};

/// Every value class one file reaches, each with the underlying type its declaration states.
#[derive(Debug, Default)]
pub struct ValueClassInventory {
    declarations: UnderlyingTypes,
    /// The value classes this module's sources declare, in this file or another.
    module_declared: HashSet<TypeName>,
    /// The classes each carried class directly extends, as its carrier recorded them.
    carried_supertypes: crate::fx_hash::HashMap<TypeName, Vec<TypeName>>,
}

/// The KLIB backends' answer to the one question the shared traversal leaves to a backend:
/// whether a NULLABLE occurrence of a value class can travel as its underlying value.
struct KlibRepresentation;

impl RepresentationPolicy for KlibRepresentation {
    fn project_nullable(
        &self,
        _classifier: TypeName,
        underlying: Ty,
        declarations: &UnderlyingTypes,
    ) -> bool {
        // The underlying value's own `null` must be free to mean the outer one, which asks two
        // things of it: that it be a reference, and that nothing below it be nullable already.
        if underlying_chain_accepts_null(underlying, declarations) {
            return false;
        }
        let terminal = project_underlying(underlying, declarations, self);
        !terminal.is_ty_param() && terminal.scalar_value_repr().is_none()
    }
}

/// A class the target carries as a value although its declaration is not a `value class`.
pub struct CarriedClass {
    /// The type the class is carried as.
    pub underlying: Ty,
    /// The classes it directly extends.
    pub ancestors: Vec<TypeName>,
}

/// A library-local class whose recorded supertypes reach it again: a declaration graph no
/// library can state, refused rather than read as an uncarried class.
fn library_local_cycle(ir: &IrFile, start: TypeName) -> Option<TypeName> {
    let mut path = vec![start];
    let mut pending = vec![(start, 0usize)];
    while let Some((class, next)) = pending.pop() {
        let Some(supertype) = ir
            .library_local_class_supertypes(class)
            .and_then(|supertypes| supertypes.get(next))
            .copied()
        else {
            path.pop();
            continue;
        };
        pending.push((class, next + 1));
        if path.contains(&supertype) {
            return Some(supertype);
        }
        if ir.library_local_class_supertypes(supertype).is_some() {
            path.push(supertype);
            pending.push((supertype, 0));
        }
    }
    None
}

/// `classifier` as a carried class when its library declares it as a class `ir` names without
/// lowering and one of its direct supertypes is carried, itself or through such a class. The
/// recorded hierarchy is acyclic, which `inventory_carrying` checks first.
fn carried_through_library_local_supertypes(
    ir: &IrFile,
    carried: &dyn Fn(TypeName) -> Option<CarriedClass>,
    classifier: TypeName,
) -> Option<CarriedClass> {
    let ancestors = ir.library_local_class_supertypes(classifier)?;
    let underlying = ancestors.iter().find_map(|ancestor| {
        carried(*ancestor)
            .or_else(|| carried_through_library_local_supertypes(ir, carried, *ancestor))
            .map(|class| class.underlying)
    })?;
    Some(CarriedClass {
        underlying,
        ancestors: ancestors.to_vec(),
    })
}

impl ValueClassInventory {
    /// The inventory of `ir`, read from the checked declarations in `facts`.
    ///
    /// Two publications of one declaration that disagree, a class the IR marks as a value class
    /// with no checked declaration behind it, and a declaration graph that reaches itself are each
    /// refused rather than resolved by picking one answer.
    pub fn inventory(ir: &IrFile, facts: &dyn ClassifierFactSource) -> Result<Self, String> {
        Self::inventory_carrying(ir, facts, &|_| None)
    }

    /// The inventory of `ir`, also holding as a value each classifier `carried` gives an
    /// underlying type: classes the target carries as a value although their declaration is not a
    /// `value class` ([`super::address_carriers`]).
    pub fn inventory_carrying(
        ir: &IrFile,
        facts: &dyn ClassifierFactSource,
        carried: &dyn Fn(TypeName) -> Option<CarriedClass>,
    ) -> Result<Self, String> {
        let mut pending = crate::ir::referenced_classifiers::referenced_classifier_names(ir);
        // A dependency member is named by its checked signature, and the IR walk above covers
        // the call shapes a JVM needs; a KLIB program also realizes the dependency members its
        // runtime answers, so their signatures are part of what it references.
        for expression in &ir.exprs {
            if let crate::ir::IrExpr::Call { callee, .. } = expression {
                if let crate::ir::Callee::External { params, ret, .. } = &**callee {
                    for ty in params.iter().chain([ret]) {
                        crate::ir::referenced_classifiers::collect_classifier_names(
                            *ty,
                            &mut pending,
                        );
                    }
                }
            }
        }
        // A declaration another file of the module defines is called through the ABI its
        // declared types fix, and the defining file carries those types by its own inventory. So
        // the classifiers they name are this file's to know as well: otherwise a value class
        // projected to its value there would travel as a reference here.
        for property in ir.referenced_module_properties.values() {
            pending.extend(property.owner);
            for ty in property
                .context_parameters
                .iter()
                .chain(&property.extension_receiver)
                .chain([&property.ty])
            {
                crate::ir::referenced_classifiers::collect_classifier_names(*ty, &mut pending);
            }
        }
        for callable in ir.referenced_module_callables.values() {
            pending.extend(callable.owner);
            for ty in callable.parameters.iter().chain([&callable.result]) {
                crate::ir::referenced_classifiers::collect_classifier_names(*ty, &mut pending);
            }
        }
        for constructor in ir.module_constructions.records.values() {
            pending.push(constructor.owner);
            pending.extend(constructor.outer);
            for ty in constructor.parameters.iter() {
                crate::ir::referenced_classifiers::collect_classifier_names(*ty, &mut pending);
            }
        }
        pending.extend(ir.classes.iter().filter_map(|class| {
            (class.is_value && class.ctor_param_count == 1).then_some(class.fq_name)
        }));
        // A library's file-private class this file names but never lowers has no published
        // declaration; the hierarchy its library declares, recorded on the IR, says whether it
        // extends a carried class, and so is carried the same way.
        for classifier in &pending {
            if let Some(cycle) = library_local_cycle(ir, *classifier) {
                return Err(format!(
                    "the library-local class {} is its own supertype",
                    cycle.render()
                ));
            }
        }
        let carried_with_library_local = |classifier| {
            carried(classifier)
                .or_else(|| carried_through_library_local_supertypes(ir, carried, classifier))
        };
        Self::probe(
            pending,
            |classifier| ir.external_value_class_name(classifier).copied(),
            |classifier| {
                ir.classes.iter().any(|class| {
                    class.fq_name == classifier && class.is_value && class.ctor_param_count == 1
                })
            },
            facts,
            &carried_with_library_local,
        )
    }

    /// The value classes among `classes` and every classifier the types in `carried` name, read
    /// from the checked declarations alone: given the module's named classes and what their members
    /// carry, one answer every file shares, which a dispatch numbering that spans files needs.
    pub fn of_module_classes(
        classes: impl IntoIterator<Item = TypeName>,
        carried: impl IntoIterator<Item = Ty>,
        facts: &dyn ClassifierFactSource,
        address_carried: &dyn Fn(TypeName) -> Option<CarriedClass>,
    ) -> Result<Self, String> {
        let mut pending: Vec<TypeName> = classes.into_iter().collect();
        for ty in carried {
            crate::ir::referenced_classifiers::collect_classifier_names(ty, &mut pending);
        }
        Self::probe(pending, |_| None, |_| false, facts, address_carried)
    }

    /// The inventory of `pending` and every value class their declarations reach. `external` is a
    /// declaration the file itself publishes beside `facts`, and `declared_here` says whether the
    /// file lowers a value class of that name, which then must have a declaration.
    fn probe(
        mut pending: Vec<TypeName>,
        external: impl Fn(TypeName) -> Option<Ty>,
        declared_here: impl Fn(TypeName) -> bool,
        facts: &dyn ClassifierFactSource,
        carried: &dyn Fn(TypeName) -> Option<CarriedClass>,
    ) -> Result<Self, String> {
        let mut inventory = Self::default();
        let mut probed = HashSet::default();
        while let Some(classifier) = pending.pop() {
            if !probed.insert(classifier) || is_builtin(classifier) {
                continue;
            }
            let carried_class = carried(classifier);
            let mut declared: Option<Ty> = None;
            for candidate in [
                external(classifier),
                facts.classifier_value_underlying(classifier),
                carried_class.as_ref().map(|class| class.underlying),
            ]
            .into_iter()
            .flatten()
            {
                let candidate = candidate.canonical_semantic();
                match declared {
                    Some(existing) if existing != candidate => {
                        return Err(format!(
                            "a value class declared with two underlying types (`{}`)",
                            classifier.render().replace('/', ".")
                        ));
                    }
                    _ => declared = Some(candidate),
                }
            }
            let Some(underlying) = declared else {
                if declared_here(classifier) {
                    return Err(format!(
                        "a value class with no checked declaration (`{}`)",
                        classifier.render().replace('/', ".")
                    ));
                }
                continue;
            };
            inventory.declarations.insert(classifier, underlying);
            // The classes a carried class extends are carried too: a type parameter bounded by
            // one is the same address in every file, whichever of them names the bound.
            if let Some(class) = carried_class {
                pending.extend(class.ancestors.iter().copied());
                inventory
                    .carried_supertypes
                    .insert(classifier, class.ancestors);
            }
            crate::ir::referenced_classifiers::collect_classifier_names(underlying, &mut pending);
        }
        if !declarations_are_acyclic(&inventory.declarations) {
            return Err("a value class whose underlying type reaches itself".to_string());
        }
        Ok(inventory)
    }

    /// This inventory, also carrying each of `classes` as a value class of the type given: classes
    /// the target holds as a value although their declaration is not a `value class`
    /// ([`super::address_carriers`]). Nothing declares a class twice, so a class the inventory
    /// already knows keeps its own declaration.
    pub fn carrying(mut self, classes: impl IntoIterator<Item = (TypeName, Ty)>) -> Self {
        for (classifier, underlying) in classes {
            self.declarations.entry(classifier).or_insert(underlying);
        }
        self
    }

    /// `ty` as a KLIB backend carries it: a value class projected to its underlying value wherever
    /// the policy says so, anything else unchanged. Still a SEMANTIC type — the carrier is read
    /// from it as from any other.
    pub fn project(&self, ty: Ty) -> Ty {
        if self.declarations.is_empty() {
            return ty;
        }
        project_underlying(ty, &self.declarations, &KlibRepresentation)
    }

    /// The value class `ty` is an UNBOXED occurrence of, or `None` when `ty` travels as itself —
    /// which a boxed `V?` does, being an object like any other.
    pub fn unboxed(&self, ty: Ty) -> Option<TypeName> {
        let classifier = ty.non_null().obj_internal()?;
        (self.declarations.contains_key(&classifier) && self.project(ty) != ty)
            .then_some(classifier)
    }

    /// Whether `classifier` is a class the target carries as a value although its declaration is
    /// not a `value class` ([`super::address_carriers`]).
    pub fn is_carried_class(&self, classifier: TypeName) -> bool {
        self.carried_supertypes.contains_key(&classifier)
    }

    /// The carried classes the carried class `classifier` directly extends.
    pub fn carried_superclasses(
        &self,
        classifier: TypeName,
    ) -> impl Iterator<Item = TypeName> + '_ {
        self.carried_supertypes
            .get(&classifier)
            .into_iter()
            .flatten()
            .copied()
            .filter(|supertype| self.is_carried_class(*supertype))
    }

    /// Whether `ancestor` is the carried class `class` or one of the carried classes it extends,
    /// transitively.
    pub fn is_carried_subclass(&self, class: TypeName, ancestor: TypeName) -> bool {
        let mut pending = vec![class];
        let mut seen = HashSet::default();
        while let Some(next) = pending.pop() {
            if next == ancestor {
                return true;
            }
            if seen.insert(next) {
                pending.extend(
                    self.carried_supertypes
                        .get(&next)
                        .into_iter()
                        .flatten()
                        .copied(),
                );
            }
        }
        false
    }

    /// Whether `classifier` is a value class.
    pub fn is_value_class(&self, classifier: TypeName) -> bool {
        self.declarations.contains_key(&classifier)
    }

    /// This inventory, knowing which of its value classes the module's own sources declare: the
    /// ones another file of the module boxes through entry points the declaring file defines.
    pub fn declared_in_module(mut self, classifiers: impl IntoIterator<Item = TypeName>) -> Self {
        self.module_declared = classifiers
            .into_iter()
            .filter(|classifier| self.declarations.contains_key(classifier))
            .collect();
        self
    }

    /// Whether `classifier` is a value class the module's own sources declare.
    pub fn is_module_declared(&self, classifier: TypeName) -> bool {
        self.module_declared.contains(&classifier)
    }

    /// The underlying type `classifier` declares, when it is a value class.
    pub fn underlying(&self, classifier: TypeName) -> Option<Ty> {
        self.declarations.get(&classifier).copied()
    }
}

/// The unsigned integers and their specialized arrays: value classes to Kotlin, and built-ins to
/// every backend, with carriers, boxes and descriptors of their own — the JVM's inventory skips the
/// same set. They are never projected.
fn is_builtin(classifier: TypeName) -> bool {
    Ty::obj_name(classifier).is_unsigned() || crate::types::prim_array_element(classifier).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{type_name, ResolvedAnnotation};

    /// Checked facts naming a fixed set of value classes.
    struct Facts(Vec<(&'static str, Ty)>);

    impl ClassifierFactSource for Facts {
        fn classifier_annotations(&self, _classifier: TypeName) -> Option<Vec<ResolvedAnnotation>> {
            None
        }

        fn classifier_value_underlying(&self, classifier: TypeName) -> Option<Ty> {
            self.0
                .iter()
                .find(|(name, _)| classifier.matches(name))
                .map(|(_, underlying)| *underlying)
        }
    }

    /// A file whose one function takes each of `types`.
    fn referencing(types: &[Ty]) -> IrFile {
        let mut ir = IrFile::default();
        ir.functions.push(crate::ir::IrFunction {
            name: "f".to_string(),
            params: types.to_vec(),
            ret: Ty::Unit,
            body: None,
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        ir
    }

    #[test]
    fn a_library_local_hierarchy_that_reaches_itself_is_refused() {
        let mut ir = referencing(&[Ty::obj("lib/A")]);
        ir.insert_library_local_class_supertypes(type_name("lib/A"), vec![type_name("lib/B")]);
        ir.insert_library_local_class_supertypes(type_name("lib/B"), vec![type_name("lib/A")]);
        let error = ValueClassInventory::inventory(&ir, &Facts(Vec::new()))
            .expect_err("a cyclic hierarchy is not an inventory");
        assert_eq!(error, "the library-local class lib/A is its own supertype");
    }

    #[test]
    fn the_inventory_is_what_the_checked_declarations_say() {
        let facts = Facts(vec![("app/Name", Ty::String)]);
        let ir = referencing(&[Ty::obj("app/Name"), Ty::obj("app/Other")]);
        let inventory = ValueClassInventory::inventory(&ir, &facts).expect("an inventory");
        assert_eq!(inventory.project(Ty::obj("app/Name")), Ty::String);
        assert!(!inventory.is_value_class(type_name("app/Other")));
    }

    #[test]
    fn a_multi_field_value_class_keeps_its_object_representation() {
        let classifier = type_name("app/Coordinate");
        let mut ir = referencing(&[Ty::obj_name(classifier)]);
        let mut class = crate::ir::IrClass::synthetic(classifier);
        class.is_value = true;
        class.ctor_param_count = 2;
        ir.classes.push(class);

        let inventory = ValueClassInventory::inventory(&ir, &Facts(Vec::new()))
            .expect("multi-field value classes have no singular carrier to inventory");

        assert!(!inventory.is_value_class(classifier));
        assert_eq!(
            inventory.project(Ty::obj_name(classifier)),
            Ty::obj_name(classifier)
        );
    }

    #[test]
    fn an_underlying_value_class_is_followed() {
        let facts = Facts(vec![
            ("app/Outer", Ty::obj("app/Inner")),
            ("app/Inner", Ty::Int),
        ]);
        let ir = referencing(&[Ty::obj("app/Outer")]);
        let inventory = ValueClassInventory::inventory(&ir, &facts).expect("an inventory");
        assert!(inventory.is_value_class(type_name("app/Inner")));
        assert_eq!(inventory.project(Ty::obj("app/Outer")), Ty::Int);
    }

    #[test]
    fn the_unsigned_integers_stay_built_in_scalars() {
        let facts = Facts(vec![("kotlin/UInt", Ty::Int)]);
        let ir = referencing(&[Ty::obj("kotlin/UInt")]);
        let inventory = ValueClassInventory::inventory(&ir, &facts).expect("an inventory");
        assert!(!inventory.is_value_class(type_name("kotlin/UInt")));
    }

    #[test]
    fn the_unsigned_arrays_stay_built_in_arrays() {
        let facts = Facts(vec![("kotlin/UIntArray", Ty::obj("kotlin/IntArray"))]);
        let ir = referencing(&[Ty::obj("kotlin/UIntArray")]);
        let inventory = ValueClassInventory::inventory(&ir, &facts).expect("an inventory");
        assert!(!inventory.is_value_class(type_name("kotlin/UIntArray")));
    }

    #[test]
    fn a_declaration_graph_that_reaches_itself_is_refused() {
        let facts = Facts(vec![
            ("app/First", Ty::obj("app/Second")),
            ("app/Second", Ty::obj("app/First")),
        ]);
        let ir = referencing(&[Ty::obj("app/First")]);
        assert!(ValueClassInventory::inventory(&ir, &facts).is_err());
    }

    #[test]
    fn a_nullable_occurrence_is_unboxed_only_where_its_null_is_free() {
        let facts = Facts(vec![
            ("app/Name", Ty::String),
            ("app/Count", Ty::Int),
            ("app/Maybe", Ty::nullable(Ty::String)),
        ]);
        let ir = referencing(&[
            Ty::obj("app/Name"),
            Ty::obj("app/Count"),
            Ty::obj("app/Maybe"),
        ]);
        let inventory = ValueClassInventory::inventory(&ir, &facts).expect("an inventory");
        let nullable = |name: &str| Ty::nullable(Ty::obj(name));
        // A reference that cannot be `null` lends its `null` to the outer one.
        assert_eq!(
            inventory.project(nullable("app/Name")),
            Ty::nullable(Ty::String)
        );
        assert_eq!(
            inventory.unboxed(nullable("app/Name")),
            Some(type_name("app/Name"))
        );
        // A scalar has no `null` to spare, and a nullable underlying has already spent its own.
        assert_eq!(
            inventory.project(nullable("app/Count")),
            nullable("app/Count")
        );
        assert_eq!(inventory.unboxed(nullable("app/Count")), None);
        assert_eq!(
            inventory.project(nullable("app/Maybe")),
            nullable("app/Maybe")
        );
        // A non-null occurrence is always its underlying value.
        assert_eq!(inventory.project(Ty::obj("app/Count")), Ty::Int);
        assert_eq!(
            inventory.unboxed(Ty::obj("app/Count")),
            Some(type_name("app/Count"))
        );
    }
}
