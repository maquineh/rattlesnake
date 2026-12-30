# Rattlesnake

[English](README.md) · **Português (Brasil)**

Microframework HTTP experimental em [Rattle](https://github.com/anthropics/rattle), inspirado no [Sinatra](https://github.com/sinatra/sinatra). Cada rota combina um verbo, um caminho e uma função. O servidor local usa TCP da biblioteca padrão.

```rust
#![dialect(Rust)]

use rattlesnake::{App, text};

fn main() {
    let mut app = App::new();
    app.get("/ola/:nome", |req| {
        let nome = req.param("nome").unwrap_or("mundo");
        text(format!("Olá, {}!", nome))
    });
    app.run(4567).expect("Falha ao iniciar o servidor");
}
```

## Rode a demonstração

A forma mais rápida de testar o projeto usa o Cargo com Rust 1.85 ou superior. O núcleo e a demonstração básica usam somente a biblioteca padrão. O módulo de autenticação é opcional e tem seu próprio manifesto. Os caminhos abaixo partem da raiz deste repositório.

```sh
cargo run --locked --offline
```

Em outro terminal, envie as requisições abaixo. O primeiro comando devolve `Olá, Raphael!`.

```sh
curl -i http://127.0.0.1:4567/ola/Raphael
curl -i 'http://127.0.0.1:4567/busca?q=Rattle+HTTP'
curl -i --data-binary 'Mensagem de teste' http://127.0.0.1:4567/echo
curl -i -X OPTIONS http://127.0.0.1:4567/health
```

Para escolher outra porta, use `cargo run -- 8080`. O valor `0` solicita uma porta livre ao sistema. A primeira linha impressa mostra o endereço. Encerre com Ctrl+C.

O código da aplicação fica em [demo/src/main.rt](demo/src/main.rt). Altere as rotas ali e reinicie o processo. O Cargo usa [um adaptador de desenvolvimento](compat/build.rs) que copia os fontes para a pasta de compilação e retira as anotações específicas do Rattle. Os corpos das funções são compartilhados. Essa execução usa a biblioteca padrão de Rust e não verifica contratos.

## Defina uma rota

```rust
app.get("/pedidos/:id", |req| {
    let id = req.param("id").unwrap_or("");
    let modo = req.query("modo").unwrap_or("resumo");
    text(format!("Pedido {} em modo {}", id, modo))
});
```

| Recurso | Comportamento |
| --- | --- |
| Registro | `get`, `post`, `put`, `patch`, `delete`, `head`, `options` e `route` para outros verbos. Use funções ou closures sem captura. |
| Ordem | A primeira rota compatível vence. Registre `/usuarios/me` antes de `/usuarios/:id` se quiser priorizá-la. A barra final conta. |
| Caminho | `:id` captura um segmento não vazio. `*resto` captura a parte final, inclusive barras internas. O cadastro rejeita nomes vazios ou repetidos e curingas fora do fim. |
| Parâmetros | `req.param("id")` e `req.query("id")` são independentes. A primeira ocorrência da query vence. A decodificação é única e `+` vira espaço apenas na query. |
| Dados | `method()`, `path()`, `header("X-Id")`, `bytes()` e `body()`. O caminho mantém a codificação original, sem a query. O corpo textual retorna `None` para UTF-8 inválido. |
| Resposta | `text`, `html` e `json` aceitam texto. Use `.with_status(201)`. `json` recebe JSON já serializado. `json_string` codifica uma string com aspas e escapes. `html` não escapa valores. |
| Protocolo | `HEAD` usa a rota explícita ou reaproveita `GET`. `OPTIONS` automático responde com `204` e `Allow`. Uma rota ausente gera `404`, um verbo incompatível gera `405` com `Allow`. |
| Teste local | `app.handle("GET", "/ola/Ana")` despacha sem abrir socket. Para um corpo, use `Request::new(...)`, `with_body(...)` e `app.dispatch(req)`. A supressão de conteúdo em `HEAD` ocorre no transporte. |

Os filtros recebem os parâmetros já resolvidos. Um filtro `before` pode encerrar o processamento com `Some(resposta)`. Os filtros `after` rodam na ordem de registro, inclusive em interrupções, 404 e 405. Erros de leitura e de formato que impedem a criação da requisição são tratados antes dos filtros.

```rust
app.before(|req| {
    if req.path() == "/manutencao" {
        return Some(text("Em manutenção").with_status(503));
    }
    None
});
app.after(|_, res| {
    res.set_header("X-Framework", "Rattlesnake");
});
app.not_found(|_| text("Rota inexistente"));
```

## Middlewares e filtros

A primeira camada registrada recebe a requisição primeiro e trata a resposta por último. Os middlewares são opcionais. Este exemplo usa os quatro que acompanham a biblioteca.

```rust
use rattlesnake::{App, middleware, text};

let mut app = App::new();
app.use_middleware(middleware::logger);
app.use_middleware(middleware::runtime);
app.use_middleware(middleware::security_headers);
app.use_middleware(middleware::method_override);
app.before_on("/itens/:id", |req| {
    if req.param("id") == Some("0") {
        return Some(text("ID inválido").with_status(422));
    }
    None
});
app.after_on("/itens/:id", |_, res| {
    res.set_header("X-Item-Filter", "yes");
});
```

| Camada | Efeito |
| --- | --- |
| `logger` | Escreve em stderr o método efetivo, o padrão da rota, o status e o tempo. Usa `-` quando não há rota e omite os valores da URL, do corpo e dos cabeçalhos. |
| `runtime` | Preenche `X-Runtime` em segundos, com seis casas decimais, caso a aplicação não o tenha definido. |
| `security_headers` | Adiciona `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY` e `Referrer-Policy: no-referrer` onde ainda não houver valor. |
| `method_override` | Aceita POST com um seletor, pelo cabeçalho `X-HTTP-Method-Override` ou pelo campo `_method` em formulário URL-encoded. Permite PUT, PATCH e DELETE. Duplicidade, conflito e valor inválido geram 400. Query e JSON não escolhem o verbo. |

Os filtros por caminho usam a mesma gramática das rotas. Dentro do filtro, um parâmetro do padrão local tem prioridade sobre o de mesmo nome da rota. A captura local é descartada ao sair do filtro. As regras de autorização baseadas em verbo devem examinar `req.method()` depois de `method_override`. O método de entrada permanece em `req.original_method()`.

Uma camada personalizada pode guardar dados na requisição, passar o controle uma vez com `next.run(req)` e alterar a resposta. Se devolver uma resposta diretamente, apenas as camadas externas já iniciadas participam da volta. Os filtros do roteador só executam se a cadeia chegar ao roteamento.

```rust
app.use_middleware(|req, next| {
    req.set_local("origem", "web");
    let mut res = next.run(req);
    res.set_header("X-Origem", req.local("origem").unwrap_or("desconhecida"));
    res
});
```

### Teste cache e formulário na demonstração

```sh
curl -i -H 'If-None-Match: "sobre-v1"' http://127.0.0.1:4567/sobre
curl -i -d '_method=DELETE' http://127.0.0.1:4567/itens/42
curl -i http://127.0.0.1:4567/itens/0
```

O primeiro exemplo retorna 304 sem corpo. O segundo devolve o texto `DELETE 42` sem excluir dados. O último produz 422 e mantém o cabeçalho do filtro de saída.

A expressão `html(conteudo).cache_control("public, max-age=60").etag(req, "sobre-v1")` usa uma tag definida pela aplicação. Troque a tag quando a representação mudar. A comparação de `If-None-Match` só converte respostas 200 de GET ou HEAD em 304. Esse helper não armazena conteúdo nem implementa pré-condições de escrita.

## Login OpenID Connect e autorização por JWT

A versão 0.3.0 acrescenta `app.use_layer` para middlewares com estado e o módulo opcional [rattlesnake-auth](auth/README.pt-BR.md). O núcleo continua em Rattle. O módulo de integração usa Rust pelo adaptador Cargo, com as bibliotecas `openidconnect` e `jsonwebtoken`.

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

Abra `/auth/login` para iniciar a sessão via Authorization Code com PKCE. O exemplo usa a sessão em `/me`. Para `/api/admin`, envie um access token Bearer com a audiência da API, o escopo `reports:read` e o papel `admin` desse cliente. O filtro devolve 401 se faltar um token válido e 403 se faltar uma permissão.

Veja o [exemplo executável](auth/examples/login.rs) e o [guia do Keycloak](auth/README.pt-BR.md) para configuração, testes isolados, limites das sessões e mapeamento de papéis.

## Testes

```sh
make test
make lint
```

O primeiro alvo usa Cargo e Python 3 em ambiente POSIX. Ele executa os testes unitários e inicia a demonstração em porta efêmera para os testes de rede. O segundo usa Clippy e rustfmt. Consulte [VALIDACAO.md](VALIDACAO.md) para reproduzir os testes com AnTT e o build nativo com Bazel.

Para testar a autenticação separadamente, use `make auth-test` e `make auth-lint` depois de instalar os [pré-requisitos](auth/README.pt-BR.md#testes).

## Alcance da versão 0.3.0

Use em laboratório com clientes de confiança. O projeto original classifica o Rattle como prévia de pesquisa sem auditoria de segurança e desaconselha uso em produção. A [compilação nativa](VALIDACAO.md) passou no Linux x86-64 via WSL.

O servidor escuta em `127.0.0.1`, envia uma resposta por conexão e usa quatro threads por padrão. Quando todas estão ocupadas, as próximas conexões aguardam. O protocolo implementado é um subconjunto de HTTP/1.0 e HTTP/1.1 com alvo iniciado em `/`, corpo delimitado por `Content-Length`, até 1 MiB de corpo, até 16 KiB de cabeçalhos incluindo a linha inicial, 100 campos e alvo de até 8 KiB. Os prazos de leitura da requisição e de escrita da resposta são de 5 segundos cada. Para alterá-los, use `app.run_with_timeouts(port, leitura, escrita)` com dois valores positivos de `std::time::Duration`. Cada prazo inclui cabeçalhos e corpo. O tempo de execução da rota fica fora desses prazos. Não há TLS, keep-alive, streaming, transferência chunked ou suporte a multipart. O exemplo de eco aceita texto UTF-8.

Este projeto é independente da Anthropic e do Sinatra.

## Configuração do servidor

Os métodos `run` e `run_with_timeouts` usam os limites padrão. Para personalizá-los, substitua a chamada a `app.run` pelo exemplo abaixo.

```rust
let config = rattlesnake::ServerConfig {
    workers: 8,
    per_minute: 300,
    ..Default::default()
};
app.run_with_config(4567, config).unwrap();
```

Escolha de 1 a 128 threads e uma cota positiva de conexões. O padrão é 120 por IP de origem TCP em cada janela fixa de 60 segundos. Clientes locais geralmente compartilham a cota. O servidor ignora cabeçalhos de encaminhamento e conta cada conexão aceita antes de ler a requisição, inclusive em caso de erro. Ao exceder a cota, devolve 429 sem corpo e com `Retry-After` em segundos. Após registrar 4096 IPs na janela, recusa novos endereços até a renovação.

As respostas HTTP, inclusive de erro, recebem por padrão `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer` e `Content-Security-Policy: frame-ancestors 'none'; base-uri 'self'; object-src 'none'`. Cada cabeçalho definido pela aplicação tem prioridade. Para permitir frames da mesma origem, ajuste tanto X-Frame-Options quanto a diretiva frame-ancestors.

## Licença

[MIT](LICENSE)
