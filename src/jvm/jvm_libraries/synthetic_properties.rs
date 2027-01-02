//! Kotlin synthetic properties of Java accessor methods, derived from the method declarations.
//!
//! A Java method declares a synthetic property through its own spelling: `getX` reads as the
//! decapitalized `x`, and `isX` reads as `isX` itself. The provider inventories the methods a
//! classifier (or a hierarchy) declares once and indexes them by the property each one declares;
//! a property lookup then reads that index instead of guessing method spellings from the requested
//! property name. Arity, return type and static ownership are checked on the declaration that the
//! index names. The setter of a property is named from its getter's own spelling.

use crate::fx_hash::{HashMap, HashSet};

use crate::libraries::SemanticPlatform;
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind};

/// Whether `class` declares a public instance field `name`, which a synthetic property of the same
/// name gives way to.
pub(super) fn declares_field(class: &crate::jvm::classreader::ClassInfo, name: &str) -> bool {
    use crate::jvm::classfile::{ACC_PUBLIC, ACC_STATIC};
    class.fields.iter().any(|field| {
        field.name == name && field.access & ACC_STATIC == 0 && field.access & ACC_PUBLIC != 0
    })
}

/// The synthetic property the Java accessor `method` declares, from its spelling alone: `getUrl` →
/// `url`, `getURLPath` → `urlPath`, `getIsOpen` → `isOpen`, `isOpen` → `isOpen`. A lowercase letter
/// after the prefix (`getaway`, `island`) declares nothing.
pub(super) fn accessor_property_name(method: &str) -> Option<String> {
    accessor_property_chars(method).map(Iterator::collect)
}

/// Whether the accessor `method` declares `property`, without spelling the property out: a lookup
/// asks this of every method a receiver's hierarchy declares.
fn declares_accessor_property(method: &str, property: &str) -> bool {
    accessor_property_chars(method).is_some_and(|chars| chars.eq(property.chars()))
}

/// The characters of the property `method` declares: an `is` spelling keeps its name, and a
/// `get` spelling is decapitalized as Kotlin does, a LEADING UPPERCASE RUN lowercasing as a block
/// (`getID` → `id`, `getURLPath` → `urlPath`).
fn accessor_property_chars(method: &str) -> Option<impl Iterator<Item = char> + '_> {
    let is_spelling = method
        .strip_prefix("is")
        .is_some_and(|stem| stem.chars().next().is_some_and(char::is_uppercase));
    let stem = if is_spelling {
        method
    } else {
        method.strip_prefix("get")?
    };
    let first = stem.chars().next()?;
    // The lowercased head, and how much of `stem` it replaces.
    let (lowered, replaced) = if is_spelling {
        (None, 0)
    } else if !first.is_uppercase() {
        return None;
    } else if !stem.is_ascii() {
        (Some(first.to_lowercase()), first.len_utf8())
    } else {
        let bytes = stem.as_bytes();
        let prefix = match bytes.iter().position(u8::is_ascii_lowercase) {
            None => bytes.len(),
            Some(0) => return None,
            Some(1) => 1,
            Some(index) => index - 1,
        };
        (None, prefix)
    };
    // An ASCII run lowercases character by character; a non-ASCII first letter may widen.
    let ascii_run = if lowered.is_none() { replaced } else { 0 };
    Some(
        lowered
            .into_iter()
            .flatten()
            .chain(stem[..ascii_run].chars().map(|c| c.to_ascii_lowercase()))
            .chain(stem[replaced..].chars()),
    )
}

