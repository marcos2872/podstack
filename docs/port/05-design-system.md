# 05 — Design System: PodStack (port Rust + GPUI)

> **Escopo deste documento:** design system da UI nativa em **Rust + GPUI** (renderização própria, sem CSS/web). O v1 do port gerencia **containers/imagens/volumes/redes (Docker/Podman)** e **máquinas virtuais Linux (QEMU/KVM)**. Kubernetes, domínios/HTTPS, onboarding de 7 etapas, Compose/builds/pods e demais telas do app atual ficam para a fase 2.
> **Produto agêntico:** o port tem CLI completa, servidor MCP local sobre a CLI e skill instalável no cliente do agente, com acesso total consentido e auditado. A superfície de UI/UX para isso (Configurações → Agentes e MCP, painel de auditoria, aprovações) está na **§9**.
> **Base:** `docs/engineering/branding.md`, `ui-map.md`, `architecture.md`, assets aprovados (`assets/`). Clean-room: nada de OrbStack/Docker Desktop/Podman.
> **Convenções:** `px` = pixels lógicos do GPUI (o backend escala por DPI); hex em sRGB; "padrão" = densidade confortável; "compacta" = densidade alternativa. Tokens em `snake_case` no código, `papel.nome` nos diagramas.

---

## 1. Princípios de design e posicionamento de UX

**Direção visual — "console de bancada".** Grafite azulado em três camadas, índigo para ação/foco, ciano só para "está vivo", bordas hairline, tipografia Inter + JetBrains Mono para dados. Sem gradientes, vidro, brilho ou cartões de marketing. A marca aparece na cápsula de 20 px, nos cantos e no cuidado com o alinhamento — não em banners.

**Posicionamento.** O usuário é um dev que sobe containers locais e VMs Linux com SSH no dia a dia. O app tem que parecer um instrumento: abrir em <1 s, dizer o que está rodando, deixar agir com um clique/atalho e não interromper. O port também é **agêntico**: agentes de IA usam o PodStack via MCP (que chama a CLI), só com consentimento explícito e auditoria; o app mostra quem pediu o quê, concede ou nega com contexto e nunca transforma o usuário em apertador de botão no escuro. Referência mental: **terminal + tabela + inspetor**, não "dashboard SaaS". Dark-first (tema claro é par completo, não inversão); silencioso em repouso, denso quando a tarefa pede.

1. **Ferramenta, não vitrine.** Nenhum elemento decorativo compete com o estado dos recursos. Ilustração só em estado vazio, e sempre derivada da cápsula/camadas aprovadas.
2. **Densidade calma.** Linha de 36 px (30 na compacta), uma linha de metadados por recurso, 12–16 px de respiro entre grupos. O detalhe mora no inspetor, não na linha.
3. **Estado nunca só por cor.** Sempre forma + rótulo + cor; "Em execução", "Parado", "Erro (137)". Ação em andamento vira texto ("Parando…"), não só spinner.
4. **Uma ação primária por contexto.** Primária à direita do cabeçalho; destrutiva isolada no `⋯` ou na barra de lote, nunca ao lado de "Iniciar" como default.
5. **Teclado primeiro, mouse equivalente.** Toda ação tem atalho, menu ou paleta; foco visível de 2 px; setas/Space/Enter nas listas; nada exclusivo de hover.
6. **Feedback no lugar do olho.** A mudança aparece onde o clique aconteceu (linha → "Parando…" → "Parado"). Toast só para o que termina em segundo plano ou fora de contexto.
7. **Sem desfazer falso.** Confirmação só para irreversível ou perda de dados. Ação reversível age direto e oferece a inversa ("Parar" → toast com "Iniciar"). Remoção nunca tem "Desfazer".
8. **Ação de agente é ação sua.** Todo acesso de agente é opt-in, aparece com origem (cliente + sessão), respeita a política de permissões e deixa trilha na auditoria. Nada é aprovado por notificação, bandeja ou tempo esgotado; confirmar exige contexto na tela (§9).

**O que evitar deliberadamente:** esferas/órbitas, baleia, roxo Podman, monograma P, cartões grandes com número-gradiente, medidores radiais, hero/onboarding de marketing, sidebar com badges coloridos em tudo.

---

## 2. Arquitetura de informação e navegação

### 2.1 Mapa de telas do v1

| Rota | Tela | Propósito | Ação primária | Fase |
|---|---|---|---|---|
| `/` | **Início** | estado do engine, resumo e ações rápidas (sem gráficos decorativos) | Novo container | v1 (ver decisão) |
| `/containers` | **Containers** | lista + inspetor (Visão geral, Logs, Stats, Terminal, Arquivos) | Novo container | v1 |
| `/images` | **Imagens** | repositório:tag, tamanho, uso; puxar/importar | Puxar imagem | v1 |
| `/volumes` | **Volumes** | nome, driver, tamanho, uso; criar/prune | Criar volume | v1 |
| `/networks` | **Redes** | nome, driver, subnet, containers conectados | Criar rede | v1 |
| `/machines` | **Máquinas** | lista de VMs; entrar no detalhe; criar | Nova máquina | v1 |
| `/machines/:id` | **Detalhe da máquina** | Visão geral, Terminal, Arquivos, Portas, Logs | Iniciar/Parar + SSH | v1 |
| `/agents` | **Agentes** | conexões, aprovações pendentes e auditoria de ações de agentes (MCP/CLI) | Revisar aprovação | v1 |
| `/settings` | **Configurações** | preferências por categoria, incluindo **Agentes e MCP** | — | v1 |
| overlay | **Paleta de comandos** (`Ctrl+K`) | ir para, ações, buscar recursos | — | v1 |
| overlay | **Primeiro uso** | checar engine/socket + 3 dicas de teclado | Ativar engine | v1 (mínimo) |
| — | Compose, Builds, Pods, Devices, Activity, Snapshots, Import/Export de VM | — | — | fase 2 |
| — | Kubernetes, Domínios/HTTPS, Setup em 7 etapas | fora do produto v1 | — | não portar agora |

Itens de fase 2 **não aparecem desabilitados** na sidebar (chrome morto não se justifica); entram por feature flag quando existirem. Superfícies não-GUI do produto agêntico: **CLI completa** (toda ação da UI tem comando equivalente e copiável), **servidor MCP local** (expõe a CLI como ferramentas; sem TCP, só socket local/stdio) e **skill instalável** no cliente do usuário. A UI que governa isso está na §9.

### 2.2 Modelo de janela

- **Janela única** (instância única; segunda instância foca a primeira). Tamanho mínimo **960×600**, padrão **1280×800**, restaura tamanho/posição/maximizado. Decoração CSD do GPUI (36 px, `app_id = dev.podstack.PodStack`); em tiling WM sem decoração o app não desenha título próprio.
- **Três painéis** em Containers/Imagens/Volumes/Redes: `sidebar (224) | lista (flex) | inspetor (360, 320–480)`. Sidebar colapsa para rail de **56 px**. Inspetor é um painel fixo redimensionável ≥1100 px e **drawer sobreposto** de 360 px (sem scrim, fecha com Esc/X/clique fora) entre 960–1099 px.
- **Exceção deliberada — Máquinas:** a lista não tem inspetor; clicar/Enter abre **página de detalhe** (`/machines/:id`) com breadcrumb "← Máquinas". Containers são muitos e comparáveis lado a lado; VMs são poucas e profundas.
- **Configurações é página cheia** (não modal): nav vertical de categorias + conteúdo com largura máxima 760 px. Modal fica reservado a tarefas curtas (criar, confirmar, puxar). Categorias v1 incluem **Agentes e MCP** (ver §9.2).
- **Sidebar — grupo `AGENTES`**: item **Agentes** (`/agents`, ícone `bot` 18) com badge de aprovações pendentes (pill `warning.soft`/`warning.text`, contagem, máx. `9+`); a badge também aparece no ícone da bandeja e na barra de status enquanto houver pendência. O grupo fica visível mesmo com o servidor MCP desligado (a página mostra como ativar).
- **Status bar** inferior de **26 px**: cápsula do engine (dot + "Podman 5.8 · rootless" ou badge "root"), contagem resumida, indicador de jobs em andamento (clicável → popover com progresso) e versão. Quando o servidor MCP está ativo, acrescenta "MCP ativo · 2 conexões" (clicável → `/agents`); em **acesso total**, badge warning persistente "Agentes: acesso total" que abre Configurações → Agentes e MCP. Pendências de aprovação mostram "1 aprovação pendente" (warning).
- **Cabeçalho de página 56 px** (título 22/600 + subtítulo 12 muted + ações à direita) e **toolbar 44 px** (busca, filtros, ordenação; vira barra de lote quando há seleção).
- Persistência: largura da sidebar/inspetor, seção, aba do inspetor, ordenação, densidade e tamanhos de coluna por tela.

### 2.3 Seleção múltipla

- Clique seleciona; `Ctrl+clique` alterna; `Shift+clique` estende intervalo; `Space` alterna a linha focada; `Ctrl+A` seleciona todas as linhas visíveis (filtradas); `Shift+↑/↓` estende; `Esc` limpa.
- Clique direito em linha não selecionada seleciona-a antes de abrir o menu; em linha selecionada preserva o lote.
- A coluna de checkbox (28 px) aparece no hover/foco da lista ou quando há ≥1 selecionado; com teclado, `Space` entra em "modo seleção" e os checkboxes ficam visíveis.
- Com seleção ativa, a toolbar vira **barra de lote**: "3 selecionados" + ações seguras (Iniciar, Parar, Reiniciar) + `⋯` + **Remover** em ghost-danger separado à direita + "Limpar". Contagem anuncia em live region.
- Foco e seleção são distintos: seleção = fundo `bg.selection`; foco = anel interno de 2 px (`focus.ring`) + 2 px de offset. Sem barra vertical de acento.
- Busca, filtro ou troca de seção **limpam a seleção**; ordenação e `F5` preservam (IDs removidos saem da seleção).

### 2.4 Busca, filtros e ordenação

- Busca por seção no toolbar (`Ctrl+F`), debounce 120 ms, case/diacritic-insensitive, termos múltiplos em AND; em Containers casa nome, imagem, ID curto, portas e nome de rede/volume.
- Filtros de status em **segmented**: Containers `Todos | Em execução | Parados`; Imagens/Volumes `Todos | Em uso | Sem uso`; Redes `Todas | Em uso | Padrão`; Máquinas `Todas | Em execução | Paradas`. Contagens sempre visíveis.
- Botão **Filtros** (ícone funil + badge de contagem) para filtros extras (imagem, rede, saúde em Containers; driver em Volumes/Redes; distro em Máquinas). Chips ativos aparecem abaixo do toolbar com `×` individual e "Limpar filtros".
- Rodapé do toolbar mostra "3 de 12 containers" quando há filtro; ordenação em menu (containers: Nome, Criado, Status, Imagem; imagens: Tamanho, Uso, Nome; máquinas: Nome, Estado, Criado).
- Estados distintos: primeira carga (skeleton), atualização com dados (mantém linhas + indicador discreto no toolbar), busca sem resultado ("Nenhum resultado para “api”" + Limpar busca), filtro sem resultado ("Nenhum container corresponde aos filtros" + Limpar filtros), erro (banner + Tentar novamente).

### 2.5 Paleta de comandos (`Ctrl+K`)

**Sim** — app denso e keyboard-first precisa de uma superfície única de descoberta. Overlay centralizado de 560 px, topo em 80 px, altura máx. 60vh: input 44 px, lista virtualizada de 36 px por item agrupada em **Ações** (contextuais à tela/seleção), **Ir para**, **Containers**, **Imagens**, **Máquinas**, **Recentes**. Busca fuzzy; atalho exibido em mono à direita; `↑/↓` percorre, `Enter` executa, `Esc` fecha, `Tab` alterna grupo. Ação destrutiva só aparece com seleção e abre a confirmação ("Remover selecionado…"); nunca executa direto. Comandos: Novo container, Nova máquina, Puxar imagem, Criar volume, Criar rede, Iniciar/Parar selecionado, Abrir logs, Abrir terminal, Alternar tema, Recolher sidebar, Configurações, **Revisar aprovação pendente…** (abre o diálogo de aprovação; nunca aprova) e **Abrir Agentes**. Enquanto um terminal tem o foco, atalhos globais ficam suspensos (exceto os do próprio terminal).

### 2.6 Atalhos de teclado

| Atalho | Escopo | Ação |
|---|---|---|
| `Ctrl+K` | global | abrir paleta de comandos |
| `Ctrl+,` | global | Configurações |
| `Ctrl+B` | global | recolher/expandir sidebar |
| `Ctrl+Shift+B` | lista | mostrar/ocultar inspetor |
| `Ctrl+F` | tela | focar busca da seção (na busca, `Esc` limpa; 2º `Esc` sai) |
| `F5` | global | atualizar dados da tela |
| `Alt+1…7` | global | Início, Containers, Imagens, Volumes, Redes, Máquinas, Agentes |
| `F6` / `Shift+F6` | global | próximo/anterior painel (sidebar → lista → inspetor) |
| `Ctrl+Shift+D` | listas | alternar densidade padrão/compacta |
| `F1` | global | folha de atalhos |
| `Ctrl+Q` | global | sair (fecha o app, inclusive na bandeja) |
| `↑` `↓` `Home` `End` `PgUp` `PgDn` | lista | mover linha focada |
| `Shift+↑/↓` | lista | estender seleção |
| `Space` | lista | alternar seleção da linha focada |
| `Ctrl+A` | lista | selecionar todas as linhas visíveis |
| `Ctrl+Enter` | lista | ação primária na linha (Iniciar/Parar) |
| `Enter` | lista | abrir detalhe (máquina) ou focar inspetor (container) |
| `Ctrl+Shift+L` | lista | abrir aba Logs |
| `Ctrl+Shift+T` | lista | abrir aba Terminal (exec/SSH) |
| `Ctrl+Shift+C` | lista | copiar ID da linha focada/selecionada |
| `Delete` | lista | remover seleção (abre confirmação) |
| `Shift+F10` / tecla Menu | lista | menu de contexto da linha |
| `Ctrl+N` | global | novo recurso do contexto (container, máquina, imagem…) |
| `Esc` | global | fechar overlay/menu; senão limpar seleção; em detalhe da máquina, voltar à lista |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | terminal | copiar/colar (o terminal captura o resto) |
| `Enter` / `Esc` | diálogos | confirmar quando válido / cancelar (se job em curso, confirma o cancelamento) |
| `Esc` / `Tab` | aprovação de agente | `Esc` = **Negar** (não apenas fechar); `Enter` ativa o botão focado, que por padrão é **Negar** |
| `←/→` `Home/End` | abas | trocar aba com foco no tablist |

Atalhos globais são configuráveis (fase 2) e nunca roubam teclas de campos de texto ou do terminal. **Não existe atalho que aprove** uma ação de agente: a aprovação exige abrir/revisar o diálogo ou o cartão (§9.5).

### 2.7 Bandeja e notificações

- Ícone: cápsula compacta (`podstack-capsule-tray`) com badge de atenção (`#D29922`) ou erro (`#F85149`). Menu: **Abrir PodStack**, **Aprovações pendentes (N)** (submenu com um item por pedido — "Claude Code · remover container “api”…" — que abre a janela já no diálogo de aprovação; o menu da bandeja **não** tem Permitir/Negar), submenus **Containers** e **Máquinas**, **Início**, **Agentes**, **Configurações**, **Sair**.
- Clique esquerdo abre/foca a janela; clique do meio abre Início. Fechar a janela esconde para a bandeja apenas se "Manter na bandeja" estiver ativo (padrão ligado; primeira vez mostra um toast explicando que `Ctrl+Q` encerra). `Ctrl+Q` encerra sempre.
- Notificações do sistema só para eventos de fundo relevantes: máquina pronta, VM desligou inesperadamente, falha de job longo, daemon caiu, **pedido de aprovação de agente** (clique traz a janela e abre a decisão; nunca aprova) e, em **acesso total**, mutação feita por agente enquanto a janela está oculta. Sem notificação para clique direto do usuário. Tooltip da bandeja: "PodStack — 1 aprovação pendente".

---

## 3. Fundações visuais

### 3.1 Grid, layout e breakpoints

- Grade base **4 px**; colunas de formulário em 2 colunas com gutter de 16 px (colapsam para 1 coluna <560 px de largura do diálogo).
- Breakpoints de janela: **compacto** 960–1099 (sidebar rail 56, inspetor drawer 360), **regular** 1100–1499 (sidebar 224, inspetor fixo 360), **wide** ≥1500 (inspetor 400, Início em 3 colunas). Não há layout mobile.
- Larguras: sidebar 224/56; inspetor 360 (320–480, handle de 4 px); conteúdo de Configurações máx. 760; Início máx. 1120; estado vazio máx. 420; diálogos 440 (confirmação), 520 (form curto), 680 (criar container), 840 (criar máquina, 2 colunas). Alturas: header 56, toolbar 44, status bar 26, linha 36/30, cabeçalho de tabela 30/26, abas 34, navbar 34/30.
- Listas grandes usam virtualização (`uniform_list`), cabeçalho fixo (*sticky*) e nunca re-renderizam a lista inteira por mudança de uma linha.
- Alinhamento: texto à esquerda; números/tamanhos/idades à direita com `tnum`; ações à direita do cabeçalho e da linha; ícones alinhados ao centro óptico do texto (não ao topo).

