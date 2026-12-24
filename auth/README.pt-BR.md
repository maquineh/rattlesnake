# Rattlesnake Auth 0.3.0

[English](README.md) · **Português (Brasil)**

Um middleware opcional para login OpenID Connect no navegador e autorização de APIs por JWT. A integração é uma biblioteca Rust que usa o adaptador Cargo do Rattlesnake. O exemplo completo está em [examples/login.rs](examples/login.rs).

## Proteja as rotas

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

**As rotas são públicas até receberem um filtro.** Registre os filtros antes de outras regras que possam encerrar o processamento. O padrão `/api/*path` cobre os subcaminhos de `/api/`. Para proteger também `/api`, cadastre outro filtro para esse caminho. O roteador compara os segmentos decodificados. Registre `method_override` antes da autenticação se precisar desse middleware.

| Rota do exemplo | Comportamento |
| --- | --- |
| `GET /auth/login` | Inicia Authorization Code com PKCE S256, state e nonce aleatórios. Redireciona para o provedor. |
| `GET /auth/callback` | Valida o vínculo com o navegador e consome o fluxo antes de trocar o código. Valida o ID token, gera um novo identificador de sessão e redireciona para `/me`. |
| `GET /me` | Exige sessão e retorna o identificador `sub`. |
| `POST /auth/logout` | Exige o cabeçalho `Origin` da aplicação. Invalida a sessão local, expira o cookie e retorna 204. |
| `GET /api/profile` | Exige access token Bearer e devolve `sub`. |
| `GET /api/admin` | Além do Bearer, exige o escopo `reports:read` e o papel `admin` no cliente da API. |

O middleware intercepta as três rotas `/auth/` da tabela antes do roteador. Um cabeçalho `Authorization` inválido ou duplicado nas rotas da aplicação encerra a requisição com 401 mesmo na presença de uma sessão. O filtro `authorize` exige Bearer por conta própria, devolve 401 se faltar autenticação e 403 quando a política falhar. A sessão de navegador não recebe permissões da API.

Use `rattlesnake_auth::principal(req)` para consultar `subject`, `source` e permissões verificadas. O identificador vale dentro do emissor configurado. Os testes de permissão comparam o nome completo com distinção entre maiúsculas e minúsculas.

| Predicado | Claim no access token |
| --- | --- |
| `has_scope("reports:read")` | Uma entrada separada por espaço em `scope`. |
| `has_client_role("admin")` | `resource_access[OIDC_API_AUDIENCE].roles`. |
| `has_realm_role("member")` | `realm_access.roles`. |

O campo local `rattlesnake.auth.principal` é reservado ao módulo. Use apenas middlewares confiáveis e mantenha os cabeçalhos do cliente separados dos dados internos da requisição.

## Configuração com Keycloak

Os comandos partem da raiz do repositório. Para experimentar com um realm local chamado `lab`, cadastre o cliente OIDC `web` com o fluxo padrão de código, PKCE S256 e o redirecionamento exato `http://127.0.0.1:4567/auth/callback`. O exemplo abaixo usa um cliente público. Para um cliente confidencial, injete `OIDC_CLIENT_SECRET` no processo pelo seu gerenciador de segredos. O cliente confidencial usa `client_secret_basic`.

```sh
export OIDC_ISSUER=http://127.0.0.1:8080/realms/lab
export OIDC_CLIENT_ID=web
export OIDC_API_AUDIENCE=api
export OIDC_REDIRECT_URI=http://127.0.0.1:4567/auth/callback
export OIDC_ALLOW_HTTP_LOOPBACK=1
export OIDC_SESSION_TTL=900
cargo run --locked --manifest-path auth/Cargo.toml --example login -- 4567
```

