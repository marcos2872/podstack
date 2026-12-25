# 16a — Auditoria estática de UI/UX da GUI GPUI (`crates/podstack-gui`)

> **Método:** revisão estática de código + tokens + docs (`docs/port/05-design-system.md`, `docs/port/14-gui.md`, `docs/port/README.md` D5/D10–D15) + scripts `uiux inventory`, `uiux scan`, `uiux contrast` da skill `desktop-ui-ux`.
> **Não verificado:** runtime, screenshots, leitor de tela, niri real, DPI/zoom. Não há captura visual nesta rodada (outro agente captura em runtime); achados de clipping/overflow/aparência estão marcados com **[confirmar visual]**.
> **Escopo:** `crates/podstack-gui/src/{theme,components,patterns,views,app.rs,backend,locales}` e `crates/podstack-gui/Cargo.toml`. Sem edição de código-fonte.

## Audit Health Score (estático)

| # | Dimensão | Nota | Achado-chave |
|---|---|---|---|
| 1 | Acessibilidade | 1/4 | Foco visível só em 6 pontos e só borda de 1 px; `Shift+F10` ausente; `F6` é no-op; contraste `text_muted` no claro/overlay < 4,5:1 |
| 2 | Desempenho | 1/4 | Re-render completo da árvore 1×/s (`on_tick` → `cx.notify`); nenhuma lista/log/auditoria virtualizada; auditoria truncada em 500 |
| 3 | Temas e tokens | 2/4 | Paleta dark/light fiel à §3.4 e testada; literais px fora da grade, larguras de coluna espalhadas por views, `tracking` ignorado, tokens de movimento quase não consumidos |
| 4 | Adaptação e plataforma | 2/4 | Janela mín. 960×600 ok; diálogo `max_h(620)` > altura mínima da janela; menus em coordenadas fixas; inspetor/drawer inconsistente entre telas |
| 5 | Integridade de implementação | 2/4 | Kit existe, mas `Select`/`Radio` mortos, `segmented` duplicado, i18n hardcoded em telas visíveis, ghost/selected/hover com bugs, estados de "carregando" falsos |
| **Total** | | **8/20** | **Poor (40%)** — base sólida de tokens/kit, porém acessibilidade de teclado, contraste no claro e desempenho/estados precisam de correção antes de uso diário |

**Sumário executivo.** A direção visual está respeitada (paleta, densidade, raios, sem gradientes/glass, copy destrutiva alinhada à §6.4). O que compromete o uso real: (a) teclado/foco incompletos apesar de o app se vender keyboard-first; (b) contraste AA falha no tema claro em metadados/labels sobre `bg_canvas`/`bg_raised`/`bg_overlay`; (c) re-render integral por tick de 1 s somado a listas/logs sem virtualização; (d) menus abrindo em coordenadas hardcoded e `Shift+F10` inexistente; (e) vazamentos de português no modo `en-US` e estados "falsos" (skeleton permanente, "Aguardando amostras…", check de cópia eterno). Achados de layout/aparência precisam de confirmação visual.

---

## 1. Conformidade com o design system

### 1.1 Tokens e literais

- **Bom:** a paleta em `theme/tokens.rs:74–108` reproduz exatamente a §3.4 (dark/light + scrim + `code.bg`); há testes de contraste e resolução de tema (`tokens.rs:531–637`); raios, espaçamentos, tamanhos e tipografia existem como tokens.
- **[Média] Larguras e alturas hardcoded fora de `theme/`.** `uiux scan` apontou **28 px fora da grade** e **15 glifos**. Exemplos reais (não falso-positivo): colunas fixas em `patterns/audit_log.rs:46–55, 96–128` (`78/150/130/180`), `patterns/connections_table.rs:37–46, 117–145` (`72/88/90`), `views/containers.rs:494, 612, 636, 718` (`90/110/90/640`), `views/machines.rs:358, 461` (`130/700`), `views/home.rs:141` (`150`), `patterns/port_forward_list.rs:43–47, 72–83` (`64/48/86`), `components/badge.rs:43–44` e `components/status.rs:74, 98` (`11.5` px). O mesmo valor de coluna é repetido manualmente no cabeçalho e na linha — risco direto de desalinhamento (já ocorre em Containers: ações `3×28 + 2×4 = 92` dentro de `.w(90)` em `views/containers.rs:636` vs `494`).
- **[Baixa] `TypeStyle.tracking` nunca é aplicado.** `components/mod.rs:32–36` (`type_style`) usa só `size/line/weight`; o campo `tracking` de `tokens.rs:204–295` é morto. Títulos `PAGE`/`DISPLAY` perdem o tracking negativo e `LABEL` perde `+0.06em`. (GPUI pode não expor tracking; nesse caso o token deveria ser removido/documentado.)
- **[Baixa] Durações fora de token / falso positivo.** `uiux scan` achou `Duration::from_millis(1500)` em `app.rs:899` e `views/settings.rs:510` — são TTL do check "Aplicado", não animação; rótulo `1500` deveria ser constante nomeada (ex.: `COPIED_FEEDBACK_TTL`).

### 1.2 Paletas dark/light e papéis semânticos

- **Bom:** papéis de cor seguem a §3.4 (`running` só em dot/sparkline; `accent.fill` restrito a primário; `danger.fill` em confirmação). Não há cor fora de papel identificada no código.
- **[Alta] Contraste WCAG AA falha no tema claro e em `bg_overlay` escuro.** Medido com `uiux contrast` sobre os tokens reais:
  - `text.muted` `#6B7688` sobre `bg.canvas` `#F2F4F8` = **4,17:1** (falha 4,5) e sobre `bg.raised` `#F8FAFC` = **4,39:1**; sobre `bg.active` `#E8ECF2` = **3,03:1**. O próprio doc §3.4 diz "não usar sobre `bg.canvas` no claro".
  - Usos: subtítulo do `page_header` sobre canvas (`patterns/page_header.rs:51`), `toolbar_count` (`patterns/toolbar.rs:58`), status bar (`patterns/app_shell.rs:77`), labels de grupo e contadores da sidebar (`patterns/sidebar.rs:100, 182, 205`), placeholders de busca em `bg.raised` (`components/search_field.rs:55–60`), placeholder de `input_box` (`components/input.rs:119`), `kbd` (`components/badge.rs:80`).
  - `text.muted` `#7D8899` sobre `bg.overlay` `#222833` = **4,12:1** (falha): rodapé da paleta (`patterns/command_palette.rs:168–170`), atalhos de menu (`components/menu.rs:60–64`), botão fechar de toast (`views/mod.rs:466`).
  - O teste de tokens (`tokens.rs:531+`) só valida `text_muted` sobre `bg_surface` (4,59/4,91) e não cobre `canvas`/`raised`/`overlay`/`active`; adicionar esses pares ao teste e trocar usos para `text.secondary` (ou token específico) resolve sem reinventar paleta.
