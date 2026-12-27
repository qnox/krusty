//! kotlinc's own-target rule for modifiers (`WRONG_MODIFIER_TARGET`).
//!
//! Every modifier applies to some kinds of declaration only. kotlinc's `FirModifierChecker`
//! describes the declaration by a target (`KotlinTarget`) and reports a modifier whose set of
//! applicable targets lacks it, naming the target in the message. The tables below list, for each
//! target, the modifiers it rejects: they are the result of writing each modifier alone on a
//! declaration of that kind and reading kotlinc's report, and the same rows hold for kotlinc 2.4.21
//! and 2.5.0. Three things are not rows here. `external` belongs to the platform checkers and
//! `external_modifier_targets`. `inline` on a constructor parameter depends on the language feature
//! `ProhibitInlineModifierOnPrimaryConstructorParameters` and lives in `declaration_validation`.
//! `value` on a standalone object is admitted by `FullValueClasses`, which `rejection` is told.
//! A modifier the target admits can still be wrong for the declaration that contains it, which
//! `modifier_containing_declarations` decides.

use crate::ast::ModifierKeyword;
use ModifierKeyword::*;

/// How a property stores its value, which kotlinc's target description spells out.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Storage {
    BackingField,
    Delegate,
    Absent,
}

/// The `KotlinTarget` a declaration presents to the own-target rule. A classifier is nested when
/// a class body declares it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    TopLevelFunction,
    MemberFunction,
    Constructor,
    TopLevelProperty { storage: Storage, mutable: bool },
    MemberProperty { storage: Storage, mutable: bool },
    ConstructorProperty { mutable: bool },
    Class { nested: bool },
    Interface { nested: bool },
    EnumClass { nested: bool },
    AnnotationClass { nested: bool },
    StandaloneObject { nested: bool },
    CompanionObject,
    PropertyGetter,
    PropertySetter,
    BackingField,
}

const TOP_LEVEL_FUNCTION: &[ModifierKeyword] = &[
    Protected,
    Open,
    Final,
    Abstract,
    Sealed,
    Noinline,
    Crossinline,
    Override,
    Lateinit,
    Reified,
    Vararg,
    Const,
    Value,
    Inner,
    Data,
    Enum,
    Annotation,
    Companion,
];
const MEMBER_FUNCTION: &[ModifierKeyword] = &[
    Sealed,
    Noinline,
    Crossinline,
    Lateinit,
    Reified,
    Vararg,
    Const,
    Expect,
    Value,
    Inner,
    Data,
    Enum,
    Annotation,
    Companion,
];
const CONSTRUCTOR: &[ModifierKeyword] = &[
    Open,
    Final,
    Abstract,
    Sealed,
    Inline,
    Noinline,
    Crossinline,
    Operator,
    Override,
    Suspend,
    Tailrec,
    Lateinit,
    Infix,
    Reified,
    Vararg,
    Const,
    Expect,
    Value,
    Inner,
    Data,
    Annotation,
    Companion,
];
const TOP_LEVEL_PROPERTY: &[ModifierKeyword] = &[
    Protected,
    Open,
    Final,
    Abstract,
    Sealed,
    Noinline,
    Crossinline,
    Operator,
    Override,
    Suspend,
    Tailrec,
    Infix,
    Reified,
    Vararg,
    Value,
    Inner,
    Data,
    Enum,
    Annotation,
    Companion,
];
const MEMBER_PROPERTY: &[ModifierKeyword] = &[
    Sealed,
    Noinline,
    Crossinline,
    Operator,
    Suspend,
    Tailrec,
    Infix,
    Reified,
    Vararg,
    Expect,
    Value,
    Inner,
    Data,
    Enum,
    Annotation,
    Companion,
];
const CONSTRUCTOR_PROPERTY: &[ModifierKeyword] = &[
    Sealed, Operator, Suspend, Tailrec, Infix, Reified, Expect, Value, Inner, Data, Enum,
    Annotation, Companion,
];
const CLASS: &[ModifierKeyword] = &[
    Noinline,
    Crossinline,
    Operator,
    Override,
    Suspend,
    Tailrec,
    Lateinit,
    Infix,
    Reified,
    Vararg,
    Const,
    Companion,
];
const INTERFACE: &[ModifierKeyword] = &[
    Final,
    Inline,
    Noinline,
    Crossinline,
    Operator,
    Override,
    Suspend,
    Tailrec,
    Lateinit,
    Infix,
    Reified,
    Vararg,
    Const,
    Value,
    Inner,
    Data,
    Enum,
    Annotation,
    Companion,
];
const ENUM_CLASS: &[ModifierKeyword] = &[
    Open,
    Abstract,
    Sealed,
    Inline,
    Noinline,
    Crossinline,
    Operator,
    Override,
    Suspend,
    Tailrec,
    Lateinit,
    Infix,
    Reified,
    Vararg,
    Const,
    Value,
    Inner,
    Data,
    Annotation,
    Companion,
];
const ANNOTATION_CLASS: &[ModifierKeyword] = &[
    Open,
    Final,
    Abstract,
    Sealed,
    Inline,
    Noinline,
    Crossinline,
    Operator,
    Override,
    Suspend,
    Tailrec,
    Lateinit,
    Infix,
    Reified,
    Vararg,
    Const,
    Value,
    Inner,
    Data,
    Enum,
    Companion,
];
const STANDALONE_OBJECT: &[ModifierKeyword] = &[
    Open,
    Abstract,
    Sealed,
    Inline,
    Noinline,
    Crossinline,
    Operator,
    Override,
    Suspend,
    Tailrec,
    Lateinit,
    Infix,
    Reified,
    Vararg,
    Const,
    Value,
    Inner,
    Enum,
    Annotation,
];
const COMPANION_OBJECT: &[ModifierKeyword] = &[
    Open,
    Abstract,
    Sealed,
    Inline,
    Noinline,
    Crossinline,
    Operator,
    Override,
    Suspend,
    Tailrec,
    Lateinit,
    Infix,
    Reified,
    Vararg,
    Const,
    Value,
    Inner,
    Data,
    Enum,
    Annotation,
    Expect,
];

