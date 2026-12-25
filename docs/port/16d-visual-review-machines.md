# 16d — Revisão visual (por imagens): Máquinas, Atalhos (F1) e Offline

> **Escopo:** revisão **visual** do PodStack GUI (Rust + GPUI) a partir de 5 capturas reais do harness (`/tmp/uiux-shots.Hdx2ji/opt/`): `08-machines-lista.jpg`, `09-machine-detalhe.jpg`, `09b-machine-detalhe-portas.jpg`, `14-shortcuts.jpg`, `16-estado-offline.jpg`. Cruzei cada achado com o código em `crates/podstack-gui/src` (`arquivo:linha`). **Nenhum código foi alterado**; este documento é o único entregável.
> **Tema/ambiente:** dark, janela 1280×736 (tile niri), backend mock. Tema claro não foi capturado nestas telas; foco/teclado/hover só onde a imagem mostra.
> **Modo:** Operate (console de bancada) — escaneabilidade, densidade calma, consistência, zero espetáculo.

## 1. Método e escopo

1. Li `desktop-ui-ux` (Operate), `docs/port/05-design-system.md` §1, §3, §4, §5 e o índice do harness.
2. Abri as 5 imagens uma a uma com o leitor de imagem, na ordem 08 → 09 → 09b → 14 → 16, e anotei o que está visível antes de olhar o código.
3. Cruzei cada defeito observado com a renderização em `views/machines.rs`, `views/machine_detail.rs`, `patterns/port_forward_list.rs`, `views/first_run.rs`, `views/home.rs`, `views/mod.rs`, `components/banner.rs`, `components/dialog.rs`, `format.rs`, `patterns/sparkline.rs` e `patterns/sidebar.rs`.
4. Separei **verificado visualmente** (aparece na imagem) de **suspeita** (deduzido do código, não observado nesta rodada).
5. Não houve execução do app, testes, `uiux scan` nem captura nova — a evidência visual é somente as 5 imagens.

## 2. Impressão geral

A base visual está no tom certo de "console de bancada": grafite azulado, hairline, mono nos dados, densidade boa na tabela e StatCards limpos; não há gradiente, vidro nem enfeite. O que quebra a sensação de instrumento são **três falhas de acabamento em estados de exceção/apoio** (folha F1 cortada, banner offline estourando a borda, estado offline ainda "operável") e o **excesso de ações inline** no detalhe da máquina, que diverge do próprio design system. Na aba Portas há um erro de layout objetivo (linha `5432 → 5432` quebrada em duas linhas) e informação importante escondida abaixo do fold.

## 3. Achados por captura

Resumo de severidade por captura (cada achado detalhado abaixo):

| Captura | Alta | Média | Baixa | Nota positiva |
|---|---:|---:|---:|---|
| 08 — Máquinas (lista) | 0 | 4 | 2 | 1 |
| 09 — Detalhe (Visão geral) | 1 | 3 | 2 | 1 |
| 09b — Detalhe (Portas) | 1 | 2 | 1 | 1 |
| 14 — Atalhos (F1) | 1 | 0 | 1 | 1 |
| 16 — Offline | 2 | 2 | 1 | 1 |

### 3.1 `08-machines-lista.jpg` — lista de Máquinas