1. Abra [o login local](http://127.0.0.1:4567/auth/login) e entre com uma conta de teste do realm. O navegador deve chegar a `/me`.
2. Para a API, crie o cliente `api` e seu papel `admin`. Configure o cliente que solicita o access token para incluir `api` na audiência, o papel concedido em `resource_access.api.roles` e o escopo `reports:read`. O teste [keycloak.py](tests/keycloak.py) mostra o mapeamento completo para uma conta de serviço.
3. Envie um access token dessa conta em `Authorization: Bearer`. O aplicativo de exemplo nunca expõe os tokens da sessão. Para testar sem cadastrar contas manualmente, use o alvo `auth-keycloak` abaixo.

```sh
curl -i http://127.0.0.1:4567/api/admin
curl -i -H "Authorization: Bearer $ACCESS_TOKEN" http://127.0.0.1:4567/api/admin
```

A primeira chamada deve retornar 401. A segunda usa a variável `ACCESS_TOKEN` do seu ambiente local. Com as duas permissões ela retorna 200. Sem uma delas, retorna 403.

## Testes

O módulo requer Rust 1.88 ou superior. Na primeira compilação, o Cargo baixa as dependências fixadas em [Cargo.lock](Cargo.lock). A suíte com provedor simulado requer Python 3 em ambiente POSIX e `cryptography`. Ela cria as chaves em memória e testa o fluxo HTTP inteiro, inclusive parâmetros duplicados, adulteração de assinatura, troca de audiência, repetição de callback, sessão expirada e permissões insuficientes.

```sh
python3 -m venv .venv
. .venv/bin/activate
python3 -m pip install cryptography==50.0.0
make auth-test auth-lint
```

Para testar contra o servidor real, use uma [distribuição oficial do Keycloak](https://www.keycloak.org/downloads) descompactada e limpa, com Java 21. O teste copia a distribuição para um diretório temporário, inicia o servidor em loopback, importa um realm descartável, gera credenciais aleatórias e encerra os dois processos ao final. Aponte para uma distribuição nova, sem configuração de banco externo ou provedores personalizados.

```sh
make auth-keycloak KEYCLOAK_HOME=/caminho/keycloak-26.8.3
```

## Limites e decisões

- O emissor, a audiência da API e o redirecionamento são fixos. O cliente web e a audiência da API devem ser distintos. Discovery, autorização, JWKS e troca do código usam a mesma origem do emissor. As chamadas do servidor têm limite de 5 segundos, 1 MiB por resposta e redirecionamentos desativados.
- HTTPS é o padrão. A opção `OIDC_ALLOW_HTTP_LOOPBACK=1` aceita HTTP apenas com IP literal de loopback. O servidor de demonstração escuta em `127.0.0.1` sem TLS. Para testar o callback HTTPS, use um proxy TLS local e cadastre o endereço público exato. Evite registrar a query do callback, cookies ou tokens.
- O ID token passa pela biblioteca `openidconnect`, com RS256, assinatura, emissor, cliente, expiração, nonce, horário de emissão e conferência de `azp` e `at_hash` quando presentes. Tokens recebidos na troca do código são descartados depois da validação.
- A API usa `jsonwebtoken` com RS256 e chaves RSA de no mínimo 2048 bits. Exige `kid`, `iss`, `aud`, `sub` e `exp`, confere `nbf` e `iat` quando presentes e aceita o cabeçalho `at+jwt` ou o perfil Keycloak com `typ: Bearer` no payload. Marcadores conflitantes, tokens vinculados por `cnf`, ID tokens, refresh tokens e tokens opacos são recusados pela API.
- O cache de metadados e chaves é renovado sob demanda após cinco minutos. Durante uma rotação, uma chave nova pode ser recusada até a próxima atualização. Se a atualização falhar, a operação dependente devolve 503.
- Cookies opacos com `HttpOnly`, `SameSite=Lax` e `Path=/`. Em HTTPS recebem `Secure` e prefixo `__Host-`. Operações de escrita via sessão exigem `Origin` igual à origem do callback. Respostas autenticadas e do fluxo de login usam `no-store`.
- Até 2.048 fluxos e 2.048 sessões por processo em memória. O fluxo dura cinco minutos. A sessão dura até o menor valor entre o tempo restante do ID token e `OIDC_SESSION_TTL` (padrão de 900 segundos, intervalo de 1 a 86400). Reiniciar o processo encerra as sessões.
- O logout é local. Não há renovação de token, revogação remota, logout global, introspecção ou armazenamento compartilhado. O servidor e as chamadas ao provedor são síncronos. Este projeto é experimental.

Referências técnicas incluem [OpenID Connect Core](https://openid.net/specs/openid-connect-core-1_0.html), [RFC 9700](https://www.rfc-editor.org/rfc/rfc9700), [RFC 8725](https://www.rfc-editor.org/rfc/rfc8725), [openidconnect](https://docs.rs/openidconnect/) e [jsonwebtoken](https://docs.rs/jsonwebtoken/).
