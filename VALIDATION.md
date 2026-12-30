# Validate Rattlesnake

**English** · [Português (Brasil)](VALIDACAO.md)

[Back to Rattlesnake](README.md) · [Language guide](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/GUIDE.md) · [Build instructions](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/README.md)

## Recorded results for 0.3.0

The following results were recorded on Linux x86-64 during release preparation against [Rattle 3237c14](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle).

| Target | Result |
| --- | --- |
| `make test` with Rust 1.100.1 and Python 3 | 36 unit tests and 37 loopback HTTP requests passed through the Cargo adapter. |
| `make lint` | Clippy reported no warnings. Shared source formatting passed. |
| `make auth-test` | 10 unit tests and the HTTP suite with a mock OIDC issuer and temporary keys passed. |
| `make auth-lint` | Formatting and Clippy passed for the optional module and login example. |
| `make auth-keycloak` | Login, PKCE, sessions, local logout and service account authorization passed with Keycloak 26.8.3 and Java 21. |
| `make specs` | AnTT accepted all 5 definitions and 10 lemmas without holes. |
| `make syntax` | The reference grammar accepted 11 files and 127 function bodies. Five controls covered acceptance and rejection. |
| `make plan` with Bazel 9.3.1 | Bazel resolved four targets and their dependencies with `--nobuild`. |
| `make native` | Passed on revision `b765010` under Ubuntu WSL x86-64 with Bazel 9.3.1. Bootstrap stages 4 and 5 matched. All 41 native tests and 121 HTTP connections passed. |

Optimized builds of the core and basic demo were also tested. HTTP coverage includes ETags, path filters, method overrides, headers, fragmented requests, accented names, a 1 MiB echo, duplicate lengths, incomplete bodies, header limits, method errors and bodyless HEAD responses. Run `python3 tests/http.py PATH_TO_BINARY` to check a specific binary.

## Login and authorization

Follow the [authentication tests](auth/README.md#tests) to install dependencies and reproduce the integration. The mock issuer exercises signature, expiry, nonce, issuer, audience and duplicate parameter errors. The loopback Keycloak test uses a disposable realm, a confidential client for browser login and a service account for JWTs. With the `admin` client role, `/api/admin` returned 403 without `reports:read` and 200 with it.

These Rust adapter tests use an HTTP test client. Coverage excludes proxy TLS, cross-application SSO, multiple replicas and production deployments. The `auth/` module has its own Cargo.lock and sits outside native targets and AnTT checks.

## AnTT specifications and syntax

Keep `rattle` and `rattlesnake` in sibling directories. If you need a checkout, start at the Rattlesnake root.

```sh
git clone https://github.com/anthropics/rattle.git ../rattle
git -C ../rattle checkout --detach 3237c1496bb7566637d2bacf51c67d8c984d4e56
(cd ../rattle/antt && cargo build --release --locked -p antt)
make specs
```

The syntax target uses Pygments to extract function bodies before invoking Rattle’s `Grammar.file` and `Grammar.body`. The extractor assumes each `ensures` clause fits on one line.

```sh
python3 -m venv .venv
. .venv/bin/activate
python3 -m pip install Pygments==2.21.0
make syntax
```

[Lib.antt](policy/specs/Lib.antt) models status ranges, allowed header value bytes, body suppression, 304 decisions and bounded decimal accumulation. [lib.rt](policy/src/lib.rt) connects those decisions to executable code through contracts. The checks above examine mathematics and syntax separately. The native build checks contracts, types, borrows and macro expansion. The syntax check on `b765010` covered 11 files and 138 function bodies.

## Rattle compiler and Bazel

[Upstream](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/README.md#building-from-source) lists Linux x86-64 with AVX2, rustup, GCC, Bash, GNU utilities, network access and Bazelisk installed as `bazel`. Bootstrap is estimated at four to six hours on 12 cores with 32 GiB RAM. The original test environment had about 10 GiB.

```sh
make plan
(cd ../rattle/antt && rustup target add x86_64-unknown-linux-musl)
(cd ../rattle/rattle && ./bootstrap.sh)
make native
bazel run //demo:demo -- 4567
```

Skip bootstrap if `../rattle/rattle/build/rattle` already exists. To check the policy core first, run `bazel build //policy:snake_policy`. Native builds keep proofs enabled. Unresolved obligations fail the build and identify where work remains.
