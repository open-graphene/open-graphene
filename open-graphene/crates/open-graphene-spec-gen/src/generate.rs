use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use open_graphene_json_schema::defs::{
    EnumDef, EnumValueDef, FieldDef, ObjectTypeDef, OperationDef, RpcApiDef, RpcMethodDef,
    StaticVariantArmDef, StaticVariantDef, StructDef, StructKind, WalletApiDef,
};
use open_graphene_json_schema::support::{SourceMeta, SupportDef, SupportStatus};
use open_graphene_json_schema::types::{IntType, TypeRef};
use open_graphene_json_schema::{ChainDef, Protocol};

use crate::config::{GeneratorConfig, load_config};
use crate::emit::write_protocol_json;
use crate::error::Result;
use crate::extract::{
    RawClass, RawEnum, RawEnumDefinition, RawObjectType, RawReflect, RawStaticVariant, SourceFacts,
    SourceLoc, extract_source_facts,
};
use crate::genesis::resolve_chain_id;
use crate::resolve::{resolve_cpp_type, resolve_rpc_methods, resolve_wallet_api};
use crate::share_supply::read_max_share_supply;
use crate::source::discover_sources;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerateResult {
    pub output_path: PathBuf,
    pub rpc_api_count: usize,
    pub selected_method_count: usize,
    pub source_file_count: usize,
    pub fc_api_count: usize,
    pub class_count: usize,
    pub method_declaration_count: usize,
    pub field_declaration_count: usize,
    pub static_variant_count: usize,
    pub resolved_struct_count: usize,
    pub resolved_static_variant_count: usize,
    pub resolved_rpc_method_count: usize,
    pub resolved_wallet_method_count: usize,
    pub diagnostic_count: usize,
    /// Every extract/resolve/build anomaly, labeled by pipeline stage.
    pub diagnostics: Vec<String>,
    /// Cross-reference problems in the emitted spec (see [`validate_protocol`]).
    pub validation_issues: Vec<String>,
}

/// Cross-references every `ProtocolObjectId` in the emitted spec against the
/// spec's own object types. A reference to an unknown object type means a C++
/// alias was mis-mapped (e.g. a packed id heuristically treated as an object
/// id) and consumers would produce wrong wire bytes.
pub fn validate_protocol(protocol: &Protocol) -> Vec<String> {
    let known: BTreeSet<&str> = protocol
        .object_types
        .iter()
        .map(|object_type| object_type.object_type.as_str())
        .collect();
    let mut issues = BTreeSet::new();

    for def in &protocol.structs {
        for field in &def.fields {
            check_object_id_refs(
                &format!("struct {}.{}", def.name, field.name),
                &field.ty,
                &known,
                &mut issues,
            );
        }
    }
    for def in &protocol.operations {
        for field in &def.fields {
            check_object_id_refs(
                &format!("operation {}.{}", def.name, field.name),
                &field.ty,
                &known,
                &mut issues,
            );
        }
    }
    for variant in &protocol.static_variants {
        for arm in &variant.variants {
            check_object_id_refs(
                &format!("static variant {}::{}", variant.name, arm.name),
                &arm.ty,
                &known,
                &mut issues,
            );
        }
    }
    for method in &protocol.rpc_methods {
        for param in &method.params {
            check_object_id_refs(
                &format!("rpc {}({})", method.name, param.name),
                &param.ty,
                &known,
                &mut issues,
            );
        }
        if let Some(returns) = &method.returns {
            check_object_id_refs(
                &format!("rpc {} return", method.name),
                returns,
                &known,
                &mut issues,
            );
        }
    }
    let wallet_methods = protocol
        .wallet_api
        .iter()
        .flat_map(|wallet_api| &wallet_api.methods);
    for method in wallet_methods {
        for param in &method.params {
            check_object_id_refs(
                &format!("wallet {}({})", method.name, param.name),
                &param.ty,
                &known,
                &mut issues,
            );
        }
        check_object_id_refs(
            &format!("wallet {} return", method.name),
            &method.returns,
            &known,
            &mut issues,
        );
    }

    issues.into_iter().collect()
}

fn check_object_id_refs(
    context: &str,
    ty: &TypeRef,
    known_object_types: &BTreeSet<&str>,
    issues: &mut BTreeSet<String>,
) {
    visit_type_refs(ty, &mut |ty| {
        if let TypeRef::ProtocolObjectId { object_type } = ty
            && !known_object_types.contains(object_type.as_str())
        {
            issues.insert(format!(
                "{context} references protocol object type `{object_type}`, which the spec does not define"
            ));
        }
    });
}

fn visit_type_refs(ty: &TypeRef, visit: &mut impl FnMut(&TypeRef)) {
    visit(ty);
    match ty {
        TypeRef::Optional { inner } | TypeRef::Vector { inner } | TypeRef::Set { inner, .. } => {
            visit_type_refs(inner, visit);
        }
        TypeRef::Map { key, value, .. } | TypeRef::FlatMap { key, value, .. } => {
            visit_type_refs(key, visit);
            visit_type_refs(value, visit);
        }
        TypeRef::Pair { first, second } => {
            visit_type_refs(first, visit);
            visit_type_refs(second, visit);
        }
        _ => {}
    }
}

/// The generated protocol plus every anomaly the build had to work around.
///
/// Diagnostics here are the load-bearing kind: a reflect field the class
/// parser never saw, an unresolvable type reference, an ambiguous class name.
/// They previously vanished silently, producing plausible-but-wrong specs.
pub struct ProtocolBuild {
    pub protocol: Protocol,
    pub diagnostics: Vec<String>,
}

pub fn build_protocol(
    config: &GeneratorConfig,
    facts: &SourceFacts,
    mut rpc_methods: Vec<RpcMethodDef>,
) -> ProtocolBuild {
    let mut diagnostics = Vec::new();
    let wallet_resolution = resolve_wallet_api(config, facts);
    diagnostics.extend(
        wallet_resolution
            .diagnostics
            .iter()
            .map(|diagnostic| format!("{} ({})", diagnostic.message, diagnostic.code)),
    );
    let wallet_api = wallet_resolution.wallet_api;
    let (structs, static_variants) = build_type_graph(
        config,
        facts,
        &rpc_methods,
        wallet_api.as_ref(),
        &mut diagnostics,
    );
    let operations = build_operations(&static_variants, &structs, &facts.virtual_operations);
    let object_types = build_object_types(facts, &structs);
    let enums = build_enums(facts);
    populate_protocol_object_unions(&mut rpc_methods, &object_types);

    let protocol = Protocol {
        schema_version: 1,
        chain: ChainDef {
            id: config.chain.id.clone(),
            public_key_prefix: config.chain.public_key_prefix.clone(),
            chain_id: config.chain.chain_id.clone(),
            max_share_supply: config.chain.max_share_supply,
        },
        structs,
        enums,
        static_variants,
        operations,
        object_types,
        rpc_apis: config
            .rpc_apis
            .iter()
            .map(|api| RpcApiDef {
                name: api.name.clone(),
                api_class: api.api_class.clone(),
                access_name: Some(api.api_class.clone()),
                discover_method: api.discover_method.clone(),
                required: true,
                source: None,
                support: None,
            })
            .collect(),
        rpc_methods,
        wallet_api,
        strict_mode: None,
    };
    ProtocolBuild {
        protocol,
        diagnostics,
    }
}

