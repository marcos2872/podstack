# 16c — Revisão VISUAL (por imagens) — núcleo A: Início, Containers e seleção/foco

> **Método.** Leitura direta, uma a uma, das capturas em `/tmp/uiux-shots.Hdx2ji/opt/` (`01-home.jpg`, `02-containers-overview.jpg`, `03-containers-logs.jpg`, `04-containers-stats.jpg`, `19-selecao-foco.jpg`) e de recortes ampliados do PNG original (1280×736) para medir geometria; cruzamento com `crates/podstack-gui/src` (arquivo:linha), `docs/port/05-design-system.md` §1, §3, §4, §5 e `/tmp/uiux-shots.Hdx2ji/index.md`. Sem edição de código, sem execução do app, sem ferramenta de contraste — **números de contraste não foram medidos**, só percepção visual. Tema escuro; janela 1280×736 (útil 1280×711); backend mock.
> **Marcação:** **[V]** = verificado visualmente (medido no PNG quando indicado); **[C]** = confirmado só no código; **[S]** = suspeita, não verificado.

### Capturas avaliadas (uma por vez, olho nu + recorte ampliado)

| Captura | Estado observado | Achados (sev.) |
|---|---|---|
| `01-home.jpg` | Início coberto pelo modal de first-run | 1 Média, 1 Baixa, 1 Nota (+ 2 Baixas de sidebar) |
| `02-containers-overview.jpg` | Containers + aba Visão geral, 1 linha selecionada | 2 Altas, 4 Médias, 4 Baixas, 1 Nota |
| `03-containers-logs.jpg` | Containers + aba Logs | 3 Médias, 1 Baixa, 1 Nota |
| `04-containers-stats.jpg` | Containers + aba Stats (4 StatCards) | 2 Altas, 3 Médias, 1 Baixa, 1 Nota |
| `19-selecao-foco.jpg` | 2 linhas selecionadas + foco de teclado em `caddy` | 1 Média, 1 Baixa |

Recortes ampliados usados para medir geometria (2×–6×): cabeçalho direito, cabeçalho de colunas + linhas da lista, topo e base do inspetor, status bar, rodapé/topo da sidebar, abas + toolbar de logs, linhas de log, abas e cards de Stats, ícone de copiar, linha de `Atualizar` do Stats.

---

## 1. Impressão geral

A direção "console de bancada" está reconhecível e em boa parte cumprida: grafite em camadas, indigo só em ação/seleção/foco, ciano no "em execução", mono em dados, nenhum gradiente/glow/hero, linhas de 36 px exatas (pitch medido de 36 px entre separadores em `02`) e status bar densa e legível.

O que quebra a leitura de "instrumento" está na **geometria fina** (cabeçalhos de tabela fora das colunas, valores de StatCard estourando o card, toolbar de logs espremida, 6ª aba invisível) e em **ruído de estado** (ações de linha sempre visíveis em glifos de texto, quadrados escuros de `Ghost` sobre a linha selecionada, barra skeleton residual). Sensação final: protótipo muito bom com ~1 passe de polimento de layout e estados pela frente.

---

## 2. Achados por captura

### 01 — Início