### 3.2 Espaçamento e raios

| Token | px | Uso típico |
|---|---|---|
| `space.2xs` | 2 | ajuste óptico de ícone, padding de segmented |
| `space.xs` | 4 | gap entre ícone e badge, separador interno |
| `space.sm` | 6 | gap de ícone em botão, padding de menu |
| `space.md` | 8 | gap de botões, padding vertical de linha compacta |
| `space.lg` | 12 | padding-x de linha/input, gap de coluna |
| `space.xl` | 16 | padding de card/inspetor, gutter de formulário |
| `space.2xl` | 20 | padding de header/diálogo |
| `space.3xl` | 24 | entre seções, topo de estado vazio |
| `space.4xl` | 32 | blocos de Configurações, padding de página |
| `space.5xl` | 40 | separação de grupos na Início |
| `space.6xl` | 48 | estado vazio vertical, cabeçalho de onboarding |

Raios: `radius.xs` 4 (checkbox, kbd), `radius.sm` 6 (botões, inputs, itens de nav, linhas selecionadas), `radius.md` 10 (cards, painéis, menus, popovers), `radius.lg` 14 (diálogos), `radius.pill` 999 (badges/status/chips). Nunca raios maiores que 14 fora de pills.

### 3.3 Tipografia

- **UI:** Inter (OFL-1.1, embutir para métricas iguais em Fedora/Ubuntu) → fallback `Noto Sans`, `DejaVu Sans`, `system-ui`, sans-serif.
- **Dados/código:** JetBrains Mono (OFL-1.1, embutir) → `Noto Sans Mono`, `DejaVu Sans Mono`, monospace. IDs, portas, caminhos, comandos, logs, tamanhos em tabela.
- Números em tabelas/estatísticas com `tnum` (OpenType feature; se o backend não expor, usar mono para colunas numéricas). Nunca fonte de ícones.

| Papel | Tamanho / linha | Peso | Tracking | Uso |
|---|---|---|---|---|
| `display` | 28 / 34 | 700 | -0.02em | onboarding e estado vazio de destaque (raro) |
| `title.page` | 22 / 28 | 600 | -0.02em | título de página |
| `title.section` | 17 / 24 | 600 | -0.01em | título de seção grande (Início) |
| `title.card` | 15 / 20 | 600 | 0 | nome no inspetor, título de diálogo (16/22) |
| `body` | 13 / 19 | 400 | 0 | texto padrão, células, rótulos de campo |
| `body.medium` | 13 / 19 | 500 | 0 | item de nav, nome de recurso, botão md |
| `small` | 12 / 17 | 400 | 0 | metadados, ajuda, timestamps |
| `label` | 11 / 15 | 600 | +0.06em | caixa alta só em cabeçalho de tabela e seção de inspetor/Configurações |
| `mono` | 12 / 18 | 400 | 0 | logs, terminal (padrão), IDs, caminhos |
| `mono.sm` | 11 / 16 | 400 | 0 | atalhos, portas, metadados mono |
| `stat` | 20 / 24 | 600 | -0.01em | valor de StatCard (`tnum`) |
| `button.sm/md/lg` | 12/16 · 13/16 · 14/20 | 500 | 0 | botões |

Piso absoluto **11 px** para qualquer informação; 11 px só para labels/atalhos/metadados. Títulos com tracking negativo; nunca caixa alta em corpo de texto ou botão. Truncamento: fim com `…` + tooltip para nomes; meio para IDs longos/hashes (`3f9a…c1b2`) e caminhos; valores do inspetor quebram com `overflow-wrap: anywhere`. Prosa (estado vazio) máx. 72 caracteres por linha.

### 3.4 Cor — paleta e papéis semânticos

Dark é o tema de assinatura; o claro é desenhado par a par. Contraste verificado (WCAG 2.2, sRGB):

| Token | Dark | Light | Uso |
|---|---|---|---|
| `bg.canvas` | `#0E1116` | `#F2F4F8` | fundo da janela, cabeçalho, toolbar |
| `bg.surface` | `#151920` | `#FFFFFF` | painéis, tabela, inspetor, cards |
| `bg.raised` | `#1B2029` | `#F8FAFC` | inputs, StatCard, linhas alternadas? (não usar zebra) |
| `bg.overlay` | `#222833` | `#FFFFFF` | menus, popovers, tooltips, toasts, diálogos |
| `bg.hover` | `#1F2530` | `#F1F3F7` | hover de linha/item/botão ghost |
| `bg.active` | `#28303D` | `#E8ECF2` | pressed, trilho de progresso/skeleton, segmento selecionado |
| `bg.selection` | `#262B58` | `#E7E9FB` | linha/item selecionado (texto `text.primary`/`text.secondary`) |
| `bg.scrim` | `rgba(5,7,10,.60)` | `rgba(26,31,39,.40)` | fundo de modal |
| `border.subtle` | `#252C37` | `#E4E8EF` | divisórias decorativas, borda de card |
| `border.default` | `#303845` | `#D3DAE4` | borda de painel/menu, separador de toolbar |
| `border.control` | `#606C80` | `#7F8C9E` | **borda de controle** (input, select, checkbox): ≥3:1 |
| `border.strong` | `#8A96A8` | `#5E6B7D` | hover de controle, ênfase |
| `text.primary` | `#E7EBF2` | `#1A1F27` | texto principal |
| `text.secondary` | `#9CA6B5` | `#525D6D` | metadados, descrições, texto em seleção |
| `text.muted` | `#7D8899` | `#6B7688` | tempo, contadores, placeholders (não usar sobre `bg.canvas` no claro) |
| `text.disabled` | `#4B5565` | `#A4AEBC` | desabilitado (isento de contraste) |
| `text.on-accent` | `#FFFFFF` | `#FFFFFF` | texto sobre `accent.fill` e `danger.fill` |
| `accent.text` | `#A5B4FC` | `#3730A3` | link, ícone ativo, texto de foco |
| `accent.fill` | `#4F46E5` | `#3730A3` | botão primário (branco sobre: 6,3:1 / 9,9:1) |
| `accent.fill.hover` | `#5B5FEF` | `#4341C0` | hover do primário (branco 4,85 / 7,6) |
| `accent.fill.pressed` | `#4338CA` | `#2E2890` | pressed |
| `accent.brand` | `#6366F1` | `#6366F1` | marca em UI, underline de aba ativa, linha de gráfico |
| `accent.strong` | `#3730A3` | `#3730A3` | cápsula/logo, preenchimentos de marca |
| `accent.soft` | `#23264A` | `#E7E9FB` | fundo de badge/segmento selecionado suave |
| `focus.ring` | `#A5B4FC` | `#3730A3` | anel de foco 2 px (8,8:1 / 9,9:1 sobre `bg.surface`) |
| `running` | `#22D3EE` | `#0891B2` | dot/indicador "em execução", série de rede (nunca texto pequeno) |
| `success.fg` / `.text` / `.soft` | `#3FB950` / `#3FB950` / `#12261A` | `#1A7F37` / `#146C2E` / `#E6F4EA` | saudável, concluído |
| `warning.fg` / `.text` / `.soft` | `#D29922` / `#D29922` / `#2A2110` | `#9A6700` / `#7A5200` / `#FFF4D6` | atenção, iniciando, pausado |
| `danger.fg` / `.text` / `.soft` | `#F85149` / `#F85149` / `#2E1717` | `#CF222E` / `#B42318` / `#FCE8E8` | erro, `exited≠0`, ação destrutiva (texto/ícone) |
| `danger.fill` | `#C93C37` | `#CF222E` | botão destrutivo de confirmação (branco 5,0 / 5,4) |
| `info.fg` / `.text` / `.soft` | `#58A6FF` / `#58A6FF` / `#12233A` | `#0969DA` / `#0A5BBD` / `#E5F0FB` | links informativos, dica, aviso neutro |

Regras de cor:
- **Índigo** = ação/foco/marca. **Ciano** = "vivo/executando". **Verde** = saudável/sucesso. **Âmbar** = atenção. **Vermelho** = erro/destrutivo. **Azul info** = informação/links. Nada de cor sem papel.
- Ciano e `*.fg` nunca como texto pequeno sobre claro; rótulos usam `*.text` sobre `*.soft` ou `text.primary`.
- Seleção usa só `bg.selection` + texto; status usa forma + rótulo. Hover/active nunca mudam layout (sem deslocamento, sem mudança de largura de botão).
- Pares conferidos: `text.primary`/surface 14,7 (dark) e 16,6 (light); `text.secondary` 7,2/6,7; `text.muted` 4,9/4,6; `accent.text` 8,8/9,9; textos de status sobre `*.soft` 5,0–6,3 (dark) e 5,6–6,3 (light); branco sobre `accent.fill` 6,3/9,9.
- **Agentes:** identidade em `accent.soft` + ícone `bot`; aprovação pendente e expiração em `warning`; escopo "somente leitura" em `info.soft`/`info.text`; "acesso total" e ação destrutiva em `warning`/`danger`; auditoria usa neutros + badges de resultado (`success`/`danger`/`text.muted`). Nenhuma cor nova para agentes.
- `border.control` ≥3:1 contra `bg.surface`/`bg.raised`; bordas decorativas podem ser sutis.
- Tema segue o sistema por padrão, com opção Claro/Escuro/Sistema em Configurações → Aparência.

### 3.5 Elevação, bordas e sombras

| Nível | Uso | Dark | Light |
|---|---|---|---|
| 0 | superfícies em repouso | sem sombra; borda `border.subtle` | idem |
| 1 | tooltip, kbd, toast | `0 1px 2px rgba(0,0,0,.28)` | `0 1px 2px rgba(16,24,40,.08)` |
| 2 | menu, popover, dropdown, drawer | `0 6px 16px rgba(0,0,0,.36)` | `0 6px 16px rgba(16,24,40,.12)` |
| 3 | diálogo modal | `0 16px 40px rgba(0,0,0,.48)` | `0 16px 40px rgba(16,24,40,.18)` |

- Bordas: **1 px** sempre (controles, cards, menus, dividers); **2 px** só em anel de foco, underline de aba ativa e barras de progresso. Nunca 3 px decorativo, nunca card dentro de card com borda dupla.
- Elevação no dark também é sinalizada pela troca de superfície (`canvas → surface → raised → overlay`), não só pela sombra. Sem *glassmorphism*, blur de fundo ou brilho.

### 3.6 Densidade

| Métrica | Padrão | Compacta |
|---|---|---|
| Linha de lista/tabela | 36 px | 30 px |
| Cabeçalho de tabela | 30 px | 26 px |
| Toolbar | 44 px | 38 px |
| Botão / input / select | 32 px | 28 px |
| Item de nav / menu | 34 / 30 px | 30 / 26 px |
| Padding-x de célula | 12 px | 8 px |
| Fonte de célula | 13/19 | 12,5/17 |

Densidade afeta listas, tabelas, toolbars e botões; **diálogos e Configurações permanecem no padrão**. Alternável em Configurações → Aparência ou `Ctrl+Shift+D`; persiste por usuário. Alvo mínimo de clique: 28×28 px (linha inteira clicável de 30 px é aceitável), 32×32 recomendado em toolbars.

### 3.7 Iconografia

- **Lucide** (ISC, compatível com GPL-3.0-or-later) como base, embutido como SVG (`include_bytes!` + `svg()`), traço 1,5 px em 16/20/24 px (1,75 em 20/24 se necessário). Tamanhos: 16 (botões, linhas, inline), 18 (sidebar), 20 (cabeçalho/estado vazio pequeno), 24 (ilustração secundária). Nunca <14.
- Ícones herdam `currentColor` via `text_primary`/`text_secondary`; acento só no item ativo/selecionado ou semântica de status. Ícones de distro: círculo + letra original (U/D/F/A), sem logos de terceiros.
- Marca: `podstack-capsule-small.svg` em 16/20 (bandeja, sidebar rail), `podstack-capsule.svg` em 24 (sidebar expandida), `podstack-layers.svg` 40–48 em estados vazios/página de boas-vindas. **Nunca** monograma P, esferas, órbitas.
- Todo botão só de ícone tem tooltip + `aria_label`; ícone decorativo é oculto do leitor de tela; status combina ícone/forma + texto.
- Ações do sistema têm glifos convencionais: `+` Novo, `▶` Iniciar, `■` Parar, `↻` Reiniciar, `🗑`/lixeira Remover, `⧉` Copiar, `⋯` Mais, `⌄` Expandir, `×` Fechar, `⚙` Configurações. (Emoji só como metáfora aqui; na UI são SVGs.)

### 3.8 Movimento

Movimento é de estado, curto e funcional. No GPUI, anima-se um `f32` de progresso com `with_animation` / `Animation` e interpola-se cor/posição/opacidade; loops (shimmer, spinner, indeterminate) são `Animation` repetida num `cx.spawn` ou `on_next_frame`. Não há transições CSS nem animação de layout de lista.

| Token | Duração | Easing | Onde |
|---|---|---|---|
| `motion.instant` | 0 ms | — | troca de tema/densidade, `reduced motion` |
| `motion.fast` | 90 ms | `cubic-bezier(0.2, 0, 0, 1)` | hover/pressed, cor de linha, checkbox, foco |
| `motion.base` | 140 ms | `cubic-bezier(0.2, 0, 0, 1)` | popover/menu/tooltip (fade + 2 px), toast (slide 8 px + fade) |
| `motion.slow` | 180 ms | `cubic-bezier(0.2, 0, 0, 1)` | colapsar sidebar, drawer do inspetor, expandir seção |
| `motion.overlay` | 220 ms | `cubic-bezier(0.2, 0, 0, 1)` | diálogo (fade do scrim + scale 0.98→1) |
| `motion.spinner` | 700 ms | linear, loop | spinner 14/16 px |
| `motion.shimmer` | 1400 ms | ease-in-out, loop | pulso de opacidade do skeleton (0.55→1) |
| `motion.indeterminate` | 1500 ms | ease-in-out, loop | barra de progresso indeterminada (30% da largura) |

- Só animar: cor/opacidade, largura da sidebar, posição do drawer, scale do diálogo, entrada de toast, loops de carregamento. **Não** animar: linhas de lista, ordenação, conteúdo de scroll, números (contam direto), hover com deslocamento.
- `reduced motion` (preferência do sistema ou Configurações → Aparência): todas as durações viram 1 ms, shimmer vira estático, spinner mantém rotação mínima ou vira texto "Carregando…" na primeira pintura; nenhuma animação de entrada/saída.
- Orçamento: 60 fps com lista de 2 000 linhas; nenhuma animação bloqueia a thread de UI; streams de logs/stats fazem *coalescing* para ≤1 frame por atualização.

---

## 4. Biblioteca de componentes

### 4.1 Matriz universal de estados (interativos)

| Estado | Superfície | Borda | Texto/ícone | Notas |
|---|---|---|---|---|
| Default | papel do componente | `border.control` (campos) ou `border.subtle` (cards) | `text.primary` | repouso silencioso |
| Hover | `bg.hover` (ghost/secondary) ou `accent.fill.hover` (primário) | `border.strong` em campos | `text.primary` | 90 ms; sem deslocar layout |
| Active/pressed | `bg.active` ou `accent.fill.pressed` | mantém | `text.primary` | escala 0.99 permitido só em botão |
| Focus-visible | igual ao default | **anel 2 px `focus.ring` + offset 2 px** | igual | só foco por teclado; nunca removido; em linhas, anel interno para não cortar |
| Selected | `bg.selection` | nenhuma ênfase extra | `text.primary`; secundário `text.secondary` | sem barra lateral; checkbox marcado |
| Disabled | `bg.surface`/`bg.raised` | `border.subtle` | `text.disabled` | sem hover, cursor default; motivo em tooltip quando não óbvio |
| Loading | mantém | mantém | spinner 14 px + rótulo progressivo ("Parando…") | largura preservada, `aria-busy`, desabilitado |
| Error | `bg.surface`; campo com `danger.text` | `border` = `danger.fg` | texto de erro `danger.text` + ícone | erro inline com causa e ação; nunca só borda vermelha |

Transições de estado nunca são o único sinal de erro/sucesso. `busy`/`invalid`/`selected` sempre expostos à acessibilidade.

### 4.2 AppShell e Sidebar

- **Anatomia:** faixa da marca (cápsula 20 px + "PodStack" 15/600; no rail só cápsula), grupos `WORKSPACE` (Início, Containers, Imagens, Volumes, Redes, Máquinas) e rodapé (cápsula do engine com dot + "Podman 5.8 · rootless" / badge "root", botão Configurações, botão recolher). Itens: ícone 18 + rótulo 13/500 + contador tabular 11.5 mono à direita (máx. "99+").
- **Tamanhos:** 224 px (rail 56), item 34/30, padding-x 10, radius 6, gap ícone-rótulo 10, entre grupos 16. Grupo com label 11/600 uppercase +0.06em (oculto no rail).
- **Variantes:** expandida/rail; item normal, selecionado (`bg.selection`, ícone `accent.text`, texto 500) e hover (`bg.hover`); badge de atenção (dot 6 warning) quando há container do grupo com erro ou atualização pendente.
- **Estados:** foco = anel interno 2 px; disabled = `text.disabled` com tooltip explicando (ex.: daemon offline); recolher/expandir anima largura em 180 ms; estado persiste.
- **A11y/GPUI:** `<nav aria-label="Navegação principal">`, item atual com `aria-current="page"`; botão de recolher com nome "Recolher barra lateral" (`Ctrl+B`); foco volta ao botão de recolher/item após expandir; rail mostra tooltip com nome + atalho. Implementar como entidade `Sidebar` com `v_flex` e lista fixa (não `uniform_list`).