- **[Baixa] `StatusTone::Danger` não é losango nem `!`**: é quadrado 8 px com raio 2 (`components/status.rs:45`), enquanto §4.5 pede losango/`!`; `starting/restarting` não têm arco, viram círculo cheio (`status.rs:56`). Forma+rótulo existem, então não é regressão grave.

### 1.3 Tipografia e fontes (GPUI)

- **[Média] Inter/JetBrains Mono não são embutidas nem têm fallback declarado.** `tokens.rs:200–201` só define as famílias por nome; `Cargo.toml` não inclui assets/fontes e `lib.rs`/`app.rs` não registram `add_fonts`. Em GPUI/cosmic-text, família ausente cai no default do sistema sem cadeia explícita (`Noto Sans`, `DejaVu Sans`). Em Fedora/Ubuntu limpos isso muda métricas e pode quebrar truncamentos; a §3.3 exige embutir (OFL-1.1). **[confirmar visual]**
- **[Baixa] Tracking ignorado (1.1)**; **11,5 px hardcoded** fora da escala de 12/11 (`badge.rs:43`, `status.rs:74/98`, `stat_card.rs:69`); `dialog_header` define 16 px sem `line_height` (`components/dialog.rs:51–52`).
- **[Média] Sem escala de fonte/zoom (100–200%).** Não há setting nem transformação de escala de fonte; a §7 pede 100–200% sem corte. `appearance` só tem tema/densidade/reduced motion locais (`views/settings.rs:304–430`).

### 1.4 Densidade comfortable/compact

- **Bom:** `Density` troca `row_h`, `toolbar_h`, `control_h`, `table_header_h`, `nav_item_h`, `menu_item_h` (`tokens.rs:342–399`), e as listas/toolbars usam esses helpers.
- **[Média] Densidade parcial.** Componentes ainda fixam alturas: abas 34 (`components/tabs.rs:15`), `inspector_header` 44 (`patterns/inspector.rs:38`), FileBrowser/PortForward rows 32 (`patterns/file_browser.rs:67`, `patterns/port_forward_list.rs:35, 63`), badges 20/chips 22/kbd 18 (`components/badge.rs:36, 57, 74`), `segmented` `control_h - 4` (`components/segmented.rs:41`); a fonte de célula não muda para 12,5/17 na compacta (§3.6). Na prática "compacta" só encolhe listas/toolbar, não a chrome toda. **[confirmar visual]**

### 1.5 Movimento / reduced motion

- **[Média] Tokens de movimento quase não são consumidos.** `Motion` só é lido em `components/skeleton.rs:20–26` (shimmer); não há `with_animation` para sidebar (`180 ms`), drawer, diálogo (`220 ms`), menu/tooltip (`140 ms`), toast (`160 ms`), switch (`90 ms`); `ease_standard` (`tokens.rs:409–441`) só é usado em teste. Hover/pressed são trocas instantâneas.
- **Consequência:** a opção "Reduzir movimento" (`views/settings.rs:411–427`) só desliga o shimmer do skeleton; o resto já não anima. Para o produto isso é aceitável como "estado atual", mas contradiz §3.8 e a tabela de tokens. Não há preferência do sistema lida (só setting local).

### 1.6 Elevação, raios e bordas

- **Bom:** raios seguem a escala (6/10/14/999); sombras usam `shadow_2xl`/`shadow_lg` do GPUI em diálogo/menu/toast; não há gradiente/glass/glow.
- **[Nota] Sombras do GPUI não equivalem aos níveis da §3.5** (`shadow_lg/2xl` default vs `0 6px 16px`/`0 16px 40px`), e o tooltip (`components/tooltip.rs:17–30`) não tem sombra nível 1. Cosmético; documentar ou tokenizar.
- **[Média] `dialog_card` usa `max_h(620 px)` fixo (`components/dialog.rs:31`)** em vez de `78vh`; com janela mínima 600 px o card é maior que a viewport (e diálogo de 840 px de largura não colapsa para 1 coluna em janelas estreitas). **[confirmar visual]**

---

## 2. Componentes e estados

Legenda: D=default, H=hover, A=active, F=focus, X=disabled, L=loading, E=error, S=selected, C=checked.