/// The property accessor the Java instance method `method` with `parameters` value parameters is
/// named as: `getA()` is the getter of `a` (its setter would be `setA`), and `setOpen(v)` the
/// setter of `open` (getter `getOpen`) or of `isOpen` (getter `isOpen`).
pub(super) fn java_accessor_role(
    method: &str,
    parameters: usize,
) -> Option<crate::libraries::PropertyAccessorRole> {
    use crate::libraries::PropertyAccessorCandidate;
    let (candidates, setter) = match parameters {
        0 => (
            accessor_property_name(method)
                .map(|property| PropertyAccessorCandidate {
                    property,
                    counterparts: Box::new([setter_name_for_getter(method)]),
                })
                .into_iter()
                .collect::<Vec<_>>(),
            false,
        ),
        // A getter with parameters and a setter with more than the value are the accessors of an
        // extension or context property, which take its receiver and contexts first.
        _ if method.strip_prefix("set").is_none() => (
            accessor_property_name(method)
                .map(|property| PropertyAccessorCandidate {
                    property,
                    counterparts: Box::new([setter_name_for_getter(method)]),
                })
                .into_iter()
                .collect::<Vec<_>>(),
            false,
        ),
        _ => {
            let stem = method.strip_prefix("set")?;
            let getter = format!("get{stem}");
            let is_getter = format!("is{stem}");
            let mut candidates = Vec::new();
            if let Some(property) = accessor_property_name(&getter) {
                candidates.push(PropertyAccessorCandidate {
                    property,
                    counterparts: Box::new([getter]),
                });
            }
            if accessor_property_name(&is_getter).as_deref() == Some(is_getter.as_str()) {
                candidates.push(PropertyAccessorCandidate {
                    property: is_getter.clone(),
                    counterparts: Box::new([is_getter]),
                });
            }
            (candidates, true)
        }
    };
    (!candidates.is_empty()).then(|| crate::libraries::PropertyAccessorRole {
        candidates: candidates.into_boxed_slice(),
        setter,
    })
}

/// The setter a getter pairs with, absent for a getter that is no bean accessor: a record
/// component's accessor `name()` declares a read-only property even beside a `setName` method.
pub(super) fn paired_setter_name(getter: &str) -> Option<String> {
    accessor_property_name(getter).map(|_| setter_name_for_getter(getter))
}

/// The setter paired with the getter `getter`: `set` plus the getter's spelling without its
/// accessor prefix. `isOpen` pairs with `setOpen`, `getIsOpen` with `setIsOpen`, and `getURLPath`
/// with `setURLPath`.
pub(super) fn setter_name_for_getter(getter: &str) -> String {
    let stem = if accessor_property_name(getter).as_deref() == Some(getter) {
        &getter["is".len()..]
    } else {
        getter.strip_prefix("get").unwrap_or(getter)
    };
    format!("set{stem}")
}

impl super::JvmLibraries {
    /// Whether a `set` method with `parameters` is the setter of a getter returning `getter`.
    ///
    /// Java synthetic-property pairing is declaration-shape matching, not call overload selection.
    /// The setter takes one value parameter whose type equals the getter's, and a platform type
    /// `T!` equals both `T` and `T?`: a `@NotNull` setter parameter still pairs with an unannotated
    /// getter. A use-site `out` projection equals an invariant argument when that parameter is
    /// declared `out` on the read-only face, so `List<String>` pairs with `List<? extends String>`
    /// and `Map.Entry<? extends String, String>` pairs with `Map.Entry<String, String>`. A `? super`
    /// wildcard, a star, a wider bound, and an invariant parameter do not. The method's return type
    /// is not part of the shape: a fluent or otherwise non-void Java setter is still a `var`, and
    /// the assignment discards the result.
    pub(super) fn pairs_java_setter(&self, getter: Ty, parameters: &[Ty]) -> bool {
        let [parameter] = *parameters else {
            return false;
        };
        self.flexibly_equal(getter, parameter)
    }

