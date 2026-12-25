# 16b — Auditoria estática de acessibilidade, teclado e i18n (GUI GPUI)

> Escopo: `crates/podstack-gui/src` (Rust + GPUI 0.3), `locales/{pt-BR,en-US}.json`,
> `src/theme/tokens.rs`, confrontados com `docs/port/05-design-system.md` §2/§6/§7,
> `docs/port/14-gui.md` e `docs/port/08-agentic-mcp-skill.md` §6.
> Método: revisão estática + `uiux inventory/scan/contrast` + cálculo WCAG próprio +
> checagem Python dos catálogos. **Não é runtime**: nenhuma janela/screenshot/Orca/teclado
> real foi exercitado; itens de runtime estão marcados **[verificar em runtime]**.
> Severidade: **Alta** (bloqueia; ~P0–P1), **Média** (~P2), **Baixa** (~P3), **Nota**.

## 0. Resumo executivo
A base é boa em catálogo (598 chaves por idioma, 0 divergência de chaves/placeholders), nos
pares principais de contraste e na copy de confirmação destrutiva. Porém a interação é
**predominantemente mouse-only**: 197 `on_click` contra 18 `focus_handle`/`track_focus`;
botões, sidebar, abas, switches, checkboxes, rádios, segmentos, menus e ícones são `div` com
`role` e `on_click`, sem foco nem ativação por Enter/Espaço. Em **en-US**, partes centrais
seguem em português (sidebar, abas, paleta, auditoria, aprovações) e a frase de confirmação
é incompatível com o texto da UI. A aba JSON/Copiar JSON mostra `raw_pretty` com `Env` sem
redaction, e os itens de §7 (fonte 100–200%, focus ring 2 px, F6, Shift+F10, aria-current,
aria-busy, aria-invalid, progressbar) não existem no código.

## 1. Acessibilidade (papéis, foco, contraste, alvos)

### 1.1 Alta — Controles interativos sem foco de teclado nem ativação
- `components/button.rs:123-157,174-208`: `role(Button)` + `.on_click(...)` (anexado pelos
  chamadores), **sem** `track_focus`, `on_key_down` ou ação AccessKit. `icon_button.rs:34-63`,
  `checkbox.rs:22-58,70-108` (radio), `switch.rs:19-52`, `select.rs:34-59`,
  `segmented.rs:31-58`, `tabs.rs:29-46`, `menu.rs:40-63`, `breadcrumb.rs:17-31`,
  `key_value.rs:65-85` (copiar), `sidebar.rs:124-167,303-333` e `views/mod.rs:321-373`
  (status bar clicável) repetem o padrão. `views/settings.rs:95-120,390-430` (nav,
  densidade/reduced-motion) e `views/settings_agents.rs:232-260` (cartões de política) idem.
- Impacto: WCAG 2.1.1/2.1.3; usuário só-teclado não troca categoria em Configurações, não
  alterna switch, não filtra por status, não abre menu de ordenação, não clica “Copiar”,
  “Atualizar”, ações de lote, revogar conexão nem troca abas. Em leitor de tela, `role=Button`
  sem ação de teclado/AccessKit também não é acionável.
- Correção: kit com `track_focus` + `tab_stop`/Enter-Espaço (helper único
  `activatable(...)`) mantendo `on_click` para ponteiro; expor ação de clique no AccessKit;
  listas com roving focus/`aria-activedescendant`. Smoke: Tab alcança
  sidebar→toolbar→lista→inspetor→status bar.

### 1.2 Alta — Modais sem foco preso/retorno e botões de decisão sem ativação
- `app.rs:3184-3235`: blocos de `approval_dialog_open`, `confirm` e `dialog` tratam só `Esc`
  (e `Tab` via `window.focus_next` em aprovação/confirmação); `Dialog` não trata `Tab`;
  `Shift+Tab`/`focus_previous` não existe; não há trap real (Tab pode sair para o root atrás
  do scrim). `window.focus_next` é chamado **sem** `stop_propagation`, podendo avançar duas
  vezes **[verificar em runtime]**.
- `app.rs:1685-1689,1799-1803,2530-2551`: fechar diálogo/confirmar/aprovar envia foco para
  `FocusTarget::Root`, não ao gatilho que abriu o overlay (contraria `05-design-system.md:699`
  e WCAG 2.4.3).
