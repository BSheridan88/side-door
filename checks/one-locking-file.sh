#!/bin/sh
# The encryption library may only be used in core/src/mls.rs.
set -eu
cd "$(dirname "$0")/.."
found=$(git ls-files --cached --others --exclude-standard -- '*.rs' '*.ts' '*.tsx' '*.js' '*.mjs' |
  grep -vx 'core/src/mls.rs' | while IFS= read -r file; do
    grep -HniE 'openmls|vodozemac|libsignal|aes_gcm|chacha20|dalek|ml_kem|subtle\.(en|de)crypt' "$file" | grep -vE ':[0-9]+: *//' || true
  done)
if [ -n "$found" ]; then
  echo "Locking outside core/src/mls.rs:"
  echo "$found"
  exit 1
fi
echo "Only core/src/mls.rs touches the encryption library."