fn build_type_graph(
    config: &GeneratorConfig,
    facts: &SourceFacts,
    rpc_methods: &[RpcMethodDef],
    wallet_api: Option<&WalletApiDef>,
    diagnostics: &mut Vec<String>,
) -> (Vec<StructDef>, Vec<StaticVariantDef>) {
    let mut struct_refs = BTreeSet::new();
    let mut static_variant_refs = BTreeSet::new();
    let mut resolved_structs = BTreeSet::new();
    let mut resolved_static_variants = BTreeSet::new();
    let mut structs = Vec::new();
    let mut static_variants = Vec::new();

    for method in rpc_methods {
        if let Some(returns) = &method.returns {
            collect_refs_from_type(returns, &mut struct_refs, &mut static_variant_refs);
        }
        for param in &method.params {
            collect_refs_from_type(&param.ty, &mut struct_refs, &mut static_variant_refs);
        }
    }
    for method in wallet_api.iter().flat_map(|wallet_api| &wallet_api.methods) {
        collect_refs_from_type(&method.returns, &mut struct_refs, &mut static_variant_refs);
        for param in &method.params {
            collect_refs_from_type(&param.ty, &mut struct_refs, &mut static_variant_refs);
        }
    }
    seed_protocol_root_struct_refs(&mut struct_refs);
    seed_configured_object_struct_refs(config, facts, &mut struct_refs);

    loop {
        let mut changed = false;

        let pending_static_variants = static_variant_refs
            .iter()
            .filter(|name| !resolved_static_variants.contains(*name))
            .cloned()
            .collect::<Vec<_>>();
        for name in pending_static_variants {
            resolved_static_variants.insert(name.clone());
            let def = if let Some(raw) = find_raw_static_variant(facts, &name) {
                raw_static_variant_to_def(raw)
            } else if name == "fee_parameters" {
                let Some(def) = fee_parameters_static_variant_to_def(facts) else {
                    diagnostics.push(
                        "static variant `fee_parameters` could not be synthesized from the operation static variant".to_string(),
                    );
                    continue;
                };
                def
            } else {
                diagnostics.push(format!(
                    "static variant reference `{name}` could not be resolved; it is dropped from the spec"
                ));
                continue;
            };
            for arm in &def.variants {
                collect_refs_from_type(&arm.ty, &mut struct_refs, &mut static_variant_refs);
            }
            static_variants.push(def);
            changed = true;
        }

        let pending_structs = struct_refs
            .iter()
            .filter(|name| !resolved_structs.contains(*name))
            .cloned()
            .collect::<Vec<_>>();
        for name in pending_structs {
            resolved_structs.insert(name.clone());
            let def = if let Some(raw) = find_raw_class(facts, &name) {
                let top_level_matches = facts
                    .classes
                    .iter()
                    .filter(|class| class.name == name && class.qualified_name.is_none())
                    .count();
                if top_level_matches > 1 {
                    diagnostics.push(format!(
                        "class name `{name}` is ambiguous: {top_level_matches} top-level declarations; the first extracted one wins"
                    ));
                }
                raw_class_to_struct_def(raw, facts, diagnostics)
            } else if let Some(def) = known_core_struct_def(&name) {
                def
            } else if let Some(def) = nested_reflect_struct_to_def(facts, &name, diagnostics) {
                def
            } else if facts
                .enums
                .iter()
                .any(|reflected_enum| last_path_segment(&reflected_enum.name) == name)
            {
                // A reflected enum (`account_listing`): the spec lists every one under `enums`.
                continue;
            } else if name == "config" || name == "required_fee" {
                // Intentionally undefined in the spec: the bindings generator
                // hand-models database.get_config / get_required_fees
                // responses. Tracked to become spec-driven.
                continue;
            } else {
                diagnostics.push(format!(
                    "struct reference `{name}` could not be resolved; it is dropped from the spec"
                ));
                continue;
            };
            for field in &def.fields {
                collect_refs_from_type(&field.ty, &mut struct_refs, &mut static_variant_refs);
            }
            structs.push(def);
            changed = true;
        }

        if !changed {
            break;
        }
    }

    structs.sort_by(|left, right| left.name.cmp(&right.name));
    static_variants.sort_by(|left, right| left.name.cmp(&right.name));
    (structs, static_variants)
}

fn seed_protocol_root_struct_refs(struct_refs: &mut BTreeSet<String>) {
    struct_refs.insert("transaction".to_string());
    struct_refs.insert("signed_transaction".to_string());
}

fn seed_configured_object_struct_refs(
    config: &GeneratorConfig,
    facts: &SourceFacts,
    struct_refs: &mut BTreeSet<String>,
) {
    for object_struct in &config.object_structs {
        if facts
            .object_types
            .iter()
            .any(|object_type| object_type.struct_ref.as_ref() == Some(object_struct))
        {
            struct_refs.insert(object_struct.clone());
        }
    }
}

fn build_enums(facts: &SourceFacts) -> Vec<EnumDef> {
    let mut enums = facts
        .enums
        .iter()
        .map(|raw| raw_enum_to_def(raw, facts))
        .collect::<Vec<_>>();
    enums.sort_by(|left, right| left.name.cmp(&right.name));
    enums
}

fn raw_enum_to_def(raw: &RawEnum, facts: &SourceFacts) -> EnumDef {
    let name = last_path_segment(&raw.name).to_string();
    let definition = find_enum_definition(facts, &name, raw);

    let mut unresolved_members = Vec::new();
    let values = raw
        .values
        .iter()
        .map(|value| {
            let real_value = definition.and_then(|definition| {
                definition
                    .members
                    .iter()
                    .find(|member| member.name == value.name)
                    .and_then(|member| member.value)
            });
            if real_value.is_none() {
                unresolved_members.push(value.name.clone());
            }
            EnumValueDef {
                name: value.name.clone(),
                // FC_REFLECT_ENUM carries no values; the positional fallback
                // is only kept for members the C++ enum body did not resolve.
                value: real_value.unwrap_or(value.value),
            }
        })
        .collect();

    let (status, reason) = if unresolved_members.is_empty() {
        (
            SupportStatus::Provisional,
            "member values joined from the C++ enum definition".to_string(),
        )
    } else {
        (
            SupportStatus::Unsupported,
            format!(
                "no C++ enum values found for members [{}]; positional fallback values are almost certainly wrong on the wire",
                unresolved_members.join(", ")
            ),
        )
    };

    EnumDef {
        is_bitfield: is_bitfield_enum(&name),
        name,
        underlying: IntType::I32,
        values,
        source: Some(source_meta(&raw.name, &raw.source)),
        support: Some(SupportDef {
            status,
            reason: Some(reason),
        }),
    }
}

fn find_enum_definition<'a>(
    facts: &'a SourceFacts,
    short_name: &str,
    raw: &RawEnum,
) -> Option<&'a RawEnumDefinition> {
    let reflected: BTreeSet<&str> = raw.values.iter().map(|value| value.name.as_str()).collect();
    // Short names can collide across namespaces; require the definition to
    // actually declare the reflected members.
    facts
        .enum_definitions
        .iter()
        .filter(|definition| definition.name == short_name)
        .find(|definition| {
            let members: BTreeSet<&str> = definition
                .members
                .iter()
                .map(|member| member.name.as_str())
                .collect();
            reflected.is_subset(&members)
        })
}

fn is_bitfield_enum(name: &str) -> bool {
    name.contains("flags") || name.contains("permission")
}

fn build_operations(
    static_variants: &[StaticVariantDef],
    structs: &[StructDef],
    virtual_operations: &[String],
) -> Vec<OperationDef> {
    let Some(operation_variant) = static_variants
        .iter()
        .find(|variant| variant.name == "operation")
    else {
        return vec![];
    };

    let mut operations = operation_variant
        .variants
        .iter()
        .filter_map(|arm| operation_from_arm(arm, structs, virtual_operations))
        .collect::<Vec<_>>();
    operations.sort_by_key(|operation| operation.wire_tag);
    operations
}

fn operation_from_arm(
    arm: &StaticVariantArmDef,
    structs: &[StructDef],
    virtual_operations: &[String],
) -> Option<OperationDef> {
    let TypeRef::Ref { name } = &arm.ty else {
        return None;
    };
    let struct_def = structs.iter().find(|struct_def| &struct_def.name == name)?;

    Some(OperationDef {
        name: arm.name.clone(),
        wire_tag: arm.tag,
        fields: struct_def.fields.clone(),
        is_virtual: virtual_operations.iter().any(|marked| marked == &arm.name),
        source: None,
        support: Some(SupportDef {
            status: SupportStatus::Provisional,
            reason: Some(
                "operation derived from operation static_variant arm and matching struct fields"
                    .to_string(),
            ),
        }),
    })
}

fn build_object_types(facts: &SourceFacts, structs: &[StructDef]) -> Vec<ObjectTypeDef> {
    let struct_names = structs
        .iter()
        .map(|struct_def| struct_def.name.as_str())
        .collect::<BTreeSet<_>>();
    let mut object_types = facts
        .object_types
        .iter()
        .map(|raw| raw_object_type_to_def(raw, &struct_names))
        .collect::<Vec<_>>();

    object_types.sort_by(|left, right| {
        left.object_space
            .cmp(&right.object_space)
            .then(left.type_id.cmp(&right.type_id))
            .then(left.object_type.cmp(&right.object_type))
    });
    object_types
}

