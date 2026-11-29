#!/bin/sh
# Runs once, when the moe-game-postgres volume is empty. One role per database;
# passwords come from the accessory's secret env, never from this file.
set -eu
psql -v ON_ERROR_STOP=1 -U postgres \
  -v app_pw="$MOE_APP_DB_PASSWORD" -v pii_pw="$MOE_PII_DB_PASSWORD" <<'SQL'
CREATE ROLE moe_app LOGIN PASSWORD :'app_pw' CONNECTION LIMIT 10;
CREATE ROLE moe_pii LOGIN PASSWORD :'pii_pw' CONNECTION LIMIT 4;
CREATE DATABASE moe OWNER moe_app;
CREATE DATABASE moe_pii OWNER moe_pii;
REVOKE ALL ON DATABASE moe FROM PUBLIC;
REVOKE ALL ON DATABASE moe_pii FROM PUBLIC;
SQL
