#!/usr/bin/env bash
# Generate the origin TLS private key ON THIS SERVER plus a certificate signing request. The key never leaves the box.
# Then in Cloudflare: SSL/TLS > Origin Server > Create Certificate > "Use my private key and CSR", paste the CSR,
# hostnames mandateofearth.com and *.mandateofearth.com, and save the returned certificate as /etc/moe/tls/origin.pem.
set -euo pipefail
d=/etc/moe/tls; umask 077; install -d -m 0750 -o root -g moe "$d" 2>/dev/null || install -d -m 0750 "$d"
[ -e "$d/origin.key" ] && { echo "$d/origin.key exists; refusing to overwrite" >&2; exit 1; }
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout "$d/origin.key" -out "$d/origin.csr" \
  -subj "/CN=mandateofearth.com" -addext "subjectAltName=DNS:mandateofearth.com,DNS:*.mandateofearth.com"
chgrp moe "$d/origin.key" 2>/dev/null || true; chmod 0640 "$d/origin.key"
echo "Paste this CSR into Cloudflare (it contains no secret):"; cat "$d/origin.csr"
