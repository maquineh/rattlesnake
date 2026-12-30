# Rattlesnake

**English** · [Português (Brasil)](README.pt-BR.md)

A Sinatra-inspired HTTP microframework for [Rattle](https://github.com/anthropics/rattle). Map a method and a path to a function, then run a local server using only the standard library. Add middleware, route filters or optional OpenID Connect and JWT support as your app grows.

**0.3.0 · Experimental · [MIT](LICENSE)**

[Quickstart](#quickstart) · [Routing](#routing) · [Middleware](#middleware) · [Authentication](auth/README.md) · [Build and validation](VALIDATION.md)

```rust
#![dialect(Rust)]

use rattlesnake::{App, text};

fn main() {
    let mut app = App::new();
    app.get("/ola/:nome", |req| {
        let nome = req.param("nome").unwrap_or("mundo");
        text(format!("Olá, {}!", nome))
    });
    app.run(4567).expect("Failed to start server");
}
```

## Quickstart

The fastest way to try the demo is with Rust 1.85+ and Cargo. The core and demo have no external dependencies. Authentication has a separate manifest.

```sh
git clone https://github.com/maquineh/rattlesnake.git
cd rattlesnake
cargo run --locked --offline
```

In another terminal, try the routes below. The demo uses Portuguese names. The first request returns `Olá, Raphael!`.

```sh
curl -i http://127.0.0.1:4567/ola/Raphael
curl -i 'http://127.0.0.1:4567/busca?q=Rattle+HTTP'
curl -i --data-binary 'Test message' http://127.0.0.1:4567/echo
curl -i -X OPTIONS http://127.0.0.1:4567/health
```

Use `cargo run -- 8080` to change the port or pass `0` for a free port. The first line shows the listening address. Press Ctrl+C to stop the server.

Edit [demo/src/main.rt](demo/src/main.rt) and restart to try your own routes. The [Cargo adapter](compat/build.rs) copies the sources to the build directory and strips Rattle annotations. It runs the same function bodies with Rust’s standard library. Contract verification requires the [native toolchain](VALIDATION.md).

## Routing

```rust
app.get("/orders/:id", |req| {
    let id = req.param("id").unwrap_or("");
    let mode = req.query("mode").unwrap_or("summary");
    text(format!("Order {} in {} mode", id, mode))
});
```

| Feature | Behavior |
| --- | --- |
| Registration | Use `get`, `post`, `put`, `patch`, `delete`, `head`, `options` or `route` for other methods. Handlers can be functions or noncapturing closures. |
| Precedence | First match wins. Register `/users/me` before `/users/:id` to give it priority. Trailing slashes matter. |
| Patterns | `:id` captures one nonempty segment. `*rest` captures the remaining path, including slashes. Registration rejects empty or repeated names and nonterminal wildcards. |
| Parameters | `req.param("id")` and `req.query("id")` are independent. The first query value wins. Values are decoded once. Only queries translate `+` to a space. |
| Request | Use `method()`, `path()`, `header("X-Id")`, `bytes()` and `body()`. The path retains its encoding and excludes the query. Invalid UTF-8 yields `None` for the text body. |
| Response | `text`, `html` and `json` take strings. Change status with `.with_status(201)`. Pass serialized JSON to `json` or quote and escape a string with `json_string`. `html` does no escaping. |
| HTTP | `HEAD` falls back to `GET`. Automatic `OPTIONS` returns 204 with `Allow`. Missing paths return 404. Unsupported methods on existing paths return 405 with `Allow`. |
| In-process tests | `app.handle("GET", "/ola/Ana")` skips the socket. For bodies, use `Request::new(...)`, `with_body(...)` and `app.dispatch(req)`. The transport suppresses `HEAD` bodies. |

Filters receive resolved parameters. A `before` filter can return `Some(response)` to stop processing. After filters run in registration order, including on early returns, 404s and 405s. Read and parsing failures that prevent request creation occur before filters.

```rust
app.before(|req| {
    if req.path() == "/maintenance" {
        return Some(text("Under maintenance").with_status(503));
    }
    None
});
app.after(|_, res| {
    res.set_header("X-Framework", "Rattlesnake");
});
app.not_found(|_| text("Route not found"));
```

## Middleware

The first middleware registered sees the request first and the response last. All four built-in layers are optional.

```rust
use rattlesnake::{App, middleware, text};

let mut app = App::new();
app.use_middleware(middleware::logger);
app.use_middleware(middleware::runtime);
app.use_middleware(middleware::security_headers);
app.use_middleware(middleware::method_override);
app.before_on("/itens/:id", |req| {
    if req.param("id") == Some("0") {
        return Some(text("Invalid ID").with_status(422));
    }
    None
});
app.after_on("/itens/:id", |_, res| {
    res.set_header("X-Item-Filter", "yes");
});
```

| Layer | Behavior |
| --- | --- |
| `logger` | Writes the effective method, route pattern (or `-`), status and elapsed time to stderr. Omits URL values, bodies and headers. |
| `runtime` | Sets `X-Runtime` in seconds with six decimal places unless already set. |
| `security_headers` | Supplies missing `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY` and `Referrer-Policy: no-referrer` headers. |
| `method_override` | Accepts one POST override via `X-HTTP-Method-Override` or a URL-encoded `_method` field. Allows PUT, PATCH and DELETE. Duplicate, conflicting or invalid selectors return 400. Query strings and JSON cannot override the method. |

Path filters use route syntax. A local capture shadows a route parameter of the same name only during that filter. Check `req.method()` after `method_override` for method-based authorization. Use `req.original_method()` for the incoming method.

Custom layers can store request data, call `next.run(req)` once and modify the response. An early response passes back through outer layers already entered. Router filters run only if the chain reaches the router.

```rust
app.use_middleware(|req, next| {
    req.set_local("source", "web");
    let mut res = next.run(req);
    res.set_header("X-Source", req.local("source").unwrap_or("unknown"));
    res
});
```

### Try conditional requests and forms

```sh
curl -i -H 'If-None-Match: "sobre-v1"' http://127.0.0.1:4567/sobre
curl -i -d '_method=DELETE' http://127.0.0.1:4567/itens/42
curl -i http://127.0.0.1:4567/itens/0
```

Expect a bodyless 304, then `DELETE 42` without deleting data, then a 422 with the outgoing filter header.

Use `html(content).cache_control("public, max-age=60").etag(req, "sobre-v1")` with an application-defined tag. Change it whenever the representation changes. The helper checks `If-None-Match` only for GET and HEAD responses with status 200 and can turn them into 304 responses. It provides neither storage nor write preconditions.

## OpenID Connect and JWT authorization

Version 0.3.0 adds `app.use_layer` for stateful middleware. The optional [rattlesnake-auth](auth/README.md) module uses Rust, the Cargo adapter, `openidconnect` and `jsonwebtoken`. The core stays in Rattle.

```rust
use rattlesnake_auth::{Auth, authorize, require_bearer, require_session};

app.use_layer(Auth::from_env()?);
app.before_on("/me", require_session);
app.before_on("/api/*path", require_bearer);
app.before_on("/api/admin", |req| {
    authorize(req, |user| {
        user.has_scope("reports:read") && user.has_client_role("admin")
    })
});
```

In the [login example](auth/examples/login.rs), open `/auth/login` to start Authorization Code with PKCE. Access `/me` with the resulting session. For `/api/admin`, send a Bearer access token with the API audience, `reports:read` scope and `admin` client role. A missing or invalid token returns 401. Missing permissions return 403.

See the [Keycloak guide](auth/README.md) for setup, role mapping, session limits and tests.

## Tests

```sh
make test
make lint
```

On POSIX, `make test` uses Cargo and Python 3 to run unit tests and start the demo on a free port for network tests. `make lint` runs Clippy and rustfmt. After installing the [auth prerequisites](auth/README.md#tests), run `make auth-test` and `make auth-lint` separately.

## Server settings

Both `run` and `run_with_timeouts` use the default limits. Replace the call to `app.run` to customize them.

```rust
let config = rattlesnake::ServerConfig {
    workers: 8,
    per_minute: 300,
    ..Default::default()
};
app.run_with_config(4567, config).unwrap();
```

Choose 1–128 workers and a positive connection quota (default 120 per TCP peer IP per fixed 60-second window). Local clients usually share one quota. Forwarded headers are ignored. Each accepted connection counts before parsing, including malformed requests. Excess connections receive an empty 429 with `Retry-After` in seconds. The server tracks up to 4096 addresses per window and rejects new addresses beyond that limit until reset.

HTTP responses, including errors, default to `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer` and `Content-Security-Policy: frame-ancestors 'none'; base-uri 'self'; object-src 'none'`. Application headers take precedence individually. To allow same-origin framing, adjust both framing headers.

## Scope and limits

Use trusted clients in a lab. Upstream [Rattle](https://github.com/anthropics/rattle) is an unaudited research preview. The [native build](VALIDATION.md) passed on Linux x86-64 under WSL.

The server listens on `127.0.0.1`, sends one response per connection and uses four worker threads by default. When all workers are busy, further connections wait. It implements a subset of HTTP/1.0 and HTTP/1.1 with request targets starting with `/` and bodies framed by `Content-Length`.

| Limit | Maximum |
| --- | --- |
| Body | 1 MiB |
| Headers including request line | 16 KiB |
| Header fields | 100 |
| Request target | 8 KiB |
| Request read timeout | 5 seconds |
| Response write timeout | 5 seconds |

Use `app.run_with_timeouts(port, read, write)` to override these defaults. Both values must be positive `std::time::Duration` values. Each deadline covers headers and body together. Handler execution time is excluded.

The server lacks TLS, keep-alive, streaming, chunked transfer and multipart support. The echo demo accepts UTF-8 text.

Rattlesnake is independent of Anthropic and [Sinatra](https://github.com/sinatra/sinatra).
