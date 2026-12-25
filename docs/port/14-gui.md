# 14 — GUI GPUI do PodStack (`crates/podstack-gui`)

> Implementação do binário `podstack-gui` em Rust + GPUI 0.3.0 conforme
> `docs/port/05-design-system.md`, `07-agentic-cli.md` §4, `08-agentic-mcp-skill.md` §6
> e decisões D5 (terminal externo), D10 (GPUI Kit aceito + componentes próprios),
> D13 (`rust-i18n`), D14 (Home operacional enxuta), D15 (inspetor fixo/drawer em
> Containers + página de detalhe de Máquinas + agrupamento por projeto) e
> D16 (política `trusted` default).

## Estrutura de módulos

```
crates/podstack-gui/
├── Cargo.toml
├── locales/{pt-BR.json,en-US.json}   # catálogos rust-i18n (pt-BR fonte)
└── src/
    ├── lib.rs                        # biblioteca da GUI + `run()` (i18n! no root) e testes unitários
    ├── main.rs                       # binário fino que chama `podstack_gui::run()`
    ├── app.rs                        # AppModel: estado, loop RPC, atalhos, paleta, diálogos, aprovações
    ├── theme/{mod.rs,tokens.rs,code.rs} # paletas dark/light §8.2, spacing/radius/size/type/motion, Theme Global
    ├── components/*                  # primitivas §4 (button, icon_button, input, search_field, select, checkbox, switch, tabs, segmented, badge, status, tooltip, menu, dialog, toast, banner, skeleton, empty_state, progress, key_value, breadcrumb)
    ├── patterns/*                    # app_shell, sidebar, page_header, toolbar, resource_list/row, inspector, stat_card, sparkline, log_view, file_browser, port_forward_list, command_palette, announcer, agents_overview, connections_table, audit_log, approval_dialog, approval_center, confirm_dialog
    ├── views/*                       # home, containers, images, volumes, networks, machines, machine_detail, settings, settings_agents, agents, first_run (+ dialogs.rs de overlays)
    ├── backend/{mod.rs,backend.rs,view_models.rs} # ator RPC em thread/tokio próprios, view models e parsers tolerantes
    ├── filter.rs / selection.rs / format.rs / validation.rs / i18n.rs
```

Regra de tokens: nenhum hex literal, duração ou px mágico fora de `theme/`
(`theme/tokens.rs` e `theme/code.rs`). Componentes/patterns recebem `&Theme`;
`Theme` também é instalado como `Global` do GPUI para tooltips e componentes
que leem `cx.global::<Theme>()`.

## Tokens e tema

- Paleta dark/light completa da §8.2 (inclui `scrim`, `code.bg` e paleta ANSI de
  16 cores em `theme/code.rs`).
- `ThemeMode` (`System`/`Dark`/`Light`) resolvido contra `window.appearance()`
  a cada render; `Density` (`Comfortable` 36 px / `Compact` 30 px); `Motion`
  com `reduced_motion` (1 ms, shimmer estático); `ease_standard(t)` implementa
  `cubic-bezier(0.2, 0, 0, 1)` por bisseção.
- Helpers de acessibilidade de cor: `relative_luminance`, `contrast_ratio`,
  `passes_aa_text` (≥4,5:1) e `passes_aa_control` (≥3:1).
- Testes de tokens verificam pares semânticos dark/light (texto/superfície,
  texto sobre acento, status sobre `*.soft`, foco, `border.control` vs
  `surface`/`raised`) e a resolução System/Density/reduced motion.

## Shell e navegação

- `AppShell`: sidebar (224 px; rail 56 px; em viewport <1100 px vira rail por
  padrão e o botão expande), header 56 px, toolbar 44/38 px, status bar 26 px.
- Sidebar: `Início`, `Containers`, `Imagens`, `Volumes`, `Redes`, `Máquinas`,
  grupo `AGENTES` com contador de aprovações pendentes (badge `warning`, máx.
  `9+`), rodapé com cápsula do engine, Configurações e recolher (`Ctrl+B`).
  Itens têm `aria_current`/`aria_selected`, tooltip no rail e contadores.
- Status bar: dot + resumo do engine (`Podman <versão> · rootless/root`),
  contagem de containers/imagens/máquinas, "MCP ativo · N conexões",
  "Agentes: acesso total" (warning) e "1 aprovação pendente"; tudo clicável
  leva a `/agents`.