- **Média [V] — Dashboard coberto pelo modal de primeiro uso.** "Bem-vindo ao PodStack" está aberto sobre o Início, com scrim escurecendo cards, "Máquinas em execução", "Ações rápidas" e "Eventos recentes"; o `index.md` diz que o first-run foi dispensado por "Começar", mas o PNG registra o contrário. *Impacto:* metade da tela não pôde ser avaliada (contraste, alinhamento, densidade) e a evidência contradiz o índice. *Correção:* recapturar `01-home` após "Começar" e atualizar o índice; nada de código inferido daqui.
- **Nota [V] — Modal de primeiro uso é sólido.** Título 15/600, corpo em 2 linhas, dot verde + `Daemon online · Podman 0.2.0-dev · engine acessível`, socket em mono, `kbd` de atalhos alinhados, `Tentar novamente` (secundária) / `Começar` (primária, à direita). Único reparo cosmético: "Socket" (x≈404) e valor (x≈515) não seguem a grade label/valor de 96 px do resto do app.
- **Média [V+C] — Cards de contadores com rótulos em Title Case, não uppercase.** Lê-se `Containers`, `Imagens`, `Volumes`, `Redes`, `Máquinas` em 11/600 `text_muted`; §3.3/§4.11 define `label` em caixa alta (`views/home.rs:147-163`, label sem transformação). "Containers 6/8 em execução" e "Máquinas 2/4 rodando" funcionam; os contextos dos demais ficam atrás do modal — **[S]** para o conteúdo. *Correção:* uppercase (ou token `label` com tracking).
- **Baixa [V] — Cápsula do engine na sidebar truncada:** `Podman 0.2.0-dev · rootl…` — perde "rootless". *Correção:* abreviar versão (`Podman 0.2.0`) ou mover `rootless` para badge; tooltip com texto completo.
- **Baixa [V+C] — Sidebar usa glifos de fonte, não SVG.** `⌂ ▤ ◈ ◫ ⇄ ▣` e `✦` para Agentes (`patterns/sidebar.rs:108-115, 254`); `◫` (Volumes) lê como coluna, `⇄` (Redes) como trocar setas, `✦` não é o ícone `bot` previsto (§4.2/§3.7 Lucide 1,5 px). Itens, contadores e item selecionado (indigo + `bg.selection` + ícone acento) estão corretos. *Correção:* SVGs Lucide 16/18 px embutidos.

### 02 — Containers · Visão geral

- **Alta [V+C] — Cabeçalhos de tabela fora das colunas.**
  - Medido no PNG: `NOME` em x 552–584 enquanto os nomes começam em x 288; `STATUS` em x 675–716 enquanto as células de status ocupam x 597–686; `IDADE` (773–804) é a única alinhada ao conteúdo (771–803).
  - *Causa:* `header_cell` aplica `.text_right()` a **todas** as células (`patterns/resource_list.rs:33-49`, linha 40) e as células da linha são `left`; NOME e STATUS ficam encostados à direita da coluna. *Impacto:* a tabela parece desmontada; o olho não associa header→valor.
  - *Correção:* `text_right` só quando `numeric == true`; manter a célula vazia de 90 px para ações (`views/containers.rs:494`).
