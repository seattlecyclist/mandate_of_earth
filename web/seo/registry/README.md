# MCP Registry listing

`server.json` is the listing for the official MCP Registry (https://modelcontextprotocol.io/registry/remote-servers). Mike approved the name `com.mandateofearth/connector` (2026-11-29), which proves control of mandateofearth.com.

Publish once `https://mandateofearth.com/mcp` answers (the registry does not check the URL, but a listed dead endpoint hurts):
1. `mcp-publisher login dns --domain mandateofearth.com --private-key <hex>`, after adding the TXT record the CLI prints in Cloudflare. Keep the private key out of git (OpenBao or Mike's password manager). HTTP auth (`/.well-known/mcp-registry-auth`) is the alternative.
2. `mcp-publisher publish` from this folder.
3. Bump `version` for every later change.
