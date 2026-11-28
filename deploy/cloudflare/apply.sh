#!/usr/bin/env bash
# Idempotently configure mandateofearth.com on Cloudflare. Dry run by default: prints every API call it would make.
#   CLOUDFLARE_API_TOKEN (Zone:DNS edit, Zone:Zone Settings edit, Zone:Firewall Services edit; held outside git)
#   MOE_ORIGIN_IPV4 / MOE_ORIGIN_IPV6   the Hetzner server addresses
#   apply.sh [--go]
# It only manages: apex and www A/AAAA records, zone security settings, and the rules named "moe-*".
# It never touches MX, TXT or Email Routing records, which belong to the email setup.
set -euo pipefail
zone_name="${MOE_ZONE:-mandateofearth.com}"; go=0; [ "${1:-}" = --go ] && go=1
api="https://api.cloudflare.com/client/v4"
call() { # method path [json]
  if [ $go = 1 ]; then curl -fsS -X "$1" "$api$2" -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" -H 'Content-Type: application/json' ${3:+--data "$3"}
  else echo "DRY $1 $2 ${3:-}" >&2; echo '{"result":[{"id":"DRYRUN"}],"success":true}'; fi; }
zone="$(call GET "/zones?name=$zone_name" | jq -r '.result[0].id')"
upsert_record() { # type name content
  id="$(call GET "/zones/$zone/dns_records?type=$1&name=$2" | jq -r '.result[0].id // empty')"
  body="$(jq -nc --arg t "$1" --arg n "$2" --arg c "$3" '{type:$t,name:$n,content:$c,proxied:true,ttl:1}')"
  if [ -n "$id" ] && [ "$id" != DRYRUN ]; then call PUT "/zones/$zone/dns_records/$id" "$body" >/dev/null; else call POST "/zones/$zone/dns_records" "$body" >/dev/null; fi; }
for n in "$zone_name" "www.$zone_name"; do
  [ -n "${MOE_ORIGIN_IPV4:-}" ] && upsert_record A "$n" "$MOE_ORIGIN_IPV4"
  [ -n "${MOE_ORIGIN_IPV6:-}" ] && upsert_record AAAA "$n" "$MOE_ORIGIN_IPV6"
done
setting() { call PATCH "/zones/$zone/settings/$1" "{\"value\":$2}" >/dev/null; }
setting ssl '"strict"'                  # full (strict): origin presents the Cloudflare origin certificate
setting min_tls_version '"1.2"'
setting tls_1_3 '"on"'
setting always_use_https '"on"'
setting automatic_https_rewrites '"on"'
setting security_level '"medium"'
setting browser_check '"on"'
call PATCH "/zones/$zone/origin_tls_client_auth/settings" '{"enabled":true}' >/dev/null   # authenticated origin pulls
# WAF custom rules: block obvious scanner paths, challenge bots hitting auth, and rate limit the API (one rule is free).
rules='{"rules":[
 {"description":"moe-block-scanners","action":"block","expression":"(http.request.uri.path contains \"/.env\") or (http.request.uri.path contains \"/.git\") or (http.request.uri.path contains \"wp-login\") or (http.request.uri.path contains \"phpmyadmin\")"},
 {"description":"moe-challenge-auth","action":"managed_challenge","expression":"(http.request.uri.path wildcard \"/auth/*\") and (cf.client.bot)"}]}'
call PUT "/zones/$zone/rulesets/phases/http_request_firewall_custom/entrypoint" "$(echo "$rules" | jq -c .)" >/dev/null
rl='{"rules":[{"description":"moe-ratelimit-api","action":"block","expression":"(http.request.uri.path wildcard \"/api/*\")","ratelimit":{"characteristics":["ip.src"],"period":10,"requests_per_period":50,"mitigation_timeout":10}}]}'
call PUT "/zones/$zone/rulesets/phases/http_ratelimit/entrypoint" "$(echo "$rl" | jq -c .)" >/dev/null
echo "$([ $go = 1 ] && echo applied || echo "dry run only; re-run with --go")"