### 4.3 PageHeader e Toolbar

- **Anatomia header (56 px):** título 22/600 + subtítulo 12 muted opcional (resumo do engine/contagem); ações à direita: `⋯` (overflow), secundárias (ícone 32/28) e **primária** (32/28, última). Em detalhe de máquina: breadcrumb + nome + status à esquerda.
- **Toolbar (44/38):** busca (280 px, encolhe até 180), filtros segmented, botão Filtros, espaçador, ordenação (menu), atualizar (F5); em seleção ativa, vira barra de lote: "**3 selecionados**" + ações + Remover + Limpar.
- **Estados:** busca vazia mostra placeholder contextual ("Buscar containers…"); botão de atualizar gira 1× em 400 ms e desabilita durante o refresh; ações desabilitadas com tooltip do motivo. Header e toolbar não rolam com a lista (sticky).
- **A11y/GPUI:** header como `h1` visual + `aria_label`; toolbar `role="toolbar"` com navegação por setas entre grupos? Manter Tab; botões com `aria_label`; busca com `role="searchbox"`. `h_flex().justify_between()` e `border_b_t_1()`; altura fixa em px.

### 4.4 ResourceList e ResourceRow

- **Anatomia da linha (36/30):** [checkbox 16, coluna 28] [status dot 8, coluna 20] [nome 13/500 flex, truncado] [células secundárias] [ações rápidas no hover: ação primária de ciclo de vida + Logs + `⋯`, botões 24 dentro de alvo 28]. Cabeçalho de 30/26: label 11/600 uppercase + seta de ordenação (▲/▼ `accent.text`); clicar cicla asc → desc → padrão.
- **Colunas por tela:** Containers: Nome (flex ≥160) · Status (120) · Imagem (flex 160–220) · Portas (120 mono) · Idade (64 direita). Imagens: Repositório:tag (flex) · ID (76 mono) · Tamanho (80 dir.) · Uso (64 dir.). Volumes: Nome (flex) · Driver (72) · Tamanho (80 dir.) · Uso (flex). Redes: Nome (flex) · Driver (72) · Subnet (140 mono) · Containers (flex). Máquinas: Nome (flex) · Distro (140) · Estado (130) · SSH (140 mono) · Recursos (110 mono).
- **Estreitamento:** abaixo de ~900 px de lista esconder Portas e Imagem (Containers), ID (Imagens), Driver (Volumes), Subnet (Redes); o inspetor continua com tudo. Nunca quebrar em duas linhas.
- **Estados:** hover mostra ações (90 ms); selecionada = `bg.selection`; foco = anel interno 2 px; carregando = 6 skeleton rows com as mesmas colunas; vazio = EmptyState; erro de linha (container em erro) = dot/ícone danger + "Erro (137)" e tooltip com a mensagem; duplo-clique = ação primária (Enter/abrir).
- **A11y/GPUI:** lista `role="listbox"`/`aria-multiselectable` com `aria-activedescendant` e roving focus; nome acessível da linha = "api, Em execução, nginx:1.27, porta 8080 para 80, criado há 15 minutos" + estado selecionado. Ações ocultas no hover também existem no menu de contexto (`Shift+F10`) e na paleta. `uniform_list` com altura fixa; scrollbar fina e sempre visível ao rolar.

### 4.5 StatusDot e StatusBadge

- **Dot:** círculo 8 px; `running` = preenchido ciano; `stopped` = anel 1,5 px `text.muted` vazado; `paused` = duas barras 2×6 warning; `starting/restarting` = arco de 270° warning/ciano (sem pulsar); `error` = losango/`!` danger. Sempre acompanhado de rótulo textual na coluna.
- **Badge (pill 20 px, pad-x 8, radius 999, 1px `*.fg` 35% alfa, fundo `*.soft`, texto 11.5/500 `*.text`):** "Em execução", "Parado", "Erro (137)", "Saudável", "Não saudável", "Verificando", "Iniciando", "Parando", "Provisionando", "Rootless" (neutro `accent.soft`), "root" (warning quando rootful).
- **Regras:** cor + forma + texto; nunca só ponto; status cru do engine (`running`, `exited`) fica no tooltip/Inspetor, não na lista. Labels em §6.
- **GPUI/a11y:** dot decorativo (`aria-hidden`), badge com texto real; em listas o leitor lê o texto do status.

### 4.6 Botões (`Button`, `IconButton`)

- **Variantes:** `primary` (`accent.fill`, texto branco; hover `accent.fill.hover`); `secondary` (`bg.surface`, borda `border.control`, texto primary; hover `bg.hover`); `ghost` (transparente, texto secondary; hover `bg.hover`+primary; usado em toolbars); `danger` (sólido `danger.fill` + branco, **só** no botão de confirmação destrutiva); `danger-ghost` (texto `danger.text`, hover `danger.soft`, para Remover em menus/linhas); `link` (`accent.text`, sublinha no hover).
- **Tamanhos:** `sm` 28 (12/16, pad-x 10), `md` 32 (13/16, pad-x 12), `lg` 40 (14/20, pad-x 16); `IconButton` 28/32/36 quadrado; ícone 16 (14 em sm), gap 6. Radius 6. Primária com largura mínima de 84 px em diálogos; nunca encolhe ao trocar para loading.
- **Estados:** ver §4.1; loading troca o ícone por spinner 14 e o rótulo para gerúndio ("Parando…"), desabilita e mantém largura; disabled usa `bg.active`/`text.disabled`/`border.subtle`; botão não tem estado de erro (erro vai para banner/inline). Foco: anel 2 px + offset 2 px.
- **A11y/GPUI:** nome do texto; `IconButton` exige `aria_label` (= tooltip) e nunca usa nome de arquivo; `aria-busy`/`disabled`; Implementar com `Button` como `RenderOnce` (variante, tamanho, ícone, loading) e `on_click`; hover via `on_hover` + `state.hovered`.

### 4.7 Campos: `SearchField`, `Input`, `Select`, `Checkbox`, `Switch`, `Radio`

- **SearchField** (32/28): ícone 16 muted à esquerda, placeholder contextual, botão limpar `×` (alvo 28) quando não vazio, dica de atalho `Ctrl+F` em `kbd` (11 mono) à direita quando sem foco; borda `border.control`, fundo `bg.raised`. Foco: borda `accent.brand` + anel 2 px. `Esc` limpa; segundo `Esc` sai. Sem estado de erro. Debounce 120 ms.
- **Input** (32/28): rótulo acima 12/500; ajuda 11.5 muted abaixo (altura mínima reservada 16 px); sufixo de unidade ("GiB", "MB") em `text.muted`; prefixo opcional (ícone 16). Variante **mono** para imagem, caminho, comando, portas. Erro: borda `danger.fg` + linha 11.5 `danger.text` com ícone de alerta; `aria-invalid` + `aria-describedby`; validação no blur (e no submit), erro some ao editar. Readonly = `bg.canvas`, sem hover; disabled = `text.disabled`/`bg.surface`.
- **Select** (32/28): mesmo corpo do Input + chevron 16; abre menu ancorado (largura ≥ campo, máx. 320, altura máx. 280 com scroll); item selecionado com check `accent.text`; suporte a teclado completo e typeahead; abre com `Enter`/`Space`/`↓`; fecha com `Esc`; botão com `role="combobox"` e `aria-expanded`.
- **Checkbox** (caixa 16, radius 4, borda `border.control`, fundo `bg.raised`; marcado = `accent.fill` + check branco 12; indeterminado = traço; rótulo 13, alvo 28). `Space` alterna; em lote, cabeçalho suporta indeterminado. Radio 16 circular para escolha exclusiva rara (ex.: modo de rede).
- **Switch** (trilho 34×20, knob 16, radius 999; on = `accent.fill`, off = `bg.active` + borda `border.control`; 90 ms) só para preferências aplicadas na hora (Configurações, "Seguir logs", "Encaminhar SSH agent"). `role="switch"` + `aria-checked`; `Space` alterna.
- **Regras de formulário:** uma coluna em diálogos curtos ou 2 colunas ≥640 px (gutter 16, linha 20); nunca validar enquanto o usuário digita (exceto comprimento/força com debounce); erro de campo nunca vira toast; ao falhar submit, focar o primeiro campo inválido e mostrar resumo no topo se forem ≥3 erros. `Enter` envia quando válido e não há textarea focada; `Esc` cancela.

### 4.8 Abas e Segmented control

- **Tabs (páginas/detalhe/inspetor):** altura 34, rótulo 13/500 `text.secondary`, ativa `text.primary` + underline 2 px `accent.brand`; contador opcional 11 mono muted; hover `bg.hover`; foco em anel; `←/→/Home/End` com roving focus; `role="tablist"/"tab"`, `aria-selected`, painel `aria-labelledby`. Em excesso, scroll horizontal com fade nas bordas (sem setas extras). Inspetor de container: `Visão geral · Logs · Stats · Terminal · Arquivos`; detalhe de máquina: `Visão geral · Terminal · Arquivos · Portas · Logs`.
- **Segmented:** trilho `bg.surface`/`bg.raised` com borda `border.subtle`, padding 2, radius 6; segmento 28/24, radius 4; selecionado `bg.active` + `text.primary`; não selecionado `text.secondary`; usado em filtros de status e escolhas binárias (ex.: "Aplicar a: todos/este"). Nunca para navegação de página.
- **GPUI/a11y:** estado ativo derivado do enum da tela; underline desenhado com `border_b_2` no filho ativo; não usar `Tabs` nativo de widget.

### 4.9 Inspector e KeyValue

- **Anatomia (360, 320–480):** cabeçalho fixo 44 (nome 15/600 truncado + badge de status + ações: primária 32 + `⋯`) → tab bar 34 → corpo com scroll, padding 16, gap entre seções 20. Seções: título 11/600 uppercase + chevron de colapso (persistido) + ação opcional ("Copiar tudo"); `KeyValue`: grade label 96 px (12 `text.muted`) / valor 13 `text.primary` (mono 12 para ID, portas, caminho, imagem); espaçamento vertical 6; divisória `border.subtle` entre seções, nunca entre cada linha.
- **Copiar:** botão `⧉` 24 px aparece no hover/foco da linha (alvo 28); copia e troca o ícone por check `success.fg` por 1,2 s — **sem toast**. Valores longos: `overflow-wrap: anywhere` no inspetor, nunca scroll horizontal de texto. Hash/ID longo: monograma de 8+4 no meio com tooltip do valor completo.
- **Estados:** seleção abre o inspetor; fechar mantém seleção (reabre com `Ctrl+Shift+B`); sem seleção mostra dica "Selecione um recurso para ver os detalhes."; aba sem dados: "Sem dados para exibir."; erro de aba: banner inline danger com "Tentar novamente" **sem** apagar cabeçalho/abas; carregando aba: skeleton de 4 linhas key-value. Handle de resize de 4 px (hit 8) com linha `accent.brand` no arraste; largura persiste.
- **A11y/GPUI:** `role="complementary"` + `aria_label="Detalhes de api"`; abas e foco descritos acima; corpo com `overflow_y_scroll`; `KeyValue` com `h_flex` + largura fixa de label; linhas copiáveis são botões reais (não div com onClick), alcançáveis por Tab.

### 4.10 LogViewer e Terminal

- **LogViewer:** barra 32 com toggle **Seguir** (pill; ligado `accent.soft` + `accent.text`, pausado `text.secondary`), busca 160, `Wrap`, `Timestamps`, exportar, limpar (ghost; apenas buffer local, sem confirmação). Corpo em `code.bg` (dark `#0B0D11`, light `#F6F8FA`), mono 12/18, buffer 10 000 linhas, virtualizado, seleção por arraste com `bg.selection`. `stderr` em `danger.text` (não vermelho puro); timestamp 11 `text.muted`. Busca destaca com fundo `warning` 25% + texto primary e contador "2/7". Auto-scroll pausa ao rolar para cima; pill central inferior "3 novas linhas ↓" (clique/`End` volta ao fim e retoma). Vazio: "Nenhuma saída ainda."; conectando: skeleton de 3 linhas; erro: banner inline "Não foi possível ler os logs" + Tentar novamente.
- **Terminal:** mesma superfície de código; emulação via `alacritty_terminal` (Apache-2.0, compatível) renderizada em `canvas()`/texto do GPUI; mono 12/18 (configurável 11–16), cursor bloco `accent.brand` sem piscar por padrão; seleção `bg.selection`; paleta ANSI de 16 cores própria por tema (dark: `#1B2029 #F85149 #3FB950 #D29922 #6366F1 #BC8CFF #22D3EE #E7EBF2`, brights `#3B4452 #FF7B72 #56D364 #E3B341 #A5B4FC #D2A8FF #6EE7F9 #FFFFFF`; light: `#1A1F27 #CF222E #1A7F37 #9A6700 #3730A3 #8250DF #0891B2 #F6F8FA`, brights `#525D6D #B42318 #146C2E #7A5200 #6366F1 #A475F9 #0E7490 #FFFFFF`).
- **Chrome do terminal:** barra 32 com "api · /bin/sh" (ou "SSH dev@127.0.0.1:2222") 12/500, status "Conectado" (dot success) e ações `Copiar`, `Reconectar`, `Nova sessão em janela`/`Abrir em janela`; desconectado = status muted + [Reconectar] e corpo legível; falha de conexão = mensagem inline no corpo com [Tentar novamente] e [Copiar comando]. Clique foca o terminal (anel 2 px em volta da área); digitação vai 100% para a sessão; `Ctrl+Shift+C`/`Ctrl+Shift+V`; atalhos globais suspensos enquanto focado.
- **A11y:** logs expõem texto (leitor lê linha a linha; contêiner com `aria_label` "Logs de api", live region só quando "Seguir" está ligado e o usuário pediu); terminal é uma limitação conhecida de leitores de tela — documentar e oferecer logs como alternativa; contraste dos 8 ANSI ≥ AA sobre `code.bg`.

### 4.11 Estatísticas: `StatCard`, `Sparkline`, `ProgressBar`

- **StatCard** (largura mín. 140, pad 12, `bg.raised`, borda `border.subtle`, radius 10): label 11/600 uppercase muted; valor `stat` 20/600 com unidade 12 muted; linha opcional de contexto 11.5; `Sparkline` 64×20 à direita/rodapé. Sem gradiente, sem ícone colorido decorativo.
- **Sparkline:** 60 amostras (janela 60 s), linha 2 px `accent.brand` (CPU/memória/disco) ou `running` (rede), sem preenchimento (ou 8% alfa), linha de base `border.subtle` 1 px; sem eixos; tooltip no hover (hora local + valor); não é foco de teclado, pois **todo valor é exibido em texto** ao lado. Sem amostras: "Aguardando amostras…" 12 muted; pausado: chip "Pausado" + botão Retomar. Animação de atualização: nenhuma (redesenha direto).
- **ProgressBar:** trilho 4 px radius 999 `bg.active`, preenchimento `accent.fill`; indeterminada = segmento de 30% deslizando em 1500 ms; linha de rótulo acima com estágio 12 e bytes 11.5 mono tabular ("12,4 / 42 MB") + cancelar ghost 28. Nunca percentual falso: se não há total, mostrar estágio + indeterminada. Memória >80% vira `warning.fg`, >95% `danger.fg` só na barra + texto; não pintar o card inteiro.
- **A11y/GPUI:** `canvas()` para sparkline (traço via `path`/quads); `aria_label` textual ("CPU média 12%, pico 45% nos últimos 60 segundos"); progresso com `role="progressbar"`, `aria-valuenow/min/max` ou `aria-valuetext` quando indeterminado; streaming de stats a cada 2 s coalescido em 1 atualização por frame.

### 4.12 Diálogos e confirmação destrutiva

