.PHONY: run test lint specs syntax plan native auth-test auth-lint auth-keycloak

run:
	cargo run --locked --offline --bin demo

test:
	cargo test --locked --offline
	cargo build --locked --offline --bin demo
	python3 tests/http.py target/debug/demo

lint:
	cargo clippy --locked --offline --all-targets -- -D warnings
	rustfmt --edition 2024 --config skip_children=true --check compat/*.rs src/*.rt demo/src/main.rt

specs:
	python3 tools/check-specs.py

syntax:
	python3 tools/check-syntax.py

plan:
	bazel build --nobuild //policy:snake_policy //:rattlesnake //:suite //demo:demo

native:
	bazel build //policy:snake_policy //:rattlesnake //demo:demo
	bazel test //:suite
	python3 tests/http.py bazel-bin/demo/demo

auth-test:
	cargo test --locked --manifest-path auth/Cargo.toml
	cargo build --locked --manifest-path auth/Cargo.toml --example login
	python3 -B auth/tests/oidc.py auth/target/debug/examples/login

auth-lint:
	cargo fmt --manifest-path auth/Cargo.toml --check
	cargo clippy --manifest-path auth/Cargo.toml --locked --all-targets -- -D warnings

auth-keycloak:
	test -x "$(KEYCLOAK_HOME)/bin/kc.sh"
	cargo build --locked --manifest-path auth/Cargo.toml --example login
	python3 -B auth/tests/keycloak.py auth/target/debug/examples/login "$(KEYCLOAK_HOME)"
