use crate::{Config, Principal, bearer};
use jsonwebtoken::{get_current_timestamp, jwk::JwkSet};
use openidconnect::{
    AccessTokenHash, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet,
    EndpointNotSet, EndpointSet, HttpRequest, HttpResponse, IssuerUrl, Nonce, OAuth2TokenResponse,
    PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, SyncHttpClient, TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreJwsSigningAlgorithm, CoreProviderMetadata},
    http, reqwest,
    url::Url,
};
use std::{
    cell::RefCell,
    io::{self, Read},
    time::{Duration, Instant},
};

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;
const RS256: CoreJwsSigningAlgorithm = CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256;
const MAX_RESPONSE: u64 = 1 << 20;

pub(crate) struct Http {
    issuer: IssuerUrl,
    client: reqwest::blocking::Client,
}

impl Http {
    pub fn new(config: &Config) -> Result<Self, &'static str> {
        let issuer = IssuerUrl::new(config.issuer.clone()).map_err(|_| "OIDC_ISSUER inválido")?;
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| "Falha na criação do cliente HTTP")?;
        Ok(Self { issuer, client })
    }

    fn accepts(&self, url: &Url) -> bool {
        url.origin() == self.issuer.url().origin()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
    }
}

// Aplica a mesma política de rede a discovery, JWKS e troca do código.
impl SyncHttpClient for Http {
    type Error = io::Error;

    fn call(&self, req: HttpRequest) -> io::Result<HttpResponse> {
        let request: reqwest::blocking::Request = req.try_into().map_err(io::Error::other)?;
        if !self.accepts(request.url()) {
            return Err(io::Error::other("Endpoint fora da origem do emissor"));
        }
        let response = self.client.execute(request).map_err(io::Error::other)?;
        let mut result = http::Response::builder().status(response.status());
        *result
            .headers_mut()
            .ok_or_else(|| io::Error::other("Resposta OIDC inválida"))? =
            response.headers().clone();
        let mut data = Vec::new();
        response.take(MAX_RESPONSE + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_RESPONSE {
            return Err(io::Error::other("Resposta OIDC excede 1 MiB"));
        }
        result.body(data).map_err(io::Error::other)
    }
}

pub(crate) struct Pending {
    pub state: CsrfToken,
    nonce: Nonce,
    verifier: PkceCodeVerifier,
}

pub(crate) struct Provider {
    client: Client,
    keys: JwkSet,
    fetched: Instant,
}

impl Provider {
    pub fn discover(http: &Http, config: &Config) -> Result<Self, &'static str> {
        // Usa o mesmo documento para os dois validadores. Preserva key_ops
        // e demais restrições que a conversão entre bibliotecas descartaria.
        let jwks = RefCell::new(None);
        let fetch = |request: HttpRequest| -> io::Result<HttpResponse> {
            let url = Url::parse(&request.uri().to_string()).map_err(io::Error::other)?;
            let response = http.call(request)?;
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(response.body())
                && let Some(keys) = value.get("keys").and_then(|v| v.as_array())
            {
                jwks.replace(Some((url, keys.clone())));
            }
            Ok(response)
        };
        let metadata = CoreProviderMetadata::discover(&http.issuer, &fetch)
            .map_err(|_| "Falha em discovery ou JWKS. Verifique emissor, origem e TLS")?;
        if !http.accepts(metadata.authorization_endpoint().url())
            || !metadata
                .token_endpoint()
                .is_some_and(|url| http.accepts(url.url()))
            || !metadata
                .id_token_signing_alg_values_supported()
                .contains(&RS256)
        {
            return Err("O provedor deve oferecer RS256 e endpoints na origem do emissor");
        }
        let (_, raw_keys) = jwks
            .into_inner()
            .filter(|(url, _)| url == metadata.jwks_uri().url())
            .ok_or("JWKS ausente")?;
        let keys = bearer::signing_keys(raw_keys)?;
        let metadata = metadata.set_jwks(
            serde_json::from_value(serde_json::to_value(&keys).map_err(|_| "JWKS inválido")?)
                .map_err(|_| "JWKS incompatível")?,
        );
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(config.client_id.clone()),
            config.secret.clone().map(ClientSecret::new),
        )
        .set_redirect_uri(
            RedirectUrl::new(config.redirect.clone()).map_err(|_| "Redirect inválido")?,
        );
        Ok(Self {
            client,
            keys,
            fetched: Instant::now(),
        })
    }

    pub fn expired(&self) -> bool {
        self.fetched.elapsed() >= Duration::from_secs(300)
    }

    pub fn begin(&self) -> (String, Pending) {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = self
            .client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .set_pkce_challenge(challenge)
            .url();
        (
            url.to_string(),
            Pending {
                state,
                nonce,
                verifier,
            },
        )
    }

    pub fn exchange(
        &self,
        http: &Http,
        config: &Config,
        flow: Pending,
        code: &str,
    ) -> Option<(String, u64)> {
        let tokens = self
            .client
            .exchange_code(AuthorizationCode::new(code.to_owned()))
            .ok()?
            .set_pkce_verifier(flow.verifier)
            .request(http)
            .ok()?;
        let id = tokens.id_token()?;
        let verifier = self.client.id_token_verifier().set_allowed_algs([RS256]);
        let claims = id.claims(&verifier, &flow.nonce).ok()?;
        let now = get_current_timestamp() as i64;
        if claims
            .authorized_party()
            .is_some_and(|azp| azp.as_str() != config.client_id)
            || claims.subject().as_str().trim().is_empty()
            || claims.issue_time().timestamp() > now + 30
            || claims.expiration() <= claims.issue_time()
        {
            return None;
        }
        if let Some(expected) = claims.access_token_hash() {
            let hash = AccessTokenHash::from_token(
                tokens.access_token(),
                id.signing_alg().ok()?,
                id.signing_key(&verifier).ok()?,
            )
            .ok()?;
            if *expected != hash {
                return None;
            }
        }
        let remaining = u64::try_from(claims.expiration().timestamp() - now).ok()?;
        (remaining > 0).then(|| {
            (
                claims.subject().as_str().to_owned(),
                config.ttl.min(remaining),
            )
        })
    }

    pub fn verify(&self, token: &str, config: &Config) -> Result<Principal, ()> {
        bearer::verify(token, &config.issuer, &config.audience, &self.keys)
    }
}