- Atalhos implementados por `on_key_down` raiz (com `stop_propagation` nos
  campos): `Ctrl+K`, `Ctrl+,`, `Ctrl+B`, `Ctrl+Shift+B`, `Ctrl+F`, `F5`,
  `Alt+1…7`, `F6`/`Shift+F6`, `Ctrl+Shift+D`, `Ctrl+N`, `Ctrl+Shift+L`,
  `Ctrl+Shift+T`, `Ctrl+Shift+C` (copiar ID focado), `Ctrl+A` (visíveis),
  `F1`, `Ctrl+Q`, setas/`Home`/`End`/`PgUp`/`PgDn`, `Space`, `Shift+setas`,
  `Enter`, `Ctrl+Enter`, `Delete`/`Backspace` (com confirmação), `Shift+F10`/
  botão direito (menu de contexto), `Esc`.
- Paleta de comandos (`Ctrl+K`): overlay 560 px no topo 80 px, busca fuzzy
  (subsequência de termos normalizados), grupos Ações / Ir para / Containers /
  Imagens / Máquinas, `↑↓`/`Tab`/`Enter`/`Esc`, clique; ações destrutivas
  abrem confirmação; `Revisar aprovação pendente…` apenas abre o diálogo.
- Acessibilidade: `role`/`aria_*`/AccessKit (`Navigation`, `ListBox`,
  `ListItem`, `Button`, `Tab`, `TabList`, `ComboBox`, `CheckBox`, `Switch`,
  `RadioButton`, `Dialog`, `AlertDialog`, `Alert`, `Status`, `SearchInput`,
  `TextInput`, `ProgressIndicator` onde aplicável), foco visível (borda
  `focus.ring`), tooltips, rótulos em ícones e `Announcer` (`role=Status`,
  nó 1×1) para seleção/toasts/status.

## Backend RPC

`backend/backend.rs` cria uma thread própria com runtime tokio current-thread e
um ator que despacha cada comando em `tokio::spawn` (uma conexão `RpcClient`
por chamada; timeout padrão de 20 s para leituras e timeout por método para operações longas). A UI nunca bloqueia: comandos vão por
`UnboundedSender<BackendCommand>` e eventos voltam por `UnboundedReceiver<BackendEvent>`,
aplicados no `AppModel` com `cx.notify()`.

- **Polling**: listas atualizam a cada 5 s (10 s offline) com backoff
  exponencial até 60 s; `inflight: HashSet<ResourceKind>` garante no máximo
  uma chamada de leitura por recurso; `F5`/botões forçam refresh manual.
  `AgentsLoad` (`settings.get` + `agent.connections.list` +
  `agent.approvals.list`) roda em **todas** as rotas a cada ciclo (uma única
  vez, sem duplicar na tela Agentes) e ao reconectar/abrir, para abrir o
  diálogo/cartão de aprovação e atualizar badge/sidebar/status em qualquer tela.
  `Home` também consulta `system.status` no poll. Ao perceber retorno do daemon
  (`Containers` com status ainda `Offline`), a UI pede apenas `system.status`
  (não reenvia `ContainersList`, evitando loop com engine lento); o `System` Ack
  define `Online` e então revalida todas as listas/settings/agentes/auditoria
  (`recovery_commands`), limpando listas/aprovações stale no estado offline e
  limpando o erro.
- **Métodos usados**: `system.status`, `containers.list|inspect|start|stop|
  restart|pause|unpause|remove|create|logs.subscribe|stats.subscribe|
  files.list`, `images.list|pull|remove|prune`, `volumes.list|create|remove|
  prune`, `networks.list|create|remove`, `machines.list|get|create|start|stop|
  restart|delete|clone|update|logs/console.read|stats|snapshots.list|create|
  restore|remove|ports.list|set|files.list`, `settings.get|schema|set`,
  `agent.connections.list|revoke|revokeAll`, `agent.approvals.list|decide`
  (`allow-once`/`deny`), `audit.query` (filtros enviados como `client`/`result`; a coluna de
  cliente lê `client.id`/`client.name` do objeto e o resultado lê `result.status`/`code`).
  A política exibida em Agentes vem de `settings.get` (o daemon também deriva
  `system.status.agent` dos mesmos settings).
