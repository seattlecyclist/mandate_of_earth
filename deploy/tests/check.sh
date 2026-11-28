#!/usr/bin/env bash
# Fast offline policy checks for deploy/ (no docker daemon, no network). Run: deploy/tests/check.sh
set -euo pipefail
cd "$(dirname "$0")/.."
fail=0; bad() { echo "FAIL: $*" >&2; fail=1; }

for f in scripts/* host/*.sh cloudflare/*.sh tests/*.sh caddy/*.sh; do [ -f "$f" ] && { bash -n "$f" || bad "syntax $f"; }; done

# Compose policy: hardened services, one public port, secrets only from files.
python3 - <<'PY' || fail=1
import sys, yaml
c = yaml.safe_load(open("compose.yml"))
bad = []
for name, s in c["services"].items():
    for p in s.get("ports", []):
        if name != "caddy": bad.append(f"{name} publishes a port: {p}")
    if name == "caddy": continue
    if s.get("user") != "10001:10001": bad.append(f"{name}: must run as 10001")
    if not s.get("read_only"): bad.append(f"{name}: read_only")
    if s.get("cap_drop") != ["ALL"]: bad.append(f"{name}: cap_drop ALL")
    if "no-new-privileges:true" not in s.get("security_opt", []): bad.append(f"{name}: no-new-privileges")
    if "privileged" in s or s.get("network_mode") == "host": bad.append(f"{name}: privileged/host network")
    for k, v in s.get("environment", {}).items():
        if any(w in k for w in ("KEY", "TOKEN", "PASSWORD", "SECRET", "URL")) and not k.endswith("_FILE") and k not in ("PII_VAULT_URL", "OPENBAO_ADDR"):
            bad.append(f"{name}: {k} must be a *_FILE reference")
nets = c["networks"]
for n in ("app", "pii"):
    if not nets[n].get("internal"): bad.append(f"network {n} must be internal")
pii = [n for n, s in c["services"].items() if "pii" in s.get("networks", [])]
if sorted(pii) != ["api-gateway", "pii-vault", "social-gateway"]: bad.append(f"pii network members: {pii}")
holders = [n for n, s in c["services"].items() if "anthropic_api_key" in s.get("secrets", [])]
if holders != ["house-proxy"]: bad.append(f"model key holders must be only house-proxy: {holders}")
print("\n".join("FAIL: " + b for b in bad)); sys.exit(1 if bad else 0)
PY

# Firewall ruleset must parse (when nft is usable here), Cloudflare script must dry-run cleanly.
if nft -c -f - <<<'table inet t {}' 2>/dev/null; then host/firewall.sh print | nft -c -f - || bad "nftables ruleset"; fi
CLOUDFLARE_API_TOKEN=x MOE_ORIGIN_IPV4=203.0.113.9 cloudflare/apply.sh >/dev/null 2>&1 || bad "cloudflare dry run"
for f in host/systemd/*.service; do grep -q '^ExecStart=' "$f" || bad "$f has no ExecStart"; done

# Kamal: no server address or secret value in git, every role memory-capped, config renders when kamal is installed.
if grep -EIn '([0-9]{1,3}\.){3}[0-9]{1,3}|[0-9a-f]{4}:[0-9a-f]{1,4}:[0-9a-f]{1,4}:' kamal/deploy.yml; then bad "literal address in kamal/deploy.yml"; fi
grep -vE '^\s*(#|$)' kamal/secrets | grep -vqE '^[A-Z0-9_]+=\$\(.*\)$' && bad "kamal/secrets must hold commands only"
[ "$(grep -c 'memory:' kamal/deploy.yml)" -ge "$(grep -cE '^  [a-z_-]+:$' <(sed -n '/^servers:/,/^[a-z]/p' kamal/deploy.yml))" ] || bad "every kamal role needs options.memory"
if command -v kamal >/dev/null; then
  (cd .. && MOE_HOST=192.0.2.1 MOE_DEPLOY_ENV=/dev/null deploy/scripts/moe-kamal config >/dev/null 2>&1) || bad "kamal config does not render"
fi
for c in setup remove "proxy reboot" "proxy remove"; do MOE_DEPLOY_ENV=/dev/null scripts/moe-kamal $c >/dev/null 2>&1 && bad "moe-kamal allowed: $c"; done

# Nothing secret-shaped committed under deploy/.
if grep -rEIl --exclude-dir=target --exclude=check.sh -e '-----BEGIN [A-Z ]*PRIVATE KEY' -e 'sk-ant-[A-Za-z0-9]' -e 'hvs\.[A-Za-z0-9]{20}' . ; then bad "secret-looking value"; fi

[ $fail = 0 ] && echo "deploy checks passed"; exit $fail
