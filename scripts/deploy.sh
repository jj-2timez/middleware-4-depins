#!/usr/bin/env bash
set -euo pipefail

ACCOUNT_ID="${1:-ruthless-quiver.testnet}"

if [[ -z "${KEYCHAIN_CMD:-}" ]]; then
  if [[ -f "${HOME}/.near-credentials/testnet/${ACCOUNT_ID}.json" ]]; then
    KEYCHAIN_CMD="sign-with-legacy-keychain"
  else
    KEYCHAIN_CMD="sign-with-keychain"
  fi
fi

cd "$(dirname "$0")/../crates/contracts"

exec cargo near deploy build-non-reproducible-wasm "$ACCOUNT_ID" \
  with-init-call new json-args '{"metadata":{"spec":"nft-1.0.0","name":"IoT Device Registry","symbol":"IOTDEV"}}' \
  prepaid-gas '30.0 Tgas' \
  attached-deposit '0 NEAR' \
  network-config testnet \
  "$KEYCHAIN_CMD" \
  send