- **Alta [V] — 6ª aba do inspetor invisível, sem scroll nem fade.** Medido: `Visão geral | Logs | Stats | Terminal | Arquivos` ocupa x 933–1275 (padding direito de 5 px contra 13 px à esquerda) e a 6ª aba `JSON` (`InspectorTab::all()`, `app.rs:90-110`) fica inteiramente fora dos 360 px. *Evidência:* `components/tabs.rs:9-19` sem `overflow_x_scroll`/fade; `views/containers.rs:820-830` itera 6 abas; §4.8 pede scroll horizontal com fade. *Impacto:* funcionalidade inalcançável por mouse e sem pista de que existe. *Correção:* `overflow_x_scroll` + `flex_none` + fade; ou reduzir às 5 abas da §4.8 e mover JSON para o `⋯`.
- **Média [V+C] — `IconButton` Ghost pinta `bg_surface` sobre a linha selecionada.** Na linha `caddy` selecionada as três ações viram **três quadrados escuros opacos** recortando o fundo indigo (também em `19`, em `api` e `caddy`). *Causa:* `components/icon_button.rs:50-57` devolve `p.bg_surface` para `Ghost` (e borda `bg_surface`). *Impacto:* parecem controles colados/quebrados sobre a seleção. *Correção:* `Ghost` transparente em repouso, `bg_hover` no hover, `bg_active` no pressed.
- **Média [V+C] — Ações de linha sempre visíveis, glifos ambíguos e largura estourada.** Toda linha mostra `■/▶`, `≡`, `⋯` em 26→28 px (`icon_button` eleva a `TARGET_MIN=28`, `icon_button.rs:47`) em bloco `w(px(90.0))` (`containers.rs:630-637`) — 3×28+2×4 = 92 px (2 px de overflow); `≡` lê como arrastar/lista em vez de Logs; `■/▶` são glifos de texto, não Lucide (§3.7, §4.4, que pede ações no hover/foco). *Impacto:* 24 ícones permanentes de baixo contraste = ruído. *Correção:* revelar com hover/foco/seleção (`group_hover`), SVGs 16 px, bloco 92–96 px.
- **Média [V+C] — `↓/↑` vira seleção e some com a toolbar.** `Down` chama `select_container` (`app.rs:3460-3480`), que marca `container_sel` e abre o inspetor (`app.rs:1530-1558`); com seleção não vazia a toolbar inteira é trocada pela barra de lote (`containers.rs:98-102`), sumindo busca, segmentado `Todos | Em execução | Parados`, ordenação e "x de y containers". O efeito aparece já no primeiro `↓`: não há "navegar linha focada" sem modo lote (contraria §2.3: foco ≠ seleção). *Correção:* setas só movem foco; `Space`/clique alternam seleção; barra de lote só com `!container_sel.is_empty()`.
- **Média [V+C] — Pluralização errada `1 selecionados`.** `views/containers.rs:272` usa `t!("%{count} selecionados")` sem singular; em `19` com 2 fica correto. *Correção:* chave plural (`1 selecionado` / `%{count} selecionados`).
- **Média [V+C] — Densidade frouxa no inspetor: pitch de ~42 px por linha KeyValue.** Medido: `STATUS` y≈358, `PORTAS` y≈400, `CRIADO` y≈442. *Causa:* corpo com `gap: space::LG` (12) (`containers.rs:869`) + cada linha com `py: space::SM` (6) (`components/key_value.rs:18`), contra §4.9 (espaçamento vertical 6, gap 20 por seção). *Impacto:* só ~9 linhas cabem; `VARIÁVEIS DE AMBIENTE`/volumes nem aparecem sem rolar. *Correção:* gap 0–2 entre linhas, `py` 4, gap 20 só entre seções + divisória.
- **Baixa [V+C] — Hierarquia do inspetor invertida e idioma misto.** Título de seção `Containers` em Title Case 11/600 `text_muted` (`containers.rs:883`, `patterns/inspector.rs:66-84`), menor/igual aos rótulos `IMAGEM`/`ID`/`STATUS`, enquanto a outra seção usa `VARIÁVEIS DE AMBIENTE` em caixa alta — inconsistente entre si e com §4.9. `Status do engine` (Title Case, `containers.rs:938`) destoa; os valores `healthy` e `Up 6 hours` aparecem em inglês no meio de `Em execução`/`há 6 h` (`containers.rs:930-941`). *Correção:* títulos uppercase 11/600 + chevron/divisória; traduzir saúde e status bruto (ou rotulá-lo como valor cru).
- **Baixa [V+C] — Ícone de copiar o ID com ~8 px e ilegível.** Ampliado 6×, o botão ao lado de `e6f8a0b2…e6f8` (x≈1245–1253) é um borrão: `key_value_copy_row` usa glifo `⧉` em `text_size SMALL` (12 px) em alvo de 28 px (`components/key_value.rs:64-84`), ~6 px abaixo da linha de base. §4.9 pede ícone 16 px no hover/foco. *Correção:* SVG `copy` 16 px, `text_secondary`, centralizado, hover revela + tooltip.
- **Baixa [V+C] — Linha dupla de 2 px entre lista e inspetor.** Em x 919–920 há `div().w(px(1.0)).bg(border_subtle)` (`containers.rs:253`) + `border_l_1` do painel (`patterns/inspector.rs:22`); §3.5 pede 1 px. *Correção:* remover o `div`.
- **Baixa [V+C] — Anel de foco de 1 px.** A linha `caddy` focada tem contorno de 1 px `#94A2E3` (medido em y=191 e y=226), não o anel interno de 2 px + offset (§2.3/§4.1); `patterns/resource_row.rs:61-65` troca `border_b_1` por `border_1` de 1 px. *Impacto:* foco e seleção ficam parecidos. *Correção:* anel interno 2 px sem alterar layout.
- **Nota [V] — O que está bom:** linhas de 36 px exatas; cabeçalho 30 px; status com dot + texto (`Em execução` ciano, `Parado` anel, `Pausado` barras, `Erro (137)` vermelho); badge do inspetor; `COMANDO` quebra em 2 linhas sem estourar; `ID` truncado no meio; status bar completa (cápsula `Podman 0.2.0-dev · rootless`, contagens, `MCP ativo · 3 conexões`, pill `Agentes: acesso total`, `v0.1.8`). Ocultar `IMAGEM`/`PORTAS` com lista de 696 px segue `list_width >= 900` (`containers.rs:53-55`, §4.4) — conformidade, não defeito.

