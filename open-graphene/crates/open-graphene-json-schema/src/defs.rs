use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::support::{SourceMeta, SupportDef};
use crate::types::{IntType, TypeRef};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChainDef {
    pub id: String,
    pub public_key_prefix: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chain_id: Option<String>,
    /// The chain's `GRAPHENE_MAX_SHARE_SUPPLY`: no `share_type` amount is larger in magnitude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_share_supply: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StructKind {
    Struct,
    SparseStruct,
    Operation,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FieldDef {
    pub index: u32,
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StructDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_name: Option<String>,
    pub kind: StructKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wire_tag: Option<u32>,
    #[serde(default)]
    pub fields: Vec<FieldDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnumDef {
    pub name: String,
    pub underlying: IntType,
    #[serde(default)]
    pub values: Vec<EnumValueDef>,
    #[serde(default)]
    pub is_bitfield: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnumValueDef {
    pub name: String,
    pub value: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StaticVariantArmDef {
    pub tag: u32,
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StaticVariantDef {
    pub name: String,
    pub kind: String,
    pub json: String,
    pub fc: String,
    #[serde(default)]
    pub variants: Vec<StaticVariantArmDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OperationDef {
    pub name: String,
    pub wire_tag: u32,
    #[serde(default)]
    pub fields: Vec<FieldDef>,
    #[serde(default)]
    pub is_virtual: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ObjectTypeDef {
    pub object_type: String,
    pub cpp_alias: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_space: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub struct_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RpcParamDef {
    pub index: u32,
    pub name: String,
    #[serde(rename = "type")]
    pub ty: TypeRef,
    /// Whether callers must provide this positional parameter.
    ///
    /// Graphene RPC parameters with C++ defaults are commonly omittable only
    /// from the end of the positional argument list.
    #[serde(default = "default_required", skip_serializing_if = "is_true")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub nullable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

fn default_required() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RpcApiDef {
    /// Wire namespace name used for discovery through the login API, e.g. `database`.
    pub name: String,
    #[serde(rename = "class")]
    pub api_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discover_method: Option<String>,
    #[serde(default = "default_required", skip_serializing_if = "is_true")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RpcMethodDef {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_name: Option<String>,
    #[serde(default)]
    pub params: Vec<RpcParamDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returns: Option<TypeRef>,
    #[serde(default)]
    pub is_subscription: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<RpcNoticeDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding_hints: Option<RpcBindingHintsDef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<SupportDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RpcNoticeDef {
    pub method: String,
    pub callback_id_param_index: u32,
    pub payload_param_index: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<TypeRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RpcBindingHintsDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callback_param_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependent_return: Option<DependentReturnDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DependentReturnDef {
    #[serde(rename_all = "camelCase")]
    ObjectById { id_param_index: u32 },
    #[serde(rename_all = "camelCase")]
    ObjectByIdVector { id_param_index: u32 },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StrictModeDef {
    pub unknown_types: String,
    pub duplicate_field_indexes: String,
    pub duplicate_variant_tags: String,
    pub unsupported_signing_shape: String,
}