impl Target {
    /// What kotlinc calls the target in `Modifier 'm' is not applicable to '<description>'`, when it
    /// rejects `modifier` on this declaration, or `None` when the modifier applies.
    pub(super) fn rejection(
        self,
        modifier: ModifierKeyword,
        full_value_classes: bool,
    ) -> Option<&'static str> {
        if modifier == Const && self.mutable_property() == Some(true) {
            return Some("vars");
        }
        let rejected = match self {
            Target::TopLevelFunction => TOP_LEVEL_FUNCTION.contains(&modifier),
            Target::MemberFunction => MEMBER_FUNCTION.contains(&modifier),
            Target::Constructor => CONSTRUCTOR.contains(&modifier),
            Target::TopLevelProperty { .. } => TOP_LEVEL_PROPERTY.contains(&modifier),
            // An inline property is only valid without a backing field: that is the one
            // modifier whose applicability reads the property's storage.
            Target::MemberProperty { storage, .. } => {
                MEMBER_PROPERTY.contains(&modifier)
                    || (modifier == Inline && storage == Storage::BackingField)
            }
            Target::ConstructorProperty { .. } => CONSTRUCTOR_PROPERTY.contains(&modifier),
            Target::Class { nested } => CLASS.contains(&modifier) || (nested && modifier == Expect),
            Target::Interface { nested } => {
                INTERFACE.contains(&modifier) || (nested && modifier == Expect)
            }
            Target::EnumClass { nested } => {
                ENUM_CLASS.contains(&modifier) || (nested && modifier == Expect)
            }
            Target::AnnotationClass { nested } => {
                ANNOTATION_CLASS.contains(&modifier) || (nested && modifier == Expect)
            }
            Target::StandaloneObject { nested } => {
                (STANDALONE_OBJECT.contains(&modifier)
                    && !(full_value_classes && modifier == Value))
                    || (nested && modifier == Expect)
            }
            Target::CompanionObject => COMPANION_OBJECT.contains(&modifier),
            // The grammar takes any modifier list before `get`/`set`; an accessor admits only a
            // visibility, `inline` and `external`.
            // No modifier names the explicit backing field among its targets.
            Target::BackingField => true,
            Target::PropertyGetter | Target::PropertySetter => !matches!(
                modifier,
                Public | Private | Internal | Protected | Inline | External
            ),
        };
        rejected.then(|| self.description(modifier))
    }

    /// Whether this is a classifier, which `private` and `open`/`abstract` combine with.
    pub(super) fn is_classifier(self) -> bool {
        matches!(
            self,
            Target::Class { .. }
                | Target::Interface { .. }
                | Target::EnumClass { .. }
                | Target::AnnotationClass { .. }
                | Target::StandaloneObject { .. }
                | Target::CompanionObject
        )
    }

    fn mutable_property(self) -> Option<bool> {
        match self {
            Target::TopLevelProperty { mutable, .. }
            | Target::MemberProperty { mutable, .. }
            | Target::ConstructorProperty { mutable } => Some(mutable),
            _ => None,
        }
    }

    fn nested(self) -> bool {
        match self {
            Target::Class { nested }
            | Target::Interface { nested }
            | Target::EnumClass { nested }
            | Target::AnnotationClass { nested }
            | Target::StandaloneObject { nested } => nested,
            Target::CompanionObject => true,
            _ => false,
        }
    }

    /// The description kotlinc gives the target in the message about `modifier`. A nested
    /// classifier that is `expect` is the one named a nested class, `enum` on an annotation class
    /// is read as an enum class, and `const` on a mutable property names its `vars`.
    fn description(self, modifier: ModifierKeyword) -> &'static str {
        if self.is_classifier() && self.nested() && modifier == Expect {
            return "nested class";
        }
        if matches!(self, Target::AnnotationClass { .. }) && modifier == Enum {
            return "enum class";
        }
        if self.mutable_property() == Some(true) && modifier == Const {
            return "vars";
        }
        match self {
            Target::TopLevelFunction => "top level function",
            Target::MemberFunction => "member function",
            Target::Constructor => "constructor",
            Target::TopLevelProperty { storage, .. } => match storage {
                Storage::BackingField => "top level property with backing field",
                Storage::Delegate => "top level property with delegate",
                Storage::Absent => "top level property without backing field or delegate",
            },
            Target::MemberProperty { storage, .. } => match storage {
                Storage::BackingField => "member property with backing field",
                Storage::Delegate => "member property with delegate",
                Storage::Absent => "member property without backing field or delegate",
            },
            Target::ConstructorProperty { .. } => "value parameter",
            Target::Class { .. } => "class",
            Target::Interface { .. } => "interface",
            Target::EnumClass { .. } => "enum class",
            Target::AnnotationClass { .. } => "annotation class",
            Target::StandaloneObject { .. } => "standalone object",
            Target::CompanionObject => "companion object",
            Target::PropertyGetter => "getter",
            Target::PropertySetter => "setter",
            Target::BackingField => "backing field",
        }
    }
}
