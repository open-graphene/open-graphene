//! Open Graphene protocol specification generator.
//!
//! This crate reads project-local `open-graphene.toml` files and emits
//! `open_graphene_json_schema::Protocol` JSON documents. Source-code extraction
//! will be layered on top of this config/output pipeline.

pub mod config;
pub mod emit;
pub mod error;
pub mod extract;
pub mod generate;
pub mod genesis;
pub mod resolve;
pub mod share_supply;
pub mod source;

pub use config::{
    ChainConfig, GeneratorConfig, OutputConfig, RpcApiConfig, SourceConfig, WalletApiConfig,
    load_config,
};
pub use error::{Result, SpecGenError};
pub use extract::{
    ExtractDiagnostic, FcApi, RawClass, RawField, RawMethod, RawParam, RawStaticVariant,
    SourceFacts, SourceLoc, extract_source_facts,
};
pub use generate::{GenerateResult, build_protocol, generate_from_config, validate_protocol};
pub use genesis::{chain_id_from_genesis, resolve_chain_id};
pub use resolve::{
    ResolveDiagnostic, RpcResolution, WalletResolution, resolve_rpc_methods, resolve_wallet_api,
};
pub use share_supply::read_max_share_supply;
pub use source::{SourceFile, SourceFileKind, SourceSet, discover_sources, resolve_chain_repo};