    /// Type equality where a platform occurrence `T!` equals `T` and `T?`, at every nesting level.
    /// Nullability, projections and arguments compare level by level; only a classifier itself
    /// compares in the provider's value form.
    fn flexibly_equal(&self, left: Ty, right: Ty) -> bool {
        let (left, right) = if left.is_platform_nullable() || right.is_platform_nullable() {
            (left.non_null(), right.non_null())
        } else {
            match (left.kind(), right.kind()) {
                (TyKind::Nullable(left), TyKind::Nullable(right)) => (left, right),
                (TyKind::Nullable(_), _) | (_, TyKind::Nullable(_)) => return false,
                _ => (left, right),
            }
        };
        // A Java collection's `(Mutable)` interval is flexibility too: it compares by its classifier
        // and arguments, like the mutable face it spans.
        let flexible_face = |ty: Ty| match ty.kind() {
            TyKind::MutabilityFlexible(face) => face,
            _ => ty,
        };
        let (left, right) = (flexible_face(left), flexible_face(right));
        match (left.kind(), right.kind()) {
            (TyKind::InProjection(left), TyKind::InProjection(right))
            | (TyKind::OutProjection(left), TyKind::OutProjection(right)) => {
                return self.flexibly_equal(left, right);
            }
            (TyKind::StarProjection(_), TyKind::StarProjection(_)) => return true,
            (TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_), _)
            | (_, TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_)) => {
                return false
            }
            _ => {}
        }
        let (left_arguments, right_arguments) = (left.type_args(), right.type_args());
        if self.library_value_form(left) != self.library_value_form(right)
            || left_arguments.len() != right_arguments.len()
        {
            return false;
        }
        if left_arguments.is_empty() {
            return true;
        }
        // The published face of a Java collection is the mutable one, whose parameters are
        // invariant. Pairing reads the read-only face: `List`'s element and `Map`'s value are
        // `out` there, which is what makes `? extends` the same property type as the invariant
        // argument. `MutableList`'s own variance would leave every such setter unpaired.
        let variances = self.read_only_parameter_variances(left);
        left_arguments
            .iter()
            .zip(right_arguments)
            .enumerate()
            .all(|(index, (left, right))| {
                let variance = variances
                    .get(index)
                    .copied()
                    .unwrap_or(crate::types::TypeVariance::Invariant);
                self.pairing_argument_equal(variance, *left, *right)
            })
    }

    /// Declaration-site variance of the read-only face of `ty`. A flexible Java collection is
    /// stored as its mutable classifier; `platform_flexible_upper_bound` is that collection's
    /// read-only classifier, and every other type is unchanged.
    fn read_only_parameter_variances(&self, ty: Ty) -> Vec<crate::types::TypeVariance> {
        let face = crate::jvm::jvm_class_map::platform_flexible_upper_bound(ty);
        let Some(internal) = face.obj_internal() else {
            return Vec::new();
        };
        self.classifier_record(internal)
            .map(|classifier| classifier.type_param_variances().clone())
            .unwrap_or_default()
    }

    /// An `out` argument equals an invariant argument of the same bound when the parameter is
    /// declared `out`. Both sides being projections stays ordinary equality, so `? extends String`
    /// does not pair with `? extends CharSequence`, and `? super` / `*` never collapse to an
    /// invariant argument.
    fn pairing_argument_equal(
        &self,
        variance: crate::types::TypeVariance,
        left: Ty,
        right: Ty,
    ) -> bool {
        if variance == crate::types::TypeVariance::Out {
            if let TyKind::OutProjection(inner) = left.kind() {
                if !is_use_site_projection(right) {
                    return self.flexibly_equal(inner, right);
                }
            } else if let TyKind::OutProjection(inner) = right.kind() {
                if !is_use_site_projection(left) {
                    return self.flexibly_equal(left, inner);
                }
            }
        }
        self.flexibly_equal(left, right)
    }

    /// Project JavaBean accessor methods inherited through a Java classifier hierarchy into
    /// semantic Kotlin properties, interning each external accessor pair without marking the
    /// underlying Java methods themselves as Kotlin property accessors.
    pub(super) fn inherited_accessor_properties_for(
        &self,
        source: &dyn SymbolSource,
        receiver: Ty,
        property: &str,
    ) -> crate::libraries::PropertySet {
        self.accessor_properties_through(source, receiver, property, false)
    }

    /// The writable face of the Java synthetic property `property` seen through a Kotlin
    /// receiver. kotlinc pairs the Java getter with the `set` function of the receiver's whole
    /// scope, so a Kotlin subclass that declares `fun setLoader(...)` beside the inherited Java
    /// `getLoader()` makes `loader` a `var` there.
    pub(super) fn kotlin_receiver_synthetic_setter(
        &self,
        source: &dyn SymbolSource,
        receiver: Ty,
        property: &crate::libraries::PropertyInfo,
    ) -> Option<crate::libraries::PropertyInfo> {
        self.accessor_properties_through(source, receiver, &property.name, true)
            .overloads
            .into_iter()
            .find(|paired| paired.getter.name == property.getter.name && paired.setter.is_some())
    }

    fn accessor_properties_through(
        &self,
        source: &dyn SymbolSource,
        receiver: Ty,
        property: &str,
        through_kotlin_receiver: bool,
    ) -> crate::libraries::PropertySet {
        let Some(classifier) = receiver
            .non_null()
            .kotlin_class_internal()
            .and_then(|owner| source.classifier(owner))
        else {
            return crate::libraries::PropertySet::default();
        };
        if classifier.is_kotlin != through_kotlin_receiver {
            return crate::libraries::PropertySet::default();
        }

        let accessors = hierarchy_accessors(source, receiver, property, &|internal| {
            self.cp.find_name(internal).is_some_and(|class| {
                class
                    .record_components
                    .iter()
                    .flatten()
                    .any(|component| &**component == property)
            })
        });
        let mut overloads = Vec::new();
        for getter_name in accessors.getters(property) {
            let getter_callables =
                crate::symbol_resolver::members_in_hierarchy(source, receiver, getter_name);
            for function in getter_callables.functions() {
                if !function.semantic_params().is_empty() {
                    continue;
                }
                let mut getter = function.callable.clone();
                let ty = function
                    .generic_sig
                    .as_ref()
                    .map(|signature| signature.ret)
                    .unwrap_or_else(|| function.ret.apply(getter.ret));
                if ty == Ty::Unit {
                    continue;
                }
                getter.ret = ty;
                let setter = paired_setter_name(getter_name).and_then(|setter_name| {
                    crate::symbol_resolver::members_in_hierarchy(source, receiver, &setter_name)
                        .functions()
                        .iter()
                        .find(|setter| self.pairs_java_setter(ty, &setter.semantic_params()))
                        .cloned()
                });
                let getter_declaration = function.stable_declaration;
                let setter_declaration =
                    setter.as_ref().and_then(|setter| setter.stable_declaration);
                let setter_visibility = setter
                    .as_ref()
                    .map_or(function.visibility, |setter| setter.visibility);
                let mut setter = setter.map(|setter| setter.callable);
                if let Some(getter_id) = getter.external_identity {
                    let setter_id = setter.as_ref().and_then(|setter| setter.external_identity);
                    let identity = self
                        .cp
                        .intern_external_property(property, getter_id, setter_id, false, None);
                    getter.external_property_identity = Some(identity);
                    if let Some(setter) = &mut setter {
                        if setter.external_identity.is_some() {
                            setter.external_property_identity = Some(identity);
                        }
                    }
                }
                overloads.push(crate::libraries::PropertyInfo {
                    stores_backing_field: false,
                    return_value_status: None,
                    name: property.to_owned(),
                    kind: crate::libraries::PropKind::Member,
                    receiver: Some(receiver),
                    associated_classifier: None,
                    associated_access_owner: None,
                    companion_associated: false,
                    formals: Vec::new(),
                    ty,
                    context_count: 0,
                    context_param_names: Vec::new(),
                    context_parameter_identities: Vec::new(),
                    getter,
                    setter: setter.map(Box::new),
                    setter_visibility,
                    setter_parameter_name: None,
                    is_const: false,
                    implicit_integer_coercion: false,
                    compile_time_constant: None,
                    metadata_constant_read: false,
                    deprecated_hidden: false,
                    accessor_availability: Default::default(),
                    is_final: false,
                    visibility: function.visibility,
                    owner: function.callable.owner,
                    receiver_rank: 0,
                    source_key: None,
                    stable_declaration: None,
                    source_visible: true,
                    getter_declaration,
                    setter_declaration,
                    source_member: None,
                    producer: crate::libraries::PropertyProducer::JavaAccessor,
                    read_stability: crate::libraries::PropertyReadStability::Unstable,
                });
            }
        }
        crate::libraries::PropertySet { overloads }
    }
}

