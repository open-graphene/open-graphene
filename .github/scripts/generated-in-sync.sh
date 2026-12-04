#!/usr/bin/env bash
# Regenerates every generated file and fails when the committed tree differs from the output.
#
# The BitShares and R-Squared specs are generated from their public chain sources at the commits
# below, fetched into blockchains/ (ignored by git). The Mirrornet spec comes from mirrornet-core,
# a private repository: it is regenerated only when MIRRORNET_CORE_REPO names a checkout of it
# (at the commit the spec was made from); otherwise the committed Mirrornet spec is taken as
# given and only what is generated from it is checked. Every binding (Rust and TypeScript) and
# dist/schema.json are regenerated from the committed specs.
set -euo pipefail

BITSHARES_CORE_COMMIT=b92b82ba3e57381d111f28383e8cfa89a8356966
RSQUARED_CORE_COMMIT=137a5b7c1e2da23b29ea101631229e165a15a851

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${repo_root}"

tree_state() {
  git status --porcelain
  git diff
}
before="$(tree_state | shasum)"

fetch_chain_source() {
  local url="$1" dir="$2" commit="$3"
  if [[ -d "${dir}/.git" ]] && [[ "$(git -C "${dir}" rev-parse HEAD)" == "${commit}" ]]; then
    return
  fi
  rm -rf "${dir}"
  mkdir -p "${dir}"
  git -C "${dir}" init -q
  git -C "${dir}" remote add origin "${url}"
  git -C "${dir}" fetch -q --depth 1 origin "${commit}"
  git -C "${dir}" checkout -q FETCH_HEAD
}

echo "::group::specs"
fetch_chain_source https://github.com/bitshares/bitshares-core.git \
  blockchains/bitshares/bitshares-core "${BITSHARES_CORE_COMMIT}"
fetch_chain_source https://github.com/R-Squared-Project/R-Squared-core.git \
  blockchains/rsquared/R-Squared-core "${RSQUARED_CORE_COMMIT}"
open-graphene-packages/rust/graphene-chain-bitshares/graphene-chain-bitshares-spec/bin/gen.sh
open-graphene-packages/rust/graphene-chain-rsquared/graphene-chain-rsquared-spec/bin/gen.sh
if [[ -n "${MIRRORNET_CORE_REPO:-}" ]]; then
  open-graphene-packages/rust/graphene-chain-mirrornet/graphene-chain-mirrornet-spec/bin/gen.sh
else
  echo "MIRRORNET_CORE_REPO is unset: the committed Mirrornet spec is taken as given"
fi
echo "::endgroup::"

echo "::group::bindings and schema"
for chain in mirrornet bitshares rsquared; do
  "open-graphene-packages/rust/graphene-chain-${chain}/graphene-chain-${chain}-bindings/bin/gen.sh"
done
open-graphene/crates/open-graphene-json-schema/bin/gen.sh
cargo fetch --manifest-path open-graphene/crates/open-graphene-gen-bindings-ts/Cargo.toml
(cd open-graphene-packages/typescript && pnpm generate:check)
echo "::endgroup::"

after="$(tree_state | shasum)"
if [[ "${before}" != "${after}" ]]; then
  echo "Generated output drifted: rerun the generators and commit the result." >&2
  git status --short >&2
  git diff --stat >&2
  exit 1
fi
echo "every generated file equals what the generators give"