| Componente | O que existe | Lacunas reais (arquivo:linha) |
|---|---|---|
| **Button** | 6 variantes×3 tamanhos, H/A/X, `role=Button`, aria | **Ghost pinta `bg_surface`** (`components/button.rs:78, 135`) → em header/banner (fundo canvas/soft) vira bloco visível, não ghost. X usa `opacity(0.55)` além de `text.disabled` (`button.rs:148–149`) e mantém borda do variante; **sem L** (nenhum spinner/gerúndio no componente), **sem F real** (só `border_color` 1 px, `button.rs:154`; spec pede anel 2 px + offset 2 px); botões são `div` com `on_click` sem `track_focus`/`tab_stop` → foco por Tab/Enter não garantido **[testar runtime]**. |
| **IconButton** | size alvo mín. 28, aria_label, H/A/F | mesmo ghost; **sem tooltip na maioria dos usos** (só sidebar rail usa `with_tooltip`); `text_size=12` para glifo (`icon_button.rs:53`) → ícone visualmente menor que 16 da §4.6. |
| **Input / field** | valor/placeholder, mono, invalid, F, ajuda/erro | **Sem hover** (`border.strong`), **sem cursor/seleção/setas** (edição só no fim, `components/input.rs:27–87`, limitação documentada), **sem `aria_invalid`/`aria_describedby`** (`input.rs:123–129`), erro só por borda vermelha + `"! err"` (`input.rs:171`); foco só muda borda 1 px. |
| **SearchField** | ícone, placeholder, limpar, `Ctrl+F` kbd | hint `Ctrl+F` hardcoded (`components/search_field.rs:106`) e aparece mesmo com foco (spec: só sem foco); sem hover; foco só borda; largura fixa 280 nunca encolhe até 180 (`size::SEARCH_WIDTH`). |
| **Select** | trigger + menu + option | **Componente morto**: `select_trigger`/`select_option` sem nenhum uso (grep 0). Trigger sem hover/foco real; opções sem `focus_visible`. |
| **Checkbox / Radio** | 16 px, D/H, C, indeterminate; aria_toggled | **Radio sem uso** (cards de política em `settings_agents.rs:231–310` são markup próprio). Checkbox/Radio **sem F** (`checkbox.rs:34–45`), sem X visual no box, sem L/E; alvo 28 via label. |
| **Switch** | trilho 34×20, knob 16, aria | **Sem F, sem H, sem animação 90 ms** (`switch.rs:20–56`); knob troca `justify_start/end` sem transição; X só apaga rótulo, trilho continua "ativo"; sem tooltip. |
| **Tabs** | 34 px, underline 2 px na ativa, contador | **Sem F**, sem `role=TabList`/`tabpanel`, sem `←/→/Home/End` (roving); `tab_bar` sem scroll horizontal (`components/tabs.rs:9–19`). |
| **Segmented** | trilho + segmentos com contagem | **H sobrescreve o selecionado** (`components/segmented.rs:44, 53`): hover no segmento ativo troca `bg_active`→`bg_hover`, parecendo desmarcado. Sem F; `role=Button` + `aria_selected` em vez de radio/tab. |
| **Menu / context menu** | painel, item, atalho, separador, item danger | **Sem F/seleção por teclado**, sem ícones/check à esquerda (check cai no slot de atalho), sem submenu, **sem `max_h`/scroll** (`components/menu.rs:9–22`), sem clamp de viewport. `open_menu` fecha tudo com Esc, mas qualquer outra tecla é engolida (`app.rs:3224–3232`): não há setas/Enter/typeahead. |
| **Dialog** | scrim, card 440/520/680/840, header/body/footer, foco inicial no campo | `max_h(620)` fixo (1.6); **foco preso só via `focus_next` em Tab, sem trap real** (`app.rs:3184–3207`); sem `aria_description`; `×` sem F/tooltip; diálogo genérico não trata Tab/Esc além do root; `Enter` no submit ok. |
| **Toast** | card 340, 4 tipos, máx. 3, TTL 4/8 s | Sem entrada/saída animada, sem pausa hover/foco, sem "Mais N" (descarta os antigos em `app.rs:2640–2643`); ações tornam o toast persistente (`expires_at=None`, `app.rs:2627–2633`); **empilha em cima dos cartões de aprovação**: ambos absolutos no canto inferior direito (`views/mod.rs:97–104` bottom 40 vs `views/mod.rs:389–395` bottom 36). **[confirmar visual]** |
| **Banner** | 4 tipos, ícone, título/corpo, ações | Ações viram `Ghost` com fundo `bg_surface` dentro do banner colorido (1.1/Button) — ver `views/mod.rs:142–150`. Sem `×` embutido. |
| **Skeleton** | 6 linhas, shimmer, reduced-motion | **`aria_busy_placeholder` é no-op** (`components/skeleton.rs:48–62`): não expõe `aria-busy`; `skeleton_bar` vira barra cinza estática permanente em Stats/Visão geral (3.1). |
| **EmptyState** | título/corpo/ilustração glifo + compacta | Só variantes "vazio" e "sem resultado"; sem variante erro/sem permissão; ilustração é glifo `"▤"` (`empty_state.rs:24–30`), não a cápsula/camadas aprovadas; título da compacta em 14 px hardcoded (`empty_state.rs:67`). |
| **Progress** | determinada/indeterminada, `memory_tone`, label | **Indeterminada não anima** (`components/progress.rs:27–33`, segmento fixo de 30% que parece 30% real); sem `role=progressbar`/`aria-valuenow`; único uso real é PullImage (`views/dialogs.rs:291`). |
| **KeyValue** | label 96 px, mono, cópia com check | **Check nunca volta**: `copied_key` é setado em `app.rs:2666` e nunca limpo (sem TTL); `key_value_row` não quebra tokens longos (`overflow-wrap: anywhere` ausente, `components/key_value.rs:29–45`) → valores longos podem vazar/clipar; linhas de env/mount usam label vazio `""` (`views/containers.rs:957`), criando coluna vazia de 96 px. **[confirmar visual]** |
| **Tooltip** | tooltip nativo GPUI + `TooltipView` | Atraso 400 ms não configurado; sem sombra nível 1; **usado só na sidebar rail** (5 chamadas `with_tooltip`); nenhum tooltip em nome truncado de recurso nem em icon-buttons. |
| **Sparkline** | barras 64×20 | 30 barras de `1.5 px + gap 1` = 74 px > 64 px (`sparkline.rs:27–31`); sem tooltip de valores (spec §4.11); barras em vez de linha 2 px; `px(1.5)` fora da grade. **[confirmar visual]** |
| **CommandPalette** | 560 px, topo 80, fuzzy por termos, grupos, ações, atalhos | `Tab` avança item, não troca de grupo (`app.rs:2514–2521`); busca é substring de termos, não fuzzy; `max_h(380)` hardcoded; hover sobrescreve item ativo (`command_palette.rs:106–111`); sem `aria_position_in_set`; labels/grupos hardcoded pt-BR (seção 3). |
| **ApprovalDialog / Center** | `AlertDialog`, foco inicial Negar, Esc=Negar, barra de tempo, `aria_description`; cartões persistentes | **Countdown duplicado** na mesma linha (`approval_dialog.rs:94–116`); "Detalhes técnicos" não é expansível (`approval_dialog.rs:208–234`), comando/args longos sem wrap nem truncate; cartão repete o título duas vezes (`approval_center.rs:43–99`); card `role=Alert` ok; sem foco no dialog em si porque botões usam `track_focus` apenas nos dois botões. |
| **ConfirmDialog** | verbos+objeto+contagem, Cancelar foco inicial, frase só onde exige | **Caixa warning duplica a frase do corpo** ("Esta ação não pode ser desfeita." já está no body e é repetida em `confirm_dialog.rs:49–63` vs `191/243`); sem `aria_description`; sem handler de Enter no root (confirmar por teclado depende de clique/Enter no campo de frase) **`[testar runtime]`**. |
| **ResourceList/Row** | cabeçalho sticky, row 36/30, checkbox contextual, ações | **Hover sobrescreve seleção** (`patterns/resource_row.rs:54–68`): linha selecionada fica com cor de hover ao passar o mouse; `focused` pinta `border_1` em volta (muda espessura/realce e fica permanente na linha selecionada via `selected_container_id == id`, `views/containers.rs:515–516`); **sem `uniform_list`** (lista é `div` + scroll); sem `aria_activedescendant`/`aria-current`; ações sempre visíveis (ruído), não só no hover. |
| **LogView** | `code.bg`, mono 12/18, stderr danger, filtro local, timestamps/wrap | Não virtualizado (10k linhas em `div`s; cada tick de 1 s reconstrói tudo); `wrap=false` sem overflow-x/clip (`patterns/log_view.rs:76–84`); sem destaque de busca/contador, sem pílula "N novas linhas ↓"; vazio hardcoded ("Nenhuma saída ainda.", `log_view.rs:52`). |
| **Inspector** | painel 360/400, drawer em Containers, header 44, tabs, scroll | Header só tem nome+badge+`×`; **sem ação primária e sem `⋯`** (§4.9); sem resize handle (320–480) apesar do token; seções sem colapso persistido; `inspector_empty_hint` hardcoded (`patterns/inspector.rs:88`). |

