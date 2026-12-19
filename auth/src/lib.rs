//! Login OpenID Connect e autorização por access token JWT para Rattlesnake.
//! A camada autentica credenciais. Os filtros definem quais rotas as exigem.
mod bearer;
mod config;
mod provider;
mod sessions;

pub use config::Config;
use provider::{Http, Provider};
use rattlesnake::{Layer, Next, Request, Response, text};
use serde::{Deserialize, Serialize};
use sessions::Sessions;
use std::sync::{Arc, Mutex};

const LOCAL: &str = "rattlesnake.auth.principal";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Source {
    Session,
    Bearer,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Principal {
    pub subject: String,
    pub source: Source,
    pub scopes: Vec<String>,
    pub realm_roles: Vec<String>,
    pub client_roles: Vec<String>,
}

impl Principal {
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
    }
    pub fn has_client_role(&self, role: &str) -> bool {
        self.client_roles.iter().any(|r| r == role)
    }
    pub fn has_realm_role(&self, role: &str) -> bool {
        self.realm_roles.iter().any(|r| r == role)
    }
}

/// Apenas a identidade verificada da requisição atual, sem os tokens originais.
pub fn principal(req: &Request) -> Option<Principal> {
    serde_json::from_str(req.local(LOCAL)?).ok()
}

fn private(mut res: Response) -> Response {
    res.set_header("Cache-Control", "no-store");
    res.set_header("Referrer-Policy", "no-referrer");
    res
}

fn failure(code: u16) -> Response {
    private(text("").with_status(code))
}

fn challenge() -> Response {
    let mut res = failure(401);
    res.set_header("WWW-Authenticate", "Bearer");
    res
}

pub fn require_session(req: &Request) -> Option<Response> {
    match principal(req) {
        Some(p) if p.source == Source::Session => None,
        _ => Some(failure(401)),
    }
}

pub fn require_bearer(req: &Request) -> Option<Response> {
    authorize(req, |_| true)
}

/// Exige Bearer válido antes de avaliar a política da aplicação.
pub fn authorize(req: &Request, allowed: impl FnOnce(&Principal) -> bool) -> Option<Response> {
    match principal(req) {
        Some(p) if p.source == Source::Bearer => (!allowed(&p)).then(|| failure(403)),
        _ => Some(challenge()),
    }
}

pub struct Auth {
    config: Config,
    http: Http,
    provider: Mutex<Arc<Provider>>,
    sessions: Sessions,
}

impl Auth {
    pub fn from_env() -> Result<Self, &'static str> {
        Self::new(Config::from_env()?)
    }

    pub fn new(config: Config) -> Result<Self, &'static str> {
        let http = Http::new(&config)?;
        let provider = Mutex::new(Arc::new(Provider::discover(&http, &config)?));
        Ok(Self {
            config,
            http,
            provider,
            sessions: Sessions::default(),
        })
    }

    // Um kid desconhecido não dispara consultas de rede por requisição.
    fn provider(&self) -> Result<Arc<Provider>, u16> {
        let mut cache = self.provider.lock().map_err(|_| 503u16)?;
        if cache.expired() {
            *cache = Arc::new(Provider::discover(&self.http, &self.config).map_err(|_| 503u16)?);
        }
        Ok(Arc::clone(&cache))
    }

    fn authenticate(&self, req: &Request) -> Result<Option<Principal>, u16> {
        match req.header_values("Authorization").as_slice() {
            [] => self.session(req),
            [field] => {
                let (scheme, raw) = field.split_once(' ').ok_or(401u16)?;
                let token = raw.trim_start_matches(' ');
                if !scheme.eq_ignore_ascii_case("Bearer")
                    || token.is_empty()
                    || token.contains([',', ' ', '\t'])
                {
                    return Err(401);
                }
                self.provider()?
                    .verify(token, &self.config)
                    .map(Some)
                    .map_err(|_| 401)
            }
            _ => Err(401),
        }
    }
}

impl Layer for Auth {
    fn handle(&self, req: &mut Request, next: Next<'_>) -> Response {
        req.set_local(LOCAL, "");
        let reserved = match (req.path(), req.original_method(), req.method()) {
            ("/auth/login", "GET", "GET") => self.login(),
            ("/auth/callback", "GET", "GET") => self.callback(req),
            ("/auth/logout", "POST", "POST") => self.logout(req),
            ("/auth/login" | "/auth/callback" | "/auth/logout", _, _) => Err(405),
            _ => {
                let identity = match self.authenticate(req) {
                    Ok(Some(identity)) => identity,
                    Ok(None) => return next.run(req),
                    Err(401) => return challenge(),
                    Err(status) => return failure(status),
                };
                let Ok(value) = serde_json::to_string(&identity) else {
                    return failure(500);
                };
                req.set_local(LOCAL, &value);
                return private(next.run(req));
            }
        };
        private(reserved.unwrap_or_else(failure))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorization_requires_bearer_even_when_a_session_exists() {
        let mut req = Request::new("GET", "/admin").unwrap();
        let mut p = Principal {
            subject: "42".into(),
            source: Source::Session,
            scopes: vec!["read".into()],
            realm_roles: vec!["member".into()],
            client_roles: vec!["staff".into()],
        };
        req.set_local(LOCAL, &serde_json::to_string(&p).unwrap());
        assert!(require_session(&req).is_none());
        assert_eq!(require_bearer(&req).unwrap().status(), 401);
        p.source = Source::Bearer;
        req.set_local(LOCAL, &serde_json::to_string(&p).unwrap());
        assert_eq!(require_session(&req).unwrap().status(), 401);
        assert!(authorize(&req, |p| p.has_realm_role("member") && p.has_scope("read")).is_none());
        assert_eq!(
            authorize(&req, |p| p.has_client_role("member"))
                .unwrap()
                .status(),
            403
        );
    }
}
