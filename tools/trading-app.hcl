# Policy of the client token of the trading platform (Rust and Quarkus): read only.
# KV v2 engine mounted at "secret": values are read from secret/data/<path>.
path "secret/data/trading/*" {
  capabilities = ["read"]
}
