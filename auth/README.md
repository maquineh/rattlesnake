# Rattlesnake Auth 0.3.0

**English** · [Português (Brasil)](README.pt-BR.md)

Optional Rust middleware for browser login with OpenID Connect and API authorization with JWTs. It uses the [Rattlesnake](../README.md) Cargo adapter. See the [complete login example](examples/login.rs).

## Protect routes

```rust
use rattlesnake::{App, middleware};
use rattlesnake_auth::{Auth, authorize, require_bearer, require_session};

let mut app = App::new();
app.use_middleware(middleware::security_headers);
app.use_layer(Auth::from_env()?);
app.before_on("/me", require_session);
app.before_on("/api/*path", require_bearer);
app.before_on("/api/admin", |req| {
    authorize(req, |p| p.has_scope("reports:read") && p.has_client_role("admin"))
});
```

**Routes are public until you attach a filter.** Register authorization filters before any rule that can short-circuit processing. `/api/*path` covers paths under `/api/`. Add a separate filter for `/api` itself. The router compares decoded segments. If you use `method_override`, register it before authentication.

| Example route | Behavior |
| --- | --- |
| `GET /auth/login` | Starts Authorization Code with PKCE S256, random state and nonce. Redirects to the provider. |
| `GET /auth/callback` | Checks browser binding and consumes the flow before exchanging the code. Validates the ID token, creates a new session ID and redirects to `/me`. |
| `GET /me` | Requires a session and returns `sub`. |
| `POST /auth/logout` | Requires the application’s `Origin` header. Invalidates the local session, expires the cookie and returns 204. |
| `GET /api/profile` | Requires a Bearer access token and returns `sub`. |
| `GET /api/admin` | Also requires the `reports:read` scope and the API client’s `admin` role. |

The middleware handles all three `/auth/` routes before routing. An invalid or duplicate `Authorization` header on application routes returns 401 even with a valid session. The `authorize` filter independently requires a Bearer token. It returns 401 for missing authentication and 403 for a failed policy. Browser sessions carry no API permissions.

Use `rattlesnake_auth::principal(req)` to inspect `subject`, `source` and verified permissions. Subjects are scoped to the configured issuer. Permission names require exact, case-sensitive matches.

| Predicate | Access token claim |
| --- | --- |
| `has_scope("reports:read")` | One space-delimited entry in `scope`. |
| `has_client_role("admin")` | `resource_access[OIDC_API_AUDIENCE].roles` |
| `has_realm_role("member")` | `realm_access.roles` |

The module reserves the request-local key `rattlesnake.auth.principal`. Use trusted middleware and keep client headers separate from internal request data.

## Keycloak setup

Run commands from the repository root. In a local `lab` realm, register the `web` OIDC client with standard flow, PKCE S256 and the exact redirect URI `http://127.0.0.1:4567/auth/callback`. This example uses a public client. For a confidential client, inject `OIDC_CLIENT_SECRET` through your secret manager. The client uses `client_secret_basic`.

```sh
export OIDC_ISSUER=http://127.0.0.1:8080/realms/lab
export OIDC_CLIENT_ID=web
export OIDC_API_AUDIENCE=api
export OIDC_REDIRECT_URI=http://127.0.0.1:4567/auth/callback
export OIDC_ALLOW_HTTP_LOOPBACK=1
export OIDC_SESSION_TTL=900
cargo run --locked --manifest-path auth/Cargo.toml --example login -- 4567
```

1. Open [local login](http://127.0.0.1:4567/auth/login) with a test account. The browser should land on `/me`.
2. Create the `api` client and its `admin` role. Configure the requesting client to include `api` in the audience, the assigned role in `resource_access.api.roles` and the `reports:read` scope. See [keycloak.py](tests/keycloak.py) for the service account mapping.
3. Send that account’s access token as a Bearer token. The demo never exposes session tokens. For automated setup, use `auth-keycloak` below.

```sh
curl -i http://127.0.0.1:4567/api/admin
curl -i -H "Authorization: Bearer $ACCESS_TOKEN" http://127.0.0.1:4567/api/admin
```

The first request returns 401. The second uses your local `ACCESS_TOKEN` variable. A valid token with both permissions returns 200. Either missing permission yields 403.

## Tests

Use Rust 1.88+. Cargo downloads the dependencies pinned in [Cargo.lock](Cargo.lock) on first build. The mock provider suite needs POSIX, Python 3 and `cryptography`. It generates keys in memory and exercises the HTTP flow, including duplicate parameters, tampered signatures, wrong audiences, callback replay, expired sessions and insufficient permissions.

```sh
python3 -m venv .venv
. .venv/bin/activate
python3 -m pip install cryptography==50.0.0
make auth-test auth-lint
```

For a real server, use Java 21 and a clean, unpacked [Keycloak distribution](https://www.keycloak.org/downloads) without external database settings or custom providers. The test copies it to a temporary directory, starts Keycloak on loopback, imports a disposable realm, generates random credentials and stops both processes afterward.

```sh
make auth-keycloak KEYCLOAK_HOME=/path/to/keycloak-26.8.3
```

## Limits and behavior

- **Provider.** Issuer, API audience and redirect URI are fixed. The web client and API audience must differ. Discovery, authorization, JWKS and code exchange share the issuer’s origin. Server requests have a five-second timeout, a 1 MiB response cap and redirects disabled.
- **Transport.** HTTPS is the default. `OIDC_ALLOW_HTTP_LOOPBACK=1` permits HTTP only for literal loopback IPs. The demo listens on `127.0.0.1` without TLS. For HTTPS callbacks, use a local TLS proxy and register the exact public URI. Keep callback queries, cookies and tokens out of logs.
- **ID tokens.** `openidconnect` checks RS256 signatures, issuer, client, expiry, nonce, issue time and, when present, `azp` and `at_hash`. Tokens from the code exchange are discarded after validation.
- **API tokens.** `jsonwebtoken` uses RS256 with RSA keys of at least 2048 bits. It requires `kid`, `iss`, `aud`, `sub` and `exp`, checks optional `nbf` and `iat`, and accepts an `at+jwt` header type or the Keycloak payload marker `typ: Bearer`. The API rejects conflicting markers, `cnf`-bound tokens, ID tokens, refresh tokens and opaque tokens.
- **Key rotation.** Metadata and keys refresh on demand after five minutes. A new key may fail until refresh. Operations that depend on a failed refresh return 503.
- **Cookies.** Opaque cookies use `HttpOnly`, `SameSite=Lax` and `Path=/`. HTTPS adds `Secure` and the `__Host-` prefix. Session writes require an `Origin` matching the callback origin. Login and authenticated responses use `no-store`.
- **Lifetime.** Each process holds up to 2,048 flows and 2,048 sessions in memory. Flows last five minutes. Sessions expire at the earlier of ID token expiry and `OIDC_SESSION_TTL` (default 900 seconds, range 1–86400). Restarting clears sessions.
- **Logout.** Logout is local. There is no token refresh, remote revocation, global logout, introspection or shared storage. Server and provider calls are synchronous. This module is experimental.

## References

[OpenID Connect Core](https://openid.net/specs/openid-connect-core-1_0.html) · [RFC 9700](https://www.rfc-editor.org/rfc/rfc9700) · [RFC 8725](https://www.rfc-editor.org/rfc/rfc8725) · [openidconnect](https://docs.rs/openidconnect/) · [jsonwebtoken](https://docs.rs/jsonwebtoken/)
