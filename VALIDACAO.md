# Como verificar o Rattlesnake

[English](VALIDATION.md) · **Português (Brasil)**

A versão 0.3.0 foi testada em Linux x86-64. A referência da linguagem é o [commit 3237c14 do Rattle](https://github.com/anthropics/rattle/tree/3237c1496bb7566637d2bacf51c67d8c984d4e56). Consulte o [guia da linguagem](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/GUIDE.md) e [as instruções de compilação](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/README.md).

| Etapa | Resultado na preparação da versão |
| --- | --- |
| `make test` com Rust 1.100.1 e Python 3 | 36 testes unitários e 37 requisições HTTP em loopback passaram pelo adaptador do Cargo. |
| `make lint` | Clippy sem avisos e formatação dos fontes compartilhados conferida. |
| `make auth-test` | 10 testes unitários e a suíte HTTP com emissor OIDC simulado e chaves temporárias passaram. |
| `make auth-lint` | Formatação e Clippy do módulo opcional, incluindo o exemplo de login, passaram. |
| `make auth-keycloak` | Login, PKCE, sessão, logout local e autorização de uma conta de serviço passaram com Keycloak 26.8.3 e Java 21. |
| `make specs` | AnTT aceitou as 5 definições e os 10 lemas da especificação matemática, sem lacunas. |
| `make syntax` | A gramática de referência aceitou os 11 arquivos e os 127 corpos de função. Cinco controles exercitaram aceitação e rejeição. |
| `make plan` com Bazel 9.3.1 | O Bazel resolveu os quatro alvos e suas dependências com `--nobuild`. |
| `make native` | Passou na revisão `b765010` em Ubuntu WSL x86-64 com Bazel 9.3.1. As etapas 4 e 5 do bootstrap foram idênticas. Passaram os 41 testes nativos e as 121 conexões HTTP. |

Também testamos a versão otimizada do núcleo e da demonstração básica. Os testes HTTP incluem ETag, filtros por caminho, override de método, cabeçalhos, requisição fragmentada, nomes acentuados, eco de 1 MiB, comprimento duplicado, corpo incompleto, limites de cabeçalho, erros de método e ausência de corpo em HEAD. Para rodá-los contra um binário específico, execute `python3 tests/http.py CAMINHO_DO_BINARIO`.

## Login e autorização

Consulte o [guia de testes](auth/README.pt-BR.md#testes) para instalar as dependências e reproduzir a integração. O emissor simulado permite controlar erros de assinatura, expiração, nonce, emissor, audiência e parâmetros repetidos. O teste com o Keycloak usa um realm descartável em loopback. Exercita o formulário de login com um cliente confidencial e obtém JWTs de uma conta de serviço. Com o papel de cliente `admin`, o endpoint `/api/admin` devolveu 403 sem o escopo `reports:read` e 200 com ele.

Os testes usam o adaptador Rust e um cliente HTTP de teste. Eles não cobrem TLS em um proxy, SSO entre aplicações, múltiplas réplicas ou uma implantação de produção. O módulo `auth/` tem seu próprio Cargo.lock e fica fora dos alvos nativos e das verificações AnTT.

## Especificação e sintaxe com AnTT

Mantenha `rattle` e `rattlesnake` lado a lado. Se ainda não tiver o primeiro repositório, parta da raiz do Rattlesnake e execute os comandos abaixo.

```sh
git clone https://github.com/anthropics/rattle.git ../rattle
git -C ../rattle checkout --detach 3237c1496bb7566637d2bacf51c67d8c984d4e56
(cd ../rattle/antt && cargo build --release --locked -p antt)
make specs
```

O alvo de sintaxe também usa Pygments para delimitar os corpos de função antes de invocar `Grammar.file` e `Grammar.body` do Rattle. Esse extrator foi escrito para os fontes do projeto e pressupõe que cada cláusula `ensures` ocupe uma linha.

```sh
python3 -m venv .venv
. .venv/bin/activate
python3 -m pip install Pygments==2.21.0
make syntax
```

[policy/specs/Lib.antt](policy/specs/Lib.antt) modela a faixa de status, os bytes permitidos em valores de cabeçalho, a supressão do corpo, a decisão de retorno 304 e o acúmulo decimal limitado. [policy/src/lib.rt](policy/src/lib.rt) declara contratos que ligam essas decisões ao código executável. As duas verificações acima examinam a matemática e a sintaxe separadamente. A compilação nativa verifica contratos, tipos, empréstimos e expansão de macros. A verificação de sintaxe em `b765010` cobriu 11 arquivos e 138 corpos de função.

## Compilador Rattle e Bazel

O [projeto original](https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/README.md#building-from-source) indica Linux x86-64 com AVX2, rustup, GCC, Bash, utilitários GNU, acesso à rede e Bazelisk instalado como `bazel`. Estima de quatro a seis horas em 12 núcleos com 32 GiB de RAM para o bootstrap. O ambiente usado para esta versão dispunha de cerca de 10 GiB.

```sh
make plan
(cd ../rattle/antt && rustup target add x86_64-unknown-linux-musl)
(cd ../rattle/rattle && ./bootstrap.sh)
make native
bazel run //demo:demo -- 4567
```

Se o compilador já existir em `../rattle/rattle/build/rattle`, pule o bootstrap. Para avaliar primeiro apenas o núcleo com contratos, use `bazel build //policy:snake_policy`. O build nativo mantém as provas habilitadas. Se surgirem obrigações em aberto, o comando falhará e mostrará os pontos a tratar.