- **Estrutura:** scrim `bg.scrim` (220 ms fade) + card central `bg.overlay`, borda `border.default`, radius 14, sombra 3, largura 440/520/680/840, altura máx. 78vh com corpo rolável. Header 20/16: título 16/600 + `×` 28; corpo padding 20, gap 16; footer com borda superior `border.subtle`, padding 12/16, ações à direita (Cancelar ghost à esquerda da primária). Primária à direita, última da linha; destrutiva nunca default.
- **Comportamento:** foco inicial no primeiro campo (form) ou em **Cancelar** (confirmação); focus trap; `Enter` confirma quando válido; `Esc` cancela; clique no scrim só fecha se não houver alterações e não for destrutivo; foco volta ao gatilho. Enquanto um job roda: `×` e Cancelar viram "Cancelar operação" com confirmação; corpo mostra progresso + estágio; erros preservam os campos e aparecem em banner inline no topo + erro de campo. Sem diálogo sobre diálogo (o seletor de arquivos do SO não conta).
- **Confirmação destrutiva:** título pergunta com verbo e objeto ("Remover 3 containers?"); corpo lista até 5 nomes + "+N" e afirma consequência ("Volumes nomeados não são removidos. Esta ação não pode ser desfeita."); botão = verbo + objeto + contagem ("Remover 3 containers"), `danger.fill`. Exigir digitação do nome apenas em ações de perda ampla (ex.: "Limpar todos os volumes", digitar `remover tudo`) — nunca em remoção comum. Opções destrutivas adicionais (ex.: "Remover volumes anônimos associados") são checkboxes desmarcadas.
- **Formulários:** Novo container (680, 2 colunas): Imagem (obrigatória, mono) + Nome; Portas (linha `host:container`, mono); Volumes (`origem:destino[:ro]`); Variáveis (`CHAVE=valor`); `▸ Mais opções` (comando, workdir, usuário, política de reinício, CPUs, memória). Imagem inexistente: banner inline "A imagem `nginx:1.27` não está local." com ação "Puxar imagem" (progresso inline) e o usuário confirma "Criar" depois do pull. Nova máquina (840): Nome, Distro/versão, CPUs, Memória, Disco, `☑ SSH`, `☐ Encaminhar SSH agent`, `☐ Modo isolado` (desabilita agent/montagens e explica em linha), `▸ Opções avançadas` (cloud-init, portas, montagens). Durante criação, o footer vira progresso por estágio: Imagem → Disco → Iniciando → Aguardando SSH, com Cancelar.
- **A11y/GPUI:** `role="dialog"`/`"alertdialog"` (`aria-modal`), título referenciado por `aria-labelledby`, descrição por `aria-describedby`; renderizar via `deferred()` + `anchored()` sobre a janela, capturando foco; restaurar foco ao fechar.

### 4.13 Menus, menu de contexto, dropdown e tooltip

- **Menu (dropdown/contexto):** `bg.overlay`, borda `border.default`, radius 10, sombra 2, padding 4, largura 180–320, item 30/26 com radius 6, ícone 16, rótulo 13, atalho em mono 11 `text.muted` à direita, check à esquerda quando aplicável, separador 1 px com margem 4, item destrutivo em `danger.text` com hover `danger.soft`. Itens desabilitados só com motivo disponível em tooltip/submenu.
- **Comportamento:** abre em 120 ms (fade + 2 px); navegação por setas/Home/End/typeahead; `Esc` fecha e devolve foco ao gatilho; clique fora fecha; submenu abre após 120 ms de hover ou `→`; fecha ao rolar a lista. Context menu: `Shift+F10`/tecla Menu; clique direito seleciona linha não selecionada antes de abrir; não fecha a seleção múltipla.
- **Tooltip:** `bg.overlay`, borda `border.default`, radius 6, sombra 1, texto 12/16, padding 6/8, largura máx. 280, atraso 400 ms (0 ms ao fechar), posiciona acima/abaixo/lateral com flip dentro da janela. Também dispara em foco de teclado; nunca contém conteúdo interativo; nunca é a única fonte de informação essencial; ligado a `aria_description`.
- **GPUI:** `anchored()` com `PositionMode`; estado `open` + índice ativo no entity; foco preso no menu enquanto aberto.

### 4.14 Toasts e banners

- **Toast:** canto inferior direito (16 px de margem; não cobre status bar), largura 340, `bg.overlay`, borda `border.default`, radius 10, sombra 2, padding 12; ícone 16 de status + título 13/600 + corpo 12 `text.secondary` (máx. 2 linhas) + ação ghost sm opcional + `×`. Empilha no máx. 3, gap 8; entra com slide 8 px + fade em 160 ms; auto-dismiss 4 s (info/sucesso) ou 8 s (erro), pausa no hover/foco; erros com ação podem ficar até serem resolvidos; ação real de reversão ("Iniciar" para um "Parado") só quando é de fato reversível. Copiar não gera toast.
- **Banner:** no topo do conteúdo (abaixo do header), largura total, padding 10/12, `bg.<status>.soft`, borda 1 px `<status>.fg` 35%, radius 8; ícone 16 + título 13/600 `<status>.text` + corpo 12 `text.secondary`; ações ghost/danger `sm` à direita; `×` só se dispensável. Tipos: info, warning, danger, permissão. Exemplos: daemon caiu durante a sessão ("Daemon indisponível — mostrando dados de 12:03" + Tentar novamente), KVM ausente, ports exigindo reinício, rootless sem permissão para porta <1024.
- **Regras:** não usar toast para erro de formulário, validação, confirmação de ação direta (a própria linha muda) ou cópia; toast para job em segundo plano, notificação de conclusão, falha de stream. Não empilhar mais de 3; os antigos colapsam em "Mais 2". Live region: toasts `polite`, erros persistentes visíveis na tela.
- **GPUI:** fila de toasts no `AppShell` (`VecDeque<Toast>`), timeout via `cx.spawn` com cancelamento ao dispensar; `on_hover` pausa o timer.

### 4.15 EmptyState e Skeletons

- **EmptyState:** largura máx. 420, padding vertical 48, centralizado: ilustração 40–48 (`podstack-layers.svg` mono `text.muted` ou cápsula `accent.text`), título 15/600, corpo 13 `text.secondary` (máx. 2 linhas), ações: primária + secundária (gap 8). Dica opcional de CLI em `kbd` mono 11 sobre `bg.raised` com borda `border.subtle` + botão copiar (só se houver CLI no v1). Variantes: **primeiro uso** (ilustração, 2 ações), **sem resultado** (compacto, sem ilustração, título 14 "Nenhum resultado…", ação "Limpar filtros"), **erro** (ícone danger, "Tentar novamente"), **sem permissão** (ícone escudo, explicação + "Ver como habilitar").
- **Skeleton:** apenas na primeira carga de uma tela (box + linhas com as mesmas larguras/colunas finais, sem salto de layout): 6 linhas de 36 px (barra 10 px radius 4 `bg.active` + shimmer de opacidade 1,4 s), cards de estatística 2×, key-values no inspetor. Nada de spinner de página inteira. Carga <300 ms não mostra skeleton (evita flash); >300 ms mostra. `reduced motion`: estático. `aria-busy="true"` no contêiner e os esqueletos ocultos do leitor ("Carregando containers…" em texto sr-only/live).

### 4.16 Componentes de tela: Breadcrumb, PortForwardList, FileBrowser, VMConsole, CommandPalette

- **Breadcrumb (detalhe):** `←` (botão 28, alvo 28) + "Máquinas" (link 13 muted) `/` "web-01" (13/500); `Esc` volta à lista quando não há overlay; foco vai ao título da lista. Só um nível — não criar migalhas decorativas em listas.
- **PortForwardList (aba Portas):** tabela de 3 colunas: `Host` (mono, ex. `8080`), `→`, `Máquina` (mono `80`), `Protocolo` (chip TCP/UDP), `Bind` ("localhost" ou ícone escudo warning + "LAN"), `Rótulo`, ações `Remover` (ghost icon 28, sem confirmação, aplica na hora se a máquina permitir; se exigir reinício, banner da aba informa). Linha SSH fixa com ícone cadeado e sem remover. Botão "Adicionar porta" abre linha de formulário no topo da tabela (host port 80 px, guest port 80 px, TCP/UDP select, checkbox "Expor na LAN" com aviso inline, rótulo flex, Adicionar primária sm, Cancelar ghost); erros inline (porta inválida, conflito de host port). Vazia: "Nenhuma porta encaminhada além do SSH." + Adicionar porta. A11y: tabela com cabeçalhos, campos rotulados, aviso LAN associado ao checkbox.
- **FileBrowser (aba Arquivos):** barra com breadcrumb de caminho em mono 12 (segmentos clicáveis, scroll horizontal) + filtro "Filtrar nesta pasta" (140) + botão "Enviar arquivo"; lista de linhas 32: ícone 16 (pasta/arquivo), nome flex truncado, tamanho 72 direita mono, modificado 120 muted, ações no hover (baixar, remover; remover confirma em popover inline). Estados: skeleton 6 linhas; "Pasta vazia" + Enviar arquivo; erro de permissão inline com o caminho + Tentar novamente; transferência com ProgressBar numa faixa fixa no rodapé do painel (nome + "12,4 / 42 MB" + cancelar); arrastar e soltar mostra overlay tracejado `accent.brand` "Solte para enviar para /home/dev". Download conclui com toast "Baixado para ~/Downloads" + "Mostrar na pasta". A11y: linhas como lista com nome acessível ("pasta src"), tamanho formatado localmente.
- **VMConsole (aba Terminal):** ver §4.10; barra com alvo ("SSH · dev@127.0.0.1:2222"), status "Conectado"/"Desconectado", ações `Copiar`, `Reconectar`, `Abrir em janela`. Corpo em `code.bg`; foco por clique com anel 2 px; ao desconectar: corpo esmaecido + mensagem central "Sessão encerrada." + `Reconectar` (foco inicial). Sem console serial/VNC no v1 (fase 2).
- **CommandPalette:** descrita em §2.5; visual: scrim leve, card 560 px no topo, `bg.overlay`, borda `border.default`, radius 12, sombra 3; input 44 sem borda (fundo transparente, ícone lupa), lista de resultados 36 px com ícone 16 + título + subtítulo muted + atalho mono; grupo com label 11 uppercase; item ativo `bg.selection`; rodapé 28 px com dicas (↑↓ navegar · Enter abrir · Tab grupo · Esc fechar). Vazio: "Nenhum comando ou recurso encontrado para “xyz”." Sem resultados de recursos se daemon offline (mostra só ações locais + banner "Daemon indisponível").

---

## 5. Telas-chave (wireframes e regras)

> Baixa fidelidade; larguras em colunas são indicativas. Em todas: sidebar à esquerda (224; rail 56 no compacto), status bar de 26 px no rodapé, header 56 e toolbar 44.

### 5.1 Containers (lista + inspetor)

```
┌────────────────────────────────────────────────────────────────────────────────────────┐
│ ◉ PodStack  Containers 3              [ Buscar  Ctrl+F ]  [Filtros]  [ + Novo container ]│
├────────────────────┬──────────────────────────────────────────────────┬──────────────────┤
│ Início             │ Todos 3   Em execução 2   Parados 1               │ api      ● Em…   │
│ ▸ Containers    3  │ NOME       STATUS          IMAGEM       PORTAS   │ nginx:1.27 · 15m │
│   Imagens       8  │ ● api      ● Em execução   nginx:1.27   8080     │ [Parar] [Logs] ⋯ │
│   Volumes       5  │ ● db       ● Em execução   postgres    5432     │ ──────────────── │
│   Redes         4  │ ○ worker   ○ Parado        node:22               │ Visão geral Logs │
│   Máquinas      2  │ ○ migrate  ✕ Erro (137)    alpine      3000     │ Stats Terminal…  │
│                    │                                                  │ ──────────────── │
│                    │                                                  │ IMAGEM nginx:1.27│
│                    │                                                  │ ID 3f9a2c1b  ⧉   │
│                    │                                                  │ PORTAS 8080→80   │
│                    │                                                  │ CRIADO há 15 min │
├────────────────────┴──────────────────────────────────────────────────┴──────────────────┤
│ ● Podman 5.8 · rootless   2/3 containers · 8 imagens · 2 máquinas            v0.9 · GPL  │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

- Linha selecionada (`api`) usa `bg.selection`; hover revela checkbox + ações. A coluna Status usa dot + texto; erro traz `(137)`.
- No inspetor, a aba **Logs** mostra a barra `[Seguir] [Buscar] [Wrap] [Timestamps] [⤓]` e linhas mono 12/18 com auto-scroll; a aba **Terminal** é o `exec` em `/bin/sh`; **Stats** empilha 4 StatCards com sparklines (CPU, memória, rede ↓/↑, disco R/W); **Arquivos** é o FileBrowser. Trocar de aba cancela a assinatura da aba anterior (logs/stats) e preserva a sessão de terminal até fechar o inspetor.
- Clicar em `Parar` na linha não abre diálogo; a linha vira "Parando…" e depois "Parado"; erro de ação vira banner no topo do inspetor + linha com estado real.
- No compacto (<1100), o inspetor vira drawer de 360 sobre a direita da lista (sem scrim); `Esc`/`×` fecha; clicar em outra linha troca o conteúdo.

### 5.2 Imagens

```
│ ◉ PodStack  Imagens 8        [Buscar]  [ Todas | Em uso | Sem uso ]   [ Puxar imagem ] │
├────────────────────┬──────────────────────────────────────────────┬────────────────────┤
│ sidebar            │ REPOSITÓRIO:TAG    ID       TAMANHO   USO    │ nginx:1.27         │
│                    │ nginx:1.27         9c1d…    42 MB     2      │ 2 containers usam  │
│                    │ postgres:17        a1b2…    380 MB    1      │ ID     9c1d…  ⧉    │
│                    │ alpine:3.20        b4c3…    7,8 MB    0      │ Digest sha256:…⧉   │
│                    │                                              │ Tamanho 42 MB      │
│                    │                                              │ Criada há 3 dias   │
│                    │                                              │ [Executar container]│
│                    │                                              │ [⋯]                │
```
- Sem seleção, o inspetor mostra estado vazio; "Em uso" lista os containers que usam a imagem. Remover imagem em uso bloqueia com explicação e oferece "Ver containers" (em vez de `force` silencioso). `Puxar imagem` abre diálogo de 520 px (campo `nome:tag` mono + `Puxar`) com progresso por camadas na própria linha do diálogo.
- Ação primária do inspetor: "Executar container" → abre Novo container com a imagem preenchida.

### 5.3 Volumes e Redes

```
│ Volumes 5       [Buscar]  [Todos|Em uso|Sem uso]  [ Filtros ]  [ + Criar volume ] │
│ NOME            DRIVER   TAMANHO   USO                                            │
│ pgdata          local    128 MB    1 container (db)                               │
│ app_cache       local    12 MB     0                                              │
│ backups         local    2,1 GB    0                                              │
│                                                                                   │
│ Redes 4         [Buscar]  [Todas|Em uso|Padrão]           [ + Criar rede ]        │
│ NOME            DRIVER   SUBNET             CONTAINERS                            │
│ podstack        bridge   10.88.0.0/24       3 (api, db, worker)                   │
│ host            host     —                  —                                     │
```
- Volumes: tamanho e uso à direita; "Prune" mora no `⋯` do header ("Limpar volumes sem uso…" abre prévia com lista, tamanho recuperável e confirmação; itens em uso nunca aparecem). Criar volume: diálogo 440 com Nome + Driver (select; `local` padrão).
- Redes: subnet em mono; containers truncados com contagem + tooltip dos nomes; criar rede: diálogo 520 com Nome, Driver (bridge/macvlan/ipvlan), Subnet (CIDR), Gateway; validação de CIDR e sobreposição inline. Remover rede em uso é bloqueado com "2 containers conectados" e ação "Ver containers".

### 5.4 Máquinas (lista + criação)

```
│ ◉ PodStack  Máquinas 2      [Buscar]  [ Todas | Em execução | Paradas ] [ + Nova máquina ]│
├────────────────────┬───────────────────────────────────────────────────────────────────────┤
│ sidebar            │ NOME       DISTRO            ESTADO         SSH               RECURSOS│
│                    │ ● web-01   Ubuntu 24.04      Em execução    127.0.0.1:2222    2c/4G   │
│                    │ ○ build    Fedora 42         Parada         127.0.0.1:2223    4c/8G   │
│                    │                                                                       │
│                    │  Nenhuma máquina rodando? Crie uma com QEMU/KVM e SSH em segundos.    │
└────────────────────┴───────────────────────────────────────────────────────────────────────┘
```

Diálogo **Nova máquina** (840, 2 colunas; `Enter` cria quando válido):

```
        ┌ Criar máquina ─────────────────────────────────────────────────────┐
        │ Nome [ web-02          ]    Distro [ Ubuntu 24.04              ▾ ] │
        │ CPUs [ 2 ▾ ]   Memória [ 4 GiB ]   Disco [ 40 GiB ]                │
        │ Usuário [ dev        ]      ☑ Acesso SSH                           │
        │ ☐ Encaminhar SSH agent     ☐ Modo isolado                          │
        │ ▸ Opções avançadas (cloud-init, portas, montagens)                 │
        │                                             [ Cancelar ] [ Criar ]  │
        └────────────────────────────────────────────────────────────────────┘
```

- Criação é um diálogo único com seções (Base, Recursos, Acesso, Avançado colapsado). Validação: nome RFC 1123 único, 1–256 CPUs, memória/disco ≥1 GiB. "Modo isolado" desmarca e desabilita agent/montagens e mostra explicação inline ("Sem rede externa e sem compartilhamentos; SSH continua em 127.0.0.1"). Ao criar, footer vira progresso por estágio (Imagem → Disco → Iniciando → Aguardando SSH) com Cancelar; erro mantém o formulário e mostra banner inline com a causa (KVM ausente, imagem indisponível, timeout de SSH) e ação.
- KVM ausente: banner warning persistente acima da lista ("Aceleração KVM indisponível — as VMs iniciam em modo emulado (TCG), mais lento." + "Ver diagnóstico"); não bloqueia a criação (aviso no diálogo).
- Linha da máquina: clique/Enter abre o detalhe; ações no hover: Iniciar/Parar, SSH (abre detalhe na aba Terminal), `⋯`.

### 5.5 Detalhe da Máquina (`/machines/:id`)

```
┌────────────────────────────────────────────────────────────────────────────────────────┐
│ sidebar │ ← Máquinas / web-01        ● Em execução    [Parar] [SSH] [⋮]   [⋯]          │
│         │ Ubuntu 24.04 · 2 vCPU · 4 GiB · disco 12/40 GiB · 127.0.0.1:2222             │
│         │ Visão geral   Terminal   Arquivos   Portas   Logs                            │
│         │ ┌ CPU 12% ───────┐ ┌ Memória 2,1/4 GiB ┐ ┌ Disco 12/40 GiB ┐ ┌ Rede ↓↑ ────┐ │
│         │ │   ╱╲___ sparkline│ │   ____╱╲  sparkline│ │ ████░░░░ barra  │ │ 12/3 KB/s  │ │
│         │ └────────────────┘ └────────────────────┘ └─────────────────┘ └────────────┘ │
│         │ RECURSOS                                      PORTAS ENCAMINHADAS              │
│         │ 2 vCPU · 4 GiB · 40 GiB  [Editar recursos]    2222 → 22  TCP  localhost       │
│         │ Usuário dev · criada há 2 h                   8080 → 80  TCP  ⚠ LAN  [×]     │
│         │ SSH agent: desligado  [Ativar]                 [ + Adicionar porta ]          │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

