# OpenBao server config for the pii zone. Single node, integrated (raft) storage.
ui            = false
disable_mlock = false
api_addr      = "http://openbao:8200"
cluster_addr  = "http://openbao:8201"

storage "raft" {
  path    = "/openbao/data"
  node_id = "moe-openbao-1"
}

# Plain HTTP only on the internal moe-pii Docker network, which has no internet
# route and no published port. Moving to mTLS is tracked in issue #8.
listener "tcp" {
  address     = "0.0.0.0:8200"
  tls_disable = true
}

# Never log request or response bodies (they carry plaintext data keys).
log_level = "warn"
