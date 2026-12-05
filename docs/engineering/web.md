# Site público (GitHub Pages) — PodStack

> **URL:** https://marcos2872.github.io/podstack/
> **Fonte:** [`../web/`](../../web) — 1 landing page (`index.html`) + 16 páginas de documentação
> + CSS/JS/SVG + `_data/`, com o chrome gerado por
> [`../scripts/web_build.py`](../../scripts/web_build.py) e commitado. O Pages publica o HTML estático.
> **Workflow:** [`.github/workflows/pages.yml`](../../.github/workflows/pages.yml)

O site é a vitrine pública do PodStack. A raiz (`index.html`) é a **landing page**: apresenta o
produto, oferece o download do RPM/DEB da última release e leva à documentação. As 16 páginas de
documentação (containers, images, volumes, networks, pods, compose, builds, machines, kubernetes,
domains, settings, CLI, troubleshooting, instalação, onboarding e visão geral) ficam abaixo de
`docs.html`. O HTML/CSS/JS é estático e sem dependências externas (sem CDN, sem fontes remotas, sem
backend); o gerador local/CI injeta topbar, sidebar, TOC, pager e o índice de busca nas páginas de
documentação, e o resultado é commitado em `web/`.


---

## 1. Estrutura de `web/`

```
web/
├── _data/
│   ├── nav.json          # árvore: grupos, páginas, ícones, ordem e estados
│   └── site.json         # versão, URL do GitHub, URL pública, licença, landing e docs
├── index.html            # landing page (escrita à mão, fora do gerador)
├── docs.html             # visão geral e entrada da documentação (gerado)
├── install.html          # instalação (gerado)
├── onboarding.html       # 7 telas do setup (gerado)
├── containers.html       # + images, volumes, networks, pods (gerados)
├── compose.html          # + builds (gerados)
├── machines.html         # + kubernetes, domains (gerados)
├── settings.html         # + cli, troubleshooting (gerados)
├── sitemap.xml           # gerado: landing + páginas publicadas
└── assets/
    ├── style.css         # tokens de tema (claro/escuro) e componentes
    ├── landing.css       # layout da landing page
    ├── landing.js        # resolve a última release (RPM/DEB) no GitHub
    ├── docs-next.css     # shell de 3 colunas, sidebar, TOC, permalinks e onboarding
    ├── app.js            # tema, busca, copiar código
    ├── docs-next.js      # drawer com foco preso, accordion, permalinks e scrollspy
    ├── search-index.js   # gerado a partir de nav.json + headings
    ├── favicon-32.png    # fallback PNG do favicon SVG
    ├── apple-touch-icon.png
    ├── img/setup/        # 7 capturas WebP do SetupWindow
    ├── img/app/          # capturas da GUI usadas na landing (containers, machines, compose, images)
    └── podstack-capsule.svg

scripts/web_build.py      # gera o chrome, o pager e o índice de busca
```

Regras que o site já cumpre e que **não devem ser quebradas**:

| Regra | Por quê |
|---|---|
| Todos os links e assets são **relativos** (`cli.html`, `assets/style.css`) | O site é servido em subpath (`/podstack/`), não na raiz do domínio. Caminhos absolutos (`/assets/...`) quebrariam. |
| Sem `<base>` | `app.js` resolve a página atual por `location.pathname`; a lógica já trata o caso vazio (`/podstack/` → `index.html`). |
| HTML gerado e commitado | O Pages publica `web/` estático; `scripts/web_build.py` roda local/CI e `--check` impede divergência. Sem `node_modules`, sem CDN, sem fontes remotas. |
| A landing **não** é gerada | `site.json` marca `landing: index.html`; ela fica fora de `nav.json`, então o gerador não injeta topbar/sidebar/TOC (e `--pages index.html` imprime `skip`). Links e âncoras dela continuam validados por `validate_site`. |
| `nav.json` é a fonte da árvore | Sidebar, pager e índice de busca saem do mesmo arquivo; não edite a navegação à mão nas 16 páginas. |
| Head/SEO é gerado | `canonical`, Open Graph/Twitter, `theme-color`, ícones e `sitemap.xml` saem de `site.json.url` + páginas; o bloco `dx:meta` das docs não deve ser editado à mão. |
| Sem backend | Não há `<form>` nem endpoint próprio. O único `fetch` do site é o de `assets/landing.js`, que lê a release pública no GitHub para apontar os botões de download. |