- Página cheia (substitui a lista), sidebar permanece. Header: breadcrumb, nome (22/600), badge de status, ações: primária de ciclo de vida (Parar/Iniciar; durante transição "Parando…" + spinner), **SSH** (secundária, abre aba Terminal), `⋯` (Reiniciar, Editar recursos, Portas, Excluir…).
- Cards de recurso: CPU, memória usada/total, disco usado/total, rede ↓/↑ — com valores textuais sempre visíveis (sparkline é suplementar); atualização 2 s coalescida, pausar/retomar no `⋯` dos cards. Sem amostras: "Aguardando amostras…". Erro SSH: banner inline "Sem resposta do SSH" + Tentar novamente, mantendo os últimos valores.
- Aba **Terminal**: VMConsole SSH (ver §4.16); ao abrir, pausa a coleta de stats; ao sair, retoma.
- Aba **Arquivos**: FileBrowser na máquina; aba **Portas**: PortForwardList + edição de recursos; aba **Logs**: log do console da VM (um shot + Seguir console), não confundir com logs de container.
- Ações destrutivas: "Excluir máquina…" no `⋯` → confirmação com nome, disco e consequência ("O disco e os snapshots desta máquina serão apagados"). Enquanto para/exclui, ações secundárias desabilitam com tooltip; erro de ciclo de vida aparece em banner no topo do detalhe.

### 5.6 Configurações (`/settings`)

```
│ sidebar │ Configurações                              [ Buscar configurações     ] │
│         │ ┌──────────────┬──────────────────────────────────────────────────────┐ │
│         │ │ Geral        │ Iniciar no login                                [●]  │ │
│         │ │ Aparência    │ Abrir o PodStack ao entrar no desktop                │ │
│         │ │ Engine       │ Manter na bandeja                               [●]  │ │
│         │ │ Containers   │ Fechar a janela esconde o app na bandeja             │ │
│         │ │ Máquinas     │ Tema                                   [Sistema ▾]  │ │
│         │ │ Agentes e MCP│ Seguir o tema do sistema                            │ │
│         │ │ Atalhos      │ Densidade                              [Padrão ▾]   │ │
│         │ │ Avançado     │                                                     │ │
│         │ └──────────────┴──────────────────────────────────────────────────────┘ │
```

- Nav vertical de categorias (200 px; selecionada `bg.selection`) + conteúdo máx. 760. Linha de setting: label 13/500 + descrição 12 muted à esquerda; controle à direita (alinhado à direita, largura consistente 200–280; switch para bool, select para enum, input para texto/número). Badge "Requer reinício" (`warning.soft`) ao lado do label quando aplicável; botão "Reiniciar engine" aparece na seção ou no rodapé da categoria quando há pendências. Aplicação imediata ao mudar (sem botão Salvar global); feedback discreto: check "Aplicado" 1,2 s ao lado do controle; restaurar padrão no `⋯` da linha. Busca global filtra por chave, descrição e categoria, mostrando resultados agrupados por categoria.
- Categorias v1: **Geral** (manter na bandeja, iniciar no login, tema, densidade, confirmações), **Aparência** (tema Claro/Escuro/Sistema, densidade, reduzir movimento, escala de fonte), **Engine** (socket, rootless/rootful, auto-start), **Containers** (expor portas na LAN por padrão, política de reinício padrão), **Máquinas** (porta SSH inicial, CPUs/memória/disco padrão, usuário padrão, KVM/TCG), **Agentes e MCP** (servidor, política de permissões, clientes/skill, conexões — §9.2), **Atalhos** (tabela editável, fase 2 permite alterar), **Avançado** (nível de log, reter logs, diagnóstico, resetar configurações com confirmação). Nada de settings de K8s/domínios/telemetria no v1.

### 5.7 Estado vazio (primeiro uso de Containers)

```
│ sidebar │ Containers                                                        [ + Novo ] │
│         │                                                                               │
│         │                            [ camadas 48px ]                                │
│         │                         Nenhum container ainda                            │
│         │          Crie um container a partir de uma imagem local.                    │
│         │          Se ainda não tem imagens, puxe uma primeiro.                       │
│         │                [ Novo container ]    [ Puxar imagem ]                       │
│         │                ┌ podman run -d nginx:alpine  ⧉ ┐                            │
└─────────┴───────────────────────────────────────────────────────────────────────────────┘
```
- Ilustração = `podstack-layers.svg` 48 px em `text.muted` (não colorida). Dica de CLI só aparece se o binário/CLI da v1 existir; caso contrário, omitir o bloco `podman run` e manter só as duas ações. Cada seção tem seu vazio próprio (ver §6.6): Imagens ("Puxe uma imagem para começar"), Volumes, Redes, Máquinas. "Sem resultado" não usa ilustração e tem ação de limpar.

### 5.8 Erro / daemon offline

```
│ sidebar │ ┌ ⚠ Daemon indisponível — mostrando dados de 12:03        [Tentar novamente] ┐ │
│ (rail   │ │                                                                              │ │
│  disabled│ │                         [ ícone desconexão ]                                  │ │
│  tooltip │ │                       Não foi possível falar com o daemon                    │ │
│  "Daemon │ │              /run/user/1000/podstack/control.sock não respondeu.              │ │
│  indisponível")│ │        O app continua aberto, mas não pode listar nem alterar recursos.     │ │
│         │ │         [ Tentar novamente ]   [ Reiniciar daemon ]   [ Copiar diagnóstico ]  │ │
│         │ └──────────────────────────────────────────────────────────────────────────────┘ │
```

- **Queda durante a sessão:** lista permanece com os últimos dados + banner `warning` no topo ("Daemon indisponível — mostrando dados de HH:MM" + Tentar novamente); ações de escrita desabilitadas com tooltip "Daemon indisponível"; status bar muda para dot danger + "Daemon offline".
- **Offline na abertura:** tela cheia (sem lista) com ícone, causa em texto (socket/caminho), três ações; sidebar em rail desabilitado com tooltip; atalhos de escrita não fazem nada além de mostrar o banner. "Reiniciar daemon" pede consentimento explícito e só aparece se o comando existir; "Copiar diagnóstico" copia JSON redigido (sem segredos) e confirma com check inline.
- Erro de permissão (rootless sem helper): banner `warning` com "Sem permissão para portas <1024" + "Ver como habilitar" (abre Configurações → Engine com explicação e comando copiável); nunca pedir sudo na UI.

### 5.9 Janela pequena (960×600, layout compacto)

```
┌ 960×600 ───────────────────────────────────────────────────────────────────────────────┐
│ [☰] PodStack  Containers   [Buscar  Ctrl+F]  [Filtros]  [ + Novo ]                      │
├──────┬─────────────────────────────────────────────┬───────────────────────────────────┤
│ ▸    │ NOME      STATUS        IMAGEM              │ api                 ● Em execução  │
│ ▸    │ ● api     ● Em execução nginx:1.27          │ nginx:1.27 · 15 min                │
│ ▸    │ ● db      ● Em execução postgres            │ [Parar] [Logs] [⋯]                 │
│ ▸    │ ○ worker  ○ Parado      node:22             │ Visão geral  Logs  Stats  Terminal │
│ ▸    │ ○ migrate ✕ Erro (137)  alpine              │ ───────────────────────────────── │
│      │                                             │ IMAGEM nginx:1.27                  │
│      │                                             │ ID 3f9a2c1b  ⧉                     │
├──────┴─────────────────────────────────────────────┴───────────────────────────────────┤
│ ● Podman 5.8 · rootless                                                          v0.9  │
└────────────────────────────────────────────────────────────────────────────────────────┘
```

- Abaixo de 1100 px: sidebar vira rail de 56 automaticamente (o botão `☰` a expande como drawer de 224 sobre a lista); inspector vira drawer de 360 sobre a direita (sem scrim; fecha com `Esc`/`×`; clicar em outra linha troca o recurso). Colunas secundárias somem conforme §2.2/§4.4; portas/imagem ficam no inspetor. Em 960 px o conteúdo mínimo da lista é 960 − 56 − 360 = 544 px, suficiente para Nome + Status. Nunca há scroll horizontal da página; apenas dentro de tabelas com colunas fixas, se o usuário estreitar demais.

---

## 6. Padrões de interação, microcopy e i18n de produto

### 6.1 Voz

Português (pt-BR) é a língua-fonte; `en-US` é tradução completa. Tom: **direto, técnico, calmo, sem humor forçado**. Frases em *sentence case* (nunca Caixa Alta em botões/títulos, exceto labels de seção). Verbo no infinitivo para ações ("Salvar", "Remover", "Iniciar"), `você` implícito, nunca "por favor", "Ops!", exclamação, emoji ou "Algo deu errado". Nomes próprios e termos canônicos ficam como são: `container`, `Compose`, `Docker`, `Podman`, `SSH`, `snapshot`, `pull` só em tooltip quando ajuda. Botões mantêm o mesmo verbo do início ao fim do fluxo (botão "Puxar imagem" → toast "Imagem puxada"). Sufixo de estado em gerúndio para progresso ("Parando…", "Criando disco…", "Aguardando SSH…").

### 6.2 Glossário de verbos (pt-BR / en-US)

| Conceito | pt-BR | en-US |
|---|---|---|
| pull | Puxar imagem | Pull image |
| push | Enviar para registro (fase 2) | Push to registry |
| run / start | Iniciar (container/máquina) | Start |
| graceful stop | Parar | Stop |
| kill / force stop | Forçar parada | Force stop |
| restart | Reiniciar | Restart |
| remove container/image/volume/network | Remover | Remove |
| delete machine / all data | Excluir | Delete |
| prune unused | Limpar não usados (com prévia) | Prune unused |
| exec / terminal | Terminal | Terminal |
| logs | Logs | Logs |
| inspect | Inspecionar / "Ver detalhes" | Inspect |
| port forwarding | Encaminhamento de portas / aba "Portas" | Port forwarding |
| host port → guest port | Porta no host → Porta na máquina | Host port → Machine port |
| isolated mode | Modo isolado | Isolated mode |
| SSH agent forwarding | Encaminhar SSH agent | Forward SSH agent |
| volume | Volume | Volume |
| network | Rede | Network |
| image | Imagem | Image |
| machine | Máquina | Machine |
| density | Densidade (Padrão / Compacta) | Density (Comfortable / Compact) |
| theme | Tema (Claro / Escuro / Sistema) | Theme (Light / Dark / System) |
| agent | Agente | Agent |
| MCP server | Servidor MCP | MCP server |
| skill | Skill | Skill |
| permission policy | Política de permissões | Permission policy |
| approval / allow / deny | Aprovação / Permitir / Negar | Approval / Allow / Deny |
| revoke | Revogar | Revoke |
| audit log | Auditoria | Audit log |
| pending approval | Aprovação pendente | Pending approval |

### 6.3 Rótulos de estado

| Valor cru (engine/daemon) | pt-BR | en-US | Tom |
|---|---|---|---|
| `running` | Em execução | Running | `text.primary` + dot filled ciano |
| `exited` (0) / `stopped` | Parado (container) / Parada (máquina) | Stopped | `text.secondary` + anel |
| `exited` (≠0) / `error` | Erro (código) | Error (code) | `danger.text` + ícone |
| `paused` | Pausado | Paused | warning + barras |
| `restarting` / `starting` | Reiniciando / Iniciando | Restarting / Starting | warning + arco |
| `stopping` | Parando… | Stopping… | warning + arco |
| `created` | Criado | Created | neutro |
| `provisioning` | Provisionando | Provisioning | warning + arco |
| healthy / unhealthy / starting | Saudável / Não saudável / Verificando | Healthy / Unhealthy / Checking | success / danger / muted |
| engine rootless / rootful | rootless / root (badge) | rootless / root | `text.secondary` / warning |

O valor cru do engine aparece no tooltip e na aba Inspetor. Nunca traduzir nomes de container, imagem, ID ou caminho.

### 6.4 Mensagens destrutivas e confirmação

| Ação | Título (pt-BR) | Corpo | Botão | en-US |
|---|---|---|---|---|
| Remover container | Remover container “api”? | O container será removido. A imagem e os volumes nomeados não são apagados. Esta ação não pode ser desfeita. | Remover container | Remove container “api”? / The container will be removed. The image and named volumes are kept. This can’t be undone. / Remove container |
| Remover lote | Remover 3 containers? | api, db, worker e mais 1. Volumes nomeados não são removidos. Esta ação não pode ser desfeita. | Remover 3 containers | Remove 3 containers? |
| Remover imagem em uso | Remover imagem “nginx:1.27”? | 2 containers usam esta imagem. Remover a imagem não remove os containers; eles deixarão de conseguir reiniciar. | Remover mesmo assim (só com confirmação explícita; padrão bloqueia) | Remove image “nginx:1.27”? / 2 containers use this image… |
| Remover volume | Remover volume “pgdata”? | Todos os dados deste volume serão apagados permanentemente. Esta ação não pode ser desfeita. | Remover volume | Remove volume “pgdata”? / All data in this volume will be permanently deleted. |
| Excluir máquina | Excluir máquina “web-01”? | O disco, os snapshots e os arquivos SSH da máquina serão apagados permanentemente. | Excluir máquina | Delete machine “web-01”? / Its disk, snapshots and SSH files will be permanently deleted. |
| Prune com prévia | Limpar imagens sem uso? | 4 imagens · 1,2 GB recuperáveis. Imagens usadas por containers não são removidas. | Limpar 4 imagens (1,2 GB) | Prune unused images? / 4 images · 1.2 GB reclaimable. |
| Limpar tudo (volume) | Limpar todos os volumes? | 5 volumes serão apagados permanentemente. Digite “remover tudo” para confirmar. | Limpar tudo | Prune all volumes? / Type “remove all” to confirm. |

Regras: `Cancelar` é o foco inicial e fica à esquerda; a destrutiva à direita em `danger.fill`; o texto do botão repete verbo + objeto + contagem. Tela de confirmação nunca tem checkbox marcado por padrão. Digitação de frase só para "limpar tudo"/perda ampla. Ação reversível (Parar, Reiniciar, desconectar porta, desanexar USB) **não** pede confirmação. Quando a ação vem de um **agente** (MCP/CLI), a confirmação usa o diálogo de aprovação descrito na §9.5 — com origem, cliente, sessão e prazo — e nunca é aprovada por bandeja/notificação.

### 6.5 Erros acionáveis

Anatomia: **título curto (o que aconteceu) + causa em uma frase (por quê) + ação(ões)**. Sem código cru no título; `Detalhes técnicos` expansível mostra o código `PODSTACK_*`/stderr em mono com botão Copiar. Onde: campo (validação), banner (contexto), tela cheia (daemon), toast (segundo plano). Error de campo permanece ao lado do campo e o formulário mantém os valores.

| Situação | Título | Causa + próxima ação | Ação |
|---|---|---|---|
| daemon fora | Daemon indisponível | O socket `…/control.sock` não respondeu. O app não pode listar nem alterar recursos. | Tentar novamente · Reiniciar daemon · Copiar diagnóstico |
| imagem ausente | Imagem não encontrada | `nginx:1.27` não está local. Puxe a imagem antes de criar o container. | Puxar imagem |
| nome duplicado | Nome já está em uso | Já existe um container chamado `api`. Escolha outro nome. | Focar campo Nome |
| porta ocupada | Porta 8080 já está em uso | Outro processo ou container usa 8080 em 127.0.0.1. Escolha outra porta no host. | Usar outra porta (foca Host) |
| permissão rootless | Sem permissão para a porta 80 | Portas abaixo de 1024 exigem configuração privilegiada. Veja como habilitar o helper. | Ver como habilitar · Copiar comando |
| KVM ausente | Aceleração KVM indisponível | `/dev/kvm` não está acessível. As máquinas vão iniciar em modo emulado (TCG), mais lento. | Ver diagnóstico |
| SSH da VM expirou | SSH não respondeu em 120 s | A máquina iniciou, mas o SSH não ficou pronto. Veja o log do console. | Ver logs · Tentar novamente |
| pull negado | Falha ao puxar “privada:latest” | O registro pediu autenticação (401). Faça login no registro e tente de novo. | Tentar novamente · Copiar comando |
| disco cheio | Espaço insuficiente | O disco tem 1,2 GB livres; a operação precisa de 4 GB. Libere espaço em `~/…`. | Abrir pasta · Tentar novamente |
| versão incompatível | Daemon atualizado? | O `podstackd` respondeu em uma versão mais nova que o app. Reinicie o app. | Reiniciar o app |