### 03 — Containers · Logs

- **Média [V+C] — Toolbar de logs estoura dentro de 360 px.** Medido: `Seguir` (x 933–988), `Wrap` (992–1017, sem caixa), `Timestamps` em caixa x 1036–1101 com o texto **cortado pela própria borda** no "s" final, `Buscar` espremido a ~107 px (o código pede 160, `containers.rs:1074`), `↻` e `⌫` no limite. *Causa:* 6 controles + 5 gaps + padding em 360 px sem `flex_none`/`whitespace_nowrap` (`views/containers.rs:1015-1075`, `patterns/log_view.rs:92-106`). *Impacto:* texto cortado e busca inútil. *Correção:* segunda linha para busca (ou busca em ícone), toggles compactos com `flex_none`/`nowrap`, `px` menor.
- **Média [V] — Estado dos toggles ambíguo.** `Seguir` e `Timestamps` aparecem contornados (ativos) e `Wrap` como texto solto (inativo), sem a pílula `accent.soft`/`accent.text` para `Seguir` (§4.10). *Impacto:* não se sabe o que é clicável nem o que está ligado. *Correção:* mesmo componente `toggle` nos três, fundo acento suave quando ligado, contorno `border.control` quando desligado, `aria-pressed` + tooltip.
- **Média [V+C] — Linhas longas cortadas sem fade nem scroll horizontal.** As linhas JSON são cortadas na borda direita (`..."ts":1798160841.867,`); `log_body` só tem `overflow_y_scroll` + `whitespace_nowrap` (`patterns/log_view.rs:33-45, 76-84`). *Impacto:* conteúdo invisível sem pista (só o `Wrap` espremido resolve). *Correção:* `overflow_x_scroll` com scrollbar fina **ou** fade à direita; `Wrap` padrão no inspetor estreito.
- **Baixa [V] — `⌫` renderiza como quadrado com X (glifo de fallback) e `↻` como seta fina.** `icon_button` com strings `"↻"`/`"⌫"` (`views/containers.rs:1109-1127`); "limpar buffer local" não se lê pelo ícone. *Correção:* SVG 16 px (`refresh-cw`, `eraser`/`trash`), tooltip mantido.
- **Nota [V] — O que está bom:** corpo em `code.bg` distinto (medido `#0A0C0F` vs `#13161D` do painel), mono 12/18 com timestamps `text_muted` alinhados, timestamps em 11 mono, underline da aba ativa correto, densidade confortável e sem ruído.

### 04 — Containers · Stats

