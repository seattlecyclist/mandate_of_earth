# Policy for the pii-vault service token. It can create, unwrap and rewrap data
# keys and compute blind indexes. It cannot read, export, rotate or delete keys.
path "transit/datakey/plaintext/pii-kek" { capabilities = ["update"] }
path "transit/decrypt/pii-kek"           { capabilities = ["update"] }
path "transit/rewrap/pii-kek"            { capabilities = ["update"] }
path "transit/hmac/pii-blind-index/*"    { capabilities = ["update"] }
