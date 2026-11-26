# Makefile for configbridge (Windows 11 with Git Bash + coreutils, and Linux). Lives in the crate root.
# Every target runs with bash (see env.windows.mk / env.linux.mk).
# Variables: on the command line (`make encrypt TEXT=1234 KEY=...`), from the environment or config.mk.
# Targets with `## text` are listed by `make help`.

include config.mk

# Operating system specific variables (SHELL, PY, SEP...)
ifeq ($(OS),Windows_NT)
  include env.windows.mk
else
  include env.linux.mk
endif

.ONESHELL:
.SHELLFLAGS := -eu -o pipefail -c
.DEFAULT_GOAL := help

CRATE    := $(CURDIR)
ORACLE  ?= ./java-oracle
QUARKUS  ?= ./quarkus-secrets
RES      ?= $(QUARKUS)/src/main/resources
BAO_ADDR ?= http://127.0.0.1:8200
BAO_URL  ?= $(BAO_ADDR)
ROOT_TOKEN ?=
BAO_POLICY ?= trading-app
BAO_TOKEN_PERIOD ?= 720h
TOKEN_FILE ?= .bao-token
# Client token (used by Rust and Quarkus): from VAULT_TOKEN or, if unset, from $(TOKEN_FILE).
ifeq ($(strip $(VAULT_TOKEN)),)
  VAULT_TOKEN := $(shell cat "$(TOKEN_FILE)" 2>/dev/null)
endif
BAO_TOKEN = $(VAULT_TOKEN)
NAME   ?= my.secret
export BAO_ADDR BAO_URL VAULT_TOKEN BAO_TOKEN

# Required variable check: $(call require,VARIABLE)
require = $(if $($(1)),,$(error Missing variable $(1). Example: make $@ $(1)=value))

.PHONY: help doctor which-shell build test test-vault-mock test-vault-openbao test-all fmt clippy \
		derive-build derive-test derive-clippy derive-fmt  \
		cases oracle conformance-rust conformance report \
        read-secret read-vault encrypt cli-encrypt \
        bao-dev bao-seed bao-policy bao-client-token bao-token-check bao-get \
        quarkus-dev quarkus-dev-boa quarkus-build quarkus-run quarkus-curl \
		clean derive-clean oracle-clean quarkus-clean clean-all

##@ General
help: ## This help
	@awk 'BEGIN{FS=":.*## "} /^##@/{print "\n" substr($$0,5)} /^[a-zA-Z0-9_-]+:.*## /{printf "  %-16s %s\n",$$1,$$2}' Makefile

doctor: ## Checks that the tools are installed
	@echo "bash $$BASH_VERSION en $$(uname -s)"
	for t in cargo rustc java mvn $(PY) curl git bao quarkus flatc; do
	  if p=$$(command -v $$t); then echo "  ok     $$t  ($$p)"; else echo "  MISSING  $$t"; fi
	done

which-shell: ## Shows the shell and the tools found
	@echo "$$BASH_VERSION"; uname -s; command -v java cargo mvn $(PY)

##@ Rust
build: ## cargo build
	cargo build

test: ## cargo test (default features)
	cargo test

test-vault-mock: ## cargo test with the OpenBao source (vault feature, against the mock)
	cargo test --features vault

test-vault-openbao: ## cargo test against a real OpenBao (VAULT_TOKEN=<root>)
	$(call require,VAULT_TOKEN)
	cargo test --features vault against_real_openbao -- --ignored --nocapture

test-all: test test-vault-mock ## Both previous runs

fmt: ## cargo fmt
	cargo fmt

clippy: ## cargo clippy with all features
	cargo clippy --all-targets --features vault

##@ Derive (derive/, crate configbridge-derive)
derive-build: ## cargo build of the derive crate only
	cargo build -p configbridge-derive

derive-test: ## cargo test of the derive crate only
	cargo test -p configbridge-derive

derive-clippy: ## cargo clippy of the derive crate only
	cargo clippy -p configbridge-derive --all-targets

derive-fmt: ## cargo fmt of the derive crate only
	cargo fmt --manifest-path derive/Cargo.toml

##@ Conformance of Rust against a real SmallRye (Java)
cases: ## Regenerates conformance/cases with tools/gen_cases.py
	$(PY) tools/gen_cases.py conformance

oracle: cases ## Runs the Java oracle (mvn compile + one JVM per case) -> conformance/java.tsv
	mvn -q -f "$(ORACLE)/pom.xml" compile
	java -cp "$(ORACLE)/target/classes$(SEP)$(ORACLE)/target/lib/*" es.trading.oracle.Oracle "$(CRATE)/conformance/cases" "$(CRATE)/conformance/java.tsv"

conformance-rust: ## Runs the Rust side and compares with java.tsv -> conformance/report.txt
	cargo test --test conformance -- --nocapture