- Parsers toleram shapes reais do daemon/engine: `containers.inspect {id,json}`,
  `sshUser`, `networks.list.containers` numérico, `volumes.list.links`, samples
  `{Stats:[...]}` com `MemUsage/NetInput/BlockInput`, snapshot `date` e console `data`.
- **Fallback**: `METHOD_NOT_FOUND` ou `PODSTACK_NOT_IMPLEMENTED` mapeiam para
  `MethodUnavailable` → estado esvaziado + aviso dispensável ("Recursos
  parciais neste daemon") e linha em Eventos recentes. Para `settings.*`, se
  ambos falham, a UI usa `podstack_core::Settings::schema()/defaults()` e mostra
  banner "Configurações locais". Erros de daemon viram `Offline` (banner
  persistente + estado offline na abertura com Tentar novamente/Copiar
  diagnóstico). Outros erros viram `ErrorInfo` (código estável, mensagem,
  remediação) + toast + banner.
- **Aprovações**: fila única em `ApprovalQueue` (campo `approvals` do
  `AppModel`). Destrutivas (classe ≥2) abrem `AlertDialog` com foco inicial em
  **Negar**, `Esc` = Negar, barra de tempo 120 s derivada de `expiresAt`,
  countdown e `aria_label`/`aria_description`; reversíveis e casos em que o
  usuário está digitando/busca ativa usam cartões persistentes no canto
  inferior direito (máx. 2 + "Mais N em Agentes"), sem roubar foco. Decisão
  não é otimista: remove o pedido só após `ApprovalDecided`; erro mantém o
  pedido. Erro transitório em `agent.approvals.list` preserva a lista e o modal
  já carregados (não emite snapshot vazio); IDs decididos ficam num set local
  que filtra snapshots atrasados para não ressuscitar pedidos nem reabrir o
  modal. ACK de `settings.set` usa o valor exato confirmado pelo daemon (não o
  pendente mais recente) para decidir negar aprovações quando `agent.policy`
  confirma `read-only`; `ActionError` de `settings.set` descarta o pendente.
  Timeout envia `deny` uma única vez por pedido; o daemon também expira.
- **Terminal externo (D5)**: `OpenTerminal` executa `xdg-terminal-exec` se
  disponível, senão `$TERMINAL` (com `-e`/`--` conforme emulador), senão
  `xterm -e`; para containers roda `podstack container exec -it <id>` (binário
  ajustável por `PODSTACK_CLI_BIN`) e para máquinas `ssh -p <porta> <user>@<host>`.
- **Datas/erros/formatos**: `format.rs` formata bytes, percentuais, idades
  relativas, countdown `m:ss`, duração ms, ID no meio com elipse e busca
  normalizada (case/diacrítica).

## Telas

- **Início** (D14): status do daemon/engine, contadores (containers rodando/
  total, imagens, volumes, redes, máquinas), VMs em execução, ações rápidas
  (novo container/máquina, puxar imagem, criar volume/rede) e eventos recentes.
  Sem dados + daemon offline mostra tela cheia com socket, causa, Tentar
  novamente e Copiar diagnóstico.
- **Containers** (D15): lista por projeto Compose (filtro de projeto, status
  Todos/Em execução/Parados com contagens, busca, ordenação por Nome/Criado/
  Status/Imagem), seleção única/múltipla com Ctrl/Shift/Space/Ctrl+A, barra de
  lote (Iniciar/Parar/Reiniciar/Remover/Limpar), menu de contexto, ações na
  linha e inspetor fixo 360 px (400 px ≥1500) / drawer sobreposto 360 px
  <1100 px. Abas: **Visão geral** (KeyValue, ID copiável, env redigido, mounts),
  **Logs** (`Seguir`, `Wrap`, `Timestamps`, busca local, atualizar, limpar
  buffer), **Stats** (4 StatCards com sparkline, pausar/retomar), **Terminal**
  (abre terminal externo com `podstack container exec -it` + copiar comando),
  **Arquivos** (listagem de `containers.files.list`) e **JSON** (inspect
  pretty + copiar). Ações de linha atualizam o estado para "Parando…" etc e
  fazem refresh ao concluir.
- **Imagens**: lista com busca, filtro Todas/Em uso/Sem uso, ordenação
  Nome/Tamanho/Uso, puxar imagem (diálogo com progresso indeterminado, validação de
  referência e erro do backend exibido no diálogo com `busy=false`), remover com confirmação (em uso exige confirmação
  explícita "Remover mesmo assim" e oferece "Ver containers"), prune com
  prévia (contagem/tamanho recuperável) e confirmação, inspetor com "Executar
  container" (abre Novo container com imagem preenchida).
- **Volumes**: lista/filtros, criar (nome RFC 1123 + driver), remover com
  confirmação de perda de dados, prune com prévia e frase `remover tudo`,
  inspetor com tamanho/uso/mountpoint.
- **Redes**: lista/filtros Todas/Em uso/Padrão, criar com validação de nome,
  CIDR e gateway, remover com confirmação (aviso e orientação "Ver containers"
  quando há containers conectados), inspetor com ID/driver/subnet/gateway/
  containers.
- **Máquinas**: lista (Nome/Distro/Estado/SSH/Recursos), busca, filtros
  Todas/Em execução/Paradas, ordenação, ações na linha (iniciar/parar, SSH,
  menu de contexto), clique/Enter abre o detalhe. Diálogo **Nova máquina**
  (840, 2 colunas): nome, distro/versão, CPUs, memória GiB, disco GiB, usuário,
  encaminhar SSH agent, modo isolado (desabilita agent e explica), opções
  avançadas com cloud-init; validações RFC 1123 único, CPUs 1–256, memória/
  disco ≥1 GiB, usuário Linux. O daemon sempre provisiona SSH local para
  administração da machine (contrato `machines.create` não tem flag de SSH).
- **Detalhe da máquina** (`/machines/:id`, D15): breadcrumb "← Máquinas",
  status, ações Parar/Iniciar, SSH (terminal externo), Clonar, Editar
  recursos, Excluir (confirmação); abas **Visão geral** (StatCards CPU/
  memória/disco/rede + recursos + snapshots criar/restaurar/remover),
  **Terminal** (comando SSH externo), **Arquivos** (entrada de caminho +
  listagem), **Portas** (PortForwardList com linha SSH fixa, protocolo TCP/UDP,
  bind localhost/LAN, remover sem confirmação e adicionar com validação de
  conflito; aviso de possível reinício) e **Logs** (`machines.console.read` com `tailBytes`, response `{id,data}` parseado em linhas, somente leitura).
- **Configurações**: nav vertical de 8 categorias + busca global por chave/
  descrição/categoria, conteúdo máx. 760 px, aplicação imediata com check
  "Aplicado" (1,5 s), badge "Requer reinício", switches para bool, segmented
  para enum, diálogo de edição para int/string/array/objeto e restaurar padrão.
  Aparência inclui tema, densidade e reduzir movimento; Avançado inclui
  copiar diagnóstico. Categoria **Agentes e MCP** em `views/settings_agents.rs`:
  switch do servidor com consentimento (`Ativar servidor MCP?`; desligar com
  conexões/pendências pede confirmação e nega pendências), comando copiável
  `podstack mcp serve`, política em 3 cartões de rádio (Somente leitura /
  Confirmar mutações / Liberar tudo com frase `LIBERAR TUDO`), switches de
  exec/arquivos/trustDestructive, clientes (Claude Code, Codex CLI, pi, Cursor,
  opencode) com copiar comando de instalação e copiar configuração MCP,
  conexões ativas com revogação, link de auditoria e aviso de que aprovação não
  é sandbox. A troca de política não é otimista: o modo exibido só muda após o
  ACK do daemon (`settings.set` → `SettingsLoad`/`AgentsLoad`); em erro a UI
  mantém a política real e, só no ACK de `read-only`, nega/limpa pendências.
  Chaves restantes de `agent.*` usam a linha genérica.
- **Agentes (`/agents`)**: header com pill de status MCP, chip de política e
  Configurar; banner de acesso total persistente; faixa de aprovações
  pendentes (contagem/sumário/countdown + Revisar/Negar/Negar todas); abas
  **Conexões** (tabela Cliente/Sessão/Desde/Última ação/Escopo/Revogar,
  inspetor 360 com contadores e revogar, revogar todas) e **Auditoria**
  (busca, segmented Todas/Permitidas/Negadas/Erros, filtro de agente,
  Seguir/Pausado, Exportar JSONL redigido para clipboard, tabela com Hora/
  Agente/Ação/Recurso/Resultado, inspetor 360 com detalhes, Copiar evento e
  Abrir recurso quando presente). Estados vazios, skeleton e erro preservam
  linhas carregadas.
- **Primeiro uso**: overlay mínimo com verificação de daemon/socket, comandos
  de teclado essenciais e botões Tentar novamente/Começar; **F1** abre folha
  completa de atalhos.

## Diálogos, toasts e feedback

- Diálogos modais (`scrim` + card 440/520/680/840, foco preso, `Esc` cancela,
  `Enter` envia pelo campo ou botão focado) para Novo container, Puxar imagem,
  Criar volume/rede, Criar máquina, Criar snapshot, Adicionar porta, Clonar/
  Editar máquina e Editar configuração. `Enter` no campo chama `submit_dialog`;
  validação inline com erro no campo + banner "Verifique o formulário" e foco
  no primeiro campo inválido.
  O campo Comando do formulário Novo container usa split shell-like puro
  (`shell_split`: aspas simples/duplas e escapes, sem invocar shell; em aspas
  duplas `\` só escapa `"`, `\`, `$`, `` ` `` e newline, preservando `\` nos
  demais casos); aspas ou escape sem fechamento viram erro inline no campo
  (`CommandInvalid`).
- Confirmação destrutiva: título com verbo+objeto, corpo com consequência,
  Cancelar à esquerda (foco inicial), botão destrutivo `danger.fill` com
  verbo+contagem; frase apenas para `LIBERAR TUDO`/`remover tudo`.
- Toasts: máximo 3, canto inferior direito, info/sucesso 4 s, erro 8 s,
  dismiss manual, ação opcional (Ver Agentes/Ver auditoria); erros RPC também
  aparecem em banner com Tentar novamente/Fechar e `Detalhes técnicos` via
  código estável. Banners: daemon offline, erro de ação, recursos parciais,
  settings locais.
- Skeletons na primeira carga, estados vazios com ações, `EmptyState` compacto
  para busca/filtro sem resultado.

## i18n (D13)

`rust-i18n` 4.2 com `locales/pt-BR.json` (fonte, 598 chaves) e
`locales/en-US.json` (tradução completa das mesmas 598 chaves), carregados via
`i18n!("locales", fallback = "pt-BR")`. As chaves são as próprias frases pt-BR
com placeholders `%{nome}`; não há concatenação de fragmentos. Locale inicial é
`pt-BR` (`set_locale`), com formatação de bytes/duração/decimal sensível à
língua (`is_pt_br()`). Não é aplicado `to_uppercase()` em texto traduzido
(labels usam token tipográfico; apenas cabeçalhos técnicos fixos permanecem em
caixa alta).

## Acessibilidade

- Papéis/estados AccessKit via `role`/`aria_label`/`aria_description`/
  `aria_selected`/`aria_toggled`/`aria_expanded`/`aria_value`/
  `aria_placeholder`/`aria_position_in_set`/`aria_size_of_set`/
  `aria_keyshortcuts`; nomes de linha concatenam dados visíveis; botões só de
  ícone têm `aria_label` e tooltip.
- Foco visível via `focus_visible`/borda `focus.ring`; foco inicial em
  Cancelar/Negar nos diálogos/alertdialog; `Esc` cancela/nega; `Tab` percorre
  controles; `Announcer` (`role=Status`) anuncia seleção/toasts/status.
- Alvos ≥28×28 px (linhas inteiras de 30/36 px contam), contraste AA verificado
  por testes de tokens.
- Limitação declarada: IME nativo não está implementado nos campos de texto
  (captura por `on_key_down` + colar); o terminal é externo (D5), com leitura
  de logs como alternativa textual.

## Testes unitários (puros, sem abrir janela; `cargo test -p podstack-gui --lib`)

- `theme/tokens.rs`: paletas/semântica/contraste WCAG, resolução de tema,
  densidade, `ease_standard`, luminância.
- `theme/code.rs`: tabela ANSI 16 cores e contraste sobre `code.bg`.
- `format.rs`: bytes, percentual, duração, idade relativa, countdown, ID curto,
  busca sem acento/caixa, largura de inspetor.
- `validation.rs`: RFC 1123, imagem, portas/conflito, montes (`/host/path:/container/path[:ro]` com origem absoluta existente e `~/` expandido, como o engine exige), env, CIDR/
  gateway/sobreposição, recursos de máquina, usuário, snapshot, frase.
- `selection.rs`: clique/Ctrl/Shift/right-click, seleção de visíveis, foco,
  retenção após refresh.
- `filter.rs`: filtros por status/projeto/busca/uso, ordenação asc/desc,
  projetos Compose, contagens, auditoria.
- `backend/view_models.rs`: parsers de containers (projeto Compose, portas,
  exit code), imagens/volumes/redes, máquinas/detalhe, stats/logs/arquivos/
  inspect com redaction, política/aprovação (destrutiva vs reversível, countdown
  e expiração), conexões, auditoria (resultados e args redigidos), settings
  (merge schema+valores, categorias e enums).
- `backend/backend.rs`: seleção de terminal externo e argv container/SSH,
  montagem de params de criação, mapeamento de erros RPC
  (`METHOD_NOT_FOUND`/offline/permissão/remediação).
- `i18n.rs`: troca de locale pt-BR/en-US e títulos acionáveis.

## Limitações conhecidas / próximo merge

- Os backends reais de engine/machines/CLI chegam no merge; com o daemon stub
  atual os métodos respondem `PODSTACK_NOT_IMPLEMENTED`, e a UI mostra estado
  vazio + aviso (conforme especificado).
- Listas usam contêiner rolável com linhas leves (não `uniform_list`) nesta
  primeira entrega; logs limitam a 10 000 linhas e o parser de stats mantém 60
  amostras. Virtualização de listas grandes é o próximo passo de performance.
- Abas de arquivos em container/máquina listam o diretório e aceitam caminho
  na máquina; upload/download/transferência ficam para a fase de arquivos.
- Instalação/remoção de skill e edição de config de cliente copiam o comando/
  snippet (`podstack agent install --client …`), sem prévia de escrita de
  arquivo nesta entrega.
- Prune de imagens/volumes usa confirmação com contagem/tamanho atuais (sem
  `dryRun` RPC dedicado no contrato atual); remoção de rede em uso é bloqueada
  com orientação "Ver containers".
- Sem bandeja SNI/notificações do sistema nesta crate (o `TrayController`
  observa a mesma fila de aprovações no merge); sem instância única/autostart
  ainda.
- O GPUI Kit (`gpui-component`) foi aceito como opção (D10), mas as primitivas
  visuais foram implementadas em `components/*`; a dependência não é usada no
  build atual.
- Ícones usam glifos monocromáticos (sem SVGs Lucide embutidos ainda); marca no
  sidebar é uma cápsula desenhada (sem monograma P).
- O parser de campos usa `on_key_down` (sem cursor/seleção/IME); densidade e
  reduzir movimento em Aparência são locais quando o schema do daemon ainda
  não expõe `appearance.density`/`reducedMotion`.

## Validação

Backends gráficos: `gpui_platform` 0.3.0 tem `default = ["multithreaded"]` e
só compila o platform Linux com `features = ["wayland", "x11"]` (que habilitam
`gpui_platform_linux/wayland` e `/x11`). Sem essas features o processo sobe
headless: fica vivo, sem janela e sem log. `crates/podstack-gui/Cargo.toml`
declara as duas features; o build exige `wayland-client`, `wayland-protocols`,
`xkbcommon` e headers XCB (`xcb`, `xcb-xkb`).

Para rodar a GUI (o `make run` sobe o daemon e o binário `target/debug/podstack-gui`):

```bash
make run
# ou, em sessão Wayland (niri/Sway etc.):
target/debug/podstack-gui
niri msg windows | grep -A2 PodStack   # App ID esperado: dev.podstack.PodStack
```

```bash
# A GUI é pesada; validar isoladamente com poucos jobs e debug mínimo:
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_TARGET_DIR=/home/marcos/Projetos/podstack/target
cargo check -p podstack-gui
cargo test -p podstack-gui --lib    # 37 testes puros (tokens/format/validation/selection/filter/backend/i18n)
cargo fmt -p podstack-gui -- --check
```

`Cargo.lock` não é alterado/commitado por esta crate; as dependências novas
(`podstack-protocol`, `podstack-core`, `serde`, `serde_json`, `tokio`, `chrono`,
`rust-i18n`) estão declaradas em `crates/podstack-gui/Cargo.toml`.