- **[Média] Coluna SSH trunca justamente a porta.** Vê-se `builder@127.0.0.1:22…` — o último dígito da porta some; a coluna NOME sobra larga e vazia. Impacto: o dado mais útil do SSH (porta) fica ilegível sem abrir o detalhe. Evidência: largura fixa de 140 px no cabeçalho (`views/machines.rs:242-246`) e na linha (`views/machines.rs:367-372`). Correção: alargar SSH para ~180 px (NOME é flex e absorve) ou exibir só `host:porta` com `user@` no tooltip.
- **[Média] Ícone de SSH é `⌘`.** A ação do meio das linhas renderiza um glifo de "Command" que não significa SSH. Impacto: ambiguidade visual; só o tooltip explica. Evidência: `icon_button(..., "⌘", "SSH (terminal externo)")` (`views/machines.rs:426-428`). Correção: usar SVG de terminal/SSH do conjunto Lucide embutido (como na sidebar), mantendo tooltip.
- **[Média] Ações sempre visíveis e em glifo de texto.** `▶`/`■`, `⌘` e `⋯` aparecem nas 4 linhas o tempo todo (não só no hover/foco), misturando glifo de fonte com ícones SVG da sidebar. Impacto: ruído no repouso e iconografia inconsistente. Evidência: `actions` renderizado incondicionalmente, largura fixa 120 (`views/machines.rs:383-460`). Correção: revelar ações no hover/foco (ou manter só a primária) e trocar glifos por SVG 16 px.
- **[Média] Toolbar com duas linhas e contagem redundante.** "4 de 4 máquinas" aparece numa segunda linha sob os controles, deixando a toolbar mais alta que o padrão de 44 px e desalinhada das outras listas. Impacto: quebra de ritmo vertical e ruído (sem filtro não há o que contar). Evidência: `toolbar_count(...)` sempre anexado à toolbar (`views/machines.rs:182-196`); `toolbar()` tem altura fixa (`patterns/toolbar.rs:11-24`). Correção: mostrar contagem só quando houver busca/filtro, ou como sufixo inline no spacer; validar a altura real em 1280 e 1000.
- **[Baixa] Rodapé da sidebar trunca o modo do engine.** Vê-se `Podman 0.2.0-dev · rootl…`; além do corte, o sufixo de estado (ex.: "aguardando engine") é descartado. Evidência: `engine_main` truncado em ~180 px (`patterns/sidebar.rs:272-308`; `app.rs:3836-3858`). Correção: encurtar para `0.2.0-dev · rootless` (soltar "Podman" ou quebrar em 2 linhas) e exibir sufixo no tooltip.
- **[Baixa] Distro e recursos em formato cru.** `fedora 42`, `ubuntu 24.04`, `debian 12` em minúsculas e `8c/16G` (G ambíguo) destoam de "8 GiB"/"4 vCPU" no detalhe. Evidência: mock/dados repassados direto (`views/machines.rs:348-358`). Correção: capitalizar nomes de distro e usar `16 GiB` ou tooltip com unidade.
- **[Nota — o que está bom]** Cabeçalho claro com resumo "2 em execução de 4"; segmented com contagens; ordenação explícita; linhas de 36 px com dot + rótulo (não só cor); hover sutil em `k3s-prod`; status bar informativa; sem zebra/cor decorativa.

### 3.2 `09-machine-detalhe.jpg` — Visão geral (`k3s-prod`)

- **[Alta] Seis controles inline no cabeçalho, incluindo `Excluir…`.** Estão lado a lado: badge `Em execução`, `Parar`, `SSH`, `Clonar`, `Editar recursos`, `Excluir…` (vermelho). O design system pede primária + SSH + `⋯` com destrutiva dentro do menu (`05-design-system.md` §3.4/§5.5). Impacto: ruído, risco de clique acidental na destrutiva ao lado de editar, e provável quebra em janela compacta (não capturada). Evidência: vetor de ações em `views/machine_detail.rs:228-234` (botões em 147-205). Correção: manter `Parar/Iniciar` + `SSH` + `⋯` (Clonar, Editar recursos, Portas, Excluir…); destrutiva por último no menu em `danger.text`.
- **[Média] Disco mostra valor e, abaixo, "Aguardando amostras…".** O card exibe `18 GB de 60 GB` e `30%`, depois "Aguardando amostras…"; parece contradição/quebra. Causa no código: o card de Disco recebe `&[]` fixo (`views/machine_detail.rs:378-392`), então sempre cai no placeholder (`patterns/stat_card.rs:55-62`). Correção: passar a série de disco do backend quando existir; enquanto não houver, suprimir o placeholder quando já há valor/percentual (ou rotular "sem série de disco").
- **[Média] Snapshots abaixo do fold e sem pista de rolagem.** Só o título "Snapshots" e `+ Criar snapshot` aparecem na base, colados na status bar; as linhas ficam atrás dela. A metade direita de "Recursos" fica vazia (o wireframe §5.5 prévia Recursos e Portas lado a lado). Evidência: coluna única com gap 24 e padding 32 (`views/machine_detail.rs:329-347`, 418-487, 640). Correção: layout em 2 colunas (Recursos | Prévia de Portas/Snapshots) e/ou reduzir gaps para caber um snapshot no fold; scrollbar/indicador visível no `overflow_y_scroll`.
- **[Média] Unidades e locale inconsistentes no mesmo bloco.** `16.4%` usa ponto decimal, enquanto `2,7 GB`/`2,3 MB` usam vírgula; os cards dizem `GB` (base 1024) e Recursos diz `GiB`. Evidência: `format_percent` ignora `decimal_comma` (`format.rs:69-79`); `format_bytes` divide por 1024 mas rotula `GB` (`format.rs:45-67`); card e Recursos em `views/machine_detail.rs:330-345`, 425-440. Correção: `format_percent(valor, is_pt_br)` e unificar sufixo (`GiB`/`MiB`) entre card e Recursos.
- **[Baixa] Subtítulo duplica estado e é condicional.** Em `qa-debian` (09b) o subtítulo termina em `· Parada`, repetindo o badge `Parada`; em `k3s-prod` (isolada) mostra `· modo isolado` no lugar do estado (`views/machine_detail.rs:82-93`). Correção: manter no subtítulo dados estáveis (distro · CPU · RAM · SSH) e deixar estado só no badge; se precisar de isolamento, acrescentar chip próprio.
- **[Baixa] Sparkline quase invisível.** Barras de 1,5 px com base de 64 px sob o valor parecem um traço solto no card (CPU/Memória/Rede); a especificação fala em linha de 2 px (`05-design-system.md` §4.11). Evidência: `patterns/sparkline.rs:19-35` (`step` + barras 1,5 px, `SPARKLINE_W=64`). Correção: desenhar linha/área de 2 px em ~120 px ou aumentar contraste/padrão de barras; manter o valor textual.
- **[Nota — o que está bom]** Breadcrumb `← Máquinas`, título 22/600, abas completas com underline índigo, StatCards alinhados e legíveis, `KeyValue` consistente, status pill com dot + texto.