---

## 3. Telas e fluxos

### 3.1 Início (`views/home.rs`)

- **[Média] Duas ações primárias iguais na mesma tela:** `+ Novo container` no header (`home.rs:28–39`) e `Novo container` primário em "Ações rápidas" (`home.rs:259–271`). Escolher uma (header fica com a primária; ações rápidas só secundárias) para cumprir "uma primária por contexto".
- **[Média] Cartões de contadores com tom de dashboard:** 5 cards `label + número 20px + contexto` (`home.rs:106–173`), com contexto redundante (`Volumes: 5 volumes`, `Redes: 4 redes`) e duplicando a status bar. A D14 pede Home operacional enxuta; considerar linha única de contadores ou StatCards só quando houver decisão associada.
- **[Baixa] Offline na abertura:** ilustração é glifo `"⚠"` 48 px (`home.rs:426–432`), não cápsula/camadas; botão de header continua ativo offline (abre diálogo de criação sem daemon).
- **[Baixa] Eventos recentes** usam cor como único canal de tipo (`home.rs:369–400`) e `age` largo 72 px fixo; nomes longos truncam sem tooltip.
- **Bom:** estado de carregamento com skeleton; tela offline com socket/causa/`Tentar novamente`/`Copiar diagnóstico`; ações rápidas coerentes com a paleta.

### 3.2 Containers + inspetor (`views/containers.rs`)

- **[Alta/Média] Toolbar de logs estoura o inspetor de 360 px.** `Seguir` + `Wrap` + `Timestamps` + input 160 + 2 icon-buttons em `flex` sem wrap (`containers.rs:1013–1140`, `log_toolbar` gap 8): soma > ~530 px; deve cortar/encolher texto. Reduzir para toggles compactos ("Seguir", ícone Wrap, relógio, busca que colapsa) ou permitir overflow-x. **[confirmar visual]**
- **[Alta/Média] 6 abas em 360 px:** `Visão geral · Logs · Stats · Terminal · Arquivos · JSON` (`containers.rs:820–830`) somam ~400 px em 13 px + padding 12; sem scroll horizontal (§4.8) e sem `flex_none`. Deve quebrar/clipar. **[confirmar visual]**
- **[Alta/Média] "Stats" com estados falsos:** `skeleton_bar(theme, "stats-line", 120.0, 8.0)` é renderizado **sempre**, mesmo com dados carregados (`containers.rs:1283`), parecendo carregamento eterno; o card "Disco" recebe `&[]` samples fixo (`containers.rs:1260–1273`) e mostra "Aguardando amostras…" permanentemente ao lado de valores reais. Somar com "Pausar/Retomar" sem chip "Pausado".
- **[Média] "⋯" da linha abre menu em coordenada fixa `(640, 280)`** (`containers.rs:715–722`), não junto à linha/botão; em outras larguras aparece longe ou fora do lugar. **[confirmar visual]**
- **[Média] Ações da linha:** 3 icon-buttons de 26→28 px dentro de coluna 90 px (3×28+2×4=92) (`containers.rs:631–724`, `636`); ícones são glifos `■ ▶ ≡ ⋯` sem tooltip (só `aria_label`), ações visíveis em toda linha. Cabeçalho tabela tem 90 px (`494`).
- **[Média] Truncamento/overflow:** `name_cell` trunca (`resource_row.rs:75–93`) sem tooltip de nome completo; `key_value_row` sem wrap para imagem/comando/redes/envs; JSON pretty em um único `div` sem wrap controlado (`containers.rs:1480–1490`) — risco de overflow horizontal. **[confirmar visual]**
- **[Média] Aba JSON em erro/ausente:** `raw.is_empty()` → skeleton para sempre (`containers.rs:1474`), sem estado "sem dados"/erro nem ação; Overview mostra skeleton + `Tentar novamente` mesmo durante carregamento (`containers.rs:975–990`).
- **[Baixa] Header do inspetor** não tem ação primária/`⋯` (§4.9); `Estado` do erro perde o código (`(137)`) no badge do inspetor (`containers.rs:340` usa `t_state`), enquanto a linha mostra `Erro (137)`.
- **[Baixa] `Seguir` desligado vira botão "Pausado"** (`containers.rs:1035–1038`): parece estado, não ação; especificar "Retomar"/"Seguir" com pill.
- **Bom:** hierarquia header/toolbar/lista/inspetor; skeleton de primeira carga; estados distintos de vazio/busca/filtro; barra de lote com Remover isolado em `DangerGhost`; seleção por projeto Compose; confirmação destrutiva coerente; linha "Parando…" via `pending_container_actions`; inspetor drawer em <1100 só em Containers.

### 3.3 Imagens, Volumes, Redes (`views/images.rs`, `volumes.rs`, `networks.rs`)

- **[Média] Inspetor ausente em compacto / sem drawer:** só renderizam inspetor com `wide && inspector_open` (`images.rs:436`, `volumes.rs:365`, `networks.rs:368`); entre 960–1099 não há drawer (diferente de Containers e da §2.2, que inclui Imagens/Volumes/Redes). Além disso, o conteúdo do inspetor não tem header/`×` com nome+ações como em Containers.
- **[Baixa] Vazios de filtro sem ação:** Volumes (`volumes.rs:231–237`) e Redes (`networks.rs:222–228`) mostram `empty_state_compact` sem botão "Limpar filtros" (Containers/Imagens/Auditoria têm). Dead end inconsistente.
- **[Baixa] Glifos de linha:** `⌫` como "Remover imagem" (`images.rs:128–134`, também volume) é semanticamente backspace; `⌘` como SSH em Máquinas (`machines.rs:427`) é símbolo macOS — confunde no Linux. **[confirmar visual]**
- **Bom:** filtros segmentados com contagens; prune com prévia/confirmação e frase só em volume; diálogo de rede com validação CIDR/gateway; "Ver containers" em uso; tabelas com alinhamento numérico mono à direita.

### 3.4 Máquinas + Detalhe (`views/machines.rs`, `machine_detail.rs`)

