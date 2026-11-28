#!/usr/bin/env bash
# Monthly: prove the newest backup restores. Decrypts with the on-server restore-test key into a scratch DB, checks it, drops it.
set -euo pipefail
. /etc/moe/backup.env   # also MOE_AGE_IDENTITY=/etc/moe/restore-test.key
out="${MOE_BACKUP_DIR:-/var/backups/moe}"
for db in moe moe_pii; do
  f="$(ls -1t "$out"/daily/$db-*.dump.age | head -1)"; [ -n "$f" ] || { echo "no backup for $db" >&2; exit 1; }
  scratch="restore_test_$db"
  sudo -u postgres dropdb --if-exists "$scratch"; sudo -u postgres createdb "$scratch"
  age -d -i "$MOE_AGE_IDENTITY" "$f" | sudo -u postgres pg_restore --no-owner -d "$scratch" --exit-on-error
  n="$(sudo -u postgres psql -Atqd "$scratch" -c "select count(*) from information_schema.tables where table_schema='public'")"
  sudo -u postgres dropdb "$scratch"
  [ "$n" -gt 0 ] || { echo "$db restored but is empty (no tables)" >&2; exit 1; }
  echo "$db: $(basename "$f") restored, $n tables"
done
