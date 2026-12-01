//! Capability-class mapping: the class backing a capability, its
//! primitive-typed attributes, and the Cedar primitive spellings.
use phero_ir::{ActorsDef, ClassDef, Feature, FeatureKind, Model, PrimitiveType, TypeRef};

/// The class definition a capability of `actors` is granted on, resolved
/// through the capability's package-qualified `TypeRef`.
pub(super) fn capability_class<'a>(
    actors: &ActorsDef,
    model: &'a Model,
    capability: &str,
) -> anyhow::Result<&'a ClassDef> {
    let TypeRef::Class {
        package,
        name: class,
    } = actors
        .capabilities
        .iter()
        .find(|candidate| candidate.name == capability)
        .map(|capability| &capability.class)
        .ok_or_else(|| anyhow::anyhow!("unknown capability `{capability}`"))?
    else {
        anyhow::bail!(
            "capability `{capability}` must be granted on a class, which the \
             driver validates"
        );
    };
    model
        .packages
        .iter()
        .find(|candidate| candidate.name == *package)
        .and_then(|package| {
            package
                .classes
                .iter()
                .find(|candidate| candidate.name == *class)
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "capability `{capability}` is granted on class `{class}`, which is \
                 not in the model"
            )
        })
}

/// The Cedar type of one schema attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CedarType {
    /// `String`.
    String,
    /// `Long`.
    Long,
    /// `Boolean`.
    Boolean,
    /// The `decimal` extension type (pherolang#470): four fractional digits,
    /// compared through its `lessThan`/`greaterThan`/... methods.
    Decimal,
}

impl CedarType {
    /// The attribute's Cedar JSON schema type.
    pub(super) fn schema(self) -> serde_json::Value {
        match self {
            CedarType::String => serde_json::json!({"type": "String"}),
            CedarType::Long => serde_json::json!({"type": "Long"}),
            CedarType::Boolean => serde_json::json!({"type": "Boolean"}),
            CedarType::Decimal => serde_json::json!({"type": "Extension", "name": "decimal"}),
        }
    }
}

/// The Cedar type of a primitive-typed stored attribute, or `None` for any
/// feature that is not a primitive attribute (refs, containments, enums,
/// datatypes, derived features).
pub(super) fn primitive_cedar_type(feature: &Feature) -> Option<CedarType> {
    if feature.is_derived || feature.kind != FeatureKind::Attribute {
        return None;
    }
    let TypeRef::Primitive(primitive) = feature.type_ else {
        return None;
    };
    Some(match primitive {
        // Dates have no Cedar attribute representation: Cedar has no date
        // type, so a date attribute is not a schema attribute and a `when`
        // condition over it is refused by name (`attribute_type`).
        PrimitiveType::Date => return None,
        PrimitiveType::String | PrimitiveType::Char => CedarType::String,
        PrimitiveType::Int | PrimitiveType::Long | PrimitiveType::Short | PrimitiveType::Byte => {
            CedarType::Long
        }
        // Cedar has no floating-point type: fractional numbers map to the
        // `decimal` extension (pherolang#470). Values with more than four
        // fractional digits are the host's to round when it builds the
        // entity; condition literals beyond four digits are refused.
        PrimitiveType::Float | PrimitiveType::Double => CedarType::Decimal,
        PrimitiveType::Boolean => CedarType::Boolean,
    })
}

/// The Cedar type of `name` when it is a primitive-typed stored attribute
/// of `class`, else `None`.
pub(super) fn attribute_type(class: &ClassDef, name: &str) -> Option<CedarType> {
    class
        .features
        .iter()
        .find(|feature| feature.name == name)
        .and_then(primitive_cedar_type)
}