- **[Alta/Média] Header do detalhe da máquina acumula 6 controles, incluindo destrutivo inline:** `[status][Parar/Iniciar][SSH][Clonar][Editar recursos][Excluir…]` (`machine_detail.rs:191–235`). Viola §4.3/§5.5 (ações secundárias no `⋯`; destrutiva isolada) e aperta o header de 56 px com nome longo/en-US. Mover Clonar/Editar/Excluir para `⋯`.
- **[Média] "⋯" da lista abre menu em `(700, 260)` fixo** (`machines.rs:459–466`), mesmo problema de Containers.
- **[Média] Visão geral com estados falsos:** `skeleton_bar("machine-overview-bar", 120, 6)` sempre visível (`machine_detail.rs:647`); card Disco com `&[]` (`machine_detail.rs:390`) → "Aguardando amostras…" eterno. 
- **[Média] Abas Arquivos/Logs sem estado de erro:** `machine_files_error`/`machine_logs_error` não existem; falha de listagem/console fica indistinguível de "Pasta vazia"/vazio. Logs da máquina sem toggle "Seguir" (só botão Atualizar) e sem busca; tabela de portas sem linha de cabeçalho de colunas (`patterns/port_forward_list.rs:11–56`) e coluna host→guest de 64 px sem truncate (pode invadir a coluna Protocolo). **[confirmar visual]**
- **[Baixa] `format!("Remover porta {host_port}")`** hardcoded (`machine_detail.rs:869`) e badges `"fixo"/"localhost"/"⚠ LAN"` hardcoded (`port_forward_list.rs:45, 81, 83`).
- **Bom:** breadcrumb + `Esc` volta; estado de máquina com shape+pílula; snapshots com confirmação; PortForwardList com aviso LAN e ações sem confirmação (reversível); `Restaurar/Remover` coerentes; criação em 2 colunas com validação RFC 1123/recursos.

### 3.5 Configurações (`views/settings.rs`, `settings_agents.rs`)

- **[Média] Linhas com controles demais:** valor + `Editar` + `Restaurar padrão` visíveis (`settings.rs:566–601`) competem por largura com label/descrição no conteúdo de 760 px (e menos em 1100–1280 com sidebar); `Restaurar padrão` deveria morar em `⋯` ou só aparecer em hover/foco; testar en-US (+35%). **[confirmar visual]**
- **[Média] Cards de política com estado selecionado errado no hover:** `bg_selection` + `.hover(bg_hover)` (`settings_agents.rs:246–257`) → passar o mouse no card selecionado "desmarca" visualmente; `role=RadioButton` com `aria_selected` em vez de `aria_toggled` (`settings_agents.rs:236–237`); sem `focus_visible`.
- **[Média] Divisor de configurações usa `Role::Tab` sem TabList e sem foco** (`settings.rs:111–143`); hover sobrescreve selecionado (mesmo bug).
- **[Baixa] "Requer reinício" no Servidor MCP local** (`settings_agents.rs:100–106` passa `restart_required=true`): o switch é aplicado na hora via `request_mcp_toggle`; badge enganoso.
- **[Baixa] Tema duplicado:** segmented Sistema/Escuro/Claro + label textual do tema atual ao lado (`settings.rs:313–371`), redundante; tema/densidade/reduced-motion locais não mostram "Aplicado" (só settings do daemon).
- **Bom:** aplicação imediata, badge "Requer reinício", busca global, consentimento para ativar MCP, frase `LIBERAR TUDO`, aviso "aprovação não é sandbox", clientes com copiar comando/config, conexões com revogar.

### 3.6 Agentes/Auditoria (`views/agents.rs`)

- **[Média] Inspetor de 360 px sempre visível em ≥1100**, mesmo sem seleção (`agents.rs:272` e `575`), roubando espaço da tabela e ignorando `Ctrl+Shift+B` (não checa `inspector_open`). Comportamento diferente de Imagens/Volumes/Redes.
- **[Alta/Média] Auditoria limitada a 500 linhas sem aviso:** `filtered.iter().take(500)` (`agents.rs:555`) e lista não virtualizada; o contador/`total` não indica truncamento — eventos somem silenciosamente acima de 500. Combinado com re-render 1 Hz (seção 4), é o pior cenário de desempenho.
- **[Baixa] Toolbar de Auditoria densa** (busca 280 + 4 segmentos + filtro de agente + Exportar + Seguir; `agents.rs:389–430`) estoura a largura em ~960–1100. **[confirmar visual]**
- **[Baixa] Vazio de Conexões sem CTA** (`connections_empty`: só título/corpo, sem botão "Configurar").
- **Bom:** faixa de aprovações pendentes com countdown e Revisar/Negar/Negar todas; banner de acesso total; chip de política; tabela de conexões com escopo/revogar; inspetor de auditoria com campos redigidos e "Copiar evento"/"Abrir recurso"; exportação JSONL redigida; hierarquia clara.

### 3.7 Primeiro uso, paleta, F1 e diálogos (`views/first_run.rs`, `patterns/command_palette.rs`, `views/dialogs.rs`)

- **[Média] Primeiro uso reaparece em todo lançamento:** `show_first_run: true` no `AppModel::new` (`app.rs:668`) e nunca persistido; não há leitura de flag/setting para pular. O overlay com scrim cobre o app inteiro a cada abertura.
- **[Média] F1 lista atalhos que não existem e omite outros:** `Shift+F10` está na folha (`first_run.rs:156`), mas **não há handler `f10` em lugar nenhum** (grep zero). A folha ignora `↑↓ Home End PgUp PgDn`, `Shift+setas`, `Space`, `Ctrl+A`, `Enter`, `Tab` em aprovação e `←/→` em abas (§2.6). Atalhos de tecla única `r` (`app.rs:3395`) e `/` (`app.rs:3389`) não estão listados; `Backspace` dispara remoção (`app.rs:3548`) apesar de a folha só mostrar `Delete` — risco de remoção acidental com diálogo inesperado.
- **[Média] Paleta com tudo em pt-BR hardcoded:** labels/grupos ("Ações", "Ir para", "Início", "Novo container"…) em `app.rs:2202–2304`, placeholder `"Digite um comando ou recurso…"` (`command_palette.rs:32`), dica de rodapé montada com `format!` (`command_palette.rs:171–183`). Em `en-US` a paleta continua em português.
- **[Baixa] Paleta `Tab` não alterna grupo** (só desce item, `app.rs:2514–2521`); sem `aria_position_in_set`; `Esc`/`Enter` corretos; ação destrutiva só com seleção e abre confirmação (bom).
- **[Média] Menus de toolbar com posição fixa:** `window_w = 1200.0` e `y = 108.0` (`app.rs:2774–2785`) — dropdowns de ordenação/projeto/agente abrem em posição errada fora de 1200 px; somado a `640/280` e `700/260` das linhas. **Correção:** ancorar no retângulo do gatilho/linha (bounds) ou, no mínimo, usar `window.viewport_size()` e clampar `x/y` para o menu não sair da tela; `menu_panel` com `max_h` + `overflow_y_scroll`.
- **[Baixa] Formulários:** grades de 2/3 colunas fixas (`dialogs.rs` NewContainer/NewNetwork/EditMachine) sem colapso <560 px; `segmented_driver` dedicado (`dialogs.rs:895–957`) duplica `components/segmented.rs` com altura/estilo próprios; botão `×` e Cancelar continuam ativos durante operação (PullImage `busy` só desabilita submit; fechar deixa o job rodando). `PullImage` mostra progresso indeterminado estático + "Puxando camadas…" (sem animação/cancelar).
- **Bom:** confirmação destrutiva com verbo+objeto+contagem, foco inicial em Cancelar (ou frase), `danger.fill` à direita; validação inline + banner "Verifique o formulário" + foco no primeiro campo inválido; `Esc` cancela; `Enter` envia no campo; copy destrutiva idêntica à §6.4; nenhum toast para validação/cópia.