- `approval_dialog.rs:63,84` e `confirm_dialog.rs:130,139` usam `track_focus` nos botões,
  mas não há handler de Enter/Espaço para acioná-los; na aprovação o handler raiz só faz
  `Esc` (negar) e `Tab`; na confirmação sem frase, `Enter` só funciona no input de frase
  (`confirm_dialog.rs:68-100`). **[verificar em runtime se `on_click` dispara com teclado]**;
  pelo código, Permitir/Negar/Confirmar não têm ativação de teclado.
- `aria-modal`/`aria-describedby` ausentes em `Role::Dialog`/`AlertDialog`:
  `views/dialogs.rs:884-885`, `confirm_dialog.rs:173-174`, `approval_dialog.rs:242-244`,
  `command_palette.rs:129-130`. `first_run.rs:118-121,198-199` não pedem foco inicial.
- Correção: componente `Modal` com foco preso (Tab/Shift+Tab só dentro), `aria_modal`, foco
  inicial definido, retorno ao `FocusHandle` do gatilho (guardar no `open_*`), Enter/Espaço
  acionando o botão focado. `Esc` sempre fecha/cancela; em perigo, foco inicial em
  Cancelar/Negar (já é a intenção em `app.rs:1670-1679`).

### 1.3 Alta — Foco visível 1 px/sem offset e foco de lista que sai da viewport
- `components/button.rs:154,205`, `input.rs:146`, `search_field.rs:40`, `icon_button.rs:63`,
  `select.rs:56` só trocam `border_color` de borda de 1 px; sem anel de 2 px nem offset
  (`05-design-system.md:699` exige 2 px + 2 px). `patterns/resource_row.rs:57-64` usa
  `border_1().border_color(focus_ring)` — 1 px — e como `focused` também fica verdadeiro
  após clique de mouse, o “anel” aparece no mouse (contraria “visível apenas em foco de
  teclado”).
- `views/containers.rs:252-256` e demais listas não chamam `scroll_to_reveal`/similar (0
  ocorrências em `src/`). Com muitas linhas, setas movem o foco para fora da viewport. `selection.rs:125-130`:
  quando `focused` é `None`, `current = unwrap_or(0)` e a primeira seta para baixo vai ao
  índice 1 (pula a primeira linha).
- Correção: anel de 2 px + offset (`box_shadow`/borda), por modalidade de input; inicializar
  `focused = Some(0)` ao entrar na lista ou usar `saturating_sub`; chamar
  `scroll_to_reveal` no índice focado.

### 1.4 Média — Semântica/estado AccessKit incompletos
- Faltam: `aria-current` na sidebar (só `aria_selected`, `sidebar.rs:127-129`; documento
  promete em `14-gui.md:54`); `aria-multiselectable`/`aria-activedescendant` na ListBox de
  containers (`views/containers.rs:222-223`); `Role::TabList`/`tabpanel` e setas nas abas
  (`components/tabs.rs:34-46`, `views/containers.rs:820-828`, `views/machine_detail.rs:237-245`,
  `views/agents.rs:125`); `aria-invalid`/`aria-describedby` em campo com erro
  (`input.rs:126-129`; erro é só texto em `field_message`, `input.rs:158-173`); `aria-busy`
  em skeleton — `components/skeleton.rs:49,57-62` define trait com método **no-op**;
  `Role::ProgressIndicator`/`valuenow`/`valuetext` em `components/progress.rs:9-50` (hoje é
  só div); região/role/label em logs (`patterns/log_view.rs:31-82`).
- Só `containers.rs:550-551` expõe `aria_position_in_set`/`aria_size_of_set`; imagens,
  volumes, redes, máquinas, auditoria e conexões não.
- `command_palette.rs:96-99`: item ativo só tem `aria_selected`; sem `aria_activedescendant`
  no input/listbox e sem scroll do item ativo; `Shift+Tab` cai no ramo de `Tab`
  (`app.rs:2500-2507`); o rodapé diz “Tab grupo”, mas o código só move o índice
  (`app.rs:2503-2507`).
- Correção: preencher atributos no kit; substituir no-op de skeleton por `aria_busy(true)` +
  texto live “Carregando …”; expor progressbar; associar erro ao campo e mover foco (já há
  `DialogField` em `app.rs:3580-3605`, falta `aria_invalid`).

### 1.5 Média — Contraste AA abaixo do mínimo em pares realmente usados
`uiux contrast` com tokens de `theme/tokens.rs:86-119` (`/tmp/tokens-{dark,light}.json`; exit
1 em ambos):
- **Light** — `text_muted` sobre `bg_canvas` = **4.17:1** (<4.5); sobre `bg_raised` =
  **4.39:1**; sobre `bg_selection` = **3.82:1**; `text_disabled` sobre `bg_surface` =
  2.24:1 (isento de WCAG para desabilitado, mas a skill pede legível).
