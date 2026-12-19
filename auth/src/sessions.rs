use crate::{Auth, Principal, Source, provider::Pending};
use openidconnect::CsrfToken;
use rattlesnake::{Request, Response, text};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

const FLOW_TTL: u64 = 300;
const LIMIT: usize = 2048;

type Entries<T> = HashMap<String, (Instant, T)>;

#[derive(Default)]
pub(crate) struct Sessions {
    flows: Mutex<Entries<Pending>>,
    users: Mutex<Entries<String>>,
}

fn insert<T>(entries: &mut Entries<T>, data: T, seconds: u64) -> Result<String, u16> {
    let now = Instant::now();
    entries.retain(|_, (until, _)| *until > now);
    if entries.len() >= LIMIT {
        return Err(503);
    }
    let id = CsrfToken::new_random_len(32).secret().to_owned();
    entries.insert(id.clone(), (now + Duration::from_secs(seconds), data));
    Ok(id)
}

fn cookie<'a>(req: &'a Request, name: &str) -> Result<Option<&'a str>, u16> {
    let mut found = None;
    for line in req.header_values("Cookie") {
        for field in line.split(';') {
            if let Some((key, value)) = field.trim().split_once('=')
                && key == name
                && found.replace(value).is_some()
            {
                return Err(400);
            }
        }
    }
    Ok(found)
}

fn single<'a>(req: &'a Request, key: &str) -> Result<&'a str, u16> {
    match req.query_values(key).as_slice() {
        [value] if !value.is_empty() => Ok(*value),
        _ => Err(400),
    }
}

impl Auth {
    fn user_cookie(&self) -> &'static str {
        if self.config.secure {
            "__Host-rattlesnake"
        } else {
            "rattlesnake_dev"
        }
    }

    fn flow_cookie(&self) -> &'static str {
        if self.config.secure {
            "__Host-rattlesnake_flow"
        } else {
            "rattlesnake_dev_flow"
        }
    }

    fn set_cookie(&self, res: &mut Response, name: &str, id: &str, seconds: u64) {
        let secure = if self.config.secure { "; Secure" } else { "" };
        res.set_header(
            "Set-Cookie",
            &format!("{name}={id}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Lax{secure}"),
        );
    }

    pub(super) fn login(&self) -> Result<Response, u16> {
        let (url, pending) = self.provider()?.begin();
        let mut flows = self.sessions.flows.lock().map_err(|_| 503u16)?;
        let id = insert(&mut flows, pending, FLOW_TTL)?;
        let mut res = text("").with_status(303);
        res.set_header("Location", &url);
        self.set_cookie(&mut res, self.flow_cookie(), &id, FLOW_TTL);
        Ok(res)
    }

    pub(super) fn callback(&self, req: &Request) -> Result<Response, u16> {
        let id = cookie(req, self.flow_cookie())?.ok_or(400u16)?;
        let old = cookie(req, self.user_cookie())?;
        let state = single(req, "state")?;
        let code = single(req, "code")?;
        if req.query("error").is_some()
            || (req.query("iss").is_some() && single(req, "iss")? != self.config.issuer)
        {
            return Err(400);
        }
        // Consome o fluxo uma única vez, antes de liberar a trava e trocar o código.
        let (until, pending) = self
            .sessions
            .flows
            .lock()
            .map_err(|_| 503u16)?
            .remove(id)
            .ok_or(400u16)?;
        if until <= Instant::now() || pending.state != CsrfToken::new(state.to_owned()) {
            return Err(400);
        }
        let (subject, ttl) = self
            .provider()?
            .exchange(&self.http, &self.config, pending, code)
            .ok_or(401u16)?;
        let mut users = self.sessions.users.lock().map_err(|_| 503u16)?;
        if let Some(id) = old {
            users.remove(id);
        }
        let session = insert(&mut users, subject, ttl)?;
        let mut res = text("").with_status(303);
        res.set_header("Location", "/me");
        self.set_cookie(&mut res, self.user_cookie(), &session, ttl);
        Ok(res)
    }

    fn check_origin(&self, req: &Request) -> Result<(), u16> {
        if req.header_values("Origin").as_slice() == [self.config.origin.as_str()] {
            Ok(())
        } else {
            Err(403)
        }
    }

    pub(super) fn session(&self, req: &Request) -> Result<Option<Principal>, u16> {
        let Some(id) = cookie(req, self.user_cookie())? else {
            return Ok(None);
        };
        let mut users = self.sessions.users.lock().map_err(|_| 503u16)?;
        let Some((until, subject)) = users.get(id) else {
            return Ok(None);
        };
        if *until <= Instant::now() {
            users.remove(id);
            return Ok(None);
        }
        if !matches!(req.original_method(), "GET" | "HEAD" | "OPTIONS") {
            self.check_origin(req)?;
        }
        Ok(Some(Principal {
            subject: subject.clone(),
            source: Source::Session,
            scopes: vec![],
            realm_roles: vec![],
            client_roles: vec![],
        }))
    }

    pub(super) fn logout(&self, req: &Request) -> Result<Response, u16> {
        self.check_origin(req)?;
        let flow = cookie(req, self.flow_cookie())?;
        let user = cookie(req, self.user_cookie())?;
        if let Some(id) = flow {
            self.sessions.flows.lock().map_err(|_| 503u16)?.remove(id);
        }
        if let Some(id) = user {
            self.sessions.users.lock().map_err(|_| 503u16)?.remove(id);
        }
        let mut res = text("").with_status(204);
        self.set_cookie(&mut res, self.user_cookie(), "", 0);
        Ok(res)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_cookies_rejected() {
        let req = Request::new("GET", "/")
            .unwrap()
            .with_header("Cookie", "other=ok; sid=abc")
            .unwrap()
            .with_header("Cookie", "sid=def")
            .unwrap();
        assert_eq!(cookie(&req, "sid"), Err(400));
        assert_eq!(cookie(&req, "other"), Ok(Some("ok")));
    }

    #[test]
    fn capacity_recovers_after_expiration() {
        let mut users = Entries::new();
        for i in 0..LIMIT {
            users.insert(i.to_string(), (Instant::now() + Duration::from_secs(5), ()));
        }
        assert_eq!(insert(&mut users, (), 10), Err(503));
        users.get_mut("0").unwrap().0 = Instant::now();
        assert!(insert(&mut users, (), 10).is_ok());
        assert_eq!(users.len(), LIMIT);
    }
}