---

## 4. Desktop/Linux/niri e GPUI

- **Bom:** `app_id = dev.podstack.PodStack`, janela 1280×800 centrada, mínimo 960×600 (`lib.rs:36–58`), features Wayland+X11 em `Cargo.toml`; modificadores Linux (`Ctrl`); título nativo GPUI; sidebar rail em <1100 e drawer do inspetor em Containers; sem imitar chrome de macOS.
- **[Alta] `F6`/`Shift+F6` não faz nada:** `cycle_panel` só altera `active_panel` (`app.rs:3119–3131`), campo que não é lido em nenhum render/foco (grep: só `app.rs:525, 656, 1457, 3120–3130`). Remover do doc/F1 ou implementar foco real por painel.
- **[Alta] `Shift+F10`/tecla Menu inexistente** (seção 3.7); menu de contexto só por clique direito ou botões `⋯`; sem alternativa de teclado para ações de linha (contradiz §4.4 e a própria folha F1).
- **[Alta] Foco/teclado frágil:** `focus_visible` existe em 6 pontos (`button.rs:154/205`, `icon_button.rs:63`, `input.rs:146`, `select.rs:56`, `search_field.rs:40`) e só troca `border_color` de 1 px (sem anel 2 px + offset 2 px). Não há `focus_visible` em checkbox/switch/tabs/segmented/menu/option/nav/status bar/cards; a maioria dos botões não tem `track_focus`/`tab_stop`; `confirm`/`approval` tratam apenas Esc/Tab no root (`app.rs:3184–3207`), sem Enter/Espaço para ativar o botão focado. **[testar runtime]**
- **[Média] Performance visual:** `on_tick` roda a cada 1 s e chama `cx.notify()` incondicionalmente (`app.rs:770–778, 893–929`), reconstruindo a árvore inteira (inclusive até 10.000 linhas de log e 500 linhas de auditoria) mesmo ocioso; listas usam `div`+scroll; `virtual_list` existe mas nunca é usado (`patterns/resource_list.rs:54–63`); `log_body` anexa todas as linhas filtradas a cada render (`log_view.rs:55–85`). `cargo`/frame não medidos.
- **[Média] Adaptação:** `dialog_card` `max_h(620)` > 600 px de janela mínima (1.6); inspetor drawer só em Containers (3.3/3.6); toolbar de `Auditoria`/Containers sem encolher busca (280 fixa) e sem wrap; sem persistência de tamanho/posição/maximizado da janela; sem escala de fonte 100–200% (`settings.rs` só tema/densidade/motion); `System` theme depende de `window.appearance()` lido no render (coberto pelo tick de 1 s, sem observer dedicado).
- **[Nota] Bandeja/instância única ausentes** (documentado em `14-gui.md`): fechar a janela encerra o app (`lib.rs:30–35`), não há `ksni`/tray, nem lock de instância única, nem notificação de aprovação fora do app. Como aprovações expiram por negação em 120 s, um pedido pode expirar sem o usuário ver — decisão de produto pendente, não bug de código.
- **[Nota] Alt+1…7 pode conflitar com atalhos de workspace do niri** (Alt+1..9 é padrão comum); validar em niri real e oferecer remapeamento/alternativa (fase 2 já prevê configurável).
- **[Nota] IME ausente** (documentado em `14-gui.md` e `input.rs:4–6`): edição por `on_key_down`, sem cursor/seleção/IME; limitação relevante para quem digita em pt-BR/en-US com acentos compostos e para navegação com setas.
- **[Nota] Sem `role=Main`/landmarks de página**; sidebar usa `aria_selected` em `Button` em vez de `aria_current="page"`; `ListBox` sem `aria_activedescendant`; `TabList` inexistente. AccessKit tem papéis básicos, mas a árvore não reflete os padrões ARIA da §7.

---

## 5. Direção "console de bancada" e anti-padrões

- **Alinhado:** sem gradientes, glass, blur, glow, sombra colorida, emoji como ícone, hero/onboarding de marketing, card dentro de card decorativo, monograma P, esfera/órbita/baleia. Paleta grafite+índigo+ciano, mono para dados, tabelas densas e inspetor lateral entregam bem a metáfora terminal+tabela+inspetor. Copy destrutiva e de agentes é específica e técnica.
- **[Média] Ruído de status/badges em Agentes:** header com pill de status + chip de política + Configurar; + banner acesso total + faixa de aprovações + abas + status bar com MCP + acesso total + aprovações (pode somar 3 avisos simultâneos do mesmo tema). Não é "badge em tudo" ainda, mas o mesmo estado (acesso total/pendências) aparece em 4 superfícies ao mesmo tempo; revisar redundância após uso real.
- **[Média] Home com cara de dashboard** (5 cards numéricos + eventos) contraria parcialmente "terminal+tabela+inspetor, não dashboard SaaS"; D14 justifica contadores, mas remover contexto redundante e o CTA duplicado aproxima da direção.
- **[Média] Estados "falsos" quebram a honestidade do console:** skeleton permanente (Stats/Máquina), "Aguardando amostras…" no Disco, check de cópia eterno, `aria_busy` no-op, auditoria truncada em 500 sem aviso. Usuário não confia no que vê.
- **[Média] Densidade inconsistente:** listas 36/30 corretas, mas abas 34, inspetor 44, file/port rows 32 e badges 20/22 fixos; larguras de coluna hardcoded em px e repetidas entre header/linha; tipografia 11,5 px fora de token. Percebe-se "grades manuais" em vez de ritmo único. **[confirmar visual]**
- **[Média] Truncamento sem saída:** 31 usos de `truncate()`, mas tooltip só na sidebar rail; nomes de container/imagem/máquina/volume longos ficam cortados sem caminho para o valor completo (spec exige tooltip); `token` de overflow-wrap no inspetor ausente.
- **[Baixa] Terminologia/copy:** `Wrap`/`Timestamps`/`Stats`/`JSON` são termos técnicos canônicos, mas `"Pausado"` como rótulo de botão de toggle (logs/auditoria), `"Status do engine"` vs `"STATUS"`, `"Revisar a próxima"` vs `"Revisar"`, `"Erro"` no badge do inspetor vs `"Erro (137)"` na linha. Alinhar ao glossário §6.2/§6.5.
- **[Baixa] Microcopy duplicada:** frase "Esta ação não pode ser desfeita." no corpo + caixa warning do confirm; countdown duas vezes no header do approval; título repetido no card de aprovação.

