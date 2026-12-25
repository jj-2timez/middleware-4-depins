#!/usr/bin/env bash
set -euo pipefail

mkdir -p data

NETWORK="${NEAR_NETWORK:-testnet}"
CONTRACT_ID="${NEAR_CONTRACT_ID:-ruthless-quiver.testnet}"
ACCOUNT_ID="${NEAR_ACCOUNT_ID:-}"
PRIVATE_KEY="${NEAR_PRIVATE_KEY:-}"

if [[ -z "$PRIVATE_KEY" ]]; then
  CANDIDATE_ACCOUNT="${ACCOUNT_ID:-$CONTRACT_ID}"
  CRED_FILE="${HOME}/.near-credentials/${NETWORK}/${CANDIDATE_ACCOUNT}.json"
  if [[ -f "$CRED_FILE" ]]; then
    EXTRACTED_KEY="$(sed -n 's/.*"private_key"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p; s/.*"secret_key"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$CRED_FILE" | head -n 1)"
    if [[ -n "$EXTRACTED_KEY" ]]; then
      ACCOUNT_ID="$CANDIDATE_ACCOUNT"
      PRIVATE_KEY="$EXTRACTED_KEY"
      echo "Loaded signer credentials for ${ACCOUNT_ID} from ${CRED_FILE}"
    fi
  fi
fi

exec wasmtime serve \
  -S cli=y \
  --addr "${ADDR:-127.0.0.1:8080}" \
  --dir ./data::/data \
  --env INDRADB_PATH=/data/indradb.json \
  --env "NEAR_NETWORK=${NETWORK}" \
  --env "NEAR_CONTRACT_ID=${CONTRACT_ID}" \
  ${ACCOUNT_ID:+--env "NEAR_ACCOUNT_ID=${ACCOUNT_ID}"} \
  ${PRIVATE_KEY:+--env "NEAR_PRIVATE_KEY=${PRIVATE_KEY}"} \
  ${NEAR_RPC_URL:+--env "NEAR_RPC_URL=${NEAR_RPC_URL}"} \
  target/wasm32-wasip2/debug/app.wasm