### 3.3 `09b-machine-detalhe-portas.jpg` — aba Portas (`qa-debian`)

- **[Alta] Linha `5432 → 5432` quebra em duas linhas.** O texto vira `5432 →` na primeira linha e `5432` na segunda, desalinhando chips e quebrando a leitura da tabela (demais linhas em 1 linha). Evidência: célula com largura fixa de 64 px sem `whitespace_nowrap` (`patterns/port_forward_list.rs:70-73`); linha de 32 px (`:63`). Correção: `w(px(92.0))` (ou `min_w`) + `whitespace_nowrap()`/`.truncate()`, mantendo alinhamento por coluna; alvo: `5432 → 5432` em mono 11 cabe em ~90 px.
- **[Média] Tabela de portas sem cabeçalho de colunas.** Mostra `8080 → 80 | TCP | localhost | web | ×` sem rótulos; "web", "postgres", "dns" só se entendem como rótulo pelo contexto, e a linha SSH fixa não tem cadeado. Impacto: escaneabilidade pior e desvio do `PortForwardList` especificado (`05-design-system.md` §4.16: Host → Máquina, Protocolo, Bind, Rótulo). Evidência: `patterns/port_forward_list.rs:31-89` (sem linha de cabeçalho; SSH sem ícone). Correção: cabeçalho 26/30 px com labels `LABEL` uppercase; cadeado 14 px antes de `SSH`.
- **[Média] `+ Adicionar porta` ocupa a largura toda e abre modal.** O botão secundário se estica por ~860 px (parece faixa/empty row) e ao clicar abre diálogo em vez da linha de formulário inline no topo da tabela (§4.16). Evidência: botão sem largura intrínseca no `flex_col` (`views/machine_detail.rs:919-943`) e `open_dialog(DialogState::AddPort)` (`:929`). Correção: botão `sm` alinhado à esquerda/alinhado à tabela (largura de conteúdo) e formulário inline acima das linhas, com `Adicionar`/`Cancelar`.
- **[Baixa] Banner de aviso é um one-off sem ícone.** A faixa azul `Alterações de portas podem exigir reiniciar…` usa `info_soft`/`info_text` direto, sem ícone e fora do componente `banner()` (`views/machine_detail.rs:904-917`; comparar `components/banner.rs:29-75`). Impacto: destoa dos banners do resto do app e parece elemento clicável. Correção: usar `banner(theme, BannerKind::Info, ...)` (ou variante compacta) com ícone 16.
- **[Nota — o que está bom]** Linha SSH fixa com badge `fixo`; `⚠ LAN` em âmbar com forma + texto (e `localhost` em neutro) — a distinção LAN/localhost lê bem; `×` de remover com alvo de 28 px e `aria_label`; borda hairline única da tabela.