- **Dark** — `text_muted` sobre `bg_overlay` = **4.12:1**; sobre `bg_selection` = **3.73:1**;
  `text_disabled` = 2.34:1.
- Onde aparece: status bar usa `bg_canvas` + `text_muted` (`patterns/app_shell.rs:66-77`,
  `views/mod.rs:302-319`), cabeçalho/subtítulo de Configurações sobre `bg_canvas`
  (`views/settings.rs:68-78`), rótulo “AGENTES”/contadores da sidebar
  (`patterns/sidebar.rs:180-186,199-212`), grupos/dicas da paleta sobre `bg_overlay`
  (`patterns/command_palette.rs:76-90,115-121`), placeholder de input/search sobre
  `bg_raised` (`components/input.rs:118,130`; `search_field.rs:48-54`), contadores em item
  selecionado (`bg_selection`). Os pares principais (`text_primary`, `text_secondary`,
  `focus_ring` 8.84/9.93, `border_control` 3.32/3.42, status sobre `*.soft`) passam.
- Correção: `text_muted` mais claro no light (ou usar `text_secondary` nesses contextos),
  `text_muted` próprio para `bg_overlay` no dark, `text.placeholder` ≥4.5; adicionar pares
  ao teste de `tokens.rs` e ao `.uiux.json`.

### 1.6 Média — Alvos pequenos, estado e toasts/erros
- Itens clicáveis da status bar: `views/mod.rs:324-340` (`h(20)`), `:346-353` (sem altura
  mínima) e `:358-373` (≈20 px) ficam abaixo de 24×24 (WCAG 2.5.8) e dos 28 px do design
  system. `segmented.rs:42` em densidade compacta dá 24 px (mínimo WCAG, abaixo de 28).
- Status por cor: `components/status.rs:53-54` desenha dot 8 px e `resource_row.rs:105-125`
  põe texto ao lado (bom). Mas rodapé da sidebar (`sidebar.rs:282-296`) e status bar
  (`views/mod.rs:311-316`) mostram só dot colorido + texto do engine; quando offline o texto
  muda (`app.rs:3856`), ok, porém o ponto não tem forma alternativa fora do texto. Cartões
  de aprovação `Role::Alert` (`approval_center.rs:49`) não são focáveis e os botões são só
  `on_click` (`:76-180`), dependendo da paleta para teclado.
- Toasts: `app.rs:2615-2638` expira Danger em 8 s (demais 4 s), inclusive sem ação;
  `app.rs:893-897` remove por tempo sem pausa em hover/foco. `views/mod.rs:397-477` não dá
  `role=Alert/Status` ao cartão, não pausa, e o botão Fechar (`:458-470`) não é focável;
  sem histórico. O título é anunciado via `Announcer` (`app.rs:2641`), o corpo não.
- `views/mod.rs:160-170`: banner de erro monta `message + remediation + · error.code`; o
  código cru `PODSTACK_*` aparece visível (contraria §6.5). `views/containers.rs:876-881`
  também mostra `err.message` cru no inspetor.
- Correção: altura mínima 28 px nesses itens; garantir forma + rótulo em todo status; toast
  de erro persistente/banner, pausa em hover/foco, Fechar focável e anúncio de título+corpo;
  mover `error.code`/stderr para “Detalhes técnicos” copiável.

### 1.7 Baixa — Rótulo acessível de campos e associação de erro
- `input.rs:129` usa `aria_label(placeholder.to_string())`; nos diálogos o placeholder é
  exemplo (“api”, “nginx:1.27”), não o rótulo visível (`views/dialogs.rs:94-99`): o leitor
  de tela lê “api” em vez de “Nome”. `search_field.rs:27` e `select.rs:40` também usam
  placeholder como nome. Erros não anunciam (`aria_invalid` ausente) e não são associados
  ao campo. `views/machine_detail.rs:760-790` e `views/containers.rs:1077-1110` criam campos
  extras com placeholder “Buscar”/“/”.
- Correção: `input_box` deve receber `label`/`described_by`/`invalid` separados do
  placeholder e setar `aria_invalid`.

## 2. Teclado e atalhos

