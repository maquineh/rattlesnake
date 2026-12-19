use rattlesnake::{App, Request, Response, json, json_string, middleware, text};
use rattlesnake_auth::{Auth, authorize, principal, require_bearer, require_session};

fn profile(req: &Request) -> Response {
    match principal(req) {
        Some(p) => json(format!("{{\"sub\":{}}}", json_string(&p.subject))),
        None => text("").with_status(401),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "4567".into())
        .parse()?;
    let mut app = App::new();
    app.use_middleware(middleware::security_headers);
    app.use_layer(Auth::from_env()?);
    app.before_on("/me", require_session);
    app.before_on("/api/*path", require_bearer);
    app.before_on("/api/admin", |req| {
        authorize(req, |user| {
            user.has_scope("reports:read") && user.has_client_role("admin")
        })
    });

    app.get("/", |_| text("Rattlesnake - use /auth/login"));
    app.get("/me", profile);
    app.get("/api/profile", profile);
    app.get("/api/admin", |_| json(r#"{"admin":true}"#));
    app.run(port)?;
    Ok(())
}
