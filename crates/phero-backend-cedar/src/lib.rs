//! phero-backend-cedar — Cedar policy + schema generation from the Core IR.
//!
//! Consumes the policy dimension ([`phero_ir::ActorModel`]) and the domain
//! dimension ([`phero_ir::Model`]) as a pair and emits, per `actors` block, a
//! Cedar policy set and a Cedar JSON schema; [`generate_cases`] adds the
//! `Cases` layer over case artifacts ([`phero_ir::cmmn::CmmnModel`]). The
//! mapping contract is `docs/CEDAR.md`.

pub mod codegen;

pub use codegen::{generate, generate_cases, generate_for_model, generate_to_dir};