- **Alta [V+C] — Card Disco se contradiz: valores + "Aguardando amostras…".** Lê-se `R 19 MB  W 1,1 MB` e logo abaixo `Aguardando / amostras…` em 2 linhas. *Causa:* o card recebe `&[]` fixo de amostras (`views/containers.rs:1273`) enquanto os valores são calculados (`1247-1271`), e `stat_card` mostra a mensagem sempre que `samples.is_empty()` (`patterns/stat_card.rs:74-81`). *Impacto:* parece bug de coleta; o sparkline de disco nunca existe; "R"/"W" são abreviações em inglês em UI pt-BR. *Correção:* coletar série de disco e passá-la; ou "sem histórico" só quando não houver valores; rotular `L`/`E` ou "Leitura/Escrita".
- **Alta [V+C] — Valores de Rede (e Disco) estouram o card em 360 px.** Medido: o card Rede ocupa x 937–1093, mas `↓ 9,5 MB` + unidade `↑ 2,3 MB` avançam até x≈1101 — o `MB` do TX cruza a borda e é cortado no gutter da grade; no Disco `W 1,1 MB` termina a ~2 px da borda (padrão é 12 px de padding). *Causa:* `stat_card` monta valor `stat` 20/600 mono + unidade 12 sem wrap, `min_w(0)` ou truncamento (`patterns/stat_card.rs:43-64`), com `min_w(140)`/`flex_1` em 2 colunas de ~158 px. *Impacto:* número cortado. *Correção:* unidade em segunda linha (`↑ 2,3 MB` em `flex_col`), `min_w(px(0.0))` + tooltip; em 360 px, largura total para Rede/Disco ou fonte 16.
- **Média [V+C] — Sparklines parecem artefatos.** CPU: linha pontilhada de 1 px com ~100 px à esquerda; Memória: 5 barras minúsculas à esquerda; Rede: um traço vertical ciano único. *Evidência:* `patterns/sparkline.rs:1-42` (poucas amostras desenhadas a partir da esquerda; disco com `&[]`). *Correção:* ancorar à direita, exigir ≥2 pontos para desenhar (senão "Aguardando…" no lugar da linha), traço 2 px e linha de base visível.
- **Média [V+C] — Separador decimal misto e memória sem barra.** `2.1%` e `22.2%` com ponto ao lado de `9,5 MB`, `1,1 MB`, `19 MB` com vírgula; `Memória` mostra `28 MB  128 MB` (parece "28 MB e 128 MB", não "28 / 128 MB"). *Causa:* `format_percent` ignora locale (`format.rs:69-79`), `format_bytes` recebe `is_pt_br()` (`views/containers.rs:1233-1271`). *Correção:* `format_percent(value, pt_br)`; memória como `28 / 128 MB` com unidade única; `tnum`.
- **Média [V+C] — Barra skeleton permanente ao lado de "Atualizar".** Barra cinza 120×8 sempre em x≈940–1035, y≈545 (visível em `04` e `19`), parecendo progresso/rolagem quebrada. *Causa:* `skeleton_bar(theme, "stats-line", 120.0, 8.0)` incondicional em `views/containers.rs:1283`. *Correção:* remover ou condicionar a `inflight`/`container_stats.is_none()`.
- **Baixa [V] — Alturas e vazio nos cards.** CPU (sem contexto) e Memória ocupam a mesma altura da grade, deixando vazio grande no rodapé do CPU; Rede/Disco formam a 2ª linha mais baixa.
- **Nota [V] — O que está bom:** grade 2×2, labels 11/600 muted, valor `stat` 20/600 mono, `bg_raised` + borda `border.subtle` 1 px sem cartão-dentro-de-cartão; subheader "Atualização a cada 2 s · janela 60 s" e `Pausar` bem posicionados; underline indigo na aba ativa.

### 19 — Containers · seleção múltipla + foco

