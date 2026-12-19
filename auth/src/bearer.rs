//! JWTs de acesso RS256. O emissor, a audiência e as chaves são configurados
//! pelo servidor. Nenhuma URL ou chave fornecida pelo token é consultada.
use crate::{Principal, Source};
use jsonwebtoken::{
    Algorithm, DecodingKey, DecodingKeyKind, Header, Validation, decode, decode_header,
    get_current_timestamp,
    jwk::{AlgorithmParameters, JwkSet, KeyAlgorithm, KeyOperations, PublicKeyUse},
};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Default, Deserialize)]
struct Roles {
    #[serde(default)]
    roles: Vec<String>,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    exp: u64,
    #[serde(default)]
    nbf: u64,
    #[serde(default)]
    iat: u64,
    typ: Option<String>,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    realm_access: Roles,
    #[serde(default)]
    resource_access: HashMap<String, Roles>,
    // Não aceitar um token vinculado a uma chave sem validar sua prova de posse.
    cnf: Option<serde::de::IgnoredAny>,
}

fn signing_key(header: &Header, keys: &JwkSet) -> Result<DecodingKey, ()> {
    if header.alg != Algorithm::RS256
        || header.jku.is_some()
        || header.jwk.is_some()
        || header.x5u.is_some()
        || header.x5c.is_some()
        || header.crit.is_some()
        || header.enc.is_some()
        || header.zip.is_some()
    {
        return Err(());
    }
    let kid = header
        .kid
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or(())?;
    let mut candidates = keys
        .keys
        .iter()
        .filter(|j| j.common.key_id.as_deref() == Some(kid));
    let jwk = candidates.next().ok_or(())?;
    if candidates.next().is_some()
        || !matches!(jwk.algorithm, AlgorithmParameters::RSA(_))
        || !matches!(jwk.common.key_algorithm, None | Some(KeyAlgorithm::RS256))
        || !matches!(
            jwk.common.public_key_use,
            None | Some(PublicKeyUse::Signature)
        )
        || jwk
            .common
            .key_operations
            .as_ref()
            .is_some_and(|ops| !ops.contains(&KeyOperations::Verify))
    {
        return Err(());
    }
    let key = DecodingKey::from_jwk(jwk).map_err(|_| ())?;
    // RFC 7518 §3.3 exige RSA de pelo menos 2048 bits.
    let DecodingKeyKind::RsaModulusExponent { n, .. } = key.kind() else {
        return Err(());
    };
    if n.len() < 256 || n[0] == 0 || (n.len() == 256 && n[0] < 128) {
        return Err(());
    }
    Ok(key)
}

// Ignora chaves de cifragem e algoritmos alheios a este perfil. Rejeita
// identificadores ambíguos mesmo quando só uma das chaves seria elegível.
pub(crate) fn signing_keys(raw: Vec<serde_json::Value>) -> Result<JwkSet, &'static str> {
    let mut seen = std::collections::HashSet::new();
    let mut set = JwkSet { keys: Vec::new() };
    for entry in raw {
        let Some(kid) = entry.get("kid").and_then(|v| v.as_str()) else {
            continue;
        };
        if !seen.insert(kid.to_owned()) {
            return Err("kid duplicado no JWKS");
        }
        if entry["kty"] != "RSA"
            || entry.get("alg").is_some_and(|alg| alg != "RS256")
            || entry.get("use").is_some_and(|usage| usage != "sig")
        {
            continue;
        }
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(kid.to_owned());
        let key = serde_json::from_value(entry).map_err(|_| "Chave RSA inválida")?;
        let mut candidate = JwkSet { keys: vec![key] };
        if signing_key(&header, &candidate).is_ok() {
            set.keys.append(&mut candidate.keys);
        }
    }
    if set.keys.is_empty() {
        return Err("Nenhuma chave RS256 de assinatura no JWKS");
    }
    Ok(set)
}

fn access_type(header: Option<&str>, payload: Option<&str>) -> bool {
    // RFC 9068 ou formato do Keycloak. Marcadores conflitantes falham.
    if payload.is_some_and(|kind| kind != "Bearer") {
        return false;
    }
    match header {
        Some(typ)
            if typ.eq_ignore_ascii_case("at+jwt")
                || typ.eq_ignore_ascii_case("application/at+jwt") =>
        {
            true
        }
        Some(typ) if !typ.eq_ignore_ascii_case("JWT") => false,
        _ => payload == Some("Bearer"),
    }
}