### 6.6 Toasts e estados vazios (exemplos)

- Toast de fundo: "Máquina “web-01” pronta" / corpo "SSH em 127.0.0.1:2222" / ações "Abrir terminal", "Copiar SSH". En-US: "Machine “web-01” is ready" / "SSH at 127.0.0.1:2222" / "Open terminal", "Copy SSH".
- Toast de falha: "Falha ao puxar imagem" / "nginx:1.27 — camada 3 de 7; conexão interrompida." / "Tentar novamente". Fica até ser dispensado ou resolvido (máx. 8 s sem ação).
- Toast de download: "Baixado para ~/Downloads" / "app.tar.zst · 42 MB" / "Mostrar na pasta".
- Vazios: Containers — título "Nenhum container ainda", corpo "Crie um container a partir de uma imagem local. Se ainda não tem imagens, puxe uma primeiro.", ações "Novo container" / "Puxar imagem". Imagens — "Nenhuma imagem local" / "Puxe uma imagem para começar, por exemplo `nginx:1.27`." / "Puxar imagem". Volumes — "Nenhum volume" / "Volumes guardam dados que sobrevivem à remoção do container." / "Criar volume". Máquinas — "Nenhuma máquina ainda" / "Crie uma VM Linux com QEMU/KVM e acesso SSH em segundos." / "Nova máquina". Redes — "Nenhuma rede personalizada" / "Redes isolam grupos de containers. A rede padrão já existe." / "Criar rede". Busca — "Nenhum resultado para “api”" / "Limpar busca". Filtro — "Nenhum container corresponde aos filtros" / "Limpar filtros".

---

## 7. Acessibilidade e internacionalização

**Contraste e cor.** Texto normal ≥4,5:1 (AAA ≥7 onde já ocorre: `text.primary` 14,7/16,6; `text.secondary` 7,2/6,7); ícones/controles/bordas de campo ≥3:1 (`border.control` 3,3/3,4; `focus.ring` 8,8/9,9); texto de status sobre `*.soft` 5,0–6,3. Nunca usar `text.muted` sobre `bg.canvas` no claro; nunca ciano/`*.fg` como texto pequeno no claro. Cor nunca é o único indicador: todo status tem forma + rótulo; links são sublinhados no hover/foco e têm papel semântico; gráficos têm valor textual.

**Foco e teclado.** Anel de foco de **2 px** `focus.ring` com **2 px** de offset em todo controle (em linhas de lista, anel interno para não ser cortado); visível apenas em foco de teclado (rastrear última modalidade de entrada), nunca removido por CSS/estilo. Ordem de Tab: sidebar → header/toolbar → lista → inspetor → status bar; `F6`/`Shift+F6` cicla painéis. Toda ação tem caminho por teclado (menu de contexto, `Shift+F10`, paleta, atalhos); menus, listas, abas, selects e diálogos implementam setas/Home/End/typeahead/Esc/Enter. Foco preso em modal e em menu aberto; ao fechar, volta ao gatilho. Nenhum atalho global rouba teclas com campo de texto ou terminal focado.

**Leitor de tela (AccessKit no GPUI).** Papéis e estados explícitos: `nav`, `main`, `complementary` (inspetor), `listbox`/`option` com `aria-multiselectable` e `aria-activedescendant`, `dialog`/`alertdialog`, `tablist`/`tab`/`tabpanel`, `combobox` com `aria-expanded`, `switch` com `checked`, `progressbar` com `valuenow`/`valuetext`, `aria-busy`, `aria-invalid`, `aria-current="page"`. Nome acessível da linha concatena os dados visíveis (nome, estado, imagem, portas, idade) e o estado de seleção; botões de ícone usam a ação como nome; ícones decorativos são ocultos. Toasts e contagem de seleção anunciam em live region `polite` (via entidade `Announcer` 1×1 invisível); `alertdialog` de erro usa anúncio assertivo. Anúncios: "3 containers selecionados", "Container api parado", "Logs conectados". Terminal é limitação conhecida de leitor de tela — documentar e oferecer logs/arquivo como alternativa. **Aprovações de agente** usam `alertdialog` com nome acessível "Permissão de agente: Claude Code quer remover o container api", foco inicial em **Negar** e descrição que inclui a expiração ("expira em 1 minuto e 48 segundos"); a contagem regressiva não é anunciada a cada segundo (só em 20 s e no tempo esgotado). Cartões de aprovação são `alert`/live `assertive` uma única vez e nunca roubam o foco de terminal/campo.

**Alvos e movimento.** Alvo mínimo 28×28 px (linha inteira de 30 px conta), recomendado 32×32 em toolbars; espaçamento ≥4 px entre ícones adjacentes; checkbox com rótulo clicável. `reduced motion` (sistema ou Configurações → Aparência) zera animações e shimmer; nada pisca mais de 3×/s; cursor do terminal não pisca por padrão.

**Escala e layout.** Escala de fonte da UI de 100% a 200% (Configurações → Aparência) sem cortar texto: listas crescem em altura (36 → 44/52 px), colunas fixas viram flex, diálogos ganham scroll interno, nunca elipse em informação essencial. Janela mínima 960×600; em zoom 200% a sidebar colapsa e o inspetor vira drawer. Conteúdo em 100/125/150/175/200% testado em ambos os temas.

**i18n.** pt-BR fonte, `en-US` catálogo completo; formatação via ICU (plural/seleção, números, datas relativas: "há 3 min"/"3 min ago", tamanhos "42 MB"/"42 MB", listas). Chaves de mensagem completas com variáveis (sem concatenação de fragmentos), plural via regra do catálogo, nunca montar frase com `format!` de pedaços traduzíveis. Não aplicar `to_uppercase` em texto traduzido (usar token `label` só onde o layout exige); permitir +35% de largura na tradução (botões e células truncam com tooltip, nunca quebram a linha). Datas: relativa na lista/tooltip com data absoluta local; timestamps de log no fuso local com opção de ISO. Nomes de recursos, caminhos, IDs e valores do engine não são traduzidos. Atalhos exibem `Ctrl` no Linux; nomes de teclas via mapa de plataforma. Direção LTR no v1; usar helpers lógicos (`start/end`) para permitir RTL futuro sem reescrever telas.

---

## 8. Design tokens em Rust e módulos GPUI

### 8.1 Estrutura sugerida

```
crates/podstack-gui/src/
├── theme/
│   ├── mod.rs        # Theme (Global), ThemeMode, Density, resolução sistema→tema
│   ├── tokens.rs     # paletas, spacing, radius, tipografia, motion, sombras
│   └── code.rs       # paleta ANSI do terminal + code.bg/code.text
├── components/       # primitivas sem domínio (contrato: só Theme + props)
│   ├── button.rs icon_button.rs input.rs search_field.rs select.rs
│   ├── checkbox.rs switch.rs tabs.rs segmented.rs badge.rs status.rs
│   ├── tooltip.rs menu.rs dialog.rs toast.rs banner.rs skeleton.rs
│   ├── empty_state.rs progress.rs key_value.rs breadcrumb.rs
├── patterns/         # composições reutilizáveis
│   ├── app_shell.rs sidebar.rs page_header.rs toolbar.rs resource_list.rs
│   ├── resource_row.rs inspector.rs stat_card.rs sparkline.rs
│   ├── log_view.rs terminal.rs file_browser.rs port_forward_list.rs
│   ├── command_palette.rs confirm_dialog.rs announcer.rs
│   ├── agents_overview.rs connections_table.rs audit_log.rs
│   └── approval_dialog.rs approval_center.rs
└── views/            # telas de domínio
    ├── home.rs containers.rs images.rs volumes.rs networks.rs
    ├── machines.rs machine_detail.rs settings.rs first_run.rs
    ├── agents.rs settings_agents.rs
```

### 8.2 Tokens (copiar para `theme/tokens.rs`)

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
use std::time::Duration;
use gpui::{px, FontWeight, Pixels, Rgba};