fn raw_object_type_to_def(raw: &RawObjectType, struct_names: &BTreeSet<&str>) -> ObjectTypeDef {
    let struct_ref = raw
        .struct_ref
        .as_deref()
        .filter(|name| struct_names.contains(name))
        .map(ToString::to_string);

    ObjectTypeDef {
        object_type: raw.object_type.clone(),
        cpp_alias: raw.cpp_alias.clone(),
        object_space: raw.object_space,
        type_id: raw.type_id,
        struct_ref,
        source: Some(source_meta(&raw.object_type, &raw.source)),
        support: Some(SupportDef {
            status: SupportStatus::Provisional,
            reason: Some(format!(
                "object type extracted from GRAPHENE_DEFINE_IDS in namespace `{}` as `{}` from space `{}`",
                raw.id_namespace, raw.object_type_name, raw.object_space_name
            )),
        }),
    }
}

fn populate_protocol_object_unions(
    rpc_methods: &mut [RpcMethodDef],
    object_types: &[ObjectTypeDef],
) {
    let known_object_types = object_types
        .iter()
        .map(|object_type| object_type.object_type.clone())
        .collect::<Vec<_>>();

    for method in rpc_methods {
        if let Some(returns) = &mut method.returns {
            populate_protocol_object_union(returns, &known_object_types);
        }
        for param in &mut method.params {
            populate_protocol_object_union(&mut param.ty, &known_object_types);
        }
    }
}

fn populate_protocol_object_union(ty: &mut TypeRef, known_object_types: &[String]) {
    match ty {
        TypeRef::ProtocolObjectUnion { object_types } if object_types.is_empty() => {
            *object_types = known_object_types.to_vec();
        }
        TypeRef::Optional { inner } | TypeRef::Vector { inner } | TypeRef::Set { inner, .. } => {
            populate_protocol_object_union(inner, known_object_types)
        }
        TypeRef::Map { key, value, .. } | TypeRef::FlatMap { key, value, .. } => {
            populate_protocol_object_union(key, known_object_types);
            populate_protocol_object_union(value, known_object_types);
        }
        TypeRef::Pair { first, second } => {
            populate_protocol_object_union(first, known_object_types);
            populate_protocol_object_union(second, known_object_types);
        }
        _ => {}
    }
}

fn collect_refs_from_type(
    ty: &TypeRef,
    struct_refs: &mut BTreeSet<String>,
    static_variant_refs: &mut BTreeSet<String>,
) {
    match ty {
        TypeRef::Ref { name } => {
            struct_refs.insert(name.clone());
        }
        TypeRef::StaticVariantRef { name } => {
            static_variant_refs.insert(name.clone());
        }
        TypeRef::Optional { inner } | TypeRef::Vector { inner } | TypeRef::Set { inner, .. } => {
            collect_refs_from_type(inner, struct_refs, static_variant_refs)
        }
        TypeRef::Map { key, value, .. } | TypeRef::FlatMap { key, value, .. } => {
            collect_refs_from_type(key, struct_refs, static_variant_refs);
            collect_refs_from_type(value, struct_refs, static_variant_refs);
        }
        TypeRef::Pair { first, second } => {
            collect_refs_from_type(first, struct_refs, static_variant_refs);
            collect_refs_from_type(second, struct_refs, static_variant_refs);
        }
        _ => {}
    }
}

fn find_raw_static_variant<'a>(facts: &'a SourceFacts, name: &str) -> Option<&'a RawStaticVariant> {
    facts
        .static_variants
        .iter()
        .find(|variant| variant.name == name)
}

fn raw_static_variant_to_def(raw: &RawStaticVariant) -> StaticVariantDef {
    StaticVariantDef {
        name: raw.name.clone(),
        kind: "fc_static_variant".to_string(),
        json: "tagged_tuple".to_string(),
        fc: "static_variant".to_string(),
        variants: raw
            .variants
            .iter()
            .enumerate()
            .map(|(index, variant)| StaticVariantArmDef {
                tag: index as u32,
                name: variant.clone(),
                ty: resolve_cpp_type(variant),
                support: Some(SupportDef {
                    status: SupportStatus::Provisional,
                    reason: Some("static variant arm extracted from C++ type list".to_string()),
                }),
            })
            .collect(),
        source: Some(source_meta(&raw.name, &raw.source)),
        support: Some(SupportDef {
            status: SupportStatus::Provisional,
            reason: Some("static variant extracted from C++ type list".to_string()),
        }),
    }
}

fn fee_parameters_static_variant_to_def(facts: &SourceFacts) -> Option<StaticVariantDef> {
    let operation = find_raw_static_variant(facts, "operation")?;
    Some(StaticVariantDef {
        name: "fee_parameters".to_string(),
        kind: "fc_static_variant".to_string(),
        json: "tagged_tuple".to_string(),
        fc: "static_variant".to_string(),
        variants: operation
            .variants
            .iter()
            .enumerate()
            .map(|(index, operation_name)| {
                let has_legacy_fee_parameters =
                    nested_reflect_for(operation_name, "fee_parameters_type", facts).is_some();
                let nested_name = if has_legacy_fee_parameters {
                    "fee_parameters_type"
                } else {
                    "fee_params_t"
                };
                let fee_params_name = nested_struct_name(operation_name, nested_name);
                StaticVariantArmDef {
                    tag: index as u32,
                    name: fee_params_name.clone(),
                    ty: TypeRef::Ref {
                        name: fee_params_name,
                    },
                    support: Some(SupportDef {
                        status: SupportStatus::Provisional,
                        reason: Some(
                            format!("fee_parameters arm synthesized from operation static_variant arm and nested {nested_name}"),
                        ),
                    }),
                }
            })
            .collect(),
        source: Some(source_meta("fee_parameters", &operation.source)),
        support: Some(SupportDef {
            status: SupportStatus::Provisional,
            reason: Some(
                "fee_parameters synthesized from transform_to_fee_parameters<operation>".to_string(),
            ),
        }),
    })
}

fn find_raw_class<'a>(facts: &'a SourceFacts, name: &str) -> Option<&'a RawClass> {
    // Unqualified type references resolve to top-level classes; a nested class
    // with the same short name (extracted from an earlier-sorted file) must
    // not shadow them. Names that only exist nested still resolve as before.
    facts
        .classes
        .iter()
        .find(|class| class.name == name && class.qualified_name.is_none())
        .or_else(|| facts.classes.iter().find(|class| class.name == name))
}

fn raw_class_to_struct_def(
    class: &RawClass,
    facts: &SourceFacts,
    diagnostics: &mut Vec<String>,
) -> StructDef {
    let reflect = find_raw_reflect(facts, class);
    let mut fields = reflected_or_declared_fields(class, reflect, facts, diagnostics);
    prepend_inherited_object_id_field(class, facts, &mut fields);
    let support_reason = if reflect.is_some() {
        "fields ordered and filtered by FC_REFLECT; field declarations provide types"
    } else {
        "class fields extracted from C++ declaration; FC_REFLECT validation pending"
    };

    StructDef {
        name: class.name.clone(),
        source_name: class.qualified_name.clone(),
        kind: StructKind::Struct,
        wire_tag: None,
        fields,
        support: Some(SupportDef {
            status: SupportStatus::Provisional,
            reason: Some(support_reason.to_string()),
        }),
    }
}

fn prepend_inherited_object_id_field(
    class: &RawClass,
    facts: &SourceFacts,
    fields: &mut Vec<FieldDef>,
) {
    if fields.iter().any(|field| field.name == "id") {
        return;
    }

    let Some(object_type) = facts
        .object_types
        .iter()
        .find(|object_type| object_type.struct_ref.as_deref() == Some(class.name.as_str()))
    else {
        // Plugin objects (e.g. market-history buckets) derive from
        // graphene::db::object without registering in the object-type macros;
        // they still expose a generic object id in JSON.
        if class_derives_from_db_object(class, facts) {
            fields.insert(
                0,
                FieldDef {
                    index: 0,
                    name: "id".to_string(),
                    ty: TypeRef::ObjectId,
                    source: Some(source_meta("id", &class.source)),
                    support: Some(SupportDef {
                        status: SupportStatus::Provisional,
                        reason: Some(
                            "generic object id inherited from graphene::db::object".to_string(),
                        ),
                    }),
                },
            );
            for (index, field) in fields.iter_mut().enumerate() {
                field.index = index as u32;
            }
        }
        return;
    };

    fields.insert(
        0,
        FieldDef {
            index: 0,
            name: "id".to_string(),
            ty: TypeRef::ProtocolObjectId {
                object_type: object_type.object_type.clone(),
            },
            source: Some(source_meta("id", &class.source)),
            support: Some(SupportDef {
                status: SupportStatus::Provisional,
                reason: Some(
                    "inherited object id from graphene::db::object for reflected Graphene object"
                        .to_string(),
                ),
            }),
        },
    );

    for (index, field) in fields.iter_mut().enumerate() {
        field.index = index as u32;
    }
}

