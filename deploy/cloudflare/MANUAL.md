# Cloudflare without an API token

`apply.sh` does nothing a person cannot do in the dashboard. Zone: mandateofearth.com.

**DNS** (proxied, orange cloud, TTL auto): `A mandateofearth.com` and `A www` to the server IPv4; `AAAA` for both if the server has IPv6. Leave MX, TXT and Email Routing records alone.

**SSL/TLS > Overview**: mode **Full (strict)**.
**SSL/TLS > Edge Certificates**: Always Use HTTPS **on**, Minimum TLS **1.2**, TLS 1.3 **on**, Automatic HTTPS Rewrites **on**.
**SSL/TLS > Origin Server**: **Authenticated Origin Pulls** on. Create the origin certificate from a CSR made on the server: run `deploy/host/make-origin-csr.sh`, paste the printed CSR, hostnames `mandateofearth.com` and `*.mandateofearth.com`, then save the certificate text as `/etc/moe/tls/origin.pem`. The private key stays on the server.
**Security > Settings**: Security level **Medium**, Browser Integrity Check **on**.
**Security > WAF > Custom rules** (name, action, expression):
1. `moe-block-scanners`, Block: `(http.request.uri.path contains "/.env") or (http.request.uri.path contains "/.git") or (http.request.uri.path contains "wp-login") or (http.request.uri.path contains "phpmyadmin")`
2. `moe-challenge-auth`, Managed Challenge: `(http.request.uri.path wildcard "/auth/*") and (cf.client.bot)`
**Security > WAF > Rate limiting rules**: `moe-ratelimit-api`, Block, expression `(http.request.uri.path wildcard "/api/*")`, count by IP, 50 requests per 10 seconds, block for 10 seconds.