### 2.1 Matriz §2.6 × implementação (`app.rs:3154-3555`, `on_palette_key`, `on_dialog_key`)
| Atalho | Doc §2.6 | Código | Status |
|---|---|---|---|
| Ctrl+K | paleta | `app.rs:3239-3243`, `on_palette_key` 2476-2529 | OK; sem scroll do ativo/Home/End; Shift+Tab=Tab |
| Ctrl+, | Configurações | `app.rs:3244-3248` | OK |
| Ctrl+B / Ctrl+Shift+B | sidebar / inspetor | `app.rs:3249-3258` | OK (`!shift`) |
| Ctrl+F | focar busca | `app.rs:3259-3263` | OK |
| F5 | refresh | `app.rs:3325-3328` | OK; bloqueado em modal/paleta |
| Alt+1..7 | rotas | `app.rs:3330-3356` | OK; também com Ctrl+Alt e dentro da busca |
| F6/Shift+F6 | ciclar painéis | `app.rs:3368-3372` → `cycle_panel` 3119-3131 | **NO-OP**: `active_panel` só é escrito (`app.rs:525,1457,3130`), nunca lido |
| Ctrl+Shift+D | densidade | `app.rs:3264-3271` | OK; densidade local não persiste |
| Ctrl+N | novo do contexto | `app.rs:3289-3323` | OK; em Settings/Agents/Home cai em Novo container |
| Ctrl+Q | sair | `app.rs:3284-3288` | OK (não sai com first-run/shortcuts abertos) |
| Setas/Home/End/PgUp/PgDn | lista | `app.rs:3420-3451` | OK; 1ª ↓ pula o 1º item (`selection.rs:125`) e não rola até o foco |
| Shift+setas / Space / Ctrl+A | lista | `selection.rs:143-167`, `app.rs:3418-3457` | OK em listas |
| Ctrl+Enter / Enter | lista | `app.rs:3452-3497` | Ctrl+Enter OK Containers/Máquinas; Enter em Containers liga inspetor mas foca Root; em Imagens/Volumes/Redes não faz nada |
| Delete/Backspace | remover | `app.rs:3498-3501` | Containers só com seleção; **Máquinas usam o 1º item** se `focused=None` (`app.rs:2689-2695`) |
| Ctrl+Shift+C | copiar ID | `app.rs:3425-3432` | OK só em listas |
| Ctrl+Shift+L/T | abas Logs/Terminal | `app.rs:3272-3283` | Só Containers; não abre Terminal de Máquinas |
| Shift+F10 / Menu | menu de contexto | ausente (`f10` não existe; só `MouseButton::Right`, ex. `views/containers.rs:566`) | **Ausente**; menu aberto só responde a `Esc` (`app.rs:3224-3229`); itens sem teclado |
| Esc | fechar/limpar | `app.rs:3190-3235,3377-3416` | Parcial; em paleta depende do input focado (root retorna cedo em `3221`) |
| ←/→ Home/End | abas | não existe; abas são `div` sem foco (`tabs.rs:34-46`) | **Ausente** |
| `/` e `r` | não listados em §2.6 | `app.rs:3389-3401` | `r` é atalho global de caractere único, não documentado/remapável (WCAG 2.1.4) |

- **Supressão/conflito**: atalhos globais correm antes do bloco de busca (`app.rs:3239-3356`);
  `Alt+digit` e `F6` disparam mesmo com a busca focada. Dentro de diálogo/paleta o root
  retorna cedo. `handle_text_key` chama `stop_propagation` ao editar, mas Ctrl+A/C/X/Z,
  Delete e setas não são suportados (`input.rs:28-84`); Delete/setas retornam `Ignored` e
  borbulham; não há cursor.
- **Registro único**: não existe; atalhos são `if`s em `on_root_key_down`, legendas duplicadas
  em `views/first_run.rs:132-164` (lista F6 e Shift+F10 que não existem), dicas hardcoded na
  paleta (`app.rs:2218-2304`) e tooltip `Ctrl+B` (`sidebar.rs:356`). Sem teste de conflito.
- **Bandeja**: não há bandeja nesta crate (`14-gui.md:277`); `Ctrl+Q` chama `cx.quit()` e
  fechar a janela encerra (`lib.rs:29-34`). “Manter na bandeja” não é verificável aqui.

### 2.2 Média — Consequências práticas
- Paleta sem `Home/End/PgUp/PgDn`, sem scroll do ativo e `Tab` só incrementa índice; rodapé
  promete “Tab grupo” (`command_palette.rs:170-192`).
- Menus (contexto/ordenação/filtro de projeto/cliente) abrem por mouse, sem foco/setas/Enter;
  só Esc fecha (`views/dialogs.rs:960-1120`, `app.rs:3224-3229`). `open_toolbar_menu` usa
  `window_w = 1200.0` fixo (`app.rs:2768-2778`), podendo nascer fora do lugar em outra
  largura **[verificar visualmente]**.