pub const fn rgba(v: u32, a: f32) -> Rgba {
    Rgba {
        r: ((v >> 16) & 0xFF) as f32 / 255.0,
        g: ((v >> 8) & 0xFF) as f32 / 255.0,
        b: (v & 0xFF) as f32 / 255.0,
        a,
    }
}
pub const fn hex(v: u32) -> Rgba { rgba(v, 1.0) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode { Light, Dark, System }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density { Comfortable, Compact }

/// Uma linha por token: `campo: dark_hex => light_hex`.
macro_rules! palette {
    ($($name:ident: $dark:literal => $light:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        pub struct Palette { $(pub $name: Rgba,)* }
        pub const DARK: Palette = Palette { $($name: hex($dark),)* };
        pub const LIGHT: Palette = Palette { $($name: hex($light),)* };
    };
}
palette!(Palette,
    bg_canvas: 0x0E1116 => 0xF2F4F8,  bg_surface: 0x151920 => 0xFFFFFF,
    bg_raised: 0x1B2029 => 0xF8FAFC,  bg_overlay: 0x222833 => 0xFFFFFF,
    bg_hover: 0x1F2530 => 0xF1F3F7,   bg_active: 0x28303D => 0xE8ECF2,
    bg_selection: 0x262B58 => 0xE7E9FB,
    border_subtle: 0x252C37 => 0xE4E8EF, border_default: 0x303845 => 0xD3DAE4,
    border_control: 0x606C80 => 0x7F8C9E, border_strong: 0x8A96A8 => 0x5E6B7D,
    text_primary: 0xE7EBF2 => 0x1A1F27, text_secondary: 0x9CA6B5 => 0x525D6D,
    text_muted: 0x7D8899 => 0x6B7688, text_disabled: 0x4B5565 => 0xA4AEBC,
    text_on_accent: 0xFFFFFF => 0xFFFFFF,
    accent_text: 0xA5B4FC => 0x3730A3, accent_fill: 0x4F46E5 => 0x3730A3,
    accent_fill_hover: 0x5B5FEF => 0x4341C0, accent_fill_pressed: 0x4338CA => 0x2E2890,
    accent_brand: 0x6366F1 => 0x6366F1, accent_strong: 0x3730A3 => 0x3730A3,
    accent_soft: 0x23264A => 0xE7E9FB, focus_ring: 0xA5B4FC => 0x3730A3,
    running: 0x22D3EE => 0x0891B2,
    success_fg: 0x3FB950 => 0x1A7F37, success_text: 0x3FB950 => 0x146C2E, success_soft: 0x12261A => 0xE6F4EA,
    warning_fg: 0xD29922 => 0x9A6700, warning_text: 0xD29922 => 0x7A5200, warning_soft: 0x2A2110 => 0xFFF4D6,
    danger_fg: 0xF85149 => 0xCF222E, danger_text: 0xF85149 => 0xB42318, danger_soft: 0x2E1717 => 0xFCE8E8,
    danger_fill: 0xC93C37 => 0xCF222E,
    info_fg: 0x58A6FF => 0x0969DA, info_text: 0x58A6FF => 0x0A5BBD, info_soft: 0x12233A => 0xE5F0FB,
);
pub const SCRIM_DARK: Rgba = rgba(0x05070A, 0.60);
pub const SCRIM_LIGHT: Rgba = rgba(0x1A1F27, 0.40);
pub const CODE_BG_DARK: Rgba = hex(0x0B0D11);
pub const CODE_BG_LIGHT: Rgba = hex(0xF6F8FA);

pub mod space { pub const XS: f32 = 4.0; pub const SM: f32 = 6.0; pub const MD: f32 = 8.0;
    pub const LG: f32 = 12.0; pub const XL: f32 = 16.0; pub const XXL: f32 = 20.0;
    pub const XXXL: f32 = 24.0; pub const GAP: f32 = 32.0; pub const XGAP: f32 = 40.0; }
pub mod radius { pub const XS: f32 = 4.0; pub const SM: f32 = 6.0; pub const MD: f32 = 10.0;
    pub const LG: f32 = 14.0; pub const PILL: f32 = 999.0; }
pub mod size { pub const SIDEBAR: f32 = 224.0; pub const RAIL: f32 = 56.0; pub const INSPECTOR: f32 = 360.0;
    pub const INSPECTOR_MIN: f32 = 320.0; pub const INSPECTOR_MAX: f32 = 480.0; pub const HEADER: f32 = 56.0;
    pub const TOOLBAR: f32 = 44.0; pub const STATUSBAR: f32 = 26.0; pub const ROW: f32 = 36.0;
    pub const ROW_COMPACT: f32 = 30.0; pub const CONTROL: f32 = 32.0; pub const CONTROL_SM: f32 = 28.0;
    pub const TARGET_MIN: f32 = 28.0; pub const DIALOG_SM: f32 = 440.0; pub const DIALOG_MD: f32 = 520.0;
    pub const DIALOG_LG: f32 = 680.0; pub const DIALOG_XL: f32 = 840.0; }

pub const UI_FONT: &str = "Inter";
pub const MONO_FONT: &str = "JetBrains Mono";

#[derive(Clone, Copy, Debug)]
pub struct TypeStyle { pub size: f32, pub line: f32, pub weight: FontWeight, pub tracking: f32 }
pub const TITLE_PAGE: TypeStyle = TypeStyle { size: 22.0, line: 28.0, weight: FontWeight::SEMIBOLD, tracking: -0.02 };
pub const TITLE_CARD: TypeStyle = TypeStyle { size: 15.0, line: 20.0, weight: FontWeight::SEMIBOLD, tracking: 0.0 };
pub const BODY: TypeStyle = TypeStyle { size: 13.0, line: 19.0, weight: FontWeight::NORMAL, tracking: 0.0 };
pub const BODY_MEDIUM: TypeStyle = TypeStyle { size: 13.0, line: 19.0, weight: FontWeight::MEDIUM, tracking: 0.0 };
pub const SMALL: TypeStyle = TypeStyle { size: 12.0, line: 17.0, weight: FontWeight::NORMAL, tracking: 0.0 };
pub const LABEL: TypeStyle = TypeStyle { size: 11.0, line: 15.0, weight: FontWeight::SEMIBOLD, tracking: 0.06 };
pub const MONO: TypeStyle = TypeStyle { size: 12.0, line: 18.0, weight: FontWeight::NORMAL, tracking: 0.0 };
pub const STAT: TypeStyle = TypeStyle { size: 20.0, line: 24.0, weight: FontWeight::SEMIBOLD, tracking: -0.01 };

#[derive(Clone, Copy, Debug)]
pub struct Motion { pub fast: Duration, pub base: Duration, pub slow: Duration,
    pub overlay: Duration, pub spinner: Duration, pub shimmer: Duration, pub indeterminate: Duration }
pub const MOTION_FULL: Motion = Motion { fast: Duration::from_millis(90), base: Duration::from_millis(140),
    slow: Duration::from_millis(180), overlay: Duration::from_millis(220), spinner: Duration::from_millis(700),
    shimmer: Duration::from_millis(1400), indeterminate: Duration::from_millis(1500) };
/// `reduced motion`: tudo vira 1 ms; loops deixam de rodar (ver `Motion::is_reduced`).
pub const MOTION_REDUCED: Motion = Motion { fast: Duration::from_millis(1), base: Duration::from_millis(1),
    slow: Duration::from_millis(1), overlay: Duration::from_millis(1), spinner: Duration::from_millis(1),
    shimmer: Duration::from_millis(1), indeterminate: Duration::from_millis(1) };

#[derive(Clone, Copy)]
pub struct Theme { pub mode: ThemeMode, pub palette: Palette, pub density: Density, pub motion: Motion }
impl gpui::Global for Theme {}
impl Theme {
    pub fn dark() -> Self { Self { mode: ThemeMode::Dark, palette: DARK, density: Density::Comfortable, motion: MOTION_FULL } }
    pub fn light() -> Self { Self { mode: ThemeMode::Light, palette: LIGHT, density: Density::Comfortable, motion: MOTION_FULL } }
    pub fn row_h(&self) -> Pixels { px(match self.density { Density::Comfortable => size::ROW, Density::Compact => size::ROW_COMPACT }) }
    pub fn scrim(&self) -> Rgba { if self.mode == ThemeMode::Dark { SCRIM_DARK } else { SCRIM_LIGHT } }
}
```

- `System`: resolver com `window.appearance()` do GPUI e observar mudança de aparência; trocar `Theme` no `Global` e notificar as views (sem recriar a janela).
- Regra de CI: nenhum hex literal fora de `theme/` (checagem por grep/ripgrep no pipeline); `space/radius/size` só via tokens; nenhum `Duration::from_millis` fora de `theme/tokens.rs`.
- Easing: implementar `cubic-bezier(0.2, 0.0, 0.0, 1.0)` como helper (`theme::ease_standard(t: f32) -> f32`) para `with_animation`; loops com `Animation::repeat`.

### 8.3 Componentes → módulos e primitivas GPUI

| Módulo | Componentes | Base GPUI |
|---|---|---|
| `components/button.rs` | Button (6 variantes × 3 tamanhos), IconButton | `RenderOnce`, `InteractiveElement`, `on_hover`, `on_mouse_down`, `track_focus` |
| `components/input.rs` · `search_field.rs` · `select.rs` | Input, SearchField, Select | `StatefulInteractiveElement`, `EntityInputHandler`/`TextInput` (IME), `anchored()` para o menu |
| `components/checkbox.rs` · `switch.rs` | Checkbox, Switch, Radio | `RenderOnce` + `FocusHandle`; estado no pai |
| `components/tabs.rs` · `segmented.rs` | Tabs, Segmented | `role`/`aria_*`, `border_b_2`, roving focus |
| `components/badge.rs` · `status.rs` | StatusDot, StatusBadge, Chip, Kbd | `h_flex`, SVG 12/16 |
| `components/tooltip.rs` · `menu.rs` | Tooltip, Menu, context menu, dropdown | `anchored()`, `deferred()`, `on_hover` com timer |
| `components/dialog.rs` · `toast.rs` · `banner.rs` | Dialog, ConfirmDialog, Toast, Banner | `deferred()` + scrim, foco preso, `cx.spawn` para timeout |
| `components/skeleton.rs` · `empty_state.rs` · `progress.rs` | Skeleton, EmptyState, ProgressBar | `with_animation`, `canvas()` para indeterminada |
| `components/key_value.rs` · `breadcrumb.rs` | KeyValue, Breadcrumb | `h_flex`, botões copiar com check temporário |
| `patterns/resource_list.rs` · `resource_row.rs` | Lista virtualizada + linha + header | `uniform_list`, `aria_activedescendant`, seleção/roving focus no entity `ListState` |
| `patterns/sidebar.rs` · `app_shell.rs` · `page_header.rs` · `toolbar.rs` | Shell, rail/expand, header, toolbar, barra de lote, status bar | `h_flex`/`v_flex`, `with_animation` para largura, `Global` Theme |
| `patterns/inspector.rs` | Inspector + seções colapsáveis + abas | `overflow_y_scroll`, splitter 4 px, estado por seção persistido |
| `patterns/stat_card.rs` · `sparkline.rs` | StatCard, Sparkline | `canvas()` (spoiler: `paint_path`/quads), tooltip por hover |
| `patterns/log_view.rs` · `terminal.rs` | LogViewer, Terminal ANSI | `uniform_list` para logs; `alacritty_terminal` + `canvas()` para terminal |
| `patterns/file_browser.rs` · `port_forward_list.rs` | FileBrowser, PortForwardList | `uniform_list`, breadcrumb de caminho, drop target (`on_drop`) |
| `patterns/command_palette.rs` | Paleta de comandos | overlay `deferred()`, `uniform_list`, fuzzy match em worker se >5k itens |
| `patterns/announcer.rs` | Live regions, anúncios de seleção/toast | entidade global com `aria`/AccessKit |
| `patterns/agents_overview.rs` · `connections_table.rs` | Status do MCP, política vigente, aprovações pendentes, conexões com revogação | `Ribbon`/banner + `uniform_list`; estado vem de `Connections`/`ApprovalQueue` globais |
| `patterns/audit_log.rs` | Tabela de auditoria + inspetor de evento + filtros/export | `uniform_list`, `inspector`, badges de resultado; eventos via stream do daemon |
| `patterns/approval_dialog.rs` · `approval_center.rs` | Diálogo modal de aprovação destrutiva; cartão persistente de aprovação; sincronização com bandeja/janela | `deferred()` + foco inicial em Negar, timer com `cx.spawn`, `anchor` para cards, `alertdialog`/AccessKit |
| `views/agents.rs` · `settings_agents.rs` | `/agents` (Conexões/Auditoria) e Configurações → Agentes e MCP | consome `patterns/*`, `ConnectionsController`, `ApprovalQueue`, `AuditController` |
| `views/*.rs` | Home, Containers, Imagens, Volumes, Redes, Máquinas, Detalhe, Configurações, Primeiro uso | consome `patterns/*` + `backend`/RPC; nenhum hex/px mágico |

Convenções GPUI: componentes são `Entity` quando guardam foco/estado (Input, Lista, Terminal, Palette) e `RenderOnce` quando são função de props (Button, Badge, Row); nunca herdar de widget; toda cor/tamanho vem de `cx.global::<Theme>()`; animações sempre em `with_animation` com id estável (não recriar id a cada frame); listas usam `uniform_list` (altura fixa por modo de densidade); overlays sempre `deferred()`. Licenças: Lucide ISC, Inter/JetBrains Mono OFL-1.1, `alacritty_terminal` Apache-2.0 — compatíveis com GPL-3.0-or-later; registrar em `docs/engineering/packaging.md` (ou equivalente do port).

---

## 9. Superfície de Agentes, CLI e MCP

O port é agêntico por desenho: a **CLI completa** é a fonte de verdade das operações; o **servidor MCP local** expõe comandos da CLI como ferramentas; a **skill** instalável ensina o cliente do usuário a usar o MCP (e a CLI como fallback). O agente pode receber acesso total, mas o padrão é seguro: servidor **desligado**, política **Confirmar mutações**, consentimento visível e auditoria append-only. A UI não esconde o agente: ela mostra quem pediu, o que será feito, o que foi feito e como revogar. Servidor, CLI e skill não são telas; toda a governança deles vive em **Configurações → Agentes e MCP** e no painel **Agentes** (`/agents`).

### 9.1 Navegação e modelo mental

- Sidebar: grupo `AGENTES` → **Agentes** (`/agents`, `Alt+7`) com badge de aprovações pendentes; a badge também surge na bandeja e na barra de status.
- Configurações ganha a categoria **Agentes e MCP** (entre "Máquinas" e "Atalhos"): servidor, política, clientes/skill, conexões.
- `/agents` é o painel operacional: aprovações pendentes, abas **Conexões** e **Auditoria**. Configuração fica em Configurações; o painel tem atalho "Configurar" → categoria.
- Identidade do agente sempre no formato **Cliente · sessão curta** (ex.: `Claude Code · 7f3a`), com ícone `bot` em `accent.soft`. Nunca só "agente" genérico.
- **MCP local, sem TCP:** socket Unix/stdio, token por sessão, revogável; a UI nunca pede senha/sudo para ativar. A skill é um arquivo escrito no diretório do cliente após o usuário mandar; caminho e conteúdo aparecem em prévia antes de escrever.
- **Limite de poder:** o agente **nunca** recebe ferramentas para mudar a política, desligar o servidor, revogar conexões, instalar/remover a skill, limpar auditoria ou alterar Configurações. Isso é só UI/CLI humana — mesmo em "Liberar tudo".

### 9.2 Configurações → Agentes e MCP

- **Servidor MCP local:** switch (padrão desligado) + pill de status ("Desligado" / "Ativo · 2 conexões") + comando de referência copiável (`podstack mcp serve`, mono 12). Ativar abre um diálogo de consentimento de 440 px ("Ativar servidor MCP?" — explica que agentes autorizados poderão ler/alterar conforme a política, que tudo é auditado e que dá para revogar; [Cancelar] [Ativar servidor]). Desligar com conexões ativas pede confirmação e derruba sessões e aprovações pendentes (negadas).
- **Política de permissões:** três cartões de rádio em coluna (não um select — a diferença precisa ser lida): **Somente leitura** (badge `info`), **Confirmar mutações** (padrão, badge `accent`: recomendado), **Liberar tudo** (badge `warning`). Cada um: título 13/600, descrição 12 muted em 2 linhas e consequência explícita. Escolher **Liberar tudo** abre confirmação com digitação de `LIBERAR TUDO` (só aqui, não em ações comuns) e liga aviso persistente: banner em `/agents`, chip warning "Agentes: acesso total" na barra de status e linha de aviso na categoria. Trocar para **Somente leitura** nega automaticamente todas as aprovações pendentes (auditoria: "negada — política alterada").
- **Clientes e skill:** lista de clientes detectados (ex.: Claude Code, Codex CLI, Zed; monograma + nome; caminho detectado em mono 11 muted) e "Outro cliente". Por linha: status ("Não instalado" / "Instalado v0.9" / "Atualização disponível") e ação `Instalar skill` / `Atualizar` / `Remover`; ações secundárias: **Configurar MCP no cliente** (abre prévia de 520 px com caminho + conteúdo/diff e botão "Instalar"; nunca escreve sem esse passo) e **Copiar configuração** (snippet para clientes não detectados). Instalar conclui com toast "Skill instalada em `~/.claude/skills/podstack`" + "Copiar caminho". Remover skill pede confirmação e **não** revoga conexões (para cortar acesso, desligar o servidor ou revogar a conexão).
- **Conexões ativas:** tabela compacta (Cliente, Sessão, Desde, Última atividade, Escopo, [Revogar]); `Revogar` age na hora (sem confirmação; toast "Conexão revogada" + auditoria); "Revogar todas" confirma. Revogar invalida a sessão imediatamente, nega pendências daquela sessão e faz a próxima chamada do cliente falhar com "conexão revogada". Rodapé: "O histórico de auditoria é mantido por 30 dias." + link "Ver auditoria" → `/agents` aba Auditoria.
- **Estados:** com servidor desligado, política e clientes continuam visíveis/editáveis, conexões mostram "Servidor desligado"; erro de escrita no cliente (permissão) aparece inline na linha com o caminho e "Copiar erro"; daemon offline desabilita switches com tooltip.

```
│ sidebar │ Configurações                            [ Buscar configurações ] │
│         │ ┌──────────────┬────────────────────────────────────────────────┐ │
│         │ │ Geral        │ AGENTES E MCP                                  │ │
│         │ │ Aparência    │ Servidor MCP local                        [○]  │ │
│         │ │ Engine       │ Agentes autorizados usam o PodStack via MCP.   │ │
│         │ │ Containers   │ Tudo é auditado e pode ser revogado.           │ │
│         │ │ Máquinas     │ Comando  podstack mcp serve              [⧉]   │ │
│         │ │ Agentes e MCP│                                                │ │
│         │ │ Atalhos      │ Política de permissões                         │ │
│         │ │ Avançado     │ ○ Somente leitura    listar, inspecionar, logs │ │
│         │ │              │ ◉ Confirmar mutações (padrão) leitura livre;   │ │
│         │ │              │   toda mutação pede aprovação (120 s)          │ │
│         │ │              │ ○ Liberar tudo       sem perguntar, inclusive  │ │
│         │ │              │   remoções  ⚠                                  │ │
│         │ │              │                                                │ │
│         │ │              │ CLIENTES E SKILL                               │ │
│         │ │              │ [C] Claude Code  instalado v0.9  [Atualizar]   │ │
│         │ │              │ [X] Codex CLI    não instalado   [Instalar]    │ │
│         │ │              │ [Z] Zed          instalado v0.8  [Atualizar]   │ │
│         │ │              │ [ ] Outro cliente…        [Copiar configuração]│ │
│         │ │              │                                                │ │
│         │ │              │ CONEXÕES ATIVAS (2)              [Revogar todas]│ │
│         │ │              │ Claude Code · 7f3a · desde 14:01 · Confirmar   │ │
│         │ │              │ Zed · 21bd · desde 13:40 · Leitura    [Revogar]│ │
│         │ │              └────────────────────────────────────────────────┘ │
```

### 9.3 Painel `/agents`

- **Header:** título "Agentes" + pill de status do servidor ("MCP ativo · 2 conexões" ∈ success/info; "MCP desligado" muted) + chip de política (clicável → Configurações) + ações: ghost "Configurar" (gear) e `⋯` ("Revogar todas as conexões", "Limpar histórico…"); em acesso total, banner warning persistente no topo do conteúdo: "Acesso total ativo — agentes podem remover recursos sem perguntar." + "Mudar política".
- **Aprovações pendentes:** faixa fixa acima das abas quando `pending > 0` — cartão `warning.soft` com dot warning, "1 aprovação pendente", resumo da primeira ("Claude Code quer remover o container “api”"), countdown mono ("1:48") e ações [Revisar] (abre o diálogo) e [Negar]. Com várias: "3 aprovações pendentes" + "Revisar a próxima" + "Negar todas" (ghost). A mesma fila alimenta os cartões e a bandeja.
- **Aba Conexões (N):** tabela com Cliente (ícone + nome), Sessão (mono 4 chars + ⧉), Desde (relativo + absoluto no tooltip), Última atividade (ação curta + hora), Escopo ("Leitura" info / "Confirmar" accent / "Total" warning), ação `Revogar` por linha. Vazio: "Nenhum agente conectado" + "Instale a skill em um cliente para começar" → Configurações → Agentes e MCP. Selecionar uma conexão mostra no inspetor (360) o cliente, comando de conexão, escopo, contadores (chamadas permitidas/negadas) e botão Revogar.
- **Aba Auditoria (N):** toolbar com busca ("Buscar ações, recursos, agentes…"), segmented de resultado `Todas | Permitidas | Negadas | Erros`, filtro de agente (menu), período ("Hoje | 7 dias | 30 dias" em menu), toggle **Seguir** e ação **Exportar** (JSONL/CSV; exporta o filtro atual; confirma com toast "Auditoria exportada" + "Abrir pasta"). Tabela virtualizada (altura 36/30, cabeçalho sticky): Hora (mono 12, `HH:MM:SS`; data só quando não é hoje), Agente ("Claude Code · 7f3a"), Ação (rótulo humano "Remover container"), Recurso (nome mono, `—` quando não se aplica), Resultado (badge: "Permitida · automática" sucesso, "Permitida por você" accent, "Negada · você" danger, "Negada · tempo esgotado" danger, "Negada · política" danger, "Erro" danger). Linhas selecionáveis (uma só; sem multi-seleção) abrem o **inspetor do evento** (360) com: ID do evento (mono, ⧉), hora absoluta + relativa, origem (MCP/CLI), cliente + sessão, ação + comando CLI resultante (mono, ⧉), política vigente, decisão (quem, quando, expiração) ou regra automática, argumentos JSON **redigidos** (segredos como `••••`; sem "Mostrar valores"), resultado (status, duração, código de saída), botão "Abrir recurso" quando o recurso ainda existe e "Copiar evento" (JSON redigido).
- **Estados:** skeleton de 6 linhas na primeira carga; "Nenhuma ação de agente registrada" (auditoria) / "Nenhum agente conectado" (conexões); erro de stream = banner inline + Tentar novamente (mantém linhas já carregadas); novos eventos chegam com pill "3 novos eventos ↑" quando o usuário rolou para baixo; filtro sem resultado = "Nenhuma ação corresponde aos filtros" + Limpar filtros.

```
│ sidebar │ Agentes          ● MCP ativo · 2 conexões        [Configurar] [⋯] │
│ Início  │ Política: Confirmar mutações                                    │
│ ...     │ ┌ ⚠ 1 aprovação pendente — Claude Code quer remover "api"        ┐ │
│ AGENTES │ │   Expira em 1:48                    [ Revisar ]  [ Negar ]    │ │
│ Agentes1│ └────────────────────────────────────────────────────────────────┘ │
│         │ Conexões (2)       Auditoria (128)                               │
│         │ CLIENTE      SESSÃO  DESDE  ÚLTIMA AÇÃO     ESCOPO     AÇÃO       │
│         │ Claude Code  7f3a⧉  14:01  list containers  Confirmar [Revogar] │
│         │ Zed          21bd⧉  13:40  get machine      Leitura   [Revogar] │
└─────────┴────────────────────────────────────────────────────────────────────┘
```

```
│ sidebar │ Agentes          ● MCP ativo · 2 conexões                        │
│         │ Conexões (2)       Auditoria (128)                               │
│         │ [ Buscar ações, recursos… ] [Todas|Permitidas|Negadas|Erros] [⇅] │
│         │ HORA     AGENTE          AÇÃO              RECURSO  RESULTADO     │
│         │ 14:02:11 Claude · 7f3a   Remover container api      ● Permitida  │
│         │ 14:01:58 Claude · 7f3a   Iniciar container worker   ● Negada     │
│         │ 14:01:30 Claude · 7f3a   Listar containers —       ◌ Auto       │
│         │ ─────────────────────────────────────────────────────────────────│
│         │ DETALHES DO EVENTO                        [ Copiar evento ]      │
│         │ ID        ev_01JA9… ⧉      Hora   14:02:11 (há 2 min)            │
│         │ Origem    Claude Code · 7f3a · MCP                               │
│         │ Ação      Remover container → podstack rm api         [⧉]       │
│         │ Política  Confirmar mutações                                     │
│         │ Decisão   Permitida por você · 14:02:11 · expira 14:04          │
│         │ Args      { "id": "api", "volumes": false }                     │
│         │ Resultado Removido · 412 ms                    [ Abrir recurso ] │
└─────────┴────────────────────────────────────────────────────────────────────┘
```

### 9.4 Política de permissões (matriz de decisão)

| Classe da ação | Exemplos | Somente leitura | Confirmar mutações (padrão) | Liberar tudo |
|---|---|---|---|---|
| **Leitura** | listar, inspecionar, logs, stats, portas | Permitida, silenciosa, auditada | Permitida, silenciosa, auditada | Permitida, silenciosa, auditada |
| **Mutação reversível** | iniciar/parar, criar container, puxar imagem, criar volume/rede, editar portas | **Negada** (`permission_denied`) + aviso discreto | **Cartão de aprovação**, 120 s; "Permitir" | Executa; toast de transparência + auditoria |
| **Destrutiva** | remover container/imagem/volume/rede, prune, excluir máquina, forçar parada | **Negada** + aviso | **Diálogo modal** (ou cartão se o usuário estiver digitando), 120 s | Executa; toast + notificação se a janela estiver oculta; auditoria |
| **Administração** | política, servidor, conexões, skill, auditoria, Configurações | **Bloqueada** (não é ferramenta) | **Bloqueada** | **Bloqueada** |

- A política é aplicada **no servidor/daemon** antes de chamar a CLI; a UI só reflete o estado. Fechar a janela, matar o app ou ficar offline **não aprova nada**. Tempo esgotado = negação registrada na auditoria e erro estruturado para o agente.
- Consentimento é **por pedido** ("Permitir uma vez"). Não há "não perguntar novamente" para destrutivas; para mudar o comportamento, o usuário muda a política em Configurações, com confirmação.
- Em **acesso total**, toda mutação de agente é auditada e gera toast ("Agente “Claude Code” removeu o container “api”" + "Ver auditoria"); se a janela estiver oculta, gera notificação. "Liberar tudo" nunca é silencioso.
- Em **somente leitura**, a tentativa bloqueada gera um aviso discreto (toast único, agrupado por agente em janela de 30 s para não virar spam): "Ação bloqueada: agentes estão em somente leitura" + "Ver auditoria".

### 9.5 Como as aprovações de agentes aparecem

| Situação | Apresentação | Foco/teclado | Expiração |
|---|---|---|---|
| **Destrutiva**, janela visível e sem campo/terminal em edição | **Diálogo modal** `alertdialog` (440–520 px) sobre a janela, scrim, sombra 3, borda `border.default`, radius 14 | foco inicial em **Negar**; `Tab` → Permitir; `Esc` = Negar | 120 s; barra de tempo 2 px (warning → danger nos últimos 20 s); ao expirar, nega e fecha |
| **Destrutiva**, usuário digitando em terminal/campo | **Cartão de aprovação persistente** no canto inferior direito + badge na sidebar/bandeja; **não rouba foco**; botão "Revisar" abre o diálogo | foco permanece no terminal/campo; `alert` anuncia uma vez | 120 s; sem revisão → nega |
| **Mutação reversível** | **Cartão de aprovação persistente** (não modal) com [Negar] [Permitir]; no máx. 2 visíveis + "Mais N em Agentes" | não rouba foco; `alert` anuncia uma vez | 120 s → nega |
| **Janela oculta / minimizada / bandeja** | Badge numérico warning na bandeja + notificação do sistema ("Claude Code quer remover o container “api” — clique para revisar"); menu da bandeja em **Aprovações pendentes (N)**; clique abre a janela já na decisão. **Nunca há Permitir/Negar na notificação ou no menu da bandeja** | ao abrir, foco em **Negar** | 120 s continua correndo com o app na bandeja |
| **Várias pendências** | Fila: um diálogo por vez ("1 de 3"), no máximo 2 cartões, o resto em "Mais N em Agentes"; banner de `/agents` oferece [Revisar] e [Negar todas] | Negar | cada uma com seu prazo |
| **Decisão** | Permitir → ação executa e o resultado aparece no lugar normal (linha, lista, toast de job); Negar → nada muda na lista. Diálogo/cartão somem; sem toast extra de decisão | foco volta ao elemento anterior (ou permanece no terminal, se era cartão) | — |

```
┌ Permissão de agente ────────────────────────────────────────────────────────┐
│ [bot]  O agente “Claude Code” quer remover um container            ⏱ 1:48 │
│                                                                             │
│  Ação      Remover container                                                │
│  Recurso   api · nginx:1.27                                                 │
│  Origem    Claude Code · sessão 7f3a · MCP                                  │
│  ⚠ O container “api” será removido permanentemente. A imagem e os volumes  │
│    nomeados não são apagados.                                               │
│  ▸ Detalhes técnicos (linha de comando, argumentos)                         │
│  ▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬▬  (barra de tempo restante)          │
│  [ Negar ]  (foco)                               [ Permitir remoção ]        │
└─────────────────────────────────────────────────────────────────────────────┘
```

```
┌ Aprovação pendente · Claude Code                                ⏱ 1:32 ┐
│ Iniciar o container “worker”                                            │
│ [ Negar ]                                          [ Permitir ]          │
└─────────────────────────────────────────────────────────────────────────┘

Bandeja: cápsula + badge [1]
  Aprovações pendentes (1)  ▸  Claude Code · remover container “api”…  → abre a janela no diálogo
  Containers ▸   Máquinas ▸   Início   Agentes   Configurações   Sair
```

- **No diálogo:** título com agente + verbo + tipo de recurso ("O agente “Claude Code” quer remover um container"); linhas `Ação`, `Recurso`, `Origem` (cliente · sessão · MCP); consequência em 2 linhas com ícone de alerta; `Detalhes técnicos` expansível com comando CLI e argumentos redigidos; barra de tempo de 2 px; botões `Negar` (ghost ou secondary, foco inicial) e `Permitir remoção` (`danger.fill`, branco). Rodapé de atalhos não é necessário; o foco visível indica o caminho. **Sem** "não perguntar de novo" e **sem** checkbox marcado.
- **No cartão:** mesmo componente `ApprovalCard` (radius 10, `bg.overlay`, sombra 2, borda `border.default`, largura 340): ícone de status warning, título 13/600 "Aprovação pendente · Claude Code", ação 12.5, countdown mono 11.5 e dois botões: `Negar` ghost e `Permitir` primário (para reversível) ou `danger.fill` (para destrutiva revisada em cartão). Barra de tempo 2 px na base do cartão. Não usa a pilha de toasts comuns (não é dispensável sem decisão; não expira por timeout de toast).
- **Bandeja/notificação:** somente revisão. O clique na notificação ou no item do menu da bandeja traz a janela para frente e foca o botão **Negar** do diálogo. O badge é o mesmo contador em todos os lugares (fila única).
- **Acessibilidade:** `alertdialog` com `aria-labelledby`/`aria-describedby` (título + consequência + prazo); foco preso no diálogo e restaurado ao fechar; cartão com `role="alert"` uma vez; countdown não é anunciado a cada segundo (só em 20 s e ao expirar); botões com rótulos explícitos; `Esc` = Negar; não existe atalho global que aprove. O diálogo nunca aparece por cima de um terminal/campo em edição — nesse caso vira cartão (evita sequestrar teclas).

### 9.6 Textos de agentes (pt-BR / en-US)

| Chave | pt-BR | en-US |
|---|---|---|
| server | Servidor MCP local | Local MCP server |
| enable | Ativar servidor MCP | Enable MCP server |
| policy | Política de permissões | Permission policy |
| read-only | Somente leitura | Read-only |
| confirm | Confirmar mutações | Confirm mutations |
| full | Liberar tudo | Full access |
| full-banner | Acesso total ativo — agentes podem remover recursos sem perguntar. | Full access on — agents can remove resources without asking. |
| pending | Aprovação pendente | Pending approval |
| review | Revisar | Review |
| deny | Negar | Deny |
| allow | Permitir | Allow |
| allow-removal | Permitir remoção | Allow removal |
| expired | Tempo esgotado — negado | Timed out — denied |
| revoked | Conexão revogada | Connection revoked |
| install-skill | Instalar skill | Install skill |
| remove-skill | Remover skill | Remove skill |
| copy-config | Copiar configuração | Copy configuration |
| empty-conn | Nenhum agente conectado | No agents connected |
| empty-audit | Nenhuma ação de agente registrada | No agent actions recorded |
| toast-full | Agente “Claude Code” removeu o container “api” · Ver auditoria | Agent “Claude Code” removed container “api” · View audit |
| toast-blocked | Ação bloqueada: agentes estão em somente leitura · Ver auditoria | Action blocked: agents are read-only · View audit |

- Pedido de aprovação (título): "O agente “{cliente}” quer {ação} {recurso}" / "Agent “{client}” wants to {verb} {target}". Corpo: consequência concreta (não "tem certeza?"); botão destrutivo repete o verbo ("Permitir remoção"). Agente negado recebe erro claro e genérico ("negado pelo usuário"), sem detalhes internos.

### 9.7 Implementação, estado e acessibilidade

- **Fila única:** `ApprovalQueue` (entidade global no root) guarda `id, agent{name, session}, action{class, label, target}, args_preview, expires_at, state`; diálogo, cartões, banner de `/agents`, bandeja e notificação renderizam o **mesmo** estado. Decisão vem do daemon (que também expira sozinho); a UI nunca remove otimisticamente sem confirmação. Decidir com daemon offline mostra erro no próprio pedido ("Daemon indisponível — não foi possível registrar a decisão") e mantém pendente.
- **Auditoria:** eventos vêm do daemon por stream (append-only, relógio e IDs do daemon); redaction acontece **no daemon** antes de chegar à UI — a UI nunca recebe segredo de argumento para depois esconder. Exportar/copiar respeita o mesmo mascaramento. "Limpar histórico" só em Configurações → Avançado, com confirmação de digitação e registro de evento administrativo; não existe apagar evento individual.
- **Skill/MCP:** instalar skill é escrita de arquivo no diretório do cliente, em prévia + confirmação explícita, com caminho canônico e sem `..`/symlink; o servidor MCP só escuta em socket local/stdio; a skill chama a CLI/MCP com o token de sessão. A UI mostra `Cliente · sessão` e permite revogar a qualquer momento; revogação é imediata e não depende de reiniciar o app.
- **GPUI:** `ApprovalQueue` + `Connections` + `AuditController` como entidades globais; `TrayController` observa a fila para badge/menu; `approval_dialog` usa `deferred()` e `track_focus`, `approval_center` usa `anchored()` no canto inferior direito; audit usa `uniform_list` + `inspector`; timer baseado em `expires_at` do daemon (não em contagem local), com `cx.spawn` cancelável ao decidir. Ver módulos na §8.3.
- **Testes de UX/QA de agentes:** pedido destrutivo com janela focada mostra diálogo com Negar focado; com terminal focado mostra cartão e não rouba teclas; `Esc` nega; timeout nega sem aprovar; notificar/bandeja não aprovam; revogar derruba conexão e nega pendências; trocar para somente leitura nega pendências; liberar tudo exige digitação e mostra banner/chip persistentes; auditoria mascara segredos e registra quem/quando/política; desligar o servidor não apaga auditoria; exportação redigida.

---

## 10. Não fazer e checklist de QA visual

### 10.1 Não fazer

- **Clean-room:** copiar layout, ícones, textos, sons, animações ou a "cara" do OrbStack/Docker Desktop/Podman Desktop; usar esferas/órbitas, baleia, roxo Podman, monograma P, gradientes roxos, nomes de marca de terceiros.
- **Decoração:** glassmorphism, blur, glow, gradiente em botão/card, sombra colorida, raio >14 fora de pill, borda dupla, textura/ruído, emoji como ícone na UI, ilustração que não seja cápsula/camadas.
- **Densidade errada:** linha >40 px ou <30 px; mais de uma linha de metadados por recurso; labels uppercase em tudo; 3 tamanhos de título na mesma tela; mais de 2 pesos tipográficos por bloco; texto <11 px.
- **Cor:** status só por cor; ciano/`*.fg` como texto pequeno no claro; vermelho para ação não destrutiva; verde para "primário"; acento em tudo (sidebar, links, botões, badges); `accent.fill` como fundo de seleção de linha; cor de marca alterada fora da paleta.
- **Interação:** toast para validação/cópia/ação direta visível; confirmação para ação reversível; "Desfazer" para remoção; diálogo sobre diálogo; spinner de página inteira; spinner em ação <300 ms; hover que revela única porta de acesso; ação destrutiva como default/foco inicial; menu de contexto que muda seleção múltipla; scroll resetado a cada refresh; estado essencial escondido atrás de hover; atalho global roubando tecla do terminal/campo.
- **Texto:** "Algo deu errado", "Ops!", "Por favor", "Sucesso!", exclamação, código cru `PODSTACK_*` no título, mensagem sem próxima ação, concatenar fragmentos traduzíveis, truncar informação essencial sem tooltip.
- **Performance:** animar lista inteira, shimmer em 2 000 linhas, re-render por tick de stats sem coalescer, bloquear a UI em I/O (logs, inspect, SSH), sombra pesada em cada linha.
- **Agentes:** aprovar/negar por notificação, menu da bandeja ou atalho global; **Permitir** como foco inicial ou default; diálogo destrutivo roubando foco de terminal/campo em edição; timeout que aprova ou que só fecha sem registrar negação; esconder ação automática de agente (acesso total) da auditoria ou do toast; expor ao MCP ferramentas de administração (política, servidor, skill, auditoria); exibir segredo em argumento de auditoria, log, toast ou cópia; "não perguntar de novo" para ação destrutiva; aceitar sessão sem identificação de cliente; instalar skill sem mostrar caminho/conteúdo; pedir sudo/senha para ativar o servidor MCP.

### 10.2 Checklist de QA visual e de interação (por PR de UI)

- [ ] Tokens apenas: nenhum hex/px/duração fora de `theme/`; Theme claro e escuro revisados nas duas pontas.
- [ ] Contraste conferido (texto ≥4,5:1; ícones/bordas de controle ≥3:1; status sobre `*.soft` ≥4,5:1); nenhum estado depende só de cor.
- [ ] Todos os estados existem: default, hover, pressed, focus-visible, selected, disabled, loading, error, empty, sem permissão, offline.
- [ ] Foco por teclado visível (2 px + offset), ordem de Tab lógica, foco preso em diálogo/menu e restaurado ao fechar; `F6` cicla painéis; `Esc` fecha/limpa; nenhum atalho roubado de input/terminal.
- [ ] Listas: setas/Home/End/PgUp/PgDn, `Space` seleciona, `Ctrl+A` só visíveis, `Shift` estende; anúncio de seleção; ações acessíveis sem hover (menu de contexto/paleta).
- [ ] Redimensionamento: 960×600 (rail + drawer), 1100, 1280, 1440, 1920; escala de fonte 100/150/200%; textos em en-US (+35%) não cortam botões/cabeçalhos.
- [ ] Densidades padrão e compacta: linhas 36/30, alvos ≥28, nenhum corte de texto.
- [ ] Diálogo destrutivo: título com verbo+objeto, consequência explícita, Cancelar com foco inicial, botão danger com verbo+contagem, `Esc` cancela, backdrop não fecha, foco restaurado.
- [ ] Erros: campo inline + preserva valores; banner com causa e ação; tela cheia só para daemon offline; `Detalhes técnicos` copiável e redigido.
- [ ] Movimento: durações da tabela, sem layout shift, sem loop quando `reduced motion`; shimmer estático.
- [ ] Logs/terminal: mono 12/18, `code.bg` correto nos dois temas, seleção/cópia, auto-scroll pausa e retoma, ANSI com contraste, estado desconectado/reconectar.
- [ ] Gráficos: valores textuais presentes, sem eixos decorativos, tooltip localizado, sem animação de dados, `aria_label` descritivo.
- [ ] Microcopy revisada em pt-BR e en-US: sentence case, verbo consistente, sem jargão vazio, sem código cru.
- [ ] Segredos mascarados em env/inspect; nunca exibir token/senha/chave em log, toast ou tooltip; "Copiar" respeita mascaramento.
- [ ] **Agentes:** servidor desligado por padrão; ativar pede consentimento; política em rádio com "Confirmar mutações" como padrão; "Liberar tudo" exige digitar `LIBERAR TUDO` e deixa banner/chip persistentes; nenhuma ferramenta de administração exposta ao agente.
- [ ] **Aprovações:** destrutiva em `alertdialog` com foco inicial em Negar e `Esc` = Negar; cartão persistente (sem roubar foco) quando o usuário digita; fila única refletida em sidebar, `/agents`, cartões, bandeja e notificação; notificação/bandeja só revisam, nunca aprovam; timeout de 120 s nega e audita; sem "não perguntar de novo" para destrutivas.
- [ ] **Fundo/bandeja:** com janela oculta, badge numérico na bandeja + notificação; clique abre a janela no diálogo com foco em Negar; tooltip da bandeja mostra a contagem; nenhuma aprovação acontece sem a janela aberta.
- [ ] **Auditoria:** tabela virtualizada + filtros (resultado, agente, período), busca e exportação JSONL/CSV redigida; inspetor com origem (cliente · sessão), comando CLI, política, decisão (quem/quando/expiração), argumentos mascarados, resultado e "Abrir recurso" só quando existe; eventos nunca editáveis.
- [ ] **Configurações → Agentes e MCP:** servidor/status/comando copiável; clientes detectados com instalar/atualizar/remover skill após prévia de caminho e conteúdo; conexões com revogação imediata e revogar todas com confirmação; desligar servidor derruba sessões e nega pendências; trocar para somente leitura nega pendências; erro de daemon/arquivo inline, sem perder estado.
- [ ] **Texto de agentes** revisado em pt-BR/en-US: "O agente “X” quer remover um container" (cliente + ação + recurso), "Permitir remoção", "Negada · tempo esgotado", "Acesso total ativo — agentes podem remover recursos sem perguntar".
- [ ] Sem hex literal fora do tema, sem ícone de marca de terceiros, sem texto hardcoded fora de `tr!`/catálogo, sem `console.log`/`dbg!` de UI.
- [ ] Evidência anexada: capturas dos dois temas (lista cheia, vazia, carregando, erro, diálogo destrutivo, inspetor em cada aba, janela 960) + `cargo test`/`cargo clippy` da UI.
