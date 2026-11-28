Second pass, security only. Assume an attacker controls every request, header, file and message the code
reads, and that the repository is public. Look for: authentication or authorization gaps, session fixation,
missing rate limits on credential paths, SSRF, injection, path traversal, timing leaks, secrets or PII in logs
or errors, keys derived or stored unsafely, missing encryption of personal data at rest, unchecked integer
overflow reaching allocation or indexing, and denial of service from unbounded input. Same output format and
same bar as the main review: a concrete failing scenario or nothing.
