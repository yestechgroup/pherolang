//! Data-backed delegations (pherolang#501): a delegation with a `via` grant
//! record lowers to enforceable permits, not only an evidence comment.
//!
//! The host looks up the grant record matching the request — grantee = the
//! principal's `member of` instance, grantor = the resource's tenant — and
//! passes it as `context.delegations.<Name>`; the policy re-checks the
//! binding against `principal.member` and the resource's tenant reference,
//! evaluates the `while` condition over the record (with `context.today`),
//! and requires the record's `scope` to contain the capability. Contract:
//! `docs/CEDAR.md` (data-backed delegations).
use std::collections::BTreeSet;

use super::condition::{cedar_string_literal, while_condition, WhileCondition};
use super::mapping::CedarType;
use super::reach::parent_of;
use phero_ir::{ActorsDef, DelegationDef, DelegationVia, Feature, GrantEffect, Model, TypeRef};

/// The principal attribute holding the actor's `member of` instance id.
pub(super) const MEMBER_ATTRIBUTE: &str = "member";

/// One data-backed delegation, prepared for emission.
pub(super) struct DataBacked<'a> {
    pub(super) delegation: &'a DelegationDef,
    pub(super) via: &'a DelegationVia,
    /// The rendered `while` condition, when declared.
    pub(super) while_: Option<WhileCondition>,
}

impl DataBacked<'_> {
    /// The context path of the delegation's grant record.
    pub(super) fn root(&self) -> String {
        format!("context.delegations.{}", self.delegation.name)
    }

    /// The tenant reference of `capability`'s class, from the artifact's
    /// resolved bindings.
    pub(super) fn tenant_feature(&self, capability: &str) -> anyhow::Result<&str> {
        self.via
            .tenants
            .iter()
            .find(|binding| binding.capability == capability)
            .map(|binding| binding.feature.as_str())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "delegation `{}`: no tenant binding for capability `{capability}`; \
                     the driver must have resolved it",
                    self.delegation.name
                )
            })
    }

    /// Whether the delegation permits `capability`.
    pub(super) fn permits(&self, capability: &str) -> bool {
        self.delegation
            .entries
            .iter()
            .any(|entry| entry.effect == GrantEffect::Permit && entry.capability == capability)
    }

    /// The grant-record shape the host supplies: the grantee and grantor
    /// ids, the scope set, and every attribute the `while` condition reads.
    pub(super) fn record_attributes(&self) -> Vec<(String, CedarType)> {
        let mut attributes = vec![
            (self.via.grantee.clone(), CedarType::String),
            (self.via.grantor.clone(), CedarType::String),
        ];
        if let Some(scope) = &self.via.scope {
            attributes.push((scope.clone(), CedarType::StringSet));
        }
        if let Some(condition) = &self.while_ {
            for (name, cedar_type) in &condition.attributes {
                if !attributes.iter().any(|(seen, _)| seen == name) {
                    attributes.push((name.clone(), *cedar_type));
                }
            }
        }
        attributes
    }

    /// The gate a delegated entry's policy is conditioned on: the grant
    /// record is present, binds this principal's membership and this
    /// resource's tenant, admits the capability, and satisfies `while`.
    pub(super) fn gate(&self, capability: &str) -> anyhow::Result<String> {
        let root = self.root();
        // `delegations` and `today` are optional context attributes: a
        // request without them (the owner acting on its own grant) never
        // reaches the record, and a missing `today` fails closed.
        let mut parts = vec![
            "context has delegations".to_string(),
            format!("context.delegations has {}", self.delegation.name),
            format!(
                "{root}.{} == principal.{MEMBER_ATTRIBUTE}",
                self.via.grantee
            ),
            format!(
                "{root}.{} == resource.{}",
                self.via.grantor,
                self.tenant_feature(capability)?
            ),
        ];
        if let Some(scope) = &self.via.scope {
            parts.push(format!(
                "{root}.{scope}.contains({})",
                cedar_string_literal(capability)
            ));
        }
        if let Some(condition) = &self.while_ {
            if condition.reads_today {
                parts.push("context has today".to_string());
            }
            parts.push(format!("({})", condition.text));
        }
        Ok(parts.join(" && "))
    }
}

/// The class definition behind a resolved class `TypeRef`, with its
/// supertypes' features (subclass first).
fn class_features(model: &Model, class: &TypeRef) -> anyhow::Result<Vec<Feature>> {
    let mut features = Vec::new();
    let mut queue = vec![class.clone()];
    let mut seen = BTreeSet::new();
    while let Some(TypeRef::Class { package, name }) = queue.pop() {
        if !seen.insert((package.clone(), name.clone())) {
            continue;
        }
        let Some(def) = model
            .packages
            .iter()
            .filter(|candidate| candidate.name == package)
            .flat_map(|candidate| candidate.classes.iter())
            .find(|candidate| candidate.name == name)
        else {
            anyhow::bail!("grant record class `{name}` is not in the model");
        };
        features.extend(def.features.iter().cloned());
        queue.extend(
            def.extends
                .iter()
                .filter(|parent| matches!(parent, TypeRef::Class { .. }))
                .cloned(),
        );
    }
    Ok(features)
}

/// Every data-backed delegation of the block, in IR order, with its
/// `while` condition rendered.
pub(super) fn data_backed<'a>(
    actors: &'a ActorsDef,
    model: &Model,
) -> anyhow::Result<Vec<DataBacked<'a>>> {
    let mut out = Vec::new();
    for delegation in &actors.delegations {
        let Some(via) = &delegation.via else {
            continue;
        };
        // Cedar entity types are namespaced per block, so the delegate must
        // be an actor of this block (re-declaring it pools with its other
        // declarations); otherwise no principal type could carry the permit.
        if !actors
            .actors
            .iter()
            .any(|actor| actor.name == delegation.to)
        {
            anyhow::bail!(
                "delegation `{}` is data-backed, but its delegate `{}` is not an actor of \
                 actors block `{}`: Cedar namespaces entity types per block, so declare \
                 `actor {}` in this block (it pools with its other declarations)",
                delegation.name,
                delegation.to,
                actors.name,
                delegation.to
            );
        }
        let while_ = match &via.while_ {
            Some(source) => {
                let features = class_features(model, &via.class)?;
                Some(while_condition(
                    &delegation.name,
                    &format!("context.delegations.{}", delegation.name),
                    &features,
                    model,
                    source,
                )?)
            }
            None => None,
        };
        out.push(DataBacked {
            delegation,
            via,
            while_,
        });
    }
    Ok(out)
}

/// Whether `actor` holds a `member of` instance: it, or an `extends`
/// ancestor, declares one in any block of the artifact. Same-named actors
/// pool across blocks (the driver's union semantics), so an actor this
/// block re-declares without `member of` still carries the membership
/// another block declares for it.
pub(super) fn has_membership(blocks: &[ActorsDef], actor: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut current = Some(actor);
    while let Some(name) = current {
        if !seen.insert(name) {
            return false;
        }
        let declared = blocks.iter().flat_map(|block| &block.actors);
        if declared
            .clone()
            .any(|candidate| candidate.name == name && candidate.member_of.is_some())
        {
            return true;
        }
        current = blocks.iter().find_map(|block| parent_of(block, name));
    }
    false
}
