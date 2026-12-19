use openidconnect::url::{Host, Url};
use std::env::{self, VarError};

/// Configuração do provedor OIDC, da API e da sessão local.
pub struct Config {
    pub(crate) issuer: String,
    pub(crate) client_id: String,
    pub(crate) audience: String,
    pub(crate) redirect: String,
    pub(crate) secret: Option<String>,
    pub(crate) origin: String,
    pub(crate) secure: bool,
    pub(crate) ttl: u64,
}

impl Config {
    /// Lê as variáveis OIDC_* sem incluir valores sensíveis nas mensagens de erro.
    pub fn from_env() -> Result<Self, &'static str> {
        Self::read(env::var)
    }

    fn read(get: impl Fn(&'static str) -> Result<String, VarError>) -> Result<Self, &'static str> {
        let optional = |key| match get(key) {
            Ok(s) if s.trim().is_empty() || s.chars().any(char::is_control) => Err(key),
            Ok(s) => Ok(Some(s)),
            Err(VarError::NotPresent) => Ok(None),
            Err(VarError::NotUnicode(_)) => Err(key),
        };
        let required = |key| optional(key)?.filter(|s| s.trim() == s).ok_or(key);

        let issuer = required("OIDC_ISSUER")?;
        let client_id = required("OIDC_CLIENT_ID")?;
        let audience = required("OIDC_API_AUDIENCE")?;
        if client_id == audience {
            return Err("OIDC_API_AUDIENCE deve ser diferente de OIDC_CLIENT_ID");
        }
        let redirect = required("OIDC_REDIRECT_URI")?;
        let secret = optional("OIDC_CLIENT_SECRET")?;
        let ttl = match optional("OIDC_SESSION_TTL")? {
            None => 900,
            Some(s) => s
                .parse::<u64>()
                .ok()
                .filter(|v| (1..=86400).contains(v))
                .ok_or("OIDC_SESSION_TTL deve estar entre 1 e 86400 segundos")?,
        };
        let loopback = match optional("OIDC_ALLOW_HTTP_LOOPBACK")?.as_deref() {
            None | Some("0") => false,
            Some("1") => true,
            _ => return Err("OIDC_ALLOW_HTTP_LOOPBACK deve ser 0 ou 1"),
        };
        endpoint(&issuer, loopback, None).ok_or("OIDC_ISSUER inválido")?;
        let callback = endpoint(&redirect, loopback, Some("/auth/callback"))
            .ok_or("OIDC_REDIRECT_URI inválido, esperado /auth/callback")?;
        Ok(Self {
            issuer,
            client_id,
            audience,
            redirect,
            secret,
            origin: callback.origin().ascii_serialization(),
            secure: callback.scheme() == "https",
            ttl,
        })
    }
}

fn endpoint(raw: &str, loopback: bool, path: Option<&str>) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    // A URL normalizada pode ocultar userinfo vazio, IPv4 abreviado e segmentos "..".
    let (scheme, rest) = raw.split_once("://")?;
    let (authority, raw_path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if !scheme.eq_ignore_ascii_case(url.scheme())
        || authority.is_empty()
        || authority.contains('@')
        || !url.username().is_empty()
        || url.password().is_some()
        || raw.contains('\\')
        || raw.chars().any(char::is_whitespace)
        || url.query().is_some()
        || url.fragment().is_some()
        || path.is_some_and(|p| p != raw_path || p != url.path())
    {
        return None;
    }
    match url.scheme() {
        "https" => Some(url),
        "http" if loopback => {
            let local = match url.host()? {
                Host::Ipv4(ip) => ip.is_loopback(),
                Host::Ipv6(ip) => ip.is_loopback(),
                Host::Domain(_) => false,
            };
            let port = authority.strip_prefix(url.host_str()?)?;
            (local && (port.is_empty() || port.starts_with(':'))).then_some(url)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn valid() -> HashMap<&'static str, &'static str> {
        HashMap::from([
            ("OIDC_ISSUER", "https://login.example/realms/test"),
            ("OIDC_CLIENT_ID", "web"),
            ("OIDC_API_AUDIENCE", "api"),
            (
                "OIDC_REDIRECT_URI",
                "https://app.example:8443/auth/callback",
            ),
        ])
    }

    fn load(vars: &HashMap<&str, &str>) -> Result<Config, &'static str> {
        Config::read(|key| {
            vars.get(key)
                .map(|s| s.to_string())
                .ok_or(VarError::NotPresent)
        })
    }

    #[test]
    fn default_session_and_confidential_client() {
        let mut vars = valid();
        let cfg = load(&vars).unwrap();
        assert_eq!(cfg.origin, "https://app.example:8443");
        assert!(cfg.secure);
        assert_eq!(cfg.ttl, 900);
        assert!(cfg.secret.is_none());
        vars.insert("OIDC_CLIENT_SECRET", "example");
        for ttl in ["1", "86400"] {
            vars.insert("OIDC_SESSION_TTL", ttl);
            let cfg = load(&vars).unwrap();
            assert_eq!(cfg.ttl.to_string(), ttl);
            assert!(cfg.secret.is_some());
        }
    }

    #[test]
    fn missing_or_invalid_variables() {
        for key in valid().keys() {
            let mut vars = valid();
            vars.remove(key);
            assert!(load(&vars).is_err());
        }
        for (key, value) in [
            ("OIDC_CLIENT_ID", " "),
            ("OIDC_API_AUDIENCE", "web"),
            ("OIDC_CLIENT_SECRET", ""),
            ("OIDC_SESSION_TTL", "0"),
            ("OIDC_SESSION_TTL", "86401"),
            ("OIDC_SESSION_TTL", "15m"),
            ("OIDC_ALLOW_HTTP_LOOPBACK", "true"),
            ("OIDC_ISSUER", "https://user@id.example"),
            ("OIDC_ISSUER", "https://@id.example"),
            ("OIDC_ISSUER", "https:user@id.example/path://host"),
            ("OIDC_ISSUER", "https://id.example/?a=1"),
            ("OIDC_REDIRECT_URI", "https://app.example/auth/callback#"),
            ("OIDC_REDIRECT_URI", "https://app.example/auth/callback/"),
            (
                "OIDC_REDIRECT_URI",
                "https://app.example/a/../auth/callback",
            ),
        ] {
            let mut vars = valid();
            vars.insert(key, value);
            assert!(load(&vars).is_err(), "{key}");
        }
    }

    #[test]
    fn http_requires_opt_in_and_literal_loopback() {
        let mut vars = valid();
        vars.insert("OIDC_ISSUER", "http://127.0.0.1:8180/realm");
        assert!(load(&vars).is_err());
        vars.insert("OIDC_ALLOW_HTTP_LOOPBACK", "1");
        assert!(load(&vars).unwrap().secure);
        vars.insert("OIDC_REDIRECT_URI", "http://[::1]:9000/auth/callback");
        let cfg = load(&vars).unwrap();
        assert!(!cfg.secure);
        assert_eq!(cfg.origin, "http://[::1]:9000");
        for issuer in [
            "http://localhost",
            "http://127.1",
            "http://2130706433",
            "http://192.0.2.1",
            "http://[::]",
            "file:///tmp",
        ] {
            vars.insert("OIDC_ISSUER", issuer);
            assert!(load(&vars).is_err(), "{issuer}");
        }
    }
}
