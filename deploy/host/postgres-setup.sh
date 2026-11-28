#!/usr/bin/env bash
# Create the two databases and least-privilege roles on the host's existing Postgres. Run as root; idempotent.
# Never touches other databases. Passwords come from the secret files made by `moe-secrets init`.
set -euo pipefail
dir="${MOE_SECRETS_DIR:-/etc/moe/secrets}"
psql_() { sudo -u postgres psql -v ON_ERROR_STOP=1 -X -q "$@"; }
for r in app pii; do
  db=moe; [ $r = pii ] && db=moe_pii
  pw="$(tr '+/' '-_' < "$dir/db_password_$r" | tr -d '\n')"
  psql_ -v pw="$pw" <<SQL
SELECT format('CREATE ROLE moe_$r LOGIN PASSWORD %L NOSUPERUSER NOCREATEDB NOCREATEROLE', :'pw')
  WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'moe_$r') \gexec
ALTER ROLE moe_$r PASSWORD :'pw';
SELECT 'CREATE DATABASE $db OWNER moe_$r' WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = '$db') \gexec
REVOKE ALL ON DATABASE $db FROM PUBLIC;
GRANT CONNECT ON DATABASE $db TO moe_$r;
SQL
done
cat <<'TXT'
Databases ready. One-time manual edits to the shared Postgres (review, then reload):
  postgresql.conf   listen_addresses = '<existing>,172.29.0.1'      (the moe-db bridge address only)
  pg_hba.conf       host moe     moe_app 172.29.0.0/24 scram-sha-256
                    host moe_pii moe_pii 172.29.0.0/24 scram-sha-256
Create the bridge first (`moe up`), or Postgres cannot bind 172.29.0.1.
TXT