- Abas de inspetor/máquina/agentes são `Role::Tab` sem `TabList`, sem foco e sem ←/→.

## 3. i18n e localização

### 3.1 Nota — Catálogos íntegros
- `locales/pt-BR.json` e `en-US.json`: **598 chaves cada**, 0 chaves só de um lado, 0
  divergência de `%{...}`, 0 vazias (checagem Python). `rust_i18n` com fallback `pt-BR`
  (`lib.rs:16`). Troca runtime via `set_locale` em `views/settings.rs:641-644` e
  `app.rs:1400-1407`; `views/settings.rs:250-256` etc. usam `t!`.
- `format.rs` formata bytes/duração/percentual com `decimal_comma` por locale; `is_pt_br()`
  propagado nas views.

### 3.2 Alta — Strings centrais fora de `t!` (en-US fica em pt-BR)
- **Sidebar**: `patterns/sidebar.rs:108-113` (Início/Containers/Imagens/Volumes/Redes/
  Máquinas) e tooltip do rail (`:194`) literais pt; `aria_label` idem (`:127-128`); só
  “Agentes”/“Configurações” usam `t!`.
- **Abas**: `InspectorTab::key` (`app.rs:101-109`) e `MachineTab::key` (`app.rs:133-140`)
  retornam pt e vão crus para `tab(...)` (`views/containers.rs:824`,
  `views/machine_detail.rs:241`), inclusive como `aria_label` (`tabs.rs:36-38`).
- **Paleta**: `app.rs:2216-2305` — grupos “Ações”/“Ir para”, itens “Iniciar selecionado”,
  “Remover selecionado…”, “Abrir Agentes”, “Alternar tema” etc.; `command_palette.rs:32`
  placeholder “Digite um comando ou recurso…”.
- **Agentes/auditoria/aprovações**: `backend/view_models.rs:1709-1717` (“Permitir remoção”,
  “O agente … quer …”), `:1771-1807` (`human_action_label`), `:1879`
  (`ConnectionScope::label_key`), `:1961-1970` (`AuditResult::label_key`) e `:247/842`
  (estados). Aparecem em `patterns/audit_log.rs:71-77,193-197`,
  `patterns/approval_dialog.rs:48,172,258` e `views/agents.rs:612`; a exportação JSONL
  (`app.rs:2593`) grava o rótulo em pt.
- **Anúncios/copy dinâmico**: `app.rs:1176-1178` (“Ação de agente negada/permitida”),
  `:1581` (`format!("Logs conectados: {id}")`), `:1605-1607` (“Seleção limpa”, “1 recurso
  selecionado”, “N recursos selecionados”), `:2608-2609` (“Auditoria copiada”, “JSONL
  redigido no clipboard”), `:2667` (“Copiado”), `:1219` (“Daemon offline”), `:1620-1624`
  (“Iniciando…” etc.), `:1652` (“Aguarde…”), `views/containers.rs:339,1142`.
- **Componentes/estados**: `patterns/log_view.rs:52`, `patterns/port_forward_list.rs:54`,
  `patterns/file_browser.rs:57` (“Pasta vazia”), `patterns/inspector.rs:88` (“Selecione um
  recurso…”), `components/search_field.rs:114` (`format!("Buscar {section}…")`, aliás não
  usada), `backend/backend.rs:1677` (“Não foi possível abrir o terminal”).
- **Correção**: keys estáveis para enums (`state_label_key` → `t!(key)` no render; não
  traduzir no `view_models`), mover literais aos catálogos, teste que falha com literal pt
  em `src/` fora de `t!`/exemplos e allowlist, snapshot en-US.

### 3.3 Alta — Frase de confirmação destrutiva em idioma trocado
- `app.rs:1659-1662`: `SetPolicyTrusted => "LIBERAR TUDO"`, `PruneVolumes => "remover
  tudo"` (sempre pt). O corpo traduzido diz outra coisa em en-US: `confirm_dialog.rs:266`
  (“Type ‘remove all’…”) e `:351` (“Type ‘ALLOW EVERYTHING’…”), e `en-US.json` traduz as
  frases. A validação compara com a frase pt (`confirm_dialog.rs:30-33`, `app.rs:1695-1701`).
  Usuário en-US seguindo a tela **não consegue** limpar volumes nem liberar tudo.
- Correção: escolher a frase via `t!("remover tudo")`/`t!("LIBERAR TUDO")` (ou por locale)
  e usar a mesma fonte no hint e na validação; teste en-US.