#[test]
fn reflected_api_wrappers_keep_inherited_object_ids_through_multiple_levels() {
    let source = SourceLoc {
        file: "api_objects.hpp".into(),
        line: 1,
    };
    let mut facts = SourceFacts::default();
    for (name, base, field) in [
        ("asset_object", "graphene::db::object", "symbol"),
        ("extended_asset_object", "asset_object", "collateral"),
        ("further_asset_object", "extended_asset_object", "extra"),
    ] {
        facts.classes.push(RawClass {
            extension_aliases: Default::default(),
            name: name.into(),
            qualified_name: None,
            methods: vec![],
            fields: vec![crate::extract::RawField {
                name: field.into(),
                type_expr: "string".into(),
                source: source.clone(),
            }],
            source: source.clone(),
        });
        facts.reflects.push(RawReflect {
            type_name: name.into(),
            bases: vec![base.into()],
            fields: vec![field.into()],
            derived: true,
            source: source.clone(),
        });
    }
    facts.object_types.push(crate::extract::RawObjectType {
        object_type: "asset".into(),
        cpp_alias: "asset_id_type".into(),
        object_space_name: "protocol_ids".into(),
        object_space: Some(1),
        object_type_name: "asset_object_type".into(),
        type_id: Some(3),
        struct_ref: Some("asset_object".into()),
        source,
        id_namespace: "protocol".into(),
    });
    for expected in [
        TypeRef::ProtocolObjectId {
            object_type: "asset".into(),
        },
        TypeRef::ObjectId,
    ] {
        let mut diagnostics = Vec::new();
        let result = raw_class_to_struct_def(&facts.classes[2], &facts, &mut diagnostics);
        assert!(diagnostics.is_empty());
        assert_eq!(
            result
                .fields
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>(),
            ["id", "symbol", "collateral", "extra"]
        );
        assert_eq!(result.fields[0].ty, expected);
        assert_eq!(
            result.fields.iter().map(|f| f.index).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        facts.object_types.clear();
    }
}

fn is_graphene_db_object_base(base: &str) -> bool {
    let base = base.trim();
    // `graphene::chain::object` is `graphene::db::object` re-exported via
    // `using graphene::db::object;`.
    (base.starts_with("graphene") && base.ends_with("::object")) || base.contains("abstract_object")
}

fn class_derives_from_db_object(class: &RawClass, facts: &SourceFacts) -> bool {
    find_raw_reflect(facts, class).is_some_and(|reflect| {
        reflect
            .bases
            .iter()
            .any(|base| is_graphene_db_object_base(base))
    })
}

fn find_raw_reflect<'a>(facts: &'a SourceFacts, class: &RawClass) -> Option<&'a RawReflect> {
    match class.qualified_name.as_deref() {
        // A nested class only matches reflects that spell out its nesting
        // path, e.g. `stealth_confirmation::memo_data` never takes the
        // reflect of a top-level `memo_data`.
        Some(qualified) => facts
            .reflects
            .iter()
            .find(|reflect| reflect_path_matches(qualified, &reflect.type_name)),
        // A top-level class must not take a nested class's reflect either:
        // the last-segment fallback would otherwise match
        // `graphene::protocol::stealth_confirmation::memo_data` to the
        // top-level `memo_data`.
        None => facts.reflects.iter().find(|reflect| {
            reflect_type_matches(class.name.as_str(), &reflect.type_name)
                && !reflect_claimed_by_nested_class(facts, &reflect.type_name)
        }),
    }
}

fn reflect_path_matches(qualified_class: &str, reflect_type_name: &str) -> bool {
    reflect_type_name == qualified_class
        || reflect_type_name
            .strip_suffix(qualified_class)
            .is_some_and(|prefix| prefix.ends_with("::"))
}

fn reflect_claimed_by_nested_class(facts: &SourceFacts, reflect_type_name: &str) -> bool {
    facts.classes.iter().any(|class| {
        class
            .qualified_name
            .as_deref()
            .is_some_and(|qualified| reflect_path_matches(qualified, reflect_type_name))
    })
}

fn reflect_type_matches(class_name: &str, reflect_type_name: &str) -> bool {
    class_name == reflect_type_name
        || last_path_segment(class_name) == last_path_segment(reflect_type_name)
}

fn last_path_segment(value: &str) -> &str {
    value.rsplit("::").next().unwrap_or(value)
}

fn reflected_or_declared_fields(
    class: &RawClass,
    reflect: Option<&RawReflect>,
    facts: &SourceFacts,
    diagnostics: &mut Vec<String>,
) -> Vec<FieldDef> {
    let Some(reflect) = reflect else {
        return class
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                field_def(
                    index,
                    field,
                    class,
                    facts,
                    "class field declaration extracted; reflection coverage pending",
                )
            })
            .collect();
    };

    let mut fields = Vec::new();
    for base in &reflect.bases {
        if is_graphene_db_object_base(base) {
            // graphene::db::object contributes only the object id, which
            // prepend_inherited_object_id_field supplies.
            continue;
        }
        if let Some(base_class) = find_raw_class(facts, last_path_segment(base)) {
            let base_reflect = find_raw_reflect(facts, base_class);
            let mut base_fields =
                reflected_or_declared_fields(base_class, base_reflect, facts, diagnostics);
            // API wrappers such as extended_asset_object inherit the object's
            // ID as well as its declared fields. Supply it before flattening,
            // while the registered base object's typed ID is still known.
            prepend_inherited_object_id_field(base_class, facts, &mut base_fields);
            fields.extend(base_fields);
        } else {
            diagnostics.push(format!(
                "reflected base class `{base}` of `{}` was not extracted; its fields are missing from the binary layout",
                class.name
            ));
        }
    }

    // The reflect macro defines the binary layout. A reflected field the
    // class parser did not see means the emitted layout would be silently
    // wrong — that must surface, never be filter_map'd away.
    for field_name in &reflect.fields {
        let Some(field) = class.fields.iter().find(|field| &field.name == field_name) else {
            diagnostics.push(format!(
                "FC_REFLECT `{}` field `{field_name}` was not found among the parsed fields of class `{}` ({}:{}); the emitted struct layout is incomplete",
                reflect.type_name,
                class.qualified_name.as_deref().unwrap_or(&class.name),
                class.source.file.display(),
                class.source.line
            ));
            continue;
        };
        let index = fields.len();
        fields.push(field_def(
            index,
            field,
            class,
            facts,
            "field selected and ordered by FC_REFLECT",
        ));
    }

    for (index, field) in fields.iter_mut().enumerate() {
        field.index = index as u32;
    }
    fields
}

fn field_def(
    index: usize,
    field: &crate::extract::RawField,
    class: &RawClass,
    facts: &SourceFacts,
    support_reason: &str,
) -> FieldDef {
    FieldDef {
        index: index as u32,
        name: field.name.clone(),
        ty: resolve_field_type(&field.type_expr, class, facts),
        source: Some(source_meta(&field.name, &field.source)),
        support: Some(SupportDef {
            status: SupportStatus::Provisional,
            reason: Some(support_reason.to_string()),
        }),
    }
}

pub(crate) fn resolve_field_type(
    type_expr: &str,
    class: &RawClass,
    facts: &SourceFacts,
) -> TypeRef {
    if let Some(inner) = extension_inner(type_expr)
        && nested_reflect_for(&class.name, inner, facts).is_some()
    {
        return TypeRef::Ref {
            name: nested_struct_name(&class.name, inner),
        };
    }

    if nested_reflect_for(&class.name, type_expr.trim(), facts).is_some() {
        return TypeRef::Ref {
            name: nested_struct_name(&class.name, type_expr.trim()),
        };
    }

    resolve_cpp_type(type_expr)
}

