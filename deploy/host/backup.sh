#!/usr/bin/env bash
# Nightly: dump both databases, encrypt with age (to the offline key AND the on-server restore-test key),
# keep 14 dailies + 12 monthlies, mirror to the Hetzner Storage Box. Config in /etc/moe/backup.env (no secrets in git).
set -euo pipefail
. /etc/moe/backup.env   # MOE_AGE_RECIPIENTS=/etc/moe/backup-recipients.txt  MOE_STORAGEBOX=uNNN@uNNN.your-storagebox.de  MOE_STORAGEBOX_KEY=/etc/moe/storagebox_key
out="${MOE_BACKUP_DIR:-/var/backups/moe}"; stamp="$(date -u +%Y%m%dT%H%M%SZ)"
install -d -m 0700 "$out/daily" "$out/monthly"
for db in moe moe_pii; do
  sudo -u postgres pg_dump -Fc "$db" | age -R "$MOE_AGE_RECIPIENTS" > "$out/daily/$db-$stamp.dump.age"
  [ "$(date -u +%d)" = 01 ] && cp "$out/daily/$db-$stamp.dump.age" "$out/monthly/"
done
for f in /etc/moe/backup.d/*.sh; do [ -x "$f" ] && "$f" "$out/daily" "$stamp"; done   # e.g. OpenBao snapshot, written encrypted
find "$out/daily" -type f -mtime +14 -delete; find "$out/monthly" -type f -mtime +366 -delete
# sanity: every dump is non-trivial
for f in "$out"/daily/*-"$stamp".*; do [ "$(stat -c %s "$f")" -gt 200 ] || { echo "suspiciously small backup $f" >&2; exit 1; }; done
rsync -a --delete -e "ssh -p 23 -i $MOE_STORAGEBOX_KEY -o StrictHostKeyChecking=yes" "$out/" "$MOE_STORAGEBOX:moe-backups/"
echo "backup $stamp ok"