---

## 6. Top 10 achados priorizados

| # | Sev. | Achado | Evidência | Correção concreta |
|---|---|---|---|---|
| 1 | **Alta** | `Shift+F10`/menu de teclado inexistente; menus sem setas/Enter/typeahead e sem clamp/scroll | `views/first_run.rs:156`; grep `f10` = 0; `app.rs:3224–3232`; `components/menu.rs:9–22`; `views/dialogs.rs:960–1007` | Handler `Shift+F10`/`Menu` abrindo contexto na linha focada; estado `menu_index` no `AppModel`; ↑↓/Home/End/Enter/Esc/typeahead; `max_h` + `overflow_y_scroll`; clamp x/y à viewport; focar menu e devolver foco ao gatilho |
| 2 | **Alta** | `F6`/`Shift+F6` é no-op e foco visível quase não existe | `app.rs:3119–3131, 3368–3372` (`active_panel` nunca lido); `focus_visible` só em 6 componentes e só `border_color` 1 px; `components/checkbox.rs:34–45`, `switch.rs:20–56`, `tabs.rs:32–58`, `segmented.rs:33–53` | Implementar anel 2 px `focus_ring` + offset 2 px (helper `focus_ring`), `focus_visible` em todos os interativos, `track_focus`/`tab_stop` nos botões e ativação Enter/Espaço; F6 move foco real (sidebar→lista→inspetor) e pinta o painel ativo |
| 3 | **Alta** | Contraste AA falha no tema claro (`text_muted` em canvas/raised/active) e no overlay escuro | `uiux contrast`: 4,17 / 4,39 / 3,03 / 4,12; `patterns/page_header.rs:51`, `patterns/app_shell.rs:77`, `patterns/toolbar.rs:58`, `patterns/sidebar.rs:100`, `components/search_field.rs:55`, `patterns/command_palette.rs:168`, `components/menu.rs:61` | Trocar esses usos para `text.secondary` (ou criar `text.muted.on-canvas` só claro); adicionar pares muted/canvas, muted/raised, muted/overlay, muted/active aos testes de tokens (`tokens.rs:531+`); rodar `uiux contrast` em CI |
| 4 | **Alta** | Re-render integral 1×/s + listas/logs/auditoria sem virtualização + corte silencioso em 500 eventos | `app.rs:770–778, 893–929`; `patterns/log_view.rs:55–85`; `patterns/resource_list.rs:54–63` (não usado); `views/agents.rs:555` | `on_tick` só notifica quando algo visível muda (contadores/relógio de 1 s isolado); usar `uniform_list` em Containers/Imagens/Volumes/Redes/Máquinas/Auditoria/Logs; log incremental (append) com limite e aviso; remover `take(500)` ou exibir "mostrando 500 de N" + paginação |
| 5 | **Média** | Menus posicionados em coordenadas fixas (640/280, 700/260, 1200/108) | `views/containers.rs:718`; `views/machines.rs:461`; `app.rs:2775–2780` | Guardar `bounds` do gatilho/linha no `OpenMenu` (ou usar `window.viewport_size()` e posição do clique) e clampar; abrir acima/abaixo conforme espaço |
| 6 | **Média** | Estado selecionado/hover e ghost quebrados | `components/button.rs:78, 135` (ghost com `bg_surface`); `patterns/resource_row.rs:54–68`; `patterns/sidebar.rs:142–159`; `views/settings.rs:119–137`; `components/segmented.rs:44–53`; `views/settings_agents.rs:246–257`; `patterns/command_palette.rs:106–111` | Ghost com fundo transparente (sem `bg`/borda); aplicar hover só quando `!selected` ou usar cor de hover própria de seleção; teste visual de cada estado |
| 7 | **Média** | Clipping/overflow provável em 360 px e toolbars compactas | `views/containers.rs:1013–1140` (log toolbar ~530 px), `820–830` (6 abas ~400 px), `631–724` (coluna 90 px vs 92 px de ações); `views/agents.rs:389–430`; `patterns/sparkline.rs:27–31` (74>64); `components/dialog.rs:31` (620>600) | Toolbar de logs compacta/colapsável; abas com scroll horizontal/fade; coluna de ações 96 px ou ícones 24; sparkline desenhar por `canvas()`/limitar barras; `max_h(78vh)` calculado da viewport; **confirmar visual** |
| 8 | **Média** | i18n incompleta: português hardcoded em superfícies visíveis | Sidebar `patterns/sidebar.rs:108–113`; paleta `app.rs:2202–2304` e `command_palette.rs:32, 171–183`; busca `app.rs:2730–2741`; abas `app.rs:101–110, 133–142`; `patterns/inspector.rs:88`; `patterns/log_view.rs:52`; `patterns/file_browser.rs:57`; `patterns/port_forward_list.rs:43–54, 81–83`; `ApprovalVm::title` `backend/view_models.rs:1715–1720`; `status_label` `460–467`; toasts/announce `app.rs:2608, 2667` | Envolver em `t!` com chaves canônicas (adicionar em `locales/pt-BR.json` e `en-US.json`) ou derivar de helpers i18n existentes; adicionar teste/checagem que falhe em string literal de UI fora de `t!`; testar locale `en-US` com pseudo-locale |
| 9 | **Média** | Estados falsos/enganosos: skeleton permanente, "Aguardando amostras…" no Disco, check de cópia eterno, `aria_busy` no-op | `views/containers.rs:1283, 1273, 1474`; `views/machine_detail.rs:647, 390`; `app.rs:2666` (`copied_key` sem reset); `components/skeleton.rs:48–62` | Remover `skeleton_bar` fixo; só mostrar sparkline/espera quando houver série real (ou omitir bloco do Disco); limpar `copied_key` por TTL no `on_tick` (1,2 s); expor `aria-busy` real (ou remover a trait morta) |
| 10 | **Média** | Ações primárias/destrutivas fora de lugar + overhead de primeiro uso + inspetor inconsistente | `views/machine_detail.rs:191–235` (6 ações com `Excluir…` inline); `views/home.rs:28–39 vs 259–271` (2 primárias); `app.rs:668` (`show_first_run` sempre true); `views/agents.rs:272, 575` (inspetor sempre); `views/images.rs:436`, `volumes.rs:365`, `networks.rs:368` (sem drawer) | Mover Clonar/Editar/Excluir para `⋯` no detalhe da máquina; Home com uma única primária; persistir "primeiro uso concluído" (setting/arquivo) e só exibir na primeira execução; unificar regra de inspetor (`inspector_open` + drawer <1100) para todas as telas |

### Quick wins (baixo risco, alto ganho)