### 3.4 `14-shortcuts.jpg` — Folha de atalhos (`F1`)

- **[Alta] Conteúdo cortado atrás do footer, sem pista de rolagem.** Das 19 linhas, a de `Abrir aba Terminal` aparece fatiada ao meio pela borda do footer `Fechar`; `Abrir aba Terminal` em diante (`Ctrl+Shift+C`, `Delete`, `Shift+F10`, `Esc`, `F1`, `Ctrl+Q`) não aparecem. Não há scrollbar, fade nem indicação de "mais". Evidência: 19 linhas com gap 16 em `dialog_body` (`views/first_run.rs:134-195`), card com `max_h(620.0)` (`components/dialog.rs:31`) e corpo `overflow_y_scroll` sem foco/tecla (`components/dialog.rs:57-70`). Correção: compactar (gap 8 e/ou 2 colunas de ~9 linhas, card 680–840 px), garantir que todas as linhas caibam em 620 px; se ainda rolar, scrollbar visível + fade inferior e suporte a `PageDown`/`↓` com foco no corpo.
- **[Baixa] Sem agrupamento nem fechar no topo.** A lista é plana e longa (navegação, lista e global misturados); não há `×` no header (só o botão `Fechar`). Não é bloqueante, mas com 19 itens o agrupamento `Global / Lista / Diálogo` reduziria a densidade. Evidência: `views/first_run.rs:134-163`, header em `:200`.
- **[Nota — o que está bom]** Kbd em mono 11 com borda sutil e alinhamento à direita; scrim e card coerentes com os demais diálogos; título 16/600 claro; `Esc`/`Fechar` previsíveis.

### 3.5 `16-estado-offline.jpg` — Daemon offline na abertura

- **[Alta] Banner superior corta o texto na borda direita.** O corpo em linha única é cortado no meio de "O app continua aberto, ma…" na borda da janela, sem wrap nem elipse; além disso despeja o erro cru `'/tmp/.../no-such-daemon.sock': No such file or directory (os error 2)`. Evidência: `banner()` usa coluna `flex_1()` sem `min_w(0)` (`components/banner.rs:55-74`) e o texto longo vem de `views/mod.rs:113-137`. Correção: `min_w(px(0.0))` + wrap (ou elipse com tooltip); banner curto ("Daemon indisponível" + "Tentar novamente"), deixando o erro cru para "Detalhes técnicos" expansível.
- **[Alta] Offline não é tela cheia: header e ação de escrita continuam ativos.** `Início` + subtítulo + `+ Novo container` (primário índigo) seguem no topo; a sidebar aparece expandida e com itens/contagens `0` como se navegáveis. O design system (§5.8) pede tela cheia na abertura, sidebar em rail desabilitada com tooltip e ações de escrita desabilitadas. Evidência: header sempre montado em `views/home.rs:26-41`; só o corpo troca para `render_offline_full` (`:42-51`); status offline no `sidebar.rs`. Correção: em `offline_empty`, não renderizar header/ações (ou desabilitar com tooltip "Daemon offline"), rail/estado desabilitado na sidebar; ocultar contadores ou mostrar `—` em vez de `0/0`.
- **[Média] Status bar contradiz o estado offline.** À esquerda `● Daemon offline` (vermelho) e à direita o badge âmbar `Agentes: acesso total` persistente, sem indicação de dado obsoleto. Evidência: `full_access` renderizado sem checar `self.daemon` (`views/mod.rs:300`, `:355-378`). Correção: com daemon offline, suprimir o badge de política ou rotulá-lo "desconhecido" (não confirmado), mantendo só Configurações acessível localmente.
- **[Média] Mensagem repetida em 4 camadas e diagnóstico cru.** Banner + título + parágrafo + linha mono repetem a mesma falha; o parágrafo central é bom (~65 caracteres/linha), mas a linha mono central com `os error 2` parece stack trace e é `text_muted`. Evidência: `views/mod.rs:113-137` + `views/home.rs:424-470`. Correção: banner curto; no corpo, causa em prosa + "Detalhes técnicos" colapsável (mono) + ações `Tentar novamente` / `Copiar diagnóstico` (e `Reiniciar daemon` se o backend suportar).
- **[Baixa] Ícone de estado é glifo de fonte.** O `⚠` de 48 px vem de `child("⚠")` em mono `text_muted` (`views/home.rs:424-432`), não de SVG aprovado. Correção: usar ícone Lucide/SVG de desconexão em 48 px com papel semântico (não só cor).
- **[Nota — o que está bom]** Sidebar com `Daemon offline` + dot vermelho no rodapé do engine; ações centrais claras (`Tentar novamente` primário, `Copiar diagnóstico` secundário); espaçamento generoso e leitura confortável no corpo; status bar com dot danger + texto.