- **Média [V] — Seleção múltipla funciona, mas o foco é fraco e o ruído dos `Ghost` domina.** `2 selecionados` correto, checkboxes 16 px marcados (branco sobre indigo), barra de lote com `Iniciar / Parar / Reiniciar` à esquerda e `Remover` (danger-ghost) / `Limpar` à direita — conforme §2.3. Porém as duas linhas selecionadas (`api`, `caddy`) exibem 6 quadrados escuros de ações (bug 02-2) e o foco de `caddy` é só 1 px mais claro que a seleção; não se distingue qual linha tem o teclado. *Correção:* mesmas de 02-2 e 02-8 (Ghost transparente; anel de foco 2 px).
- **Baixa [V+C] — Sem estado "foco sem seleção" visível.** Como as setas já selecionam, o cenário "navegar sem marcar" (§2.3) não aparece em nenhuma captura; checkbox e ações ficam permanentes em todas as linhas (`views/containers.rs:588-592`). *Correção:* separar foco de seleção (02-5) e esconder checkbox/ações até hover/foco/seleção.

### Consolidado — o que está bom (transversal às capturas)

- **Direção visual:** paleta e semântica corretas (indigo = ação/foco/seleção, ciano = em execução, vermelho = erro, âmbar = atenção), sem gradientes, vidro, sombras decorativas ou hero; cara de ferramenta.
- **Densidade:** linha de 36 px e cabeçalho de 30 px cumpridos; lista e tabela sem zebra; separadores hairline.
- **Inspetor (estrutura):** cabeçalho de 44 px com nome + badge + `×`; abas com underline 2 px indigo; KeyValue com label 96 px e valor mono; `COMANDO` com quebra correta; `ID` truncado no meio com botão de cópia (forma certa, tamanho errado).
- **Logs:** superfície `code.bg` distinta; timestamps em mono 11 muted, corpo mono 12/18; nenhum ruído.
- **Status bar:** cápsula do engine, contagens, `MCP ativo`, pill de `acesso total` e versão — cabe em 1280 sem clipping.
- **Seleção múltipla:** checkbox 16 px claro, barra de lote com ações seguras à esquerda e destrutiva separada à direita, `2 selecionados` correto.
- **First-run:** hierarquia limpa, atalhos em `kbd`, status do daemon com dot + texto, primária à direita.

---

## 3. Rubrica Nielsen (0–4, resumida)

| Heurística | Nota | Justificativa (evidência) |
|---|---|---|
| 1. Visibilidade do estado | 3 | Status bar, dot+texto, seleção e aba ativa claros; falta sinal de "cortado" nos logs e estado dos toggles. |
| 2. Mundo real / idioma | 3 | pt-BR dominante, mas `1 selecionados`, `R/W`, `Up 6 hours`, `healthy`, `Wrap`, `Stats`. |
| 3. Controle e liberdade | 2 | `↓` dispara lote e esconde a toolbar; 6ª aba inalcançável; logs sem scroll/fade; toggles espremidos. |
| 4. Consistência e padrões | 2 | Headers fora das colunas; Title Case vs uppercase; ponto vs vírgula; glifos vs SVG; borda dupla 2 px. |
| 5. Prevenção de erro | 2 | Foco = seleção torna o modo lote implícito; ação em massa sem seleção deliberada. |
| 6. Reconhecimento vs memória | 3 | Rótulos, contadores, atalhos e `kbd` visíveis; JSON invisível e estado de `Wrap` ambíguo. |
| 7. Eficiência | 2 | Teclado cobre muito, mas a navegação destrói contexto; inspetor com 42 px/linha; toolbar de logs sem espaço. |
| 8. Estética e minimalismo | 2 | Direção correta e limpa em repouso; ruído de 24 ícones/linha, quadrados `Ghost`, barra skeleton, sparklines quebradas. |
| 9. Recuperação de erro | 3 | Não exercitada nas capturas; há banner/retry no código — nota provisória. |
| 10. Ajuda | 3 | First-run com atalhos, F1, tooltips/aria no código — não verificado em runtime. |
| **Total** | **25/40 (62%)** | **Razoável; base sólida, acabamento e estados de foco/lote precisam de correção antes de release.** |

*(Especificidade: direção própria e não-genérica — "console de bancada" cumprida, sem resíduos OrbStack. Carga cognitiva moderada; a poluição vem de ruído de controles, não de densidade de dados.)*