fn is_use_site_projection(ty: Ty) -> bool {
    matches!(
        ty.kind(),
        TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_)
    )
}

/// The accessor methods of one declaration scope, indexed by the synthetic property each declares.
#[derive(Debug, Default)]
pub(super) struct AccessorInventory {
    getters: HashMap<String, Vec<String>>,
}

impl AccessorInventory {
    /// Inventory the given method spellings. Each property keeps its getters in kotlinc's lookup
    /// order: the `isX` method itself, then the `get` spellings in declaration order.
    pub(super) fn from_methods<'a>(methods: impl IntoIterator<Item = &'a str>) -> Self {
        let mut getters: HashMap<String, Vec<String>> = HashMap::default();
        for method in methods {
            let Some(property) = accessor_property_name(method) else {
                continue;
            };
            let spellings = getters.entry(property).or_default();
            if !spellings.iter().any(|spelling| spelling == method) {
                spellings.push(method.to_string());
            }
        }
        for (property, spellings) in &mut getters {
            spellings.sort_by_key(|spelling| accessor_precedence(property, spelling));
        }
        Self { getters }
    }

    /// Add the accessors of a record's components. A Java record's component `name` is read through
    /// the accessor method `name()`, which declares the synthetic property `name` although its
    /// spelling carries no `get`/`is` prefix; the component's private field is not a read the use
    /// site can make. A component whose accessor is absent declares nothing. A method already
    /// indexed under the getter spelling occupies that property before its parameter list or return
    /// type is considered, so `getValue(int)` hides the component accessor the same way `getValue()`
    /// does and the read falls through to the private field.
    pub(super) fn with_record_components<'a>(
        mut self,
        components: impl IntoIterator<Item = &'a str>,
        methods: &HashSet<&str>,
    ) -> Self {
        for component in components {
            if !methods.contains(component) {
                continue;
            }
            let spellings = self.getters.entry(component.to_string()).or_default();
            if !spellings.is_empty() {
                continue;
            }
            spellings.push(component.to_string());
            spellings.sort_by_key(|spelling| accessor_precedence(component, spelling));
        }
        self
    }

    /// The getter methods that declare `property`.
    pub(super) fn getters(&self, property: &str) -> &[String] {
        self.getters.get(property).map_or(&[], Vec::as_slice)
    }
}