### 3.4 Média — Locale inicial e formatação
- `app.rs:3607-3609`: `choose_initial_locale()` retorna sempre `"pt-BR"`; ignora `LANG`/
  `LC_MESSAGES` e o valor persistido (`general.language` só chega em `sync_from_settings`,
  `app.rs:1400-1407`), causando flash de idioma em en-US. Detectar env como fallback e/ou
  aplicar o setting antes do primeiro render.
- `format.rs:88-105`: “há N min / N min ago”, “agora / just now”, “min/s” e plural via
  `format!`, sem ICU/plural (`05-design-system.md:709`). `format.rs:164` usa `%d/%m` também
  em en-US; `format.rs:190-196` tem galhos pt/en iguais. `format_audit_time` não recebe
  `pt_br`. `command_palette.rs:170-178` concatena `format!("↑↓ {} · Enter {} · Tab {} · Esc {}")`
  com quatro traduções separadas.

## 4. Microcopy, estados e dados sensíveis

### 4.1 Nota — O que está bom
- Confirmações destrutivas seguem §6.4: título com verbo+objeto e nome, consequência/dados,
  “Esta ação não pode ser desfeita.”, botão com verbo+objeto e contagem
  (`confirm_dialog.rs:180-355`), `Cancelar` à esquerda e default seguro
  (`app.rs:1670-1680`, `confirm_dialog.rs:124-140`). Aprovação de agente tem consequência por
  risco, foco inicial em Negar e `Esc` = Negar (`approval_dialog.rs:40-55,63-90`;
  `i18n.rs:66-112`). Listas distinguem vazio, busca, filtro e erro com ação
  (`views/containers.rs:118-230`, `views/agents.rs:492-545`).
- Erros de campo são acionáveis na maioria (`i18n.rs:28-56`); erros RPC têm título, mensagem,
  remediação e retry (`views/mod.rs:160-200`, `i18n.rs:58-77`); `redact_env_line` mascara
  `PASSWORD/SECRET/TOKEN/KEY/AUTH/CREDENTIAL` na Visão geral
  (`backend/view_models.rs:1338-1341,1405-1419`) e o diagnóstico não inclui env/token.

### 4.2 Alta — Inspect JSON/Copiar JSON sem redaction; args de auditoria confiados ao daemon
- `backend/view_models.rs:1315,1367`: `raw_pretty` é o JSON serializado **sem** passar por
  `redact_env_line`; `views/containers.rs:1468-1474` exibe esse texto na aba JSON e
  `:1500-1515` copia o mesmo `raw_pretty`. Container com `Env: ["DB_PASSWORD=..."]` mostra o
  segredo na aba JSON e no copiar, embora a Visão geral mascare (`views/containers.rs:950-960`).
- `views/agents.rs:590-620` e `app.rs:2584-2606`: exportar/copiar evento usa `args_redacted`
  e `event.command` como vieram do daemon (`view_models.rs:2094-2101` não mascara local);
  `approval_dialog.rs:190-220` exibe `approval.command`/`args_preview` sem mascaramento.
- Correção: função única de redaction na UI (Env, args/command com chaves sensíveis,
  Authorization/Bearer), aplicada no render e no clipboard; teste com
  `{"Env":["TOKEN=abc"],"args":{"password":"x"}}` provando que tela/cópia não contêm o valor;
  dado bruto só atrás de ação explícita documentada.

### 4.3 Média — Mensagens genéricas e código cru
- `views/mod.rs:160-170` mostra `· PODSTACK_*` no corpo do banner; `i18n.rs:137` e
  `i18n.rs:49-55` usam títulos genéricos (“Erro”, “Falha na operação”) para códigos não
  mapeados; `human_action_label` cai para capability crua (`view_models.rs:1800-1806`).
  `field_error_text` é boa na maioria, mas “Referência de imagem inválida”, “Nome de snapshot
  inválido” e “Frase de confirmação não confere” não dizem como corrigir (nem mostram a
  frase esperada).
- `views/home.rs:417-444` mostra `message` crua do daemon; mover para “Detalhes técnicos”
  expansível + copiar diagnóstico.

## 5. Riscos específicos de GPUI

- **IME/composição/editing**: `components/input.rs:1-6` documenta que o v1 usa
  `on_key_down` sem `EntityInputHandler`; não há cursor, seleção, setas, Home/End, Delete,
  Ctrl+A/C/X/Z; Backspace só apaga o fim (`input.rs:27-84`). Em ABNT2/dead keys (`´`+`a`,
  `~`+`o`) e IME (CJK) a composição não é suportada; teclas de navegação não funcionam em
  nenhum campo. **Alta** para acessibilidade/entrada (não só “limitação documentada”).
  Correção: `EntityInputHandler`/TextInput nativo com cursor/IME.