impl Claims {
    fn principal(
        mut self,
        typ: Option<&str>,
        issuer: &str,
        audience: &str,
        now: u64,
    ) -> Result<Principal, ()> {
        if self.iss != issuer
            || self.sub.trim().is_empty()
            || self.exp <= now
            || self.nbf > now
            || self.iat > now
            || self.cnf.is_some()
            || !access_type(typ, self.typ.as_deref())
        {
            return Err(());
        }
        Ok(Principal {
            subject: self.sub,
            source: Source::Bearer,
            scopes: self
                .scope
                .split(' ')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            realm_roles: self.realm_access.roles,
            client_roles: self
                .resource_access
                .remove(audience)
                .unwrap_or_default()
                .roles,
        })
    }
}

pub(crate) fn verify(
    raw: &str,
    issuer: &str,
    audience: &str,
    keys: &JwkSet,
) -> Result<Principal, ()> {
    if issuer.trim().is_empty() || audience.trim().is_empty() {
        return Err(());
    }
    let header = decode_header(raw).map_err(|_| ())?;
    let key = signing_key(&header, keys)?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.leeway = 0;
    validation.validate_nbf = true;
    validation.set_required_spec_claims(&["iss", "aud", "sub", "exp"]);
    validation.set_issuer(&[issuer]);
    validation.set_audience(&[audience]);
    let token = decode::<Claims>(raw, &key, &validation).map_err(|_| ())?;
    token.claims.principal(
        token.header.typ.as_deref(),
        issuer,
        audience,
        get_current_timestamp(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn distinct_token_profiles() {
        assert!(access_type(Some("application/at+jwt"), None));
        assert!(access_type(Some("at+JWT"), Some("Bearer")));
        assert!(access_type(Some("JWT"), Some("Bearer")));
        assert!(!access_type(Some("JWT"), None));
        assert!(!access_type(Some("at+jwt"), Some("ID")));
        assert!(!access_type(Some("JWT"), Some("Refresh")));
        assert!(!access_type(Some("id+jwt"), Some("Bearer")));
    }

    #[test]
    fn role_sources_stay_separate() {
        let claims: Claims = serde_json::from_value(json!({
            "iss":"issuer", "sub":"42", "exp":20, "scope":"read  edit",
            "realm_access":{"roles":["member"]},
            "resource_access":{"api":{"roles":["reviewer"]},"other":{"roles":["admin"]}}
        }))
        .unwrap();
        let p = claims
            .principal(Some("at+jwt"), "issuer", "api", 10)
            .unwrap();
        assert_eq!(p.scopes, ["read", "edit"]);
        assert_eq!(p.realm_roles, ["member"]);
        assert_eq!(p.client_roles, ["reviewer"]);
    }

    #[test]
    fn expiration_boundary_and_unusable_claims() {
        for (field, value) in [
            ("exp", json!(10)),
            ("iat", json!(11)),
            ("nbf", json!(11)),
            ("sub", json!(" ")),
            ("iss", json!("other")),
            ("cnf", json!({"jkt":"bound"})),
        ] {
            let mut raw = json!({"iss":"issuer","sub":"42","exp":20});
            raw[field] = value;
            let claims: Claims = serde_json::from_value(raw).unwrap();
            assert!(
                claims
                    .principal(Some("at+jwt"), "issuer", "api", 10)
                    .is_err()
            );
        }
    }

    #[test]
    fn jwks_must_identify_one_compatible_key() {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some("a".into());
        // Apenas dados públicos sintéticos para seleção, sem assinatura.
        let key = json!({"kid":"a","kty":"RSA","n":format!("{}w", "_".repeat(341)),"e":"AQAB"});
        let mut set: JwkSet = serde_json::from_value(json!({"keys":[key]})).unwrap();
        assert!(signing_key(&header, &set).is_ok());
        set.keys.push(set.keys[0].clone());
        assert!(signing_key(&header, &set).is_err());
        set.keys.pop();
        set.keys[0].common.key_operations = Some(vec![KeyOperations::Sign]);
        assert!(signing_key(&header, &set).is_err());
        set.keys[0].common.key_operations = None;
        set.keys[0].common.key_algorithm = Some(KeyAlgorithm::RS512);
        assert!(signing_key(&header, &set).is_err());
    }
}