/// Kotlin's candidate order among real accessor declarations for one property: an `isX` spelling,
/// then the conventional `getX` capitalization, then alternative leading-uppercase-run spellings
/// such as `getURLPath`. This classifies declarations already present in the inventory; it never
/// manufactures a method name to retry lookup.
fn accessor_precedence(property: &str, getter: &str) -> u8 {
    if getter == property {
        return 0;
    }
    let Some(stem) = getter.strip_prefix("get") else {
        return 2;
    };
    let mut chars = stem.chars();
    let Some(first) = chars.next() else {
        return 2;
    };
    let conventional = first.to_lowercase().chain(chars).eq(property.chars());
    if conventional {
        1
    } else {
        2
    }
}

impl super::JvmLibraries {
    /// Inventory the accessors one Java classifier declares, a record's components included.
    pub(super) fn classifier_accessors(
        &self,
        internal_name: crate::types::TypeName,
        classifier: &crate::libraries::LibraryType,
    ) -> AccessorInventory {
        let instance_members: Vec<_> = classifier
            .members
            .iter()
            .filter(|member| !member.is_member_extension())
            .collect();
        let methods: Vec<&str> = instance_members
            .iter()
            .map(|member| member.name.as_str())
            .collect();
        let components = self
            .cp
            .find_name(internal_name)
            .and_then(|class| class.record_components.clone())
            .unwrap_or_default();
        AccessorInventory::from_methods(methods.iter().copied()).with_record_components(
            components.iter().map(|name| &**name),
            &methods.iter().copied().collect(),
        )
    }
}