report: ## Shows conformance/report.txt
	cat conformance/report.txt

conformance: oracle conformance-rust report ## The whole conformance run: cases, Java, Rust and report

##@ Encrypted secrets (aes-gcm-nopadding)
read-secret: ## Reads and decrypts NAME (default my.secret) from the application.properties in RES (no OpenBao)
	cargo run -q --example read_secret -- --res "$(RES)" $(NAME)

read-vault: ## Same, enabling OpenBao if RES defines quarkus.vault.url: make read-vault NAME="my.secret apikey password"
	$(call require,VAULT_TOKEN)
	cargo run -q --features vault --example read_secret -- --res "$(RES)" $(NAME)

encrypt: ## Encrypts with Rust: make encrypt NAME=rust.secret TEXT=hello [KEY=x]; without KEY the one in RES is used
	$(call require,TEXT)
	cargo run -q --example encrypt_secret -- "$(NAME)" "$(TEXT)" $(if $(KEY),"$(KEY)",--res "$(RES)")

cli-encrypt: ## Encrypts with the Quarkus CLI: make cli-encrypt NAME=my.secret VALUE=1234
	$(call require,VALUE)
	cd "$(QUARKUS)"
	quarkus config set --encrypt "$(NAME)" "$(VALUE)"

##@ OpenBao
bao-dev: ## Starts OpenBao in dev mode (foreground: use another terminal); note the Root Token
	bao server -dev

bao-seed: ## Creates secret/trading/broker (admin): make bao-seed ROOT_TOKEN=<root> APIKEY=x PASSWORD=y
	$(call require,ROOT_TOKEN)
	$(call require,APIKEY)
	$(call require,PASSWORD)
	BAO_TOKEN="$(ROOT_TOKEN)" bao kv put -mount=secret trading/broker apikey="$(APIKEY)" password="$(PASSWORD)"

bao-policy: ## Creates/updates the client token policy (read only on secret/trading/*): ROOT_TOKEN=<root>
	$(call require,ROOT_TOKEN)
	BAO_TOKEN="$(ROOT_TOKEN)" bao policy write "$(BAO_POLICY)" tools/trading-app.hcl

bao-client-token: bao-policy ## Creates the client token with that policy and stores it in .bao-token: ROOT_TOKEN=<root>
	BAO_TOKEN="$(ROOT_TOKEN)" bao token create -policy="$(BAO_POLICY)" -period="$(BAO_TOKEN_PERIOD)" -display-name=trading-app -field=token > "$(TOKEN_FILE).tmp"
	mv -f "$(TOKEN_FILE).tmp" "$(TOKEN_FILE)"
	echo "Client token stored in $(TOKEN_FILE) (the other targets use it as VAULT_TOKEN)"

bao-token-check: ## Checks that the client token can read secret/trading/broker and CANNOT write
	$(call require,VAULT_TOKEN)
	bao kv get -mount=secret trading/broker
	if bao kv put -mount=secret trading/broker probe=write > /dev/null 2>&1; then
	  echo "ERROR: the client token can write"; exit 1
	else
	  echo "ok: the client token cannot write"
	fi

bao-get: ## Reads secret/trading/broker with the CLI (VAULT_TOKEN=<root>)
	$(call require,VAULT_TOKEN)
	bao kv get -mount=secret trading/broker

##@ Quarkus project (QUARKUS=./quarkus-secrets)

quarkus-dev: ## mvn quarkus:dev
	mvn -f "$(QUARKUS)/pom.xml" quarkus:dev

quarkus-dev-boa: ## mvn quarkus:dev (VAULT_TOKEN=<root>)
	$(call require,VAULT_TOKEN)
	mvn -f "$(QUARKUS)/pom.xml" quarkus:dev

quarkus-build: ## mvn package
	mvn -f "$(QUARKUS)/pom.xml" -DskipTests package

quarkus-run: quarkus-build ## Packages and runs the jar (VAULT_TOKEN=<root>)
	$(call require,VAULT_TOKEN)
	java -jar "$(QUARKUS)/target/quarkus-app/quarkus-run.jar"

quarkus-curl: ## GET http://localhost:8080/secrets
	curl -s http://localhost:8080/secrets

##@ Cleanup
derive-clean: ## Removes the derive build output
	cargo clean -p configbridge-derive
	rm -rf derive/target

clean: ## Removes the Rust target and the generated conformance files
	cargo clean
	rm -f conformance/rust.tsv conformance/java.tsv conformance/report.txt

oracle-clean: ## Removes the Java oracle classes (java-oracle/target)
	mvn -f "$(ORACLE)/pom.xml" clean

quarkus-clean: ## Removes the Quarkus project classes (quarkus-secrets/target)
	mvn -f "$(QUARKUS)/pom.xml" clean

clean-all: derive-clean clean oracle-clean quarkus-clean ## clean of derive, Rust, oracle and Quarkus