### 1.1 Landing page e downloads

A landing é a única página escrita à mão e tem CSS/JS próprios:

| Arquivo | Papel |
|---|---|
| `web/index.html` | Hero com captura real da GUI, lista de recursos (`lp-ledger`), duas seções alternadas com captura + bullets, como funciona, download e rodapé (GitHub, licença e aviso de desenvolvimento). |
| `web/assets/landing.css` | Layout da landing sobre os tokens de `style.css` (tema claro/escuro, responsivo em 1280/768/390 px). |
| `web/assets/img/app/*.webp` | Capturas da janela real (Containers, Machines, Compose, Images) em 1277 px de largura. |
| `web/assets/landing.js` | Resolve a última release e reescreve os `href` para o `.rpm`/`.deb` exatos. |

Detalhes do download:

- Os `href` do HTML apontam para `https://github.com/marcos2872/podstack/releases/latest`
  (fallback que sempre funciona).
- `landing.js` consulta `api.github.com/repos/marcos2872/podstack/releases/latest`, escolhe o
  primeiro asset `.rpm` e `.deb` (ignorando `debuginfo`/`debugsource`), troca os `href` e o texto
  dos nomes de arquivo, e também atualiza `[data-latest-version]`.
- A resposta fica em `sessionStorage` por 10 minutos. Se a API falhar (offline ou rate limit de
  60 req/h por IP), o site continua no fallback, sem erro visível.
