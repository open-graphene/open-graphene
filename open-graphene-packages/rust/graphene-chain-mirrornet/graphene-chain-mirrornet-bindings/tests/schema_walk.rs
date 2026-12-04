//! The OpenAPI schemas of a static variant: walking its dependencies registers every payload,
//! stops on the operations a proposal embeds again, and leaves no trace for the next walk.

use graphene_chain_mirrornet_bindings::generated::static_variants::Operation;
use utoipa::ToSchema;

fn walk_operation() -> Vec<String> {
    let mut schemas = Vec::new();
    <Operation as ToSchema>::schemas(&mut schemas);

    schemas.into_iter().map(|(name, _)| name).collect()
}

#[test]
fn registers_the_payloads_and_ends_although_proposals_embed_operations() {
    let names = walk_operation();

    assert!(names.iter().any(|name| name.ends_with("TransferOperation")));
    assert!(
        names
            .iter()
            .any(|name| name.ends_with("ProposalCreateOperation"))
    );
    assert!(
        names.iter().all(|name| !name.contains("walking")),
        "the marker of the walk is gone: {names:?}"
    );
}

#[test]
fn a_second_walk_registers_the_same_schemas() {
    let first = walk_operation();
    let second = walk_operation();

    assert_eq!(first, second);
}