- **AccessKit**: a árvore é basicamente `role` + `aria_label`/`aria_selected`; não há ação
  de teclado associada aos `on_click` de `div`. Se o GPUI não promover `on_click` a
  `AccessKit Action::Click` (provável para Div), leitores de tela também não acionam.
  **[verificar em runtime com Accerciser/Orca]**.
- **Status/live region**: `patterns/announcer.rs:12-21` é `Role::Status` com `aria_label`
  mutável; sem `aria_live`/`Role::Alert` nos toasts individuais. Validar no Orca se a troca
  anuncia e se não inunda.
- **Terminal**: não há terminal embutido (abre externo, `containers.rs:1310-1360`,
  `machine_detail.rs:680-735`); atalhos do terminal não competem, mas “Ctrl+Shift+C/V no
  terminal” não é testável aqui. `log_view` não tem role/label e linha longa sem Wrap pode
  ser cortada (só `overflow_y_scroll`).
- **Foco de janela/instância única**: `lib.rs:24-56` abre uma janela; sem lock de instância
  única nem bandeja. Fechar encerra (`on_window_closed`). Não verificado em tiling/Wayland.
- **Reduced motion**: `skeleton.rs:20-25` respeita `theme.motion.is_reduced()`; não há outras
  animações (`Animation::new` só no skeleton). O toggle “Reduzir movimento” é local
  (`views/settings.rs:418-430`) e o app lê `appearance.reducedMotion` (`app.rs:1395-1399`);
  se o schema expõe a chave, há controle duplicado e o local não persiste.

## 6. Outros desvios docs × código (contrato §7)
- **Escala de fonte 100–200%**: prometida em `05-design-system.md:705,1083`; não há token,
  setting nem campo em `views/settings.rs` (só tema, densidade, reduzir movimento); nada de
  200%/zoom é testável. **Média** (contrato + WCAG 1.4.4).
- **F6, Shift+F10, setas em abas, aria-current, aria-multiselectable/activedescendant,
  aria-busy, aria-invalid, progressbar valuenow, focus ring 2 px/offset e retorno ao gatilho**
  são prometidos em `14-gui.md:54-68,226-241` e `05-design-system.md:695-709` mas
  ausentes/parciais (achados 1.1-1.5, 2.1). Atualizar doc ou implementar (DoD do AGENTS).
- **Estado local vs schema**: tema/densidade/reduced motion em Aparência são “extras locais”
  (`views/settings.rs:296-430`) além das linhas genéricas do schema (`:205-228`); com
  `appearance.theme`/`density`/`reducedMotion` no schema ficam dois controles para a mesma
  preferência. **Média**.

## 7. Top 10 achados priorizados
1. **Alta** — Kit inteiro mouse-only (botões, sidebar, abas, switches, checkboxes, rádios,
   segmentos, menu, ícones, status bar): `components/button.rs:123-157`,
   `patterns/sidebar.rs:124-167`, `views/settings.rs:95-120`, `views/mod.rs:321-373`.
2. **Alta** — Modais sem foco preso/retorno ao gatilho e botões de decisão sem ativação por
   Enter/Espaço/Shift+Tab: `app.rs:3184-3235,1685-1689,1799-1803`.
3. **Alta** — Frase de confirmação destrutiva em pt fixo vs instrução en-US: `app.rs:1659-
   1662` vs `patterns/confirm_dialog.rs:266,351` e `en-US.json`.
4. **Alta** — en-US com strings centrais em português: `sidebar.rs:108-113`,
   `app.rs:101-109,133-140,2216-2305`, `view_models.rs:1709-1717,1771-1807,1961-1970`,
   `log_view.rs:52`, `file_browser.rs:57`.
5. **Alta** — Inspect JSON/Copiar JSON sem redaction (segredos em `Env`) e args de
   aprovação/auditoria sem mascaramento local: `view_models.rs:1367`,
   `views/containers.rs:1468-1515`, `view_models.rs:2094-2101`.
6. **Alta** — Foco visível 1 px/sem offset e foco de lista que sai da viewport; 1ª seta pula
   o 1º item: `resource_row.rs:57-64`, `components/button.rs:154`, `input.rs:146`,
   `selection.rs:125-130` (sem `scroll_to_reveal` em `src`).
