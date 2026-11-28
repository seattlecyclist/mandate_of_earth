#!/usr/bin/env bash
# Additive nftables table `inet moe`: it only DROPS things that concern the game and never changes other rules.
#  - tcp 443 (and 80) accepted only from Cloudflare ranges
#  - game containers on moe-db may reach only Postgres 5432 on the host
#  - game egress containers cannot reach private ranges or the cloud metadata address (SSRF defence)
# Usage: firewall.sh apply [--quiet] | confirm | remove | print
# `apply` arms a 90 s auto-revert; run `firewall.sh confirm` once you still have your SSH session.
set -euo pipefail
here="$(cd "$(dirname "$0")/../caddy" && pwd)"
ports="${MOE_FW_PORTS:-80, 443}"
ssh_allow="${MOE_FW_SSH_ALLOW:-}"   # optional: space-separated admin IPs/CIDRs; empty leaves SSH untouched
set_of() { tr '\n' ',' < "$1" | sed 's/,$//; s/,/, /g'; }
render() {
  echo "table inet moe {"
  echo "  set cf4 { type ipv4_addr; flags interval; elements = { $(set_of "$here/cloudflare-ips-v4.txt") } }"
  echo "  set cf6 { type ipv6_addr; flags interval; elements = { $(set_of "$here/cloudflare-ips-v6.txt") } }"
  echo "  chain input {"
  echo "    type filter hook input priority -10; policy accept;"
  echo "    iifname \"moe-db\" tcp dport != 5432 ct state new drop"
  echo "    iifname \"moe-egress\" ct state new drop"
  echo "    tcp dport { $ports } ip saddr != @cf4 ip saddr != 127.0.0.0/8 drop"
  echo "    tcp dport { $ports } ip6 saddr != @cf6 ip6 saddr != ::1 meta nfproto ipv6 drop"
  [ -n "$ssh_allow" ] && echo "    tcp dport 22 ip saddr != { ${ssh_allow// /, } } drop"
  echo "  }"
  echo "  chain forward {"
  echo "    type filter hook forward priority -10; policy accept;"
  echo "    iifname \"moe-egress\" ip daddr { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 100.64.0.0/10 } drop"
  echo "  }"
  echo "}"
}
case "${1:-print}" in
  print) render ;;
  apply) nft delete table inet moe 2>/dev/null || true
    render | nft -f -
    if [ "${2:-}" != --quiet ] && command -v systemd-run >/dev/null; then
      systemd-run --quiet --unit=moe-fw-revert --on-active=90 nft delete table inet moe
      echo "applied; run 'firewall.sh confirm' within 90 s or it reverts"
    fi ;;
  confirm) systemctl stop moe-fw-revert.timer 2>/dev/null && echo "confirmed" ;;
  remove) nft delete table inet moe ;;
  *) sed -n '2,9p' "$0"; exit 2 ;;
esac