/// The accessors of `property` among the methods declared through `receiver`'s hierarchy. A Java
/// classifier's synthetic property pairs a getter and a setter wherever in its supertypes each one
/// is declared, so the walk spans the whole hierarchy rather than one declaring classifier. Only
/// the spellings that can bear on `property` are copied: its accessor spellings, and a method named
/// like it, which a record component reads through.
pub(super) fn hierarchy_accessors(
    source: &dyn SymbolSource,
    receiver: Ty,
    property: &str,
    declares_record_component: &dyn Fn(crate::types::TypeName) -> bool,
) -> AccessorInventory {
    let bears = |method: &str| method == property || declares_accessor_property(method, property);
    let mut methods = Vec::new();
    let mut component = false;
    let mut seen = HashSet::default();
    let mut pending = vec![receiver.non_null()];
    while let Some(current) = pending.pop() {
        let Some(internal) = current.kotlin_class_internal() else {
            continue;
        };
        if !seen.insert(internal) {
            continue;
        }
        let Some(classifier) = source.classifier(internal) else {
            continue;
        };
        component = component || declares_record_component(internal);
        // This inventory is entered only for a non-Kotlin receiver. Methods inherited by that Java
        // classifier are part of its Java surface even when Kotlin metadata owns the declaration
        // in a superclass (`JavaSubclass : KotlinBase`); the direct Kotlin receiver is rejected at
        // the provider entry point before this walk begins.
        methods.extend(
            classifier
                .members
                .iter()
                .filter(|member| !member.is_member_extension() && bears(&member.name))
                .map(|member| member.name.clone()),
        );
        methods.extend(
            classifier
                .declared_callable_order
                .iter()
                .filter(|method| bears(method))
                .cloned(),
        );
        pending.extend(crate::symbol_resolver::direct_supertypes(source, current));
    }
    let held: HashSet<&str> = methods.iter().map(String::as_str).collect();
    AccessorInventory::from_methods(methods.iter().map(String::as_str))
        .with_record_components(component.then_some(property), &held)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessor_spellings_declare_their_kotlin_property() {
        assert_eq!(accessor_property_name("getUrl").as_deref(), Some("url"));
        assert_eq!(accessor_property_name("getID").as_deref(), Some("id"));
        assert_eq!(
            accessor_property_name("getURLPath").as_deref(),
            Some("urlPath")
        );
        assert_eq!(
            accessor_property_name("getIsInstanceType").as_deref(),
            Some("isInstanceType")
        );
        assert_eq!(accessor_property_name("isOpen").as_deref(), Some("isOpen"));
        assert_eq!(accessor_property_name("getisLower"), None);
        assert_eq!(accessor_property_name("island"), None);
        assert_eq!(accessor_property_name("get"), None);
        assert_eq!(accessor_property_name("is"), None);
    }

    #[test]
    fn a_lookup_matches_the_property_an_accessor_declares() {
        assert!(declares_accessor_property("getURLPath", "urlPath"));
        assert!(declares_accessor_property("getID", "id"));
        assert!(declares_accessor_property("isOpen", "isOpen"));
        assert!(declares_accessor_property("get\u{c9}tat", "\u{e9}tat"));
        assert!(!declares_accessor_property("getURLPath", "url"));
        assert!(!declares_accessor_property("getUrl", "urlPath"));
        assert!(!declares_accessor_property("isOpen", "open"));
        assert!(!declares_accessor_property("url", "url"));
    }

    #[test]
    fn setter_is_named_from_the_getter_spelling() {
        assert_eq!(setter_name_for_getter("getUrl"), "setUrl");
        assert_eq!(setter_name_for_getter("isOpen"), "setOpen");
        assert_eq!(setter_name_for_getter("getIsOpen"), "setIsOpen");
        assert_eq!(setter_name_for_getter("getURLPath"), "setURLPath");
    }

    #[test]
    fn a_record_component_accessor_has_no_paired_setter() {
        assert_eq!(paired_setter_name("getUrl").as_deref(), Some("setUrl"));
        assert_eq!(paired_setter_name("Name"), None);
        assert_eq!(paired_setter_name("name"), None);
    }

    #[test]
    fn inventory_lists_the_is_getter_before_get_spellings() {
        let inventory = AccessorInventory::from_methods([
            "getURLPath",
            "getIsBoth",
            "toString",
            "getUrlPath",
            "isBoth",
        ]);
        assert_eq!(inventory.getters("isBoth"), ["isBoth", "getIsBoth"]);
        assert_eq!(inventory.getters("urlPath"), ["getUrlPath", "getURLPath"]);
        assert!(inventory.getters("both").is_empty());
        assert!(inventory.getters("toString").is_empty());
    }

    #[test]
    fn a_getter_spelling_hides_the_record_accessor() {
        let methods: HashSet<&str> = ["value", "getValue"].into_iter().collect();
        let inventory = AccessorInventory::from_methods(["getValue"])
            .with_record_components(["value"], &methods);
        assert_eq!(inventory.getters("value"), ["getValue"]);
    }

    #[test]
    fn a_record_component_without_a_getter_spelling_is_its_own_accessor() {
        let methods: HashSet<&str> = ["value"].into_iter().collect();
        let inventory =
            AccessorInventory::from_methods(["value"]).with_record_components(["value"], &methods);
        assert_eq!(inventory.getters("value"), ["value"]);
    }
}