---

## 4. Top 8 priorizado (com quick wins)

| # | Sev. | Título | Captura | Evidência | Quick win |
|---|---|---|---|---|---|
| 1 | **Alta** | 6ª aba `JSON` invisível; abas sem scroll/fade em 360 px | 02, 03, 04, 19 **[V]** | `components/tabs.rs:9-19`, `views/containers.rs:820-830`, `app.rs:90-110` | `overflow_x_scroll` + `flex_none` + fade; ou remover JSON das abas |
| 2 | **Alta** | Valores de Rede/Disco estourando o card (texto cortado) | 04, 19 **[V]** | `patterns/stat_card.rs:43-64`, `views/containers.rs:1247-1271` | Unidade abaixo do valor / `min_w(0)` + tooltip; 1 coluna para Rede/Disco |
| 3 | **Alta** | Disco: `R 19 MB` + "Aguardando amostras…" juntos | 04, 19 **[V]** | `views/containers.rs:1273`, `patterns/stat_card.rs:74-81` | Mensagem só quando não houver amostras **nem** valor; passar série real de disco |
| 4 | **Alta** | Headers de tabela desalinhados (`NOME`, `STATUS` à direita) | 02–04, 19 **[V]** | `patterns/resource_list.rs:40` vs `views/containers.rs:487-494` | `text_right` só quando `numeric`; alinhar com as células |
| 5 | **Média** | `Ghost` pinta quadrado escuro sobre linha selecionada + ações sempre visíveis/glifos | 02, 19 **[V]** | `components/icon_button.rs:50-57`, `views/containers.rs:630-720` | Ghost transparente; ações só no hover/foco/seleção; SVGs 16; bloco 92–96 |
| 6 | **Média** | `↓/↑` selecionam e escondem toolbar/filtros; `1 selecionados` | 02–04, 19 **[V]** | `app.rs:3460-3480`, `app.rs:1530-1558`, `containers.rs:98, 272` | Setas só movem foco; `Space` alterna seleção; plural i18n |
| 7 | **Média** | Toolbar de logs estoura: `Timestamps` cortado, `Buscar` 107 px, `Wrap` sem estado | 03 **[V]** | `views/containers.rs:1015-1075`, `patterns/log_view.rs:92-106` | Duas linhas ou ícones; `flex_none` + `nowrap`; toggle com estado visível |
| 8 | **Média** | Logs cortados sem fade/scroll horizontal | 03 **[V]** | `patterns/log_view.rs:33-45, 76-84` | `overflow_x_scroll` + fade à direita; `Wrap` padrão no inspetor |

**Quick wins extras (Baixa):** barra skeleton permanente no Stats (`containers.rs:1283`); vírgula/ponto consistentes (`format.rs:69-79`); ícone de copiar 16 px SVG (`key_value.rs:64-84`); título de seção uppercase + divisória + pitch 30 px no inspetor (`key_value.rs:18`, `containers.rs:869`); remover borda dupla (`containers.rs:253`); foco 2 px (`resource_row.rs:63`); ícones SVG na sidebar (`sidebar.rs:108-115, 254`); uppercase nos rótulos da Início (`home.rs:147-163`); truncar melhor a cápsula do engine.

**Suspeitas / não verificadas visualmente:** linhas de env/monts com 96 px de rótulo vazio desperdiçando largura (`containers.rs:952-975`, abaixo do fold) **[S/C]**; lista de logs sem virtualização (risco de fluidez, só código) **[C]**; contraste de `text_muted`/`border_subtle` (percepção de baixo contraste, sem medição) **[S]**; comportamento em 1000 px (fora deste escopo).

**Limitações:** `01-home` está com o modal de primeiro uso aberto (contraria o índice); busca/filtros/ordenação nunca aparecem porque todas as capturas de Containers estão em modo lote; sem captura de hover, menus, erros ou `F6`; tema claro nas telas de Containers não foi visto; contraste percebido não substitui medição WCAG.