### 3.6 Consistência geral, direção "console de bancada" e o que está bom

- **Direção visual:** acertada e coerente nas 5 telas — fundo grafite azulado em camadas, hairline única, índigo reservado a ação/foco, ciano/vermelho/âmbar só para estado; mono para SSH, portas, recursos e percentuais; zero gradiente, vidro ou cartão decorativo. As telas parecem o mesmo instrumento.
- **Estrutura:** sidebar 224 px + header 56 px + conteúdo + status bar 26 px se repetem sem deslocamento em Máquinas, detalhe, F1 e offline; abas de máquina e `KeyValue` seguem a biblioteca.
- **Estados de status:** dot + rótulo (não só cor) na tabela e no detalhe; `Em execução` com dot ciano preenchido, `Parada` com anel vazado; badges `fixo` e `LAN` combinam forma + texto.
- **Densidade:** linhas de 36 px com borda sutil e sem zebra; a tabela de 4 linhas respira bem; StatCards e filtros não pesam.
- **Microcopy:** pt-BR direto, sem humor nem exclamação; "Aguardando amostras…", "Nenhuma porta encaminhada além do SSH." e o texto central de offline são claros.
- **Fricções de consistência entre telas:** glifos de fonte (`▶`, `■`, `⌘`, `⋯`, `⚠`, `⚙`) convivem com ícones SVG da sidebar; unidades e locale divergem (`GB`/`GiB`, `.`/`,`); banners nascem em três formas diferentes (`banner()`, one-off de Portas, banner offline sem `min_w`); e a folha F1 usa o mesmo `dialog_card` de 620 px de formulários, insuficiente para 19 linhas.

## 4. Rubrica Nielsen (0–4, resumida)

| Heurística | Nota | Justificativa curta |
|---|---:|---|
| Visibilidade do estado | 2 | Offline contradiz status bar/sidebar; Disco "Aguardando amostras" com valor |
| Correspondência com o mundo real | 3 | Vocabulário pt-BR correto; `⌘` p/ SSH; `GB` p/ GiB; percentual com ponto |
| Controle e liberdade | 3 | Abas/breadcrumb/Esc bons; F1 sem rolagem acessível |
| Consistência e padrões | 2 | 6 ações inline no header; banner one-off; glyphs vs SVG; unidades |
| Prevenção de erros | 3 | Excluir pede confirmação, mas fica inline; ações ativas offline |
| Reconhecimento > memória | 2 | Portas sem cabeçalhos; SSH truncado; Snapshots abaixo do fold; F1 cortado |
| Eficiência de uso | 3 | Boa densidade, filtros com contagens, atalhos; ações inline ajudam |
| Estética e minimalismo | 2 | Base bonita, mas header carregado, toolbar em 2 linhas, vazio à direita |
| Recuperação de erros | 2 | Offline tem ações, porém banner cru/cortado e mensagem duplicada |
| Ajuda e documentação | 2 | Folha de atalhos existe, mas esconde 6+ atalhos atrás do footer |
| **Total** | **24/40 (60%)** | Banda "aceitável com problemas" — corrigir P1 antes de release |

## 5. Top 8 priorizado (com quick wins)