fn extension_inner(type_expr: &str) -> Option<&str> {
    let value = type_expr.trim();
    let rest = value.strip_prefix("extension<")?;
    let inner = rest.strip_suffix('>')?.trim();
    if inner.is_empty() { None } else { Some(inner) }
}

fn known_core_struct_def(name: &str) -> Option<StructDef> {
    let (source_name, support_reason, fields): (&str, &str, Vec<(&str, TypeRef)>) = match name {
        "immutable_chain_parameters" => (
            "graphene::chain::immutable_chain_parameters",
            "manual core type mapping; header uses FC_REFLECT_TYPENAME without field reflection",
            vec![
                ("min_committee_member_count", TypeRef::Uint16),
                ("min_witness_count", TypeRef::Uint16),
                ("num_special_accounts", TypeRef::Uint32),
                ("num_special_assets", TypeRef::Uint32),
            ],
        ),
        "range_proof_info" => (
            "fc::ecc::range_proof_info",
            "manual RPC DTO mapping; fc::ecc::range_proof_info is returned by crypto.range_get_info",
            vec![
                (
                    "exp",
                    TypeRef::Int32 {
                        fc: None,
                        source: None,
                    },
                ),
                (
                    "mantissa",
                    TypeRef::Int32 {
                        fc: None,
                        source: None,
                    },
                ),
                (
                    "min_value",
                    TypeRef::Uint64 {
                        json: None,
                        fc: None,
                    },
                ),
                (
                    "max_value",
                    TypeRef::Uint64 {
                        json: None,
                        fc: None,
                    },
                ),
            ],
        ),
        _ => return None,
    };

    let fields = fields
        .into_iter()
        .enumerate()
        .map(|(index, (name, ty))| FieldDef {
            index: index as u32,
            name: name.to_string(),
            ty,
            source: None,
            support: Some(SupportDef {
                status: SupportStatus::Supported,
                reason: Some(support_reason.to_string()),
            }),
        })
        .collect();

    Some(StructDef {
        name: name.to_string(),
        source_name: Some(source_name.to_string()),
        kind: StructKind::Struct,
        wire_tag: None,
        fields,
        support: Some(SupportDef {
            status: SupportStatus::Supported,
            reason: Some(support_reason.to_string()),
        }),
    })
}

pub(crate) fn nested_reflect_for<'a>(
    parent: &str,
    nested: &str,
    facts: &'a SourceFacts,
) -> Option<&'a RawReflect> {
    let suffix = format!("::{parent}::{nested}");
    facts
        .reflects
        .iter()
        .find(|reflect| reflect.type_name.ends_with(&suffix))
}

pub(crate) fn nested_struct_name(parent: &str, nested: &str) -> String {
    format!("{parent}_{nested}")
}

fn nested_reflect_struct_to_def(
    facts: &SourceFacts,
    name: &str,
    diagnostics: &mut Vec<String>,
) -> Option<StructDef> {
    let reflect = facts.reflects.iter().find(|reflect| {
        nested_reflect_synthetic_name(&reflect.type_name)
            .as_deref()
            .is_some_and(|synthetic| synthetic == name)
    })?;
    // Nested classes carry their nesting path, so the reflect's qualified
    // type name selects the exact instance. The previous file/line heuristic
    // paired every bottom-of-file reflect with the file's LAST nested class
    // of that short name, silently emitting empty or wrong fee_params/ext
    // structs.
    let raw = facts.classes.iter().find(|class| {
        class
            .qualified_name
            .as_deref()
            .is_some_and(|qualified| reflect_path_matches(qualified, &reflect.type_name))
    })?;

    Some(StructDef {
        name: name.to_string(),
        source_name: Some(reflect.type_name.clone()),
        kind: StructKind::Struct,
        wire_tag: None,
        fields: reflected_or_declared_fields(raw, Some(reflect), facts, diagnostics),
        support: Some(SupportDef {
            status: SupportStatus::Provisional,
            reason: Some(
                "nested struct synthesized from qualified FC_REFLECT and matching nested declaration"
                    .to_string(),
            ),
        }),
    })
}

fn nested_reflect_synthetic_name(type_name: &str) -> Option<String> {
    let mut segments = type_name.rsplit("::");
    let nested = segments.next()?;
    let parent = segments.next()?;
    Some(nested_struct_name(parent, nested))
}

fn source_meta(name: &str, source: &SourceLoc) -> SourceMeta {
    SourceMeta {
        name: Some(name.to_string()),
        legacy_name: None,
        file: Some(source.file.display().to_string()),
        line: Some(source.line as u32),
    }
}

