# Security policy

Mandate of Earth is built on the assumption that it will be attacked. Thank you for helping keep players safe.

## Reporting a vulnerability

Please report privately through GitHub: **Security → Report a vulnerability** on this repository ([private advisory form](https://github.com/seattlecyclist/mandate_of_earth/security/advisories/new)). Do not open a public issue, pull request or discussion for a vulnerability.

Include what you found, how to reproduce it, and what an attacker could do with it. We aim to acknowledge reports within 2 business days and to agree a disclosure date with you once a fix is ready.

## Scope

In scope: this repository's code, the game servers at mandateofearth.com, and the Mandate of Earth MCP connector.

Out of scope: denial of service by volume, social engineering of the team, physical attacks, and findings in third-party services we use (report those to the vendor).

Please don't access other players' data, degrade the service for others, or use automated scanners at volume. Good-faith research that follows this policy will not be pursued legally.

## How we keep the code safe

The gates every pull request must pass are listed in [docs/threat-model.md](docs/threat-model.md).