7. **Média** — Semântica AccessKit incompleta (aria-modal/current/invalid/multiselectable/
   activedescendant, no-op de aria-busy, progressbar sem valor, log sem role):
   `skeleton.rs:49-62`, `progress.rs:9-50`, `tabs.rs:34-46`, `containers.rs:222-223`,
   `command_palette.rs:96-99`.
8. **Média** — Contraste de `text_muted` em `bg_canvas` (light 4.17), `bg_overlay` (dark
   4.12), `bg_selection` (3.73/3.82) e placeholder (light 4.39): `theme/tokens.rs:86-119`,
   `app_shell.rs:66-77`, `views/settings.rs:68-78`, `command_palette.rs:76-90`,
   `input.rs:118,130`.
9. **Média** — Teclado de menus/abas/paleta: Shift+F10 ausente, menu só responde a Esc
   (`app.rs:3224-3229`, `views/dialogs.rs:960+`), abas sem setas/foco, F6 no-op
   (`app.rs:3119-3131`), paleta sem scroll/Home/End/Shift+Tab (`command_palette.rs:129-192`).
10. **Média** — Inputs sem edição/IME (sem cursor, setas, Delete, Ctrl+A/C/X/Z) e
    `aria-invalid` ausente; toasts de erro expiram em 8 s sem pausa e Fechar não focável;
    banner mostra código cru `PODSTACK_*`: `input.rs:27-84,126-129`,
    `app.rs:893-897,2615-2638`, `views/mod.rs:160-170,458-470`.

## 8. Quick wins (baixo custo, alto ganho)
- Traduzir via `t!` o que mais aparece: labels da sidebar, `InspectorTab::key`/`MachineTab::key`,
  `palette_entries`, `announce*`, vazios de log/file_browser/inspector e
  `human_action_label`/`AuditResult::label_key` (traduzir no render); teste de scan de literais
  pt fora de `t!`.
- Frase de confirmação: `t!("remover tudo")`/`t!("LIBERAR TUDO")` em `app.rs` e
  `confirm_dialog.rs`, com teste en-US.
- Redigir `raw_pretty` e `args` antes de exibir/copiar (helper único + teste com `TOKEN`).
- Remover `· error.code` do banner (`views/mod.rs:160-170`) e mostrar em disclosure “Detalhes
  técnicos” com copiar.
- Contraste: `text_muted` em `bg_overlay`/`bg_canvas`/`bg_selection`, placeholder de input em
  light; adicionar pares ao `.uiux.json`/teste de tokens.
- `aria_invalid` no `input_box`, `aria_current` na sidebar, `aria_busy(true)` no skeleton
  (remover a trait no-op), `Role::TabList` em `tab_bar`; `aria_label` real via `field_shell`.
- Implementar F6 (ou remover da folha de atalhos e docs) e `Shift+F10` abrindo o menu de
  contexto da linha focada; foco inicial da lista `Some(0)`.
- `Esc` na paleta fecha mesmo se o foco escapar do input; `Shift+Tab` inverte o índice;
  `scroll_to_reveal` no item ativo. Toasts: não expirar Danger (ou banner persistente),
  focar/rotular Fechar, pausar no hover/foco.
- `choose_initial_locale`: honrar `LANG`/`LC_MESSAGES` (pt → pt-BR, resto → en-US) antes do
  setting persistido.

## 9. O que ficou não verificado (runtime/manual)
- Janela real, foco de teclado, Tab/Shift+Tab, ordem visual × ordem de foco e trap de modal
  em GPUI; `on_click` com Enter/Espaço e `focus_next` **[verificar em runtime]**.
- Capturas em claro/escuro/alto contraste, DPI 125-200%, janela mínima 960×600, en-US (+35%)
  e truncamento; não houve screenshot nem app rodando.
- Leitor de tela (Orca/Accerciser/AT-SPI2): nomes/roles/estados/anúncios de Announcer e
  toasts; resposta do AccessKit a `role` em `div`s.
- IME/ABNT2/dead keys em campos; composição de acentos; cursor/seleção.
- Bandeja/instância única/tray e “Manter na bandeja” (não existem nesta crate; `Ctrl+Q` só
  foi lido no código).
- Nenhum `cargo test`, `cargo check` ou `clippy` foi executado; contrastes vêm de `uiux
  contrast` + cálculo WCAG próprio, paridade de catálogo de script Python, e os achados de
  código são leitura estática de `file:line`.
- Menus contextuais em coordenadas reais (`open_toolbar_menu` com largura fixa 1200) e
  posicionamento de popovers/tooltips não verificados visualmente.