pub fn generate_from_config(path: impl AsRef<Path>) -> Result<GenerateResult> {
    let config_path = path.as_ref();
    let mut config = load_config(config_path)?;
    let source_set = discover_sources(config_path, &config.source)?;
    config.chain.chain_id = resolve_chain_id(&config.chain, &source_set.chain_repo)?;
    config.chain.max_share_supply = Some(read_max_share_supply(&source_set.chain_repo)?);
    let facts = extract_source_facts(&source_set)?;
    let rpc_resolution = resolve_rpc_methods(&config, &facts);
    let resolved_rpc_method_count = rpc_resolution.methods.len();
    let class_count = facts.classes.len();
    let method_declaration_count = facts.classes.iter().map(|class| class.methods.len()).sum();
    let field_declaration_count = facts.classes.iter().map(|class| class.fields.len()).sum();
    let static_variant_count = facts.static_variants.len();
    let mut diagnostics: Vec<String> = Vec::new();
    diagnostics.extend(
        facts
            .diagnostics
            .iter()
            .map(|diagnostic| format!("extract: {} ({})", diagnostic.message, diagnostic.code)),
    );
    diagnostics.extend(
        rpc_resolution
            .diagnostics
            .iter()
            .map(|diagnostic| format!("resolve: {} ({})", diagnostic.message, diagnostic.code)),
    );
    let build = build_protocol(&config, &facts, rpc_resolution.methods);
    diagnostics.extend(
        build
            .diagnostics
            .iter()
            .map(|diagnostic| format!("build: {diagnostic}")),
    );
    let protocol = build.protocol;
    let resolved_wallet_method_count = protocol
        .wallet_api
        .as_ref()
        .map_or(0, |wallet_api| wallet_api.methods.len());
    let resolved_struct_count = protocol.structs.len();
    let resolved_static_variant_count = protocol.static_variants.len();
    let validation_issues = validate_protocol(&protocol);
    let diagnostic_count = diagnostics.len();
    let output_path = write_protocol_json(config_path, &config.output.dist, &protocol)?;

    Ok(GenerateResult {
        output_path,
        rpc_api_count: config.rpc_apis.len(),
        selected_method_count: config.rpc_apis.iter().map(|api| api.methods.len()).sum(),
        source_file_count: source_set.files.len(),
        fc_api_count: facts.fc_apis.len(),
        class_count,
        method_declaration_count,
        field_declaration_count,
        static_variant_count,
        resolved_struct_count,
        resolved_static_variant_count,
        resolved_rpc_method_count,
        resolved_wallet_method_count,
        diagnostic_count,
        diagnostics,
        validation_issues,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GeneratorConfig;
    use crate::extract::{RawEnumValue, RawField};
    use open_graphene_json_schema::OrderingRule;

    #[test]
    fn build_protocol_emits_enums_from_reflect_enum() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            enums: vec![RawEnum {
                name: "graphene::protocol::restriction::function_type".to_string(),
                values: vec![
                    RawEnumValue {
                        name: "func_eq".to_string(),
                        value: 0,
                    },
                    RawEnumValue {
                        name: "func_ne".to_string(),
                        value: 1,
                    },
                ],
                source: SourceLoc {
                    file: PathBuf::from("restriction.hpp"),
                    line: 117,
                },
            }],
            ..SourceFacts::default()
        };

        let protocol = build_protocol(&config, &facts, vec![]).protocol;

        assert_eq!(protocol.enums.len(), 1);
        assert_eq!(protocol.enums[0].name, "function_type");
        assert_eq!(protocol.enums[0].underlying, IntType::I32);
        assert_eq!(protocol.enums[0].values[0].name, "func_eq");
        assert_eq!(protocol.enums[0].values[1].value, 1);
    }

    #[test]
    fn build_protocol_emits_object_types_and_populates_protocol_object_union() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"

            [[rpc_apis]]
            name = "database"
            class = "database_api"
            discover_method = "database"
            methods = ["get_objects"]
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            object_types: vec![RawObjectType {
                object_type: "account".to_string(),
                cpp_alias: "account_id_type".to_string(),
                object_space_name: "protocol_ids".to_string(),
                object_space: Some(1),
                object_type_name: "account_object_type".to_string(),
                type_id: Some(2),
                struct_ref: Some("account_object".to_string()),
                source: SourceLoc {
                    file: PathBuf::from("types.hpp"),
                    line: 10,
                },
                id_namespace: "protocol".to_string(),
            }],
            ..SourceFacts::default()
        };
        let rpc_methods = vec![RpcMethodDef {
            name: "get_objects".to_string(),
            api_class: "database_api".to_string(),
            api_name: Some("database".to_string()),
            params: vec![],
            returns: Some(TypeRef::Vector {
                inner: Box::new(TypeRef::Optional {
                    inner: Box::new(TypeRef::ProtocolObjectUnion {
                        object_types: vec![],
                    }),
                }),
            }),
            is_subscription: false,
            notices: vec![],
            binding_hints: None,
            doc: None,
            source: None,
            support: None,
        }];

        let protocol = build_protocol(&config, &facts, rpc_methods).protocol;

        assert_eq!(protocol.object_types.len(), 1);
        assert_eq!(protocol.object_types[0].object_type, "account");
        let Some(TypeRef::Vector { inner }) = &protocol.rpc_methods[0].returns else {
            panic!("expected vector return");
        };
        let TypeRef::Optional { inner } = inner.as_ref() else {
            panic!("expected optional inner");
        };
        let TypeRef::ProtocolObjectUnion { object_types } = inner.as_ref() else {
            panic!("expected protocol object union");
        };
        assert_eq!(object_types, &vec!["account".to_string()]);
    }

    #[test]
    fn build_protocol_adds_inherited_id_to_object_structs() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            classes: vec![RawClass {
                extension_aliases: Default::default(),
                name: "limit_order_object".to_string(),
                qualified_name: Some("graphene::chain::limit_order_object".to_string()),
                methods: vec![],
                fields: vec![RawField {
                    name: "seller".to_string(),
                    type_expr: "account_id_type".to_string(),
                    source: SourceLoc {
                        file: PathBuf::from("market_object.hpp"),
                        line: 47,
                    },
                }],
                source: SourceLoc {
                    file: PathBuf::from("market_object.hpp"),
                    line: 45,
                },
            }],
            object_types: vec![RawObjectType {
                object_type: "limit_order".to_string(),
                cpp_alias: "limit_order_id_type".to_string(),
                object_space_name: "protocol_ids".to_string(),
                object_space: Some(1),
                object_type_name: "limit_order_object_type".to_string(),
                type_id: Some(7),
                struct_ref: Some("limit_order_object".to_string()),
                source: SourceLoc {
                    file: PathBuf::from("types.hpp"),
                    line: 10,
                },
                id_namespace: "protocol".to_string(),
            }],
            ..SourceFacts::default()
        };
        let rpc_methods = vec![RpcMethodDef {
            name: "get_limit_orders".to_string(),
            api_class: "database_api".to_string(),
            api_name: Some("database".to_string()),
            params: vec![],
            returns: Some(TypeRef::Vector {
                inner: Box::new(TypeRef::Ref {
                    name: "limit_order_object".to_string(),
                }),
            }),
            is_subscription: false,
            notices: vec![],
            binding_hints: None,
            doc: None,
            source: None,
            support: None,
        }];

        let protocol = build_protocol(&config, &facts, rpc_methods).protocol;

        assert_eq!(
            protocol.object_types[0].struct_ref.as_deref(),
            Some("limit_order_object")
        );
        let limit_order = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "limit_order_object")
            .expect("limit_order_object emitted");
        assert_eq!(limit_order.fields[0].name, "id");
        assert_eq!(
            limit_order.fields[0].ty,
            TypeRef::ProtocolObjectId {
                object_type: "limit_order".to_string()
            }
        );
        assert_eq!(limit_order.fields[1].name, "seller");
        assert_eq!(limit_order.fields[1].index, 1);
    }

    #[test]
    fn build_protocol_seeds_configured_object_structs() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            object_structs = ["asset_object"]

            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            classes: vec![RawClass {
                extension_aliases: Default::default(),
                name: "asset_object".to_string(),
                qualified_name: Some("graphene::chain::asset_object".to_string()),
                methods: vec![],
                fields: vec![RawField {
                    name: "symbol".to_string(),
                    type_expr: "string".to_string(),
                    source: SourceLoc {
                        file: PathBuf::from("asset_object.hpp"),
                        line: 80,
                    },
                }],
                source: SourceLoc {
                    file: PathBuf::from("asset_object.hpp"),
                    line: 75,
                },
            }],
            object_types: vec![RawObjectType {
                object_type: "asset".to_string(),
                cpp_alias: "asset_id_type".to_string(),
                object_space_name: "protocol_ids".to_string(),
                object_space: Some(1),
                object_type_name: "asset_object_type".to_string(),
                type_id: Some(3),
                struct_ref: Some("asset_object".to_string()),
                source: SourceLoc {
                    file: PathBuf::from("types.hpp"),
                    line: 10,
                },
                id_namespace: "protocol".to_string(),
            }],
            ..SourceFacts::default()
        };

        let protocol = build_protocol(&config, &facts, vec![]).protocol;

        let asset = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "asset_object")
            .expect("configured asset_object emitted");
        assert_eq!(asset.fields[0].name, "id");
        assert_eq!(asset.fields[1].name, "symbol");
        assert_eq!(
            protocol.object_types[0].struct_ref.as_deref(),
            Some("asset_object")
        );
    }

    #[test]
    fn build_protocol_emits_operations_from_operation_static_variant() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            classes: vec![RawClass {
                extension_aliases: Default::default(),
                name: "transfer_operation".to_string(),
                qualified_name: Some("graphene::protocol::transfer_operation".to_string()),
                methods: vec![],
                fields: vec![RawField {
                    name: "fee".to_string(),
                    type_expr: "asset".to_string(),
                    source: SourceLoc {
                        file: PathBuf::from("transfer.hpp"),
                        line: 11,
                    },
                }],
                source: SourceLoc {
                    file: PathBuf::from("transfer.hpp"),
                    line: 10,
                },
            }],
            static_variants: vec![RawStaticVariant {
                name: "operation".to_string(),
                variants: vec!["transfer_operation".to_string()],
                source: SourceLoc {
                    file: PathBuf::from("operations.hpp"),
                    line: 20,
                },
            }],
            ..SourceFacts::default()
        };
        let rpc_methods = vec![RpcMethodDef {
            name: "get_op".to_string(),
            api_class: "database_api".to_string(),
            api_name: Some("database".to_string()),
            params: vec![],
            returns: Some(TypeRef::StaticVariantRef {
                name: "operation".to_string(),
            }),
            is_subscription: false,
            notices: vec![],
            binding_hints: None,
            doc: None,
            source: None,
            support: None,
        }];

        let protocol = build_protocol(&config, &facts, rpc_methods).protocol;

        assert_eq!(protocol.operations.len(), 1);
        assert_eq!(protocol.operations[0].name, "transfer_operation");
        assert_eq!(protocol.operations[0].wire_tag, 0);
        assert_eq!(protocol.operations[0].fields.len(), 1);
        assert_eq!(protocol.operations[0].fields[0].name, "fee");
    }

    #[test]
    fn build_protocol_seeds_base_transaction_struct() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            classes: vec![
                RawClass {
                    extension_aliases: Default::default(),
                    name: "transaction".to_string(),
                    qualified_name: Some("graphene::protocol::transaction".to_string()),
                    methods: vec![],
                    fields: vec![
                        RawField {
                            name: "ref_block_num".to_string(),
                            type_expr: "uint16_t".to_string(),
                            source: SourceLoc {
                                file: PathBuf::from("transaction.hpp"),
                                line: 78,
                            },
                        },
                        RawField {
                            name: "ref_block_prefix".to_string(),
                            type_expr: "uint32_t".to_string(),
                            source: SourceLoc {
                                file: PathBuf::from("transaction.hpp"),
                                line: 84,
                            },
                        },
                        RawField {
                            name: "expiration".to_string(),
                            type_expr: "fc::time_point_sec".to_string(),
                            source: SourceLoc {
                                file: PathBuf::from("transaction.hpp"),
                                line: 91,
                            },
                        },
                        RawField {
                            name: "operations".to_string(),
                            type_expr: "vector<operation>".to_string(),
                            source: SourceLoc {
                                file: PathBuf::from("transaction.hpp"),
                                line: 93,
                            },
                        },
                        RawField {
                            name: "extensions".to_string(),
                            type_expr: "extensions_type".to_string(),
                            source: SourceLoc {
                                file: PathBuf::from("transaction.hpp"),
                                line: 94,
                            },
                        },
                    ],
                    source: SourceLoc {
                        file: PathBuf::from("transaction.hpp"),
                        line: 69,
                    },
                },
                RawClass {
                    extension_aliases: Default::default(),
                    name: "signed_transaction".to_string(),
                    qualified_name: Some("graphene::protocol::signed_transaction".to_string()),
                    methods: vec![],
                    fields: vec![RawField {
                        name: "signatures".to_string(),
                        type_expr: "vector<signature_type>".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("transaction.hpp"),
                            line: 217,
                        },
                    }],
                    source: SourceLoc {
                        file: PathBuf::from("transaction.hpp"),
                        line: 203,
                    },
                },
            ],
            reflects: vec![
                RawReflect {
                    type_name: "graphene::protocol::transaction".to_string(),
                    bases: vec![],
                    fields: vec![
                        "ref_block_num".to_string(),
                        "ref_block_prefix".to_string(),
                        "expiration".to_string(),
                        "operations".to_string(),
                        "extensions".to_string(),
                    ],
                    source: SourceLoc {
                        file: PathBuf::from("transaction.hpp"),
                        line: 307,
                    },
                    derived: false,
                },
                RawReflect {
                    type_name: "graphene::protocol::signed_transaction".to_string(),
                    bases: vec!["graphene::protocol::transaction".to_string()],
                    fields: vec!["signatures".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("transaction.hpp"),
                        line: 310,
                    },
                    derived: true,
                },
            ],
            static_variants: vec![
                RawStaticVariant {
                    name: "operation".to_string(),
                    variants: vec!["transfer_operation".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("operations.hpp"),
                        line: 70,
                    },
                },
                RawStaticVariant {
                    name: "future_extensions".to_string(),
                    variants: vec!["void_t".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("types.hpp"),
                        line: 30,
                    },
                },
            ],
            ..SourceFacts::default()
        };

        let protocol = build_protocol(&config, &facts, vec![]).protocol;
        let transaction = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "transaction")
            .expect("transaction emitted");

        assert_eq!(
            transaction
                .fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>(),
            vec![
                "ref_block_num",
                "ref_block_prefix",
                "expiration",
                "operations",
                "extensions"
            ]
        );
        assert_eq!(transaction.fields[0].ty, TypeRef::Uint16);
        assert_eq!(transaction.fields[1].ty, TypeRef::Uint32);
        assert_eq!(transaction.fields[2].ty, TypeRef::TimePointSec);
        assert_eq!(
            transaction.fields[3].ty,
            TypeRef::Vector {
                inner: Box::new(TypeRef::StaticVariantRef {
                    name: "operation".to_string()
                })
            }
        );
        assert_eq!(
            transaction.fields[4].ty,
            TypeRef::Set {
                inner: Box::new(TypeRef::StaticVariantRef {
                    name: "future_extensions".to_string()
                }),
                ordering: OrderingRule::StaticVariantTag,
            }
        );
        assert!(
            protocol
                .static_variants
                .iter()
                .any(|variant| variant.name == "operation")
        );
        assert!(
            protocol
                .static_variants
                .iter()
                .any(|variant| variant.name == "future_extensions")
        );
        let signed_transaction = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "signed_transaction")
            .expect("signed_transaction emitted");
        assert_eq!(
            signed_transaction
                .fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>(),
            vec![
                "ref_block_num",
                "ref_block_prefix",
                "expiration",
                "operations",
                "extensions",
                "signatures"
            ]
        );
        assert_eq!(
            signed_transaction.fields[5].ty,
            TypeRef::Vector {
                inner: Box::new(TypeRef::Signature)
            }
        );
    }

    #[test]
    fn build_protocol_includes_derived_reflect_base_fields() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            classes: vec![
                RawClass {
                    extension_aliases: Default::default(),
                    name: "block_header".to_string(),
                    qualified_name: Some("graphene::protocol::block_header".to_string()),
                    methods: vec![],
                    fields: vec![RawField {
                        name: "previous".to_string(),
                        type_expr: "block_id_type".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("block.hpp"),
                            line: 10,
                        },
                    }],
                    source: SourceLoc {
                        file: PathBuf::from("block.hpp"),
                        line: 9,
                    },
                },
                RawClass {
                    extension_aliases: Default::default(),
                    name: "maybe_signed_block_header".to_string(),
                    qualified_name: Some("graphene::app::maybe_signed_block_header".to_string()),
                    methods: vec![],
                    fields: vec![RawField {
                        name: "witness_signature".to_string(),
                        type_expr: "optional<signature_type>".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("api_objects.hpp"),
                            line: 20,
                        },
                    }],
                    source: SourceLoc {
                        file: PathBuf::from("api_objects.hpp"),
                        line: 18,
                    },
                },
            ],
            reflects: vec![
                RawReflect {
                    type_name: "graphene::protocol::block_header".to_string(),
                    bases: vec![],
                    fields: vec!["previous".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("block.hpp"),
                        line: 50,
                    },
                    derived: false,
                },
                RawReflect {
                    type_name: "graphene::app::maybe_signed_block_header".to_string(),
                    bases: vec!["graphene::protocol::block_header".to_string()],
                    fields: vec!["witness_signature".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("api_objects.hpp"),
                        line: 60,
                    },
                    derived: true,
                },
            ],
            ..SourceFacts::default()
        };
        let rpc_methods = vec![RpcMethodDef {
            name: "get_block_header".to_string(),
            api_class: "database_api".to_string(),
            api_name: Some("database".to_string()),
            params: vec![],
            returns: Some(TypeRef::Ref {
                name: "maybe_signed_block_header".to_string(),
            }),
            is_subscription: false,
            notices: vec![],
            binding_hints: None,
            doc: None,
            source: None,
            support: None,
        }];

        let protocol = build_protocol(&config, &facts, rpc_methods).protocol;
        let header = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "maybe_signed_block_header")
            .expect("maybe_signed_block_header emitted");
        assert_eq!(
            header
                .fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>(),
            vec!["previous", "witness_signature"]
        );
    }

    #[test]
    fn build_protocol_synthesizes_fee_parameters_static_variant() {
        assert_fee_parameters_variant("fee_params_t");
        assert_fee_parameters_variant("fee_parameters_type");
    }

    fn assert_fee_parameters_variant(nested_name: &str) {
        let expected_name = format!("transfer_operation_{nested_name}");
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            classes: vec![
                RawClass {
                    extension_aliases: Default::default(),
                    name: "fee_schedule".to_string(),
                    qualified_name: Some("graphene::protocol::fee_schedule".to_string()),
                    methods: vec![],
                    fields: vec![RawField {
                        name: "parameters".to_string(),
                        type_expr: "fee_parameters::flat_set_type".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("fee_schedule.hpp"),
                            line: 20,
                        },
                    }],
                    source: SourceLoc {
                        file: PathBuf::from("fee_schedule.hpp"),
                        line: 18,
                    },
                },
                RawClass {
                    extension_aliases: Default::default(),
                    name: "transfer_operation".to_string(),
                    qualified_name: Some("graphene::protocol::transfer_operation".to_string()),
                    methods: vec![],
                    fields: vec![],
                    source: SourceLoc {
                        file: PathBuf::from("transfer.hpp"),
                        line: 10,
                    },
                },
                RawClass {
                    extension_aliases: Default::default(),
                    name: nested_name.to_string(),
                    qualified_name: Some(format!("transfer_operation::{nested_name}")),
                    methods: vec![],
                    fields: vec![RawField {
                        name: "fee".to_string(),
                        type_expr: "uint64_t".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("transfer.hpp"),
                            line: 12,
                        },
                    }],
                    source: SourceLoc {
                        file: PathBuf::from("transfer.hpp"),
                        line: 11,
                    },
                },
            ],
            static_variants: vec![RawStaticVariant {
                name: "operation".to_string(),
                variants: vec!["transfer_operation".to_string()],
                source: SourceLoc {
                    file: PathBuf::from("operations.hpp"),
                    line: 30,
                },
            }],
            reflects: vec![
                RawReflect {
                    type_name: "graphene::protocol::fee_schedule".to_string(),
                    bases: vec![],
                    fields: vec!["parameters".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("fee_schedule.hpp"),
                        line: 40,
                    },
                    derived: false,
                },
                RawReflect {
                    type_name: format!("graphene::protocol::transfer_operation::{nested_name}"),
                    bases: vec![],
                    fields: vec!["fee".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("transfer.hpp"),
                        line: 41,
                    },
                    derived: false,
                },
            ],
            ..SourceFacts::default()
        };
        let rpc_methods = vec![RpcMethodDef {
            name: "get_fee_schedule".to_string(),
            api_class: "database_api".to_string(),
            api_name: Some("database".to_string()),
            params: vec![],
            returns: Some(TypeRef::Ref {
                name: "fee_schedule".to_string(),
            }),
            is_subscription: false,
            notices: vec![],
            binding_hints: None,
            doc: None,
            source: None,
            support: None,
        }];

        let protocol = build_protocol(&config, &facts, rpc_methods).protocol;
        let fee_schedule = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "fee_schedule")
            .expect("fee_schedule emitted");
        assert_eq!(
            fee_schedule.fields[0].ty,
            TypeRef::Set {
                inner: Box::new(TypeRef::StaticVariantRef {
                    name: "fee_parameters".to_string()
                }),
                ordering: open_graphene_json_schema::types::OrderingRule::StaticVariantTag,
            }
        );
        let fee_parameters = protocol
            .static_variants
            .iter()
            .find(|variant| variant.name == "fee_parameters")
            .expect("fee_parameters emitted");
        assert_eq!(fee_parameters.variants[0].tag, 0);
        assert_eq!(fee_parameters.variants[0].name, expected_name);
        assert_eq!(
            fee_parameters.variants[0].ty,
            TypeRef::Ref {
                name: expected_name.clone()
            }
        );
        let fee_params = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == expected_name)
            .expect("fee_params_t emitted");
        assert_eq!(fee_params.fields[0].name, "fee");
    }

    #[test]
    fn build_protocol_resolves_nested_extension_payload_structs() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let source = SourceLoc {
            file: PathBuf::from("account.hpp"),
            line: 10,
        };
        let facts = SourceFacts {
            classes: vec![
                RawClass {
                    extension_aliases: Default::default(),
                    name: "account_create_operation".to_string(),
                    qualified_name: Some(
                        "graphene::protocol::account_create_operation".to_string(),
                    ),
                    methods: vec![],
                    fields: vec![RawField {
                        name: "extensions".to_string(),
                        type_expr: "extension<ext>".to_string(),
                        source: source.clone(),
                    }],
                    source: source.clone(),
                },
                RawClass {
                    extension_aliases: Default::default(),
                    name: "ext".to_string(),
                    qualified_name: Some("account_create_operation::ext".to_string()),
                    methods: vec![],
                    fields: vec![RawField {
                        name: "owner_special_authority".to_string(),
                        type_expr: "special_authority".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("account.hpp"),
                            line: 20,
                        },
                    }],
                    source: SourceLoc {
                        file: PathBuf::from("account.hpp"),
                        line: 19,
                    },
                },
            ],
            static_variants: vec![RawStaticVariant {
                name: "operation".to_string(),
                variants: vec!["account_create_operation".to_string()],
                source: SourceLoc {
                    file: PathBuf::from("operations.hpp"),
                    line: 30,
                },
            }],
            reflects: vec![
                RawReflect {
                    type_name: "graphene::protocol::account_create_operation".to_string(),
                    bases: vec![],
                    fields: vec!["extensions".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("account.hpp"),
                        line: 40,
                    },
                    derived: false,
                },
                RawReflect {
                    type_name: "graphene::protocol::account_create_operation::ext".to_string(),
                    bases: vec![],
                    fields: vec!["owner_special_authority".to_string()],
                    source: SourceLoc {
                        file: PathBuf::from("account.hpp"),
                        line: 41,
                    },
                    derived: false,
                },
            ],
            ..SourceFacts::default()
        };
        let rpc_methods = vec![RpcMethodDef {
            name: "get_op".to_string(),
            api_class: "database_api".to_string(),
            api_name: Some("database".to_string()),
            params: vec![],
            returns: Some(TypeRef::StaticVariantRef {
                name: "operation".to_string(),
            }),
            is_subscription: false,
            notices: vec![],
            binding_hints: None,
            doc: None,
            source: None,
            support: None,
        }];

        let protocol = build_protocol(&config, &facts, rpc_methods).protocol;
        let parent = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "account_create_operation")
            .expect("parent struct emitted");
        assert_eq!(
            parent.fields[0].ty,
            TypeRef::Ref {
                name: "account_create_operation_ext".to_string()
            }
        );
        let nested = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "account_create_operation_ext")
            .expect("nested extension struct emitted");
        assert_eq!(
            nested.source_name.as_deref(),
            Some("graphene::protocol::account_create_operation::ext")
        );
        assert_eq!(nested.fields[0].name, "owner_special_authority");
    }

    #[test]
    fn build_protocol_uses_reflect_order_and_omits_unreflected_fields() {
        let config: GeneratorConfig = toml::from_str(
            r#"
            [chain]
            id = "bitshares"
            public_key_prefix = "BTS"

            [output]
            dist = "./dist/bitshares.open-graphene.json"

            [source]
            chain_repo = "../../blockchains/bitshares/bitshares-core"
            "#,
        )
        .expect("parse config");
        let facts = SourceFacts {
            classes: vec![RawClass {
                extension_aliases: Default::default(),
                name: "sample_operation".to_string(),
                qualified_name: Some("graphene::protocol::sample_operation".to_string()),
                methods: vec![],
                fields: vec![
                    RawField {
                        name: "b".to_string(),
                        type_expr: "uint32_t".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("sample.hpp"),
                            line: 11,
                        },
                    },
                    RawField {
                        name: "internal_cache".to_string(),
                        type_expr: "uint32_t".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("sample.hpp"),
                            line: 12,
                        },
                    },
                    RawField {
                        name: "a".to_string(),
                        type_expr: "bool".to_string(),
                        source: SourceLoc {
                            file: PathBuf::from("sample.hpp"),
                            line: 13,
                        },
                    },
                ],
                source: SourceLoc {
                    file: PathBuf::from("sample.hpp"),
                    line: 10,
                },
            }],
            static_variants: vec![RawStaticVariant {
                name: "operation".to_string(),
                variants: vec!["sample_operation".to_string()],
                source: SourceLoc {
                    file: PathBuf::from("operations.hpp"),
                    line: 20,
                },
            }],
            reflects: vec![RawReflect {
                type_name: "graphene::protocol::sample_operation".to_string(),
                bases: vec![],
                fields: vec!["a".to_string(), "b".to_string()],
                source: SourceLoc {
                    file: PathBuf::from("sample.hpp"),
                    line: 30,
                },
                derived: false,
            }],
            ..SourceFacts::default()
        };
        let rpc_methods = vec![RpcMethodDef {
            name: "get_op".to_string(),
            api_class: "database_api".to_string(),
            api_name: Some("database".to_string()),
            params: vec![],
            returns: Some(TypeRef::StaticVariantRef {
                name: "operation".to_string(),
            }),
            is_subscription: false,
            notices: vec![],
            binding_hints: None,
            doc: None,
            source: None,
            support: None,
        }];

        let protocol = build_protocol(&config, &facts, rpc_methods).protocol;

        let sample = protocol
            .structs
            .iter()
            .find(|struct_def| struct_def.name == "sample_operation")
            .expect("sample struct emitted");
        assert_eq!(
            sample
                .fields
                .iter()
                .map(|field| field.name.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b"]
        );
        assert_eq!(protocol.operations[0].fields[0].name, "a");
        assert_eq!(protocol.operations[0].fields[1].name, "b");
    }
}