1. **Alta — F1 cortado atrás do footer** (`14-shortcuts.jpg`). Quick win: `gap` de 16→8 px (ou 2 colunas) e verificar que as 19 linhas cabem em ≤620 px; scrollbar/fade + PageDown se rolar. (`first_run.rs:134-195`, `dialog.rs:31,57-70`).
2. **Alta — Banner offline estoura a borda e mostra erro cru** (`16-estado-offline.jpg`). Quick win: `min_w(0)` + wrap em `banner.rs:59`; banner curto, erro cru em "Detalhes técnicos".
3. **Alta — Estado offline ainda oferece `+ Novo container` e nav ativa** (`16-estado-offline.jpg`). Quick win: não montar header/ação primária em `offline_empty`; sidebar desabilitada/rail; contadores `—`.
4. **Alta — `5432 → 5432` quebra em duas linhas** (`09b`). Quick win: célula de porta 64→92 px + `whitespace_nowrap()` (`port_forward_list.rs:70-73`).
5. **Alta — 6 ações inline no detalhe, com `Excluir…` à mostra** (`09`/`09b`). Quick win: colapsar `Clonar`/`Editar recursos`/`Excluir…` em `⋯` (destrutiva por último), mantendo `Parar/Iniciar`, `SSH` e `⋯` (`machine_detail.rs:228-234`).
6. **Média — Disco contradiz o próprio card** (`09`). Quick win: alimentar amostras de disco ou suprimir "Aguardando amostras…" quando houver valor (`machine_detail.rs:378-392`).
7. **Média — Status bar mostra `Agentes: acesso total` com daemon offline** (`16`). Quick win: condicionar o badge a `daemon.is_online()` ou rotular estado desconhecido (`views/mod.rs:355-378`).
8. **Média — SSH truncado + glifo `⌘` + ações sempre visíveis na lista** (`08`). Quick win: coluna SSH 180 px, ícone SVG de terminal, ações só no hover/foco (`machines.rs:242-246, 367-372, 383-460`).

**Próximos (fora do top 8):** Snapshots abaixo do fold/2 colunas (`09`); cabeçalho de tabela + botão `Adicionar porta` auto-width/inline (`09b`); `format_percent` com vírgula e `GB`→`GiB` (`format.rs:45-79`); toolbar de Máquinas em 1 linha e contagem só com filtro (`08`); rodapé da sidebar `rootl…` (`08`).

## 6. Verificado visualmente × suspeita

**Verificado nas imagens:** truncamento SSH `:22…` (08); `⌘` e ações visíveis em todas as linhas (08); toolbar de Máquinas em duas linhas com "4 de 4 máquinas" (08); rodapé `rootl…` (08); 6 ações no header incluindo `Excluir…` (09/09b); subtítulo `· Parada` duplicando badge (09b); Disco com `18 GB` + `Aguardando amostras…` (09); `16.4%` vs `2,7 GB` e `GB`/`GiB` (09); Snapshots cortados na status bar (09); `5432 →` / `5432` em duas linhas (09b); portas sem cabeçalho (09b); botão `+ Adicionar porta` de largura total (09b); F1 com linha fatiada atrás do footer e 6+ atalhos ocultos (14); banner offline cortado à direita com `os error 2` (16); `+ Novo container` ativo offline (16); `Agentes: acesso total` na status bar offline (16); zeros `0/0` repetidos (16); `⚠` glifo 48 px (16).

**Suspeita (código, não observado na captura):** quebra do header do detalhe em largura compacta (<1100 px) com as 6 ações; rolagem do `dialog_body` do F1 inacessível por teclado (sem foco/PageDown); `skeleton_bar` fixo no fim da Visão geral (`machine_detail.rs:589-594`) parecendo artefato de carregamento; `memory_tone` colorindo o card de Disco em warning/danger quando houver amostras; `Reiniciar daemon` ausente por não existir comando no backend (não verificado); números `0.2.0-dev` vs `v0.1.8` e `0/0` são dados do mock, não conclusão de UI.

**Limitações:** só tema escuro; só 1280×736; sem estados de hover/foco/erro de ação, sem diálogo de excluir/editar, sem tema claro nessas telas; a rolagem do F1 não foi exercitada (só a imagem); sem leitor de tela nem medição de contraste por ferramenta nesta rodada.

**Arquivos de código consultados (somente leitura):** `views/machines.rs`, `views/machine_detail.rs`, `views/first_run.rs`, `views/home.rs`, `views/mod.rs`, `patterns/port_forward_list.rs`, `patterns/resource_row.rs`, `patterns/sidebar.rs`, `patterns/toolbar.rs`, `patterns/stat_card.rs`, `patterns/sparkline.rs`, `components/banner.rs`, `components/dialog.rs`, `components/badge.rs`, `format.rs`, `app.rs`.

**Critério de severidade usado:** Alta = bloqueia tarefa, esconde informação essencial ou viola regra inequívoca do design system (destrutiva isolada, sem corte de conteúdo); Média = atrito real com contorno; Baixa = polimento; Nota = positiva/observação sem ação obrigatória.