- Os comandos de instalação usam continuação de linha (`\`) para caber na coluna do card sem
  rolagem horizontal; o texto copiado continua sendo um comando de shell válido.

### 1.2 Metadados, social e sitemap

| Item | Onde | Regra |
|---|---|---|
| `canonical` | landing (manual) + docs (gerado) | Sempre absoluto, a partir de `site.json.url`; a landing usa a raiz. |
| Open Graph/Twitter | landing + docs | `og:image`/`twitter:image` absolutos (consumidores não resolvem caminho relativo), `og:url`/`og:title`/`og:description` por página, `og:locale=pt_BR`. |
| `theme-color` | landing + docs | Dois valores com `media`: `#f7f8fb` (claro) e `#0b0d12` (escuro), espelhando `--bg` de `style.css`. |
| Ícones | landing + docs | SVG da cápsula + `favicon-32.png` (fallback) + `apple-touch-icon.png` (256 px). |
| JSON-LD | landing | `SoftwareApplication` com categoria, OS, licença, oferta gratuita, screenshot e `sameAs` do GitHub. |
| `sitemap.xml` | gerado | Landing + todas as páginas publicadas; `scripts/web_build.py --check` falha se estiver desatualizado. |

O bloco `<!-- dx:meta:start --> … <!-- dx:meta:end -->` é propriedade do gerador; edite o
gerador (não o HTML) para mudar metadados das docs.

### 1.3 Regras visuais

O visual da landing e das docs segue estas decisões; mudar uma delas é mudar o contrato.

| Regra | Por quê |
|---|---|
| **Sem kicker/eyebrow** acima de heading | O heading carrega o peso; a linha em caixa alta atrás dele é ruído e o padrão mais batido de landing gerada. |
| **Uma ação primária por viewport** | No hero, `Baixar RPM` é primário e `Baixar DEB` é secundário; o `Baixar` do topo é secundário e ancora em `#download`. |
| **Lista de recursos em `lp-ledger`, não em cards** | Seis caixas iguais de ícone+título+texto viram um grid de cards genérico; a lista com fio e coluna de rótulo lê como ficha técnica e deixa as capturas reais carregarem a prova. |
| **Passos numerados só onde há sequência** | `Como funciona` é um fluxo 1→2→3 real; o número é texto pequeno no topo da coluna, sem badge circular. |
| **Sem cartão em volta dos princípios** | Três colunas separadas por um fio no topo, sem borda tracejada (tracejado lê como placeholder). |
| **Medida de leitura de 72ch nas docs** | A coluna tem 900 px, mas texto corrido para em `72ch`; tabelas, código e capturas seguem na largura cheia. |
| **Rótulo de grupo da sidebar em caixa de frase** | `Começar`, `Engine`, `Compose e builds` vêm do `nav.json`; a caixa alta com tracking era só CSS. Cabeçalho de tabela continua em caixa alta. |
| **Piso de 11 px para texto funcional** | Inclui o chip `Linux`/`DOCS` do topo; abaixo disso a legibilidade cai em telas pequenas. |
| **Acento `#5b5ee8` com texto branco** | 4.99:1 nos dois temas. É o mesmo valor do `indigo500` do app, para site e GUI falarem a mesma língua. |
| **Profundidade com sombra neutra** | Sombra colorida (halo índigo) em fundo escuro é decoração, não elevação. |
| **Fontes do sistema, sem webfont** | O site não baixa nada de terceiros (§1); a personalidade vem de peso, escala e tracking (–0.02 a –0.04em). |

---

### 1.4 Interações e acessibilidade

- **Drawer mobile (docs):** `Escape` fecha, `aria-expanded` acompanha o estado, o `<main>`
  recebe `inert` enquanto o menu está aberto, o foco fica preso entre o toggle e a sidebar
  (`Tab`/`Shift+Tab` dão a volta) e volta ao toggle ao fechar por overlay/`Escape`.
- **Permalinks:** todo `h2`/`h3` com `id` ganha um `#` acessível que aparece no hover/foco;
  o `#` é removido dos resultados da busca local.
- **Busca:** `/` e `Ctrl/Cmd+K` focam o campo; setas percorrem os resultados, `Enter` abre,
  `Escape` fecha. O `kbd` do topbar mostra `/`.
- **Copiar código:** todo `pre` vira um bloco com botão; falha de clipboard cai no
  `execCommand` e o estado "Copiado!" é temporário.
- **Sem animação agressiva:** `prefers-reduced-motion` desliga transições; cores e foco usam
  os tokens de `style.css`/`docs-next.css`; links e botões têm `:focus-visible`.

---

## 2. Publicação

O deploy usa **GitHub Actions** (`actions/configure-pages` + `upload-pages-artifact` +
`deploy-pages`), com o artefato apontando para a pasta `web`.

| Item | Valor |
|---|---|
| Workflow | `.github/workflows/pages.yml` |
| Artefato | `web/` empacotado como `github-pages` |
| Environment | `github-pages` (criado automaticamente no primeiro deploy) |
| Permissões | `contents: read`, `pages: write`, `id-token: write` |
| Concorrência | `group: pages`, `cancel-in-progress: false` (um deploy por vez, sem abortar o atual) |
| Runner | `ubuntu-latest` |
| Duração | ~20–40 s (checkout + tar + deploy) |

### 2.1 Por que não "Deploy from a branch"

A opção *Settings → Pages → Source: Deploy from a branch* só aceita a **raiz** do repositório
ou a pasta **`/docs`**. Este projeto usa `/docs` para a especificação SDD em Markdown, então
publicar por branch serviria arquivos errados. **A fonte precisa ser "GitHub Actions"**, que
aceita qualquer diretório.

### 2.2 Habilitação (uma vez por repositório)

Settings → Pages → **Build and deployment → Source: GitHub Actions**.

Equivalente por CLI:

```bash
gh api -X POST repos/marcos2872/podstack/pages -f build_type=workflow
gh api repos/marcos2872/podstack/pages --jq '{url: .html_url, build_type, status}'
```

Sem esse passo, o job `deploy` falha com `Get Pages site failed` / `Not Found`.

---

## 3. Gatilhos

| Gatilho | Quando roda | Uso |
|---|---|---|
| `push` em `main` com mudança em `web/**` ou no próprio workflow | Automático | Publicação normal após merge. |
| `push` de tag `web-*` | Automático | Marco versionado do site; permite republicar/auditar um estado exato. |
| `workflow_dispatch` | Manual | Republicar sem commit nem tag nova. |

> **Filtros de path não são avaliados em pushes de tag.** Por isso uma tag `web-*` publica
> mesmo que o commit tagueado não altere `web/` — o que é o comportamento desejado para
> um marco de deploy.

### 3.1 Publicar manualmente

Interface: **Actions → Pages → Run workflow** (permite escolher branch ou tag no campo
*Use workflow from*).

CLI:

```bash
gh workflow run pages.yml --ref main
gh run watch "$(gh run list --workflow=pages.yml --limit=1 --json databaseId --jq '.[0].databaseId')"
```

Nada é commitado e nenhuma tag é criada — o site é apenas reenviado a partir do ref escolhido.

### 3.2 Versionar o site com tag

Convenção: **`web-<AAAA>.<MM>`** (ex.: `web-2026.11`); se houver mais de um marco no mês,
acrescente um sufixo (`web-2026.11.2`).

```bash
git tag web-2026.11                       # marca o commit atual
git push origin web-2026.11               # dispara o deploy
git ls-remote --tags origin 'web-*'       # conferir tags publicadas
```

A tag é um marcador imutável: **não mova nem reaproveite** (mover exigiria force-push de tag).
Para um novo estado, crie a próxima tag.

### 3.3 Rollback para uma versão anterior

1. Identifique a tag do estado bom: `git tag -l 'web-*' --sort=-creatordate`.
2. **Actions → Pages → Run workflow → Use workflow from: `web-2026.10`** (ou
   `gh workflow run pages.yml --ref web-2026.10`).
3. Confirme que a URL pública voltou ao estado esperado.

O rollback republica o conteúdo da tag **sem** mexer na branch `main`: o código continua
no estado atual e só o site é revertido. Requisito: a tag escolhida precisa conter o
próprio `.github/workflows/pages.yml` (ou seja, ser posterior à criação deste workflow).

---

## 4. Sem Jekyll, sem `.nojekyll`

O deploy por Actions **não** executa o Jekyll: o artefato é servido como está. Não há
arquivos com prefixo `_` em `web/`, portanto nada seria processado de qualquer forma.
`.nojekyll` é desnecessário — e, na prática, `upload-pages-artifact` **exclui dotfiles**
por padrão (`include-hidden-files: false`), então esse arquivo nem entraria no artefato.

---

## 5. Validação local

Servir o diretório e testar sob um subpath, que é como o Pages entrega:

```bash
python3 -m http.server -d web 8080
# http://localhost:8080/            (equivale a /podstack/)
```

Checklist antes de publicar:

- [ ] Rodar `python3 scripts/web_build.py --check` (HTML, `search-index.js` e `sitemap.xml` em dia).
- [ ] Conferir em `web/docs.html` que `canonical`, `og:url`, `og:image` e `twitter:image` são absolutos
      e que `theme-color` tem as variantes clara/escura.
- [ ] Abrir a landing e conferir que os botões de RPM/DEB apontam para o asset da última release;
      simular a falha da API (bloqueio de rede no DevTools) e confirmar o fallback para `/releases/latest`.
- [ ] Abrir todas as páginas de docs pelo menu e conferir navegação/âncoras.
- [ ] Testar a busca (`app.js`) em pelo menos duas páginas; buscar `Instalação` e `Onboarding` e conferir as subseções.
      Testar `/` e `Ctrl/Cmd+K`, setas, `Enter` e `Escape`.
- [ ] Em viewport ≤ 1023 px, abrir o drawer: `Tab`/`Shift+Tab` devem circular só entre toggle/sidebar,
      o conteúdo atrás deve ficar inerte, `Escape`/overlay fecham e devolvem o foco ao toggle.
- [ ] Passar o mouse e o teclado por um `h2`/`h3`: o permalink `#` aparece no hover/foco e copia a âncora.
- [ ] Conferir que `web/sitemap.xml` lista a landing e todas as 16 páginas com URL absoluta.
- [ ] Conferir as 7 capturas em `web/assets/img/setup/`, as da landing em `web/assets/img/app/` e o link de abrir em tamanho real.
- [ ] Conferir tema claro/escuro e layout em 1280 px e 390 px de largura.
- [ ] Verificar que nenhum link relativo ficou quebrado:

```bash
for f in web/*.html; do
  grep -ohE 'href="[^"#:]+\.html' "$f" | sed 's/href="//' | sort -u |
    while read -r l; do [ -f "web/$l" ] || echo "quebrado: $f -> $l"; done
done
```

- [ ] Nenhum `console.log` de depuração em `web/assets/app.js` nem em `web/assets/landing.js`.

---

## 6. Limitações conhecidas

| Item | Situação |
|---|---|
| `web/404.html` | Não existe. Um caminho inválido exibe o **404 genérico do GitHub**. Se o site precisar de 404 com a identidade visual, adicione `web/404.html` (o Pages o usa automaticamente). |
| Domínio próprio | Não configurado. A URL é `marcos2872.github.io/podstack/`. Um domínio exige DNS (CNAME/A) e o arquivo `CNAME` no artefato, além de habilitar *Custom domain* nas settings. |
| Links para o GitHub | Instalação e licença apontam para `github.com/marcos2872/podstack` (`docs/user/install.md`, `LICENSE`). Dependem de o caminho existir em `main`. |
| Limites do Pages | 1 GB de site, ~100 GB/mês de banda, ~10 builds/hora. Irrelevantes para o tamanho atual (menos de 1 MB). |
| Validação no CI | O `--check` valida links/âncoras internas e o índice de busca. A validação visual, o contraste e o Lighthouse continuam manuais. |
| Fontes | Só fontes do sistema (nenhuma webfont baixada). A escala, os pesos e o tracking fazem o trabalho tipográfico; self-hospedar uma fonte é uma mudança de contrato (§1.3). |
| `theme-color` | Duas variantes por `prefers-color-scheme`; alternar o tema pelo botão não reescreve a meta tag, então a barra do navegador pode manter a cor do tema do sistema. |
| API de releases | `landing.js` consulta a API pública do GitHub sem token (limite de 60 req/h por IP). Em caso de falha o botão fica em `/releases/latest`; não há erro para o usuário. |
| Capturas da GUI | As imagens de `web/assets/img/app/` foram capturadas em uma sessão real (containers `podstack-fixture-*` e duas machines). Ao mudar a UI, recapture e regenere os WebP. |
| Capturas do onboarding | Foram feitas em ambiente isolado; estados de checks (socket/systemd) variam por host. |

---

## 7. Troubleshooting

| Sintoma | Causa provável | Correção |
|---|---|---|
| `Get Pages site failed` / `Not Found` no job | Pages não habilitado, ou fonte ainda em "Deploy from a branch" | §2.2 — Source = **GitHub Actions**. |
| Workflow não aparece na aba Actions | `pages.yml` não está na branch default (`main`) | Mergear em `main`; gatilhos por tag/path só existem depois disso. |
| Tag pushed mas nenhum deploy | Tag sem `web-` no nome, ou commit da tag anterior ao workflow | Usar `web-*` e taguear um commit que contenha `pages.yml`. |
| `Resource not accessible by integration` | `permissions` incompletas | Exigir `pages: write` e `id-token: write` (§2). |
| Site no ar mas CSS/JS não carregam | Caminho absoluto (`/assets/...`) ou `<base>` indevido | Usar caminhos relativos (§1). |
| Deploy verde, conteúdo antigo | Cache do CDN do Pages (minutos) | Aguardar e recarregar com cache limpo; conferir `page_url` no job. |

---

## 8. Arquivos relacionados

- [`../web/`](../../web) — fonte do site.
- [`../web/index.html`](../../web/index.html) — landing page (escrita à mão).
- [`../web/_data/nav.json`](../../web/_data/nav.json) — árvore da navegação.
- [`../web/_data/site.json`](../../web/_data/site.json) — versão, GitHub, licença, landing e entrada de docs.
- [`../web/assets/landing.js`](../../web/assets/landing.js) — resolução da última release (RPM/DEB).
- [`../scripts/web_build.py`](../../scripts/web_build.py) — gerador do chrome, pager e busca.
- [`../.github/workflows/pages.yml`](../../.github/workflows/pages.yml) — pipeline de publicação.
- [`packaging.md`](packaging.md) — empacotamento de binários (RPM/DEB/Flatpak), que é independente do site.
- [`branding.md`](branding.md) — paleta, marca e assets usados pelo site.
- A publicação do site não pertence a nenhum marco M0–M8.