1. Handler `Shift+F10` + navegação de menu por setas/Enter/Esc + clamp de posição (achados 1 e 5) — ~1 arquivo (`app.rs` + `menu_overlay`).
2. Ligar `F6` ao foco real ou remover da folha F1/docs; adicionar `Enter` em `confirm`/`approval`; parar de listar `Shift+F10`/`F6` enquanto não implementados.
3. Corrigir usos de `text_muted` no claro/overlay (achado 3) e adicionar pares ao teste de tokens.
4. Ghost transparente + hover que não apaga seleção (achado 6).
5. Remover skeleton bars fixos, `&[]` do card Disco e resetar `copied_key` (achado 9).
6. Remover CTA duplicado da Home; mover ações secundárias do detalhe da máquina para `⋯`; corrigir `max_h` do diálogo; persistir primeiro uso.
7. Envolver strings hardcoded em `t!` (achado 8) — mecânico, mas exige catálogo en-US.
8. `aria_label` + tooltip em icon-buttons e nomes truncados; trocar glifos ambíguos (`⌫`→"Remover" com ícone lixeira, `⌘`→SSH) quando houver biblioteca.

### Refatorações (maior esforço, necessárias para escala)

- Camada de performance: virtualização (`uniform_list` em todas as listas/logs/auditoria) + render incremental + eliminação do `notify` por segundo; medir frame time com 2 000 linhas/10k logs.
- Camada de foco/teclado: gerenciador único de foco (modal trap + retorno ao gatilho + foco inicial), ativação por Enter/Espaço em botões/menus, roving focus em tabs/select/segmented, remoção de `focus_next` como "trap".
- Consolidação do kit: remover `select`/`radio` mortos ou usá-los; unificar `segmented_driver` em `components/segmented`; implementar `Tabs` com `TabList`/painéis; centralizar colunas/larguras em tokens por tela; aplicar `tracking`/tipografia real.
- Sistema de movimento: `with_animation` para as durações da §3.8 com `reduced motion` de verdade; preferência do sistema quando disponível.
- i18n completo + revisão de en-US com texto 35% maior; teste de pseudo-locale e de strings hardcoded.
- Bandeja/instância única/janela persistente/fontes embutidas/zoom/escala de fonte e DPI (requer decisões e runtime).

### O que está BOM (manter)

- Tokens de paleta dark/light fiéis à §3.4, com testes de contraste para pares semânticos principais e helpers `passes_aa_text/control`.
- Estrutura shell/lista/inspetor coesa, densidade 36/30 via tokens, sidebar rail, status bar com MCP/aprovações/acesso total.
- Copy de confirmações destrutivas com verbo+objeto+contagem, frase apenas em `LIBERAR TUDO`/`remover tudo`, foco inicial em Cancelar/Negar, `Esc`=Negar em aprovação, sem "Desfazer" falso.
- Paleta de agentes com consentimento explícito, fila única de aprovações (diálogo modal + cartões persistentes + banner), auditoria redigida, política em cartões, aviso "aprovação não é sandbox".
- Estados vazios/compactos com ações na maioria das telas, skeletons de primeira carga (exceto os falsos), banners offline/erro/recursos parciais com Tentar novamente.
- Respeito clean-room e ausência de gradientes/glass/glow/ícones de marca de terceiros; `app_id`, features Wayland/X11 e tamanhos de janela corretos.
- Cobertura de testes unitários pura dos tokens/formatação/validação/seleção/filtros/i18n; i18n catalogado com 598 chaves em pt-BR e en-US (quando usado).

---

## 7. Não verificado / precisa de confirmação visual ou de runtime

- **Screenshots/aparência (confirmar visual):** ghost buttons em header/banner; linha selecionada + hover + anel de foco; abas do inspetor e toolbar de logs em 360 px; toolbar de Auditoria em 960/1100; barras da sparkline; coluna de ações 92 px dentro de 90; menus em `(640,280)`, `(700,260)`, `(1200,108)` em janelas 960/1280/1920; truncamentos de nomes/imagens/envs/JSON; legibilidade de `text_muted` no claro/overlay; tamanho/posição dos glifos se Inter/JetBrains não estiverem instaladas; altura de diálogo 620 em janela 600.
- **Runtime/teclado (testar):** ativação por Enter/Espaço em `div[role=Button]` focados (confirm/approval/menu); trap de foco em diálogos; `Shift+F10`; `F6`; foco inicial/retorno após fechar diálogo; Alt+1…7 sob niri; Tab order da sidebar/header/lista/inspetor.
- **Ambiente:** DPI 125–200% e escala de fonte (não há zoom/escala implementada); Wayland fractional scaling; IME (não implementado); `reduced motion` do sistema (só shimmer reage); leitor de tela (AccessKit/Orca) e `role=Main`/landmarks.
- **Desempenho:** frame time com 10k linhas de log e 500 linhas de auditoria (não medido; sem runtime); confirmar que `on_tick` de 1 s re-renderiza a árvore inteira sob carga.
- **Scripts:** `uiux inventory` (70 arquivos, 63 achados heurísticos), `uiux scan` (copy-generic 17 — maioria rótulo de estado "Erro"/parsers; duration-long 3 — TTL 1500 ms/formatos; emoji-icon 15 — glifos reais; px-off-grid 28 — larguras hardcoded), `uiux contrast` (pares citados na seção 1.2). `uiux tokens` não rodado (não há `.uiux.json`/`tokens.json` no repo). Nenhum build/test executado nesta auditoria (sem alteração de código).

---

## 8. Ondas de correção sugeridas

1. **Onda 1 — confiabilidade percebida (P1, ~1–2 dias):** Shift+F10/menu teclado, Enter em confirm/approval, F6 real ou remoção da folha, contraste `text_muted` no claro/overlay, ghost transparente, hover×selected, remover skeletons fixos/"Aguardando amostras…"/`copied_key` eterno, `max_h` do diálogo, fim da duplicidade de CTA na Home e ações destrutivas inline no detalhe.
2. **Onda 2 — consistência e i18n (P2, ~3–5 dias):** completar `t!` nas superfícies visíveis e revisar en-US; unificar `segmented`/usar ou remover `Select`/`Radio`; tooltips em ícones/nomes truncados; abas e toolbar de logs compactas com scroll/fade; clamp de menus; drawer de inspetor para Imagens/Volumes/Redes e gate de `inspector_open` em Agentes; teste de contraste ampliado e teste de strings hardcoded.
3. **Onda 3 — arquitetura de UI (P2/P3, ~1–2 semanas):** virtualização + render incremental (sem `notify` de 1 Hz); gerenciador de foco/modal trap; sistema de movimento com reduced motion real; biblioteca de ícones SVG (Lucide + cápsula/camadas aprovadas); fontes Inter/JetBrains embutidas com fallback; zoom/escala de fonte e DPI; persistência de janela/tema/densidade/motion; primeiro uso persistido; decisões de bandeja/instância única.
